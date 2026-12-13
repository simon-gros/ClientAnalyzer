//! clientcore - the game-agnostic analysis engine behind ClientAnalyzer.
//!
//! A JSON profile names a window, the regions to read and the rules that
//! turn readings into alerts (screen-watcher's 16 rule kinds). The engine
//! reads pixels and runs OCR; the C++ host only finds the window and
//! supplies captured frames. Read-only throughout: nothing here sends input.

pub mod chat;
pub mod engine;
pub mod ffi;
mod health;
pub mod layout;
pub mod image;
mod panel;
mod legacy;
#[cfg(windows)]
pub mod ocr;
pub mod ocr_engine;
pub mod ocr_types;
pub mod pixels;
pub mod ppocr;
pub mod profile;
pub mod region;
pub mod rules;
pub mod template;
pub mod text;

pub use ocr_types::OcrLine;
