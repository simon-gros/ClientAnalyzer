using System;
using System.Runtime.InteropServices;

namespace ClientAnalyzer;

// Estimate from input timing only. Never record key values or send keep-alive input.
internal sealed class IdleWatch
{
    double last;
    int warned;
    public int Remaining { get; private set; }
    public bool Tick(double seconds, int minutes, bool activity)
    {
        if (activity) { last = seconds; warned = 0; }
        Remaining = Math.Max(0, (int)Math.Ceiling(minutes * 60 - (seconds - last)));
        if (minutes == 0 || Remaining > 60 || warned == minutes) return false;
        warned = minutes;
        return true;
    }

    public static bool Test()
    {
        foreach (int limit in new[] { 5, 10, 15 })
        {
            var w = new IdleWatch(); int at = limit * 60 - 60;
            if (w.Tick(at - 1, limit, false) || !w.Tick(at, limit, false) || w.Remaining != 60 ||
                w.Tick(at + 1, limit, false) || w.Tick(at + 2, limit, true) || !w.Tick(2 * at + 2, limit, false)) return false;
        }
        return !new IdleWatch().Tick(999, 0, false);
    }
}

public sealed partial class GameLogin
{
    [StructLayout(LayoutKind.Sequential)] struct InputTime { public uint Size, Tick; }
    [DllImport("user32.dll")] static extern bool GetLastInputInfo(ref InputTime time);
    internal sealed class ActivitySampler
    {
        POINT previous;
        uint stamp;
        IntPtr game;
        public bool Sample()
        {
            if (game == IntPtr.Zero || !IsWindowVisible(game)) game = FindGameWindow();
            var input = new InputTime { Size = (uint)Marshal.SizeOf<InputTime>() };
            if (!GetLastInputInfo(ref input) || !GetCursorPos(out var cursor)) return false;
            bool moved = cursor.X != previous.X || cursor.Y != previous.Y;
            bool changed = input.Tick != stamp;
            previous = cursor; stamp = input.Tick;
            return changed && game != IntPtr.Zero && !IsIconic(game) &&
                (moved ? WindowFromPoint(cursor) == game : GetForegroundWindow() == game);
        }
    }
}

public partial class Dashboard
{
    IdleWatch idle = new();
    GameLogin.ActivitySampler activity = new();
    void CheckIdle()
    {
        if (recovery != null || smokeTest || replay != null || !firstFrame || windowGone || net.Down) return;
        int limit = IdleLimit.SelectedIndex * 5;
        if (limit <= 0 || guardSearch != null || !idle.Tick(elapsed, limit, activity.Sample())) return;
        if (Profile == "thieving" && GuardRefresh.IsChecked == true && idle.Remaining > 0)
        {
            data.Add(elapsed, "System", "Idle timer: checking for a Menaphos market guard.");
            FindGuard(generation, refresh: true);
            return;
        }
        if (muted) return;
        string message = $"About {idle.Remaining}s left on the estimated {limit}-minute idle timer. Interact with RuneScape now.";
        data.Add(elapsed, "Alert", message);
        if (Notify.IsChecked == true) Toast("RuneScape idle warning", message, timeoutMs: 15000);
    }
}
