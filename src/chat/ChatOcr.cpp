#include "ChatOcr.h"

#include <array>
#include <sstream>
#include <utility>

#include "chatocr_ffi.h"

namespace chat {

capture::Result<ChatOcr> ChatOcr::open(const std::string& engine, const std::string& device) {
    std::array<char, 512> err{};
    ::ChatOcr* h = chatocr_open(engine.c_str(), device.c_str(), err.data(), err.size());
    if (!h) return std::unexpected(std::string("chat OCR: ") + err.data());
    return ChatOcr(h);
}

ChatOcr& ChatOcr::operator=(ChatOcr&& o) noexcept {
    if (this != &o) {
        if (h_) chatocr_close(h_);
        h_ = std::exchange(o.h_, nullptr);
    }
    return *this;
}

ChatOcr::~ChatOcr() {
    if (h_) chatocr_close(h_);
}

capture::Result<ChatOcr::Poll> ChatOcr::process(const capture::Frame& f, double now) {
    if (f.empty()) return std::unexpected("empty chat frame");
    ChatOcrState s{};
    std::string lines(16 * 1024, '\0');
    std::array<char, 512> err{};
    const int rc = chatocr_process(h_, f.bgra.data(), static_cast<std::uint32_t>(f.width),
                                   static_cast<std::uint32_t>(f.height), static_cast<std::size_t>(f.width) * 4, now,
                                   &s, lines.data(), lines.size(), err.data(), err.size());
    if (rc != 0) return std::unexpected(std::string("chat OCR: ") + err.data());

    Poll p;
    p.state = {s.new_lines, s.stuns, s.level_ups, s.pickpockets, s.coins, s.stun_remaining,
               s.seconds_since_activity, s.seconds_since_alert, s.ocr_ms};
    lines.resize(lines.find('\0'));
    std::istringstream in(lines);
    for (std::string l; std::getline(in, l);)
        if (!l.empty()) p.newLines.push_back(std::move(l));
    return p;
}

}  // namespace chat
