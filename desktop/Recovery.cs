using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;

namespace ClientAnalyzer;

public sealed partial class GameLogin
{
    // During recovery, a number in the game HUD is not sufficient lobby evidence.
    internal static bool LobbyVisible(IReadOnlyList<OcrWord> words)
    {
        var labels = words.Select(o => Clean(o.Text)).ToHashSet();
        return labels.Contains("playnow") || (labels.Contains("play") && labels.Contains("now")) ||
            (labels.Contains("welcome") && labels.Contains("back"));
    }

    internal static bool TestRecovery()
    {
        OcrWord[] hud = [new("21", 880, 400, 18, 12), new("Pickpocket", 880, 500, 60, 12)];
        if (LobbyVisible(hud) || FindLogin(hud) != null) return false;
        if (!LobbyVisible([.. hud, new("PLAY", 700, 300, 50, 20), new("NOW", 760, 300, 45, 20)])) return false;
        return FindLogin([new("Login", 800, 500, 75, 20)]) != null;
    }
}

public partial class Dashboard
{
    CancellationTokenSource? recovery;
    async void Recover(int id, ClientScreen screen = ClientScreen.Unknown)
    {
        if (recovery != null || smokeTest || replay != null || worker == null || closing || AutoRecover.IsChecked != true) return;
        using var run = new CancellationTokenSource();
        recovery = run;
        guardSearch?.Cancel(); gap.Disarm();
        bool joined = false;
        bool Current() => recovery == run && !run.IsCancellationRequested && id == generation && worker != null && !closing && !net.Down;
        void Report(string text)
        {
            if (!Current()) return;
            TraceRun("RECOVERY " + text);
            Subtitle.Text = "Recovery: " + text;
            data.Add(elapsed, "System", Subtitle.Text);
        }
        try
        {
            if (screen == ClientScreen.Unknown)
            {
                Report("Waiting for a stable connection");
                await Task.Delay(5000, run.Token);
            }
            else Report(screen switch
            {
                ClientScreen.Closed => "Client closed. Restarting through Steam.",
                ClientScreen.Lobby => "Lobby detected. Returning to World 21.",
                _ => "Login screen detected. Signing back in."
            });
            if (!Current() || !await ConnectionWatch.Reachable() || !Current()) return;
            var reader = new GameLogin(new Progress<string>(Report), run.Token);
            joined = await reader.Run(recovering: true);
            if (!Current()) return;
            if (!joined)
            {
                Report("Re-entry not confirmed. Check RuneScape; session totals retained.");
                if (Notify.IsChecked == true) Toast("Check RuneScape", Subtitle.Text);
                return;
            }
            Report("World 21 login completed; continuing this session.");
            idle.Tick(elapsed, IdleLimit.SelectedIndex * 5, true);
            if (Profile == "thieving") FindGuard(id, refresh: true);
        }
        catch (OperationCanceledException) { }
        catch (Exception ex) { Report(ex.Message); }
        finally
        {
            if (recovery == run)
            {
                clientWatch.Cooldown(elapsed, joined);
                recovery = null;
            }
        }
    }
}
