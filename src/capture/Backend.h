#pragma once
// Capture backend interface - the Windows counterpart of screen-watcher's
// `CaptureBackend`. Read-only: backends only copy pixels out of a window.
// Nothing here sends input or touches the game process's memory.

#include <cstdint>
#include <memory>
#include <string>
#include <vector>

#include "Frame.h"
#include "Region.h"

namespace capture {

using WindowHandle = std::uintptr_t;  // HWND on Windows; ignored by replay

struct Size { int w = 0, h = 0; };

class CaptureBackend {
public:
    virtual ~CaptureBackend() = default;
    [[nodiscard]] virtual const char* name() const = 0;

    // Whether this backend can work on this host; the error explains a "no".
    [[nodiscard]] virtual Result<void> available() = 0;

    // Client-area size in physical pixels.
    [[nodiscard]] virtual Result<Size> clientSize(WindowHandle h) = 0;

    // Copy a client-relative box, clamped to the client area.
    [[nodiscard]] virtual Result<Frame> grab(WindowHandle h, const Box& box) = 0;

    [[nodiscard]] Result<Frame> grabClient(WindowHandle h) {
        return clientSize(h).and_then([&](Size s) { return grab(h, {0, 0, s.w, s.h}); });
    }
};

// Names accepted by makeBackend: "wgc", "gdi", "screen", "replay:<dir>".
[[nodiscard]] std::vector<std::string> backendNames();
[[nodiscard]] Result<std::unique_ptr<CaptureBackend>> makeBackend(const std::string& name);

// Plays back a directory of .bmp frames in name order. Works on any platform,
// so detectors can be developed and tested without a live client.
class ReplayBackend final : public CaptureBackend {
public:
    explicit ReplayBackend(std::string directory);
    [[nodiscard]] const char* name() const override { return "replay"; }
    [[nodiscard]] Result<void> available() override;
    [[nodiscard]] Result<Size> clientSize(WindowHandle) override;
    [[nodiscard]] Result<Frame> grab(WindowHandle, const Box& box) override;

    bool advance();  // next frame; false at the end
    [[nodiscard]] std::size_t index() const { return index_; }
    [[nodiscard]] std::size_t count() const { return files_.size(); }

private:
    Result<const Frame*> current();
    std::string dir_;
    std::vector<std::string> files_;
    std::size_t index_ = 0;
    std::size_t loaded_ = static_cast<std::size_t>(-1);
    Frame frame_;
};

}  // namespace capture
