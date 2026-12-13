//! Check the backpack grid search on recorded full-client frames.
//! cargo run --release --example locate_probe -- <dir-of-bmp> [moveX moveY]
//! With moveX/moveY, the profile's backpack box is cut out, pasted there and
//! its old place filled with scenery from the top of the frame, so the
//! search has to find the moved panel.
use clientcore::image::Image;
use clientcore::layout::find_grid;
use clientcore::region::{Grid, Rect};
use std::time::Instant;

const G: Grid = Grid { x0: 11, y0: 10, cell_w: 86, cell_h: 63, cols: 4, rows: 7 };

fn copy(img: &mut Image, from: Rect, to: (i32, i32)) {
    let w = img.width as usize;
    let src: Vec<u8> = (0..from.h)
        .flat_map(|y| {
            let i = ((from.y + y) as usize * w + from.x as usize) * 4;
            img.bgra[i..i + from.w as usize * 4].to_vec()
        })
        .collect();
    for y in 0..from.h as usize {
        let i = ((to.1 as usize + y) * w + to.0 as usize) * 4;
        img.bgra[i..i + from.w as usize * 4].copy_from_slice(&src[y * from.w as usize * 4..(y + 1) * from.w as usize * 4]);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dir = &args[1];
    let moved = (args.len() >= 4).then(|| (args[2].parse::<i32>().unwrap(), args[3].parse::<i32>().unwrap()));
    let mut files: Vec<_> = std::fs::read_dir(dir).unwrap().filter_map(|e| e.ok()).map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "bmp")).collect();
    files.sort();
    let (mut hits, mut total, mut worst) = (0, 0, 0f64);
    for path in &files {
        let mut img = Image::read_bmp(path).unwrap();
        let home = Rect { x: img.width as i32 - 450 - 360, y: img.height as i32 - 106 - 470, w: 360, h: 470 };
        let want = match moved {
            Some(to) => {
                copy(&mut img, home, to);
                copy(&mut img, Rect { x: home.x, y: 0, w: home.w, h: home.h }, (home.x, home.y));
                (to.0 + G.x0, to.1 + G.y0)
            }
            None => (home.x + G.x0, home.y + G.y0),
        };
        let t = Instant::now();
        let found = find_grid(&img, &G, (home.x + G.x0, home.y + G.y0));
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        worst = worst.max(ms);
        total += 1;
        let ok = found.is_some_and(|(x, y, _)| (x - want.0).abs() <= 1 && (y - want.1).abs() <= 1);
        hits += ok as i32;
        if !ok || total <= 3 {
            println!("{}: found {:?} want {:?} {:.0} ms", path.file_name().unwrap().to_string_lossy(), found, want, ms);
        }
    }
    println!("{hits}/{total} found within 1 px; slowest search {worst:.0} ms");
}
