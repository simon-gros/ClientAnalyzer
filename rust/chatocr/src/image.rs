//! Minimal BGRA image type plus the preprocessing steps the chat path needs.
//! Same pixel layout as the C++ `capture::Frame`: tightly packed, top-down,
//! B,G,R,A - so a frame crosses the FFI boundary without conversion.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

impl Image {
    pub fn new(width: u32, height: u32) -> Self {
        Self { width, height, bgra: vec![0; width as usize * height as usize * 4] }
    }

    /// Copy from a strided BGRA buffer. Returns None if the buffer is too short.
    pub fn from_bgra(width: u32, height: u32, stride: usize, data: &[u8]) -> Option<Self> {
        let row = width as usize * 4;
        if width == 0 || height == 0 || stride < row {
            return None;
        }
        let needed = stride.checked_mul(height as usize - 1)?.checked_add(row)?;
        if data.len() < needed {
            return None;
        }
        let mut bgra = Vec::with_capacity(row * height as usize);
        for y in 0..height as usize {
            bgra.extend_from_slice(&data[y * stride..y * stride + row]);
        }
        Some(Self { width, height, bgra })
    }

    /// Read an uncompressed 24/32-bit BMP, as written by ClientCapture.
    pub fn read_bmp(path: &std::path::Path) -> Result<Self, String> {
        let b = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let bad = || format!("{}: unsupported or truncated BMP", path.display());
        if b.len() < 54 || &b[0..2] != b"BM" {
            return Err(bad());
        }
        let u32le = |o: usize| u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
        let off = u32le(10) as usize;
        let w = u32le(18);
        let raw_h = u32le(22) as i32;
        let bpp = u16::from_le_bytes([b[28], b[29]]) as usize / 8;
        let comp = u32le(30);
        if !(bpp == 3 || bpp == 4) || !(comp == 0 || (comp == 3 && bpp == 4)) || w == 0 || raw_h == 0 {
            return Err(bad());
        }
        let h = raw_h.unsigned_abs();
        let row = (w as usize * bpp + 3) & !3;
        if b.len() < off + row * h as usize {
            return Err(bad());
        }
        let mut img = Self::new(w, h);
        for y in 0..h as usize {
            let sy = if raw_h > 0 { h as usize - 1 - y } else { y };
            for x in 0..w as usize {
                let s = off + sy * row + x * bpp;
                let d = (y * w as usize + x) * 4;
                img.bgra[d..d + 3].copy_from_slice(&b[s..s + 3]);
                img.bgra[d + 3] = 255;
            }
        }
        Ok(img)
    }

    #[inline]
    pub fn px(&self, x: u32, y: u32) -> [u8; 4] {
        let i = (y as usize * self.width as usize + x as usize) * 4;
        [self.bgra[i], self.bgra[i + 1], self.bgra[i + 2], self.bgra[i + 3]]
    }

    #[inline]
    fn put(&mut self, x: u32, y: u32, p: [u8; 4]) {
        let i = (y as usize * self.width as usize + x as usize) * 4;
        self.bgra[i..i + 4].copy_from_slice(&p);
    }

    /// Bilinear upscale by an integer factor. screen-watcher measured a 74%
    /// drop in character errors from 2x upscaling the chat before OCR.
    pub fn upscale(&self, factor: u32) -> Self {
        if factor <= 1 {
            return self.clone();
        }
        let (w, h) = (self.width * factor, self.height * factor);
        let mut out = Self::new(w, h);
        let f = factor as f32;
        for y in 0..h {
            let sy = ((y as f32 + 0.5) / f - 0.5).clamp(0.0, (self.height - 1) as f32);
            let (y0, ty) = (sy.floor() as u32, sy.fract());
            let y1 = (y0 + 1).min(self.height - 1);
            for x in 0..w {
                let sx = ((x as f32 + 0.5) / f - 0.5).clamp(0.0, (self.width - 1) as f32);
                let (x0, tx) = (sx.floor() as u32, sx.fract());
                let x1 = (x0 + 1).min(self.width - 1);
                let (a, b, c, d) = (self.px(x0, y0), self.px(x1, y0), self.px(x0, y1), self.px(x1, y1));
                let mut p = [0u8; 4];
                for k in 0..4 {
                    let top = a[k] as f32 * (1.0 - tx) + b[k] as f32 * tx;
                    let bot = c[k] as f32 * (1.0 - tx) + d[k] as f32 * tx;
                    p[k] = (top * (1.0 - ty) + bot * ty + 0.5) as u8;
                }
                out.put(x, y, p);
            }
        }
        out
    }

    /// Text-vs-background separation for coloured chat text on a translucent
    /// panel: take each pixel's brightest channel (chat text is white, blue,
    /// yellow or green - all bright in at least one channel, while the panel
    /// is dark in all three), then invert to dark-on-light.
    pub fn text_mask(&self) -> Self {
        let mut out = Self::new(self.width, self.height);
        for (src, dst) in self.bgra.chunks_exact(4).zip(out.bgra.chunks_exact_mut(4)) {
            let v = 255 - src[0].max(src[1]).max(src[2]);
            dst.copy_from_slice(&[v, v, v, 255]);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_bgra_respects_stride() {
        let data = [1, 2, 3, 4, 9, 9, 9, 9, 5, 6, 7, 8, 9, 9, 9, 9];
        let img = Image::from_bgra(1, 2, 8, &data).unwrap();
        assert_eq!(img.bgra, vec![1, 2, 3, 4, 5, 6, 7, 8]);
        assert!(Image::from_bgra(1, 3, 8, &data).is_none());
        assert!(Image::from_bgra(3, 1, 8, &data).is_none());
    }

    #[test]
    fn upscale_keeps_flat_colour_and_size() {
        let mut img = Image::new(3, 2);
        img.bgra.chunks_exact_mut(4).for_each(|p| p.copy_from_slice(&[10, 20, 30, 255]));
        let up = img.upscale(2);
        assert_eq!((up.width, up.height), (6, 4));
        assert!(up.bgra.chunks_exact(4).all(|p| p == [10, 20, 30, 255]));
    }

    #[test]
    fn text_mask_makes_bright_text_dark() {
        let mut img = Image::new(2, 1);
        img.bgra = vec![20, 20, 20, 255, 0, 230, 230, 255]; // dark panel, yellow text
        let m = img.text_mask();
        assert_eq!(m.px(0, 0)[0], 235);
        assert_eq!(m.px(1, 0)[0], 25);
    }
}
