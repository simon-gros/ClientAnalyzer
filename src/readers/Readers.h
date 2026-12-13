#pragma once
// Interface readers: one region's pixels in, a typed observation out.
// No OCR here - these are the pixel-only readers. Chat OCR comes separately.

#include <optional>
#include <string>
#include <vector>

#include "Pixels.h"
#include "capture/Backend.h"
#include "capture/Region.h"

namespace readers {

// Where things are on screen. Defaults were measured on RS3 NXT on Windows,
// 3840x2036 client, default interface scaling, with Backpack docked left of
// Skills. Override any region from the command line if your layout differs.
struct Layout {
    capture::Region backpack{capture::Anchor::BottomRight, -450, -106, 360, 470,
                             capture::Grid{11, 10, 86, 63, 4, 7}};
    capture::Region activityIcon{capture::Anchor::TopCenter, 0, 4, 110, 92, std::nullopt};
    capture::Region chat{capture::Anchor::BottomLeft, 5, -36, 600, 650, std::nullopt};
};

struct BackpackConfig {
    int capacity = 28;
    double pad = 0.22;
    double occupiedSpread = 8.0;  // screen-watcher cell_threshold
    // Side frame-line contrast band for a visible slot (see slotEdges for why
    // it is relative). Measured over three live frames - shade, sunlight,
    // full and empty slots - every clean side read 18-27. Under a hover
    // tooltip each covered slot had a side at -87..15 or 36..84. The top
    // line is reported but not used: tall icons reach it and the first row
    // borders the tab strip, so it drops to -5 on clean slots.
    double sideContrastLo = 8.0, sideContrastHi = 34.0;
};

struct Slot {
    bool occupied = false;
    double spread = 0.0;
    int ink = 0;  // stack-digit pixels
    bool obscured = false;  // slot frame not visible - tooltip or interface on top
    SlotEdges edges;
};

struct Backpack {
    // False when anything covers the grid. A covered empty slot reads as
    // occupied (a hover tooltip turned 3 items into 9), so the whole frame
    // is dropped rather than partly trusted.
    bool valid = false;
    int occupied = 0;
    int obscured = 0;
    int capacity = 0;
    std::vector<Slot> slots;
    [[nodiscard]] int free() const { return capacity > occupied ? capacity - occupied : 0; }
};

struct IconConfig {
    RGB lo{150, 80, 0}, hi{255, 200, 90};  // orange progress ring
    int presentAbove = 200;
};

struct Icon {
    int ringPixels = 0;
    bool present = false;
};

// `frame` is the region's own capture; `grid` is relative to its top-left.
[[nodiscard]] Backpack readBackpack(const capture::Frame& frame, const capture::Grid& grid,
                                    const BackpackConfig& cfg = {});
[[nodiscard]] Icon readIcon(const capture::Frame& frame, const IconConfig& cfg = {});

// Chat-derived thieving state (filled by the Rust chat OCR, src/chat/).
// Plain data here so the pixel readers do not depend on the OCR library.
struct ChatSnapshot {
    unsigned newLines = 0, stuns = 0, levelUps = 0;
    unsigned long long pickpockets = 0, coins = 0;
    double stunRemaining = 0;          // seconds
    double secondsSinceActivity = -1;  // -1 = never
    double secondsSinceAlert = -1;
    double ocrMs = 0;
};

// One poll of everything the readers know.
struct Observation {
    bool window = false;
    std::optional<Backpack> backpack;
    std::optional<Icon> icon;
    std::optional<ChatSnapshot> chat;
    std::vector<std::string> errors;
};

[[nodiscard]] Observation observe(capture::CaptureBackend& backend, capture::WindowHandle h, const Layout& layout,
                                  const BackpackConfig& bcfg = {}, const IconConfig& icfg = {});

// One ClientAnalyzer snapshot line: `|`-separated fields, `=` for values.
// Player when the client is captured; Inventory when the backpack read is
// trustworthy; chat fields when chat OCR ran. Example:
// "Player|Inventory|Slots=11|Free=17|ActivityIcon=1|PickpocketCooldown=0|Pickpockets=7|Coins=3185".
[[nodiscard]] std::string toSnapshot(const Observation& o);

}  // namespace readers
