using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Text.RegularExpressions;

namespace ClientAnalyzer;

// Only fresh OCR lines drive totals. State and alert records can describe the
// same event, so counting those again would inflate hourly estimates.
internal sealed class Session(string profile, double xpPerAction)
{
    public readonly Dictionary<string, string> State = new();
    public readonly Dictionary<string, long> Loot = new(StringComparer.OrdinalIgnoreCase);
    public readonly List<(double Time, string Kind, string Text)> Feed = new();
    public readonly List<(double Time, double Xp, long Coins, int Actions, int Drops)> History = new();
    public int Actions, Drops, Kills, Alerts, Deaths, Stuns;
    public long Coins;
    public double SeenXp, LastAction = -1;
    public bool Estimated => SeenXp == 0 && xpPerAction > 0 && Actions > 0;
    public double Xp => SeenXp > 0 ? SeenXp : Actions * xpPerAction;
    public static double Rate(double value, double seconds) => seconds >= 10 ? value * 3600 / seconds : 0;
    static Match Match(string text, string pattern) => Regex.Match(text, pattern, RegexOptions.IgnoreCase | RegexOptions.CultureInvariant, TimeSpan.FromMilliseconds(150));
    static long Number(string s) => long.TryParse(s.Replace(",", ""), out var n) && n is > 0 and <= 1000000000000 ? n : 0;
    public void Add(double time, string kind, string text)
    {
        Feed.Insert(0, (time, kind, text));
        if (Feed.Count > 250) Feed.RemoveAt(250);
    }
    public static bool Important(string rule, string urgency) => urgency == "critical" ||
        Match(rule, @"low_health|low_prayer|prayer_out|died|rare_drop|fire_spirit|level_up|out_of_supplies|food_gone|_stopped|stalled|_full|boss_defeated|nest|impling|caught_by_ice").Success;
    public void Line(string raw, double now)
    {
        string s = Regex.Replace(raw.Trim(), @"^\[?\d{1,2}:\d\d:\d\d\]?\s*", "");
        if (s.Length == 0 || s.Length > 1024) return;
        string kind = "Chat";
        var xp = Match(s, @"^(?:you (?:gain|earned?|receive)\s+|\+)([\d,]+(?:\.\d+)?)\s+(?:[a-z]+\s+)?(?:xp|experience)\b");
        if (xp.Success && double.TryParse(xp.Groups[1].Value, NumberStyles.Number, CultureInfo.InvariantCulture, out var value) && value is > 0 and < 1e9)
        { SeenXp += value; kind = "XP"; }
        var coins = Match(s, @"^([\d,]+) coins? (?:have|has) been added to your money pouch");
        if (coins.Success) { Coins += Number(coins.Groups[1].Value); kind = "Coins"; }
        bool killed = Match(s, @"^you (?:have killed|defeated|killed)\b").Success;
        if (killed) { Kills++; kind = "Kill"; }
        if (Match(s, @"^you(?:'ve| have| are|'re) been stunned|^you(?: are|'re) stunned").Success) { Stuns++; kind = "Stun"; }
        if (Match(s, @"^(?:oh dear, )?you (?:are dead|have died|died)").Success) { Deaths++; kind = "Death"; }
        bool action = profile switch
        {
            "thieving" => Match(s, @"^you pick the target'?s pocket").Success,
            "fishing" => Match(s, @"^you catch (?:a|an|some)\b").Success,
            "woodcutting" => Match(s, @"^you get some .*logs?\b").Success,
            "firemaking" => Match(s, @"^you add a log to the fire|^the fire catches and the logs begin to burn").Success,
            _ => killed
        };
        if (action) { Actions++; LastAction = now; if (!killed) kind = "Action"; }
        var drop = Match(s, @"^(?:you receive[:;]|you received a drop:|loot:)\s*(?:(\d[\d,]*)\s*[x×]?\s+)?(.+?)\.?$");
        if (drop.Success && !xp.Success)
        {
            var item = drop.Groups[2].Value.Trim();
            var count = drop.Groups[1].Success ? Number(drop.Groups[1].Value) : 1;
            if (count > 0 && item.Length > 0) { Loot[item] = Loot.GetValueOrDefault(item) + count; Drops++; kind = "Drop"; }
        }
        Add(now, kind, s);
    }
    public void Sample(double now)
    {
        if (History.Count > 0 && now - History[^1].Time < 1) return;
        History.Add((now, Xp, Coins, Actions, Drops));
        if (History.Count > 3601) History.RemoveRange(0, 60);
    }
    public double[] Trend(int metric, double now)
    {
        // Sample cumulative totals at equal wall-clock intervals, not per OCR line.
        double start = Math.Max(0, now - 900);
        var result = new double[61]; int j = 0;
        for (int i = 0; i < result.Length; i++)
        {
            double t = start + (now - start) * i / 60;
            while (j < History.Count && History[j].Time <= t) j++;
            if (j == 0) continue;
            var v = History[j - 1];
            result[i] = metric switch { 0 => v.Xp, 1 => v.Coins, 2 => v.Actions, _ => v.Drops };
        }
        return result;
    }
}
