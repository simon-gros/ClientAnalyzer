using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Linq;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.WindowsRuntime;
using System.Text.RegularExpressions;
using System.Threading;
using System.Threading.Tasks;
using Microsoft.Win32;
using Windows.Graphics.Imaging;
using Windows.Media.Ocr;
using Drawing = System.Drawing;

namespace ClientAnalyzer;

/// One OCR word in window client pixels.
public readonly record struct OcrWord(string Text, double X, double Y, double W, double H)
{
    public double Cx => X + W / 2;
    public double Cy => Y + H / 2;
}

/// The login chain behind the dashboard's "Log in" button:
/// Steam running and signed in -> RuneScape launched from Steam -> game window
/// maximized -> "Login" clicked -> world button clicked in the lobby.
/// Screens are recognised by on-screen text (Windows OCR), so it does not
/// depend on resolution or exact button positions. It clicks with the real
/// mouse and puts the cursor back afterwards.
public sealed partial class GameLogin
{
    public const string SteamAppId = "1343400";
    public const string GameExe = "rs2client";
    public int World { get; init; } = 21;
    readonly IProgress<string> progress;
    readonly CancellationToken cancel;

    public GameLogin(IProgress<string> progress, CancellationToken cancel) { this.progress = progress; this.cancel = cancel; }

    void Say(string s) => progress.Report(s);

    /// Runs the chain on its own thread. That thread uses physical pixels for
    /// window rects, screen copies and the cursor, even when Windows display
    /// scaling is above 100 %; the dashboard's UI thread is left alone.
    public Task<bool> Run(bool recovering = false)
    {
        var done = new TaskCompletionSource<bool>();
        var t = new Thread(() =>
        {
            SetThreadDpiAwarenessContext(PerMonitorAwareV2);
            try { done.SetResult(Chain(recovering)); }
            catch (OperationCanceledException) { Say("Login cancelled"); done.SetResult(false); }
            catch (Exception ex) { Say("Login failed: " + ex.Message); done.SetResult(false); }
            finally { lastShot?.Dispose(); lastShot = null; }
        }) { IsBackground = true, Name = "GameLogin" };
        t.SetApartmentState(ApartmentState.MTA);
        t.Start();
        return done.Task;
    }

    void Wait(int ms) { if (cancel.WaitHandle.WaitOne(ms)) throw new OperationCanceledException(); }

    bool Chain(bool recovering)
    {
        cancel.ThrowIfCancellationRequested();
        // 1. Steam
        bool launching = FindGameWindow() == IntPtr.Zero;
        if (launching)
        {
            if (recovering && ClientRunning()) { Say("Client still running; waiting for its window."); return false; }
            if (!SteamSignedIn())
            {
                if (Process.GetProcessesByName("steam").Length == 0)
                {
                    var exe = Registry.GetValue(@"HKEY_CURRENT_USER\Software\Valve\Steam", "SteamExe", null) as string;
                    if (string.IsNullOrEmpty(exe)) { Say("Steam is not installed"); return false; }
                    Say("Starting Steam");
                    Process.Start(new ProcessStartInfo(exe) { UseShellExecute = true });
                }
                else Say("Waiting for Steam to sign in");
                if (!Until(SteamSignedIn, TimeSpan.FromMinutes(3))) { Say("Steam did not sign in within 3 minutes - sign in to Steam, then try again"); return false; }
                Wait(3000); // Steam finishes starting its UI
            }
            // 2. RuneScape through Steam
            cancel.ThrowIfCancellationRequested();
            if (recovering && ClientRunning()) return false;
            Say("Starting RuneScape from Steam");
            Process.Start(new ProcessStartInfo($"steam://rungameid/{SteamAppId}") { UseShellExecute = true });
            if (!Until(() => FindGameWindow() != IntPtr.Zero, TimeSpan.FromMinutes(4))) { Say("RuneScape did not open within 4 minutes"); return false; }
        }
        // 3. Maximize and bring to the front
        var hwnd = FindGameWindow();
        if (hwnd == IntPtr.Zero) { Say("The game window closed"); return false; }
        cancel.ThrowIfCancellationRequested();
        if (recovering && IsIconic(hwnd)) return false;
        Say("Maximizing the game window");
        if (!IsZoomed(hwnd)) ShowWindow(hwnd, SwMaximize);
        Front(hwnd);
        Wait(1500);

        // 4. Login screen -> 5. lobby -> world
        Say("Waiting for the login screen");
        var started = Stopwatch.StartNew();
        int loginClicks = 0, worldClicks = 0;
        var lastClick = Stopwatch.StartNew();
        int clear = 0, focusRetries = 0;
        bool RetryFocus()
        {
            if (++focusRetries > 5) { Say("RuneScape is covered or out of focus. Bring it to the front and retry."); return false; }
            Say("Waiting for RuneScape focus; reading the screen again");
            Wait(1000);
            return true;
        }
        while (started.Elapsed < TimeSpan.FromMinutes(4))
        {
            cancel.ThrowIfCancellationRequested();
            hwnd = FindGameWindow();
            if (hwnd == IntPtr.Zero)
            {
                if (recovering && !ClientRunning()) { Say("Client closed during login."); return false; }
                Wait(1500); continue;
            }
            if (recovering && IsIconic(hwnd)) return false;
            if (!IsZoomed(hwnd)) ShowWindow(hwnd, SwMaximize);
            Front(hwnd);
            if (GetForegroundWindow() != hwnd)
            {
                if (!RetryFocus()) return false;
                continue;
            }
            var words = Read(hwnd);
            if (words == null) { Wait(1500); continue; }
            var (w, h) = words.Value.Size;
            cancel.ThrowIfCancellationRequested();
            if (InGame(words.Value.Words, w, h))
            {
                Say("In-game interface detected; starting live monitoring");
                return true;
            }
            bool lobby = LobbyVisible(words.Value.Words);
            var world = recovering && !lobby ? null : FindWorld(words.Value.Words, w, h, World);
            var login = world == null ? LoginButton(words.Value.Words, w, h) : null;
            if (recovering && worldClicks == 0 && loginClicks == 0 && world == null && login == null && started.Elapsed.TotalSeconds > (launching ? 120 : 20))
            {
                Say("No login or World 21 lobby detected; leaving the game alone.");
                return false;
            }
            if (recovering && lobby && world == null) { clear = 0; Wait(1500); continue; }
            if (world is { } wb)
            {
                clear = 0;
                if (worldClicks == 0 || lastClick.Elapsed > TimeSpan.FromSeconds(12))
                {
                    if (worldClicks >= 3) { SaveLastShot(); Say($"World {World} did not respond to 3 clicks"); return false; }
                    Say($"Choosing world {World}");
                    if (!Click(hwnd, wb.Cx, wb.Cy)) { if (!RetryFocus()) return false; continue; }
                    focusRetries = 0; worldClicks++; lastClick.Restart();
                }
            }
            else if (login is { } lb)
            {
                clear = 0;
                if (loginClicks == 0 || lastClick.Elapsed > TimeSpan.FromSeconds(12))
                {
                    if (loginClicks >= 3) { Say("The Login button did not respond to 3 clicks"); return false; }
                    Say("Clicking Login");
                    if (!Click(hwnd, lb.Cx, lb.Cy)) { if (!RetryFocus()) return false; continue; }
                    focusRetries = 0; loginClicks++; lastClick.Restart();
                }
            }
            else if (worldClicks > 0 && ++clear >= 3)
            {
                Say($"Logged in to world {World}");
                return true;
            }
            Wait(1500);
        }
        SaveLastShot();
        Say(worldClicks > 0 ? $"Clicked world {World}, but the lobby did not close" : loginClicks > 0 ? $"Clicked Login, but world {World} never appeared" : "Did not find the Login button - already logged in?");
        return false;
    }

    bool Until(Func<bool> done, TimeSpan limit)
    {
        var t = Stopwatch.StartNew();
        while (t.Elapsed < limit) { if (done()) return true; Wait(1000); }
        return done();
    }

    // ---- recognition (pure, covered by the self-test) ----

    static string Clean(string s) => Regex.Replace(s.ToLowerInvariant(), @"[^a-z0-9]", "");

    // OCR reading order can jump between columns on the same row.
    static bool Adjacent(OcrWord a, OcrWord b) => b.X >= a.X + a.W - a.H * .25 &&
        b.X <= a.X + a.W + a.H * 1.5 && Math.Abs(b.Cy - a.Cy) < a.H * .65;

    static bool WorldNumber(string text, string n) =>
        Regex.IsMatch(text, @"^\s*[*\u2605\u2606\u2B50]?\s*#?\s*" + n + @"\s*$");

    /// The "Login" / "Log in" button text. Words of a longer sentence
    /// ("Login with your Jagex account") lose to a word that stands alone.
    public static OcrWord? FindLogin(IReadOnlyList<OcrWord> words)
    {
        OcrWord? best = null; double bestScore = 0;
        for (int i = 0; i < words.Count; i++)
        {
            var c = Clean(words[i].Text);
            OcrWord? hit = null;
            if (c is "login" or "logn" or "iogin") hit = words[i];
            else if (c == "log" && i + 1 < words.Count && Clean(words[i + 1].Text) == "in" && Adjacent(words[i], words[i + 1]))
            {
                var n = words[i + 1];
                hit = new OcrWord("Log in", words[i].X, Math.Min(words[i].Y, n.Y), n.X + n.W - words[i].X, Math.Max(words[i].H, n.H));
            }
            if (hit is not { } hw) continue;
            int neighbours = words.Count(o => !o.Equals(words[i]) && Math.Abs(o.Cy - hw.Cy) < hw.H && Math.Abs(o.Cx - hw.Cx) < hw.W * 2.5) - (hw.Text == "Log in" ? 1 : 0);
            double score = 1.0 / (1 + neighbours) + hw.H / 1000.0;
            if (score > bestScore) { best = hw; bestScore = score; }
        }
        return best;
    }

    /// The lobby's world button. The lobby is a panel in the upper middle of
    /// the game window with the world number, next to a yellow star, in its
    /// lower right - which can sit above the window's half line. Preference:
    /// "World 21", then a "21" with a star glyph on it (from OCR or the star
    /// search), then a bare "21"; all right of 35 % and below 15 % of the window.
    public static OcrWord? FindWorld(IReadOnlyList<OcrWord> words, double width, double height, int world)
    {
        string n = world.ToString();
        OcrWord? bare = null, starred = null;
        for (int i = 0; i < words.Count; i++)
        {
            var o = words[i];
            if (o.Cx < width * 0.35 || o.Cy < height * 0.15) continue;
            if (Regex.IsMatch(o.Text, @"^\s*world\s*#?\s*" + n + @"\s*$", RegexOptions.IgnoreCase)) return o;
            if (Clean(o.Text) == "world" && i + 1 < words.Count && WorldNumber(words[i + 1].Text, n) && Adjacent(o, words[i + 1]))
                return new OcrWord("World " + n, o.X, o.Y, words[i + 1].X + words[i + 1].W - o.X, o.H);
            if (!WorldNumber(o.Text, n)) continue;
            if (Regex.IsMatch(o.Text, @"[^0-9A-Za-z\s#]")) starred ??= o; else bare ??= o;
        }
        return starred ?? bare;
    }

    // ---- screen ----

    public static IntPtr FindGameWindow()
    {
        var clients = Process.GetProcessesByName(GameExe);
        try
        {
            foreach (var p in clients)
            {
                var h = p.MainWindowHandle;
                if (h != IntPtr.Zero && IsWindowVisible(h)) return h;
            }
        }
        finally { foreach (var p in clients) p.Dispose(); }
        return IntPtr.Zero;
    }

    static bool SteamSignedIn() =>
        Process.GetProcessesByName("steam").Length > 0 &&
        Registry.GetValue(@"HKEY_CURRENT_USER\Software\Valve\Steam\ActiveProcess", "ActiveUser", 0) is int u && u != 0;

    static void Front(IntPtr hwnd)
    {
        if (GetForegroundWindow() == hwnd) return;
        if (IsIconic(hwnd)) ShowWindow(hwnd, SwRestore);
        // Windows only lets the foreground app hand focus over; a no-op Alt
        // press counts as input and lifts that lock.
        keybd_event(0x12, 0, 0, UIntPtr.Zero); keybd_event(0x12, 0, 2, UIntPtr.Zero);
        SetForegroundWindow(hwnd);
    }

    /// OCR of the window's client area as it is on screen.
    (List<OcrWord> Words, (int, int) Size)? Read(IntPtr hwnd)
    {
        if (!GetClientRect(hwnd, out var rc) || rc.Right < 200 || rc.Bottom < 200) return null;
        var origin = new POINT();
        ClientToScreen(hwnd, ref origin);
        using var bmp = new Drawing.Bitmap(rc.Right, rc.Bottom, Drawing.Imaging.PixelFormat.Format32bppArgb);
        using (var g = Drawing.Graphics.FromImage(bmp)) g.CopyFromScreen(origin.X, origin.Y, 0, 0, bmp.Size);
        var words = Ocr(bmp);
        if (!InGame(words, bmp.Width, bmp.Height) && LoginButton(words, bmp.Width, bmp.Height) == null) words.AddRange(NumbersByStars(bmp, World));
        lastShot?.Dispose(); lastShot = (Drawing.Bitmap)bmp.Clone();
        return (words, (rc.Right, rc.Bottom));
    }

    Drawing.Bitmap? lastShot;

    /// Saves what the chain last saw, so a failed login can be looked at.
    void SaveLastShot()
    {
        if (lastShot == null) return;
        var path = System.IO.Path.Combine(System.IO.Path.GetTempPath(), "ClientAnalyzer-login.png");
        try { lastShot.Save(path); Say("Last screen saved to " + path); } catch { }
    }

    /// Yellow star icons (favourite worlds) in the search area of FindWorld.
    public static List<Drawing.Rectangle> FindStars(Drawing.Bitmap bmp)
    {
        int x0 = (int)(bmp.Width * 0.35), y0 = (int)(bmp.Height * 0.15), w = bmp.Width - x0, h = bmp.Height - y0;
        var stars = new List<Drawing.Rectangle>();
        if (w <= 0 || h <= 0) return stars;
        var data = bmp.LockBits(new Drawing.Rectangle(x0, y0, w, h), Drawing.Imaging.ImageLockMode.ReadOnly, Drawing.Imaging.PixelFormat.Format32bppArgb);
        // A sub-rectangle lock keeps the full bitmap's stride; the last row
        // ends after w pixels, so don't copy a full stride past it.
        byte[] px = new byte[data.Stride * (h - 1) + w * 4];
        Marshal.Copy(data.Scan0, px, 0, px.Length);
        int stride = data.Stride;
        bmp.UnlockBits(data);
        var yellow = new bool[w * h];
        for (int y = 0; y < h; y++)
            for (int x = 0; x < w; x++)
            {
                int i = y * stride + x * 4; byte b = px[i], g = px[i + 1], r = px[i + 2];
                yellow[y * w + x] = r > 180 && g > 140 && b < 110 && r - b > 110 && Math.Abs(r - g) < 90;
            }
        var seen = new bool[w * h];
        var stack = new Stack<int>();
        for (int start = 0; start < yellow.Length; start++)
        {
            if (!yellow[start] || seen[start]) continue;
            int minX = int.MaxValue, minY = int.MaxValue, maxX = 0, maxY = 0, count = 0;
            stack.Push(start); seen[start] = true;
            while (stack.Count > 0)
            {
                int p = stack.Pop(), x = p % w, y = p / w; count++;
                minX = Math.Min(minX, x); maxX = Math.Max(maxX, x); minY = Math.Min(minY, y); maxY = Math.Max(maxY, y);
                if (x > 0 && yellow[p - 1] && !seen[p - 1]) { seen[p - 1] = true; stack.Push(p - 1); }
                if (x < w - 1 && yellow[p + 1] && !seen[p + 1]) { seen[p + 1] = true; stack.Push(p + 1); }
                if (y > 0 && yellow[p - w] && !seen[p - w]) { seen[p - w] = true; stack.Push(p - w); }
                if (y < h - 1 && yellow[p + w] && !seen[p + w]) { seen[p + w] = true; stack.Push(p + w); }
            }
            int bw = maxX - minX + 1, bh = maxY - minY + 1;
            double fill = count / (double)(bw * bh), aspect = bw / (double)bh;
            if (bw >= 6 && bh >= 6 && bw <= 64 && bh <= 64 && aspect > 0.65 && aspect < 1.5 && fill > 0.25 && fill < 0.8)
                stars.Add(new Drawing.Rectangle(x0 + minX, y0 + minY, bw, bh));
        }
        return stars;
    }

    /// Reads the small text around each star at high zoom; the world number
    /// comes back as "★21" in window coordinates so FindWorld prefers it.
    public static List<OcrWord> NumbersByStars(Drawing.Bitmap bmp, int world)
    {
        var found = new List<OcrWord>();
        string n = world.ToString();
        foreach (var star in FindStars(bmp))
        {
            var area = Drawing.Rectangle.Intersect(new Drawing.Rectangle(star.X - star.Width * 6, star.Y - star.Height, star.Width * 13, star.Height * 3), new Drawing.Rectangle(0, 0, bmp.Width, bmp.Height));
            if (area.Width < 8 || area.Height < 8) continue;
            using var crop = bmp.Clone(area, Drawing.Imaging.PixelFormat.Format32bppArgb);
            foreach (var invert in new[] { false, true })
            {
                using var img = invert ? Inverted(crop) : null;
                var hits = Ocr(img ?? crop, 4).Where(o => WorldNumber(o.Text, n) && Math.Abs(area.Y + o.Cy - (star.Y + star.Height / 2.0)) <= star.Height * .65).ToList();
                if (hits.Count == 0) continue;
                var o = hits.OrderBy(o => Math.Abs(area.X + o.Cx - (star.X + star.Width / 2.0))).First();
                found.Add(new OcrWord("★" + n, area.X + o.X, area.Y + o.Y, o.W, o.H));
                break;
            }
        }
        return found;
    }

    static Drawing.Bitmap Inverted(Drawing.Bitmap src)
    {
        var dst = new Drawing.Bitmap(src.Width, src.Height, Drawing.Imaging.PixelFormat.Format32bppArgb);
        var m = new Drawing.Imaging.ColorMatrix(new[] { new float[] { -1, 0, 0, 0, 0 }, new float[] { 0, -1, 0, 0, 0 }, new float[] { 0, 0, -1, 0, 0 }, new float[] { 0, 0, 0, 1, 0 }, new float[] { 1, 1, 1, 0, 1 } });
        using var attr = new Drawing.Imaging.ImageAttributes(); attr.SetColorMatrix(m);
        using var g = Drawing.Graphics.FromImage(dst);
        g.DrawImage(src, new Drawing.Rectangle(0, 0, src.Width, src.Height), 0, 0, src.Width, src.Height, Drawing.GraphicsUnit.Pixel, attr);
        return dst;
    }

    public static List<OcrWord> Ocr(Drawing.Bitmap bmp) => Ocr(bmp, bmp.Height < 1400 ? 2 : 1);

    public static List<OcrWord> Ocr(Drawing.Bitmap bmp, double scale)
    {
        var engine = OcrEngine.TryCreateFromUserProfileLanguages() ?? OcrEngine.TryCreateFromLanguage(new Windows.Globalization.Language("en-US"))
            ?? throw new InvalidOperationException("Windows OCR is not available");
        // Windows OCR reads small UI text better zoomed (2x on 1080p, none on 4K).
        using var src = scale == 1 ? null : new Drawing.Bitmap(bmp, (int)(bmp.Width * scale), (int)(bmp.Height * scale));
        var img = src ?? bmp;
        var data = img.LockBits(new Drawing.Rectangle(0, 0, img.Width, img.Height), Drawing.Imaging.ImageLockMode.ReadOnly, Drawing.Imaging.PixelFormat.Format32bppArgb);
        byte[] px = new byte[data.Stride * img.Height];
        Marshal.Copy(data.Scan0, px, 0, px.Length);
        img.UnlockBits(data);
        using var sb = new SoftwareBitmap(BitmapPixelFormat.Bgra8, img.Width, img.Height, BitmapAlphaMode.Premultiplied);
        sb.CopyFromBuffer(px.AsBuffer());
        var result = engine.RecognizeAsync(sb).AsTask().GetAwaiter().GetResult();
        var words = new List<OcrWord>();
        foreach (var line in result.Lines)
            foreach (var w in line.Words)
                words.Add(new OcrWord(w.Text, w.BoundingRect.X / scale, w.BoundingRect.Y / scale, w.BoundingRect.Width / scale, w.BoundingRect.Height / scale));
        return words;
    }

    bool Click(IntPtr hwnd, double x, double y)
    {
        var p = new POINT { X = (int)Math.Round(x), Y = (int)Math.Round(y) };
        cancel.ThrowIfCancellationRequested();
        if (!ClientToScreen(hwnd, ref p) || GetForegroundWindow() != hwnd || !GetCursorPos(out var back))
            return false;
        if (!GameAt(hwnd, p)) return false;
        SetCursorPos(p.X, p.Y); Thread.Sleep(120);
        // The game wants a move over the button before the press.
        SetCursorPos(p.X + 1, p.Y); Thread.Sleep(80);
        cancel.ThrowIfCancellationRequested();
        if (!GetCursorPos(out var current) || current.X != p.X + 1 || current.Y != p.Y || GetForegroundWindow() != hwnd || !GameAt(hwnd, current))
            throw new InvalidOperationException("Login click interrupted");
        mouse_event(0x0002, 0, 0, 0, UIntPtr.Zero); Thread.Sleep(70);
        mouse_event(0x0004, 0, 0, 0, UIntPtr.Zero); Thread.Sleep(150);
        SetCursorPos(back.X, back.Y);
        return true;
    }

    const int SwMaximize = 3, SwRestore = 9;
    static readonly IntPtr PerMonitorAwareV2 = new(-4);
    [StructLayout(LayoutKind.Sequential)] struct POINT { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)] struct RECT { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] static extern bool IsZoomed(IntPtr h);
    [DllImport("user32.dll")] static extern bool IsIconic(IntPtr h);
    [DllImport("user32.dll")] static extern bool ShowWindow(IntPtr h, int cmd);
    [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr h);
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr h, ref POINT p);
    [DllImport("user32.dll")] static extern bool GetCursorPos(out POINT p);
    [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern void mouse_event(uint flags, uint dx, uint dy, uint data, UIntPtr extra);
    [DllImport("user32.dll")] static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);

    /// Self-test on made-up OCR output.
    public static bool Test()
    {
        var sentence = new List<OcrWord> { new("Login", 100, 100, 50, 20), new("with", 155, 100, 40, 20), new("Jagex", 200, 100, 50, 20), new("Login", 900, 600, 80, 30) };
        if (FindLogin(sentence) is not { X: 900 }) return false;
        var split = new List<OcrWord> { new("Log", 500, 500, 40, 24), new("in", 545, 500, 20, 24) };
        if (FindLogin(split) is not { X: 500, W: 65 }) return false;
        if (FindLogin([new("Logout", 10, 10, 60, 20)]) != null) return false;
        var lobby = new List<OcrWord> { new("21", 100, 900, 30, 20), new("World", 1500, 950, 60, 22), new("21", 1565, 950, 30, 22), new("Play", 1700, 950, 50, 22) };
        if (FindWorld(lobby, 1920, 1080, 21) is not { X: 1500 }) return false;
        if (FindWorld([new("21", 100, 900, 30, 20), new("121", 1500, 900, 40, 20), new("21", 1600, 1000, 30, 20)], 1920, 1080, 21) is not { X: 1600 }) return false;
        if (FindWorld([new("21", 1600, 50, 30, 20)], 1920, 1080, 21) != null) return false;
        // Lobby panel in the upper middle: its corner is above the half line.
        if (FindWorld([new("21", 1250, 480, 30, 20)], 1920, 1080, 21) is not { X: 1250 }) return false;
        if (FindWorld([new("21", 1500, 900, 30, 20), new("☆21", 1250, 480, 40, 20)], 1920, 1080, 21) is not { X: 1250 }) return false;
        if (FindWorld([new("*121", 1250, 480, 40, 20)], 1920, 1080, 21) != null) return false;
        if (FindWorld([new("21%", 900, 480, 40, 20), new("2.1", 980, 480, 40, 20)], 1920, 1080, 21) != null) return false;
        if (FindWorld([new("World", 750, 480, 60, 20), new("21", 1500, 480, 30, 20), new("☆21", 1250, 480, 40, 20)], 1920, 1080, 21) is not { X: 1250 }) return false;
        if (FindLogin([new("Log", 500, 500, 40, 24), new("in", 900, 500, 20, 24)]) != null) return false;
        // A drawn star with "21" beside it, found by the star search.
        using (var shot = new Drawing.Bitmap(1600, 900))
        {
            using (var g = Drawing.Graphics.FromImage(shot))
            {
                g.Clear(Drawing.Color.FromArgb(30, 26, 20));
                var pts = Enumerable.Range(0, 10).Select(k => { double a = -Math.PI / 2 + k * Math.PI / 5, r = k % 2 == 0 ? 10 : 4; return new Drawing.PointF((float)(1000 + r * Math.Cos(a)), (float)(380 + r * Math.Sin(a))); }).ToArray();
                g.FillPolygon(new Drawing.SolidBrush(Drawing.Color.FromArgb(250, 200, 40)), pts);
                g.DrawString("21", new Drawing.Font("Arial", 9), Drawing.Brushes.Gainsboro, 1014, 372);
            }
            if (FindStars(shot) is not [var st] || Math.Abs(st.X - 990) > 3) return false;
            if (NumbersByStars(shot, 21) is not [var num] || num.X < 1005 || num.X > 1040) return false;
            if (FindWorld(NumbersByStars(shot, 21), 1600, 900, 21) is not { } fw || fw.X != num.X) return false;
        }
        return true;
    }
}
