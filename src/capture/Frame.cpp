#include "Frame.h"

#include <algorithm>
#include <cstring>
#include <fstream>
#include <iterator>

namespace capture {

Result<Frame> crop(const Frame& src, const Box& box) {
    const int x0 = std::max(0, box.x), y0 = std::max(0, box.y);
    const int x1 = std::min(src.width, box.x + box.w), y1 = std::min(src.height, box.y + box.h);
    if (x1 <= x0 || y1 <= y0) return std::unexpected("box lies outside the frame");
    Frame out(x1 - x0, y1 - y0);
    for (int y = 0; y < out.height; ++y)
        std::memcpy(out.pixel(0, y), src.pixel(x0, y0 + y), static_cast<std::size_t>(out.width) * 4);
    return out;
}

namespace {

void put16(std::ofstream& f, std::uint16_t v) { f.put(char(v & 0xFF)); f.put(char(v >> 8)); }
void put32(std::ofstream& f, std::uint32_t v) {
    for (int i = 0; i < 4; ++i) f.put(char((v >> (8 * i)) & 0xFF));
}
std::uint32_t get32(const std::uint8_t* p) {
    return std::uint32_t(p[0]) | std::uint32_t(p[1]) << 8 | std::uint32_t(p[2]) << 16 | std::uint32_t(p[3]) << 24;
}
std::uint16_t get16(const std::uint8_t* p) { return std::uint16_t(p[0] | p[1] << 8); }

}  // namespace

Result<void> writeBmp(const std::string& path, const Frame& fr) {
    if (fr.empty()) return std::unexpected("empty frame");
    const std::uint32_t rowBytes = (static_cast<std::uint32_t>(fr.width) * 3 + 3) & ~3u;
    const std::uint32_t imageBytes = rowBytes * static_cast<std::uint32_t>(fr.height);
    std::ofstream f(path, std::ios::binary);
    if (!f) return std::unexpected("cannot open " + path);
    f.put('B'); f.put('M');
    put32(f, 54 + imageBytes); put32(f, 0); put32(f, 54);
    put32(f, 40); put32(f, std::uint32_t(fr.width)); put32(f, std::uint32_t(fr.height));
    put16(f, 1); put16(f, 24); put32(f, 0); put32(f, imageBytes);
    put32(f, 2835); put32(f, 2835); put32(f, 0); put32(f, 0);
    std::vector<char> row(rowBytes, 0);
    for (int y = fr.height - 1; y >= 0; --y) {
        const std::uint8_t* p = fr.pixel(0, y);
        for (int x = 0; x < fr.width; ++x) {
            row[x * 3 + 0] = char(p[x * 4 + 0]);
            row[x * 3 + 1] = char(p[x * 4 + 1]);
            row[x * 3 + 2] = char(p[x * 4 + 2]);
        }
        f.write(row.data(), rowBytes);
    }
    if (!f) return std::unexpected("write failed: " + path);
    return {};
}

Result<Frame> readBmp(const std::string& path) {
    std::ifstream f(path, std::ios::binary);
    if (!f) return std::unexpected("cannot open " + path);
    const std::vector<std::uint8_t> data((std::istreambuf_iterator<char>(f)), std::istreambuf_iterator<char>());
    if (data.size() < 54 || data[0] != 'B' || data[1] != 'M') return std::unexpected("not a BMP: " + path);
    const std::uint32_t offset = get32(&data[10]);
    const auto width = static_cast<std::int32_t>(get32(&data[18]));
    const auto rawHeight = static_cast<std::int32_t>(get32(&data[22]));
    const std::uint16_t bpp = get16(&data[28]);
    const std::uint32_t compression = get32(&data[30]);
    // BI_RGB only; 32-bit BI_BITFIELDS with the standard BGRA masks is also accepted.
    if ((bpp != 24 && bpp != 32) || (compression != 0 && !(compression == 3 && bpp == 32)))
        return std::unexpected("unsupported BMP format: " + path);
    if (width <= 0 || width > 65535 || rawHeight == 0 || rawHeight > 65535 || rawHeight < -65535)
        return std::unexpected("bad BMP dimensions: " + path);
    const bool bottomUp = rawHeight > 0;
    const int height = bottomUp ? rawHeight : -rawHeight;
    const std::size_t bytesPerPixel = bpp / 8;
    const std::size_t rowBytes = (static_cast<std::size_t>(width) * bytesPerPixel + 3) & ~std::size_t(3);
    if (offset > data.size() || data.size() - offset < rowBytes * static_cast<std::size_t>(height))
        return std::unexpected("truncated BMP: " + path);
    Frame fr(width, height);
    for (int y = 0; y < height; ++y) {
        const std::uint8_t* src = &data[offset + rowBytes * static_cast<std::size_t>(bottomUp ? height - 1 - y : y)];
        std::uint8_t* dst = fr.pixel(0, y);
        for (int x = 0; x < width; ++x) {
            dst[x * 4 + 0] = src[x * bytesPerPixel + 0];
            dst[x * 4 + 1] = src[x * bytesPerPixel + 1];
            dst[x * 4 + 2] = src[x * bytesPerPixel + 2];
            dst[x * 4 + 3] = 255;
        }
    }
    return fr;
}

}  // namespace capture
