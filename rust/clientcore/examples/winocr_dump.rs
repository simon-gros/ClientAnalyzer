//! Run Windows.Media.Ocr over chat fixtures and write one .txt per image.
//!   cargo run --release --example winocr_dump -- <variant> <out-dir> <img.bmp>...
//! variant: raw | 2x | mask | 2x+mask | 3x+mask
use std::path::Path;
use std::time::Instant;

use clientcore::image::Image;
use clientcore::ocr::WinOcr;

fn prep(variant: &str, img: &Image) -> Image {
    match variant {
        "raw" => img.clone(),
        "2x" => img.upscale(2),
        "mask" => img.text_mask(),
        "2x+mask" => img.upscale(2).text_mask(),
        "3x+mask" => img.upscale(3).text_mask(),
        other => panic!("unknown variant {other}"),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (variant, out) = (&args[0], Path::new(&args[1]));
    std::fs::create_dir_all(out).unwrap();
    let ocr = WinOcr::new("en-US").unwrap_or_else(|e| panic!("{e}"));
    for path in &args[2..] {
        let img = prep(variant, &Image::read_bmp(Path::new(path)).unwrap());
        ocr.recognize(&img).unwrap(); // warm-up, so timing is steady-state
        let t = Instant::now();
        let lines = ocr.recognize(&img).unwrap();
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        let text: String = lines.iter().map(|l| l.text.clone() + "\n").collect();
        let name = Path::new(path).file_stem().unwrap().to_string_lossy().to_string();
        std::fs::write(out.join(format!("{name}.txt")), text).unwrap();
        println!("{variant} {name}: {ms:.1} ms, {} lines", lines.len());
    }
}
