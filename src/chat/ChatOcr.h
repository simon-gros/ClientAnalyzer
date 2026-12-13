#pragma once
// RAII wrapper over the Rust clientcore library (rust/clientcore, C ABI in
// chatocr_ffi.h): OCR of the chat region, line dedup, thieving events.

#include <string>
#include <utility>
#include <vector>

#include "capture/Frame.h"
#include "readers/Readers.h"

struct ChatOcr;  // opaque, from chatocr_ffi.h

namespace chat {

class ChatOcr {
public:
    // engine: ppocr-medium (default) | ppocr-small | ppocr-tiny | winocr
    // device: gpu (DirectML, CPU fallback) | cpu
    [[nodiscard]] static capture::Result<ChatOcr> open(const std::string& engine = "ppocr-medium",
                                                       const std::string& device = "gpu");
    ChatOcr(ChatOcr&& o) noexcept : h_(std::exchange(o.h_, nullptr)) {}
    ChatOcr& operator=(ChatOcr&& o) noexcept;
    ChatOcr(const ChatOcr&) = delete;
    ChatOcr& operator=(const ChatOcr&) = delete;
    ~ChatOcr();

    struct Poll {
        readers::ChatSnapshot state;
        std::vector<std::string> newLines;
    };
    // `now` is a monotonic clock in seconds.
    [[nodiscard]] capture::Result<Poll> process(const capture::Frame& chatRegion, double now);

private:
    explicit ChatOcr(::ChatOcr* h) : h_(h) {}
    ::ChatOcr* h_ = nullptr;
};

}  // namespace chat
