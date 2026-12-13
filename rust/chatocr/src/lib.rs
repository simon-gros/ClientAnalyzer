//! Chat OCR for ClientAnalyzer: OCR, deduplication and event parsing for the
//! RS3 chat box. Read-only: it turns pixels into text and events, nothing else.
//!
//! Engine choice was measured, not assumed - see bench/README.md. PP-OCRv6
//! Medium on the GPU is the default.

pub mod chat;
pub mod ffi;
pub mod image;
pub mod ocr_types;
pub mod ppocr;
pub mod text;
#[cfg(windows)]
pub mod ocr;

pub use ocr_types::OcrLine;
