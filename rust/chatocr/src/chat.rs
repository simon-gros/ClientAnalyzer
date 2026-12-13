//! Chat reading: split timestamps, deduplicate lines across polls, and
//! classify thieving-relevant messages. Port of screen-watcher's ChatReader
//! plus the thieving profile's verified chat patterns.

use std::collections::{HashMap, VecDeque};
use std::sync::LazyLock;

use regex::Regex;

use crate::ocr_types::OcrLine;
use crate::text::similarity;

/// One newly observed chat line.
#[derive(Clone, Debug, PartialEq)]
pub struct ChatLine {
    pub text: String,
    /// In-game clock, seconds since midnight, when the "[HH:MM:SS]" prefix read cleanly.
    pub stamp: Option<u32>,
    /// Message without the timestamp.
    pub body: String,
    /// Dedup key: stamp digits + lowercase alphanumerics of the body.
    pub key: String,
}

static STAMP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*[\[(|]?\s*(\d{1,2})\s*[:.]\s*(\d{2})\s*[:.]\s*(\d{2})\s*[\])|1]?\s*(.*)$").unwrap());

/// Split "[21:36:52] message" into (seconds-of-day, message). Tolerates the
/// OCR slips seen in the benchmark: "." for ":", "1"/"|" for "]", missing space.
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

/// Lowercase alphanumerics only, as screen-watcher's `norm_line`: OCR spacing
/// and punctuation noise must not make one chat line look like two.
pub fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

pub struct ChatReader {
    /// Most copies of each key seen on one screen. Identical lines with the
    /// same stamp are real repeats (two coin drops in one second), so the
    /// count, not mere presence, decides what is new.
    seen: HashMap<String, usize>,
    recent: VecDeque<(Option<u32>, String)>,
    primed: bool,
    /// Lines whose box starts this close to the region's top edge are
    /// half-scrolled-off and OCR as garbage ("coinsnave beenadded"); skip them.
    pub clip_top_px: f32,
    pub min_key_len: usize,
    pub max_seen: usize,
    /// Body similarity at or above this, with the same stamp, is the same line
    /// read differently - screen-watcher's 0.90 variant suppression.
    pub similarity: f64,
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
        }
    }
}

impl ChatReader {
    fn is_variant(&self, stamp: Option<u32>, body: &str) -> bool {
        self.recent.iter().any(|(s, b)| {
            // A different timestamp is a different event, however similar
            // the wording: catches a second apart differ only by their stamp.
            if stamp.is_some() && s.is_some() && stamp != *s {
                return false;
            }
            similarity(body, b) >= self.similarity
        })
    }

    /// New lines this poll, oldest first. The first call only primes: the
    /// scrollback already on screen is history, not new events (the bug that
    /// kept screen-watcher's coin counter at zero ran the other way round).
    pub fn read(&mut self, lines: &[OcrLine]) -> Vec<ChatLine> {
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
                continue; // this copy was already reported on an earlier poll
            }
            // A first sighting that is only an OCR variant of a recent line
            // is the same line read differently, not a new event.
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
            // Keep what is still on screen so it cannot re-fire.
            self.seen = on_screen;
        }
        self.primed = true;
        fresh
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ChatEvent {
    Pickpocket,
    Camouflage,
    Coins(u64),
    Stunned,
    StunAvoided,
    TargetAlerted,
    LevelUp,
    Other,
}

static RE_STUN_AVOIDED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)nimbly avoid|avoid(ed)? getting stunned|resist(ed)? the stun|shrug(ged)? off the stun").unwrap()
});
static RE_STUNNED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)you'?ve been stunned|you have been stunned|you are stunned|you'?re stunned").unwrap());
static RE_ALERTED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)aware of your presence|becomes? aware").unwrap());
static RE_COINS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(\d[\d,]*)\s*coins have been added to your money pouch").unwrap());
static RE_PICK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)you pick the target'?s pocket").unwrap());
static RE_CAMO: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)camouflage outfit keeps you hidden").unwrap());
static RE_LEVEL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)advanced\s+(an?|\d+)\s+\w+\s+levels?|you'?ve\s+reached\s+level\s+\d+|\blevel is now \d+|now a?\s*combat level \d+")
        .unwrap()
});

/// Classify one message body. Patterns are the thieving profile's, verified
/// against live chat upstream; avoided stuns are checked before stuns.
/// Matching also runs on a single-spaced, then space-free, copy: the
/// benchmark showed PP-OCR occasionally merging words ("You pickthe").
pub fn classify(body: &str) -> ChatEvent {
    let spaced = body.split_whitespace().collect::<Vec<_>>().join(" ");
    match classify_exact(&spaced) {
        ChatEvent::Other => classify_squashed(&spaced),
        ev => ev,
    }
}

static RE_SQUASHED: LazyLock<[(Regex, ChatEvent); 5]> = LazyLock::new(|| {
    let r = |p: &str| Regex::new(p).unwrap();
    [
        (r(r"(?i)nimblyavoid|avoid(ed)?gettingstunned|resist(ed)?thestun"), ChatEvent::StunAvoided),
        (r(r"(?i)you'?vebeenstunned|youhavebeenstunned|youarestunned"), ChatEvent::Stunned),
        (r(r"(?i)awareofyourpresence"), ChatEvent::TargetAlerted),
        (r(r"(?i)youpickthetarget'?spocket"), ChatEvent::Pickpocket),
        (r(r"(?i)camouflageoutfitkeepsyouhidden"), ChatEvent::Camouflage),
    ]
});
static RE_COINS_SQUASHED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(\d[\d,]*)coinshavebeenaddedtoyourmoneypouch").unwrap());

fn classify_squashed(body: &str) -> ChatEvent {
    let s: String = body.chars().filter(|c| !c.is_whitespace()).collect();
    if let Some(c) = RE_COINS_SQUASHED.captures(&s) {
        return c[1].replace(',', "").parse().map(ChatEvent::Coins).unwrap_or(ChatEvent::Other);
    }
    RE_SQUASHED.iter().find(|(re, _)| re.is_match(&s)).map_or(ChatEvent::Other, |(_, ev)| ev.clone())
}

fn classify_exact(body: &str) -> ChatEvent {
    if RE_STUN_AVOIDED.is_match(body) {
        ChatEvent::StunAvoided
    } else if RE_STUNNED.is_match(body) {
        ChatEvent::Stunned
    } else if RE_ALERTED.is_match(body) {
        ChatEvent::TargetAlerted
    } else if let Some(c) = RE_COINS.captures(body) {
        c[1].replace(',', "").parse().map(ChatEvent::Coins).unwrap_or(ChatEvent::Other)
    } else if RE_PICK.is_match(body) {
        ChatEvent::Pickpocket
    } else if RE_CAMO.is_match(body) {
        ChatEvent::Camouflage
    } else if RE_LEVEL.is_match(body) {
        ChatEvent::LevelUp
    } else {
        ChatEvent::Other
    }
}

/// Running thieving state built from chat events. Times are caller seconds
/// (any monotonic clock).
#[derive(Clone, Debug, Default)]
pub struct ThievingState {
    pub pickpockets: u64,
    pub coins: u64,
    pub stuns: u32,
    pub level_ups: u32,
    pub last_stun: Option<f64>,
    pub last_alert: Option<f64>,
    pub last_activity: Option<f64>,
}

/// A stun lasts 5 game ticks of 0.6 s (RuneScape Wiki).
pub const STUN_SECONDS: f64 = 3.0;

impl ThievingState {
    pub fn apply(&mut self, ev: &ChatEvent, now: f64) {
        match ev {
            ChatEvent::Pickpocket => {
                self.pickpockets += 1;
                self.last_activity = Some(now);
            }
            ChatEvent::Camouflage => self.last_activity = Some(now),
            ChatEvent::Coins(n) => {
                self.coins += n;
                self.last_activity = Some(now);
            }
            ChatEvent::Stunned => {
                self.stuns += 1;
                self.last_stun = Some(now);
            }
            ChatEvent::TargetAlerted => self.last_alert = Some(now),
            ChatEvent::LevelUp => self.level_ups += 1,
            ChatEvent::StunAvoided | ChatEvent::Other => {}
        }
    }

    /// Seconds of stun left, measured from when the stun line was first read
    /// (so it can overstate by up to one poll interval plus OCR time).
    pub fn stun_remaining(&self, now: f64) -> f64 {
        self.last_stun.map_or(0.0, |t| (STUN_SECONDS - (now - t)).max(0.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str, top: f32) -> OcrLine {
        OcrLine { text: text.into(), top, height: 18.0, confidence: None }
    }

    #[test]
    fn stamps_tolerate_ocr_slips() {
        assert_eq!(split_stamp("[21:36:52] You pick").0, Some(21 * 3600 + 36 * 60 + 52));
        assert_eq!(split_stamp("[21:36:52]You pick").1, "You pick");
        assert_eq!(split_stamp("[21:36.32]You pick").0, Some(21 * 3600 + 36 * 60 + 32));
        assert_eq!(split_stamp("[21:22:381455 coins").1, "455 coins");
        assert_eq!(split_stamp("[21:22:41 ] You").0, Some(21 * 3600 + 22 * 60 + 41));
        assert_eq!(split_stamp("no stamp here").0, None);
        assert_eq!(split_stamp("[25:99:99] bad").0, None);
    }

    #[test]
    fn reader_primes_then_emits_only_new_lines() {
        let mut r = ChatReader::default();
        let screen1 = [line("[21:36:50] You pick the target's pocket.", 20.0)];
        assert!(r.read(&screen1).is_empty(), "first poll primes");
        let screen2 = [
            line("[21:36:50] You pick the target's pocket.", 10.0),
            line("[21:36:52] You pick the target's pocket.", 30.0),
            line("[21:36:52] 455 coins have been added to your money pouch.", 50.0),
        ];
        let fresh = r.read(&screen2);
        assert_eq!(fresh.len(), 2);
        assert_eq!(fresh[1].body, "455 coins have been added to your money pouch.");
        assert!(r.read(&screen2).is_empty(), "same screen again: nothing new");
    }

    #[test]
    fn reader_skips_clipped_top_line() {
        let mut r = ChatReader::default();
        r.read(&[]);
        let fresh = r.read(&[
            line("[21:22.31]455 coinsnave beenadded toyourmoneypouch.", 1.0),
            line("[21:22:32] 455 coins have been added to your money pouch.", 20.0),
        ]);
        assert_eq!(fresh.len(), 1);
        assert_eq!(fresh[0].stamp, Some(21 * 3600 + 22 * 60 + 32));
    }

    #[test]
    fn ocr_variant_on_a_later_poll_is_not_a_new_line() {
        // Same line, re-read differently on the next poll: spacing and
        // punctuation normalise away; a one-letter slip is caught by
        // similarity because the stamp matches.
        let mut r = ChatReader::default();
        r.read(&[]);
        assert_eq!(r.read(&[line("[21:22:32] 455 coins have been added to your money pouch.", 20.0)]).len(), 1);
        assert!(r.read(&[line("[21:22:32]455 coins have been added to yourmoney pouch", 20.0)]).is_empty());
        assert!(r.read(&[line("[21:22:32] 455 coins have been aded to your money pouch.", 20.0)]).is_empty());
    }

    #[test]
    fn repeated_lines_with_different_stamps_both_count() {
        let mut r = ChatReader::default();
        r.read(&[]);
        let fresh = r.read(&[
            line("[21:22:54] 455 coins have been added to your money pouch.", 20.0),
            line("[21:22:55] 455 coins have been added to your money pouch.", 40.0),
        ]);
        assert_eq!(fresh.len(), 2);
    }

    #[test]
    fn identical_lines_in_one_second_both_count_once() {
        let mut r = ChatReader::default();
        r.read(&[]);
        let c = "[21:37:19] 455 coins have been added to your money pouch.";
        let p = "[21:37:19] You pick the target's pocket.";
        let first = r.read(&[line(p, 10.0), line(c, 30.0), line(c, 50.0)]);
        assert_eq!(first.len(), 3, "both coin copies are real");
        // Next poll: scrolled up one line, nothing new.
        assert!(r.read(&[line(c, 10.0), line(c, 30.0)]).is_empty());
        // Top copy scrolled off: still nothing new.
        assert!(r.read(&[line(c, 30.0)]).is_empty());
    }

    #[test]
    fn merged_words_still_classify() {
        assert_eq!(classify("You pickthe target's pocket."), ChatEvent::Pickpocket);
        assert_eq!(classify("455 coins have been added to yourmoney pouch."), ChatEvent::Coins(455));
        assert_eq!(classify("You'vebeen stunned."), ChatEvent::Stunned);
        assert_eq!(classify("You need level 75 Attack"), ChatEvent::Other);
    }

    #[test]
    fn classify_thieving_lines() {
        assert_eq!(classify("You pick the target's pocket."), ChatEvent::Pickpocket);
        assert_eq!(classify("455 coins have been added to your money pouch."), ChatEvent::Coins(455));
        assert_eq!(classify("93,100 coins have been added to your money pouch."), ChatEvent::Coins(93_100));
        assert_eq!(classify("You've been stunned."), ChatEvent::Stunned);
        assert_eq!(classify("You nimbly avoid getting stunned."), ChatEvent::StunAvoided);
        assert_eq!(classify("Your pickpocket target becomes aware of your presence."), ChatEvent::TargetAlerted);
        assert_eq!(classify("Your camouflage outfit keeps you hidden and you steal addition"), ChatEvent::Camouflage);
        assert_eq!(classify("Congratulations, you've just advanced a Thieving level."), ChatEvent::LevelUp);
        assert_eq!(classify("You need level 75 Attack to wield this."), ChatEvent::Other);
        assert_eq!(classify("You fail to steal from the target."), ChatEvent::Other);
    }

    #[test]
    fn stun_timer() {
        let mut s = ThievingState::default();
        s.apply(&ChatEvent::Stunned, 100.0);
        assert!((s.stun_remaining(101.0) - 2.0).abs() < 1e-9);
        assert_eq!(s.stun_remaining(104.0), 0.0);
        s.apply(&ChatEvent::Coins(455), 100.0);
        s.apply(&ChatEvent::Coins(455), 101.0);
        assert_eq!(s.coins, 910);
    }
}
