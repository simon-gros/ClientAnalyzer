//! Score OCR outputs against hand-checked transcripts.
//!   cargo run --release --example ocr_score -- <bench-dir>
//! Expects <bench>/chatNN.txt ground truth and <bench>/out/<engine>/chatNN.txt.
//!
//! Lines are aligned in order (extra OCR lines are free - the clipped top
//! line, panel junk; a missing ground-truth line costs its full length).
//! Spaces are ignored: chat parsing normalises them away, and PP-OCR drops
//! the space after "]" on every line. A ground-truth line ending in "…" was
//! clipped by the panel edge; only that prefix is scored.
use std::path::Path;

use clientcore::text::levenshtein;

fn norm(s: &str) -> Vec<char> {
    s.chars().filter(|c| !c.is_whitespace()).map(|c| match c {
        '\u{2018}' | '\u{2019}' => '\'',
        c => c,
    }).collect()
}

/// Distance between a ground-truth line and an OCR line, honouring "…".
fn line_cost(gt: &str, ocr: &str) -> usize {
    match gt.strip_suffix('…') {
        Some(prefix) => {
            let g = norm(prefix);
            let o = norm(ocr);
            // best prefix of the OCR line, so trailing clipped glyphs are free
            (0..=o.len()).map(|k| levenshtein(&g, &o[..k])).min().unwrap_or(g.len())
        }
        None => levenshtein(&norm(gt), &norm(ocr)),
    }
}

struct Score {
    chars: usize,
    errors: usize,
    lines: usize,
    exact: usize,
}

fn score(gt: &[String], ocr: &[String]) -> Score {
    let (n, m) = (gt.len(), ocr.len());
    let len = |i: usize| norm(gt[i].trim_end_matches('…')).len();
    // dp[i][j]: best cost for gt[..i] against ocr[..j]; keep the choice to count exact lines
    let mut dp = vec![vec![(usize::MAX / 2, 0usize); m + 1]; n + 1];
    dp[0] = vec![(0, 0); m + 1];
    for i in 1..=n {
        dp[i][0] = (dp[i - 1][0].0 + len(i - 1), dp[i - 1][0].1);
        for j in 1..=m {
            let skip_ocr = dp[i][j - 1];
            let skip_gt = (dp[i - 1][j].0 + len(i - 1), dp[i - 1][j].1);
            let c = line_cost(&gt[i - 1], &ocr[j - 1]);
            let matched = (dp[i - 1][j - 1].0 + c, dp[i - 1][j - 1].1 + usize::from(c == 0));
            dp[i][j] = [skip_ocr, skip_gt, matched].into_iter().min_by_key(|&(cost, ex)| (cost, usize::MAX - ex)).unwrap();
        }
    }
    let (errors, exact) = dp[n][m];
    Score { chars: (0..n).map(len).sum(), errors, lines: n, exact }
}

fn read_lines(p: &Path) -> Vec<String> {
    std::fs::read_to_string(p)
        .unwrap_or_default()
        .trim_start_matches('\u{feff}')
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

fn main() {
    let bench = std::path::PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| "bench".into()));
    let mut engines: Vec<_> = std::fs::read_dir(bench.join("out")).unwrap().flatten().filter(|e| e.path().is_dir()).collect();
    engines.sort_by_key(|e| e.file_name());
    println!("{:<22} {:>8} {:>12} {:>14}", "engine", "CER", "exact lines", "per image");
    for e in engines {
        let mut total = Score { chars: 0, errors: 0, lines: 0, exact: 0 };
        let mut per = Vec::new();
        for n in ["01", "02", "03"] {
            let gt = read_lines(&bench.join(format!("chat{n}.txt")));
            let ocr = read_lines(&e.path().join(format!("chat{n}.txt")));
            let s = score(&gt, &ocr);
            per.push(format!("{}/{}", s.exact, s.lines));
            total.chars += s.chars;
            total.errors += s.errors;
            total.lines += s.lines;
            total.exact += s.exact;
        }
        println!(
            "{:<22} {:>7.2}% {:>6}/{:<5} {:>14}",
            e.file_name().to_string_lossy(),
            100.0 * total.errors as f64 / total.chars as f64,
            total.exact,
            total.lines,
            per.join(" ")
        );
    }
}
