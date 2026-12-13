# GameClientAnalyzer

GameClientAnalyzer is a **C++17 educational utility** for studying game state through text snapshots. Run the built-in demo or stream one snapshot per line to the `ClientAnalyzer` executable. It runs locally and works offline.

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

- C++17, CMake 3.16 or newer, and CTest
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

## Use cases for analysis

- Reorder fields and compare offsets while keeping the same game state.
- Repeat a snapshot to check that the replay logs an action only once.
- Replace `CurrentWeight=0` with `CurrentWeight=2kg` to see how the parser handles invalid numbers.
