# ClientAnalyzer

An educational C++17 console demo of runtime string search. Three built-in
snapshots simulate loading, play and an open inventory. `Scanner.h` reports
the first zero-based byte offset of each label, skipping missing labels.
`Player` moves from byte 0 to byte 3 when the `UI|` prefix appears.

`Actions.h` logs simulated key presses and mouse clicks to the console.

## Build and test

```sh
cmake -S . -B build
cmake --build build --config Release
cd build
ctest -C Release --output-on-failure
```

From `build`, run `Release\ClientAnalyzer.exe` with Visual Studio or
`./ClientAnalyzer` with a single-configuration Unix build.
