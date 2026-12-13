//! OCR engine selection. Measured on RS3 chat (bench/README.md): PP-OCRv6
//! Medium on the GPU is the most accurate (81/81 lines); Windows OCR is a
//! zero-download fallback.

use crate::image::Image;
use crate::ocr_types::OcrLine;
use crate::ppocr::{PpOcr, Size};

pub enum OcrEngine {
    PpOcr(PpOcr),
    #[cfg(windows)]
    Windows(crate::ocr::WinOcr),
}

impl OcrEngine {
    /// engine: ppocr-medium | ppocr-small | ppocr-tiny | winocr;
    /// device: gpu (DirectML, CPU fallback) | cpu.
    pub fn open(engine: &str, device: &str) -> Result<Self, String> {
        match engine {
            #[cfg(windows)]
            "winocr" => crate::ocr::WinOcr::new("en-US").map(Self::Windows),
            e => {
                let size: Size = e
                    .strip_prefix("ppocr-")
                    .ok_or_else(|| format!("unknown OCR engine '{e}' (ppocr-tiny|ppocr-small|ppocr-medium|winocr)"))?
                    .parse()?;
                PpOcr::new(size, device.parse()?).map(Self::PpOcr)
            }
        }
    }

    pub fn recognize(&self, img: &Image) -> Result<Vec<OcrLine>, String> {
        match self {
            Self::PpOcr(e) => e.recognize(img),
            #[cfg(windows)]
            Self::Windows(e) => e.recognize(img),
        }
    }
}
