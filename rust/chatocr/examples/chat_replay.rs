//! Run the full chat pipeline over a sequence of chat-region BMPs.
//!   cargo run --release --example chat_replay -- <engine> <device> <frame.bmp>...
use std::path::Path;

use chatocr::chat::{ChatReader, ThievingState, classify};
use chatocr::image::Image;
use chatocr::ppocr::PpOcr;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let size = args[0].strip_prefix("ppocr-").unwrap_or(&args[0]).parse().unwrap();
    let ocr = PpOcr::new(size, args[1].parse().unwrap()).unwrap_or_else(|e| panic!("{e}"));
    let mut reader = ChatReader::default();
    let mut state = ThievingState::default();
    for (i, path) in args[2..].iter().enumerate() {
        let lines = ocr.recognize(&Image::read_bmp(Path::new(path)).unwrap()).unwrap();
        println!("== frame {i}: {path}  ({} OCR lines, first tops: {:?})", lines.len(),
                 lines.iter().take(2).map(|l| l.top.round()).collect::<Vec<_>>());
        for l in reader.read(&lines) {
            let ev = classify(&l.body);
            println!("  NEW {:<14} {}", format!("{ev:?}"), l.text);
            state.apply(&ev, i as f64);
        }
    }
    println!("pickpockets={} coins={} stuns={} level_ups={}", state.pickpockets, state.coins, state.stuns, state.level_ups);
}
