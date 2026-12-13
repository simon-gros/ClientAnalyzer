#pragma once
#include <string_view>

namespace scanner {
// Byte index within this snapshot only. No fixed layout assumed.
inline auto findLabel(std::string_view snapshot, std::string_view label) {
    return label.empty() ? std::string_view::npos : snapshot.find(label);
}
}
