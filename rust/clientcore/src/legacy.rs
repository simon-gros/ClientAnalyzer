//! C ABI for the C++ analyzer. See include/chatocr_ffi.h for the C declarations;
//! keep the two in sync.

use std::ffi::{CStr, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};

use crate::chat::ChatReader;
use crate::image::Image;
use crate::ocr_engine::OcrEngine as Engine;
use regex::Regex;
use std::sync::LazyLock;

pub struct ChatOcr {
    engine: Engine,
    reader: ChatReader,
    state: ThievingState,
}

/// Mirrors `ChatOcrState` in chatocr_ffi.h. Negative ages mean "never".
#[repr(C)]
#[derive(Default)]
pub struct ChatOcrState {
    pub new_lines: u32,
    pub stuns: u32,
    pub level_ups: u32,
    pub pickpockets: u64,
    pub coins: u64,
    pub stun_remaining: f64,
    pub seconds_since_activity: f64,
    pub seconds_since_alert: f64,
    pub ocr_ms: f64,
}

fn write_c(buf: *mut c_char, len: usize, s: &str) {
    if buf.is_null() || len == 0 {
        return;
    }
    let bytes = s.as_bytes();
    let n = bytes.len().min(len - 1);
    // SAFETY: caller guarantees `buf` points to `len` writable bytes.
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), buf.cast::<u8>(), n);
        *buf.add(n) = 0;
    }
}

fn cstr<'a>(p: *const c_char, default: &'a str) -> &'a str {
    if p.is_null() {
        return default;
    }
    // SAFETY: caller passes a NUL-terminated string.
    unsafe { CStr::from_ptr(p) }.to_str().unwrap_or(default)
}

/// Open an engine: "ppocr-medium" (default), "ppocr-small", "ppocr-tiny" or
/// "winocr"; device "gpu" (DirectML, CPU fallback, default) or "cpu".
/// Returns null on failure with the reason in `err`.
#[unsafe(no_mangle)]
pub extern "C" fn chatocr_open(engine: *const c_char, device: *const c_char, err: *mut c_char, err_len: usize) -> *mut ChatOcr {
    let r = catch_unwind(|| Engine::open(cstr(engine, "ppocr-medium"), cstr(device, "gpu")));
    match r {
        Ok(Ok(engine)) => Box::into_raw(Box::new(ChatOcr { engine, reader: ChatReader::default(), state: ThievingState::default() })),
        Ok(Err(e)) => {
            write_c(err, err_len, &e);
            std::ptr::null_mut()
        }
        Err(_) => {
            write_c(err, err_len, "panic while opening the OCR engine");
            std::ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn chatocr_close(h: *mut ChatOcr) {
    if !h.is_null() {
        // SAFETY: `h` came from chatocr_open and is not used again.
        drop(unsafe { Box::from_raw(h) });
    }
}

/// OCR one chat-region frame (BGRA, top-down), update the running state and
/// write it to `out`. New lines this poll go to `lines` ('\n'-separated,
/// truncated to fit). `now` is the caller's monotonic clock in seconds.
/// Returns 0 on success, -1 on error (reason in `err`).
#[unsafe(no_mangle)]
pub extern "C" fn chatocr_process(
    h: *mut ChatOcr,
    bgra: *const u8,
    width: u32,
    height: u32,
    stride: usize,
    now: f64,
    out: *mut ChatOcrState,
    lines: *mut c_char,
    lines_len: usize,
    err: *mut c_char,
    err_len: usize,
) -> i32 {
    if h.is_null() || bgra.is_null() || out.is_null() || height == 0 {
        write_c(err, err_len, "null argument");
        return -1;
    }
    // SAFETY: caller guarantees a live handle and a stride*height buffer.
    let (co, data) = unsafe { (&mut *h, std::slice::from_raw_parts(bgra, stride * height as usize)) };
    let r = catch_unwind(AssertUnwindSafe(|| -> Result<(ChatOcrState, String), String> {
        let img = Image::from_bgra(width, height, stride, data).ok_or("bad frame dimensions")?;
        let t = std::time::Instant::now();
        let ocr_lines = co.engine.recognize(&img)?;
        let ocr_ms = t.elapsed().as_secs_f64() * 1000.0;
        let fresh = co.reader.read(&ocr_lines);
        for l in &fresh {
            co.state.apply(&classify(&l.body), now);
        }
        let s = &co.state;
        let age = |t: Option<f64>| t.map_or(-1.0, |t| now - t);
        Ok((
            ChatOcrState {
                new_lines: fresh.len() as u32,
                stuns: s.stuns,
                level_ups: s.level_ups,
                pickpockets: s.pickpockets,
                coins: s.coins,
                stun_remaining: s.stun_remaining(now),
                seconds_since_activity: age(s.last_activity),
                seconds_since_alert: age(s.last_alert),
                ocr_ms,
            },
            fresh.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n"),
        ))
    }));
    match r {
        Ok(Ok((state, text))) => {
            // SAFETY: checked non-null above.
            unsafe { *out = state };
            write_c(lines, lines_len, &text);
            0
        }
        Ok(Err(e)) => {
            write_c(err, err_len, &e);
            -1
        }
        Err(_) => {
            write_c(err, err_len, "panic during OCR");
            -1
        }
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
    LazyLock::new(|| Regex::new(r"(?i)^(\d[\d,]*)\s*coins have been added to your money pouch").unwrap());
static RE_PICK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^you pick the target'?s pocket\b").unwrap());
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
        (r(r"(?i)^youpickthetarget'?spocket\b"), ChatEvent::Pickpocket),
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

    #[test]
    fn merged_words_still_classify() {
        assert_eq!(classify("You pickthe target's pocket."), ChatEvent::Pickpocket);
        assert_eq!(classify("Alice: You pick the target's pocket."), ChatEvent::Other);
        assert_eq!(classify("Alice: 455 coins have been added to your money pouch."), ChatEvent::Other);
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
