#pragma once

#include <string>
#ifdef _WIN32
#include <windows.h>
#endif

struct Vector2 { float x, y; };
enum class EntityState { IDLE, BUSY, AGGRO, STUNNED };

#ifdef _WIN32
inline constexpr DWORD PROCESS_ACCESS_RIGHTS = PROCESS_VM_READ | PROCESS_QUERY_INFORMATION;
inline HANDLE hGameProcess = nullptr;
#endif

inline void* g_PlayerBaseAddr = nullptr;
inline void* g_InventoryBaseAddr = nullptr;
inline constexpr float DEFAULT_DPI_SCALE_FACTOR = 1.5f;
