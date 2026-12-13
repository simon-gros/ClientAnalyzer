// Pixel-reader tests on synthetic frames. Values mirror what was measured on
// the live client: empty slot background ~RGB(37,37,37), stack digits
// bright yellow, activity ring orange.

#include <print>

#include "readers/Readers.h"

using namespace capture;
using namespace readers;

namespace {

int failures = 0;

#define CHECK(cond)                                                              \
    do {                                                                         \
        if (!(cond)) {                                                           \
            std::println(stderr, "FAIL {}:{}: {}", __FILE__, __LINE__, #cond);   \
            ++failures;                                                          \
        }                                                                        \
    } while (0)

void fill(Frame& f, const Box& b, RGB c) {
    for (int y = b.y; y < b.y + b.h; ++y)
        for (int x = b.x; x < b.x + b.w; ++x) {
            auto* p = f.pixel(x, y);
            p[0] = c[2]; p[1] = c[1]; p[2] = c[0]; p[3] = 255;
        }
}

// A busy icon: alternating colours give a large per-channel spread.
void icon(Frame& f, const Box& b) {
    for (int y = b.y; y < b.y + b.h; ++y)
        for (int x = b.x; x < b.x + b.w; ++x) {
            auto* p = f.pixel(x, y);
            const bool odd = (x + y) % 2;
            p[0] = odd ? 20 : 160; p[1] = odd ? 90 : 140; p[2] = odd ? 200 : 60;
        }
}

const Grid kGrid{11, 10, 86, 63, 4, 7};  // measured Windows layout

Box cellBox(int i) { return {kGrid.x0 + (i % 4) * kGrid.cellW, kGrid.y0 + (i / 4) * kGrid.cellH, kGrid.cellW, kGrid.cellH}; }

// Flat slot background with each slot's bright frame lines, as measured:
// left (+0), right (+67) and top (+0) at ~52 luminance over ~37.
Frame emptyPack() {
    Frame f(360, 470);
    fill(f, {0, 0, f.width, f.height}, {37, 37, 37});
    for (int i = 0; i < 28; ++i) {
        const Box c = cellBox(i);
        fill(f, {c.x, c.y, 1, 58}, {52, 52, 52});
        fill(f, {c.x + 67, c.y, 1, 58}, {52, 52, 52});
        fill(f, {c.x, c.y, 68, 1}, {52, 52, 52});
    }
    return f;
}

void testEmptyPack() {
    const auto bp = readBackpack(emptyPack(), kGrid);
    CHECK(bp.valid);
    CHECK(bp.occupied == 0);
    CHECK(bp.free() == 28);
    CHECK(bp.slots.size() == 28);
    CHECK(bp.obscured == 0);
    CHECK(!bp.slots[0].obscured);
    CHECK(bp.slots[0].spread < 8.0);  // frame line inside the inset, as on the live client (3.2)
}

void testTooltipInvalidates() {
    // Measured live: a hover tooltip over 6 empty slots read them as
    // occupied. Its dark body hides the slot frame lines.
    Frame f = emptyPack();
    icon(f, inset(cellBox(0), 0.3));
    fill(f, {cellBox(5).x - 5, cellBox(5).y + 5, 250, 110}, {22, 22, 22});
    fill(f, {cellBox(5).x + 20, cellBox(5).y + 30, 150, 20}, {230, 230, 230});  // tooltip text
    const auto bp = readBackpack(f, kGrid);
    CHECK(bp.obscured > 0);
    CHECK(!bp.valid);
    CHECK(bp.slots[5].obscured);
    CHECK(!bp.slots[0].obscured);
    CHECK(!bp.slots[27].obscured);
}

void testOccupiedSlotsAndInk() {
    Frame f = emptyPack();
    for (int i : {0, 1, 5, 27}) icon(f, inset(cellBox(i), 0.3));  // real icons stay clear of the slot frame
    // Stack digits in slot 1's top-left corner.
    const Box c = cellBox(1);
    fill(f, {c.x + 3, c.y + 3, 12, 10}, {230, 230, 40});
    const auto bp = readBackpack(f, kGrid);
    CHECK(bp.occupied == 4);
    CHECK(bp.free() == 24);
    CHECK(bp.slots[0].occupied && bp.slots[1].occupied && bp.slots[5].occupied && bp.slots[27].occupied);
    CHECK(!bp.slots[2].occupied);
    CHECK(bp.slots[1].ink == 120);
    CHECK(bp.slots[0].ink == 0);
}

void testDigitsAloneDoNotOccupy() {
    // Stack digits sit in the corner that the 22% inset excludes.
    Frame f = emptyPack();
    const Box c = cellBox(3);
    fill(f, {c.x + 2, c.y + 2, 10, 8}, {230, 230, 40});
    const auto bp = readBackpack(f, kGrid);
    CHECK(!bp.slots[3].occupied);
    CHECK(bp.slots[3].ink > 0);
}

void testParchmentIsNotInk() {
    // Measured parchment icon colours must not count as stack digits.
    Frame f = emptyPack();
    const Box c = cellBox(2);
    fill(f, {c.x + 2, c.y + 2, 30, 15}, {160, 144, 96});
    fill(f, {c.x + 32, c.y + 2, 10, 15}, {192, 160, 112});
    CHECK(readBackpack(f, kGrid).slots[2].ink == 0);
}

void testOverlayInvalidates() {
    Frame f = emptyPack();
    icon(f, {0, 0, f.width, f.height});  // an interface drawn over everything
    BackpackConfig cfg;
    cfg.capacity = 20;  // a grid with more cells than the pack can hold
    const auto bp = readBackpack(f, kGrid, cfg);
    CHECK(bp.occupied == 28);
    CHECK(!bp.valid);
}

void testIcon() {
    Frame f(110, 92);
    fill(f, {0, 0, 110, 92}, {200, 30, 30});  // scenery, red - outside the ring range
    CHECK(!readIcon(f).present);
    fill(f, {20, 10, 20, 15}, {240, 140, 40});  // 300 ring pixels
    const auto ic = readIcon(f);
    CHECK(ic.ringPixels == 300);
    CHECK(ic.present);
}

void testSnapshot() {
    Observation o;
    CHECK(toSnapshot(o).empty());
    o.window = true;
    CHECK(toSnapshot(o) == "Player");
    Backpack bp;
    bp.valid = true; bp.occupied = 11; bp.capacity = 28;
    o.backpack = bp;
    o.icon = Icon{328, true};
    CHECK(toSnapshot(o) == "Player|Inventory|Slots=11|Free=17|ActivityIcon=1");
    o.backpack->valid = false;
    CHECK(toSnapshot(o) == "Player|ActivityIcon=1");
}

}  // namespace

int main() {
    testEmptyPack();
    testTooltipInvalidates();
    testOccupiedSlotsAndInk();
    testDigitsAloneDoNotOccupy();
    testParchmentIsNotInk();
    testOverlayInvalidates();
    testIcon();
    testSnapshot();
    if (failures) { std::println(stderr, "{} check(s) failed", failures); return 1; }
    std::println("reader tests passed");
    return 0;
}
