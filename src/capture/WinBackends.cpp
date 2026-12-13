// Windows capture backends.
//
//   wgc     Windows.Graphics.Capture. Primary. Reads the window's own DWM
//           surface, so it works for GPU-presented (DirectX/OpenGL/Vulkan)
//           clients and while the window is covered by others.
//   gdi     PrintWindow(PW_RENDERFULLCONTENT). No GPU device needed, works
//           while covered, but re-renders the whole client on every call.
//   screen  BitBlt from the desktop at the client's screen position. Fastest
//           for small boxes, but copies whatever is on top - the window
//           must be visible and unobstructed.
//
// All are read-only pixel copies.

#ifndef NOMINMAX
#define NOMINMAX
#endif
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <unknwn.h>
#include <inspectable.h>
#include <windows.h>
#include <dwmapi.h>
#include <d3d11.h>
#include <dxgi.h>

#include <windows.graphics.capture.interop.h>
#include <windows.graphics.directx.direct3d11.interop.h>
#include <winrt/Windows.Foundation.h>
#include <winrt/Windows.Foundation.Metadata.h>
#include <winrt/Windows.Graphics.Capture.h>
#include <winrt/Windows.Graphics.DirectX.h>
#include <winrt/Windows.Graphics.DirectX.Direct3D11.h>

#include <algorithm>
#include <chrono>
#include <cstring>
#include <format>
#include <thread>

#include "Backend.h"

#ifndef PW_RENDERFULLCONTENT
#define PW_RENDERFULLCONTENT 0x00000002
#endif

namespace capture {
namespace {

namespace wgc = winrt::Windows::Graphics::Capture;
namespace wdx = winrt::Windows::Graphics::DirectX;

HWND toHwnd(WindowHandle h) { return reinterpret_cast<HWND>(h); }

std::string lastWin32(std::string_view what) {
    return std::format("{} failed (Win32 error {})", what, GetLastError());
}

Result<Size> win32ClientSize(WindowHandle h) {
    HWND w = toHwnd(h);
    if (!IsWindow(w)) return std::unexpected("window is gone");
    if (IsIconic(w)) return std::unexpected("window is minimized");
    RECT rc{};
    if (!GetClientRect(w, &rc)) return std::unexpected(lastWin32("GetClientRect"));
    if (rc.right <= 0 || rc.bottom <= 0) return std::unexpected("window has an empty client area");
    return Size{rc.right, rc.bottom};
}

Box clampBox(const Box& b, Size s) {
    const int x0 = std::clamp(b.x, 0, s.w), y0 = std::clamp(b.y, 0, s.h);
    const int x1 = std::clamp(b.x + b.w, 0, s.w), y1 = std::clamp(b.y + b.h, 0, s.h);
    return {x0, y0, x1 - x0, y1 - y0};
}

// A 32-bit top-down DIB section plus its memory DC. Drawing into it lands
// directly in `bits` in Frame's own BGRA layout.
class Dib {
public:
    Dib(int w, int h) : w_(w), h_(h) {
        BITMAPINFO bi{};
        bi.bmiHeader.biSize = sizeof(BITMAPINFOHEADER);
        bi.bmiHeader.biWidth = w;
        bi.bmiHeader.biHeight = -h;  // top-down
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = BI_RGB;
        dc_ = CreateCompatibleDC(nullptr);
        bmp_ = CreateDIBSection(dc_, &bi, DIB_RGB_COLORS, &bits_, nullptr, 0);
        if (bmp_) old_ = SelectObject(dc_, bmp_);
    }
    ~Dib() {
        if (old_) SelectObject(dc_, old_);
        if (bmp_) DeleteObject(bmp_);
        if (dc_) DeleteDC(dc_);
    }
    Dib(const Dib&) = delete;
    Dib& operator=(const Dib&) = delete;

    [[nodiscard]] bool ok() const { return dc_ && bmp_ && bits_; }
    [[nodiscard]] HDC dc() const { return dc_; }

    // Copy a sub-rectangle out, forcing alpha opaque (GDI leaves it 0).
    [[nodiscard]] Frame extract(const Box& b) const {
        GdiFlush();
        Frame f(b.w, b.h);
        const auto* src = static_cast<const std::uint8_t*>(bits_);
        for (int y = 0; y < b.h; ++y) {
            std::memcpy(f.pixel(0, y), src + (static_cast<std::size_t>(b.y + y) * w_ + b.x) * 4,
                        static_cast<std::size_t>(b.w) * 4);
            for (int x = 0; x < b.w; ++x) f.pixel(x, y)[3] = 255;
        }
        return f;
    }

private:
    int w_, h_;
    HDC dc_ = nullptr;
    HBITMAP bmp_ = nullptr;
    HGDIOBJ old_ = nullptr;
    void* bits_ = nullptr;
};

// ---------------------------------------------------------------- gdi ----

class GdiBackend final : public CaptureBackend {
public:
    [[nodiscard]] const char* name() const override { return "gdi"; }
    [[nodiscard]] Result<void> available() override { return {}; }
    [[nodiscard]] Result<Size> clientSize(WindowHandle h) override { return win32ClientSize(h); }

    [[nodiscard]] Result<Frame> grab(WindowHandle h, const Box& box) override {
        auto size = win32ClientSize(h);
        if (!size) return std::unexpected(size.error());
        const Box b = clampBox(box, *size);
        if (b.w <= 0 || b.h <= 0) return std::unexpected("box lies outside the client area");
        Dib dib(size->w, size->h);
        if (!dib.ok()) return std::unexpected(lastWin32("CreateDIBSection"));
        if (!PrintWindow(toHwnd(h), dib.dc(), PW_CLIENTONLY | PW_RENDERFULLCONTENT))
            return std::unexpected(lastWin32("PrintWindow"));
        return dib.extract(b);
    }
};

// ------------------------------------------------------------- screen ----

class ScreenBackend final : public CaptureBackend {
public:
    [[nodiscard]] const char* name() const override { return "screen"; }
    [[nodiscard]] Result<void> available() override { return {}; }
    [[nodiscard]] Result<Size> clientSize(WindowHandle h) override { return win32ClientSize(h); }

    [[nodiscard]] Result<Frame> grab(WindowHandle h, const Box& box) override {
        auto size = win32ClientSize(h);
        if (!size) return std::unexpected(size.error());
        const Box b = clampBox(box, *size);
        if (b.w <= 0 || b.h <= 0) return std::unexpected("box lies outside the client area");
        POINT origin{b.x, b.y};
        if (!ClientToScreen(toHwnd(h), &origin)) return std::unexpected(lastWin32("ClientToScreen"));
        // A desktop blit copies whatever is on top. Refuse rather than hand
        // detectors another app's pixels: sample the corners and centre.
        const POINT probes[] = {{origin.x, origin.y},
                                {origin.x + b.w - 1, origin.y},
                                {origin.x, origin.y + b.h - 1},
                                {origin.x + b.w - 1, origin.y + b.h - 1},
                                {origin.x + b.w / 2, origin.y + b.h / 2}};
        for (const POINT& p : probes) {
            HWND top = WindowFromPoint(p);
            if (!top || GetAncestor(top, GA_ROOT) != toHwnd(h))
                return std::unexpected(std::format(
                    "box is covered by another window at {},{} - bring the game to front or use wgc/gdi", p.x, p.y));
        }
        Dib dib(b.w, b.h);
        if (!dib.ok()) return std::unexpected(lastWin32("CreateDIBSection"));
        HDC screen = GetDC(nullptr);
        const BOOL ok = BitBlt(dib.dc(), 0, 0, b.w, b.h, screen, origin.x, origin.y, SRCCOPY | CAPTUREBLT);
        ReleaseDC(nullptr, screen);
        if (!ok) return std::unexpected(lastWin32("BitBlt"));
        return dib.extract({0, 0, b.w, b.h});
    }
};

// ---------------------------------------------------------------- wgc ----

std::string what(const winrt::hresult_error& e) {
    return std::format("{} (0x{:08X})", winrt::to_string(e.message()), static_cast<std::uint32_t>(e.code().value));
}

class WgcBackend final : public CaptureBackend {
public:
    ~WgcBackend() override { stop(); }

    [[nodiscard]] const char* name() const override { return "wgc"; }

    [[nodiscard]] Result<void> available() override {
        try {
            initApartment();
            if (!winrt::Windows::Foundation::Metadata::ApiInformation::IsTypePresent(
                    L"Windows.Graphics.Capture.GraphicsCaptureSession"))
                return std::unexpected("Windows.Graphics.Capture not present (needs Windows 10 1803+)");
            if (!wgc::GraphicsCaptureSession::IsSupported())
                return std::unexpected("Windows.Graphics.Capture not supported on this session");
            return ensureDevice();
        } catch (const winrt::hresult_error& e) {
            return std::unexpected(what(e));
        }
    }

    [[nodiscard]] Result<Size> clientSize(WindowHandle h) override { return win32ClientSize(h); }

    [[nodiscard]] Result<Frame> grab(WindowHandle h, const Box& box) override {
        try {
            auto size = win32ClientSize(h);
            if (!size) return std::unexpected(size.error());
            if (auto r = ensureSession(toHwnd(h)); !r) return std::unexpected(r.error());
            if (auto r = pump(); !r) return std::unexpected(r.error());
            return copyBox(toHwnd(h), clampBox(box, *size));
        } catch (const winrt::hresult_error& e) {
            return std::unexpected(what(e));
        }
    }

private:
    static void initApartment() {
        try {
            winrt::init_apartment(winrt::apartment_type::multi_threaded);
        } catch (const winrt::hresult_error& e) {
            if (e.code() != RPC_E_CHANGED_MODE) throw;  // already STA: still usable
        }
    }

    Result<void> ensureDevice() {
        if (device_) return {};
        initApartment();
        const UINT flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
        HRESULT hr = D3D11CreateDevice(nullptr, D3D_DRIVER_TYPE_HARDWARE, nullptr, flags, nullptr, 0,
                                       D3D11_SDK_VERSION, d3d_.put(), nullptr, ctx_.put());
        if (hr == DXGI_ERROR_UNSUPPORTED)
            hr = D3D11CreateDevice(nullptr, D3D_DRIVER_TYPE_WARP, nullptr, flags, nullptr, 0,
                                   D3D11_SDK_VERSION, d3d_.put(), nullptr, ctx_.put());
        if (FAILED(hr)) return std::unexpected(std::format("D3D11CreateDevice failed (0x{:08X})", std::uint32_t(hr)));
        auto dxgi = d3d_.as<IDXGIDevice>();
        winrt::com_ptr<::IInspectable> insp;
        winrt::check_hresult(CreateDirect3D11DeviceFromDXGIDevice(dxgi.get(), insp.put()));
        device_ = insp.as<wdx::Direct3D11::IDirect3DDevice>();
        return {};
    }

    Result<void> ensureSession(HWND hwnd) {
        if (session_ && hwnd == hwnd_) return {};
        stop();
        if (auto r = ensureDevice(); !r) return r;

        auto interop = winrt::get_activation_factory<wgc::GraphicsCaptureItem, IGraphicsCaptureItemInterop>();
        wgc::GraphicsCaptureItem item{nullptr};
        winrt::check_hresult(interop->CreateForWindow(
            hwnd, winrt::guid_of<wgc::IGraphicsCaptureItem>(), winrt::put_abi(item)));

        item_ = item;
        poolSize_ = item_.Size();
        pool_ = wgc::Direct3D11CaptureFramePool::CreateFreeThreaded(
            device_, wdx::DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, poolSize_);
        session_ = pool_.CreateCaptureSession(item_);
        // Both are optional, newer contracts: a missing one is not an error.
        try { session_.IsCursorCaptureEnabled(false); } catch (const winrt::hresult_error&) {}
        try {
            wgc::GraphicsCaptureAccess::RequestAccessAsync(wgc::GraphicsCaptureAccessKind::Borderless).get();
            session_.IsBorderRequired(false);
        } catch (const winrt::hresult_error&) {}
        session_.StartCapture();
        hwnd_ = hwnd;
        return {};
    }

    void stop() {
        if (session_) { session_.Close(); session_ = nullptr; }
        if (pool_) { pool_.Close(); pool_ = nullptr; }
        item_ = nullptr;
        latest_ = nullptr;
        staging_ = nullptr;
        hwnd_ = nullptr;
    }

    // WGC only delivers a frame when the window's content changes, so keep a
    // private copy of the newest one: an idle game screen is still readable.
    Result<void> pump() {
        using namespace std::chrono;
        const auto deadline = steady_clock::now() + milliseconds(latest_ ? 0 : 1000);
        while (true) {
            bool got = false;
            while (auto frame = pool_.TryGetNextFrame()) {
                got = true;
                const auto size = frame.ContentSize();
                if (size.Width != poolSize_.Width || size.Height != poolSize_.Height) {
                    poolSize_ = size;  // window resized: rebuild the pool, keep this frame
                    pool_.Recreate(device_, wdx::DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, poolSize_);
                }
                keep(frame, size);
                frame.Close();
            }
            if (got || latest_) return {};
            if (steady_clock::now() >= deadline)
                return std::unexpected("no frame from Windows.Graphics.Capture within 1s");
            std::this_thread::sleep_for(milliseconds(5));
        }
    }

    void keep(const wgc::Direct3D11CaptureFrame& frame, winrt::Windows::Graphics::SizeInt32 content) {
        auto access = frame.Surface().as<::Windows::Graphics::DirectX::Direct3D11::IDirect3DDxgiInterfaceAccess>();
        winrt::com_ptr<ID3D11Texture2D> tex;
        winrt::check_hresult(access->GetInterface(__uuidof(ID3D11Texture2D), tex.put_void()));
        D3D11_TEXTURE2D_DESC desc{};
        tex->GetDesc(&desc);
        // The pooled surface can be larger than the content after a resize.
        desc.Width = std::min<UINT>(desc.Width, UINT(content.Width));
        desc.Height = std::min<UINT>(desc.Height, UINT(content.Height));
        desc.Usage = D3D11_USAGE_DEFAULT;
        desc.BindFlags = 0;
        desc.CPUAccessFlags = 0;
        desc.MiscFlags = 0;
        if (!latest_ || latestW_ != int(desc.Width) || latestH_ != int(desc.Height)) {
            latest_ = nullptr;
            winrt::check_hresult(d3d_->CreateTexture2D(&desc, nullptr, latest_.put()));
            latestW_ = int(desc.Width);
            latestH_ = int(desc.Height);
        }
        const D3D11_BOX src{0, 0, 0, desc.Width, desc.Height, 1};
        ctx_->CopySubresourceRegion(latest_.get(), 0, 0, 0, 0, tex.get(), 0, &src);
    }

    // The captured surface is the window's visible frame (title bar and
    // borders included). Translate the client box into it - the Windows
    // version of screen-watcher's `_strip_decoration`.
    Result<Frame> copyBox(HWND hwnd, const Box& b) {
        if (b.w <= 0 || b.h <= 0) return std::unexpected("box lies outside the client area");
        RECT frame{};
        if (FAILED(DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, &frame, sizeof frame)))
            GetWindowRect(hwnd, &frame);
        POINT client{0, 0};
        ClientToScreen(hwnd, &client);
        const int x = client.x - frame.left + b.x;
        const int y = client.y - frame.top + b.y;
        if (x < 0 || y < 0 || x + b.w > latestW_ || y + b.h > latestH_)
            return std::unexpected(std::format("box {}x{}+{}+{} outside the {}x{} capture (window still resizing?)",
                                               b.w, b.h, x, y, latestW_, latestH_));

        if (!staging_ || stagingW_ != b.w || stagingH_ != b.h) {
            D3D11_TEXTURE2D_DESC desc{};
            desc.Width = UINT(b.w);
            desc.Height = UINT(b.h);
            desc.MipLevels = 1;
            desc.ArraySize = 1;
            desc.Format = DXGI_FORMAT_B8G8R8A8_UNORM;
            desc.SampleDesc.Count = 1;
            desc.Usage = D3D11_USAGE_STAGING;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
            staging_ = nullptr;
            winrt::check_hresult(d3d_->CreateTexture2D(&desc, nullptr, staging_.put()));
            stagingW_ = b.w;
            stagingH_ = b.h;
        }
        const D3D11_BOX src{UINT(x), UINT(y), 0, UINT(x + b.w), UINT(y + b.h), 1};
        ctx_->CopySubresourceRegion(staging_.get(), 0, 0, 0, 0, latest_.get(), 0, &src);

        D3D11_MAPPED_SUBRESOURCE map{};
        winrt::check_hresult(ctx_->Map(staging_.get(), 0, D3D11_MAP_READ, 0, &map));
        Frame f(b.w, b.h);
        const auto* bytes = static_cast<const std::uint8_t*>(map.pData);
        for (int row = 0; row < b.h; ++row)
            std::memcpy(f.pixel(0, row), bytes + static_cast<std::size_t>(row) * map.RowPitch,
                        static_cast<std::size_t>(b.w) * 4);
        ctx_->Unmap(staging_.get(), 0);
        return f;
    }

    winrt::com_ptr<ID3D11Device> d3d_;
    winrt::com_ptr<ID3D11DeviceContext> ctx_;
    wdx::Direct3D11::IDirect3DDevice device_{nullptr};
    wgc::GraphicsCaptureItem item_{nullptr};
    wgc::Direct3D11CaptureFramePool pool_{nullptr};
    wgc::GraphicsCaptureSession session_{nullptr};
    winrt::Windows::Graphics::SizeInt32 poolSize_{};
    HWND hwnd_ = nullptr;
    winrt::com_ptr<ID3D11Texture2D> latest_;
    int latestW_ = 0, latestH_ = 0;
    winrt::com_ptr<ID3D11Texture2D> staging_;
    int stagingW_ = 0, stagingH_ = 0;
};

}  // namespace

std::vector<std::string> backendNames() { return {"wgc", "gdi", "screen", "replay:<dir>"}; }

Result<std::unique_ptr<CaptureBackend>> makeBackend(const std::string& name) {
    if (name == "wgc") return std::make_unique<WgcBackend>();
    if (name == "gdi") return std::make_unique<GdiBackend>();
    if (name == "screen") return std::make_unique<ScreenBackend>();
    if (name.starts_with("replay:")) return std::make_unique<ReplayBackend>(name.substr(7));
    return std::unexpected("unknown backend '" + name + "' (expected wgc, gdi, screen or replay:<dir>)");
}

}  // namespace capture
