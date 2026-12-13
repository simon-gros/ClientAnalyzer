#pragma once
// Read-only discovery of top-level windows. Equivalent of screen-watcher's
// `xdotool search --class`, but matched on the owning executable as well,
// because a window's class or title can be shared or change at runtime.

#include <cstdint>
#include <optional>
#include <string>
#include <vector>

#include "Backend.h"

namespace capture {

struct WindowInfo {
    WindowHandle handle = 0;
    std::uint32_t pid = 0;
    std::string exe;        // file name only, e.g. "rs2client.exe"
    std::string className;
    std::string title;
    Size client;            // physical pixels
    bool minimized = false;
};

// All fields optional; case-insensitive. exe and className must match
// exactly, title is a substring match.
struct WindowQuery {
    std::string exe, className, title;
};

// Make every coordinate in this process physical pixels. Must run before any
// window is measured; without it a 175%-scaled display reports logical sizes
// (the same 1.75x mismatch screen-watcher hit with KWin geometry).
void enableDpiAwareness();

[[nodiscard]] std::vector<WindowInfo> listWindows(const WindowQuery& q = {});

// Best match: the non-minimized window with the largest client area.
[[nodiscard]] std::optional<WindowInfo> findWindow(const WindowQuery& q);

}  // namespace capture
