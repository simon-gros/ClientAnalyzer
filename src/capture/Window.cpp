#include "Window.h"

#ifndef NOMINMAX
#define NOMINMAX
#endif
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>
#include <dwmapi.h>

#include <algorithm>
#include <cwctype>
#include <filesystem>

namespace capture {
namespace {

std::string toUtf8(const std::wstring& w) {
    if (w.empty()) return {};
    const int n = WideCharToMultiByte(CP_UTF8, 0, w.data(), int(w.size()), nullptr, 0, nullptr, nullptr);
    std::string s(static_cast<std::size_t>(n), '\0');
    WideCharToMultiByte(CP_UTF8, 0, w.data(), int(w.size()), s.data(), n, nullptr, nullptr);
    return s;
}

std::string lower(std::string s) {
    std::ranges::transform(s, s.begin(), [](unsigned char c) { return char(std::tolower(c)); });
    return s;
}

// Only PROCESS_QUERY_LIMITED_INFORMATION: enough for the image name, no
// access to the process's memory.
std::string exeName(DWORD pid) {
    HANDLE p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid);
    if (!p) return {};
    std::wstring buf(MAX_PATH * 4, L'\0');
    DWORD len = DWORD(buf.size());
    std::string name;
    if (QueryFullProcessImageNameW(p, 0, buf.data(), &len)) {
        buf.resize(len);
        name = toUtf8(std::filesystem::path(buf).filename().wstring());
    }
    CloseHandle(p);
    return name;
}

bool cloaked(HWND h) {
    DWORD c = 0;
    return SUCCEEDED(DwmGetWindowAttribute(h, DWMWA_CLOAKED, &c, sizeof c)) && c != 0;
}

struct EnumCtx {
    const WindowQuery* q;
    std::vector<WindowInfo>* out;
};

BOOL CALLBACK onWindow(HWND h, LPARAM lp) {
    auto& ctx = *reinterpret_cast<EnumCtx*>(lp);
    if (!IsWindowVisible(h) || cloaked(h) || GetWindow(h, GW_OWNER) != nullptr) return TRUE;

    WindowInfo w;
    w.handle = reinterpret_cast<WindowHandle>(h);
    DWORD pid = 0;
    GetWindowThreadProcessId(h, &pid);
    w.pid = pid;
    wchar_t cls[256]{};
    GetClassNameW(h, cls, 256);
    w.className = toUtf8(cls);
    std::wstring title(static_cast<std::size_t>(GetWindowTextLengthW(h)) + 1, L'\0');
    title.resize(static_cast<std::size_t>(GetWindowTextW(h, title.data(), int(title.size()))));
    w.title = toUtf8(title);
    w.exe = exeName(pid);
    w.minimized = IsIconic(h) != FALSE;
    RECT rc{};
    if (GetClientRect(h, &rc)) w.client = {rc.right - rc.left, rc.bottom - rc.top};

    const WindowQuery& q = *ctx.q;
    if (!q.exe.empty() && lower(w.exe) != lower(q.exe)) return TRUE;
    if (!q.className.empty() && lower(w.className) != lower(q.className)) return TRUE;
    if (!q.title.empty() && !lower(w.title).contains(lower(q.title))) return TRUE;
    if (q.exe.empty() && q.className.empty() && q.title.empty() && w.title.empty()) return TRUE;

    ctx.out->push_back(std::move(w));
    return TRUE;
}

}  // namespace

void enableDpiAwareness() {
    if (!SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2))
        SetProcessDPIAware();  // already set (manifest) or pre-1703 Windows
}

std::vector<WindowInfo> listWindows(const WindowQuery& q) {
    std::vector<WindowInfo> out;
    EnumCtx ctx{&q, &out};
    EnumWindows(onWindow, reinterpret_cast<LPARAM>(&ctx));
    return out;
}

std::optional<WindowInfo> findWindow(const WindowQuery& q) {
    auto all = listWindows(q);
    std::erase_if(all, [](const WindowInfo& w) { return w.minimized || w.client.w <= 0 || w.client.h <= 0; });
    if (all.empty()) return std::nullopt;
    return *std::ranges::max_element(all, {}, [](const WindowInfo& w) { return static_cast<long long>(w.client.w) * w.client.h; });
}

}  // namespace capture
