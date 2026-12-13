#pragma once
#include "Types.h"
#include <ostream>

class ActionLog {
    std::ostream& out;
public:
    explicit ActionLog(std::ostream& stream) : out(stream) {}
    void click(Vector2 p) { out << "[simulation] click " << p.x << ',' << p.y << '\n'; }
    void key(char k) { out << "[simulation] key " << k << '\n'; }
};
