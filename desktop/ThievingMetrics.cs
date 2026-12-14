using System;
using System.Linq;
using System.Threading.Tasks;
using Drawing = System.Drawing;

namespace ClientAnalyzer;

public sealed partial class GameLogin
{
    // The total row's ETA is '-' in this layout. Read only the XP column,
    // excluding the transient +XP above each row and the hourly rate to its right.
    internal static long? ThievingXp(Drawing.Bitmap panel)
    {
        if (panel.Width < 460 || panel.Height < 290 || !MetricsHeader(panel)) return null;
        long? ReadRow(int top)
        {
            using var crop = panel.Clone(new Drawing.Rectangle(57, top, 153, 25), panel.PixelFormat);
            using var padded = new Drawing.Bitmap(185, 49);
            using (var g = Drawing.Graphics.FromImage(padded))
            {
                g.Clear(Drawing.Color.FromArgb(37, 32, 30));
                g.DrawImageUnscaled(crop, 10, 12);
            }
            var text = string.Concat(Ocr(padded, 2).Select(x => x.Text)).Replace(",", "").Replace(".", "");
            return long.TryParse(text, System.Globalization.NumberStyles.None, System.Globalization.CultureInfo.InvariantCulture, out long xp) ? xp : null;
        }
        long? total = ReadRow(107);
        if (total == null) return null;
        // A newly started panel can place Thieving directly below Total.
        // Older panels may retain three intervening rows. Never use GP alone.
        return ReadRow(154) == total || ReadRow(248) == total ? total : null;
    }
    static bool MetricsHeader(Drawing.Bitmap image)
    {
        using var title = image.Clone(new Drawing.Rectangle(0, 0, 460, 100), image.PixelFormat);
        return Ocr(title, 2).Any(o => Clean(o.Text) == "metrics");
    }
    internal static long? ReadThievingXp()
    {
        var old = SetThreadDpiAwarenessContext(PerMonitorAwareV2);
        try
        {
            var game = FindGameWindow(); var origin = new POINT();
            if (game == IntPtr.Zero || IsIconic(game) || IsHungAppWindow(game) || !ClientToScreen(game, ref origin)) return null;
            if (GetForegroundWindow() != game || !GameAt(game, new POINT { X = origin.X + 100, Y = origin.Y + 260 }))
            {
                // Capture only the panel when another window covers the game.
                using var panel = new Drawing.Bitmap(460, 290);
                using (var g = Drawing.Graphics.FromImage(panel))
                {
                    var dc = g.GetHdc();
                    try { if (!PrintWindow(game, dc, 3)) return null; }
                    finally { g.ReleaseHdc(dc); }
                }
                return ThievingXp(panel);
            }
            using var frame = ScreenPatch(new Drawing.Rectangle(origin.X, origin.Y, 460, 290));
            return ThievingXp(frame);
        }
        finally { SetThreadDpiAwarenessContext(old); }
    }
}

public partial class Dashboard
{
    bool readingXp, startedMetrics, metricsMissing;
    double xpReadAt = double.NegativeInfinity;
    long? observedXp;
    bool FreshXp => elapsed - xpReadAt < 3;
    async void ReadMetrics()
    {
        if (readingXp || smokeTest || replay != null || !firstFrame || !guardClicked || Profile != "thieving" || net.Down || windowGone || recovery != null || metricsJob != null) return;
        int id = generation;
        readingXp = true;
        try
        {
            var xp = await Task.Run(GameLogin.ReadThievingXp);
            if (id != generation || worker == null || closing || recovery != null || net.Down) return;
            if (!xp.HasValue || (observedXp.HasValue && (xp.Value < observedXp.Value || xp.Value - observedXp.Value > Math.Max(2000, (elapsed - xpReadAt) * 1000))))
            {
                if (!metricsMissing && observedXp.HasValue && elapsed - xpReadAt >= 5)
                {
                    metricsMissing = true;
                    TraceRun(xp.HasValue ? "XP_REJECTED " + xp.Value : "XP_UNREADABLE");
                    data.Add(elapsed, "Capture", "RuneMetrics unavailable. Holding last measured XP; using chat for activity only.");
                }
                return;
            }
            if (metricsMissing) { TraceRun("XP_RESTORED"); data.Add(elapsed, "Capture", "RuneMetrics readings restored."); metricsMissing = false; }
            data.ObserveMetrics(xp.Value, startedMetrics);
            CheckXpGoal();
            bool gain = observedXp.HasValue && xp.Value > observedXp.Value;
            TraceRun("METRIC_XP " + xp.Value);
            xpReadAt = elapsed; observedXp = xp;
            if (gain)
            {
                lastProgress = elapsed; rotations = 0;
                PickpocketGain();
                if (retryingStun) guardSearch?.Cancel();
                if (firstPick == null || !metricsChecked) OnPick();
            }
        }
        catch (Exception ex) { if (id == generation) TraceRun("Metrics read: " + ex.Message); }
        finally { readingXp = false; }
    }
}
