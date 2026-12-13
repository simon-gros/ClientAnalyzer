#pragma once
// CPU-side pixel buffer shared by every backend.

#include <cstddef>
#include <cstdint>
#include <expected>
#include <span>
#include <string>
#include <vector>

#include "Region.h"

namespace capture {

// Tightly packed, top-down, 4 bytes per pixel in B,G,R,A order - the native
// layout of both GDI DIB sections and DXGI B8G8R8A8 textures, so neither
// backend has to swizzle.
struct Frame {
    int width = 0, height = 0;
    std::vector<std::uint8_t> bgra;

    Frame() = default;
    Frame(int w, int h) : width(w), height(h), bgra(static_cast<std::size_t>(w) * h * 4, 0) {}

    [[nodiscard]] bool empty() const { return width <= 0 || height <= 0; }
    [[nodiscard]] std::span<std::uint8_t> row(int y) {
        return {bgra.data() + static_cast<std::size_t>(y) * width * 4, static_cast<std::size_t>(width) * 4};
    }
    [[nodiscard]] std::span<const std::uint8_t> row(int y) const {
        return {bgra.data() + static_cast<std::size_t>(y) * width * 4, static_cast<std::size_t>(width) * 4};
    }
    [[nodiscard]] std::uint8_t* pixel(int x, int y) { return row(y).data() + static_cast<std::size_t>(x) * 4; }
    [[nodiscard]] const std::uint8_t* pixel(int x, int y) const { return row(y).data() + static_cast<std::size_t>(x) * 4; }
};

template <class T>
using Result = std::expected<T, std::string>;

// Copy `box` out of `src`. The box is clamped to the frame; an entirely
// outside box is an error.
[[nodiscard]] Result<Frame> crop(const Frame& src, const Box& box);

// Uncompressed BMP so shots open in anything on Windows with no image library.
// Writes 24-bit bottom-up; reads 24/32-bit BI_RGB in either row order.
[[nodiscard]] Result<void> writeBmp(const std::string& path, const Frame& f);
[[nodiscard]] Result<Frame> readBmp(const std::string& path);

}  // namespace capture
