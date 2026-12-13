//! C ABI for the C++ host. Declarations: include/clientcore.h - keep in sync.
//!
//! Calls that produce text store it in the handle; fetch it with
//! cc_output(), which returns the full length so the caller can retry
//! with a bigger buffer. Output is UTF-8 lines of tab-separated fields.

use std::ffi::{CStr, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use crate::engine::{Engine, Options};
use crate::image::Image;

pub struct CcEngine {
    engine: Engine,
    output: String,
    error: String,
    reported: usize,
}

fn clean(s: &str) -> String {
    s.replace(['\t', '\n', '\r'], " ")
}

fn cstr<'a>(p: *const c_char) -> Option<&'a str> {
    if p.is_null() {
        return None;
    }
    // SAFETY: caller passes a NUL-terminated string.
    unsafe { CStr::from_ptr(p) }.to_str().ok()
}

fn copy_out(buf: *mut c_char, len: usize, s: &str) -> usize {
    if !buf.is_null() && len > 0 {
        let n = s.len().min(len - 1);
        // SAFETY: caller guarantees `len` writable bytes at `buf`.
        unsafe {
            std::ptr::copy_nonoverlapping(s.as_ptr(), buf.cast::<u8>(), n);
            *buf.add(n) = 0;
        }
    }
    s.len()
}

fn with<F: FnOnce(&mut CcEngine) -> Result<(), String>>(h: *mut CcEngine, f: F) -> i32 {
    if h.is_null() {
        return -1;
    }
    // SAFETY: handle from cc_open, used from one thread at a time.
    let cc = unsafe { &mut *h };
    match catch_unwind(AssertUnwindSafe(|| f(cc))) {
        Ok(Ok(())) => 0,
        Ok(Err(e)) => {
            cc.error = e;
            -1
        }
        Err(_) => {
            cc.error = "internal panic".into();
            -1
        }
    }
}

/// Load a profile. options: "ocr=ppocr-small;device=cpu;allow_uncalibrated=1;state_dir=state".
/// Returns null on failure with the reason in `err`.
#[unsafe(no_mangle)]
pub extern "C" fn cc_open(profile: *const c_char, options: *const c_char, err: *mut c_char, err_len: usize) -> *mut CcEngine {
    let r = catch_unwind(|| -> Result<Engine, String> {
        let path = cstr(profile).ok_or("profile path missing")?;
        let opts = Options::parse(cstr(options).unwrap_or(""))?;
        Engine::load(Path::new(path), &opts)
    });
    match r {
        Ok(Ok(engine)) => Box::into_raw(Box::new(CcEngine { reported: engine.warnings.len(), engine, output: String::new(), error: String::new() })),
        Ok(Err(e)) => {
            copy_out(err, err_len, &e);
            std::ptr::null_mut()
        }
        Err(_) => {
            copy_out(err, err_len, "internal panic while loading the profile");
            std::ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn cc_close(h: *mut CcEngine) {
    if !h.is_null() {
        // SAFETY: from cc_open, not used again.
        drop(unsafe { Box::from_raw(h) });
    }
}

/// Copy the last output into `buf`; returns its full length in bytes.
#[unsafe(no_mangle)]
pub extern "C" fn cc_output(h: *mut CcEngine, buf: *mut c_char, len: usize) -> usize {
    if h.is_null() {
        return 0;
    }
    // SAFETY: valid handle.
    copy_out(buf, len, &unsafe { &*h }.output)
}

/// Copy the last error message into `buf`; returns its full length.
#[unsafe(no_mangle)]
pub extern "C" fn cc_error(h: *mut CcEngine, buf: *mut c_char, len: usize) -> usize {
    if h.is_null() {
        return 0;
    }
    // SAFETY: valid handle.
    copy_out(buf, len, &unsafe { &*h }.error)
}

/// Profile summary into the output: "name", "game", "type", "exe", "class",
/// "title", "interval", "ocr" lines, then "region\t<name>\t<mode>\t<calibrated>"
/// and "warning\t<text>" lines.
#[unsafe(no_mangle)]
pub extern "C" fn cc_info(h: *mut CcEngine) -> i32 {
    with(h, |cc| {
        let e = &cc.engine;
        let p = &e.profile;
        let mut o = String::new();
        for (k, v) in [
            ("name", p.name.as_str()),
            ("game", &p.game),
            ("type", &p.profile_type),
            ("exe", &p.window.exe),
            ("class", &p.window.class),
            ("title", &p.window.title),
        ] {
            o += &format!("{k}\t{}\n", clean(v));
        }
        o += &format!("interval\t{}\n", p.interval);
        o += &format!("rules\t{}\t{}\n", p.rules.len(), p.rules.iter().filter(|r| r.enabled).count());
        for (name, mode) in &e.modes {
            let cal = p.regions.get(name).is_none_or(|r| r.calibrated);
            o += &format!("region\t{name}\t{mode:?}\t{}\n", u8::from(cal));
        }
        for w in &e.warnings {
            o += &format!("warning\t{}\n", clean(w));
        }
        cc.output = o;
        Ok(())
    })
}

/// Regions to capture for a `w` x `h` client: "<name>\t<x>\t<y>\t<w>\t<h>" lines.
#[unsafe(no_mangle)]
pub extern "C" fn cc_regions(h: *mut CcEngine, w: i32, hh: i32) -> i32 {
    with(h, |cc| {
        cc.output = cc
            .engine
            .regions(w, hh)
            .into_iter()
            .map(|(n, r)| format!("{n}\t{}\t{}\t{}\t{}\n", r.x, r.y, r.w, r.h))
            .collect();
        Ok(())
    })
}

/// Hand over one captured region (top-down BGRA rows of `stride` bytes).
#[unsafe(no_mangle)]
pub extern "C" fn cc_set_frame(h: *mut CcEngine, region: *const c_char, bgra: *const u8, w: u32, hh: u32, stride: usize) -> i32 {
    with(h, |cc| {
        let name = cstr(region).ok_or("region name missing")?;
        if bgra.is_null() || hh == 0 || w == 0 || stride < w as usize * 4 || stride > isize::MAX as usize / hh as usize {
            return Err("empty frame".into());
        }
        // SAFETY: caller guarantees stride*height readable bytes.
        let data = unsafe { std::slice::from_raw_parts(bgra, stride * hh as usize) };
        let img = Image::from_bgra(w, hh, stride, data).ok_or("bad frame dimensions")?;
        cc.engine.set_frame(name, img);
        Ok(())
    })
}

/// Run one poll. Output lines:
///   alert\t<rule>\t<title>\t<body>\t<urgency>\t<sound>\t<timeout_ms>
///   line\t<region>\t<text>          (new OCR lines)
///   state\t<key>\t<value>
///   snapshot\t<ClientAnalyzer line>  (when the profile defines one)
///   error\t<text> / warning\t<text>
#[unsafe(no_mangle)]
pub extern "C" fn cc_step(h: *mut CcEngine, now: f64) -> i32 {
    with(h, |cc| {
        let warn_before = cc.reported;
        let s = cc.engine.step(now);
        let mut o = String::new();
        for w in &cc.engine.warnings[warn_before..] {
            o += &format!("warning\t{}\n", clean(w));
        }
        cc.reported = cc.engine.warnings.len();
        for a in &s.alerts {
            o += &format!(
                "alert\t{}\t{}\t{}\t{}\t{}\t{}\n",
                clean(&a.rule),
                clean(&a.title),
                clean(&a.body),
                a.urgency,
                clean(a.sound.as_deref().unwrap_or("")),
                a.timeout_ms
            );
        }
        for (region, text) in &s.lines {
            o += &format!("line\t{region}\t{}\n", clean(text));
        }
        for (k, v) in &s.state {
            o += &format!("state\t{k}\t{}\n", clean(v));
        }
        if let Some(snap) = &s.snapshot {
            o += &format!("snapshot\t{}\n", clean(snap));
        }
        for e in &s.errors {
            o += &format!("error\t{}\n", clean(e));
        }
        cc.output = o;
        Ok(())
    })
}
