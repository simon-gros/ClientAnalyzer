#pragma once
// Anchored capture regions, ported from screen-watcher's `Region.resolve`.
//
// A region is an offset from one anchor of the game window's CLIENT area plus
// a fixed size. Panels in the game pin to edges at a fixed pixel size, so an
// anchored box keeps following its panel when the window is resized.
// Negative dx/dy on a right/bottom anchor measure inward from that edge.

#include <optional>
#include <string>
#include <string_view>
#include <vector>

namespace capture {

// Client-relative rectangle in physical pixels.
struct Box {
    int x = 0, y = 0, w = 0, h = 0;
    bool operator==(const Box& o) const { return x == o.x && y == o.y && w == o.w && h == o.h; }
};

enum class Anchor { TopLeft, TopRight, BottomLeft, BottomRight, TopCenter, BottomCenter, Center };

// Optional cell grid inside a region (e.g. a 5x6 backpack), relative to the
// region's top-left corner.
struct Grid {
    int x0 = 0, y0 = 0, cellW = 0, cellH = 0, cols = 0, rows = 0;
};

struct Region {
    Anchor anchor = Anchor::TopLeft;
    int dx = 0, dy = 0, w = 0, h = 0;
    std::optional<Grid> grid;
};

std::optional<Anchor> parseAnchor(std::string_view name);
const char* anchorName(Anchor a);

// "bottom-left,5,-36,600,650" -> Region. Returns nullopt on any malformed part.
std::optional<Region> parseRegion(std::string_view spec);

// Absolute client-relative box for a window of winW x winH, clamped in-bounds.
// Matches screen-watcher exactly, including floor division for centring.
Box resolve(const Region& r, int winW, int winH);

// Cell boxes (client-relative) for a resolved region's grid, row-major.
std::vector<Box> gridCells(const Region& r, const Box& resolved);

}  // namespace capture
