//! C ABI for the C++ analyzer. See include/chatocr_ffi.h for the C declarations;
//! keep the two in sync.

use std::ffi::{CStr, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};

use crate::chat::{ChatReader, ThievingState, classify};
use crate::image::Image;
use crate::ocr_types::OcrLine;
use crate::ppocr::{PpOcr, Size};

enum Engine {
    PpOcr(PpOcr),
    #[cfg(windows)]
    Windows(crate::ocr::WinOcr),
}

impl Engine {
    fn open(engine: &str, device: &str) -> Result<Self, String> {
        match engine {
            #[cfg(windows)]
            "winocr" => crate::ocr::WinOcr::new("en-US").map(Self::Windows),
            e => {
                let size: Size = e
                    .strip_prefix("ppocr-")
                    .ok_or_else(|| format!("unknown engine '{e}' (ppocr-tiny|ppocr-small|ppocr-medium|winocr)"))?
                    .parse()?;
                PpOcr::new(size, device.parse()?).map(Self::PpOcr)
            }
        }
    }

    fn recognize(&self, img: &Image) -> Result<Vec<OcrLine>, String> {
        match self {
            Self::PpOcr(e) => e.recognize(img),
            #[cfg(windows)]
            Self::Windows(e) => e.recognize(img),
        }
    }
}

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
