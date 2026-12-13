//! In-process PP-OCRv6 accuracy + latency over chat fixtures.
//!   cargo run --release --example ppocr_bench -- <size> <device> <out-dir> <img.bmp>...
use std::path::Path;
use std::time::Instant;

use clientcore::image::Image;
use clientcore::ppocr::{Device, PpOcr, Size};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let size: Size = args[0].parse().unwrap();
    let device: Device = args[1].parse().unwrap();
    let out = Path::new(&args[2]);
    std::fs::create_dir_all(out).unwrap();
    let t = Instant::now();
    let ocr = PpOcr::new(size, device).unwrap_or_else(|e| panic!("{e}"));
    println!("{size:?}/{device:?} load {:.0} ms", t.elapsed().as_secs_f64() * 1000.0);
    for path in &args[3..] {
        let img = Image::read_bmp(Path::new(path)).unwrap();
        ocr.recognize(&img).unwrap(); // warm-up
        let mut ms = Vec::new();
        let mut lines = Vec::new();
        for _ in 0..5 {
            let t = Instant::now();
            lines = ocr.recognize(&img).unwrap();
            ms.push(t.elapsed().as_secs_f64() * 1000.0);
        }
        ms.sort_by(f64::total_cmp);
        let name = Path::new(path).file_stem().unwrap().to_string_lossy().to_string();
        let text: String = lines.iter().map(|l| l.text.clone() + "\n").collect();
        std::fs::write(out.join(format!("{name}.txt")), text).unwrap();
        println!("  {name}: median {:.1} ms (min {:.1}), {} lines", ms[2], ms[0], lines.len());
    }
}
