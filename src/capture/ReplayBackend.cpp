#include <algorithm>
#include <cctype>
#include <filesystem>

#include "Backend.h"

namespace capture {

ReplayBackend::ReplayBackend(std::string directory) : dir_(std::move(directory)) {
    std::error_code ec;
    for (const auto& e : std::filesystem::directory_iterator(dir_, ec)) {
        if (!e.is_regular_file()) continue;
        auto ext = e.path().extension().string();
        std::ranges::transform(ext, ext.begin(), [](unsigned char c) { return char(std::tolower(c)); });
        if (ext == ".bmp") files_.push_back(e.path().string());
    }
    std::ranges::sort(files_);
}

Result<const Frame*> ReplayBackend::current() {
    if (index_ >= files_.size()) return std::unexpected("no .bmp frames in " + dir_);
    if (loaded_ != index_) {
        auto f = readBmp(files_[index_]);
        if (!f) return std::unexpected(f.error());
        frame_ = std::move(*f);
        loaded_ = index_;
    }
    return &frame_;
}

Result<void> ReplayBackend::available() {
    return current().transform([](const Frame*) {});
}

Result<Size> ReplayBackend::clientSize(WindowHandle) {
    return current().transform([](const Frame* f) { return Size{f->width, f->height}; });
}

Result<Frame> ReplayBackend::grab(WindowHandle, const Box& box) {
    return current().and_then([&](const Frame* f) { return crop(*f, box); });
}

bool ReplayBackend::advance() {
    if (index_ + 1 >= files_.size()) return false;
    ++index_;
    return true;
}

#ifndef _WIN32
std::vector<std::string> backendNames() { return {"replay:<dir>"}; }
Result<std::unique_ptr<CaptureBackend>> makeBackend(const std::string& name) {
    if (name.starts_with("replay:")) return std::make_unique<ReplayBackend>(name.substr(7));
    return std::unexpected("only replay:<dir> is available on this platform");
}
#endif

}  // namespace capture
