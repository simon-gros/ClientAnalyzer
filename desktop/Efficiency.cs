using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text.Json;

namespace ClientAnalyzer;

// Based on Screen Watcher persistence.load_cycles and cmd_stats. Occupancy
// measures slots, not stack sizes. Confirm the drop on a second valid poll.
internal sealed class Efficiency
{
    int? previous, possibleBank;
    int peak, startSlots;
    double firstGain = -1, lastGain, lastSample = -1, dropAt;
    public int Trips, Slots;
    public double Gathering, Transit;
    public double CycleSeconds => Gathering + Transit;
    public double Effective => CycleSeconds > 0 ? Slots * 3600 / CycleSeconds : 0;
    public double Active => Gathering > 0 ? Slots * 3600 / Gathering : 0;
    public double LostPercent => Gathering > 0 ? 100 * Transit / CycleSeconds : 0;
    public void Observe(IReadOnlyDictionary<string, string> state, double now)
    {
        if (state.GetValueOrDefault("pack_nearly_full.valid") != "1" || state.ContainsKey("health.backpack") ||
            !int.TryParse(state.GetValueOrDefault("pack_nearly_full.occupied"), out int n) || n is < 0 or > 28) return;
        if (previous == null || now - lastSample > 300 || now < lastSample)
        {
            previous = startSlots = peak = n; lastSample = now; firstGain = -1; possibleBank = null; return;
        }
        lastSample = now;
        if (n + 2 < previous.Value)
        {
            if (possibleBank == null) { possibleBank = n; dropAt = now; return; }
            // Single-gain cycles provide no measurable active duration.
            if (firstGain >= 0 && lastGain > firstGain && peak > startSlots)
            {
                Trips++; Slots += peak - startSlots;
                Gathering += lastGain - firstGain; Transit += dropAt - lastGain;
            }
            firstGain = -1; previous = startSlots = peak = possibleBank.Value;
        }
        possibleBank = null;
        if (n > previous.Value && n > peak)
        {
            if (firstGain < 0) firstGain = now;
            lastGain = now; peak = n;
        }
        previous = n;
    }
    public static bool Test()
    {
        var e = new Efficiency();
        void Poll(int n, int t, bool valid = true) => e.Observe(new Dictionary<string, string>
        {
            ["pack_nearly_full.valid"] = valid ? "1" : "0",
            ["pack_nearly_full.occupied"] = n.ToString()
        }, t);
        Poll(3, 0); Poll(4, 10); Poll(8, 30); Poll(0, 32, false); Poll(0, 35); Poll(8, 36);
        if (e.Trips != 0) return false;
        Poll(3, 40); Poll(3, 41);
        if (e.Trips != 1 || e.Slots != 5 || e.Gathering != 20 || e.Transit != 10 || e.Effective != 600 || e.Active != 900) return false;
        Poll(5, 45); Poll(9, 55); Poll(1, 370); Poll(1, 371);
        return e.Trips == 1;
    }
}

// Optional local summaries only. No chat, window titles, images or item names.
internal sealed record SessionSummary(DateTimeOffset End, string Profile, int Seconds, double Xp, bool Estimated, long Coins, int Actions, int Drops, int Trips, int Slots)
{
    static readonly string Folder = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "ClientAnalyzer", "sessions");
    public void Save(string? folder = null)
    {
        folder ??= Folder;
        Directory.CreateDirectory(folder);
        File.WriteAllText(Path.Combine(folder, $"{End.UtcTicks}-{Guid.NewGuid():N}.json"), JsonSerializer.Serialize(this));
    }
    public static IEnumerable<SessionSummary> Recent(string profile, string? folder = null)
    {
        folder ??= Folder;
        if (!Directory.Exists(folder)) yield break;
        foreach (var file in Directory.EnumerateFiles(folder, "*.json").OrderDescending())
        {
            SessionSummary? row;
            try { row = JsonSerializer.Deserialize<SessionSummary>(File.ReadAllText(file)); }
            catch (Exception ex) when (ex is IOException or JsonException or UnauthorizedAccessException) { continue; }
            if (row?.Profile == profile && row.Seconds > 0) yield return row;
        }
    }
}
