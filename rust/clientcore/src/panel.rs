//! RuneMetrics panel search. Like Screen Watcher's layout scan, examine edge
//! strips rather than trusting client dimensions. Only numeric state crosses
//! the interface; never forward arbitrary text from a search crop.
use crate::OcrLine;
use crate::region::Rect;
use regex::Regex;
use std::collections::BTreeMap;
use std::sync::LazyLock;

#[derive(Debug, PartialEq)]
struct Reading {
    xp: u64,
    hourly: u64,
    eta: Option<String>,
    gain: Option<[u64; 3]>,
}

fn amount(s: &str) -> Option<u64> {
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:\d{1,3}(?:,\d{3})+|\d+)(?:\.\d{1,2})?[kmb]?$").unwrap()
    });
    if !NUMBER.is_match(s) {
        return None;
    }
    let clean = s.replace(',', "").to_ascii_lowercase();
    let (digits, scale) = match clean.as_bytes().last()? {
        b'k' => (&clean[..clean.len() - 1], 1e3),
        b'm' => (&clean[..clean.len() - 1], 1e6),
        b'b' => (&clean[..clean.len() - 1], 1e9),
        _ if clean.contains('.') => return None,
        _ => (clean.as_str(), 1.0),
    };
    let value = digits.parse::<f64>().ok()? * scale;
    (value <= 1e12).then_some(value.round() as u64)
}

fn parse(text: &str) -> Option<Reading> {
    static XP: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\bxp\s+xp\s*/\s*h(?:r)?\s+eta\b").unwrap());
    static GOLD: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\bgain\s+drops\s+gp\s*/\s*h(?:r)?\b").unwrap());
    static ETA: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:\d{1,4}h(?:\d{1,2}m)?|\d{1,3}m(?:\d{1,2}s)?|\d{1,2}s|\d{1,3}:\d\d:\d\d|--:--:--)$").unwrap()
    });
    let tail = &text[XP.find(text)?.end()..];
    let gold = GOLD.find(tail);
    let row = &tail[..gold.as_ref().map_or(tail.len(), |m| m.start())];
    let tokens: Vec<_> = row.split_whitespace().take(12).collect();
    // First row only: never sum multiple skills or confuse ETA digits with XP.
    let at = tokens.iter().position(|v| amount(v).is_some())?;
    let xp = amount(tokens[at])?;
    let hourly = amount(tokens.get(at + 1)?)?;
    let eta = *tokens.get(at + 2)?;
    // Windows OCR sometimes renders the h in 5h52m as 11. Never guess a
    // duration, but keep the numeric columns when the gold header corroborates them.
    let duration = ETA.is_match(eta).then(|| eta.to_string());
    if (duration.is_none() && (gold.is_none() || !eta.ends_with('m')))
        || xp > 6_000_000_000
        || hourly > 1_000_000_000
    {
        return None;
    }
    let gain = gold.and_then(|m| {
        let mut cols = tail[m.end()..].split_whitespace();
        Some([
            amount(cols.next()?)?,
            amount(cols.next()?)?,
            amount(cols.next()?)?,
        ])
    });
    Some(Reading {
        xp,
        hourly,
        eta: duration,
        gain,
    })
}

#[derive(Default)]
pub struct Panel {
    size: (i32, i32),
    index: usize,
    hits: u8,
    misses: u8,
    current: Rect,
    previous: Option<u64>,
    cooldown: u8,
}

impl Panel {
    pub fn region(&mut self, w: i32, h: i32, home: Rect) -> Option<Rect> {
        if self.size != (w, h) {
            *self = Self {
                size: (w, h),
                ..Self::default()
            };
        }
        if self.cooldown > 0 {
            self.cooldown -= 1;
            return None;
        }
        let mut boxes = vec![home];
        let stride = (home.h / 2).max(1);
        for y in (0..=h - home.h)
            .step_by(stride as usize)
            .chain(std::iter::once(h - home.h))
        {
            for x in [0, w - home.w] {
                let rect = Rect { x, y, ..home };
                if rect != home && boxes.last() != Some(&rect) {
                    boxes.push(rect);
                }
            }
        }
        self.index %= boxes.len();
        self.current = boxes[self.index];
        Some(self.current)
    }

    pub fn observe(&mut self, lines: &[OcrLine], state: &mut BTreeMap<String, String>) {
        let text = lines
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let Some(row) = parse(&text) else {
            self.misses = self.misses.saturating_add(1);
            if self.hits == 0 || self.misses >= 3 {
                self.index += 1;
                self.hits = 0;
                self.previous = None;
                self.cooldown = 1;
            }
            state.insert("panel.status".into(), "Searching".into());
            return;
        };
        self.misses = 0;
        // Require independent readings at the same position; a reset or
        // implausible jump needs confirming before being displayed.
        if self
            .previous
            .is_none_or(|last| row.xp < last || row.xp - last > 1_000_000)
        {
            self.hits = 0;
        }
        self.previous = Some(row.xp);
        self.hits = self.hits.saturating_add(1);
        if self.hits < 2 {
            state.insert("panel.status".into(), "Confirming".into());
            return;
        }
        state.insert(
            "panel.status".into(),
            format!("Detected at {}, {}", self.current.x, self.current.y),
        );
        state.insert("panel.xp".into(), row.xp.to_string());
        state.insert("panel.xp_hour".into(), row.hourly.to_string());
        if let Some(eta) = row.eta {
            state.insert("panel.eta".into(), eta);
        }
        if let Some(values) = row.gain {
            for (name, value) in ["gain", "drops", "gp_hour"].into_iter().zip(values) {
                state.insert(format!("panel.{name}"), value.to_string());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn separates_xp_from_money_and_rejects_bad_rows() {
        let s = parse("XP XP/h ETA 71,148 877,167 5h52m Gain Drops GP/h 1.25M 64 700K").unwrap();
        assert_eq!(s.eta.as_deref(), Some("5h52m"));
        assert!(
            parse("XP XP/h ETA 71,148 877,167 51152m Gain Drops GP/h 1 2 3")
                .unwrap()
                .eta
                .is_none()
        );
        assert_eq!(
            (s.xp, s.hourly, s.gain),
            (71148, 877167, Some([1250000, 64, 700000]))
        );
        for bad in [
            "Gain Drops GP/h 400 20 500",
            "XP XP/h ETA 11,22 500 1h",
            "XP XP/h ETA 12 23 Gain Drops GP/h 1 2 3",
            "XP XP/h ETA 1 2 3",
        ] {
            assert!(parse(bad).is_none());
        }
    }
    #[test]
    fn scans_edges_locks_and_restarts_after_resize() {
        let mut p = Panel::default();
        let mut s = BTreeMap::new();
        let home = Rect {
            x: 0,
            y: 0,
            w: 620,
            h: 400,
        };
        assert_eq!(p.region(1920, 1080, home), Some(home));
        p.observe(&[], &mut s);
        assert!(p.region(1920, 1080, home).is_none());
        let right = p.region(1920, 1080, home).unwrap();
        assert_eq!(right.x, 1300);
        let row = [OcrLine {
            text: "XP XP/h ETA 120 400 24m".into(),
            top: 1.,
            height: 12.,
            left: 0.,
            confidence: None,
        }];
        p.observe(&row, &mut s);
        assert!(!s.contains_key("panel.xp"));
        assert_eq!(p.region(1920, 1080, home), Some(right));
        p.observe(&row, &mut s);
        assert_eq!(s["panel.xp"], "120");
        assert_eq!(p.region(1600, 900, home), Some(home));
    }
}
