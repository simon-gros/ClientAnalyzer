using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Text;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Shapes;
using System.Windows.Threading;
using Microsoft.Toolkit.Uwp.Notifications;
using Forms = System.Windows.Forms;
using Path = System.IO.Path;

namespace ClientAnalyzer;

public partial class Dashboard : Window
{
    const string Mint = "#65E7C3", Muted = "#99ACC3", White = "#F2F6FB", Blue = "#86B7FF", Gold = "#FFCA7A", Lilac = "#C2A4FF";
    static readonly string[] Colors = [Mint, Gold, Blue, Lilac];
    static readonly string[] Pages = ["Overview", "Loot ledger", "Live signals", "Event log", "Efficiency", "Settings"];
    static readonly string[] Icons = ["\uE80F", "\uE7B8", "\uE9D9", "\uE81C", "\uE9D2", "\uE713"];
    static readonly string Root = AppContext.BaseDirectory;
    readonly string[] files = Directory.GetFiles(Path.Combine(Root, "profiles", "runescape3"), "*.json", SearchOption.AllDirectories).Where(p => Path.GetFileName(p) != "base.json").OrderBy(p => p).ToArray();
    readonly Forms.NotifyIcon tray = new();
    readonly DispatcherTimer timer = new() { Interval = TimeSpan.FromSeconds(1) };
    readonly Stopwatch watch = new();
    readonly TextBlock[] numbers = new TextBlock[4], notes = new TextBlock[4];
    readonly Dictionary<string, DateTime> sent = new();
    Session data = new("", 0);
    Process? worker;
    string? replay;
    int page;
    double elapsed;
    bool preview, closing, firstFrame;
    int generation, packSignals;
    double goal;
    bool goalReached;
    ConnectionWatch net = new();
    bool probing, windowGone;
    // Pause alerts: notifications stop, the session keeps counting.
    bool muted;
    Forms.ToolStripMenuItem? muteItem;
    // Single instance: a second launch signals this event and exits, so two
    // dashboards can never send every alert twice (screen-watcher's singleton).
    const string InstanceName = @"Local\ClientAnalyzer.Desktop";
    static System.Threading.EventWaitHandle? showRequest;
    System.Threading.RegisteredWaitHandle? showWait;
    static readonly string Preferences = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "ClientAnalyzer", "preferences.json");
    void ChooseProfile()
    {
        XpInput.Clear(); Goal.Clear(); TargetHint.Text = "";
        using var json = System.Text.Json.JsonDocument.Parse(File.ReadAllText(files[Profiles.SelectedIndex]));
        if (json.RootElement.TryGetProperty("target", out var target) && target.TryGetProperty("xp_per_success", out var amount))
        {
            XpInput.Text = amount.GetDouble().ToString(CultureInfo.CurrentCulture);
            TargetHint.Text = $"Profile estimate: {target.GetProperty("name").GetString()}. Change or clear this if your target differs.";
        }
        Reset();
    }
    void LoadOptions()
    {
        try
        {
            if (!File.Exists(Preferences)) return;
            using var json = System.Text.Json.JsonDocument.Parse(File.ReadAllText(Preferences)); var prefs = json.RootElement;
            Notify.IsChecked = prefs.GetProperty("notifications").GetBoolean();
            ForegroundAlerts.IsChecked = prefs.GetProperty("foreground").GetBoolean();
            AllAlerts.IsChecked = prefs.GetProperty("all").GetBoolean();
            SaveHistory.IsChecked = prefs.TryGetProperty("history", out var save) && save.GetBoolean();
            NetAlerts.IsChecked = !prefs.TryGetProperty("connection", out var connection) || connection.GetBoolean();
            AutoRecover.IsChecked = !prefs.TryGetProperty("autoRecover", out var auto) || auto.GetBoolean();
            ResumeStun.IsChecked = !prefs.TryGetProperty("resumeStun", out var resume) || resume.GetBoolean();
            GuardRefresh.IsChecked = !prefs.TryGetProperty("guardRefresh", out var refresh) || refresh.GetBoolean();
            if (prefs.TryGetProperty("idleLimit", out var idleLimit)) IdleLimit.SelectedIndex = Math.Clamp(idleLimit.GetInt32(), 0, 3);
            Ocr.SelectedIndex = Math.Clamp(prefs.GetProperty("ocr").GetInt32(), 0, 2);
        }
        catch (Exception e) { Warn("Could not load preferences: " + e.Message); }
    }
    void SaveOptions()
    {
        try
        {
            Directory.CreateDirectory(Path.GetDirectoryName(Preferences)!);
            File.WriteAllText(Preferences, System.Text.Json.JsonSerializer.Serialize(new { resumeStun = ResumeStun.IsChecked == true, autoRecover = AutoRecover.IsChecked == true, guardRefresh = GuardRefresh.IsChecked == true, idleLimit = IdleLimit.SelectedIndex, history = SaveHistory.IsChecked == true, notifications = Notify.IsChecked == true, foreground = ForegroundAlerts.IsChecked == true, all = AllAlerts.IsChecked == true, connection = NetAlerts.IsChecked == true, ocr = Ocr.SelectedIndex }));
        }
        catch (IOException) { }
        catch (UnauthorizedAccessException) { }
    }
    string Profile => Path.GetFileNameWithoutExtension(files[Profiles.SelectedIndex]);
    static Brush B(string color) => (Brush)new BrushConverter().ConvertFromString(color)!;
    static TextBlock Text(string text, string color = White, double size = 14) => new() { Text = text, Foreground = B(color), FontSize = size, VerticalAlignment = VerticalAlignment.Center, TextTrimming = TextTrimming.CharacterEllipsis };
    static string Num(double n) => n == 0 ? "—" : n.ToString("N0");
    static string Time(double t) => $"{(int)t / 3600:00}:{(int)t / 60 % 60:00}:{(int)t % 60:00}";
    string Rate(double n) => Num(Session.Rate(n, elapsed));
    public Dashboard(bool testing = false)
    {
        smokeTest = testing;
        InitializeComponent();
        for (int i = 0; i < Pages.Length; i++)
        {
            var stack = new StackPanel { Orientation = Orientation.Horizontal };
            var glyph = Text(Icons[i], Muted, 16); glyph.FontFamily = new FontFamily("Segoe Fluent Icons, Segoe MDL2 Assets"); glyph.Width = 32;
            stack.Children.Add(glyph); stack.Children.Add(new TextBlock { Text = Pages[i], VerticalAlignment = VerticalAlignment.Center });
            var b = new Button { Style = (Style)Resources["Nav"], Content = stack, Tag = i };
            b.Click += (_, _) => Navigate((int)b.Tag); Menu.Children.Add(b);
        }
        string[] labels = ["XP / hour", "Coins / hour", "Actions / hour", "Drop events"];
        for (int i = 0; i < 4; i++)
        {
            var stack = new StackPanel(); var title = new DockPanel();
            var dot = new Ellipse { Width = 8, Height = 8, Fill = B(Colors[i]), Margin = new Thickness(0, 0, 9, 0) };
            title.Children.Add(dot); title.Children.Add(Text(labels[i], Muted, 13)); stack.Children.Add(title);
            numbers[i] = Text("—", White, 30); numbers[i].FontWeight = FontWeights.SemiBold; numbers[i].Margin = new Thickness(0, 5, 0, 3);
            stack.Children.Add(new Viewbox { Child = numbers[i], StretchDirection = StretchDirection.DownOnly, HorizontalAlignment = HorizontalAlignment.Left });
            notes[i] = Text("Waiting for data", Colors[i], 13); stack.Children.Add(notes[i]);
            Cards.Children.Add(new Border { Style = (Style)Resources["Panel"], Child = stack, Margin = new Thickness(6, 0, 6, 0), Padding = new Thickness(17, 15, 17, 15) });
        }
        foreach (var path in files) Profiles.Items.Add(CultureInfo.InvariantCulture.TextInfo.ToTitleCase(Path.GetFileNameWithoutExtension(path).Replace('-', ' ')));
        Profiles.SelectedIndex = Math.Max(0, Array.FindIndex(files, f => f.EndsWith("thieving.json")));
        Profiles.SelectionChanged += (_, _) => ChooseProfile();
        Metric.SelectionChanged += (_, _) => Draw(); Chart.SizeChanged += (_, _) => Draw();
        Start.Click += (_, _) => { if (worker == null) Begin(); else Stop(); };
        TrayButton.Click += (_, _) => WindowState = WindowState.Minimized;
        StateChanged += (_, _) => { if (WindowState == WindowState.Minimized) Hide(); };
        tray.Text = "Client Analyzer"; tray.Icon = System.Drawing.Icon.ExtractAssociatedIcon(Environment.ProcessPath!) ?? System.Drawing.SystemIcons.Application;
        var menu = new Forms.ContextMenuStrip();
        menu.Items.Add("Open dashboard", null, (_, _) => Restore());
        muteItem = new Forms.ToolStripMenuItem("Pause alerts", null, (_, _) => Mute(!muted));
        menu.Items.Add(muteItem);
        menu.Items.Add("Stop session", null, (_, _) => Stop());
        menu.Items.Add("Exit Client Analyzer", null, (_, _) => Close());
        tray.ContextMenuStrip = menu; tray.DoubleClick += (_, _) => Restore(); tray.BalloonTipClicked += (_, _) => Restore();
        Loaded += (_, _) => tray.Visible = true;
        if (showRequest != null) showWait = System.Threading.ThreadPool.RegisterWaitForSingleObject(showRequest, (_, _) => Dispatcher.BeginInvoke(Restore), null, -1, false);
        Closing += (_, _) => { closing = true; login?.Cancel(); showWait?.Unregister(null); if (!testing) SaveOptions(); timer.Stop(); Stop(); tray.Visible = false; tray.Dispose(); menu.Dispose(); };
        TestToast.Click += (_, _) => Toast("Client Analyzer", "Windows notifications are connected.", force: true);
        PauseAlerts.Click += (_, _) => Mute(!muted);
        AutoRecover.Unchecked += (_, _) => { recovery?.Cancel(); clientWatch = new(); };
        ResumeStun.Unchecked += (_, _) => { if (retryingStun) guardSearch?.Cancel(); };
        GuardRefresh.Unchecked += (_, _) => guardSearch?.Cancel();
        IdleLimit.SelectionChanged += (_, _) => guardSearch?.Cancel();
        Login.Click += (_, _) => LogIn();
        Demo.Click += (_, _) => Sample();
        Replay.Click += (_, _) => { var picker = new Microsoft.Win32.OpenFolderDialog(); if (picker.ShowDialog(this) == true) { replay = picker.FolderName; Source.Text = "Replay · " + replay; } };
        Live.Click += (_, _) => { replay = null; Source.Text = "Live window · read-only"; };
        timer.Tick += (_, _) => { RunTick(); if (worker != null) { if (replay == null) elapsed = watch.Elapsed.TotalSeconds; data.Sample(elapsed); ReadMetrics(); CheckClient(); CheckIdle(); CheckConnection(); CheckGap(); if (IsVisible) Refresh(); } };
        SaveHistory.Checked += (_, _) => LoadHistory(); SaveHistory.Unchecked += (_, _) => LoadHistory();
        Navigate(0); ChooseProfile(); if (!testing) LoadOptions(); timer.Start();
    }
    // Once a second during a live session: when pings to the internet stop
    // answering for 3 s the game world freezes, so warn; tell again when it is back.
    async void CheckConnection()
    {
        if (smokeTest || probing || replay != null || !firstFrame || (NetAlerts.IsChecked != true && AutoRecover.IsChecked != true && Profile != "thieving")) return;
        probing = true; int id = generation;
        try
        {
            bool online = await net.ProbeInternet();
            if (id != generation || worker == null) return;
            double now = watch.Elapsed.TotalSeconds;
            gap.OnlineAt = online ? now : double.NegativeInfinity;
            if (!online && checkingGap) guardSearch?.Cancel();
            switch (net.Observe(online, now))
            {
                case ConnectionWatch.Change.Lost:
                    gap.Disarm();
                    recovery?.Cancel(); recovery = null;
                    guardSearch?.Cancel();
                    string cause = await ConnectionWatch.Diagnose();
                    if (id != generation) return;
                    data.Add(elapsed, "Alert", "Internet connection lost · " + cause);
                    if (NetAlerts.IsChecked == true && Notify.IsChecked == true) Toast("Internet connection lost", $"No reply from the internet for {now - net.DownSince:N0}s - the game is frozen until it returns. {cause}", timeoutMs: 15000);
                    break;
                case ConnectionWatch.Change.Restored:
                    data.Add(elapsed, "Alert", $"Internet connection back after {net.LastOutage:N0} s");
                    if (NetAlerts.IsChecked == true && Notify.IsChecked == true) Toast("Internet connection back", $"Back after {net.LastOutage:N0}s.", silent: true, timeoutMs: 8000);
                    Recover(id);
                    break;
            }
        }
        catch (Exception ex) { data.Add(elapsed, "System", "Connection check failed: " + ex.Message); }
        finally { probing = false; }
    }
    // "Log in to RuneScape": Steam -> game -> maximize -> Login -> world.
    System.Threading.CancellationTokenSource? login;
    async void LogIn()
    {
        if (login != null) { login.Cancel(); return; }
        if (worker != null || guardSearch != null) return;
        Start.IsEnabled = Profiles.IsEnabled = Demo.IsEnabled = Replay.IsEnabled = Live.IsEnabled = false;
        login = new System.Threading.CancellationTokenSource();
        Login.Content = "Cancel login";
        var progress = new Progress<string>(s => { if (login == null) return; TraceRun("LOGIN " + s); Subtitle.Text = "Login: " + s; data.Add(elapsed, "System", "Login: " + s); if (IsVisible) Refresh(); });
        bool ok = false;
        try { ok = await new GameLogin(progress, login.Token).Run(); }
        finally
        {
            ok &= !login.IsCancellationRequested;
            login.Dispose(); login = null; Login.Content = "Log in to RuneScape";
            Start.IsEnabled = Profiles.IsEnabled = Demo.IsEnabled = Replay.IsEnabled = Live.IsEnabled = true;
        }
        if (closing) return;
        if (!ok) { Warn(Subtitle.Text); return; }
        StartLiveAfterLogin(Begin);
    }

    void StartLiveAfterLogin(Action start)
    {
        if (worker != null || closing) return;
        replay = null;
        Source.Text = "Live window";
        start();
    }

    System.Threading.CancellationTokenSource? guardSearch;
    bool retryingStun;
    async void FindGuard(int id, bool refresh = false, bool stun = false, bool stalled = false)
    {
        if ((AutoRecover.IsChecked == true && clientWatch.Pending) || net.Down || smokeTest || replay != null || Profile != "thieving" || worker == null || guardSearch != null) return;
        using var search = new System.Threading.CancellationTokenSource();
        guardSearch = search;
        retryingStun = stun;
        checkingGap = stalled;
        gap.Disarm();
        Subtitle.Text = "Looking for a Menaphos market guard. Move the mouse to interrupt.";
        string result;
        bool clicked = false;
        try
        {
            if (stun)
            {
                // Five game ticks for the stun plus one tick for latency.
                Subtitle.Text = "Stunned. Waiting 3.6 seconds before looking for the guard.";
                await System.Threading.Tasks.Task.Delay(3600, search.Token);
                if (id != generation || net.Down || windowGone || recovery != null || closing || ResumeStun.IsChecked != true) return;
                Subtitle.Text = "Checking for a Menaphos market guard after stun.";
            }
            if (metricsJob != null) { metricsJob.Cancel(); await System.Threading.Tasks.Task.Delay(250, search.Token); }
            result = await System.Threading.Tasks.Task.Run(() => GameLogin.StartThieving(search.Token, out clicked, stalled));
            if (!clicked && runFile != null && result.StartsWith("No confirmed") && !net.Down && recovery == null && !windowGone)
            {
                int turn = rotations++;
                if (await System.Threading.Tasks.Task.Run(() => GameLogin.TurnCamera(search.Token, turn)))
                {
                    TraceRun("CAMERA " + turn);
                    result = await System.Threading.Tasks.Task.Run(() => GameLogin.StartThieving(search.Token, out clicked, true));
                }
            }
        }
        catch (OperationCanceledException) { return; }
        catch (Exception ex) { result = "Guard search failed: " + ex.Message; }
        finally { if (guardSearch == search) { guardSearch = null; retryingStun = checkingGap = false; } }
        if (id != generation || closing || search.IsCancellationRequested) return;
        TraceRun("GUARD " + result);
        nextSearch = elapsed + 12;
        if (clicked)
        {
            if (!guardClicked) nextMetricsCheck = watch.Elapsed.TotalSeconds + 1;
            guardClicked = true;
            idle.Tick(elapsed, IdleLimit.SelectedIndex * 5, true);
            // A guard may move before the first successful pickpocket. A stall retry
            // never arms itself again: require fresh progress before another one.
            if (!stalled) gap.Arm(watch.Elapsed.TotalSeconds);
        }
        else if (refresh && Notify.IsChecked == true) Toast("Thieving needs attention", result, timeoutMs: 15000);
        Subtitle.Text = result;
        data.Add(elapsed, "System", result);
    }
    void Restore() { Show(); WindowState = WindowState.Normal; Refresh(); Activate(); }
    // A Windows toast; silent ones are visual only. Falls back to a tray balloon
    // (which always uses the system sound) if toasts are unavailable.
    void Mute(bool on)
    {
        if (muted == on) return;
        muted = on;
        if (muteItem != null) muteItem.Text = on ? "Resume alerts" : "Pause alerts";
        PauseAlerts.Content = on ? "Resume alerts" : "Pause alerts";
        tray.Text = on ? "Client Analyzer · alerts paused" : "Client Analyzer";
        data.Add(elapsed, "System", on ? "Alerts paused - the session keeps counting" : "Alerts resumed");
        Refresh();
    }
    void Toast(string title, string body, bool silent = false, int timeoutMs = 8000, bool force = false)
    {
        if (muted && !force) return;
        title = title.Length > 60 ? title[..60] : title;
        body = string.IsNullOrWhiteSpace(body) ? "Check the dashboard" : body[..Math.Min(body.Length, 245)];
        try
        {
            new ToastContentBuilder().AddText(title).AddText(body).AddAudio(new ToastAudio { Silent = silent })
                .Show(t => t.ExpirationTime = DateTimeOffset.Now.AddMilliseconds(Math.Max(timeoutMs, 4000)));
        }
        catch (Exception) { tray.ShowBalloonTip(Math.Max(timeoutMs, 4000), title, body, Forms.ToolTipIcon.Info); }
    }
    void Navigate(int index)
    {
        page = index; Heading.Text = Pages[index];
        foreach (Button b in Menu.Children) { bool active = (int)b.Tag == index; b.Background = B(active ? "#1A393A" : "Transparent"); b.Foreground = B(active ? Mint : Muted); }
        Home.Visibility = page == 0 ? Visibility.Visible : Visibility.Collapsed;
        Detail.Visibility = page is 1 or 2 or 3 or 4 ? Visibility.Visible : Visibility.Collapsed;
        Settings.Visibility = page == 5 ? Visibility.Visible : Visibility.Collapsed;
        Refresh();
    }
    void Warn(string message) { Message.Text = message; Message.ToolTip = message; Notice.Visibility = Visibility.Visible; }
    void Reset(double xp = 0)
    {
        startedMetrics = metricsMissing = false;
        observedXp = null; xpReadAt = double.NegativeInfinity;
        guardClicked = metricsChecked = false; lastProgress = nextSearch = 0; firstPick = null;
        clientWatch = new(); gap = new(); idle = new(); activity = new(); efficiency = new(); health.Clear(); net = new(); windowGone = false; LoadHistory();
        packSignals = 0; goalReached = false; goal = 0; data = new Session(Profile, xp); elapsed = 0; watch.Reset(); sent.Clear(); preview = false; firstFrame = false;
        Notice.Visibility = Visibility.Collapsed; Status.Text = "●   Ready"; Subtitle.Text = "Choose an activity and start a session. Rates appear after 10 seconds."; Refresh();
    }
    void Controls(bool enabled)
    {
        Login.IsEnabled = enabled;
        Profiles.IsEnabled = Goal.IsEnabled = XpInput.IsEnabled = Ocr.IsEnabled = Demo.IsEnabled = Live.IsEnabled = Replay.IsEnabled = enabled;
        Start.Content = enabled ? "Start session" : "Stop session";
    }
    async void Begin()
    {
        double xp = 0;
        if (!string.IsNullOrWhiteSpace(XpInput.Text) && (!double.TryParse(XpInput.Text, NumberStyles.AllowDecimalPoint, CultureInfo.CurrentCulture, out xp) || !double.IsFinite(xp) || xp <= 0 || xp > 1e9)) { Warn("Enter a positive XP amount in Settings, or leave it blank."); return; }
        double requested = 0;
        if (!string.IsNullOrWhiteSpace(Goal.Text) && (!double.TryParse(Goal.Text, NumberStyles.Number, CultureInfo.CurrentCulture, out requested) || !double.IsFinite(requested) || requested <= 0)) { Warn("Enter a positive session goal in Settings."); return; }
        Reset(xp); goal = requested; Navigate(0); Controls(false); int id = ++generation;
        var psi = new ProcessStartInfo(Path.Combine(Root, "ClientCapture.exe")) { UseShellExecute = false, CreateNoWindow = true, RedirectStandardOutput = true, RedirectStandardError = true, StandardOutputEncoding = Encoding.UTF8, StandardErrorEncoding = Encoding.UTF8, WorkingDirectory = Root };
        foreach (var arg in new[] { "analyze", "--output", "desktop", "--profile", files[Profiles.SelectedIndex], "--ocr", Ocr.SelectedIndex == 0 ? "winocr" : "ppocr-medium", "--device", Ocr.SelectedIndex == 2 ? "cpu" : "gpu" }) psi.ArgumentList.Add(arg);
        if (replay != null) { psi.ArgumentList.Add("--backend"); psi.ArgumentList.Add("replay:" + replay); }
        using var p = new Process { StartInfo = psi };
        Status.Text = "●   Connecting"; Subtitle.Text = "Loading profile and looking for frames…";
        try
        {
            p.Start(); worker = p;
            async System.Threading.Tasks.Task Read(StreamReader reader, bool errors)
            {
                int batch = 0;
                while (await reader.ReadLineAsync() is string line)
                {
                    if (id != generation) break;
                    if (errors) { data.Add(elapsed, "System", line); Warn(line); }
                    else Record(line);
                    if (++batch % 64 == 0) await System.Windows.Threading.Dispatcher.Yield(DispatcherPriority.Background);
                }
            }
            await System.Threading.Tasks.Task.WhenAll(Read(p.StandardOutput, false), Read(p.StandardError, true), p.WaitForExitAsync());
            if (id == generation && p.ExitCode != 0 && Notice.Visibility != Visibility.Visible) Warn($"Capture stopped with code {p.ExitCode}. Check the profile and window.");
        }
        catch (Exception ex) { if (id == generation) Warn(ex.Message); }
        finally
        {
            if (id == generation)
            {
                if (replay == null && !IsVisible && Notify.IsChecked == true) Toast("Monitoring stopped", "Open Client Analyzer to check the capture window.");
                if (worker == null) { Controls(true); Status.Text = "●   Stopped"; } else Stop();
            }
        }
    }
    void Stop()
    {
        if (worker == null) return;
        recovery?.Cancel(); recovery = null;
        guardSearch?.Cancel(); guardSearch = null; retryingStun = checkingGap = false;
        metricsJob?.Cancel(); metricsJob = null;
        generation++; var p = worker; worker = null; watch.Stop();
        try { if (!p.HasExited) { p.Kill(true); p.WaitForExit(2000); } } catch (InvalidOperationException) { } catch (System.ComponentModel.Win32Exception e) { Warn(e.Message); }
        SaveSession();
        if (closing) return;
        Controls(true); Status.Text = "●   Stopped"; Subtitle.Text = "Session ended · Starting a new session clears these totals."; data.Sample(elapsed); Refresh();
    }
    void CheckXpGoal()
    {
        if (!goalReached && goal > 0 && data.Xp >= goal)
        {
            goalReached = true; data.Add(elapsed, "Goal", "Session XP goal reached");
            if (replay == null && Notify.IsChecked == true && (!IsVisible || ForegroundAlerts.IsChecked == true)) Toast("XP goal reached", $"{Num(data.Xp)} XP" + (data.Estimated ? " (estimated)" : ""));
        }
    }
    void Record(string line)
    {
        var f = line.Split('\t'); if (f.Length < 2) return;
        if (f[0] == "poll")
        {
            bool firstPoll = !firstFrame;
            if (firstPoll) { firstFrame = true; watch.Start(); Status.Text = replay == null ? "●   Monitoring" : "●   Replay"; Subtitle.Text = (replay == null ? "Live window" : "Replay") + (XpInput.Text.Length > 0 ? $" · {XpInput.Text} XP/action estimate unless gains are observed" : " · Read-only capture"); }
            if (firstPoll) FindGuard(generation);
            if (replay != null && double.TryParse(f[1], CultureInfo.InvariantCulture, out var seconds)) elapsed = seconds;
            else elapsed = watch.Elapsed.TotalSeconds;
            data.State.Clear(); return;
        }
        if (f.Length < 3) return;
        if (f[0] == "window")
        {
            if (f[1] != "ok")
            {
                gap.FrameAt = double.NegativeInfinity;
                if (checkingGap) guardSearch?.Cancel();
            }
            // Capture pauses while the game is minimised or closed and resumes by itself.
            data.Add(elapsed, "System", char.ToUpper(f[2][0]) + f[2][1..]);
            Status.Text = f[1] switch { "minimized" => "●   Paused · game minimised", "gone" => "●   Waiting for the game", _ => "●   Monitoring" };
            bool tell = replay == null && Notify.IsChecked == true && (!IsVisible || ForegroundAlerts.IsChecked == true);
            if (f[1] == "gone") { windowGone = true; if (tell) Toast("Game window closed", "Monitoring is paused and will resume when the game opens again.", timeoutMs: 10000); }
            else if (f[1] == "ok" && windowGone) { windowGone = false; if (tell) Toast("Game window found", "Monitoring resumed.", silent: true); }
            return;
        }
        if (f[0] == "state")
        {
            data.State[f[1]] = f[2];
            if (f[1] == "panel.xp" && Profile == "thieving" && long.TryParse(f[2], out var panelXp))
            {
                TraceRun("XP " + panelXp);
                if (!FreshXp && gap.Panel(panelXp)) { PickpocketGain(); if (guardClicked) lastProgress = elapsed; }
            }
            if (f[1] == "window")
            {
                gap.FrameAt = watch.Elapsed.TotalSeconds;
                ObservePoll(); data.Sample(elapsed);
            }
        }
        if (f[0] == "line")
        {
            int stuns = data.Stuns, actions = data.ChatActions, deaths = data.Deaths;
            if (data.Line(f[2], elapsed))
            {
                if (!FreshXp) PickpocketGain();
                if ((!metricsChecked || !FreshXp) && (data.ChatActions != actions || f[2].Contains("455 coins"))) OnPick();
            }
            if (data.Deaths != deaths || data.Stuns != stuns) gap.Disarm();
            if (data.Deaths != deaths || (retryingStun && !FreshXp && data.ChatActions != actions))
            {
                guardSearch?.Cancel();
                if (retryingStun) Subtitle.Text = data.Deaths != deaths ? "Stun retry cancelled: death." : "Pickpocketing resumed; retry cancelled.";
            }
            if (data.Stuns != stuns && Profile == "thieving" && ResumeStun.IsChecked == true &&
                recovery == null && !windowGone && !retryingStun)
            {
                guardSearch?.Cancel(); guardSearch = null;
                FindGuard(generation, refresh: true, stun: true);
            }
            CheckXpGoal();
        }
        if (f[0] == "alert" && f.Length >= 5)
        {
            if (f[1] == "item_gained") packSignals++;
            data.Alerts++; data.Add(elapsed, "Alert", f[2] + " · " + f[3]);
            if (replay == null && Notify.IsChecked == true && (!IsVisible || ForegroundAlerts.IsChecked == true) &&
                (AllAlerts.IsChecked == true || Session.Important(f[1], f[4])) && (DateTime.UtcNow - sent.GetValueOrDefault(f[1])).TotalSeconds >= 3)
            {
                // Rule cooldowns live in the profile; this only drops duplicates. A rule without a sound is visual only.
                sent[f[1]] = DateTime.UtcNow;
                Toast(string.IsNullOrWhiteSpace(f[2]) ? f[1] : f[2], f[3], f.Length < 6 || string.IsNullOrWhiteSpace(f[5]), f.Length > 6 && int.TryParse(f[6], out var ms) ? ms : 8000);
            }
        }
    }
    static void Pair(Panel host, string label, string value, string color = White, double height = 32)
    {
        var row = new DockPanel { MinHeight = height, LastChildFill = true };
        var right = Text(value, color); right.MaxWidth = 500; right.ToolTip = value; right.FontWeight = FontWeights.SemiBold;
        DockPanel.SetDock(right, Dock.Right); row.Children.Add(right);
        var left = Text(label, Muted); left.ToolTip = label; left.Margin = new Thickness(0, 0, 10, 0); row.Children.Add(left); host.Children.Add(row);
    }
    void Events(Panel host, int limit)
    {
        if (data.Feed.Count == 0) host.Children.Add(Text("New readings and alerts will appear here.", Muted));
        foreach (var entry in data.Feed.Take(limit))
        {
            var row = new DockPanel { MinHeight = 34, ToolTip = entry.Text };
            var stamp = Text(Time(entry.Time), Muted, 12); stamp.Width = 68; row.Children.Add(stamp);
            var tag = Text(entry.Kind, entry.Kind switch { "Drop" => Lilac, "Coins" => Gold, "System" or "Alert" or "Stun" => "#FF9F8E", "Action" => Blue, _ => Mint }, 13); tag.Width = 62; row.Children.Add(tag);
            var body = Text(entry.Text); if (limit > 10) { body.TextWrapping = TextWrapping.Wrap; body.Margin = new Thickness(0, 5, 0, 5); }
            row.Children.Add(body); host.Children.Add(row);
        }
    }
    void Drops(Panel host, int limit)
    {
        if (data.Loot.Count == 0) host.Children.Add(Text("No item drops observed.", Muted));
        foreach (var item in data.Loot.OrderByDescending(x => x.Value).Take(limit)) Pair(host, item.Key, $"× {item.Value:N0}" + (limit > 10 ? $"      {Rate(item.Value)} / h" : ""), Lilac, 34);
    }
    void Refresh()
    {
        Clock.Text = Time(elapsed);
        if (page == 5) return;
        if (page > 0)
        {
            Rows.Children.Clear();
            if (page == 4) { EfficiencyPage(); return; }
            if (page == 1) { Pair(Rows, "Named drop events", Num(data.Drops)); Pair(Rows, "Backpack gain alerts · separate from named drops", Num(packSignals)); Pair(Rows, "Items per hour", Rate(data.Loot.Values.Sum())); Pair(Rows, "Coins collected", Num(data.Coins), Gold); Pair(Rows, "Drops per kill", data.Kills == 0 ? "—" : ((double)data.Drops / data.Kills).ToString("N2")); Drops(Rows, int.MaxValue); }
            if (page == 2)
            {
                if (goal > 0)
                {
                    Pair(Rows, "XP goal progress", $"{data.Xp:N0} / {goal:N0}  ·  {data.Xp / goal:P1}", Mint);
                    double hourly = Session.Rate(data.Xp, elapsed);
                    Pair(Rows, "Time to goal at current rate", data.Xp >= goal ? "Reached" : hourly == 0 ? "—" : Time(Math.Min(1e9, (goal - data.Xp) * 3600 / hourly)));
                }
                Pair(Rows, "XP per action", data.Xp == 0 || data.Actions == 0 ? "—" : (data.Xp / data.Actions).ToString("N1"));
                Pair(Rows, data.PicksFromXp ? "Picks inferred from XP" : "Successful actions", Num(data.Actions)); Pair(Rows, "Average seconds per action", data.Actions == 0 ? "—" : (elapsed / data.Actions).ToString("N1"));
                Pair(Rows, "Kills / hour", Rate(data.Kills)); Pair(Rows, "Deaths", Num(data.Deaths)); Pair(Rows, "Stuns", Num(data.Stuns)); Pair(Rows, "Profile alerts", muted ? $"{Num(data.Alerts)} · notifications paused" : Num(data.Alerts), muted ? Gold : White);
                if (replay == null && worker != null && NetAlerts.IsChecked == true)
                {
                    Pair(Rows, "Internet", net.Down ? $"Down for {watch.Elapsed.TotalSeconds - net.DownSince:N0} s" : net.LatencyMs is long ms ? $"Online · {ms} ms" : "Checking…", net.Down ? "#FF9F8E" : Mint);
                    Pair(Rows, "Download traffic", $"{net.DownloadBytesPerSecond / 1024:N1} KB/s", Blue);
                    Pair(Rows, "Connection drops this session", net.Outages == 0 ? "—" : $"{net.Outages}  ·  last {net.LastOutage:N0} s");
                }
                if (worker != null && replay == null && IdleLimit.SelectedIndex > 0 && !net.Down && !windowGone)
                    Pair(Rows, "Estimated idle time left", Time(idle.Remaining), idle.Remaining <= 60 ? Gold : Mint);
                if (FreshXp) Pair(Rows, "RuneMetrics XP", $"{observedXp:N0}", Mint);
                Pair(Rows, "XP source", data.Measured ? (FreshXp ? "RuneMetrics" : "Last verified RuneMetrics reading") : data.Estimated ? "Estimated from actions" : data.SeenXp > 0 ? "Explicit gains in chat" : "No gains observed", Mint);
                foreach (var field in data.State.OrderBy(x => x.Key)) Pair(Rows, field.Key.Replace('_', ' '), field.Value, Blue);
            }
            if (page == 3) Events(Rows, 250);
            return;
        }
        string[] values = [Rate(data.Xp), Rate(data.Coins), Rate(data.Actions), Num(data.Drops)];
        string[] captions = [data.Xp == 0 ? "No XP signal" : $"{Num(data.Xp)} XP · {(data.Measured && !FreshXp ? "last verified" : data.Estimated ? "estimated" : "observed")}", $"{Num(data.Coins)} collected", data.PicksFromXp ? $"{Num(data.Actions)} inferred from XP" : $"{Num(data.Actions)} successful", $"{Num(data.Loot.Count)} unique items"];
        for (int i = 0; i < 4; i++) { numbers[i].Text = values[i]; notes[i].Text = captions[i]; notes[i].ToolTip = captions[i]; }
        Performance.Children.Clear();
        Pair(Performance, "Coins per action", data.Actions == 0 || data.Coins == 0 ? "—" : (data.Coins / (double)data.Actions).ToString("N1"), Gold, 20);
        Pair(Performance, "Drops / hour", Rate(data.Drops), Lilac, 20);
        Pair(Performance, "Boss kills", Num(data.Kills), White, 20);
        Pair(Performance, "Since last action", data.LastAction < 0 ? "—" : Time(Math.Max(0, elapsed - data.LastAction)), Blue, 20);
        Pair(Performance, "Alerts", muted ? $"{Num(data.Alerts)} · paused" : Num(data.Alerts), muted ? Gold : Mint, 20);
        Recent.Children.Clear(); TopLoot.Children.Clear(); Events(Recent, 6); Drops(TopLoot, 6); Draw();
    }
    void Draw()
    {
        Chart.Children.Clear(); double w = Chart.ActualWidth, h = Chart.ActualHeight;
        if (w < 100 || h < 40) return;
        int metric = Math.Max(0, Metric.SelectedIndex); var points = data.Trend(metric, elapsed); double max = points.Max();
        AxisStart.Text = Time(Math.Max(0, elapsed - 900)); AxisEnd.Text = Time(elapsed);
        for (int i = 0; i < 4; i++) { double y = 12 + i * (h - 25) / 3; Chart.Children.Add(new Line { X1 = 0, X2 = w, Y1 = y, Y2 = y, Stroke = B("#263447"), StrokeDashArray = new DoubleCollection { 4, 4 } }); }
        if (max == 0) { var empty = Text(worker == null && !preview ? "Start a session or preview sample data in Settings" : "Waiting for this signal…", Muted, 13); Canvas.SetTop(empty, h / 2 - 12); Chart.Children.Add(empty); return; }
        var color = ((SolidColorBrush)B(Colors[metric])).Color;
        var line = new Polyline { Stroke = B(Colors[metric]), StrokeThickness = 2.5, StrokeLineJoin = PenLineJoin.Round };
        for (int i = 0; i < points.Length; i++) line.Points.Add(new Point(2 + (w - 8) * i / 60, h - 12 - (h - 40) * points[i] / max));
        var area = new Polygon { Points = new PointCollection(line.Points), Fill = new LinearGradientBrush(Color.FromArgb(78, color.R, color.G, color.B), Color.FromArgb(0, color.R, color.G, color.B), 90) };
        area.Points.Add(new Point(w - 6, h - 10)); area.Points.Add(new Point(2, h - 10)); Chart.Children.Add(area); Chart.Children.Add(line);
        var end = new Ellipse { Width = 9, Height = 9, Fill = B(Colors[metric]) }; Canvas.SetLeft(end, w - 10); Canvas.SetTop(end, line.Points[^1].Y - 4); Chart.Children.Add(end);
        var label = Text($"Peak {max:N0} / h    ·    Latest {points[^1]:N0} / h", Colors[metric], 12); Chart.Children.Add(label);
    }
    void Sample()
    {
        Profiles.SelectedIndex = Array.FindIndex(files, f => f.EndsWith("thieving.json")); Reset(218.4); preview = true;
        for (int i = 1; i <= 180; i++)
        {
            elapsed = i * 5; if (i % 37 is > 4 and < 12) { data.Sample(elapsed); continue; }
            data.Line("You pick the target's pocket.", elapsed); data.Line($"{300 + i % 8 * 46} coins have been added to your money pouch.", elapsed);
            if (i % 9 == 0) data.Line("You receive: " + new[] { "2 x Sapphire", "3 x Air rune", "Emerald", "Gold charm", "Uncut ruby" }[i / 9 % 5], elapsed);
            if (i % 30 == 0) { data.Alerts++; data.Add(elapsed, "Alert", "Coin milestone reached"); }
            data.Sample(elapsed);
        }
        efficiency = new Efficiency { Trips = 4, Slots = 92, Gathering = 720, Transit = 120 };
        data.State["panel.status"] = "Example"; data.State["panel.xp"] = "71558"; data.State["panel.xp_hour"] = "286230";
        data.State["panel.eta"] = "1h22m"; data.State["panel.gain"] = "84000"; data.State["panel.gp_hour"] = "336000"; data.State["panel.drops"] = "15";
        data.State["pack_nearly_full.seconds_until_full"] = "68"; data.State["pack_nearly_full.slots_per_minute"] = "8.82";
        data.State["pack_nearly_full.occupied"] = "18"; data.State["pack_nearly_full.free"] = "10";
        Status.Text = "●   Sample data"; Subtitle.Text = "Sample session · Illustrative data only · No capture running"; Navigate(0);
    }
    [STAThread]
    public static int Main(string[] args)
    {
        if (args.Length == 3 && args[0] == "--scene-probe")
        {
            GameLogin.ProbeScene(args[1], args[2]);
            return 0;
        }
        if (args.Length == 3 && args[0] == "--guard-probe")
        {
            GameLogin.ProbeGuard(args[1], args[2]);
            return 0;
        }
        if (args.Length == 3 && args[0] == "--login-probe")
        {
            // What the login chain would see and click in a screenshot.
            using var shot = new System.Drawing.Bitmap(args[1]);
            var words = GameLogin.Ocr(shot);
            if (!GameLogin.InGame(words, shot.Width, shot.Height) && GameLogin.LoginButton(words, shot.Width, shot.Height) == null) words.AddRange(GameLogin.NumbersByStars(shot, 21));
            var lines = words.Select(w => $"{w.X:0},{w.Y:0} {w.W:0}x{w.H:0} {w.Text}").ToList();
            lines.Add("self-test: " + GameLogin.Test());
            lines.Add("screen: " + GameLogin.InspectFrame(shot));
            lines.Add("stars: " + string.Join(" ", GameLogin.FindStars(shot).Select(r => $"{r.X},{r.Y} {r.Width}x{r.Height}")));
            lines.Add("login: " + GameLogin.LoginButton(words, shot.Width, shot.Height));
            lines.Add("world: " + GameLogin.FindWorld(words, shot.Width, shot.Height, 21));
            File.WriteAllLines(args[2], lines);
            return 0;
        }
        bool selfTest = args.Length > 0 && args[0] == "--self-test";
        System.Threading.Mutex? instance = null;
        if (!selfTest)
        {
            instance = new System.Threading.Mutex(true, InstanceName, out bool first);
            showRequest = new System.Threading.EventWaitHandle(false, System.Threading.EventResetMode.AutoReset, InstanceName + ".Show");
            if (!first) { showRequest.Set(); return 0; }
        }
        GC.KeepAlive(instance);
        var app = new Application { ShutdownMode = ShutdownMode.OnMainWindowClose };
        var window = new Dashboard(selfTest);
        if (args.Length == 2 && args[0] == "--self-test")
        {
            try
            {
                if (!Session.TestTrend()) return 13;
                if (!Session.TestThieving()) return 27;
                if (!Efficiency.Test()) return 9;
                if (!ConnectionWatch.Test()) return 14;
                if (!IdleWatch.Test()) return 22;
                if (!GameLogin.TestRecovery()) return 23;
                if (!ClientWatch.Test()) return 26;
                if (!PickpocketWatch.Test() || !GameLogin.TestScene()) return 25;
                var stunned = new Session("thieving", 0);
                stunned.Line("[01:23:45] You have been stunned.", 1);
                stunned.Line("You've been stunned!", 2);
                stunned.Line("You nimbly avoid getting stunned.", 3);
                stunned.Line("You fail to steal from the target.", 4);
                stunned.Line("Other player: You have been stunned.", 5);
                if (stunned.Stuns != 2) return 24;
                if (!GameLogin.Test()) return 19;
                if (!GameLogin.TestGuard()) return 20;
                int starts = 0;
                window.replay = "previous replay";
                window.StartLiveAfterLogin(() => starts++);
                if (starts != 1 || window.replay != null || window.Source.Text != "Live window") return 21;
                window.Record("poll\t0"); window.Record("state\tpanel.xp\t71148"); window.Record("state\twindow\t1");
                if (window.data.Xp != 0 || window.data.State["panel.xp"] != "71148") return 10;
                window.Record("poll\t1"); if (window.data.State.ContainsKey("panel.xp")) return 11;
                window.Record("window\tminimized\tgame window is minimized - waiting"); if (!window.Status.Text.Contains("minimised") || window.data.Feed[0].Text != "Game window is minimized - waiting") return 15;
                window.Record("window\tok\tgame window is back"); if (!window.Status.Text.Contains("Monitoring")) return 16;
                window.Mute(true); if (!window.muted || window.muteItem!.Text != "Resume alerts" || window.data.Feed[0].Text != "Alerts paused - the session keeps counting") return 17;
                window.Mute(false); if (window.muted || window.muteItem!.Text != "Pause alerts") return 18;
                var test = new Session("thieving", 100); test.Line("[00:00:01] You pick the target's pocket.", 1);
                if (!test.Estimated || test.Xp != 100 || Session.Rate(test.Xp, 60) != 6000) return 2;
                test.Line("You gain 1,200 Thieving XP.", 2); test.Line("You receive: 4 x Gold charm.", 3); test.Line("1,002 coins have been added to your money pouch.", 4);
                if (test.Estimated || test.Xp != 1200 || test.Loot["Gold charm"] != 4 || test.Coins != 1002 || !Session.Important("low_health", "normal") || Session.Important("routine", "normal")) return 3;
                window.Sample(); window.Show(); window.UpdateLayout(); window.Draw(); window.UpdateLayout();
                var bitmap = new RenderTargetBitmap((int)window.ActualWidth, (int)window.ActualHeight, 96, 96, PixelFormats.Pbgra32); bitmap.Render(window);
                var png = new PngBitmapEncoder(); png.Frames.Add(BitmapFrame.Create(bitmap)); using var file = File.Create(args[1]); png.Save(file);
                window.WindowState = WindowState.Minimized; if (window.IsVisible || !window.tray.Visible) return 4;
                window.Restore(); if (!window.IsVisible) return 5;
                for (int i = 0; i < Pages.Length; i++) { window.Navigate(i); window.UpdateLayout(); }
                if (args.Length == 2)
                {
                    string dir = Path.Combine(Path.GetTempPath(), "ClientAnalyzer-" + Guid.NewGuid().ToString("N"));
                    Directory.CreateDirectory(dir);
                    try
                    {
                        var summary = new SessionSummary(DateTimeOffset.Now, "fishing", 80, 1200, false, 150, 25, 1, 1, 20);
                        summary.Save(dir);
                        File.WriteAllText(Path.Combine(dir, "broken.json"), "{");
                        if (SessionSummary.Recent("fishing", dir).Single() != summary || SessionSummary.Recent("thieving", dir).Any()) return 12;
                        for (int i = 0; i < 2; i++)
                        {
                            byte[] pixels = new byte[64];
                            if (i == 0) for (int j = 2; j < pixels.Length; j += 4) pixels[j] = 255;
                            var bmp = new BmpBitmapEncoder();
                            bmp.Frames.Add(BitmapFrame.Create(BitmapSource.Create(4, 4, 96, 96, PixelFormats.Bgr32, null, pixels, 16)));
                            using var output = File.Create(Path.Combine(dir, i + ".bmp")); bmp.Save(output);
                        }
                        window.files[window.Profiles.SelectedIndex] = Path.Combine(Root, "profiles", "demo", "indicator.json");
                        window.replay = dir; window.Begin();
                        var frame = new DispatcherFrame(); var limit = Stopwatch.StartNew();
                        var check = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(50) };
                        check.Tick += (_, _) => { if (window.worker == null || limit.Elapsed.TotalSeconds > 20) frame.Continue = false; };
                        check.Start(); Dispatcher.PushFrame(frame); check.Stop();
                        if (window.worker != null || window.elapsed != 1.5 || window.data.State.GetValueOrDefault("light.pixels") != "0") return 6;
                        window.Begin(); var child = window.worker;
                        if (child == null) return 7;
                        window.Close(); if (!child.HasExited) return 8;
                    }
                    finally { Directory.Delete(dir, true); }
                }
                return 0;
            }
            finally { if (!window.closing) window.Close(); }
        }
        if (args.Length == 2 && (args[0] is "--playtest-hour" or "--playtest-until-stopped"))
            window.ContentRendered += StartOnce;
        void StartOnce(object? sender, EventArgs e)
        {
            window.ContentRendered -= StartOnce;
            window.BeginPlaytest(args[1], args[0] == "--playtest-hour");
        }
        return app.Run(window);
    }
}
