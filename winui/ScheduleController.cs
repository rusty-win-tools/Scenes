using System.Text.Json;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private sealed record ApprovedRule(string Name, string Rule, Desktop Desktop);
    private readonly DispatcherTimer scheduleTimer = new() { Interval = TimeSpan.FromSeconds(15) };
    private bool scheduleRunning, allowBackground, pausePending, foreground = true;

    private void WatchSchedule()
    {
        async Task Check()
        {
            if (working || hostClosing || hostDialog || hostCheckingClose || hostReceivingInputs ||
                (!foreground && !(scheduleRunning && allowBackground))) return;
            if (scheduleRunning) await GuardAsync(() => Work(() => CheckSchedule(false), true));
            else if (state != null && hostIndex is 1 or 2) await GuardAsync(() => Work(ReadContext));
        }
        scheduleTimer.Tick += async (_, _) => await Check();
        Activated += async (_, args) =>
        {
            foreground = args.WindowActivationState != WindowActivationState.Deactivated;
            if (foreground) await Check();
        };
        scheduleTimer.Start();
    }

    private async Task ReadContext()
    {
        if (state == null) return;
        var data = await CallAsync(new { op = "context", revision });
        var next = data.Deserialize<Reading>(SceneJson) ?? throw new InvalidOperationException("Refresh to read the display setup.");
        bool changed = state.Desktop == null || !state.Desktop.Screens.SequenceEqual(next.Desktop.Screens) ||
            state.Desktop.Style != next.Desktop.Style || !state.Desktop.Color.SequenceEqual(next.Desktop.Color) || state.Blocked != next.Blocked;
        if (!changed && state.Schedule?.Time == next.Schedule.Time && state.Schedule.Power == next.Schedule.Power) return;
        state = state with { Desktop = next.Desktop, Blocked = next.Blocked, Schedule = next.Schedule };
        DrawSchedule(state);
        if (!changed) return;
        DrawRecovery(state);
        var saved = state.Profiles.FirstOrDefault(p => p.Name == activeName);
        await OpenScene(saved, dirty ? snapshotDraft?.Invoke() : null, displayTarget);
    }

    private async Task StartSchedule()
    {
        if (dirty) throw new InvalidOperationException("Save or discard the Studio draft before starting.");
        Notify("Verifying every scheduled picture for the connected displays…");
        var pending = await CallAsync(new { op = "reviewSchedule", revision });
        revision = pending.GetProperty("revision").GetInt64();
        var plans = pending.GetProperty("rules").Deserialize<ApprovedRule[]>(SceneJson) ?? [];
        var winner = pending.GetProperty("schedule").GetProperty("winner").GetString();
        const string backgroundLabel = "Also allow these rules when another app has focus or Scenes is minimized";
        var background = new CheckBox { Content = Wrap(backgroundLabel), HorizontalAlignment = HorizontalAlignment.Stretch,
            HorizontalContentAlignment = HorizontalAlignment.Stretch };
        AutomationProperties.SetName(background, backgroundLabel);
        var review = Stack(Wrap($"Current match: {winner ?? "Keep current wallpaper"}"),
            Wrap("Allow these saved rules to change the wallpaper, layout and color on every connected display while Scenes is in the foreground? The winner can apply immediately."),
            background,
            Wrap("Use static Pictures only, not Spotlight or slideshows. The first change replaces the previous recovery point and saves local backup pictures. Changes made elsewhere pause the schedule."));
        foreach (var plan in plans)
        {
            var sheet = DesktopSheet(plan.Name, plan.Desktop);
            sheet.Children.Insert(1, SceneText(plan.Rule));
            review.Children.Add(Card(sheet));
        }
        var dialog = new ContentDialog
        {
            Title = "Allow automatic wallpaper changes?",
            XamlRoot = Root.XamlRoot, RequestedTheme = Root.RequestedTheme,
            Content = new ScrollViewer { Content = review, MaxHeight = Math.Max(200, Root.ActualHeight * 0.53) },
            PrimaryButtonText = "Start schedule",
            CloseButtonText = "Cancel",
            DefaultButton = ContentDialogButton.Close
        };
        if (hostDialog || hostClosing || hostCheckingClose)
        {
            await CallAsync(new { op = "pauseSchedule" });
            return;
        }
        hostDialog = true;
        bool approved;
        try { approved = await dialog.ShowAsync() == ContentDialogResult.Primary; }
        finally { hostDialog = false; }
        if (!approved || !foreground || dirty || hostClosing)
        {
            await CallAsync(new { op = "pauseSchedule" });
            Notify("Schedule paused. Nothing changed.");
            return;
        }
        allowBackground = background.IsChecked == true;
        await CheckSchedule(true);
    }

    private async Task CheckSchedule(bool starting)
    {
        try
        {
            var data = await CallAsync(new { op = starting ? "startSchedule" : "scheduleTick", revision });
            scheduleRunning = true;
            if (pausePending) { await EndSchedule(); return; }
            string? applied = data.GetProperty("applied").GetString();
            if (starting || applied != null) await Load(data);
            else if (state != null)
            {
                var next = data.GetProperty("schedule").Deserialize<Schedule>(SceneJson);
                if (state.Schedule?.Time != next?.Time || state.Schedule?.Winner != next?.Winner || state.Schedule?.Power != next?.Power)
                {
                    state = state with { Schedule = next };
                    DrawSchedule(state);
                }
            }
            if (applied != null) Notify($"Windows confirmed scheduled scene: {applied}.", InfoBarSeverity.Success);
            else if (starting) Notify("Schedule active for this session.", InfoBarSeverity.Success);
        }
        catch (Exception error)
        {
            scheduleRunning = allowBackground = pausePending = false;
            await GuardAsync(async () =>
            {
                await CallAsync(new { op = "pauseSchedule" });
                await Load(await CallAsync(new { op = "load" }));
            });
            Notify($"Schedule paused. {error.Message}", InfoBarSeverity.Error);
        }
    }

    private Task PauseSchedule()
    {
        if (!working) return Work(EndSchedule, true);
        pausePending = true;
        Notify("Pausing after the current verification finishes.");
        return Task.CompletedTask;
    }

    private async Task EndSchedule()
    {
        scheduleRunning = allowBackground = pausePending = false;
        await CallAsync(new { op = "pauseSchedule" });
        await Load(await CallAsync(new { op = "load" }));
        Notify("Schedule paused. Your current wallpaper stays in place.");
    }

    partial void OnPreviewClosed()
    {
        scheduleRunning = false;
        scheduleTimer.Stop();
    }
}
