//! Windows.Media.Ocr - the OCR engine built into Windows 10/11. No external
//! binaries or model files; it uses the installed OCR language packs.
//! Kept as a zero-download fallback: on RS3 chat it measured 5.3% CER and
//! loses the blue timestamp on about a third of lines, so PP-OCRv6 is the
//! default.

use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::core::HSTRING;

use crate::image::Image;
use crate::ocr_types::OcrLine;

pub struct WinOcr {
    engine: OcrEngine,
}

impl WinOcr {
    /// `lang` is a BCP-47 tag such as "en-US". Fails with a readable message
    /// when that OCR language pack is not installed.
    pub fn new(lang: &str) -> Result<Self, String> {
        let language = Language::CreateLanguage(&HSTRING::from(lang)).map_err(|e| e.message())?;
        if !OcrEngine::IsLanguageSupported(&language).map_err(|e| e.message())? {
            return Err(format!(
                "OCR language '{lang}' is not installed (Settings > Time & language > Language & region > add/enable it with OCR)"
            ));
        }
        let engine = OcrEngine::TryCreateFromLanguage(&language).map_err(|e| e.message())?;
        Ok(Self { engine })
    }

    pub fn max_dimension() -> u32 {
        OcrEngine::MaxImageDimension().unwrap_or(0)
    }

    pub fn recognize(&self, img: &Image) -> Result<Vec<OcrLine>, String> {
        let max = Self::max_dimension();
        if max > 0 && (img.width > max || img.height > max) {
            return Err(format!("image {}x{} exceeds the OCR limit of {max}px", img.width, img.height));
        }
        let writer = DataWriter::new().map_err(|e| e.message())?;
        writer.WriteBytes(&img.bgra).map_err(|e| e.message())?;
        let buffer = writer.DetachBuffer().map_err(|e| e.message())?;
        let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
            &buffer,
            BitmapPixelFormat::Bgra8,
            img.width as i32,
            img.height as i32,
        )
        .map_err(|e| e.message())?;
        let result = self.engine.RecognizeAsync(&bitmap).map_err(|e| e.message())?.join().map_err(|e| e.message())?;

        let mut lines = Vec::new();
        for line in result.Lines().map_err(|e| e.message())? {
            let text = line.Text().map_err(|e| e.message())?.to_string_lossy();
            let (mut top, mut bottom, mut left) = (f32::MAX, f32::MIN, f32::MAX);
            for word in line.Words().map_err(|e| e.message())? {
                let r = word.BoundingRect().map_err(|e| e.message())?;
                top = top.min(r.Y);
                left = left.min(r.X);
                bottom = bottom.max(r.Y + r.Height);
            }
            if top > bottom {
                (top, bottom) = (0.0, 0.0);
            }
            lines.push(OcrLine { text, top, height: bottom - top, left: if left == f32::MAX { 0.0 } else { left }, confidence: None });
        }
        lines.sort_by(|a, b| a.top.total_cmp(&b.top));
        Ok(lines)
    }
}
