//! Pixel statistics behind the grid, presence and idle rules. Ports of
//! screen-watcher's numpy detectors (same thresholds and meaning), plus the
//! covered-slot guard measured on the Windows RS3 client.
//!
//! Frames are BGRA; colour parameters in profiles are RGB.

use crate::image::Image;
use crate::region::{Grid, Rect};

fn clip(img: &Image, r: Rect) -> (u32, u32, u32, u32) {
    let x0 = r.x.clamp(0, img.width as i32) as u32;
    let y0 = r.y.clamp(0, img.height as i32) as u32;
    let x1 = (r.x + r.w).clamp(0, img.width as i32) as u32;
    let y1 = (r.y + r.h).clamp(0, img.height as i32) as u32;
    (x0, y0, x1, y1)
}

fn lum(p: [u8; 4]) -> f64 {
    (p[0] as f64 + p[1] as f64 + p[2] as f64) / 3.0
}

/// Shrink a cell by `pad` of its size on each side (int truncation as upstream).
pub fn inset(c: Rect, pad: f64) -> Rect {
    let (px, py) = ((c.w as f64 * pad) as i32, (c.h as f64 * pad) as i32);
    Rect { x: c.x + px, y: c.y + py, w: c.w - 2 * px, h: c.h - 2 * py }
}

/// Mean over channels of the per-channel population std inside `r`.
/// Empty RS3 slot ~1.2-7, occupied 28-70 (`count_occupied`).
pub fn colour_spread(img: &Image, r: Rect) -> f64 {
    let (x0, y0, x1, y1) = clip(img, r);
    let n = ((x1 - x0) * (y1 - y0)) as f64;
    if n == 0.0 {
        return 0.0;
    }
    let (mut s, mut q) = ([0f64; 3], [0f64; 3]);
    for y in y0..y1 {
        for x in x0..x1 {
            let p = img.px(x, y);
            for c in 0..3 {
                s[c] += p[c] as f64;
                q[c] += (p[c] as f64).powi(2);
            }
        }
    }
    (0..3).map(|c| (q[c] / n - (s[c] / n).powi(2)).max(0.0).sqrt()).sum::<f64>() / 3.0
}

/// Occupied cells: colour spread inside the padded cell above `threshold`.
pub fn count_occupied(img: &Image, g: &Grid, threshold: f64) -> usize {
    (0..g.cells()).filter(|&i| colour_spread(img, inset(g.cell(i), 0.22)) > threshold).count()
}

/// Cells whose icon matches a colour signature (`count_by_colour`):
/// blue-dominant (mean B - mean R of bright pixels >= min_blue) or, when
/// `min_red` > 0, red-dominant (R - B >= min_red).
pub fn count_by_colour(img: &Image, g: &Grid, min_blue: f64, min_red: f64, min_cover: f64) -> usize {
    const LUM_FLOOR: f64 = 90.0;
    let mut n = 0;
    for i in 0..g.cells() {
        let (x0, y0, x1, y1) = clip(img, inset(g.cell(i), 0.22));
        let total = ((x1 - x0) * (y1 - y0)) as f64;
        if total == 0.0 {
            continue;
        }
        let (mut cnt, mut r, mut b) = (0f64, 0f64, 0f64);
        for y in y0..y1 {
            for x in x0..x1 {
                let p = img.px(x, y);
                if lum(p) > LUM_FLOOR {
                    cnt += 1.0;
                    r += p[2] as f64;
                    b += p[0] as f64;
                }
            }
        }
        if cnt == 0.0 || cnt / total < min_cover {
            continue;
        }
        let (r, b) = (r / cnt, b / cnt);
        let matched = if min_red > 0.0 { r - b >= min_red } else { b - r >= min_blue };
        n += usize::from(matched);
    }
    n
}

/// Yellow stack-digit pixels in cell `i` (top 38% x left 70%).
/// `stack_signature` with a tighter colour test: upstream's R>120, G>120,
/// B<120 also matched parchment icons (~RGB 160,144,96) on Windows. Digits
/// measure R~=G with B<40, so B<64 and |R-G|<=40.
pub fn stack_ink(img: &Image, g: &Grid, i: usize) -> u32 {
    let c = g.cell(i);
    let r = Rect { x: c.x + 1, y: c.y + 1, w: (c.w as f64 * 0.70) as i32 - 1, h: (c.h as f64 * 0.38) as i32 - 1 };
    let (x0, y0, x1, y1) = clip(img, r);
    let mut n = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            let p = img.px(x, y);
            let (rr, gg, bb) = (p[2] as i32, p[1] as i32, p[0] as i32);
            n += u32::from(rr > 120 && gg > 120 && bb < 64 && (rr - gg).abs() <= 40);
        }
    }
    n
}

/// Pixels inside the inclusive RGB box (`colour_pixels`).
pub fn colour_pixels(img: &Image, lo: [u8; 3], hi: [u8; 3]) -> u32 {
    img.bgra
        .chunks_exact(4)
        .filter(|p| {
            let (r, g, b) = (p[2], p[1], p[0]);
            (lo[0]..=hi[0]).contains(&r) && (lo[1]..=hi[1]).contains(&g) && (lo[2]..=hi[2]).contains(&b)
        })
        .count() as u32
}

/// Mean absolute per-channel difference; None if the sizes differ.
pub fn mean_abs_diff(a: &Image, b: &Image) -> Option<f64> {
    if a.width != b.width || a.height != b.height {
        return None;
    }
    let (mut s, mut n) = (0f64, 0f64);
    for (p, q) in a.bgra.chunks_exact(4).zip(b.bgra.chunks_exact(4)) {
        for c in 0..3 {
            s += (p[c] as f64 - q[c] as f64).abs();
        }
        n += 3.0;
    }
    Some(if n == 0.0 { 0.0 } else { s / n })
}

/// Contrast of a slot's left and right frame lines against the slot face
/// just inside them. Geometry measured on the 86x63 RS3 pitch: face ~67 px
/// wide, bright line on the face edge, darker line 3-6 px inside. Relative
/// because the panel is translucent: the scene behind it shifts absolute
/// levels by 10+ while line and face shift together.
pub fn slot_side_contrast(img: &Image, c: Rect) -> (f64, f64) {
    let sx = c.w as f64 / 86.0;
    let sy = c.h as f64 / 63.0;
    let ox = |v: f64| (v * sx + 0.5) as i32;
    let face_w = ox(67.0);
    let (y0, y1) = (c.y + (15.0 * sy + 0.5) as i32, c.y + (45.0 * sy + 0.5) as i32);
    let col = |x: i32| -> f64 {
        if x < 0 || x >= img.width as i32 {
            return 0.0;
        }
        let mut s = 0.0;
        for y in y0..=y1 {
            if y >= 0 && y < img.height as i32 {
                s += lum(img.px(x as u32, y as u32));
            }
        }
        s / (y1 - y0 + 1) as f64
    };
    let peak = |x: i32| (-1..=1).map(|d| col(x + d)).fold(0.0, f64::max);
    let inner = |f: &dyn Fn(i32) -> i32| (3..=5).map(|d| col(f(ox(d as f64)))).sum::<f64>() / 3.0;
    let left = peak(c.x) - inner(&|d| c.x + d);
    let right = peak(c.x + face_w) - inner(&|d| c.x + face_w - d);
    (left, right)
}

/// Slots whose frame lines are not visible. Measured live: clean sides
/// 18-27 in shade and sunlight; under a hover tooltip every covered slot
/// had a side at -87..15 or 36..84.
pub fn obscured_slots(img: &Image, g: &Grid) -> usize {
    (0..g.cells())
        .filter(|&i| {
            let (l, r) = slot_side_contrast(img, g.cell(i));
            let ok = |v: f64| (8.0..=34.0).contains(&v);
            !(ok(l) && ok(r))
        })
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    const G: Grid = Grid { x0: 11, y0: 10, cell_w: 86, cell_h: 63, cols: 4, rows: 7 };

    fn fill(img: &mut Image, r: Rect, rgb: [u8; 3]) {
        for y in r.y..r.y + r.h {
            for x in r.x..r.x + r.w {
                let i = (y as usize * img.width as usize + x as usize) * 4;
                img.bgra[i..i + 4].copy_from_slice(&[rgb[2], rgb[1], rgb[0], 255]);
            }
        }
    }

    fn icon(img: &mut Image, r: Rect) {
        for y in r.y..r.y + r.h {
            for x in r.x..r.x + r.w {
                let odd = (x + y) % 2 == 1;
                fill(img, Rect { x, y, w: 1, h: 1 }, if odd { [200, 90, 20] } else { [60, 140, 160] });
            }
        }
    }

    /// Flat slot background with frame lines, as measured: ~52 over ~37.
    fn empty_pack() -> Image {
        let mut img = Image::new(360, 470);
        fill(&mut img, Rect { x: 0, y: 0, w: 360, h: 470 }, [37, 37, 37]);
        for i in 0..28 {
            let c = G.cell(i);
            fill(&mut img, Rect { x: c.x, y: c.y, w: 1, h: 58 }, [52, 52, 52]);
            fill(&mut img, Rect { x: c.x + 67, y: c.y, w: 1, h: 58 }, [52, 52, 52]);
        }
        img
    }

    #[test]
    fn occupancy_and_guard() {
        let mut img = empty_pack();
        assert_eq!(count_occupied(&img, &G, 8.0), 0);
        assert_eq!(obscured_slots(&img, &G), 0);
        for i in [0, 1, 5, 27] {
            icon(&mut img, inset(G.cell(i), 0.3));
        }
        assert_eq!(count_occupied(&img, &G, 8.0), 4);
        assert_eq!(obscured_slots(&img, &G), 0);
        // a tooltip: dark body over slots 5-7, 9-11
        let c = G.cell(5);
        fill(&mut img, Rect { x: c.x - 5, y: c.y + 5, w: 250, h: 110 }, [22, 22, 22]);
        assert!(obscured_slots(&img, &G) > 0);
    }

    #[test]
    fn ink_ignores_parchment() {
        let mut img = empty_pack();
        let c = G.cell(1);
        fill(&mut img, Rect { x: c.x + 3, y: c.y + 3, w: 12, h: 10 }, [230, 230, 40]);
        assert_eq!(stack_ink(&img, &G, 1), 120);
        let c = G.cell(2);
        fill(&mut img, Rect { x: c.x + 2, y: c.y + 2, w: 30, h: 15 }, [160, 144, 96]);
        assert_eq!(stack_ink(&img, &G, 2), 0);
    }

    #[test]
    fn colour_box_and_diff() {
        let mut a = Image::new(10, 10);
        fill(&mut a, Rect { x: 0, y: 0, w: 10, h: 10 }, [200, 30, 30]);
        fill(&mut a, Rect { x: 0, y: 0, w: 5, h: 4 }, [240, 140, 40]);
        assert_eq!(colour_pixels(&a, [150, 80, 0], [255, 200, 90]), 20);
        let b = a.clone();
        assert_eq!(mean_abs_diff(&a, &b), Some(0.0));
        assert_eq!(mean_abs_diff(&a, &Image::new(3, 3)), None);
    }

    #[test]
    fn blue_signature() {
        let mut img = empty_pack();
        fill(&mut img, inset(G.cell(0), 0.2), [40, 120, 200]); // blue urn
        fill(&mut img, inset(G.cell(1), 0.2), [200, 120, 40]); // brown fish
        assert_eq!(count_by_colour(&img, &G, 40.0, 0.0, 0.3), 1);
        assert_eq!(count_by_colour(&img, &G, 40.0, 60.0, 0.3), 1);
    }
}
