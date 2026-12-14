using System;
using System.Linq;
using System.Net.NetworkInformation;
using System.Threading.Tasks;

namespace ClientAnalyzer;

// Internet watch for online games. When the connection drops (for example a
// Starlink satellite handover or obstruction) the game client keeps drawing but
// the world freezes: NPCs stop, fights and pickpocketing stop, and the server
// may log the player out. This sends one small ping per second to two public
// resolvers and to the local router/dish, so it can say which link failed.
internal sealed class ConnectionWatch
{
    public enum Change { None, Lost, Restored }

    // Pings to both public targets must fail for this long (and at least
    // FailedRounds probes in a row) before the connection counts as lost.
    // A single dropped ping is normal on Starlink and does not alert.
    public double LostAfter = 3;
    public int FailedRounds = 3;

    double firstFail = -1;
    int failed;
    public bool Down { get; private set; }
    public double DownSince { get; private set; }
    public double LastOutage { get; private set; }
    public int Outages { get; private set; }

    public Change Observe(bool online, double now)
    {
        if (online)
        {
            failed = 0; firstFail = -1;
            if (!Down) return Change.None;
            Down = false; LastOutage = now - DownSince; return Change.Restored;
        }
        if (failed++ == 0) firstFail = now;
        if (Down || failed < FailedRounds || now - firstFail < LostAfter) return Change.None;
        Down = true; DownSince = firstFail; Outages++; return Change.Lost;
    }

    // ---- probing ----
    static readonly string[] Public = ["1.1.1.1", "8.8.8.8"];
    public const string StarlinkDish = "192.168.100.1";
    public long? LatencyMs { get; private set; }
    public double DownloadBytesPerSecond { get; private set; }
    long lastBytes = -1; DateTime lastBytesAt;

    static async Task<long?> Ping(string host, int timeoutMs = 900)
    {
        try
        {
            using var p = new Ping();
            var r = await p.SendPingAsync(host, timeoutMs);
            return r.Status == IPStatus.Success ? r.RoundtripTime : null;
        }
        catch (PingException) { return null; }
        catch (InvalidOperationException) { return null; }
    }

    internal static async Task<bool> Reachable() => (await Task.WhenAll(Public.Select(h => Ping(h)))).Any(r => r.HasValue);

    public async Task<bool> ProbeInternet()
    {
        var results = await Task.WhenAll(Public.Select(h => Ping(h)));
        LatencyMs = results.Where(r => r != null).Min();
        SampleTraffic();
        return LatencyMs != null;
    }

    // Which local link still answers: used to word the "connection lost" alert.
    public static async Task<string> Diagnose()
    {
        string? router = DefaultGateway();
        var routerOk = router != null && await Ping(router, 700) != null;
        var dishOk = await Ping(StarlinkDish, 700) != null;
        if (!routerOk && !dishOk) return "Your PC can't reach the router - check the cable or Wi-Fi.";
        if (dishOk) return "The router and Starlink dish answer, so the satellite link is down.";
        return "The router answers but the Starlink dish doesn't - check the dish cable and power.";
    }

    static NetworkInterface? Uplink() => NetworkInterface.GetAllNetworkInterfaces().FirstOrDefault(n =>
        n.OperationalStatus == OperationalStatus.Up && n.NetworkInterfaceType != NetworkInterfaceType.Loopback &&
        n.GetIPProperties().GatewayAddresses.Any(g => g.Address.AddressFamily == System.Net.Sockets.AddressFamily.InterNetwork && !g.Address.Equals(System.Net.IPAddress.Any)));

    static string? DefaultGateway() => Uplink()?.GetIPProperties().GatewayAddresses
        .FirstOrDefault(g => g.Address.AddressFamily == System.Net.Sockets.AddressFamily.InterNetwork)?.Address.ToString();

    // Bytes received per second on the adapter that carries the default route.
    // Shown on Live signals; local network chatter keeps it above zero even
    // during an outage, so the pings decide whether the internet is down.
    void SampleTraffic()
    {
        try
        {
            var nic = Uplink(); if (nic == null) { DownloadBytesPerSecond = 0; lastBytes = -1; return; }
            long bytes = nic.GetIPStatistics().BytesReceived; var now = DateTime.UtcNow;
            if (lastBytes >= 0 && bytes >= lastBytes) DownloadBytesPerSecond = (bytes - lastBytes) / Math.Max(0.2, (now - lastBytesAt).TotalSeconds);
            lastBytes = bytes; lastBytesAt = now;
        }
        catch (NetworkInformationException) { }
    }

    public static bool Test()
    {
        var w = new ConnectionWatch();
        // One lost ping, then fine: no alert.
        if (w.Observe(false, 0) != Change.None || w.Observe(true, 1) != Change.None || w.Down) return false;
        // Three failures over 2 s: still not long enough.
        if (w.Observe(false, 10) != Change.None || w.Observe(false, 11) != Change.None || w.Observe(false, 12) != Change.None) return false;
        if (w.Observe(false, 13) != Change.Lost || !w.Down || w.DownSince != 10 || w.Outages != 1) return false;
        if (w.Observe(false, 14) != Change.None) return false;
        if (w.Observe(true, 22) != Change.Restored || w.Down || w.LastOutage != 12) return false;
        return w.Observe(true, 23) == Change.None;
    }
}
