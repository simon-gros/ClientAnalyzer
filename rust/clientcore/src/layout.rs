//! Follow interface panels the player has moved.
//!
//! Profile regions are fixed offsets from a window corner, but RS3 lets
//! every panel be moved. Screen-watcher's `layout` scan learned that a
//! moved panel fails silently and confidently - its backpack region read
//! the Skills panel and reported 29/30 slots full - but it only warned.
//! These locators move the region instead:
//!
//! - **Grid** (`"locate": "grid"`, the backpack): every poll checks that the
//!   slot frame lines are visible. After `GRID_MISSES` polls without them,
//!   one whole-window frame is searched for the slot grid at the profile's
//!   pitch. Needs no OCR.
//! - **Chat** (`"locate": "chat"`): every poll checks that OCR saw
//!   timestamped lines. After `CHAT_MISSES` polls without, 960 px bands are
//!   read one per poll - left and right edges first, then the middle. On a
//!   hit the region is lined up with the timestamps and steps down to the
//!   newest line, keeping the margins measured at the profile position.
//!   Without timestamps in chat it searches once, then stays put.
//!
//! A found panel is stored as an absolute box for this window size; a
//! resize returns to the profile position and checks again. Interface
//! scaling changes the slot pitch and is not followed.

use crate::chat::split_stamp;
use crate::image::Image;
use crate::ocr_types::OcrLine;
use crate::pixels::obscured_slots;
use crate::region::{Grid, Rect};

pub const GRID_MISSES: u32 = 10;
pub const GRID_RETRY: u32 = 20;
pub const CHAT_MISSES: u32 = 3;

fn status(at: Option<Rect>, home: Rect) -> String {
    match at {
        Some(r) if r != home => format!("Moved to {}, {}", r.x, r.y),
        _ => "At profile position".into(),
    }
}

fn clamp(r: Rect, w: i32, h: i32) -> Rect {
    Rect { x: r.x.clamp(0, (w - r.w).max(0)), y: r.y.clamp(0, (h - r.h).max(0)), ..r }
}

#[derive(Default)]
pub struct GridLocator {
    size: (i32, i32),
    home: Rect,
    at: Option<Rect>,
    misses: u32,
    searching: bool,
    wait: u32,
    pub status: String,
}

impl GridLocator {
    /// Where to capture the region this poll.
    pub fn rect(&mut self, w: i32, h: i32, home: Rect) -> Rect {
        if self.size != (w, h) || self.home != home {
            *self = Self { size: (w, h), home, status: status(None, home), ..Self::default() };
        }
        self.at.unwrap_or(home)
    }

    /// True when a whole-window frame should be captured for a search.
    pub fn wants_search(&mut self) -> bool {
        if !self.searching {
            return false;
        }
        if self.wait > 0 {
            self.wait -= 1;
            return false;
        }
        true
    }

    /// Check the captured region; false while its grid is lost and the
    /// frame must not reach the rules.
    pub fn verify(&mut self, img: &Image, g: &Grid) -> bool {
        let visible = g.cells() - obscured_slots(img, g);
        if visible * 7 >= g.cells() * 4 {
            if self.searching {
                self.searching = false;
                self.status = status(self.at, self.home);
            }
            self.misses = 0;
        } else {
            self.misses += 1;
            if self.misses >= GRID_MISSES && !self.searching {
                self.searching = true;
                self.wait = 0;
                self.status = "Searching".into();
            }
        }
        !self.searching
    }

    /// Search a whole-window frame. Returns true when the region moved.
    pub fn search(&mut self, full: &Image, g: &Grid, region: Rect) -> bool {
        let hint = (self.home.x + g.x0, self.home.y + g.y0);
        match find_grid(full, g, hint) {
            Some((gx, gy, _)) => {
                let r = clamp(Rect { x: gx - g.x0, y: gy - g.y0, w: region.w, h: region.h }, self.size.0, self.size.1);
                let moved = Some(r) != self.at && !(self.at.is_none() && r == self.home);
                self.at = (r != self.home).then_some(r);
                self.searching = false;
                self.misses = 0;
                self.status = status(self.at, self.home);
                moved
            }
            None => {
                self.wait = GRID_RETRY;
                self.status = "Not found - retrying".into();
                false
            }
        }
    }
}

/// Top-left of the best-matching slot grid in `img`: (x, y, visible slots).
/// Uses the same frame-line test as the covered-slot guard, through column
/// prefix sums so each candidate costs a few dozen reads. Two corner slots
/// must pass before the rest are counted; ties go to the one nearest `hint`.
pub fn find_grid(img: &Image, g: &Grid, hint: (i32, i32)) -> Option<(i32, i32, usize)> {
    let (w, h) = (img.width as usize, img.height as usize);
    let (gw, gh) = (g.cols * g.cell_w, g.rows * g.cell_h);
    if g.cells() == 0 || gw as usize > w || gh as usize > h {
        return None;
    }
    // pre[y * w + x] = sum of luminance in column x over rows 0..y.
    let mut pre = vec![0f32; (h + 1) * w];
    for y in 0..h {
        let row = &img.bgra[y * w * 4..(y + 1) * w * 4];
        let (above, below) = pre.split_at_mut((y + 1) * w);
        let above = &above[y * w..];
        for x in 0..w {
            let p = &row[x * 4..x * 4 + 3];
            below[x] = above[x] + (p[0] as f32 + p[1] as f32 + p[2] as f32) / 3.0;
        }
    }
    let sx = g.cell_w as f64 / 86.0;
    let sy = g.cell_h as f64 / 63.0;
    let ox = |v: f64| (v * sx + 0.5) as i32;
    let face_w = ox(67.0);
    let (r0, r1) = ((15.0 * sy + 0.5) as i32, (45.0 * sy + 0.5) as i32);
    // Mean luminance of column x over rows a..=b.
    let span = |x: i32, a: i32, b: i32| -> f32 {
        if x < 0 || x >= w as i32 {
            return 0.0;
        }
        let (a, b) = (a.clamp(0, h as i32) as usize, (b + 1).clamp(0, h as i32) as usize);
        if b <= a {
            return 0.0;
        }
        (pre[b * w + x as usize] - pre[a * w + x as usize]) / (b - a) as f32
    };
    let col = |x: i32, y0: i32| span(x, y0 + r0, y0 + r1);
    // Measured on the Windows client: the side lines run from row 5 to 60
    // of the 63 px pitch, then a darker gap with a bright separator.
    let (l0, l1) = ((5.0 * sy + 0.5) as i32, (60.0 * sy + 0.5) as i32);
    let full = |x: i32, y0: i32| span(x, y0 + l0, y0 + l1);
    let ok = |v: f32| (8.0..=34.0).contains(&v);
    let slot = |cx: i32, cy: i32| -> bool {
        let peak = |x: i32| col(x - 1, cy).max(col(x, cy)).max(col(x + 1, cy));
        let left = peak(cx) - (3..=5).map(|d| col(cx + ox(d as f64), cy)).sum::<f32>() / 3.0;
        if !ok(left) {
            return false;
        }
        let fx = cx + face_w;
        ok(peak(fx) - (3..=5).map(|d| col(fx - ox(d as f64), cy)).sum::<f32>() / 3.0)
    };
    // Exact-column contrast: highest when the box sits squarely on the
    // lines, lower one pixel off or with the rows only half overlapping
    // (which can still pass the tolerant test above).
    // Measured over the whole line length so a vertical offset brings gap
    // rows into the sum and lowers it.
    let strength = |cx: i32, cy: i32| -> f32 {
        let fx = cx + face_w;
        full(cx, cy) + full(fx, cy)
            - (3..=5).map(|d| full(cx + ox(d as f64), cy) + full(fx - ox(d as f64), cy)).sum::<f32>() / 3.0
    };
    let last = (g.cols - 1, g.rows - 1);
    let need = (g.cells() * 4).div_ceil(7);
    let mut best: Option<(usize, f32, i64, i32, i32)> = None;
    for y in 0..=(h as i32 - gh) {
        for x in 0..=(w as i32 - gw) {
            if !slot(x, y) || !slot(x + last.0 * g.cell_w, y + last.1 * g.cell_h) {
                continue;
            }
            let cells = (0..g.cells() as i32).map(|i| (x + (i % g.cols) * g.cell_w, y + (i / g.cols) * g.cell_h));
            let passing: Vec<(i32, i32)> = cells.filter(|&(cx, cy)| slot(cx, cy)).collect();
            if passing.len() < need {
                continue;
            }
            let score = passing.iter().map(|&(cx, cy)| strength(cx, cy)).sum::<f32>();
            let dist = (x - hint.0) as i64 * (x - hint.0) as i64 + (y - hint.1) as i64 * (y - hint.1) as i64;
            let better = best.is_none_or(|(c, s, d, _, _)| {
                passing.len() > c || (passing.len() == c && (score > s + 0.01 || (score >= s - 0.01 && dist < d)))
            });
            if better {
                best = Some((passing.len(), score, dist, x, y));
            }
        }
    }
    best.map(|(c, _, _, x, y)| (x, y, c))
}

/// Width of one search band: wider crops are downscaled before text
/// detection (oar-ocr limits the long side to 960 px), which loses chat text.
pub const BAND_W: i32 = 960;

#[derive(Default)]
pub struct ChatLocator {
    size: (i32, i32),
    home: Rect,
    at: Option<Rect>,
    misses: u32,
    searching: bool,
    index: usize,
    /// Stepping down after a hit: (box to read next, lowest line bottom so far).
    probe: Option<(Rect, i32)>,
    /// Timestamps have been seen at least once: chat really uses them.
    armed: bool,
    /// An unarmed search found nothing: stay at the profile position.
    passive: bool,
    /// Measured on the first stamped read at the profile position: gap
    /// between the newest line and the region bottom, and between the
    /// region's left edge and the timestamps.
    margin: Option<i32>,
    indent: Option<i32>,
    pub status: String,
}

pub enum ChatVerdict {
    /// Feed these lines to the chat reader.
    Use,
    /// Not chat (searching): drop the lines.
    Skip,
    /// The region moved: reset the chat reader, drop these lines.
    Moved,
}

impl ChatLocator {
    /// The profile position, then bands along the left and right edges,
    /// then bands across the middle; rows overlap by half a region.
    fn candidates(&self) -> Vec<Rect> {
        let (w, h, home) = (self.size.0, self.size.1, self.home);
        let bw = BAND_W.min(w).max(home.w);
        let stride = (home.h / 2).max(1);
        let ys: Vec<i32> = (0..=(h - home.h).max(0)).step_by(stride as usize).chain(std::iter::once((h - home.h).max(0))).collect();
        let right = (w - bw).max(0);
        let mut xs = vec![0, right];
        // Overlap neighbouring bands by more than a timestamp's width.
        let mut x = bw - 100;
        while x < right {
            xs.push(x);
            x += bw - 100;
        }
        let mut out = vec![home];
        for &x in &xs {
            for &y in &ys {
                let r = Rect { x, y, w: bw, h: home.h };
                if !out.contains(&r) {
                    out.push(r);
                }
            }
        }
        out
    }

    pub fn rect(&mut self, w: i32, h: i32, home: Rect) -> Rect {
        if self.size != (w, h) || self.home != home {
            let (armed, margin, indent) = (self.armed, self.margin, self.indent);
            *self = Self { size: (w, h), home, armed, margin, indent, status: status(None, home), ..Self::default() };
        }
        if let Some((r, _)) = self.probe {
            return r;
        }
        if self.searching {
            let all = self.candidates();
            return all[self.index % all.len()];
        }
        self.at.unwrap_or(home)
    }

    fn below(&self, r: Rect) -> Rect {
        clamp(Rect { y: r.y + r.h / 4, ..r }, self.size.0, self.size.1)
    }

    /// Judge one OCR read of the box `used` (from `rect`).
    pub fn observe(&mut self, lines: &[OcrLine], used: Rect) -> ChatVerdict {
        // A chat line is a timestamp followed by a message. A bare hh:mm:ss
        // is a timer (the Metrics panel's session clock), not chat.
        let stamped: Vec<&OcrLine> = lines
            .iter()
            .filter(|l| match split_stamp(&l.text) {
                (Some(_), body) => body.chars().filter(|c| c.is_alphabetic()).count() >= 3,
                _ => false,
            })
            .collect();
        let bottom = stamped.iter().map(|l| used.y + (l.top + l.height).ceil() as i32).max();
        let left = stamped.iter().map(|l| l.left.floor() as i32).min();
        if let Some((_, best)) = self.probe {
            match bottom {
                Some(b) if stamped.len() >= 2 && b > best && used.y < self.size.1 - used.h => {
                    self.probe = Some((self.below(used), b));
                }
                Some(b) if stamped.len() >= 2 && b > best => self.finish(used, b),
                _ => self.finish(used, best),
            }
            return ChatVerdict::Moved;
        }
        if !stamped.is_empty() {
            self.armed = true;
            self.passive = false;
            if used == self.home && !self.searching {
                if self.margin.is_none() {
                    self.margin = bottom.map(|b| (used.y + used.h - b).clamp(0, used.h / 4));
                }
                if self.indent.is_none() {
                    self.indent = left.map(|l| l.clamp(0, used.w / 4));
                }
            }
            if !self.searching {
                self.misses = 0;
                return ChatVerdict::Use;
            }
            if stamped.len() >= 2 {
                // Line the region up with the timestamps, then follow the
                // chat down to its newest line.
                let x = used.x + left.unwrap_or(0) - self.indent.unwrap_or(3);
                let narrow = clamp(Rect { x, w: self.home.w, ..used }, self.size.0, self.size.1);
                let next = self.below(narrow);
                if next == narrow {
                    self.finish(narrow, bottom.unwrap_or(used.y));
                } else {
                    self.probe = Some((next, bottom.unwrap_or(used.y)));
                }
                return ChatVerdict::Moved;
            }
            self.index += 1;
            return ChatVerdict::Skip;
        }
        if self.searching {
            self.index += 1;
            if !self.armed && self.index >= self.candidates().len() {
                // Chat without timestamps: nothing to recognise it by.
                self.searching = false;
                self.passive = true;
                self.status = "Not found - using profile position".into();
            }
            return ChatVerdict::Skip;
        }
        if self.passive {
            return ChatVerdict::Use;
        }
        self.misses += 1;
        if self.misses >= CHAT_MISSES {
            self.searching = true;
            self.index = 0;
            self.status = "Searching".into();
            return ChatVerdict::Skip;
        }
        ChatVerdict::Use
    }

    fn finish(&mut self, used: Rect, bottom: i32) {
        let margin = self.margin.unwrap_or(6);
        let r = clamp(Rect { y: bottom + margin - used.h, ..used }, self.size.0, self.size.1);
        self.at = (r != self.home).then_some(r);
        self.probe = None;
        self.searching = false;
        self.misses = 0;
        self.status = status(self.at, self.home);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const G: Grid = Grid { x0: 11, y0: 10, cell_w: 86, cell_h: 63, cols: 4, rows: 7 };

    fn fill(img: &mut Image, r: Rect, v: u8) {
        for y in r.y..r.y + r.h {
            for x in r.x..r.x + r.w {
                let i = (y as usize * img.width as usize + x as usize) * 4;
                img.bgra[i..i + 4].copy_from_slice(&[v, v, v, 255]);
            }
        }
    }

    /// A scene with a backpack grid drawn at (gx, gy): ~52 lines over ~37,
    /// running rows 5..=60 of each cell as on the real client.
    fn scene(w: u32, h: u32, gx: i32, gy: i32) -> Image {
        let mut img = Image::new(w, h);
        fill(&mut img, Rect { x: 0, y: 0, w: w as i32, h: h as i32 }, 90);
        fill(&mut img, Rect { x: gx - G.x0, y: gy - G.y0, w: 360, h: 470 }, 37);
        for i in 0..28 {
            let c = G.cell(i);
            fill(&mut img, Rect { x: gx - G.x0 + c.x, y: gy - G.y0 + c.y + 5, w: 1, h: 56 }, 52);
            fill(&mut img, Rect { x: gx - G.x0 + c.x + 67, y: gy - G.y0 + c.y + 5, w: 1, h: 56 }, 52);
        }
        img
    }

    #[test]
    fn finds_a_moved_grid_and_nothing_in_an_empty_scene() {
        let img = scene(1280, 720, 701, 133);
        assert_eq!(find_grid(&img, &G, (0, 0)), Some((701, 133, 28)));
        let mut plain = Image::new(1280, 720);
        fill(&mut plain, Rect { x: 0, y: 0, w: 1280, h: 720 }, 90);
        assert_eq!(find_grid(&plain, &G, (0, 0)), None);
    }

    #[test]
    fn grid_locator_waits_then_follows_the_backpack() {
        let mut l = GridLocator::default();
        let home = Rect { x: 0, y: 0, w: 360, h: 470 };
        let full = scene(1280, 720, 701, 133);
        let blank = Image::new(360, 470);
        assert_eq!(l.rect(1280, 720, home), home);
        for _ in 1..GRID_MISSES {
            assert!(l.verify(&blank, &G));
            assert!(!l.wants_search());
        }
        assert!(!l.verify(&blank, &G));
        assert!(l.wants_search());
        assert!(l.search(&full, &G, home));
        let moved = l.rect(1280, 720, home);
        assert_eq!((moved.x, moved.y), (690, 123));
        assert_eq!(l.status, "Moved to 690, 123");
        // A resize goes back to the profile position.
        assert_eq!(l.rect(1600, 900, home), home);
    }

    fn line(text: &str, top: f32) -> OcrLine {
        OcrLine { text: text.into(), top, height: 18.0, left: 3.0, confidence: None }
    }

    /// What OCR of box `r` sees of a chat whose lines start at x = `cx`,
    /// rows `y0`, `y0 + 25`, ... (12 lines).
    fn chat_in(r: Rect, cx: i32, y0: i32) -> Vec<OcrLine> {
        (0..12)
            .map(|i| y0 + i * 25)
            .filter(|&y| y >= r.y && y + 18 <= r.y + r.h && cx >= r.x && cx + 90 <= r.x + r.w)
            .map(|y| OcrLine { text: "[10:00:03] text".into(), top: (y - r.y) as f32, height: 18.0, left: (cx - r.x) as f32, confidence: None })
            .collect()
    }

    #[test]
    fn chat_locator_searches_steps_down_and_keeps_the_margin() {
        let mut c = ChatLocator::default();
        let home = Rect { x: 5, y: 400, w: 600, h: 300 };
        let r = c.rect(1920, 1080, home);
        // At home: newest line ends 20 px above the region bottom.
        assert!(matches!(c.observe(&[line("[10:00:01] hello", 100.0), line("[10:00:02] there", 262.0)], r), ChatVerdict::Use));
        for _ in 0..CHAT_MISSES {
            let r = c.rect(1920, 1080, home);
            c.observe(&[line("Skills", 10.0)], r);
        }
        // Search walks the bands; the chat now starts at x 1203, y 700..993.
        let mut hit = None;
        for _ in 0..60 {
            let r = c.rect(1920, 1080, home);
            if let ChatVerdict::Moved = c.observe(&chat_in(r, 1203, 700), r) {
                if c.probe.is_none() {
                    hit = Some(c.rect(1920, 1080, home));
                    break;
                }
            }
        }
        let found = hit.expect("chat found");
        // Timestamps 3 px in, newest line 975..993 plus the 20 px margin
        // measured at home, and the profile's width.
        assert_eq!((found.x, found.y + found.h, found.w), (1200, 993 + 20, 600));
        assert!(matches!(c.observe(&chat_in(found, 1203, 700), found), ChatVerdict::Use));
    }

    #[test]
    fn a_timer_is_not_chat() {
        let mut c = ChatLocator::default();
        let home = Rect { x: 5, y: 400, w: 600, h: 300 };
        let r = c.rect(1920, 1080, home);
        assert!(matches!(c.observe(&[line("[10:00:01] hello there", 100.0)], r), ChatVerdict::Use));
        for _ in 0..CHAT_MISSES {
            c.observe(&[line("00:00:35", 200.0)], r);
        }
        assert_eq!(c.status, "Searching");
    }

    #[test]
    fn chat_without_timestamps_stays_put() {
        let mut c = ChatLocator::default();
        let home = Rect { x: 5, y: 400, w: 600, h: 300 };
        for _ in 0..60 {
            let r = c.rect(1920, 1080, home);
            c.observe(&[line("hello there", 50.0)], r);
        }
        assert_eq!(c.rect(1920, 1080, home), home);
        assert!(matches!(c.observe(&[line("hello", 50.0)], home), ChatVerdict::Use));
    }
}
