//! Print OCR line boxes for one crop of a BMP frame:
//! cargo run --release --example chat_boxes -- frame.bmp x y w h
use clientcore::image::Image;
use clientcore::ocr_engine::OcrEngine;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let img = Image::read_bmp(std::path::Path::new(&a[1])).unwrap();
    let n: Vec<i32> = a[2..6].iter().map(|s| s.parse().unwrap()).collect();
    let mut crop = Image::new(n[2] as u32, n[3] as u32);
    for y in 0..n[3] as u32 {
        for x in 0..n[2] as u32 {
            let p = img.px(n[0] as u32 + x, n[1] as u32 + y);
            let i = ((y * n[2] as u32 + x) * 4) as usize;
            crop.bgra[i..i + 4].copy_from_slice(&p);
        }
    }
    let ocr = OcrEngine::open("ppocr-medium", "gpu").unwrap();
    for l in ocr.recognize(&crop).unwrap() {
        println!("left {:6.1} top {:6.1} bottom {:6.1}  {}", l.left, l.top, l.top + l.height, l.text);
    }
}
