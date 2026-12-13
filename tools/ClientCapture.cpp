// ClientCapture - command-line front end for the capture library.
//
//   ClientCapture backends
//   ClientCapture windows [--exe X] [--class C] [--title T]
//   ClientCapture shot    [--backend B] [query] [--region SPEC] [--out FILE.bmp]
//   ClientCapture bench   [--backend B] [query] [--region SPEC] [--count N]
//   ClientCapture read    [--backend B] [query] [layout overrides]
//   ClientCapture watch   [--backend B] [query] [layout overrides] [--interval-ms 600] [--count N]
//   ClientCapture record  [--backend B] [query] --out DIR [--interval-ms 1000] [--count 10]
//   ClientCapture chat    [--backend B] [query] [--chat ENGINE] [--device gpu|cpu] [--interval-ms 1000] [--count N]
//
// Chat OCR (Rust, rust/clientcore) runs in `watch` and `chat`: --chat
// ppocr-medium (default) | ppocr-small | ppocr-tiny | winocr | off.
//
// `watch` prints one ClientAnalyzer snapshot line per poll, so it can be
// piped straight into `ClientAnalyzer --stdin`. Layout overrides:
// --backpack SPEC, --grid x0,y0,cellW,cellH,cols,rows, --icon SPEC.
//
// SPEC is "anchor,dx,dy,w,h", e.g. "bottom-left,5,-36,600,650". Without
// --region the whole client area is used. --backend replay:<dir> reads .bmp
// frames instead of a live window and needs no query.

#include <algorithm>
#include <charconv>
#include <chrono>
#include <cstdio>
#include <cstdlib>
#include <filesystem>
#include <map>
#include <sstream>
#include <clientcore.h>
#include <print>
#include <string>
#include <string_view>
#include <thread>
#include <vector>

#include "capture/Backend.h"
#include "capture/Region.h"
#include "chat/ChatOcr.h"
#include "readers/Readers.h"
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
                 "  ClientCapture info --profile FILE [--ocr ENGINE] [--device gpu|cpu]\n"
                 "  ClientCapture analyze --profile FILE [--backend B] [--count N] [--interval-ms N]\n"
                 "                        [--output snapshot] [--state-dir DIR] [--allow-uncalibrated 1]\n"
                 "  ClientCapture backends\n"
                 "  ClientCapture windows [--exe X] [--class C] [--title T]\n"
                 "  ClientCapture shot  [--backend wgc|gdi|screen|replay:<dir>] [--exe X] [--class C] [--title T]\n"
                 "                      [--region anchor,dx,dy,w,h] [--out shot.bmp]\n"
                 "  ClientCapture bench [same as shot, without --out] [--count 60]\n"
                 "  ClientCapture read  [--backend B] [window query] [--backpack SPEC] [--grid x0,y0,w,h,cols,rows] [--icon SPEC]\n"
                 "  ClientCapture watch [same as read] [--interval-ms 600] [--count N]\n"
                 "  ClientCapture record [--backend B] [window query] --out DIR [--interval-ms 1000] [--count 10]\n"
                 "  ClientCapture chat  [--backend B] [window query] [--chat ppocr-medium|ppocr-small|ppocr-tiny|winocr]\n"
                 "                      [--device gpu|cpu] [--chat-region SPEC] [--interval-ms 1000] [--count N]\n"
                 "  (watch also takes --chat ENGINE|off and --device)");
}

#ifdef _WIN32
WindowQuery queryFrom(const Args& a) { return {a.get("exe"), a.get("class"), a.get("title")}; }
#endif

struct Target {
    std::unique_ptr<CaptureBackend> backend;
    WindowHandle handle = 0;
    Box box;
};

// Backend + window, without choosing a box. `quiet` keeps stdout clean for
// `watch`, whose stdout is a snapshot stream.
std::expected<Target, std::string> openTarget(const Args& a, bool quiet = false) {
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
        std::println(quiet ? stderr : stdout, "window  {} pid={} class={} \"{}\" client={}x{}", w->exe, w->pid,
                     w->className, w->title, w->client.w, w->client.h);
        t.handle = w->handle;
#else
        return std::unexpected("live capture is Windows-only; use --backend replay:<dir>");
#endif
    }
    return t;
}

std::expected<Target, std::string> resolveTarget(const Args& a) {
    auto opened = openTarget(a);
    if (!opened) return opened;
    Target t = std::move(*opened);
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

std::expected<int, std::string> intOpt(const Args& a, std::string_view key, int fallback) {
    const auto s = a.get(key);
    if (s.empty()) return fallback;
    int v = 0;
    auto [p, ec] = std::from_chars(s.data(), s.data() + s.size(), v);
    if (ec != std::errc() || p != s.data() + s.size() || v < 0)
        return std::unexpected(std::format("--{} must be a non-negative integer", key));
    return v;
}

std::expected<readers::Layout, std::string> layoutFrom(const Args& a) {
    readers::Layout l;
    if (auto s = a.get("backpack"); !s.empty()) {
        auto r = parseRegion(s);
        if (!r) return std::unexpected("bad --backpack; expected anchor,dx,dy,w,h");
        r->grid = l.backpack.grid;
        l.backpack = *r;
    }
    if (auto s = a.get("grid"); !s.empty()) {
        int v[6]{};
        std::string_view rest = s;
        for (int i = 0; i < 6; ++i) {
            const auto comma = rest.find(',');
            const auto part = rest.substr(0, comma);
            auto [p, ec] = std::from_chars(part.data(), part.data() + part.size(), v[i]);
            if (ec != std::errc() || p != part.data() + part.size() || (i == 5) != (comma == std::string_view::npos))
                return std::unexpected("bad --grid; expected x0,y0,cellW,cellH,cols,rows");
            if (comma != std::string_view::npos) rest.remove_prefix(comma + 1);
        }
        if (v[2] <= 0 || v[3] <= 0 || v[4] <= 0 || v[5] <= 0) return std::unexpected("bad --grid sizes");
        l.backpack.grid = Grid{v[0], v[1], v[2], v[3], v[4], v[5]};
    }
    if (auto s = a.get("icon"); !s.empty()) {
        auto r = parseRegion(s);
        if (!r) return std::unexpected("bad --icon; expected anchor,dx,dy,w,h");
        l.activityIcon = *r;
    }
    if (auto s = a.get("chat-region"); !s.empty()) {
        auto r = parseRegion(s);
        if (!r) return std::unexpected("bad --chat-region; expected anchor,dx,dy,w,h");
        l.chat = *r;
    }
    return l;
}

double nowSeconds() {
    return std::chrono::duration<double>(std::chrono::steady_clock::now().time_since_epoch()).count();
}

// Chat OCR unless --chat off. Loading takes a moment (models download on
// first use), so say so on stderr - stdout may be a snapshot stream.
std::expected<std::optional<chat::ChatOcr>, std::string> openChat(const Args& a) {
    const auto engine = a.get("chat", "ppocr-medium");
    if (engine == "off") return std::optional<chat::ChatOcr>{};
    const auto device = a.get("device", "gpu");
    std::println(stderr, "chat    loading {} on {}...", engine, device);
    const auto start = std::chrono::steady_clock::now();
    auto c = chat::ChatOcr::open(engine, device);
    if (!c) return std::unexpected(c.error());
    std::println(stderr, "chat    ready in {:.1f} s",
                 std::chrono::duration<double>(std::chrono::steady_clock::now() - start).count());
    return std::optional<chat::ChatOcr>(std::move(*c));
}

// Grab the chat region and run one OCR poll into `o`.
void addChat(readers::Observation& o, chat::ChatOcr& c, CaptureBackend& b, WindowHandle h, const readers::Layout& l,
             std::vector<std::string>& newLines) {
    auto size = b.clientSize(h);
    if (!size) return;
    auto f = b.grab(h, resolve(l.chat, size->w, size->h));
    if (!f) {
        o.errors.push_back("chat: " + f.error());
        return;
    }
    auto p = c.process(*f, nowSeconds());
    if (!p) {
        o.errors.push_back(p.error());
        return;
    }
    o.chat = p->state;
    newLines = std::move(p->newLines);
}

int cmdChat(const Args& a) {
    auto layout = layoutFrom(a);
    auto interval = intOpt(a, "interval-ms", 1000);
    auto count = intOpt(a, "count", 0);
    if (!layout || !interval || !count) {
        std::println(stderr, "error: {}", !layout ? layout.error() : !interval ? interval.error() : count.error());
        return 2;
    }
    auto t = openTarget(a);
    if (!t) { std::println(stderr, "error: {}", t.error()); return 1; }
    auto c = openChat(a);
    if (!c || !*c) { std::println(stderr, "error: {}", c ? "chat is off" : c.error()); return 1; }
    auto* replay = dynamic_cast<ReplayBackend*>(t->backend.get());
    for (int i = 0; *count == 0 || i < *count; ++i) {
        readers::Observation o;
        std::vector<std::string> fresh;
        addChat(o, **c, *t->backend, t->handle, *layout, fresh);
        for (const auto& e : o.errors) std::println(stderr, "error: {}", e);
        for (const auto& l : fresh) std::println("  {}", l);
        if (o.chat)
            std::println("[poll {}] +{} lines  pickpockets {}  coins {}  stuns {}  stun left {:.1f}s  ocr {:.0f} ms{}", i,
                         o.chat->newLines, o.chat->pickpockets, o.chat->coins, o.chat->stuns,
                         o.chat->stunRemaining, o.chat->ocrMs, i == 0 ? "  (first poll primes on scrollback)" : "");
        std::fflush(stdout);
        if (replay) {
            if (!replay->advance()) break;
            continue;
        }
        std::this_thread::sleep_for(std::chrono::milliseconds(*interval));
    }
    return 0;
}

int cmdRead(const Args& a) {
    auto layout = layoutFrom(a);
    if (!layout) { std::println(stderr, "error: {}", layout.error()); return 2; }
    auto t = openTarget(a);
    if (!t) { std::println(stderr, "error: {}", t.error()); return 1; }
    const auto o = readers::observe(*t->backend, t->handle, *layout);
    for (const auto& e : o.errors) std::println(stderr, "error: {}", e);
    if (o.backpack) {
        const auto& bp = *o.backpack;
        const int cols = layout->backpack.grid->cols;
        std::println("backpack {}/{} occupied, {} free{}", bp.occupied, bp.capacity, bp.free(),
                     bp.valid ? "" : std::format("  (INVALID: {} slot(s) covered)", bp.obscured));
        for (std::size_t i = 0; i < bp.slots.size(); ++i) {
            const auto& s = bp.slots[i];
            std::print("  [{:>2}] {} spread {:5.1f} ink {:>3} edge {:3.0f}/{:3.0f}/{:3.0f}", i,
                       s.obscured ? "?" : s.occupied ? "#" : ".", s.spread, s.ink, s.edges.left, s.edges.right,
                       s.edges.top);
            std::print("{}", (int(i) % cols == cols - 1) ? "\n" : "");
        }
    }
    if (o.icon) std::println("activity icon: {} ({} ring px)", o.icon->present ? "present" : "absent", o.icon->ringPixels);
    std::println("snapshot: {}", readers::toSnapshot(o));
    return o.errors.empty() ? 0 : 1;
}

int cmdWatch(const Args& a) {
    auto layout = layoutFrom(a);
    auto interval = intOpt(a, "interval-ms", 600);
    auto count = intOpt(a, "count", 0);
    if (!layout || !interval || !count) {
        std::println(stderr, "error: {}", !layout ? layout.error() : !interval ? interval.error() : count.error());
        return 2;
    }
    auto t = openTarget(a, true);
    if (!t) { std::println(stderr, "error: {}", t.error()); return 1; }
    auto chatOcr = openChat(a);
    if (!chatOcr) {
        // Keep watching without chat rather than not at all.
        std::println(stderr, "warning: {} - continuing without chat", chatOcr.error());
        chatOcr = std::optional<chat::ChatOcr>{};
    }
    auto* replay = dynamic_cast<ReplayBackend*>(t->backend.get());
    auto next = std::chrono::steady_clock::now();
    for (int i = 0; *count == 0 || i < *count; ++i) {
        auto o = readers::observe(*t->backend, t->handle, *layout);
        std::vector<std::string> fresh;
        if (*chatOcr) addChat(o, **chatOcr, *t->backend, t->handle, *layout, fresh);
        for (const auto& l : fresh) std::println(stderr, "chat: {}", l);
        for (const auto& e : o.errors) std::println(stderr, "[{}] {}", i, e);
        std::println("{}", readers::toSnapshot(o));
        std::fflush(stdout);  // a pipe must see each line as it happens
        if (replay) {
            if (!replay->advance()) break;
            continue;  // replay runs as fast as it can
        }
        // Monotonic schedule that skips missed slots instead of bursting
        // to catch up (a known screen-watcher limitation).
        next += std::chrono::milliseconds(*interval);
        const auto now = std::chrono::steady_clock::now();
        if (next < now) next = now;
        std::this_thread::sleep_until(next);
    }
    return 0;
}

// The profile owns window defaults and region geometry. Replay and live
// capture feed exactly the same engine, one complete poll at a time.
// Window lifecycle for long live sessions; see cmdProfile.
struct WindowTracker {
    static constexpr int kMissLimit = 3, kBackoffMax = 30;
    int misses = 0, wait = 0, backoff = 1;
    bool searching = false;
    std::string status = "ok";
    bool miss() { return ++misses >= kMissLimit; }
    void found() { misses = wait = 0; backoff = 1; searching = false; status = "ok"; }
    void missing(std::string_view s) { status = s; wait = backoff; backoff = std::min(backoff * 2, kBackoffMax); }
};

int cmdProfile(Args a) {
    auto fail = [](const std::string& msg) { std::println(stderr, "error: {}", msg); return 1; };
    if (a.get("profile").empty()) return fail("expected --profile FILE");
    std::string options;
    for (auto key : {"ocr", "device", "allow-uncalibrated", "state-dir"}) {
        if (auto value = a.get(key); !value.empty()) {
            if (value.contains(';')) return fail("semicolon in profile option");
            std::string name(key);
            std::replace(name.begin(), name.end(), '-', '_');
            options += name + '=' + value + ';';
        }
    }
    char err[1024]{};
    std::unique_ptr<CcEngine, decltype(&cc_close)> engine(
        cc_open(a.get("profile").c_str(), options.c_str(), err, sizeof err), cc_close);
    auto* h = engine.get();
    if (!h) return fail(err);
    auto text = [h](auto fn) {
        std::string s(fn(h, nullptr, 0) + 1, '\0');
        s.resize(fn(h, s.data(), s.size()));
        return s;
    };
    if (cc_info(h)) return fail(text(cc_error));
    auto info = text(cc_output);
    if (a.command == "info") { std::print("{}", info); return 0; }
    std::istringstream meta(info);
    int delay = 1000;
    for (std::string line; std::getline(meta, line);) {
        auto split = line.find('\t');
        auto key = line.substr(0, split), value = line.substr(split + 1);
        if (key == "exe" || key == "class" || key == "title") a.opts.try_emplace(key, value);
        if (key == "interval") delay = static_cast<int>(std::stod(value) * 1000 + 0.5);
        if (key == "warning") std::println(stderr, "{}", line);
    }
    auto interval = intOpt(a, "interval-ms", delay), count = intOpt(a, "count", 0);
    if (!interval || !count) return fail(!interval ? interval.error() : count.error());
    auto t = openTarget(a, true);
    if (!t) return fail(t.error());
    auto* replay = dynamic_cast<ReplayBackend*>(t->backend.get());
    // Live windows come and go: minimising the game, a client restart or a
    // window caught mid-resize must pause the session, not end it (ported
    // from screen-watcher's WindowTracker). Three missed polls in a row
    // trigger a search for the game window, backing off up to 30 polls
    // while it stays minimised or closed.
    WindowTracker tracker;
    const bool desktop = a.get("output") == "desktop";
    auto announce = [&](std::string_view status, const std::string& detail) {
        if (desktop) std::println("window\t{}\t{}", status, detail);
        else std::println(stderr, "window {}: {}", status, detail);
        std::fflush(stdout);
    };
    for (int i = 0; !*count || i < *count; ++i) {
        auto pause = [&] { std::this_thread::sleep_for(std::chrono::milliseconds(*interval)); };
#ifdef _WIN32
        if (!replay && tracker.searching) {
            if (tracker.wait > 0) { --tracker.wait; pause(); continue; }
            const WindowQuery q = queryFrom(a);
            if (auto w = findWindow(q)) {
                const bool same = w->handle == t->handle, wasMissing = tracker.status != "ok";
                t->handle = w->handle;
                tracker.found();
                if (wasMissing || !same)
                    announce("ok", same ? "game window is back" : std::format("found the game window again (pid {})", w->pid));
            } else {
                const bool minimized = !listWindows(q).empty();
                const auto status = minimized ? "minimized" : "gone";
                if (tracker.status != status)
                    announce(status, minimized ? "game window is minimized - waiting" : "game window closed - waiting for it to reopen");
                tracker.missing(status);
                pause();
                continue;
            }
        }
#endif
        auto skip = [&](const std::string& why) {
            if (replay) return false;
            if (tracker.miss()) {
                tracker.searching = true;
                if (tracker.status == "ok") std::println(stderr, "warning\tcapture failed {} times: {}", WindowTracker::kMissLimit, why);
            }
            pause();
            return true;
        };
        auto size = t->backend->clientSize(t->handle);
        if (!size) { if (skip(size.error())) continue; return fail(size.error()); }
        if (cc_regions(h, size->w, size->h)) return fail(text(cc_error));
        std::istringstream boxes(text(cc_output));
        std::string grabError;
        for (std::string row; std::getline(boxes, row);) {
            std::istringstream fields(row);
            std::string name;
            Box b;
            if (!std::getline(fields, name, '\t') || !(fields >> b.x >> b.y >> b.w >> b.h))
                return fail("invalid profile region");
            auto frame = t->backend->grab(t->handle, b);
            if (!frame) { grabError = name + ": " + frame.error(); break; }
            if (cc_set_frame(h, name.c_str(), frame->bgra.data(), frame->width, frame->height,
                             static_cast<size_t>(frame->width) * 4)) return fail(text(cc_error));
        }
        if (!grabError.empty()) { if (skip(grabError)) continue; return fail(grabError); }
        tracker.misses = 0;
        const double timestamp = replay ? i * (*interval / 1000.0) : nowSeconds();
        if (cc_step(h, timestamp)) return fail(text(cc_error));
        if (a.get("output") == "desktop") std::println("poll\t{}", timestamp);
        std::istringstream results(text(cc_output));
        bool failed = false;
        for (std::string row; std::getline(results, row);) {
            failed |= row.starts_with("error\t");
            if (row.starts_with("error\t") || row.starts_with("warning\t")) std::println(stderr, "{}", row);
            else if (a.get("output") != "snapshot") std::println("{}", row);
            else if (row.starts_with("snapshot\t")) std::println("{}", row.substr(9));
        }
        std::fflush(stdout);
        if (failed) return 1;
        if (*count && i + 1 == *count) break;
        if (replay) { if (!replay->advance()) break; }
        else std::this_thread::sleep_for(std::chrono::milliseconds(*interval));
    }
    return 0;
}

int cmdRecord(const Args& a) {
    const auto out = a.get("out");
    auto interval = intOpt(a, "interval-ms", 1000);
    auto count = intOpt(a, "count", 10);
    if (out.empty() || !interval || !count || *count == 0) {
        std::println(stderr, "error: record needs --out DIR and a positive --count");
        return 2;
    }
    auto t = openTarget(a);
    if (!t) { std::println(stderr, "error: {}", t.error()); return 1; }
    std::filesystem::create_directories(out);
    for (int i = 0; i < *count; ++i) {
        auto f = t->backend->grabClient(t->handle);
        if (!f) { std::println(stderr, "error on frame {}: {}", i, f.error()); return 1; }
        const auto path = (std::filesystem::path(out) / std::format("frame{:05}.bmp", i)).string();
        if (auto w = writeBmp(path, *f); !w) { std::println(stderr, "error: {}", w.error()); return 1; }
        std::println("wrote   {}", path);
        if (i + 1 < *count) std::this_thread::sleep_for(std::chrono::milliseconds(*interval));
    }
    return 0;
}

}  // namespace

int main(int argc, char** argv) {
#ifdef _WIN32
    enableDpiAwareness();
#endif
    auto args = parseArgs(argc, argv);
    if (!args) { std::println(stderr, "error: {}", args.error()); usage(); return 2; }
    if (args->command == "info" || args->command == "analyze") return cmdProfile(*args);
    if (args->command == "backends") return cmdBackends();
    if (args->command == "windows") return cmdWindows(*args);
    if (args->command == "shot") return cmdShot(*args);
    if (args->command == "bench") return cmdBench(*args);
    if (args->command == "read") return cmdRead(*args);
    if (args->command == "watch") return cmdWatch(*args);
    if (args->command == "record") return cmdRecord(*args);
    if (args->command == "chat") return cmdChat(*args);
    usage();
    return 2;
}
