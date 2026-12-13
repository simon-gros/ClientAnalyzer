#include "Region.h"

#include <algorithm>
#include <charconv>

namespace capture {
namespace {

struct AnchorName { Anchor anchor; const char* name; };
constexpr AnchorName kAnchors[] = {
    {Anchor::TopLeft, "top-left"},       {Anchor::TopRight, "top-right"},
    {Anchor::BottomLeft, "bottom-left"}, {Anchor::BottomRight, "bottom-right"},
    {Anchor::TopCenter, "top-center"},   {Anchor::BottomCenter, "bottom-center"},
    {Anchor::Center, "center"},
};

// Python's `//`: rounds toward negative infinity, unlike C++ `/`.
int floorDiv(int a, int b) {
    int q = a / b;
    return (a % b != 0 && ((a < 0) != (b < 0))) ? q - 1 : q;
}

bool parseInt(std::string_view s, int& out) {
    if (!s.empty() && s.front() == '+') s.remove_prefix(1);
    auto [p, ec] = std::from_chars(s.data(), s.data() + s.size(), out);
    return ec == std::errc() && p == s.data() + s.size();
}

}  // namespace

std::optional<Anchor> parseAnchor(std::string_view name) {
    for (const auto& a : kAnchors)
        if (name == a.name) return a.anchor;
    return std::nullopt;
}

const char* anchorName(Anchor a) {
    for (const auto& n : kAnchors)
        if (n.anchor == a) return n.name;
    return "?";
}

std::optional<Region> parseRegion(std::string_view spec) {
    std::vector<std::string_view> parts;
    while (true) {
        auto comma = spec.find(',');
        parts.push_back(spec.substr(0, comma));
        if (comma == std::string_view::npos) break;
        spec.remove_prefix(comma + 1);
    }
    if (parts.size() != 5) return std::nullopt;
    auto anchor = parseAnchor(parts[0]);
    if (!anchor) return std::nullopt;
    Region r;
    r.anchor = *anchor;
    if (!parseInt(parts[1], r.dx) || !parseInt(parts[2], r.dy) ||
        !parseInt(parts[3], r.w) || !parseInt(parts[4], r.h))
        return std::nullopt;
    if (r.w <= 0 || r.h <= 0) return std::nullopt;
    return r;
}

Box resolve(const Region& r, int W, int H) {
    int x = 0, y = 0;
    switch (r.anchor) {
        case Anchor::TopLeft: case Anchor::TopRight: case Anchor::TopCenter:
            y = r.dy; break;
        case Anchor::BottomLeft: case Anchor::BottomRight: case Anchor::BottomCenter:
            y = H + r.dy - r.h; break;
        case Anchor::Center:
            y = floorDiv(H - r.h, 2) + r.dy; break;
    }
    switch (r.anchor) {
        case Anchor::TopLeft: case Anchor::BottomLeft:
            x = r.dx; break;
        case Anchor::TopRight: case Anchor::BottomRight:
            x = W + r.dx - r.w; break;
        case Anchor::TopCenter: case Anchor::BottomCenter: case Anchor::Center:
            x = floorDiv(W - r.w, 2) + r.dx; break;
    }
    Box b;
    b.w = std::max(1, std::min(r.w, W));
    b.h = std::max(1, std::min(r.h, H));
    b.x = std::max(0, std::min(x, W - b.w));
    b.y = std::max(0, std::min(y, H - b.h));
    return b;
}

std::vector<Box> gridCells(const Region& r, const Box& resolved) {
    std::vector<Box> cells;
    if (!r.grid) return cells;
    const Grid& g = *r.grid;
    cells.reserve(static_cast<size_t>(g.cols) * g.rows);
    for (int row = 0; row < g.rows; ++row)
        for (int col = 0; col < g.cols; ++col)
            cells.push_back({resolved.x + g.x0 + col * g.cellW,
                             resolved.y + g.y0 + row * g.cellH, g.cellW, g.cellH});
    return cells;
}

}  // namespace capture
