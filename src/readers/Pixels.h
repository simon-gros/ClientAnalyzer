#pragma once
// Pixel statistics the readers are built from. C++ ports of screen-watcher's
// numpy detectors; same thresholds, same meaning.
//
// Colours are given as RGB (as in the profiles) even though frames are BGRA.

#include <array>
#include <cstdint>

#include "capture/Frame.h"
#include "capture/Region.h"

namespace readers {

using RGB = std::array<std::uint8_t, 3>;

// Shrink a cell by `pad` of its size on every side - avoids slot borders and
// the stack digits in the corner (screen-watcher's pad=0.22).
[[nodiscard]] capture::Box inset(const capture::Box& cell, double pad);

// Mean over channels of the per-channel standard deviation inside `box`.
// An empty RS3 slot is flat background (measured 1.2-1.9); an icon adds
// colour spread (28-48). screen-watcher's `count_occupied` statistic.
[[nodiscard]] double colourSpread(const capture::Frame& f, const capture::Box& box);

// Pixels inside the inclusive RGB box [lo, hi]. `colour_pixels`.
[[nodiscard]] int countInRange(const capture::Frame& f, const capture::Box& box, RGB lo, RGB hi);

// Yellow stack-digit ink in the top 38% x left 70% of a slot.
// `stack_signature`, with a tighter colour test: upstream used
// R>120, G>120, B<120, which on Windows also matched parchment icons
// (clue scrolls, contracts: ~RGB(160,144,96)) and inflated those slots to
// ~600 px. Digits measure R~=G with B<40, so this uses B<64 and |R-G|<=40.
// Reading the number itself was abandoned upstream; ink quantity is the
// stable signal.
[[nodiscard]] int stackInk(const capture::Frame& f, const capture::Box& cell);

// Contrast of a slot's frame lines: the brightest column/row at the left,
// right and top edge minus the slot face just inside it (mean luminance
// over the middle of each edge). A visible frame line is clearly positive;
// anything drawn over the slot flattens or inverts it.
struct SlotEdges {
    double left = 0, right = 0, top = 0;
};
[[nodiscard]] SlotEdges slotEdges(const capture::Frame& f, const capture::Box& cell);

}  // namespace readers
