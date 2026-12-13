# GameClientAnalyzer

`ClientCapture` uses OCR and pixel analysis to interpret visible text and indicators in a window or recorded BMP frames. JSON profiles define which screen regions to inspect. `ClientAnalyzer` replays text snapshots offline.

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

- C++23 (`/std:c++latest` on MSVC), CMake 3.25 or newer, and CTest, plus Rust (edition 2024) for the chat OCR. There is no Python in the build or at runtime.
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

## Windows desktop dashboard

Build the Windows x64 Release targets above first. From the repository root with the .NET 11 SDK:

```powershell
dotnet publish desktop -c Release -o build\Windows
.\build\Windows\ClientAnalyzer.Desktop.exe
```

Keep the published folder together. Other machines need the .NET 11 Desktop Runtime and MSVC runtime. The app starts idle. Pick a profile and **Start session**, or use **Settings â†’ Preview sample session** for a clearly labeled demonstration. Settings also accepts a recorded BMP directory. Replay uses simulated profile time and never sends alerts to Windows.

- **Overview:** the 15-minute chart shows XP, coins, actions or drops per hour based on the preceding 60 seconds at each point. Before a full minute, rates use elapsed time after a ten-second warm-up. Summary cards use the whole session. XP comes from explicit English chat gains; when absent, an optional XP per successful action provides a labeled estimate. The thieving default assumes the profileâ€™s Archaeology professor target. Clear or change it in Settings for another target. Explicit gains replace estimates, never add to them.
- **Loot ledger:** named chat drops, item quantities, rates and drops per kill. Backpack gain alerts are separate because a pixel change cannot identify the item. Coins are observed money-pouch additions, not profit or market valuation.
- **Live signals:** active profile fields, XP goal progress and ETA, action pace, kills, deaths and stuns. **Event log** shows the latest 250 entries for the current session. OCR may miss or misread gains; a dash means no positive observation or insufficient time. Starting a new session resets totals.
- **Game window:** minimizing the game pauses the session and restoring it resumes. If the game closes, the session waits for it to reopen. Windows notifications say when the window closes and when it is found again.
- **Internet connection:** during a live session the dashboard pings two public addresses once a second. If neither answers for 3 seconds, it shows an "Internet connection lost" notification with sound. It also says whether the router or the Starlink dish (192.168.100.1) still answers. A silent notification appears when the connection is back. Live signals shows the connection status, delay, download traffic and drop count. Turn this off in Settings.
- **One copy at a time:** starting Client Analyzer again brings the open dashboard to the front instead of opening a second copy, which would send every alert twice.
- **Pause alerts** (Settings or the tray menu) stops notifications without ending the session; totals and the event log keep updating. Resume the same way.
- **Minimize** leaves capture running in the Windows tray. Double-click the icon to restore or right-click for Stop and Exit. **Close** stops the capture process and exits. Important alerts use Windows shell notifications, with a 15-second per-rule cooldown. Configure foreground and routine alerts or send a test in Settings. Windows notification settings and Do Not Disturb apply. OCR and notification preferences persist under `%LOCALAPPDATA%\ClientAnalyzer`; recognized text is not saved by the dashboard.

For an offline smoke test run `dotnet build\Windows\ClientAnalyzer.Desktop.dll --self-test build\preview.png`. It checks metrics, renders sample data, minimizes/restores, plays two generated frames and verifies capture shutdown. It does not send notifications or connect to a game.

## Profile analysis

From the repository root after building on Windows:

```powershell
$tool = '.\build\Release\ClientCapture.exe'
$p = 'profiles\runescape3\skills\thieving.json'
& $tool info --profile $p --ocr winocr
& $tool analyze --profile $p --backend replay:frames --ocr winocr
& $tool analyze --profile $p --count 10 --output snapshot | .\build\Release\ClientAnalyzer.exe --stdin
```

`info` loads the engine without opening a game window. It reports the rule count (total, active), required regions and warnings. Default RS3 OCR uses PP-OCRv6 Medium and may download models on first use; `--ocr winocr` selects Windows OCR. If OCR fails, independent pixel rules continue. `analyze` uses the profile's window query unless overridden with `--exe`, `--class` or `--title`. Replay advances one BMP per poll using the profile interval or `--interval-ms` as simulated time, without sleeping.

A live `analyze` session survives the game window going away. After three failed captures in a row it looks for the window again, retrying with a growing delay of up to 30 polls. It pauses while the game is minimized and waits when the window closes, then resumes on the same or a new window. It reports each change once as a `window` record (`minimized`, `gone`, `ok`); without `--output desktop` it goes to stderr. Replays still stop on the first capture error.

Default output is tab-separated `line`, `state`, `alert` and optional `snapshot` records. Warnings and errors go to stderr. `--output snapshot` is for profiles with a `snapshot` section (thieving and the indicator demo). `--state-dir DIR` optionally appends alerts to `alerts.jsonl`; it may include recognized text. No desktop notifications or sounds are dispatched.

### Adding a game or activity

Start with `profiles/demo/indicator.json`: it counts red pixels in a 4Ã—4 corner and needs no OCR. For larger sets, put window defaults, anchored regions and shared rules in a base JSON file. Each activity uses `"extends": "../base.json"` relative to its file. Rules merge by name; set `"enabled": false` to disable one. Snapshot flags and fields map output names to `rule.key` state entries. See `rust/clientcore/src/profile.rs` for all 16 rule kinds and `include/clientcore.h` inside that crate for the C interface.

The RuneScape 3 set covers firemaking, fishing, thieving, woodcutting, Arch-Glacor, Giant Mole and Abyss Melee. Abyss Melee detects fighting from the gold XP drops above the player, because chat does not report those kills. It also warns about health and Desert Soles and shows when the Dragon halberd special is ready.

In the desktop app, profile alerts are Windows notifications. A rule with a `sound` plays the notification sound; a rule without one is silent. Check `info` and compare regions against your own layout with `shot`. Rules depending on regions marked `calibrated: false` stay disabled by default; `--allow-uncalibrated 1` is for testing measurements, not a calibration fix. The older `read`, `chat` and `watch` commands remain available independently of profiles.

Run Rust tests from the repository root with `cargo test --release --locked --all-targets --manifest-path rust/clientcore/Cargo.toml`.

## Replay a stream

Save the four example lines as `snapshots.txt` in `build`. From that directory, run in PowerShell:

```powershell
Get-Content snapshots.txt | .\Release\ClientAnalyzer.exe --stdin
```

The replay stops at the end of the stream.

## Window capture (Windows)

`src/capture/` is a static library that copies pixels out of a game window. It is a C++ rebuild of screen-watcher's Linux capture layer. Each profile selects the screen regions used for OCR and visual measurements.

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

## Pixel readers

`src/readers/` turns captured regions into values without OCR. They are C++ ports of screen-watcher's numpy detectors, re-measured on the Windows client:

- **Backpack occupancy:** each slot's colour spread. Empty slots measure 3-7 and occupied slots 30-70; the threshold is 8.
- **Covered-slot guard:** compares each slot's side frame lines with the face just inside them. Clean slots measure 18-27 in shade and in sunlight; a hover tooltip pushes covered slots outside 8-34. If any slot is covered, the whole backpack read is dropped. Before this guard, a tooltip turned 3 items into 9.
- **Stack ink:** counts the yellow stack-digit pixels in each slot. The test uses blue < 64 and red â‰ˆ green; upstream's looser test also counted parchment icons, at about 600 px per slot.
- **Activity icon:** counts the orange progress-ring pixels at top centre. The icon is present at 290-520 px; the threshold is 200.

The default layout is for a 3840x2036 client with Backpack docked left of Skills: a 4x7 grid at an 86x63 pitch. Override it with `--backpack`, `--grid` and `--icon`.

```powershell
.\Release\ClientCapture.exe read  --exe rs2client.exe            # per-slot diagnostics
.\Release\ClientCapture.exe watch --exe rs2client.exe | .\Release\ClientAnalyzer.exe --stdin
.\Release\ClientCapture.exe record --exe rs2client.exe --out frames --count 10
```

`watch` prints one snapshot per poll, for example `Player|Inventory|Slots=5|Free=23|ActivityIcon=1`. A blank line means no client was captured. `Inventory` is left out while the backpack read is untrustworthy. The ClientAnalyzer replay still reports `CurrentWeight unavailable`, because these snapshots carry `Slots` and `Free` instead.

## Chat OCR (Rust)

`rust/clientcore` is a Rust DLL with a C ABI (`include/chatocr_ffi.h`). It runs OCR on the chat region, reports each new line once, and keeps thieving totals. `src/chat/ChatOcr` wraps it for C++. CMake builds it with Cargo, always in the release profile, and copies `clientcore.dll` and `DirectML.dll` next to `ClientCapture.exe`. The build needs Rust and Cargo installed.

- **Engine:** PP-OCRv6 Medium (PaddleOCR, through `oar-ocr`/ONNX Runtime) on the GPU via DirectML, falling back to the CPU. On 81 hand-checked chat lines it read 81/81 exactly in 171-204 ms per frame. The built-in Windows OCR scored 5.2% CER, mostly from losing the blue timestamps; see `bench/README.md`. The models download on first use.
- **Dedup:** a line counts as new by its timestamp plus normalised text. The count on screen matters, so two identical coin lines in the same second both count. The first poll only primes on the existing scrollback, and the half-scrolled top line is skipped.
- **Events:** pickpocket, coins, camouflage, stun, avoided stun, target alerted and level-up. These are the screen-watcher thieving profile's patterns, and they still match when OCR merges words.
- **Snapshot fields:** `PickpocketCooldown` (the stun time left, 5 ticks = 3.0 s from when the stun line was read), `Pickpockets`, `Coins` and `Stuns`.

```powershell
.\Release\ClientCapture.exe chat  --exe rs2client.exe                       # live new lines + totals
.\Release\ClientCapture.exe watch --exe rs2client.exe | .\Release\ClientAnalyzer.exe --stdin
.\Release\ClientCapture.exe watch --exe rs2client.exe --chat off            # pixel readers only
```

`--chat` accepts `ppocr-medium` (default), `ppocr-small`, `ppocr-tiny`, `winocr` or `off`. `--device` accepts `gpu` or `cpu`.

In a live check on 2026-12-13, `chat` reported exactly the 11 lines that appeared on screen between 22:09:17 and 22:09:28, at 156-337 ms of OCR per poll. The first poll took 2.3 s while the GPU warmed up.

## Use cases for analysis

- Reorder fields and compare offsets while keeping the same game state.
- Repeat a snapshot to check that the replay logs an action only once.
- Replace `CurrentWeight=0` with `CurrentWeight=2kg` to see how the parser handles invalid numbers.
