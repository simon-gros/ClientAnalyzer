// Platform-independent tests for regions, frames, BMP I/O and replay.
// Live backends need a desktop session and are exercised through
// ClientCapture instead.

#include <filesystem>
#include <print>
#include <string>

#include "capture/Backend.h"
#include "capture/Frame.h"
#include "capture/Region.h"

using namespace capture;

namespace {

int failures = 0;

#define CHECK(cond)                                                              \
    do {                                                                         \
        if (!(cond)) {                                                           \
            std::println(stderr, "FAIL {}:{}: {}", __FILE__, __LINE__, #cond);   \
            ++failures;                                                          \
        }                                                                        \
    } while (0)

Region reg(Anchor a, int dx, int dy, int w, int h) { return Region{a, dx, dy, w, h, std::nullopt}; }

// Expected values worked by hand from screen-watcher's Region.resolve formula
// for the thieving profile's regions at 3840x2058, so the port is pinned to
// the original behaviour.
void testResolveMatchesScreenWatcher() {
    CHECK((resolve(reg(Anchor::TopLeft, 20, 100, 410, 105), 3840, 2058) == Box{20, 100, 410, 105}));
    CHECK((resolve(reg(Anchor::BottomLeft, 5, -36, 600, 650), 3840, 2058) == Box{5, 1372, 600, 650}));
    CHECK((resolve(reg(Anchor::BottomRight, -13, -38, 330, 560), 3840, 2058) == Box{3497, 1460, 330, 560}));
    CHECK((resolve(reg(Anchor::BottomCenter, -29, -132, 825, 60), 3840, 2058) == Box{1478, 1866, 825, 60}));
    CHECK((resolve(reg(Anchor::TopCenter, 0, 4, 110, 92), 3840, 2058) == Box{1865, 4, 110, 92}));
}

void testResolveClampsAndFloors() {
    // Larger than the window: shrinks to fit and pins to the origin.
    CHECK((resolve(reg(Anchor::TopLeft, 50, 50, 900, 900), 800, 600) == Box{0, 0, 800, 600}));
    // Pushed past the right/bottom edge: slides back inside.
    CHECK((resolve(reg(Anchor::TopLeft, 790, 590, 20, 20), 800, 600) == Box{780, 580, 20, 20}));
    // Odd remainder centres with floor division, like Python's //.
    CHECK((resolve(reg(Anchor::Center, 0, 0, 10, 10), 101, 101) == Box{45, 45, 10, 10}));
    CHECK((resolve(reg(Anchor::Center, -3, 0, 10, 10), 101, 101) == Box{42, 45, 10, 10}));
}

void testParseRegion() {
    auto r = parseRegion("bottom-left,5,-36,600,650");
    CHECK(r.has_value());
    CHECK(r && r->anchor == Anchor::BottomLeft && r->dx == 5 && r->dy == -36 && r->w == 600 && r->h == 650);
    CHECK(parseRegion("top-center,+0,4,110,92").has_value());
    CHECK(!parseRegion("middle,0,0,1,1"));
    CHECK(!parseRegion("top-left,0,0,1"));
    CHECK(!parseRegion("top-left,0,0,0,5"));
    CHECK(!parseRegion("top-left,0,x,5,5"));
    CHECK(!parseRegion("top-left,0,0,5,5,"));
}

void testGridCells() {
    Region r = reg(Anchor::BottomRight, -13, -38, 330, 560);
    r.grid = Grid{17, 86, 61, 55, 5, 6};
    const Box at = resolve(r, 3840, 2058);
    const auto cells = gridCells(r, at);
    CHECK(cells.size() == 30);
    CHECK((cells.front() == Box{at.x + 17, at.y + 86, 61, 55}));
    CHECK((cells.back() == Box{at.x + 17 + 4 * 61, at.y + 86 + 5 * 55, 61, 55}));
}

Frame gradient(int w, int h) {
    Frame f(w, h);
    for (int y = 0; y < h; ++y)
        for (int x = 0; x < w; ++x) {
            auto* p = f.pixel(x, y);
            p[0] = std::uint8_t(x * 7);
            p[1] = std::uint8_t(y * 11);
            p[2] = std::uint8_t(x + y);
            p[3] = 255;
        }
    return f;
}

void testCrop() {
    const Frame f = gradient(20, 10);
    auto c = crop(f, {5, 2, 4, 3});
    CHECK(c && c->width == 4 && c->height == 3);
    CHECK(c && c->pixel(0, 0)[0] == f.pixel(5, 2)[0] && c->pixel(3, 2)[1] == f.pixel(8, 4)[1]);
    auto clipped = crop(f, {18, 8, 10, 10});
    CHECK(clipped && clipped->width == 2 && clipped->height == 2);
    CHECK(!crop(f, {30, 30, 5, 5}));
}

std::filesystem::path scratchDir() {
    auto d = std::filesystem::temp_directory_path() / "ClientAnalyzerCaptureTests";
    std::filesystem::remove_all(d);
    std::filesystem::create_directories(d);
    return d;
}

void testBmpRoundTrip() {
    const auto dir = scratchDir();
    const Frame f = gradient(13, 7);  // odd width exercises row padding
    const auto path = (dir / "a.bmp").string();
    CHECK(writeBmp(path, f).has_value());
    auto back = readBmp(path);
    CHECK(back && back->width == 13 && back->height == 7);
    CHECK(back && back->bgra == f.bgra);
    CHECK(!readBmp((dir / "missing.bmp").string()));
}

void testReplay() {
    const auto dir = scratchDir();
    Frame a = gradient(40, 30), b = gradient(40, 30);
    b.pixel(0, 0)[0] = 99;
    CHECK(writeBmp((dir / "frame00000.bmp").string(), a).has_value());
    CHECK(writeBmp((dir / "frame00001.bmp").string(), b).has_value());

    auto made = makeBackend("replay:" + dir.string());
    CHECK(made.has_value());
    if (!made) return;
    auto& replay = static_cast<ReplayBackend&>(**made);
    CHECK(replay.available().has_value());
    CHECK(replay.count() == 2);
    auto size = replay.clientSize(0);
    CHECK(size && size->w == 40 && size->h == 30);

    const Region chat = reg(Anchor::BottomLeft, 2, -1, 10, 5);
    auto first = replay.grab(0, resolve(chat, size->w, size->h));
    CHECK(first && first->width == 10 && first->height == 5);
    CHECK(replay.grab(0, {0, 0, 1, 1}).value().pixel(0, 0)[0] == 0);
    CHECK(replay.advance());
    CHECK(replay.grab(0, {0, 0, 1, 1}).value().pixel(0, 0)[0] == 99);
    CHECK(!replay.advance());

    CHECK(!ReplayBackend((dir / "empty").string()).available());
    CHECK(!makeBackend("nope"));
}

}  // namespace

int main() {
    testResolveMatchesScreenWatcher();
    testResolveClampsAndFloors();
    testParseRegion();
    testGridCells();
    testCrop();
    testBmpRoundTrip();
    testReplay();
    if (failures) { std::println(stderr, "{} check(s) failed", failures); return 1; }
    std::println("capture tests passed");
    return 0;
}
