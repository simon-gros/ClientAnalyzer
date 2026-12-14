using System;
using System.Collections.Generic;
using System.Linq;
using System.Runtime.InteropServices;
using System.Threading;
using Drawing = System.Drawing;

namespace ClientAnalyzer;

public sealed partial class GameLogin
{
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(POINT point);
    [DllImport("user32.dll")] static extern short GetAsyncKeyState(int key);

    [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr hwnd, uint flags);
    static bool GameAt(IntPtr game, POINT point)
    {
        // WindowFromPoint can return the child render surface. GA_ROOT stops
        // at the top-level window, not the owner of a separate popup.
        var hit = WindowFromPoint(point);
        return hit != IntPtr.Zero && (hit == game || GetAncestor(hit, 2) == game);
    }

    // Group gold pixels into small tiles, then rank compact clusters near the player.
    // These are hover suggestions only. Colour alone never authorizes a click.
    static IEnumerable<Drawing.Point> GoldTargets(Drawing.Bitmap image)
    {
        int w = image.Width, h = image.Height, tile = Math.Clamp(h / 180, 4, 12);
        int cols = (w + tile - 1) / tile, rows = (h + tile - 1) / tile;
        var counts = new int[cols * rows];
        var armor = new int[counts.Length];
        var teal = new int[counts.Length];
        var crimson = new int[counts.Length];
        var dark = new int[counts.Length];
        var line = new byte[w * 4];
        var bits = image.LockBits(new(0, 0, w, h), Drawing.Imaging.ImageLockMode.ReadOnly, Drawing.Imaging.PixelFormat.Format32bppArgb);
        try
        {
            for (int y = 0; y < h; y++)
            {
                Marshal.Copy(bits.Scan0 + y * bits.Stride, line, 0, line.Length);
                for (int x = 0; x < w; x++)
                {
                    int i = x * 4, b = line[i], g = line[i + 1], r = line[i + 2];
                    int k = y / tile * cols + x / tile;
                    if (r < 78 && g < 95 && b < 105) dark[k]++;
                    if (r >= 110 && g >= 85 && g - b >= 17 && r - b >= 32 && r - g is >= -20 and <= 80) armor[k]++;
                    if (g > r + 18 && b > r + 23 && Math.Abs(g - b) < 52 && g >= 65) teal[k]++;
                    if (r > g + 27 && b > g + 3 && r > b + 8 && r >= 78) crimson[k]++;
                    if (r >= 130 && g >= 100 && g - b >= 48 && r - b >= 65 && r - g is >= -32 and <= 95)
                        counts[k]++;
                }
            }
        }
        finally { image.UnlockBits(bits); }
        var targets = new List<(Drawing.Point point, double score)>();
        // Gold shoulders, teal trim and a red lower garment. Keep the old
        // gold-only fallback for side views and alternate lighting.
        int ColorCount(int[] map, int x, int y, int radius)
        {
            int sum = 0;
            for (int j = Math.Max(0, y - radius); j <= Math.Min(rows - 1, y + radius); j++)
                for (int i = Math.Max(0, x - radius); i <= Math.Min(cols - 1, x + radius); i++) sum += map[j * cols + i];
            return sum;
        }
        for (int k = 0; k < armor.Length; k++)
        {
            if (armor[k] < Math.Max(2, tile * tile / 12)) continue;
            int x = k % cols, y = k / cols;
            if (ColorCount(teal, x, y, 2) < 3) continue;
            // The moving guard's front and back both have a gold collar over
            // blue fabric, dark edges, and a red crest above the shoulders.
            for (int radius = 1; radius <= 5; radius++)
            {
                int area = tile * tile * radius * radius;
                int gold = ColorCount(armor, x, y, radius);
                if (gold < area / 2) continue;
                int cloth = ColorCount(teal, x, y + radius, radius);
                int shade = ColorCount(dark, x, y, radius);
                int crest = ColorCount(crimson, x, y - 2 * radius, radius);
                if (cloth < area / 4 || shade < area / 3 || crest < area / 16) continue;
                var chest = new Drawing.Point(x * tile + tile / 2, (y + radius / 2) * tile + tile / 2);
                double shape = (Math.Min(gold, area) + Math.Min(cloth, area) + Math.Min(shade, area) + Math.Min(crest * 3, area)) / (double)area;
                double offset = Math.Abs(chest.X - w / 2) + Math.Abs(chest.Y - h / 2);
                targets.Add((chest, offset / h * .25 - 1.3 - shape * .25));
            }
            for (int d = 2; d <= 16; d += 2)
            {
                int radius = Math.Max(1, d / 3), area = tile * tile * radius * radius;
                int red = ColorCount(crimson, x, y + d, radius);
                if (red < Math.Max(3, area / 8)) continue;
                int blue = ColorCount(teal, x, y + d / 2, radius + 1);
                if (blue < area / 5) continue;
                int gold = ColorCount(armor, x, y, radius);
                var point = new Drawing.Point(x * tile + tile / 2, (y + d / 3) * tile + tile / 2);
                double quality = (Math.Min(gold, area) + Math.Min(red, area) + Math.Min(blue, area)) / (double)area;
                double distance = Math.Abs(point.X - w / 2) + Math.Abs(point.Y - h / 2);
                targets.Add((point, distance / h * .4 - .65 - quality * .18));
                break;
            }
        }
        int threshold = Math.Max(2, tile * tile / 6);
        var queue = new Queue<int>();
        for (int start = 0; start < counts.Length; start++)
        {
            if (counts[start] < threshold) continue;
            queue.Enqueue(start); counts[start] = 0;
            int l = cols, r = 0, t = rows, b = 0, size = 0;
            while (queue.TryDequeue(out int key))
            {
                int x = key % cols, y = key / cols;
                l = Math.Min(l, x); r = Math.Max(r, x); t = Math.Min(t, y); b = Math.Max(b, y); size++;
                for (int j = Math.Max(0, y - 1); j <= Math.Min(rows - 1, y + 1); j++)
                    for (int i = Math.Max(0, x - 1); i <= Math.Min(cols - 1, x + 1); i++)
                    {
                        int n = j * cols + i;
                        if (counts[n] >= threshold) { counts[n] = 0; queue.Enqueue(n); }
                    }
            }
            if (size < 3 || b - t < 1 || r - l > 26 || b - t > 44 || r - l > 3 * (b - t + 1)) continue;
            var p = new Drawing.Point((l + r + 1) * tile / 2, (t + b + 1) * tile / 2);
            double distance = Math.Abs(p.X - w / 2) + Math.Abs(p.Y - h / 2);
            targets.Add((p, distance / h - Math.Min(size, 24) * .008));
        }
        var picks = new List<Drawing.Point>();
        foreach (var target in targets.OrderBy(x => x.score))
        {
            if (picks.Any(p => Math.Abs(p.X - target.point.X) < tile * 3 && Math.Abs(p.Y - target.point.Y) < tile * 3)) continue;
            picks.Add(target.point);
            if (picks.Count == 12) break;
        }
        return picks;
    }

    static bool GuardLabel(IEnumerable<OcrWord> words)
    {
        var ordered = words.OrderBy(o => o.X).ToArray();
        foreach (var first in ordered.Where(o => Clean(o.Text).StartsWith("pickpocket", StringComparison.Ordinal)))
        {
            string text = Clean(first.Text);
            var last = first;
            foreach (var next in ordered.Where(o => o.X > first.X && Math.Abs(o.Cy - first.Cy) < first.H * .65))
            {
                if (!Adjacent(last, next)) break;
                text += Clean(next.Text); last = next;
            }
            if (text == "pickpocketmenaphosmarketguard") return true;
        }
        return false;
    }

    static bool ReadGuard(Drawing.Bitmap tip)
    {
        if (GuardLabel(Ocr(tip, 2))) return true;
        using var inverted = Inverted(tip);
        return GuardLabel(Ocr(inverted, 2));
    }

    static Drawing.Bitmap ScreenPatch(Drawing.Rectangle rect)
    {
        var bmp = new Drawing.Bitmap(rect.Width, rect.Height);
        try
        {
            using var g = Drawing.Graphics.FromImage(bmp);
            g.CopyFromScreen(rect.Location, Drawing.Point.Empty, rect.Size);
            return bmp;
        }
        catch { bmp.Dispose(); throw; }
    }

    public static string StartThieving(CancellationToken token, out bool clicked, bool requireMotion = false)
    {
        clicked = false;
        var old = SetThreadDpiAwarenessContext(PerMonitorAwareV2);
        try
        {
            token.ThrowIfCancellationRequested();
            var game = FindGameWindow();
            if (game == IntPtr.Zero || IsIconic(game)) return "Open RuneScape and start a new session to find the guard.";
            Front(game);
            void Pause(int ms) { if (token.WaitHandle.WaitOne(ms)) token.ThrowIfCancellationRequested(); }
            Pause(350);
            var origin = new POINT();
            if (GetForegroundWindow() != game || !GetClientRect(game, out var rc) || !ClientToScreen(game, ref origin) || rc.Right < 400 || rc.Bottom < 250 || !GetCursorPos(out var back))
                return "RuneScape is not ready. No click sent.";
            var bounds = new Drawing.Rectangle(origin.X, origin.Y, rc.Right, rc.Bottom);
            var expected = back;
            bool StillHere() => GetCursorPos(out var now) && now.X == expected.X && now.Y == expected.Y && GetForegroundWindow() == game;
            bool Interrupted() => !StillHere() || GetAsyncKeyState(1) < 0 || GetAsyncKeyState(2) < 0 || GetAsyncKeyState(27) < 0;
            const string stopped = "Guard search interrupted. No click sent.";
            try
            {
                if (requireMotion)
                {
                    var center = new Drawing.Rectangle(bounds.X + bounds.Width / 4, bounds.Y + bounds.Height / 4, bounds.Width / 2, bounds.Height / 2);
                    bool moving = false;
                    for (int i = 0; i < 4 && !moving; i++)
                    {
                        if (Interrupted() || IsHungAppWindow(game)) return stopped;
                        using var before = ScreenPatch(center);
                        Pause(650);
                        using var after = ScreenPatch(center);
                        moving = SceneChanged(before, after);
                    }
                    if (!moving) return "No game motion detected. Guard retry skipped.";
                }
                // The first capture can still be a loading screen after world selection.
                Drawing.Point[] targets = [];
                for (int attempt = 0; attempt < 5; attempt++)
                {
                    if (attempt > 0) Pause(1000);
                    if (Interrupted()) return stopped;
                    using var frame = ScreenPatch(bounds);
                    targets = GoldTargets(frame).ToArray();
                    if (targets.Length > 0) break;
                }
                foreach (var p in targets)
                {
                    token.ThrowIfCancellationRequested();
                    if (Interrupted()) return stopped;
                    var at = new POINT { X = origin.X + p.X, Y = origin.Y + p.Y };
                    if (!GameAt(game, at) || !SetCursorPos(at.X, at.Y)) continue;
                    expected = at;
                    Pause(420);
                    var region = Drawing.Rectangle.Intersect(bounds, new Drawing.Rectangle(at.X - 420, at.Y - 100, 840, 200));
                    bool Confirmed()
                    {
                        if (Interrupted() || !GameAt(game, at)) return false;
                        using var tip = ScreenPatch(region);
                        bool match = ReadGuard(tip);
                        SaveCandidate(tip, match);
                        return match;
                    }
                    if (!Confirmed()) continue;
                    if (requireMotion && (IsHungAppWindow(game) || !ConnectionWatch.Reachable().GetAwaiter().GetResult())) return stopped;
                    Pause(100);
                    if (!Confirmed()) continue;
                    token.ThrowIfCancellationRequested();
                    if (Interrupted() || !GameAt(game, at) || IsHungAppWindow(game)) return stopped;
                    mouse_event(2, 0, 0, 0, UIntPtr.Zero);
                    try { Thread.Sleep(65); } finally { mouse_event(4, 0, 0, 0, UIntPtr.Zero); }
                    clicked = true;
                    return "Clicked Pickpocket Menaphos market guard once.";
                }
                return "No confirmed Pickpocket Menaphos market guard tooltip. No click sent.";
            }
            finally { if (StillHere()) SetCursorPos(back.X, back.Y); }
        }
        finally { SetThreadDpiAwarenessContext(old); }
    }

    internal static bool TestGuard()
    {
        using var img = new Drawing.Bitmap(800, 600);
        using (var g = Drawing.Graphics.FromImage(img))
        {
            g.FillRectangle(Drawing.Brushes.Gold, 360, 240, 24, 48);
            g.FillRectangle(Drawing.Brushes.Red, 400, 240, 24, 48);
            g.FillRectangle(Drawing.Brushes.Yellow, 10, 10, 1, 1);
        }
        foreach (var face in new[] { ("Arial", Drawing.FontStyle.Regular), ("Segoe UI", Drawing.FontStyle.Bold) })
        {
            using var tip = new Drawing.Bitmap(840, 200);
            using (var g = Drawing.Graphics.FromImage(tip))
            using (var font = new Drawing.Font(face.Item1, 18, face.Item2, Drawing.GraphicsUnit.Pixel))
            {
                g.Clear(Drawing.Color.Black);
                g.DrawString("Pickpocket Menaphos market guard", font, Drawing.Brushes.White, 420, 110);
            }
            if (!ReadGuard(tip)) return false;
        }
        OcrWord[] label = [new("Pickpocket", 0, 0, 70, 16), new("Menaphos", 76, 0, 65, 16), new("market", 146, 0, 45, 16), new("guard", 196, 0, 38, 16)];
        return GoldTargets(img).SequenceEqual([new Drawing.Point(372, 264)]) && GuardLabel(label)
            && !GuardLabel(label.Skip(1)) && !GuardLabel([label[0] with { Text = "Talk-to" }, .. label[1..]])
            && !GuardLabel([.. label[..3], label[3] with { Y = 40 }]) && !GuardLabel([.. label[..3], label[3] with { Text = "merchant" }]);
    }
}
