#include "Pixels.h"

#include <algorithm>
#include <cmath>

namespace readers {
namespace {

// Intersect with the frame so a box that pokes outside reads only real pixels.
capture::Box clip(const capture::Frame& f, const capture::Box& b) {
    const int x0 = std::clamp(b.x, 0, f.width), y0 = std::clamp(b.y, 0, f.height);
    const int x1 = std::clamp(b.x + b.w, 0, f.width), y1 = std::clamp(b.y + b.h, 0, f.height);
    return {x0, y0, std::max(0, x1 - x0), std::max(0, y1 - y0)};
}

double lum(const capture::Frame& f, int x, int y) {
    if (x < 0 || y < 0 || x >= f.width || y >= f.height) return 0.0;
    const auto* p = f.pixel(x, y);
    return (p[0] + p[1] + p[2]) / 3.0;
}

double columnMean(const capture::Frame& f, int x, int y0, int y1) {
    double s = 0;
    for (int y = y0; y <= y1; ++y) s += lum(f, x, y);
    return s / (y1 - y0 + 1);
}

double rowMean(const capture::Frame& f, int y, int x0, int x1) {
    double s = 0;
    for (int x = x0; x <= x1; ++x) s += lum(f, x, y);
    return s / (x1 - x0 + 1);
}

}  // namespace

SlotEdges slotEdges(const capture::Frame& f, const capture::Box& c) {
    // Geometry measured on the 86x63 pitch: the slot face is ~67 px wide and
    // its bright frame line sits on the face's left (+0), right (+67) and
    // top (+0) edge, with a darker line 3-6 px inside. Offsets scale with
    // the pitch. Sampling only the middle of each edge keeps the stack
    // digits (top-left) out of it.
    const double sx = c.w / 86.0, sy = c.h / 63.0;
    const auto ox = [&](double v) { return static_cast<int>(v * sx + 0.5); };
    const auto oy = [&](double v) { return static_cast<int>(v * sy + 0.5); };
    const int faceW = ox(67);
    const int y0 = c.y + oy(15), y1 = c.y + oy(45);
    const int x0 = c.x + ox(15), x1 = c.x + ox(50);

    double left = 0, right = 0, top = 0;
    for (int d = -1; d <= 1; ++d) {
        left = std::max(left, columnMean(f, c.x + d, y0, y1));
        right = std::max(right, columnMean(f, c.x + faceW + d, y0, y1));
        top = std::max(top, rowMean(f, c.y + d, x0, x1));
    }
    double inL = 0, inR = 0, inT = 0;
    for (int d = 3; d <= 5; ++d) {
        inL += columnMean(f, c.x + ox(d), y0, y1) / 3;
        inR += columnMean(f, c.x + faceW - ox(d), y0, y1) / 3;
        inT += rowMean(f, c.y + oy(d + 1), x0, x1) / 3;
    }
    // Contrast, not absolute brightness: the panel is translucent and the
    // 3D scene behind it shifts every level by 10+ (measured 48-56 in shade
    // vs 59-68 in sunlight), but line and interior shift together.
    return {left - inL, right - inR, top - inT};
}

capture::Box inset(const capture::Box& cell, double pad) {
    // int() truncation, as in the Python original.
    const int px = static_cast<int>(cell.w * pad), py = static_cast<int>(cell.h * pad);
    return {cell.x + px, cell.y + py, cell.w - 2 * px, cell.h - 2 * py};
}

double colourSpread(const capture::Frame& f, const capture::Box& box) {
    const auto b = clip(f, box);
    const double n = static_cast<double>(b.w) * b.h;
    if (n == 0) return 0.0;
    std::array<double, 3> sum{}, sq{};
    for (int y = b.y; y < b.y + b.h; ++y)
        for (int x = b.x; x < b.x + b.w; ++x) {
            const auto* p = f.pixel(x, y);
            for (int c = 0; c < 3; ++c) {
                sum[c] += p[c];
                sq[c] += double(p[c]) * p[c];
            }
        }
    double spread = 0;
    for (int c = 0; c < 3; ++c) {
        const double mean = sum[c] / n;
        spread += std::sqrt(std::max(0.0, sq[c] / n - mean * mean));  // population std, as numpy
    }
    return spread / 3.0;
}

int countInRange(const capture::Frame& f, const capture::Box& box, RGB lo, RGB hi) {
    const auto b = clip(f, box);
    int n = 0;
    for (int y = b.y; y < b.y + b.h; ++y)
        for (int x = b.x; x < b.x + b.w; ++x) {
            const auto* p = f.pixel(x, y);  // B, G, R
            const std::uint8_t r = p[2], g = p[1], bl = p[0];
            n += r >= lo[0] && r <= hi[0] && g >= lo[1] && g <= hi[1] && bl >= lo[2] && bl <= hi[2];
        }
    return n;
}

int stackInk(const capture::Frame& f, const capture::Box& cell) {
    const capture::Box digits{cell.x + 1, cell.y + 1, static_cast<int>(cell.w * 0.70) - 1,
                              static_cast<int>(cell.h * 0.38) - 1};
    const auto b = clip(f, digits);
    int n = 0;
    for (int y = b.y; y < b.y + b.h; ++y)
        for (int x = b.x; x < b.x + b.w; ++x) {
            const auto* p = f.pixel(x, y);
            const int r = p[2], g = p[1], bl = p[0];
            n += r > 120 && g > 120 && bl < 64 && std::abs(r - g) <= 40;
        }
    return n;
}

}  // namespace readers
