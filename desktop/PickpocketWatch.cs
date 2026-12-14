using System;
using System.Runtime.InteropServices;
using Drawing = System.Drawing;

namespace ClientAnalyzer;

// One search per gap. The first panel value is a baseline, not a gain.
internal sealed class PickpocketWatch
{
    long? panel;
    double? armedAt;
    public double FrameAt = double.NegativeInfinity;
    public double OnlineAt = double.NegativeInfinity;
    public bool Panel(long xp)
    {
        bool gained = panel.HasValue && xp > panel.Value;
        panel = xp;
        return gained;
    }
    public void Arm(double now) => armedAt = now;
    public void Disarm() => armedAt = null;
    public bool Healthy(double now) => now - FrameAt < 2.8 && now - OnlineAt < 2.5;
    public bool Due(double now) => armedAt is double last && now - last > 3 && Healthy(now);
    internal static bool Test()
    {
        var w = new PickpocketWatch { FrameAt = 4, OnlineAt = 4 };
        if (w.Panel(100) || w.Panel(100) || w.Due(4) || !w.Panel(120)) return false;
        w.Arm(1);
        if (w.Due(4) || !w.Due(4.01)) return false;
        w.Disarm(); if (w.Due(5)) return false;
        w.Arm(5); if (w.Due(9)) return false;
        w.FrameAt = 9; if (w.Due(9)) return false;
        w.OnlineAt = 9; if (!w.Due(9)) return false;
        w.Arm(9); return !w.Due(9.1);
    }
}

public sealed partial class GameLogin
{
    [DllImport("user32.dll")] static extern bool IsHungAppWindow(IntPtr hwnd);
    // Fresh captures alone can be copies of one frozen frame. Sample the scene,
    // not the chat box, panel clock or pointer tooltip. Motion is a heuristic.
    static bool SceneChanged(Drawing.Bitmap before, Drawing.Bitmap after)
    {
        using var a = new Drawing.Bitmap(before, 128, 80);
        using var b = new Drawing.Bitmap(after, 128, 80);
        int changes = 0;
        for (int y = 0; y < 80; y++)
            for (int x = 0; x < 128; x++)
            {
                var p = a.GetPixel(x, y); var q = b.GetPixel(x, y);
                if (Math.Abs(p.R - q.R) + Math.Abs(p.G - q.G) + Math.Abs(p.B - q.B) > 24 && ++changes >= 12) return true;
            }
        return false;
    }
    internal static bool TestScene()
    {
        using var a = new Drawing.Bitmap(128, 80);
        using var b = new Drawing.Bitmap(128, 80);
        if (SceneChanged(a, b)) return false;
        using (var g = Drawing.Graphics.FromImage(b)) g.FillRectangle(Drawing.Brushes.Gold, 24, 20, 10, 20);
        return SceneChanged(a, b);
    }
}

public partial class Dashboard
{
    PickpocketWatch gap = new();
    bool checkingGap;
    void PickpocketGain()
    {
        gap.Arm(watch.Elapsed.TotalSeconds);
        if (!checkingGap) return;
        guardSearch?.Cancel();
        Subtitle.Text = "Pickpocketing resumed; guard search cancelled.";
    }
    void CheckGap()
    {
        if (smokeTest || replay != null || !firstFrame || Profile != "thieving") return;
        double now = watch.Elapsed.TotalSeconds;
        if (net.Down || windowGone || recovery != null || !gap.Healthy(now))
        {
            if (checkingGap) guardSearch?.Cancel();
            return;
        }
        if (guardSearch != null || !gap.Due(now)) return;
        gap.Disarm();
        data.Add(elapsed, "System", "No pickpocket gain for over 3s. Checking game motion before searching again.");
        FindGuard(generation, refresh: true, stalled: true);
    }
}
