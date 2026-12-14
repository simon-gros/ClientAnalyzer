using System;
using System.IO;
using System.Linq;
using Drawing = System.Drawing;

namespace ClientAnalyzer;

public sealed partial class GameLogin
{
    // Opt-in playtest only. Bounded rolling set of crops, no desktop-wide capture.
    static readonly string? Calibration = Environment.GetEnvironmentVariable("CLIENT_ANALYZER_GUARD_CROPS");
    static int cropIndex;
    static void SaveCandidate(Drawing.Bitmap tip, bool match)
    {
        if (string.IsNullOrEmpty(Calibration)) return;
        try
        {
            Directory.CreateDirectory(Calibration);
            string slot = match ? "match" : "miss";
            string file = Path.Combine(Calibration, $"{slot}-{cropIndex++ % 24:00}.png");
            tip.Save(file, Drawing.Imaging.ImageFormat.Png);
        }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException or System.Runtime.InteropServices.ExternalException) { }
    }

    internal static void ProbeScene(string source, string report)
    {
        using var img = new Drawing.Bitmap(source);
        using var output = new StreamWriter(report);
        output.WriteLine("Direct XP: " + ThievingXp(img));
        output.WriteLine("Metrics: " + MetricsVisible(img) + " Play: " + PlayGlyph(img));
        foreach (var p in GoldTargets(img)) output.WriteLine($"{p.X},{p.Y}");
        if (img.Width > 1000)
        {
            var words = Ocr(img);
            output.WriteLine("In-game: " + InGame(words, img.Width, img.Height));
            output.WriteLine("Login: " + LoginButton(words, img.Width, img.Height));
        }
        else output.WriteLine("Guard tooltip: " + ReadGuard(img));
    }

    // Transparent reference against deliberately closer gold distractors. Measures
    // hover candidate rank, not OCR, game hitboxes or successful interactions.
    internal static void ProbeGuard(string source, string report)
    {
        using var guard = new Drawing.Bitmap(source);
        using var output = new StreamWriter(report);
        foreach (int height in new[] { 48, 72, 96, 128, 180, 240 })
        foreach (bool bright in new[] { false, true })
        {
            int width = (int)Math.Round(height * guard.Width / (double)guard.Height);
            using var sprite = new Drawing.Bitmap(guard, width, height);
            if (bright)
                for (int y = 0; y < height; y++) for (int x = 0; x < width; x++)
                {
                    var c = sprite.GetPixel(x, y);
                    if (c.R > c.B + 16 && c.G > c.B + 10)
                        sprite.SetPixel(x, y, Drawing.Color.FromArgb(c.A, Math.Min(255, c.R + 55), Math.Min(255, c.G + 45), c.B / 2));
                }
            using var frame = new Drawing.Bitmap(1920, 1080);
            int left = 1310 - width / 2, top = 500 - height / 2;
            using (var g = Drawing.Graphics.FromImage(frame))
            {
                g.Clear(Drawing.Color.FromArgb(82, 74, 65));
                for (int i = 0; i < 15; i++) g.FillEllipse(Drawing.Brushes.Gold, 785 + i % 5 * 65, 430 + i / 5 * 75, 15, 20);
                g.DrawImageUnscaled(sprite, left, top);
            }
            var hits = GoldTargets(frame).ToArray();
            int rank = Array.FindIndex(hits, p => p.X >= left && p.X < left + width && p.Y >= top && p.Y < top + height && sprite.GetPixel(p.X - left, p.Y - top).A >= 160);
            output.WriteLine($"{height}px {(bright ? "bright" : "original")} rank={rank + 1}");
        }
    }
}
