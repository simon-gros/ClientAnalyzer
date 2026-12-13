//! Compare chat preprocessing variants on a captured BMP:
//!   cargo run --release --example ocr_probe -- path\to\chat.bmp
use std::time::Instant;

use clientcore::image::Image;
use clientcore::ocr::WinOcr;

fn read_bmp(path: &str) -> Image {
    let bytes = std::fs::read(path).expect("read bmp");
    let u32le = |o: usize| u32::from_le_bytes(bytes[o..o + 4].try_into().unwrap());
    let off = u32le(10) as usize;
    let w = u32le(18);
    let raw_h = u32le(22) as i32;
    let bpp = u16::from_le_bytes([bytes[28], bytes[29]]) as usize / 8;
    let h = raw_h.unsigned_abs();
    let row = (w as usize * bpp + 3) & !3;
    let mut img = Image::new(w, h);
    for y in 0..h as usize {
        let sy = if raw_h > 0 { h as usize - 1 - y } else { y };
        for x in 0..w as usize {
            let s = off + sy * row + x * bpp;
            let d = (y * w as usize + x) * 4;
            img.bgra[d..d + 3].copy_from_slice(&bytes[s..s + 3]);
            img.bgra[d + 3] = 255;
        }
    }
    img
}

fn main() {
    let path = std::env::args().nth(1).expect("usage: ocr_probe <chat.bmp>");
    let src = read_bmp(&path);
    let ocr = WinOcr::new("en-US").unwrap_or_else(|e| panic!("{e}"));
    println!("max OCR dimension: {}", WinOcr::max_dimension());
    let variants: Vec<(&str, Image)> = vec![
        ("raw", src.clone()),
        ("2x", src.upscale(2)),
        ("mask", src.text_mask()),
        ("2x+mask", src.upscale(2).text_mask()),
    ];
    for (name, img) in &variants {
        let t = Instant::now();
        let lines = ocr.recognize(img).unwrap_or_else(|e| panic!("{e}"));
        println!("=== {name}: {} lines in {:.1} ms", lines.len(), t.elapsed().as_secs_f64() * 1000.0);
        for l in &lines {
            println!("  {:7.1} {}", l.top, l.text);
        }
    }
}
