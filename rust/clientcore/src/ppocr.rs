//! PP-OCRv6 (PaddleOCR) through `oar-ocr` / ONNX Runtime - the most accurate
//! engine measured on RS3 chat (see `bench/README.md`): 0.00% character
//! error rate and 80/80 exact lines for Medium, against 5.3% and 38/80 for
//! the built-in Windows OCR. Models download on first use.

use oar_ocr::prelude::*;
use oar_ocr::core::config::{OrtExecutionProvider, OrtSessionConfig};

use crate::image::Image;
use crate::ocr_types::OcrLine;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    Tiny,
    Small,
    Medium,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Device {
    Cpu,
    /// DirectML: any DirectX 12 GPU on Windows, falling back to CPU.
    DirectMl(i32),
}

impl std::str::FromStr for Size {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "tiny" => Ok(Self::Tiny),
            "small" => Ok(Self::Small),
            "medium" => Ok(Self::Medium),
            _ => Err(format!("unknown PP-OCRv6 size '{s}' (tiny, small, medium)")),
        }
    }
}

impl std::str::FromStr for Device {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "cpu" => Ok(Self::Cpu),
            "gpu" | "dml" | "directml" => Ok(Self::DirectMl(0)),
            _ => s
                .strip_prefix("directml:")
                .or_else(|| s.strip_prefix("dml:"))
                .and_then(|n| n.parse().ok())
                .map(Self::DirectMl)
                .ok_or_else(|| format!("unknown device '{s}' (cpu, gpu, directml:N)")),
        }
    }
}

pub struct PpOcr {
    ocr: OAROCR,
}

impl PpOcr {
    pub fn new(size: Size, device: Device) -> Result<Self, String> {
        let preset = match size {
            Size::Tiny => PpOcrV6Size::Tiny,
            Size::Small => PpOcrV6Size::Small,
            Size::Medium => PpOcrV6Size::Medium,
        };
        let mut builder = OAROCRBuilder::pp_ocrv6(preset);
        if let Device::DirectMl(id) = device {
            // DirectML needs memory-pattern optimisation off and sequential
            // execution (ONNX Runtime requirement, as in oar-ocr's examples).
            builder = builder.ort_session(
                OrtSessionConfig::new()
                    .with_execution_providers(vec![
                        OrtExecutionProvider::DirectML { device_id: Some(id) },
                        OrtExecutionProvider::CPU,
                    ])
                    .with_memory_pattern(false),
            );
        }
        let ocr = builder.build().map_err(|e| format!("PP-OCRv6 init: {e}"))?;
        Ok(Self { ocr })
    }

    pub fn recognize(&self, img: &Image) -> Result<Vec<OcrLine>, String> {
        let rgb = ::image::RgbImage::from_fn(img.width, img.height, |x, y| {
            let p = img.px(x, y);
            ::image::Rgb([p[2], p[1], p[0]])
        });
        let mut pages = self.ocr.predict(vec![rgb]).map_err(|e| format!("PP-OCRv6: {e}"))?;
        let page = pages.pop().ok_or("PP-OCRv6 returned no page")?;
        let mut lines: Vec<OcrLine> = page
            .text_regions
            .iter()
            .filter_map(|r| {
                let text = r.text.as_deref()?.trim();
                if text.is_empty() {
                    return None;
                }
                let (top, bottom) = (r.bounding_box.y_min(), r.bounding_box.y_max());
                Some(OcrLine { text: text.to_string(), top, height: bottom - top, left: r.bounding_box.x_min(), confidence: r.confidence })
            })
            .collect();
        lines.sort_by(|a, b| a.top.total_cmp(&b.top));
        Ok(lines)
    }
}
