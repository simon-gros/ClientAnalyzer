using System;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;
using Drawing = System.Drawing;

namespace ClientAnalyzer;

public sealed partial class GameLogin
{
    // Fixed-size RuneMetrics panel at the top left. The circular reset control is
    // a separate button: match only the right-facing triangular glyph.
    internal static bool PlayGlyph(Drawing.Bitmap image)
    {
        if (image.Width < 812 || image.Height < 727) return false;
        int Width(int y)
        {
            int n = 0;
            for (int x = 718; x < 739; x++)
            {
                var c = image.GetPixel(x, y);
                if (c.R > 170 && c.G > 135 && c.R - c.B > 35) n++;
            }
            return n;
        }
        return Width(690) >= 12 && Width(684) is >= 3 and <= 9 && Width(695) is >= 3 and <= 10 && Width(678) < 3 && Width(702) < 3;
    }
    internal static bool MetricsVisible(Drawing.Bitmap image)
    {
        if (image.Width < 812 || image.Height < 727) return false;
        return MetricsHeader(image);
    }
    internal static string StartMetrics(CancellationToken token, out long? prior)
    {
        prior = null;
        var old = SetThreadDpiAwarenessContext(PerMonitorAwareV2);
        try
        {
            var game = FindGameWindow(); var origin = new POINT();
            if (game == IntPtr.Zero || GetForegroundWindow() != game || !GetClientRect(game, out var r) || r.Right < 812 || r.Bottom < 727 || !ClientToScreen(game, ref origin)) return "Window unavailable";
            var rect = new Drawing.Rectangle(origin.X, origin.Y, 812, 727);
            using var panel = ScreenPatch(rect);
            if (!MetricsVisible(panel)) return "Metrics header not found";
            if (!PlayGlyph(panel)) return "No play triangle; left controls unchanged";
            prior = ThievingXp(panel);
            var p = new POINT { X = origin.X + 726, Y = origin.Y + 690 };
            if (token.IsCancellationRequested || !GetCursorPos(out var back) || !GameAt(game, p) || GetForegroundWindow() != game || !SetCursorPos(p.X, p.Y)) return "Start interrupted";
            try
            {
                if (token.WaitHandle.WaitOne(140)) return "Cancelled";
                using var check = ScreenPatch(rect);
                if (!PlayGlyph(check) || !GetCursorPos(out var cur) || cur.X != p.X || cur.Y != p.Y || !GameAt(game, p) || GetForegroundWindow() != game || token.IsCancellationRequested) return "Start interrupted";
                mouse_event(2, 0, 0, 0, UIntPtr.Zero);
                try { Thread.Sleep(65); } finally { mouse_event(4, 0, 0, 0, UIntPtr.Zero); }
                Thread.Sleep(450);
                using var after = ScreenPatch(rect);
                return PlayGlyph(after) ? "Play still visible" : "Start clicked; checking XP";
            }
            finally { if (GetCursorPos(out var cur) && cur.X == p.X && cur.Y == p.Y) SetCursorPos(back.X, back.Y); }
        }
        finally { SetThreadDpiAwarenessContext(old); }
    }

    internal static bool TurnCamera(CancellationToken token, int attempt)
    {
        var game = FindGameWindow();
        if (game == IntPtr.Zero || GetForegroundWindow() != game || IsHungAppWindow(game) || token.IsCancellationRequested) return false;
        byte key = (byte)(attempt % 3 == 2 ? 'A' : 'D');
        if (GetAsyncKeyState(key) < 0 || GetAsyncKeyState(17) < 0 || GetAsyncKeyState(18) < 0 || GetAsyncKeyState(1) < 0) return false;
        keybd_event(key, 0, 0, UIntPtr.Zero);
        try { token.WaitHandle.WaitOne(attempt % 3 == 2 ? 520 : 240); }
        finally { keybd_event(key, 0, 2, UIntPtr.Zero); }
        return !token.WaitHandle.WaitOne(400) && GetForegroundWindow() == game;
    }
}

public partial class Dashboard
{
    string? runFile;
    readonly Stopwatch testClock = new();
    double? firstPick;
    double lastProgress, nextSearch, nextSample;
    int rotations;
    bool metricsChecked, guardClicked;
    CancellationTokenSource? metricsJob;
    void TraceRun(string message)
    {
        if (runFile == null) return;
        try { File.AppendAllText(runFile, FormattableString.Invariant($"{testClock.Elapsed.TotalSeconds:F1}\t{message}\n")); }
        catch (IOException) { runFile = null; }
    }
    bool timedPlaytest;
    void BeginPlaytest(string file, bool timed)
    {
        timedPlaytest = timed; runFile = file; testClock.Start();
        TraceRun(timed ? "START" : "START until stopped");
        Closing += (_, _) => TraceRun("CLOSED");
        Login.RaiseEvent(new System.Windows.RoutedEventArgs(System.Windows.Controls.Button.ClickEvent));
    }
    double nextMetricsCheck;
    void OnPick()
    {
        if (smokeTest || replay != null || worker == null || !guardClicked || Profile != "thieving") return;
        lastProgress = elapsed; rotations = 0;
        if (firstPick == null) { firstPick = testClock.Elapsed.TotalSeconds; TraceRun("FIRST_PICK"); }
        EnsureMetrics();
    }
    async void EnsureMetrics()
    {
        if (metricsChecked || metricsJob != null || guardSearch != null || recovery != null || net.Down || windowGone || closing) return;
        nextMetricsCheck = elapsed + 4;
        int id = generation;
        using var job = new CancellationTokenSource(); metricsJob = job;
        try
        {
            long? prior = null;
            string result = await Task.Run(() => GameLogin.StartMetrics(job.Token, out prior));
            if (generation != id || job.IsCancellationRequested) return;
            TraceRun("METRICS " + result); data.Add(elapsed, "System", "RuneMetrics: " + result);
            startedMetrics = result.StartsWith("Start clicked");
            if (startedMetrics) data.ObserveMetrics(prior ?? 0, false);
            metricsChecked = startedMetrics || (result.StartsWith("No play") && data.Measured);
        }
        catch (Exception ex) { TraceRun("METRICS " + ex.Message); }
        finally { if (metricsJob == job) metricsJob = null; }
    }
    void RunTick()
    {
        if (runFile == null) return;
        double now = testClock.Elapsed.TotalSeconds;
        if (timedPlaytest && firstPick.HasValue && now - firstPick.Value >= 3601) { TraceRun("COMPLETE"); Close(); return; }
        if ((!firstPick.HasValue && now > 360) || (firstPick.HasValue && (worker == null || data.Deaths > 0))) { TraceRun("HALTED"); Close(); return; }
        if (worker == null || replay != null || !firstFrame || closing) return;
        // A paused panel cannot supply the first gain and chat OCR may be silent.
        // Check the play glyph independently; a guard click is not a confirmed pick.
        if (guardClicked && !metricsChecked && elapsed >= nextMetricsCheck) EnsureMetrics();
        if (now >= nextSample)
        {
            nextSample = now + 5;
            TraceRun($"SAMPLE actions={data.Actions} chatActions={data.ChatActions} measured={data.Measured} fresh={FreshXp} coins={data.Coins} stuns={data.Stuns} down={net.Down} gap={(int)(elapsed-lastProgress)}");
        }
        if (guardSearch != null || recovery != null || metricsJob != null || net.Down || windowGone || clientWatch.Pending || !gap.Healthy(elapsed) || elapsed < nextSearch || elapsed - lastProgress < 12 || data.Deaths > 0) return;
        nextSearch = elapsed + 15;
        FindGuard(generation, refresh:true, stalled:true);
    }
}
