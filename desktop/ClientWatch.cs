using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Linq;
using System.Runtime.InteropServices;
using System.Threading.Tasks;
using Drawing = System.Drawing;

namespace ClientAnalyzer;

internal enum ClientScreen { Unknown, Closed, Login, Lobby }

internal sealed class ClientWatch
{
    ClientScreen previous;
    double next;
    public bool Pending => previous != ClientScreen.Unknown;
    public bool Ready(double now) => now >= next;
    public bool Observe(ClientScreen screen, double now)
    {
        bool confirmed = screen != ClientScreen.Unknown && previous == screen;
        previous = confirmed ? ClientScreen.Unknown : screen;
        next = now + (screen == ClientScreen.Unknown ? 5 : 2);
        return confirmed;
    }
    public void Cooldown(double now, bool success)
    {
        previous = ClientScreen.Unknown;
        next = now + (success ? 5 : 30);
    }
    public static bool Test()
    {
        var w = new ClientWatch();
        if (w.Observe(ClientScreen.Closed, 0) || w.Observe(ClientScreen.Unknown, 2) || w.Observe(ClientScreen.Closed, 7)) return false;
        if (!w.Observe(ClientScreen.Closed, 9)) return false;
        w.Cooldown(10, false);
        if (w.Ready(39) || !w.Ready(40)) return false;
        if (w.Observe(ClientScreen.Login, 40) || w.Observe(ClientScreen.Lobby, 42) || !w.Observe(ClientScreen.Lobby, 44)) return false;
        if (w.Observe(ClientScreen.Login, 46) || !w.Observe(ClientScreen.Login, 48)) return false;
        OcrWord[] market = [new("METRICS", 65, 23, 105, 15), new("MINIMAP", 3035, 23, 112, 15), new("CHAT", 119, 895, 68, 15), new("login", 518, 1845, 37, 19)];
        if (!GameLogin.InGame(market, 3840, 2036) || GameLogin.LoginButton(market, 3840, 2036) != null) return false;
        OcrWord[] login = [new("Log", 460, 300, 30, 20), new("in", 495, 300, 18, 20)];
        OcrWord[] lobby = [new("Play", 400, 280, 50, 20), new("Now", 455, 280, 40, 20), new("21", 700, 380, 20, 15)];
        return GameLogin.Classify(login, 1000, 600) == ClientScreen.Login && GameLogin.Classify(lobby, 1000, 600) == ClientScreen.Lobby &&
            GameLogin.Classify([lobby[2]], 1000, 600) == ClientScreen.Unknown &&
            GameLogin.Classify([new("Login", 10, 560, 40, 14)], 1000, 600) == ClientScreen.Unknown;
    }
}

public sealed partial class GameLogin
{
    [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr hwnd, IntPtr dc, uint flags);
    static bool ClientRunning()
    {
        var processes = Process.GetProcessesByName(GameExe);
        foreach (var p in processes) p.Dispose();
        return processes.Length != 0;
    }
    internal static bool InGame(IReadOnlyList<OcrWord> words, int width, int height)
    {
        bool metrics = words.Any(o => o.Cx < width * .4 && o.Cy < height * .2 && Clean(o.Text) == "metrics");
        bool map = words.Any(o => o.Cx > width * .55 && o.Cy < height * .2 && Clean(o.Text) == "minimap");
        bool chat = words.Any(o => o.Cx < width * .4 && o.Cy > height * .2 && Clean(o.Text) == "chat");
        return (map && (metrics || chat)) || (metrics && chat);
    }
    internal static OcrWord? LoginButton(IReadOnlyList<OcrWord> words, int width, int height)
    {
        if (InGame(words, width, height)) return null;
        var hit = FindLogin(words.Where(o => o.Cx >= width * .18 && o.Cx <= width * .82 && o.Cy < height * .92).ToArray());
        return hit is { } b && b.Cx >= width * .2 && b.Cx <= width * .8 && b.Cy >= height * .12 && b.Cy <= height * .9 ? b : null;
    }
    internal static ClientScreen Classify(IReadOnlyList<OcrWord> words, int width, int height) =>
        InGame(words, width, height) ? ClientScreen.Unknown : LobbyVisible(words) ? ClientScreen.Lobby : LoginButton(words, width, height) != null ? ClientScreen.Login : ClientScreen.Unknown;

    internal static ClientScreen InspectFrame(Drawing.Bitmap frame)
    {
        double scale = Math.Min(1.5, 1920.0 / frame.Width);
        return Classify(Ocr(frame, scale), frame.Width, frame.Height);
    }

    // Passive check: never focus or restore a window just to inspect it.
    internal static ClientScreen InspectClient()
    {
        var old = SetThreadDpiAwarenessContext(PerMonitorAwareV2);
        try
        {
            var game = FindGameWindow();
            if (game == IntPtr.Zero) return ClientRunning() ? ClientScreen.Unknown : ClientScreen.Closed;
            if (IsIconic(game) || IsHungAppWindow(game) || !GetClientRect(game, out var r) || r.Right < 400 || r.Bottom < 250) return ClientScreen.Unknown;
            using var frame = new Drawing.Bitmap(r.Right, r.Bottom);
            using (var g = Drawing.Graphics.FromImage(frame))
            {
                if (GetForegroundWindow() == game)
                {
                    var at = new POINT();
                    if (!ClientToScreen(game, ref at)) return ClientScreen.Unknown;
                    g.CopyFromScreen(at.X, at.Y, 0, 0, frame.Size);
                }
                else
                {
                    var dc = g.GetHdc();
                    try { if (!PrintWindow(game, dc, 3)) return ClientScreen.Unknown; }
                    finally { g.ReleaseHdc(dc); }
                }
            }
            return InspectFrame(frame);
        }
        finally { SetThreadDpiAwarenessContext(old); }
    }
}

public partial class Dashboard
{
    ClientWatch clientWatch = new();
    bool inspecting;
    async void CheckClient()
    {
        int id = generation;
        bool Active() => id == generation && !smokeTest && worker != null && firstFrame && !closing && replay == null &&
            AutoRecover.IsChecked == true && recovery == null && !net.Down;
        if (inspecting || !Active() || !clientWatch.Ready(elapsed)) return;
        inspecting = true;
        try
        {
            var screen = await Task.Run(GameLogin.InspectClient);
            if (!Active() || !clientWatch.Ready(elapsed)) return;
            if (screen != ClientScreen.Unknown)
            {
                guardSearch?.Cancel(); gap.Disarm();
            }
            if (clientWatch.Observe(screen, elapsed)) Recover(id, screen);
        }
        catch (Exception ex)
        {
            if (!Active()) return;
            clientWatch.Cooldown(elapsed, false);
            data.Add(elapsed, "System", "Client check failed: " + ex.Message);
        }
        finally { inspecting = false; }
    }
}
