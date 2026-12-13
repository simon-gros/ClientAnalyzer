// ClientCapture - command-line front end for the capture library.
//
//   ClientCapture backends
//   ClientCapture windows [--exe X] [--class C] [--title T]
//   ClientCapture shot    [--backend B] [query] [--region SPEC] [--out FILE.bmp]
//   ClientCapture bench   [--backend B] [query] [--region SPEC] [--count N]
//
// SPEC is "anchor,dx,dy,w,h", e.g. "bottom-left,5,-36,600,650". Without
// --region the whole client area is used. --backend replay:<dir> reads .bmp
// frames instead of a live window and needs no query.

#include <algorithm>
#include <chrono>
#include <cstdlib>
#include <map>
#include <print>
#include <string>
#include <string_view>
#include <vector>

#include "capture/Backend.h"
#include "capture/Region.h"
#ifdef _WIN32
#include "capture/Window.h"
#endif

using namespace capture;

namespace {

struct Args {
    std::string command;
    std::map<std::string, std::string, std::less<>> opts;
    [[nodiscard]] std::string get(std::string_view key, std::string fallback = {}) const {
        auto it = opts.find(key);
        return it == opts.end() ? fallback : it->second;
    }
};

std::expected<Args, std::string> parseArgs(int argc, char** argv) {
    Args a;
    if (argc < 2) return std::unexpected("missing command");
    a.command = argv[1];
    for (int i = 2; i < argc; ++i) {
        std::string_view key = argv[i];
        if (!key.starts_with("--") || i + 1 >= argc)
            return std::unexpected(std::format("expected --option value, got '{}'", key));
        a.opts.emplace(std::string(key.substr(2)), argv[++i]);
    }
    return a;
}

void usage() {
    std::println(stderr,
                 "usage:\n"
                 "  ClientCapture backends\n"
                 "  ClientCapture windows [--exe X] [--class C] [--title T]\n"
                 "  ClientCapture shot  [--backend wgc|gdi|screen|replay:<dir>] [--exe X] [--class C] [--title T]\n"
                 "                      [--region anchor,dx,dy,w,h] [--out shot.bmp]\n"
                 "  ClientCapture bench [same as shot, without --out] [--count 60]");
}

#ifdef _WIN32
WindowQuery queryFrom(const Args& a) { return {a.get("exe"), a.get("class"), a.get("title")}; }
#endif

struct Target {
    std::unique_ptr<CaptureBackend> backend;
    WindowHandle handle = 0;
    Box box;
};

std::expected<Target, std::string> resolveTarget(const Args& a) {
    Target t;
    auto backend = makeBackend(a.get("backend", "wgc"));
    if (!backend) return std::unexpected(backend.error());
    t.backend = std::move(*backend);
    if (auto ok = t.backend->available(); !ok)
        return std::unexpected(std::format("backend {} unavailable: {}", t.backend->name(), ok.error()));

    if (std::string_view(t.backend->name()) != "replay") {
#ifdef _WIN32
        const WindowQuery q = queryFrom(a);
        if (q.exe.empty() && q.className.empty() && q.title.empty())
            return std::unexpected("give --exe, --class or --title to pick a window (see `windows`)");
        auto w = findWindow(q);
        if (!w) return std::unexpected("no visible, non-minimized window matches the query");
        std::println("window  {} pid={} class={} \"{}\" client={}x{}", w->exe, w->pid, w->className, w->title,
                     w->client.w, w->client.h);
        t.handle = w->handle;
#else
        return std::unexpected("live capture is Windows-only; use --backend replay:<dir>");
#endif
    }

    auto size = t.backend->clientSize(t.handle);
    if (!size) return std::unexpected(size.error());
    if (auto spec = a.get("region"); !spec.empty()) {
        auto r = parseRegion(spec);
        if (!r) return std::unexpected("bad --region; expected anchor,dx,dy,w,h");
        t.box = resolve(*r, size->w, size->h);
    } else {
        t.box = {0, 0, size->w, size->h};
    }
    std::println("box     {}x{}+{}+{} in {}x{} client ({})", t.box.w, t.box.h, t.box.x, t.box.y, size->w, size->h,
                 t.backend->name());
    return t;
}

bool allBlack(const Frame& f) {
    for (std::size_t i = 0; i < f.bgra.size(); i += 4)
        if (f.bgra[i] | f.bgra[i + 1] | f.bgra[i + 2]) return false;
    return true;
}

int cmdBackends() {
    for (const auto& name : backendNames()) {
        if (name.starts_with("replay")) { std::println("{:<14} needs a frame directory", name); continue; }
        auto b = makeBackend(name);
        auto ok = b ? (*b)->available() : std::unexpected(b.error());
        std::println("{:<14} {}", name, ok ? "available" : "unavailable: " + ok.error());
    }
    return 0;
}

int cmdWindows([[maybe_unused]] const Args& a) {
#ifdef _WIN32
    for (const auto& w : listWindows(queryFrom(a)))
        std::println("{:#010x} pid={:<6} {:<24} {:<28} {:>5}x{:<5}{} \"{}\"", w.handle, w.pid, w.exe, w.className,
                     w.client.w, w.client.h, w.minimized ? " min" : "", w.title);
    return 0;
#else
    std::println(stderr, "window listing is Windows-only");
    return 1;
#endif
}

int cmdShot(const Args& a) {
    auto t = resolveTarget(a);
    if (!t) { std::println(stderr, "error: {}", t.error()); return 1; }
    auto f = t->backend->grab(t->handle, t->box);
    if (!f) { std::println(stderr, "error: {}", f.error()); return 1; }
    if (allBlack(*f))
        std::println(stderr, "warning: frame is entirely black - try another backend or check the window");
    const auto out = a.get("out", "shot.bmp");
    if (auto w = writeBmp(out, *f); !w) { std::println(stderr, "error: {}", w.error()); return 1; }
    std::println("wrote   {} ({}x{})", out, f->width, f->height);
    return 0;
}

int cmdBench(const Args& a) {
    auto t = resolveTarget(a);
    if (!t) { std::println(stderr, "error: {}", t.error()); return 1; }
    const int count = std::max(1, std::atoi(a.get("count", "60").c_str()));
    std::vector<double> ms;
    ms.reserve(static_cast<std::size_t>(count));
    for (int i = 0; i < count; ++i) {
        const auto start = std::chrono::steady_clock::now();
        auto f = t->backend->grab(t->handle, t->box);
        const auto end = std::chrono::steady_clock::now();
        if (!f) { std::println(stderr, "error on grab {}: {}", i, f.error()); return 1; }
        ms.push_back(std::chrono::duration<double, std::milli>(end - start).count());
    }
    std::ranges::sort(ms);
    double sum = 0;
    for (double v : ms) sum += v;
    std::println("grabs   {}  mean {:.2f} ms  median {:.2f} ms  p95 {:.2f} ms  max {:.2f} ms", count, sum / count,
                 ms[ms.size() / 2], ms[std::min(ms.size() - 1, ms.size() * 95 / 100)], ms.back());
    return 0;
}

}  // namespace

int main(int argc, char** argv) {
#ifdef _WIN32
    enableDpiAwareness();
#endif
    auto args = parseArgs(argc, argv);
    if (!args) { std::println(stderr, "error: {}", args.error()); usage(); return 2; }
    if (args->command == "backends") return cmdBackends();
    if (args->command == "windows") return cmdWindows(*args);
    if (args->command == "shot") return cmdShot(*args);
    if (args->command == "bench") return cmdBench(*args);
    usage();
    return 2;
}
