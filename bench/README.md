# Chat OCR benchmark

This benchmark chose the default chat OCR engine by measuring each candidate on real RS3 chat.

## Data

The data is three 600x650 captures of the chat region (`bottom-left,5,-36,600,650`), taken with `ClientCapture shot` from a 3840x2036 RS3 client on 2026-12-13. Each capture has a hand-checked transcript, `chatNN.txt`, for 81 lines in total.

- The captures include white message text, blue timestamps, and a busy 3D scene behind the translucent chat panel. `chat03` is the hardest of the three.
- The images (`*.bmp`, `*.png`) and the engine outputs (`out/`) are local only and are not committed.

## Scoring

The scorer is `rust/clientcore/examples/ocr_score.rs`.

- Lines are aligned in order. Extra OCR lines cost nothing, which covers the half-scrolled top line. A missing line costs its full length.
- Spaces are ignored because the parser normalises them.
- A transcript line ending in `…` was clipped by the panel edge, so only its visible prefix is scored.
- **CER** is the character error rate. **Exact** counts lines read with no errors.

## Results

Latency is the median of 5 runs after warm-up, measured in-process, per 600x650 frame. The GPU is used through DirectML.

| engine | CER | exact | latency |
|---|---|---|---|
| **PP-OCRv6 Medium, GPU (default)** | **0.00%** | **81/81** | 171-204 ms |
| PP-OCRv6 Medium, CPU | 0.00% | 81/81 | 899-977 ms |
| PP-OCRv6 Small, GPU | 0.00% | 81/81 | 125-175 ms |
| PP-OCRv6 Small, CPU | 0.03% | 80/81 | 296-329 ms |
| PP-OCRv6 Tiny, GPU | 0.03% | 80/81 | 60-76 ms |
| PP-OCRv6 Tiny, CPU | 0.03% | 80/81 | 89-104 ms |
| ocrs 0.14 | 1.42% | 35/81 | ~300 ms (CLI) |
| Windows.Media.Ocr, raw | 5.22% | 39/81 | 33-36 ms |
| Windows.Media.Ocr, text mask | 6.52% | 41/81 | 34-36 ms |
| Windows.Media.Ocr, 2x | 5.71% | 19/81 | 66-69 ms |
| Windows.Media.Ocr, 2x + mask | 8.46% | 1/81 | 67-68 ms |
| Windows.Media.Ocr, 3x + mask | 7.48% | 21/81 | 116-120 ms |

- **Windows OCR:** most of its errors are in the blue timestamps. It drops `:22:32]` or reads `]` as `1`.
- **Upscaling:** screen-watcher's 2x upscale helped Tesseract, but it makes Windows OCR worse.
- **PP-OCRv6:** its remaining slips are merged words (`You pickthe`), which the parser handles.
- **Not tested:** the PaddleOCR-VL vision-language models. Medium already scores 81/81 here, and the VL models are about 1 GB with multi-second latency.

## Reproduce

```powershell
cd rust\clientcore
cargo build --release --examples
foreach($s in 'tiny','small','medium'){ foreach($d in 'cpu','gpu'){
  .\target\release\examples\ppocr_bench.exe $s $d "..\..\bench\out\lib-$s-$d" ..\..\bench\chat01.bmp ..\..\bench\chat02.bmp ..\..\bench\chat03.bmp } }
.\target\release\examples\ocr_score.exe ..\..\bench
```
