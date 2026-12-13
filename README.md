# GameClientAnalyzer

GameClientAnalyzer is a **C++23 educational utility** for studying game state through text snapshots. Run the built-in demo or stream one snapshot per line to the `ClientAnalyzer` executable. It runs locally and works offline.

## Purpose & scope

- **Dynamic state detection:** Find `Player` and `Inventory` by field name, even when their positions change.
- **Simulated interactions:** Log a key press or mouse click when the replay enters a new playable state. All actions are console messages.
- **Event monitoring:** Track inventory weight across snapshots and distinguish a valid zero from missing or malformed data.

## How it works

Each line is a complete snapshot. Separate fields with `|` and use `=` for values. Field names are case-sensitive.

```text
Loading
Player
UI|Player|Inventory|CurrentWeight=12.5
Inventory|CurrentWeight=0|Player
```

`Scanner` reports zero-based byte offsets within each line. In this example, `Player` moves from byte 0 to byte 3 and then to byte 26. The replay uses the fields present, not their positions, to select a state:

- **Loading:** A missing `Player` field or blank line resets the state.
- **Playing:** `Player` alone or with other non-inventory fields triggers a simulated `I` key press on entry.
- **Inventory open:** Both `Player` and `Inventory` trigger a simulated click on entry. The replay reports `CurrentWeight` on every line in this state.

The last two lines produce one click but two weight readings: `12.5` and `0`.

## Technical stack

- C++23 (`/std:c++latest` on MSVC), CMake 3.25 or newer, and CTest. The analyzer is C++ only; there is no Python in the build or at runtime.
- `src/capture/`: read-only Windows window capture (see below)
- `src/Scanner.h`: field matching and numeric parsing with `std::from_chars`
- `src/main.cpp`: single-threaded replay loop and state transitions
- `src/Actions.h`: simulated action logging

## Build and test

From the repository root:

```sh
cmake -S . -B build
cmake --build build --config Release
cd build
ctest -C Release --output-on-failure
```

From `build`, run `.\Release\ClientAnalyzer.exe` with Visual Studio or `./ClientAnalyzer` with a single-configuration Unix build.

## Replay a stream

Save the four example lines as `snapshots.txt` in `build`. From that directory, run in PowerShell:

```powershell
Get-Content snapshots.txt | .\Release\ClientAnalyzer.exe --stdin
```

The replay stops at the end of the stream.

## Window capture (Windows)

`src/capture/` is a static library that copies pixels out of a game window. It is a C++ rebuild of screen-watcher's Linux capture layer. Capture is read-only: it sends no input and never opens the game process's memory.

| backend | how | notes |
|---|---|---|
| `wgc` | Windows.Graphics.Capture (C++/WinRT + D3D11) | Default. Works for GPU-presented clients and while the window is covered. Keeps the newest frame, because WGC only delivers frames when content changes. |
| `gdi` | `PrintWindow(PW_RENDERFULLCONTENT)` | No GPU device needed and works while the window is covered, but re-renders the whole client on every call. |
| `screen` | `BitBlt` from the desktop | Copies only the box. It refuses when another window covers the box. |
| `replay:<dir>` | `.bmp` frames in name order | Any platform. Use it for detector work without a live client. |

Regions use screen-watcher's anchor format (`anchor,dx,dy,w,h`) and are resolved against the client area in physical pixels. The process is per-monitor DPI-aware, so a 175 % display does not shift boxes.

```powershell
.\Release\ClientCapture.exe backends
.\Release\ClientCapture.exe windows --exe rs2client.exe
.\Release\ClientCapture.exe shot  --exe rs2client.exe --region bottom-left,5,-36,600,650 --out chat.bmp
.\Release\ClientCapture.exe bench --exe rs2client.exe --region bottom-left,5,-36,600,650 --backend wgc
```

These measurements come from a 3840x2036 RS3 client grabbing the 600x650 chat box:

| backend | median | p95 |
|---|---|---|
| `wgc` | 0.45 ms | 0.75 ms |
| `screen` | 16.7 ms | 17.9 ms |
| `gdi` | 66.6 ms | 67.9 ms |

A full 4K client through `wgc` has a median of 7.9 ms. The first `wgc` grab costs about 70 ms because it starts the capture session.

## Use cases for analysis

- Reorder fields and compare offsets while keeping the same game state.
- Repeat a snapshot to check that the replay logs an action only once.
- Replace `CurrentWeight=0` with `CurrentWeight=2kg` to see how the parser handles invalid numbers.
