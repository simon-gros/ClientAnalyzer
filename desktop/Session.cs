using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Text.RegularExpressions;

namespace ClientAnalyzer;

// Keep chat and measured panel totals separate: the same pick can appear in both.
internal sealed class Session(string profile, double xpPerAction)
{
    public readonly Dictionary<string, string> State = new();
    public readonly Dictionary<string, long> Loot = new(StringComparer.OrdinalIgnoreCase);
    public readonly List<(double Time, string Kind, string Text)> Feed = new();
    public readonly List<(double Time, double Xp, long Coins, int Actions, int Drops)> History = new();
    public int ChatActions, Drops, Kills, Alerts, Deaths, Stuns;
    public int Actions => measuredPicks ?? ChatActions;
    int? measuredPicks;
    long? baseline, measuredXp;
    public bool Measured => measuredXp.HasValue;
    public bool PicksFromXp => measuredPicks.HasValue;
    public void ObserveMetrics(long xp, bool startedHere)
    {
        if (profile != "thieving" || xp < 0) return;
        baseline ??= startedHere ? 0 : xp;
        long delta = xp - baseline.Value;
        if (delta < 0 || delta <= (measuredXp ?? 0)) return;
        measuredXp = delta;
        // 218.4 base XP is displayed in alternating whole-number increments.
        // Don't infer picks when bonuses or other skills break that relationship.
        if (xpPerAction <= 0) return;
        int count = (int)Math.Round(delta / xpPerAction);
        measuredPicks = count > 0 && Math.Abs(delta - count * xpPerAction) < 1 ? count : null;
    }
    readonly Queue<string> recent = new();
    bool Repeated(string raw, string kind)
    {
        if (profile != "thieving") return false;
        var stamp = Stamp.Match(raw.Trim());
        if (!stamp.Success) return false;
        string key = kind + Regex.Replace(stamp.Groups[1].Value, @"\D", "").PadLeft(6, '0');
        if (recent.Contains(key)) return true;
        recent.Enqueue(key);
        if (recent.Count > 96) recent.Dequeue();
        return false;
    }
    public long Coins;
    public double SeenXp, LastAction = -1;
    public bool Estimated => !Measured && SeenXp == 0 && xpPerAction > 0 && Actions > 0;
    public double Xp => measuredXp ?? (SeenXp > 0 ? SeenXp : Actions * xpPerAction);
    public static double Rate(double value, double seconds) => seconds >= 10 ? value * 3600 / seconds : 0;
    static Match Match(string text, string pattern) => Regex.Match(text, pattern, RegexOptions.IgnoreCase | RegexOptions.CultureInvariant, TimeSpan.FromMilliseconds(150));
    static long Number(string s) => long.TryParse(s.Replace(",", ""), out var n) && n is > 0 and <= 1000000000000 ? n : 0;
    public void Add(double time, string kind, string text)
    {
        Feed.Insert(0, (time, kind, text));
        if (Feed.Count > 250) Feed.RemoveAt(250);
    }
    public static bool Important(string rule, string urgency) => urgency == "critical" ||
        Match(rule, @"low_health|eat_now|special_ready|food_low|low_prayer|prayer_out|died|rare_drop|fire_spirit|level_up|out_of_supplies|food_gone|_stopped|stalled|_full|boss_defeated|nest|impling|caught_by_ice").Success;
    // ChatReader already deduplicates polls. Mirror its timestamp split: a 1
    // touching the seconds can be an OCR ']', but keep a separated amount intact.
    static readonly Regex Stamp = new(@"^[\[(|]?\s*((?:[01]?\d|2[0-3])\s*[:.]\s*[0-5]\d\s*[:.]\s*[0-5]\d)(?:1|\s*[\])|])?\s*");

    // Return progress for the Thieving watch, not necessarily another action.
    public bool Line(string raw, double now)
    {
        string s = Stamp.Replace(raw.Trim(), "", 1);
        if (s.Length == 0 || s.Length > 1024) return false;
        double previousXp = SeenXp;
        string kind = "Chat";
        var xp = Match(s, @"^(?:you (?:gain|earned?|receive)\s+|\+)([\d,]+(?:\.\d+)?)\s+(?:[a-z]+\s+)?(?:xp|experience)\b");
        if (xp.Success && double.TryParse(xp.Groups[1].Value, NumberStyles.Number, CultureInfo.InvariantCulture, out var value) && value is > 0 and < 1e9)
        { SeenXp += value; kind = "XP"; }
        var coins = Match(s, @"^([\d,]+) coins? (?:have|has) been added to your money pouch");
        long gain = coins.Success ? Number(coins.Groups[1].Value) : 0;
        if (gain > 0 && Repeated(raw, "coin:" + gain + ":")) return false;
        if (gain > 0) { Coins += gain; kind = "Coins"; }
        bool killed = Match(s, @"^you (?:have killed|defeated|killed)\b").Success;
        if (killed) { Kills++; kind = "Kill"; }
        if (Match(s, @"^you(?:(?:['\u2019]?ve| have) been| are|['\u2019]re) stunned\b").Success) { if (Repeated(raw, "stun")) return false; Stuns++; kind = "Stun"; }
        if (Match(s, @"^(?:oh dear, )?you (?:are dead|have died|died)").Success) { Deaths++; kind = "Death"; }
        bool action = profile switch
        {
            "thieving" => Match(s, @"^you pick the target'?s pocket\b").Success,
            "fishing" => Match(s, @"^you catch (?:a|an|some)\b").Success,
            "woodcutting" => Match(s, @"^you get some .*logs?\b").Success,
            "firemaking" => Match(s, @"^you add a log to the fire|^the fire catches and the logs begin to burn").Success,
            _ => killed
        };
        if (action && Repeated(raw, "pick")) return false;
        if (action) { ChatActions++; LastAction = now; if (!killed) kind = "Action"; }
        var drop = Match(s, @"^(?:you receive[:;]|you received a drop:|loot:)\s*(?:(\d[\d,]*)\s*[x×]?\s+)?(.+?)\.?$");
        if (drop.Success && !xp.Success)
        {
            var item = drop.Groups[2].Value.Trim();
            var count = drop.Groups[1].Success ? Number(drop.Groups[1].Value) : 1;
            if (count > 0 && item.Length > 0) { Loot[item] = Loot.GetValueOrDefault(item) + count; Drops++; kind = "Drop"; }
        }
        Add(now, kind, s);
        return profile == "thieving" && (action || gain > 0 ||
            (SeenXp > previousXp && s.Contains("Thieving", StringComparison.OrdinalIgnoreCase)));
    }
    public void Sample(double now)
    {
        if (History.Count > 0 && now - History[^1].Time < 1) return;
        History.Add((now, measuredXp ?? SeenXp, Coins, Actions, Drops));
        if (History.Count > 3601) History.RemoveRange(0, 60);
    }
    public double[] Trend(int metric, double now)
    {
        // Each point measures gains in (t - 60, t], using elapsed time during warm-up.
        double start = Math.Max(0, now - 900);
        var result = new double[61];
        int left = 0, right = 0;
        for (int i = 0; i < result.Length; i++)
        {
            double t = i == 60 ? now : start + (now - start) * i / 60;
            while (right < History.Count && History[right].Time <= t) right++;
            while (left < right && History[left].Time <= t - 60) left++;
            if (right == 0) continue;
            var end = History[right - 1];
            var before = left == 0 ? default : History[left - 1];
            // Never subtract an estimated XP total from a later measured one.
            double gain = metric switch
            {
                0 => end.Xp > 0 ? end.Xp - before.Xp : (end.Actions - before.Actions) * xpPerAction,
                1 => end.Coins - before.Coins,
                2 => end.Actions - before.Actions,
                _ => end.Drops - before.Drops
            };
            result[i] = Rate(gain, Math.Min(60, t));
        }
        return result;
    }

    internal static bool TestThieving()
    {
        var s = new Session("thieving", 100);
        if (!s.Line("[01 :44:10] You pick the target's pocket.", 1) ||
            !s.Line("[01 :44:081455 coins have been added to your money pouch.", 2)) return false;
        if (s.Line("[01:44:10] You pick the target's pocket", 2.5) || s.Line("[01:44:08] 455 coins have been added to your money pouch.", 2.6)) return false;
        var run = new Session("thieving", 218.4);
        run.ObserveMetrics(218, true);
        run.ObserveMetrics(218, true);
        run.ObserveMetrics(68359, true);
        if (run.Actions != 313 || run.Xp != 68359 || run.Estimated) return false;
        run.ObserveMetrics(68577, true);
        run.ObserveMetrics(218, true);
        if (run.Actions != 314 || run.Xp != 68577) return false;
        var existing = new Session("thieving", 218.4);
        existing.ObserveMetrics(5023, false); existing.ObserveMetrics(5242, false);
        if (existing.Actions != 1 || existing.Xp != 219) return false;
        if (s.Actions != 1 || s.LastAction != 1 || s.Xp != 100 || s.Coins != 455) return false;
        if (s.Line("[01 :44:11] Alice: You pick the target's pocket.", 3) ||
            s.Line("[01 :44:121Bob: 455 coins have been added to your money pouch.", 4)) return false;
        return s.Line("[01:44:13] 1,455 coins have been added to your money pouch.", 5) &&
            s.Coins == 1910 && s.Actions == 1 && s.Xp == 100;
    }

    internal static bool TestTrend()
    {
        var s = new Session("fishing", 100);
        s.Sample(0);
        s.ChatActions = 3; s.Coins = 90; s.Drops = 2; s.Sample(15);
        if (s.Trend(0, 30)[^1] != 36000 || s.Trend(1, 60)[^1] != 5400 ||
            s.Trend(2, 60)[^1] != 180 || s.Trend(3, 60)[^1] != 120) return false;
        s.SeenXp = 20; s.ChatActions++; s.Sample(70);
        if (s.Trend(0, 75)[^1] != 1200 || s.Trend(2, 75)[^1] != 60) return false;
        return Enumerable.Range(0, 4).All(m => s.Trend(m, 130)[^1] == 0);
    }
}
