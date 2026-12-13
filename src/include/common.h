#pragma once

struct Vector2 { float x, y; };
enum class EntityState { IDLE, BUSY, AGGRO, STUNNED };

inline constexpr float DEFAULT_DPI_SCALE_FACTOR = 1.5f;
