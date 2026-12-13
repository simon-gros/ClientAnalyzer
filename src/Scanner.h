#pragma once
#include <charconv>
#include <cmath>
#include <optional>
#include <string_view>

// Parses pipe-delimited demo records. Offsets refer to the input text.
class Scanner {
public:
    bool Init(std::string_view snapshot) {
        player_.reset();
        inventory_.reset();
        weight_.reset();
        if (snapshot.empty()) return false;
        std::size_t start = 0;
        while (start < snapshot.size()) {
            const auto end = snapshot.find('|', start);
            const auto field = snapshot.substr(start, end - start);
            const auto separator = field.find('=');
            const auto key = field.substr(0, separator);
            if (key == "Player" && !player_) player_ = start;
            if (key == "Inventory" && !inventory_) inventory_ = start;
            if (key == "CurrentWeight" && separator != field.npos && !weight_)
                weight_ = ParseWeight(field.substr(separator + 1));
            if (end == snapshot.npos) break;
            start = end + 1;
        }
        return true;
    }

    std::optional<std::size_t> LocatePlayerEntity() const { return player_; }
    bool DetectInventoryStructure() const { return inventory_.has_value(); }
    std::optional<std::size_t> InventoryOffset() const { return inventory_; }
    std::optional<float> CurrentWeight() const { return weight_; }

private:
    static std::optional<float> ParseWeight(std::string_view text) {
        if (text.empty()) return std::nullopt;
        float value{};
        const auto end = text.data() + text.size();
        const auto parsed = std::from_chars(text.data(), end, value);
        if (parsed.ec != std::errc{} || parsed.ptr != end || !std::isfinite(value))
            return std::nullopt;
        return value;
    }
    std::optional<std::size_t> player_, inventory_;
    std::optional<float> weight_;
};
