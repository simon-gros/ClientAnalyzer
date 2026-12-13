#include "Readers.h"

#include <format>

namespace readers {

Backpack readBackpack(const capture::Frame& frame, const capture::Grid& g, const BackpackConfig& cfg) {
    Backpack bp;
    bp.capacity = cfg.capacity;
    bp.slots.reserve(static_cast<std::size_t>(g.cols) * g.rows);
    for (int row = 0; row < g.rows; ++row)
        for (int col = 0; col < g.cols; ++col) {
            const capture::Box cell{g.x0 + col * g.cellW, g.y0 + row * g.cellH, g.cellW, g.cellH};
            Slot s;
            s.spread = colourSpread(frame, inset(cell, cfg.pad));
            s.occupied = s.spread > cfg.occupiedSpread;
            s.ink = stackInk(frame, cell);
            s.edges = slotEdges(frame, cell);
            const auto side = [&](double v) { return v >= cfg.sideContrastLo && v <= cfg.sideContrastHi; };
            s.obscured = !(side(s.edges.left) && side(s.edges.right));
            bp.occupied += s.occupied;
            bp.obscured += s.obscured;
            bp.slots.push_back(s);
        }
    // Two independent tells: any slot whose frame is hidden, and (upstream's
    // check) more occupied cells than the pack can hold.
    bp.valid = bp.obscured == 0 && bp.occupied <= cfg.capacity;
    return bp;
}

Icon readIcon(const capture::Frame& frame, const IconConfig& cfg) {
    Icon ic;
    ic.ringPixels = countInRange(frame, {0, 0, frame.width, frame.height}, cfg.lo, cfg.hi);
    ic.present = ic.ringPixels >= cfg.presentAbove;
    return ic;
}

Observation observe(capture::CaptureBackend& backend, capture::WindowHandle h, const Layout& layout,
                    const BackpackConfig& bcfg, const IconConfig& icfg) {
    Observation o;
    auto size = backend.clientSize(h);
    if (!size) {
        o.errors.push_back(size.error());
        return o;
    }
    o.window = true;

    const auto packBox = capture::resolve(layout.backpack, size->w, size->h);
    if (!layout.backpack.grid) {
        o.errors.push_back("backpack region has no grid");
    } else if (auto f = backend.grab(h, packBox); f) {
        o.backpack = readBackpack(*f, *layout.backpack.grid, bcfg);
    } else {
        o.errors.push_back("backpack: " + f.error());
    }

    if (auto f = backend.grab(h, capture::resolve(layout.activityIcon, size->w, size->h)); f)
        o.icon = readIcon(*f, icfg);
    else
        o.errors.push_back("icon: " + f.error());
    return o;
}

std::string toSnapshot(const Observation& o) {
    if (!o.window) return {};  // blank line = Loading in ClientAnalyzer
    std::string line = "Player";
    if (o.backpack && o.backpack->valid)
        line += std::format("|Inventory|Slots={}|Free={}", o.backpack->occupied, o.backpack->free());
    if (o.icon) line += std::format("|ActivityIcon={}", o.icon->present ? 1 : 0);
    if (o.chat)
        line += std::format("|PickpocketCooldown={:.1f}|Pickpockets={}|Coins={}|Stuns={}", o.chat->stunRemaining,
                            o.chat->pickpockets, o.chat->coins, o.chat->stuns);
    return line;
}

}  // namespace readers
