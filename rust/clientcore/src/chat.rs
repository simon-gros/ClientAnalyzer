//! Line reading for chat-like regions: split timestamps, join wrapped lines,
//! and report each line once across polls. Port of screen-watcher's
//! ChatReader, with count-based dedup so identical lines in the same second
//! are both reported.

use std::collections::{HashMap, VecDeque};
use std::sync::LazyLock;

use regex::Regex;

use crate::ocr_types::OcrLine;
use crate::text::similarity;

/// One newly observed line.
#[derive(Clone, Debug, PartialEq)]
pub struct ChatLine {
    pub text: String,
    /// In-game clock, seconds since midnight, when a "[HH:MM:SS]" prefix read cleanly.
    pub stamp: Option<u32>,
    /// Message without the timestamp.
    pub body: String,
    pub key: String,
}

static STAMP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*[\[(|]?\s*(\d{1,2})\s*[:.]\s*(\d{2})\s*[:.]\s*(\d{2})(?:1|\s*[\])|])?\s*(.*)$").unwrap());

/// Split "[21:36:52] message" into (seconds-of-day, message). Tolerates the
/// OCR slips seen in the benchmark: "." for ":", "1"/"|" for "]", no space.
pub fn split_stamp(line: &str) -> (Option<u32>, String) {
    if let Some(c) = STAMP.captures(line) {
        let n = |i: usize| c[i].parse::<u32>().unwrap_or(99);
        let (h, m, s) = (n(1), n(2), n(3));
        if h < 24 && m < 60 && s < 60 {
            return (Some(h * 3600 + m * 60 + s), c[4].trim().to_string());
        }
    }
    (None, line.trim().to_string())
}

/// Lowercase alphanumerics only, as screen-watcher's `norm_line`.
pub fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// RS3 wraps a long message onto a second line without a timestamp. Join
/// such continuations to the stamped line above (`join_wrapped_lines`).
pub fn join_wrapped(lines: &[OcrLine]) -> Vec<OcrLine> {
    let mut out: Vec<OcrLine> = Vec::new();
    for l in lines {
        let stamped = split_stamp(&l.text).0.is_some();
        match out.last_mut() {
            Some(prev) if !stamped && split_stamp(&prev.text).0.is_some() => {
                prev.text = format!("{} {}", prev.text, l.text.trim());
                prev.height = (l.top + l.height) - prev.top;
            }
            _ => out.push(l.clone()),
        }
    }
    out
}

pub struct ChatReader {
    /// Most copies of each key seen on one screen: identical lines with the
    /// same stamp are real repeats (two coin drops in one second).
    seen: HashMap<String, usize>,
    recent: VecDeque<(Option<u32>, String)>,
    primed: bool,
    /// Lines starting this close to the region top are half-scrolled-off.
    pub clip_top_px: f32,
    pub min_key_len: usize,
    pub max_seen: usize,
    /// Same-stamp body similarity treated as the same line read differently.
    pub similarity: f64,
    pub join_wrapped: bool,
}

impl Default for ChatReader {
    fn default() -> Self {
        Self {
            seen: HashMap::new(),
            recent: VecDeque::new(),
            primed: false,
            clip_top_px: 4.0,
            min_key_len: 8,
            max_seen: 400,
            similarity: 0.90,
            join_wrapped: true,
        }
    }
}

impl ChatReader {
    pub fn primed(&self) -> bool {
        self.primed
    }

    fn is_variant(&self, stamp: Option<u32>, body: &str) -> bool {
        self.recent.iter().any(|(s, b)| {
            if stamp.is_some() && s.is_some() && stamp != *s {
                return false; // different second, different event
            }
            similarity(body, b) >= self.similarity
        })
    }

    /// New lines this poll, oldest first. The first call only primes: the
    /// scrollback already on screen is history, not new events.
    pub fn read(&mut self, lines: &[OcrLine]) -> Vec<ChatLine> {
        let joined;
        let lines = if self.join_wrapped {
            joined = join_wrapped(lines);
            &joined[..]
        } else {
            lines
        };
        let mut fresh = Vec::new();
        let mut on_screen: HashMap<String, usize> = HashMap::new();
        for l in lines {
            if l.top < self.clip_top_px {
                continue;
            }
            let (stamp, body) = split_stamp(&l.text);
            let nbody = norm(&body);
            if nbody.len() < self.min_key_len {
                continue;
            }
            let key = format!("{}{}", stamp.map(|s| s.to_string()).unwrap_or_default(), nbody);
            let nth = {
                let c = on_screen.entry(key.clone()).or_insert(0);
                *c += 1;
                *c
            };
            let known = self.seen.get(&key).copied().unwrap_or(0);
            if nth <= known {
                continue;
            }
            if known == 0 && nth == 1 && self.primed && self.is_variant(stamp, &nbody) {
                continue;
            }
            if nth == 1 {
                self.recent.push_back((stamp, nbody));
                if self.recent.len() > 60 {
                    self.recent.drain(..30);
                }
            }
            if self.primed {
                fresh.push(ChatLine { text: l.text.clone(), stamp, body, key });
            }
        }
        for (k, n) in &on_screen {
            let e = self.seen.entry(k.clone()).or_insert(0);
            *e = (*e).max(*n);
        }
        if self.seen.len() > self.max_seen {
            self.seen = on_screen;
        }
        self.primed = true;
        fresh
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str, top: f32) -> OcrLine {
        OcrLine { text: text.into(), top, height: 18.0, left: 0.0, confidence: None }
    }

    #[test]
    fn stamps_tolerate_ocr_slips() {
        assert_eq!(split_stamp("[21:36:52] You pick").0, Some(21 * 3600 + 36 * 60 + 52));
        assert_eq!(split_stamp("[21:36:52]You pick").1, "You pick");
        assert_eq!(split_stamp("[21:36.32]You pick").0, Some(21 * 3600 + 36 * 60 + 32));
        assert_eq!(split_stamp("[21:22:381455 coins").1, "455 coins");
        assert_eq!(split_stamp("no stamp here").0, None);
        assert_eq!(split_stamp("[25:99:99] bad").0, None);
    }

    #[test]
    fn spaced_and_merged_thieving_lines_deduplicate_against_clean_reads() {
        let mut r = ChatReader::default();
        r.read(&[]);
        let fresh = r.read(&[
            line("[01 :44:081455 coins have been added to your money pouch.", 20.0),
            line("[01 :44:10] You pick the target's pocket.", 40.0),
        ]);
        assert_eq!(fresh.len(), 2);
        assert_eq!(fresh[0].body, "455 coins have been added to your money pouch.");
        assert_eq!(fresh[1].body, "You pick the target's pocket.");
        assert!(r.read(&[
            line("[01:44:08] 455 coins have been added to your money pouch.", 20.0),
            line("[01:44:10] You pick the target's pocket.", 40.0),
        ]).is_empty());
        assert_eq!(split_stamp("[01:44:08 1455 coins").1, "1455 coins");
    }

    #[test]
    fn primes_then_reports_new_lines_once() {
        let mut r = ChatReader::default();
        assert!(r.read(&[line("[21:36:50] You pick the target's pocket.", 20.0)]).is_empty());
        let screen = [
            line("[21:36:50] You pick the target's pocket.", 10.0),
            line("[21:36:52] You pick the target's pocket.", 30.0),
            line("[21:36:52] 455 coins have been added to your money pouch.", 50.0),
        ];
        assert_eq!(r.read(&screen).len(), 2);
        assert!(r.read(&screen).is_empty());
    }

    #[test]
    fn identical_lines_in_one_second_both_count_once() {
        let mut r = ChatReader::default();
        r.read(&[]);
        let c = "[21:37:19] 455 coins have been added to your money pouch.";
        assert_eq!(r.read(&[line("[21:37:19] You pick the target's pocket.", 10.0), line(c, 30.0), line(c, 50.0)]).len(), 3);
        assert!(r.read(&[line(c, 10.0), line(c, 30.0)]).is_empty());
        assert!(r.read(&[line(c, 30.0)]).is_empty());
    }

    #[test]
    fn skips_clipped_top_line_and_later_variants() {
        let mut r = ChatReader::default();
        r.read(&[]);
        let fresh = r.read(&[
            line("[21:22.31]455 coinsnave beenadded toyourmoneypouch.", 1.0),
            line("[21:22:32] 455 coins have been added to your money pouch.", 20.0),
        ]);
        assert_eq!(fresh.len(), 1);
        assert!(r.read(&[line("[21:22:32] 455 coins have been aded to your money pouch.", 20.0)]).is_empty());
    }

    #[test]
    fn joins_wrapped_continuation() {
        let mut r = ChatReader::default();
        r.read(&[]);
        let fresh = r.read(&[
            line("[21:40:00] You receive: 3 x Crystal key and some very long", 20.0),
            line("item name that wraps", 40.0),
        ]);
        assert_eq!(fresh.len(), 1);
        assert!(fresh[0].body.ends_with("item name that wraps"));
    }
}
