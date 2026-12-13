using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;

namespace ClientAnalyzer;

public partial class Dashboard
{
    Efficiency efficiency = new();
    SessionSummary[] recentSessions = [];
    readonly Dictionary<string, string> health = new();
    bool smokeTest;

    void LoadHistory()
    {
        recentSessions = [];
        if (smokeTest || SaveHistory.IsChecked != true) return;
        try { recentSessions = SessionSummary.Recent(Profile).Take(8).ToArray(); }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException) { Warn(ex.Message); }
    }
    void SaveSession()
    {
        if (smokeTest || !firstFrame || preview || replay != null || elapsed < 10 || SaveHistory.IsChecked != true) return;
        try
        {
            new SessionSummary(DateTimeOffset.Now, Profile, (int)elapsed, data.Xp, data.Estimated,
                data.Coins, data.Actions, data.Drops, efficiency.Trips, efficiency.Slots).Save();
            LoadHistory();
        }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException) { Warn("Session summary not saved: " + ex.Message); }
    }
    void ObservePoll()
    {
        efficiency.Observe(data.State, elapsed);
        foreach (var name in health.Keys.Where(k => !data.State.ContainsKey(k)).ToArray())
        {
            data.Add(elapsed, "Capture", name[7..] + " is updating again"); health.Remove(name);
        }
        foreach (var (key, value) in data.State.Where(kv => kv.Key.StartsWith("health.")))
        {
            if (health.GetValueOrDefault(key) == value) continue;
            health[key] = value;
            string msg = $"{key[7..]}: {value.ToLowerInvariant()} frames. Check window visibility and panel position.";
            data.Add(elapsed, "Capture", msg);
            if (value == "Blank" && replay == null && Notify.IsChecked == true && (!IsVisible || ForegroundAlerts.IsChecked == true)) Toast("Check screen capture", msg);
        }
        if (worker != null) Status.Text = health.Count > 0 ? "●   Check capture" : replay == null ? "●   Monitoring" : "●   Replay";
    }
    string Reading(string key) => data.State.TryGetValue(key, out string? raw) && long.TryParse(raw, out long n) ? n.ToString("N0") : "—";
    void EfficiencyPage()
    {
        void Section(string title, string note)
        {
            var name = Text(title, White, 18); name.FontWeight = FontWeights.SemiBold;
            name.Margin = new Thickness(0, Rows.Children.Count == 0 ? 0 : 20, 0, 3); Rows.Children.Add(name);
            var help = Text(note, Muted, 13); help.TextWrapping = TextWrapping.Wrap; help.Margin = new Thickness(0, 0, 0, 12); Rows.Children.Add(help);
        }
        void Tiles(params (string label, string value)[] cells)
        {
            var grid = new UniformGrid { Columns = 3, Margin = new Thickness(-5, 0, -5, 0) };
            for (int i = 0; i < cells.Length; i++)
            {
                var group = new StackPanel(); group.Children.Add(Text(cells[i].label, Muted, 13));
                var number = Text(cells[i].value, Colors[i % 3], 23); number.FontWeight = FontWeights.SemiBold;
                group.Children.Add(number); grid.Children.Add(new Border { Background = B("#192637"), CornerRadius = new CornerRadius(10), Margin = new Thickness(5), Padding = new Thickness(14, 10, 14, 10), Child = group });
            }
            Rows.Children.Add(grid);
        }
        var e = efficiency;
        Section("RuneMetrics  ·  " + data.State.GetValueOrDefault("panel.status", "Not detected"),
            "First visible XP row and the game's own session totals. These are separate from Overview and your dashboard goal.");
        Tiles(("Panel XP", Reading("panel.xp")), ("Panel XP / hour", Reading("panel.xp_hour")), ("Time to level", data.State.GetValueOrDefault("panel.eta", "—")),
              ("Panel gain", Reading("panel.gain")), ("Panel drops", Reading("panel.drops")), ("Panel GP / hour", Reading("panel.gp_hour")));
        Section("Backpack efficiency", "Estimated from occupied slots, not stack quantities. Confirmed decreases of three or more slots suggest banking.");
        var eta = data.State.GetValueOrDefault("pack_nearly_full.seconds_until_full");
        Tiles(("Free slots", Reading("pack_nearly_full.free")), ("Slots / minute", data.State.GetValueOrDefault("pack_nearly_full.slots_per_minute", "—")),
            ("Time until full", int.TryParse(eta, out var seconds) ? Time(seconds) : "—"),
            ("Active slots / hour", Num(e.Active)), ("Including transit / hour", Num(e.Effective)), ("Transit share", e.Trips > 0 ? $"{e.LostPercent:N1}%" : "—"));
        Pair(Rows, "Completed cycles", e.Trips.ToString());
        if (e.Trips > 0)
        {
            Pair(Rows, "Average gathering time", Time(e.Gathering / e.Trips));
            Pair(Rows, "Average last gain to bank", Time(e.Transit / e.Trips));
            Pair(Rows, "Suggested warning lead", $"{Math.Max(5, Math.Round(e.Transit / e.Trips))} s", Mint);
        }
        Section("Session history", SaveHistory.IsChecked == true ? "Last eight live sessions for this profile · XP, coins, drops and trips" : "Enable local session summaries in Settings to compare runs.");
        foreach (var run in recentSessions) Pair(Rows, $"{run.End.LocalDateTime:g}   ·   {Time(run.Seconds)}", $"{(run.Estimated ? "~" : "")}{run.Xp:N0} XP    {run.Coins:N0} coins    {run.Drops} drops    {run.Trips} trips");
    }
}
