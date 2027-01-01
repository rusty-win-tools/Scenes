using System.Text.Json;
using System.Text.Json.Serialization;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;
using Windows.ApplicationModel.DataTransfer;
using Windows.Foundation;
using Windows.System;
using Windows.UI;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private sealed record Photo([property: JsonPropertyName("path")] string Path,
        [property: JsonPropertyName("digest")] string Digest);
    private sealed record Thumb(Photo Photo, int[] Size, string Png);
    private sealed record Screen(string Id, int X, int Y, int Width, int Height, string Wallpaper);
    private sealed record Desktop(Screen[] Screens, string Style, int[] Color);
    private sealed record Rule(bool Enabled, bool[] Days, int Start, int End, string? Power, JsonElement Setup);
    private sealed record Scene(string Name, Photo? Base, Dictionary<string, Photo> Overrides, string Style, int[] Color, Rule Rule);
    private sealed record Transition(string Time, string? Name);
    private sealed record Schedule(string Time, string? Power, string[] Rules, Transition[] Changes, string? Winner, bool[] Matches);
    private sealed record SceneData(long Revision, Scene[] Profiles, Desktop? Desktop, string? Blocked,
        Schedule? Schedule, Desktop? Point, string? RecoveryError);
    private sealed record Reading(Schedule Schedule, Desktop Desktop, string? Blocked);
    private sealed record Preview(int Width, int Height, BitmapImage Image);

    private static readonly JsonSerializerOptions SceneJson = new() { PropertyNameCaseInsensitive = true };
    private static readonly JsonSerializerOptions WriteScene = new() { PropertyNamingPolicy = JsonNamingPolicy.CamelCase };
    private readonly StackPanel studio = Stack();
    private readonly ScrollViewer sceneEditor = new();
    private readonly StackPanel library = Stack();
    private readonly StackPanel weekly = Stack();
    private readonly StackPanel recovery = Stack();
    private readonly Dictionary<Photo, Preview> thumbnails = [];
    private readonly Dictionary<string, Button> sceneLinks = [];
    private SceneData? state;
    private long revision;
    private bool dirty;
    private bool working;
    private Func<string[], Task>? importPicture;
    private Func<Task>? choosePicture, saveScene;
    private Func<Scene>? snapshotDraft;
    private string? displayTarget, activeName;

    private static StackPanel Stack(params UIElement[] elements)
    {
        var panel = new StackPanel { Spacing = 12 };
        foreach (var child in elements) panel.Children.Add(child);
        return panel;
    }

    private static StackPanel Lines(params UIElement[] elements)
    {
        var panel = Stack(elements);
        panel.Spacing = 4;
        return panel;
    }

    private static TextBlock Wrap(string text) => new() { Text = text, TextWrapping = TextWrapping.Wrap };

    private static TextBlock SceneText(string text, bool title = false)
    {
        var label = title ? Heading(text) : Caption(text);
        label.TextWrapping = TextWrapping.Wrap;
        label.TextTrimming = TextTrimming.None;
        return label;
    }

    private static TextBlock PicturePath(string text)
    {
        var label = SceneText(text);
        label.IsTextSelectionEnabled = true;
        return label;
    }

    private static Color SceneColor(int[] rgb) => Color.FromArgb(255, (byte)rgb[0], (byte)rgb[1], (byte)rgb[2]);

    private static Border ColorChip(Color color)
    {
        var chip = Card(new Grid());
        chip.Width = chip.Height = 21;
        chip.Padding = new(0);
        chip.CornerRadius = new(5);
        chip.Background = new SolidColorBrush(color);
        return chip;
    }

    private Grid StudioWorkspace()
    {
        var shelf = new ScrollViewer { Content = library };
        AutomationProperties.SetName(shelf, "Saved scenes");
        AutomationProperties.SetName(sceneEditor, "Scene editor");
        sceneEditor.Content = studio;
        var split = new Grid { Children = { shelf, sceneEditor } };
        split.ColumnDefinitions.Add(new ColumnDefinition());
        split.ColumnDefinitions.Add(new ColumnDefinition());
        split.RowDefinitions.Add(new RowDefinition());
        split.RowDefinitions.Add(new RowDefinition());
        Grid.SetColumn(sceneEditor, 1);
        void Fit(double width)
        {
            bool narrow = width < 820;
            split.ColumnSpacing = narrow ? 0 : 12;
            split.RowSpacing = narrow ? 12 : 0;
            split.ColumnDefinitions[0].Width = new GridLength(narrow ? 0 : Math.Clamp(width * .26, 222, 294));
            split.RowDefinitions[0].Height = narrow ? GridLength.Auto : new GridLength(1, GridUnitType.Star);
            split.RowDefinitions[1].Height = narrow ? new GridLength(1, GridUnitType.Star) : new GridLength(0);
            shelf.MaxHeight = narrow ? 154 : double.PositiveInfinity;
            Grid.SetColumnSpan(shelf, narrow ? 2 : 1);
            Grid.SetRow(sceneEditor, narrow ? 1 : 0);
        }
        Fit(900);
        split.SizeChanged += (_, args) => Fit(args.NewSize.Width);
        return split;
    }

    private static ComboBox Choose(string header, string selected, params string[] values)
    {
        var list = new ComboBox { Header = header, HorizontalAlignment = HorizontalAlignment.Stretch };
        foreach (string value in values) list.Items.Add(value);
        list.SelectedIndex = Math.Max(0, Array.IndexOf(values, selected));
        return list;
    }

    private async Task Work(Func<Task> action, bool allowScheduled = false)
    {
        if (working) return;
        if (scheduleRunning && !allowScheduled) { Notify("Pause the schedule before editing or restoring."); return; }
        working = true;
        sceneEditor.IsEnabled = scheduleRunning;
        try { await action(); }
        finally
        {
            working = false;
            sceneEditor.IsEnabled = true;
        }
    }

    private Task<bool> Discard() => dirty ? ConfirmAsync("Discard unsaved edits?", "These edits have not been saved or applied.", "Discard") : Task.FromResult(true);

    private void BuildPages()
    {
        CanClosePreviewAsync = async () =>
        {
            if (working) { Notify("Wait for the current check to finish before closing."); return false; }
            return await Discard() && (!scheduleRunning || await ConfirmAsync(
                "Pause the schedule and exit?", "Your current wallpaper will stay in place. Automation starts paused next time.", "Pause and exit"));
        };
        ReceivePathsAsync = ReviewPictures;
        Root.AllowDrop = true;
        Root.DragOver += (_, e) =>
        {
            if (working || scheduleRunning || !e.DataView.Contains(StandardDataFormats.StorageItems)) return;
            e.AcceptedOperation = DataPackageOperation.Copy;
            e.DragUIOverride.Caption = "Review a picture in Studio";
        };
        Root.Drop += async (_, e) =>
        {
            if (!e.DataView.Contains(StandardDataFormats.StorageItems)) return;
            var deferral = e.GetDeferral();
            try
            {
                await GuardAsync(async () =>
                {
                    var files = await e.DataView.GetStorageItemsAsync();
                    if (files.Count > 64) throw new InvalidOperationException("Choose one picture at a time.");
                    await ReviewPictures(files.Select(f => f.Path).ToArray());
                });
            }
            finally { deferral.Complete(); }
        };
        studio.Children.Add(Caption("Reading display layout…"));
        Task Refresh() => Work(async () => await Load(await CallAsync(new { op = "load" }), keepDraft: true));
        Task Initialize() => state == null ? Refresh() : Task.CompletedTask;
        Task NewScene() => Work(async () => { if (await Discard()) { GoTo(0); Edit(null); } });
        AddPage("Studio", "\uE790", StudioWorkspace(), Initialize, RustyUi.Toolbar(ActionButton("Refresh", Refresh),
            ActionButton("New scene", NewScene, true)));
        AddPage("Schedule", "\uE787", new ScrollViewer { Content = weekly }, Initialize, ActionButton("Refresh", Refresh));
        AddPage("Recovery", "\uE777", new ScrollViewer { Content = recovery }, Initialize, ActionButton("Refresh", Refresh));
        AddAccelerator(VirtualKey.F5, VirtualKeyModifiers.None, async () => await GuardAsync(Refresh));
        AddAccelerator(VirtualKey.N, VirtualKeyModifiers.Control, async () => await GuardAsync(NewScene));
        AddAccelerator(VirtualKey.O, VirtualKeyModifiers.Control, async () =>
        {
            if (choosePicture != null) { GoTo(0); await GuardAsync(() => Work(choosePicture)); }
        });
        AddAccelerator(VirtualKey.S, VirtualKeyModifiers.Control, async () =>
        {
            if (hostIndex == 0 && saveScene != null) await GuardAsync(() => Work(saveScene));
        });
        WatchSchedule();
    }

    private Task ReviewPictures(string[] inputs)
    {
        if (scheduleRunning || working || importPicture == null)
            throw new InvalidOperationException("Wait for Studio to finish loading or pause the schedule before selecting a picture.");
        return Work(() => importPicture(inputs));
    }

    private async Task Load(JsonElement data, bool keepDraft = false, string? selected = null)
    {
        var previous = state;
        var draft = keepDraft && dirty ? snapshotDraft?.Invoke() : null;
        var slot = keepDraft ? displayTarget : null;
        state = data.Deserialize<SceneData>(SceneJson) ?? throw new InvalidOperationException("Refresh the scene library.");
        revision = state.Revision;
        library.Children.Clear();
        sceneLinks.Clear();
        var scenes = new List<FrameworkElement>();
        if (state.Profiles.Length == 0)
            library.Children.Add(RustyUi.Empty("\uE790", "No saved scenes", "Give your first scene a name and a default picture, then save it here."));
        else library.Children.Add(Heading($"Saved scenes  ·  {state.Profiles.Length}"));
        foreach (var profile in state.Profiles)
        {
            var edit = ActionButton(profile.Name, () => Work(async () =>
            {
                if (!await Discard()) return;
                await OpenScene(profile);
            }));
            sceneLinks[profile.Name] = edit;
            edit.HorizontalAlignment = edit.HorizontalContentAlignment = HorizontalAlignment.Stretch;
            edit.Padding = new(6);
            edit.Content = Row(ColorChip(SceneColor(profile.Color)),
                Lines(RustyUi.Cell(profile.Name), RustyUi.Cell($"{profile.Style} · {(profile.Rule.Enabled ? "Weekly" : "Manual")}", muted: true)),
                new Grid());
            AutomationProperties.SetName(edit, $"Edit {profile.Name}, {profile.Style}, {(profile.Rule.Enabled ? "weekly rule" : "manual only")}");
            ToolTipService.SetToolTip(edit, $"Edit {profile.Name}");
            var apply = ActionButton("Apply…", () => Work(() => Apply(profile.Name)));
            apply.Padding = new(7, 5, 7, 5);
            AutomationProperties.SetName(apply, $"Review and apply {profile.Name}");
            edit.IsEnabled = apply.IsEnabled = !scheduleRunning;
            var entry = Row(new Grid(), edit, apply);
            entry.ColumnSpacing = 4;
            scenes.Add(entry);
        }
        if (scenes.Count > 0) library.Children.Add(RustyUi.Tiles(scenes, 242, 3));
        if (scheduleRunning)
        {
            studio.Children.Clear();
            studio.Children.Add(RustyUi.Empty("\uE787", "Schedule is on", "Pause the schedule to edit or manually apply wallpaper."));
            studio.Children.Add(ActionButton("Pause schedule", PauseSchedule));
        }
        else
        {
            var profile = state.Profiles.FirstOrDefault(p => p.Name == (selected ?? activeName));
            if (previous == null || (activeName != null && profile == null && draft == null)) profile = state.Profiles.FirstOrDefault();
            if (draft != null && profile != null && JsonSerializer.Serialize(previous?.Profiles.FirstOrDefault(p => p.Name == activeName)) != JsonSerializer.Serialize(profile))
            {
                profile = null;
                Notify("The saved scene changed elsewhere. Your edits are kept as a new draft.", InfoBarSeverity.Warning);
            }
            await OpenScene(profile, draft, slot);
        }
        DrawSchedule(state);
        DrawRecovery(state);
    }

    private static StackPanel DesktopSheet(string title, Desktop desktop)
    {
        var color = SceneColor(desktop.Color);
        var sheet = Stack(SceneText(title, true), Row(ColorChip(color), Wrap(desktop.Style),
            RustyUi.Cell($"#{color.R:X2}{color.G:X2}{color.B:X2}", muted: true)));
        for (int i = 0; i < desktop.Screens.Length; i++)
        {
            var screen = desktop.Screens[i];
            sheet.Children.Add(Lines(RustyUi.Cells((RustyUi.Cell($"Display {i + 1}"), 1),
                (RustyUi.Cell($"{screen.Width} × {screen.Height}", true), 1)),
                PicturePath(string.IsNullOrWhiteSpace(screen.Wallpaper) ? "No static picture" : screen.Wallpaper)));
        }
        return sheet;
    }

    private void DrawRecovery(SceneData state)
    {
        recovery.Children.Clear();
        var current = state.Desktop == null
            ? RustyUi.Empty("\uE7F8", "Desktop unavailable", state.Blocked ?? "Refresh to check connected displays.")
            : Card(DesktopSheet("Current desktop", state.Desktop));
        Border point;
        if (scheduleRunning) recovery.Children.Add(ActionButton("Pause schedule before restoring", PauseSchedule));
        if (state.RecoveryError != null)
            point = RustyUi.Empty("\uE7BA", "Recovery point unavailable", $"Preserve the recovery point and check your profile. {state.RecoveryError}");
        else if (state.Point == null)
            point = RustyUi.Empty("\uE777", "No recovery point yet",
                "Scenes saves verified local copies of the previous static wallpapers before applying a different scene.");
        else
        {
            bool sameDisplays = state.Desktop != null && state.Point.Screens.Select(s => s.Id).ToHashSet()
                .SetEquals(state.Desktop.Screens.Select(s => s.Id));
            var restore = ActionButton("Review restore…", () => Work(() => Apply(null)), true);
            restore.IsEnabled = sameDisplays && state.Blocked == null && !scheduleRunning;
            var before = DesktopSheet("Before the last change", state.Point);
            before.Children.Add(SceneText(!sameDisplays ? "Reconnect the same display set before restoring." : state.Blocked ??
                "Unchanged originals are preferred. Missing or changed originals use verified local copies. The recovery point is retained."));
            before.Children.Add(restore);
            point = Card(before);
        }
        recovery.Children.Add(RustyUi.Pair(current, point, 684));
    }

    private async Task<Photo> ReadPhoto(string[] inputs, string? digest)
    {
        var reply = await CallAsync(new { op = "preview", inputs, digest });
        var thumb = reply.Deserialize<Thumb>(SceneJson) ?? throw new InvalidOperationException("Could not decode that picture.");
        var image = new BitmapImage();
        using var stream = new MemoryStream(Convert.FromBase64String(thumb.Png));
        using var access = stream.AsRandomAccessStream();
        await image.SetSourceAsync(access);
        thumbnails[thumb.Photo] = new(thumb.Size[0], thumb.Size[1], image);
        return thumb.Photo;
    }

    private Action DrawPreview = () => { };

    private async Task OpenScene(Scene? saved, Scene? draft = null, string? slot = null)
    {
        Edit(saved, draft, slot);
        var source = draft ?? saved;
        if (source == null) return;
        var visible = source.Overrides.Where(pair => state?.Desktop?.Screens.Any(s => s.Id == pair.Key) == true);
        foreach (var photo in visible.Select(pair => pair.Value).Append(source.Base).OfType<Photo>().Distinct())
            await GuardAsync(() => ReadPhoto([photo.Path], photo.Digest));
        DrawPreview();
    }

    private void Edit(Scene? saved, Scene? draft = null, string? slot = null)
    {
        if (state == null) return;
        var profile = draft ?? saved;
        if (saved?.Name != activeName || profile == null) sceneEditor.ChangeView(null, 0, null, true);
        activeName = saved?.Name;
        foreach (var (scene, link) in sceneLinks)
        {
            link.Style = StyleFor(scene == activeName ? "DefaultButtonStyle" : "SubtleButtonStyle");
            AutomationProperties.SetItemStatus(link, scene == activeName ? "Editing" : "");
        }
        dirty = draft != null;
        displayTarget = null;
        studio.Children.Clear();
        thumbnails.Clear();
        var screens = state.Desktop?.Screens ?? [];
        var name = new TextBox { Header = "Scene name", PlaceholderText = "Name this scene", MaxLength = 60, Text = profile?.Name ?? "" };
        var actions = RustyUi.Toolbar();
        actions.VerticalAlignment = VerticalAlignment.Bottom;
        var layout = Choose("Wallpaper layout", profile?.Style ?? "Fill", "Fill", "Fit", "Center", "Stretch");
        var color = new ColorPicker { Color = SceneColor(profile?.Color ?? [30, 42, 57]), IsAlphaEnabled = false };
        var chip = ColorChip(color.Color);
        var code = RustyUi.Cell("", muted: true);
        var swatch = new Expander
        {
            Header = Row(chip, Wrap("Background color"), code),
            Content = new ScrollViewer { Content = color, HorizontalScrollBarVisibility = ScrollBarVisibility.Auto,
                HorizontalScrollMode = ScrollMode.Enabled, VerticalScrollMode = ScrollMode.Disabled },
            HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch
        };
        AutomationProperties.SetName(swatch, "Background color");
        Photo? baseline = profile?.Base;
        var overrides = new Dictionary<string, Photo>(profile?.Overrides ?? new());
        var canvas = new Canvas { Height = 264 };
        var assignments = Stack();
        var previewInfo = SceneText("");
        if (state.Blocked != null) studio.Children.Add(Wrap($"Editing only · {state.Blocked}"));
        var target = Choose("Assign next picture to", "Default for all displays", "Default for all displays");
        for (int i = 0; i < screens.Length; i++)
            target.Items.Add($"Display {i + 1} · {screens[i].Width} × {screens[i].Height}");
        target.IsEnabled = baseline != null;
        if (baseline != null && slot != null)
        {
            int index = Array.FindIndex(screens, s => s.Id == slot);
            if (index >= 0) { target.SelectedIndex = index + 1; displayTarget = slot; }
        }
        target.SelectionChanged += (_, _) =>
        {
            displayTarget = target.SelectedIndex > 0 ? screens[target.SelectedIndex - 1].Id : null;
            DrawPreview();
        };
        var choose = ActionButton("Choose picture…", () => Work(() => Pick(displayTarget)));
        ToolTipService.SetToolTip(choose, "Choose a picture for this target (Ctrl+O)");
        var preview = screens.Length == 0
            ? RustyUi.Empty("\uE7F8", "No display preview", "Connect a display and refresh to see the wallpaper layout.")
            : Card(Stack(canvas, SceneText("Select a display here or in the list, then choose or drop one picture. No desktop capture.")));
        var tools = Card(RustyUi.Pair(Stack(target, choose, previewInfo), Stack(layout, swatch), 568));
        studio.Children.Add(RustyUi.Pair(name, actions, 610, .85));
        studio.Children.Add(RustyUi.Pair(preview, tools, 970, 1.48));

        DrawPreview = () =>
        {
            var selected = displayTarget == null ? baseline : overrides.GetValueOrDefault(displayTarget) ?? baseline;
            previewInfo.Text = selected == null ? "Choose a local JPEG, PNG or BMP up to 64 MiB and 40 megapixels."
                : thumbnails.TryGetValue(selected, out var image) ? $"{Path.GetFileName(selected.Path)}  ·  {image.Width} × {image.Height}"
                : Path.GetFileName(selected.Path);
            Render(canvas, screens, (string)layout.SelectedItem, color.Color, baseline, overrides, i =>
            {
                if (baseline == null) Notify("Choose the default picture first.");
                else target.SelectedIndex = i + 1;
            });
        };
        canvas.SizeChanged += (_, args) =>
        {
            if (args.NewSize.Width > 0 && screens.Length > 0)
            {
                double width = screens.Max(s => s.X + s.Width) - screens.Min(s => s.X);
                double height = screens.Max(s => s.Y + s.Height) - screens.Min(s => s.Y);
                double fit = Math.Clamp(args.NewSize.Width * height / Math.Max(width, 1), 196, 350);
                if (Math.Abs(canvas.Height - fit) > 1) canvas.Height = fit;
            }
            DrawPreview();
        };
        canvas.ActualThemeChanged += (_, _) => DrawPreview();
        name.TextChanged += (_, _) => dirty = true;
        layout.SelectionChanged += (_, _) => { dirty = true; DrawPreview(); };
        void UpdateColor()
        {
            var value = color.Color;
            chip.Background = new SolidColorBrush(value);
            code.Text = $"#{value.R:X2}{value.G:X2}{value.B:X2}";
            AutomationProperties.SetName(swatch, $"Background color {code.Text}");
        }
        color.ColorChanged += (_, _) => { dirty = true; UpdateColor(); DrawPreview(); };
        UpdateColor();
        DrawPreview();

        void Assign(string? id, Photo photo)
        {
            if (id == null || baseline == null) baseline = photo;
            else overrides[id] = photo;
            target.IsEnabled = true;
            dirty = true;
            Assignments();
            DrawPreview();
        }
        async Task Pick(string? id)
        {
            if (await OpenFileAsync(".jpg", ".jpeg", ".png", ".bmp") is not { } path) return;
            Assign(id, await ReadPhoto([path], null));
        }
        choosePicture = () => Pick(displayTarget);
        importPicture = async inputs =>
        {
            var id = displayTarget;
            var label = target.SelectedItem.ToString();
            var photo = await ReadPhoto(inputs, null);
            var image = thumbnails[photo];
            if (!await ConfirmAsync("Assign picture to the draft?",
                $"{label}\n{photo.Path}\n{image.Width} × {image.Height}\n\nThis only changes the draft in Studio. It won't save or apply wallpaper.", "Use picture")) return;
            Assign(id, photo);
            GoTo(0);
        };

        void Assignments()
        {
            assignments.Children.Clear();
            assignments.Visibility = ShowIf(baseline != null);
            if (baseline == null) return;
            var entries = new List<FrameworkElement>
            {
                RustyUi.Inset(Stack(Lines(SceneText("Default for all displays", true), PicturePath(baseline.Path)),
                    ActionButton("Replace default…", () => Work(() => Pick(null)))))
            };
            foreach (string id in screens.Select(s => s.Id).Union(overrides.Keys))
            {
                int index = Array.FindIndex(screens, s => s.Id == id);
                string label = index < 0 ? "Saved display · offline" : $"Display {index + 1}";
                var details = Lines();
                if (index < 0)
                {
                    details.Children.Add(SceneText(label, true));
                    details.Children.Add(PicturePath(id));
                }
                else details.Children.Add(RustyUi.Cells((SceneText(label, true), 1),
                    (RustyUi.Cell($"{screens[index].Width} × {screens[index].Height}", true, true), 1)));
                var buttons = RustyUi.Toolbar();
                if (index >= 0)
                {
                    var assign = ActionButton("Choose picture…", () => Work(() => Pick(id)));
                    AutomationProperties.SetName(assign, $"Choose picture for {label}");
                    buttons.Children.Add(assign);
                }
                if (overrides.TryGetValue(id, out var assigned))
                {
                    details.Children.Add(PicturePath(assigned.Path));
                    var reset = ActionButton("Use default", () =>
                    {
                        overrides.Remove(id);
                        dirty = true;
                        Assignments();
                        DrawPreview();
                        return Task.CompletedTask;
                    });
                    AutomationProperties.SetName(reset, $"Use default picture for {label}");
                    buttons.Children.Add(reset);
                }
                else details.Children.Add(Caption("Using default picture"));
                entries.Add(RustyUi.Inset(Stack(details, buttons)));
            }
            assignments.Children.Add(RustyUi.Tiles(entries, 293, 3));
        }
        Assignments();
        studio.Children.Add(assignments);
        var rule = profile?.Rule;
        var enabled = new CheckBox { Content = "Include in weekly schedule", IsChecked = rule?.Enabled ?? false };
        string[] abbreviations = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
        var days = abbreviations.Select((day, i) => new Microsoft.UI.Xaml.Controls.Primitives.ToggleButton
        {
            Content = day, Padding = new(6, 3, 6, 3), MinWidth = 32, IsChecked = rule?.Days[i] ?? true
        }).ToArray();
        var start = new TimePicker { Header = "Local start", Time = TimeSpan.FromMinutes(rule?.Start ?? 480), ClockIdentifier = "24HourClock" };
        var end = new TimePicker { Header = "Local end", Time = TimeSpan.FromMinutes(rule?.End ?? 1080), ClockIdentifier = "24HourClock" };
        var power = Choose("Power", rule?.Power ?? "Any", "Any", "Plugged", "Battery");
        string setupName = rule?.Setup.ValueKind == JsonValueKind.String ? rule.Setup.ToString() : "Any";
        var setup = Choose("Displays", setupName, "Any", "Single", "Multiple");
        var ids = screens.Select(s => s.Id).ToList();
        string? connected = rule?.Setup.ValueKind == JsonValueKind.Object ? rule.Setup.GetProperty("Connected").GetString() : null;
        if (connected != null && !ids.Contains(connected)) ids.Add(connected);
        for (int i = 0; i < ids.Count; i++)
        {
            setup.Items.Add(i < screens.Length ? $"Display {i + 1} connected" : "Saved display offline");
            if (ids[i] == connected) setup.SelectedIndex = i + 3;
        }
        foreach (var button in days) button.Click += (_, _) => dirty = true;
        start.TimeChanged += (_, _) => dirty = true;
        end.TimeChanged += (_, _) => dirty = true;
        power.SelectionChanged += (_, _) => dirty = true;
        setup.SelectionChanged += (_, _) => dirty = true;
        var options = Stack(enabled, Lines(Caption("Start days"), RustyUi.Toolbar(days)),
            RustyUi.Pair(start, end, 510), SceneText("An end before the start crosses midnight. Equal times mean 24 hours."),
            RustyUi.Pair(power, setup, 448));
        var weeklyRule = new Expander { Content = options, HorizontalAlignment = HorizontalAlignment.Stretch,
            HorizontalContentAlignment = HorizontalAlignment.Stretch };
        void RuleHeader() => weeklyRule.Header = enabled.IsChecked == true ? "Weekly rule · Enabled" : "Weekly rule · Off";
        RuleHeader();
        enabled.Click += (_, _) => { dirty = true; RuleHeader(); };
        studio.Children.Add(weeklyRule);
        snapshotDraft = () =>
        {
            object condition = setup.SelectedIndex < 3 ? (string)setup.SelectedItem : new { Connected = ids[setup.SelectedIndex - 3] };
            return new Scene(name.Text, baseline, new(overrides), (string)layout.SelectedItem,
                [color.Color.R, color.Color.G, color.Color.B],
                new Rule(enabled.IsChecked == true, days.Select(d => d.IsChecked == true).ToArray(),
                    (int)start.Time.TotalMinutes, (int)end.Time.TotalMinutes,
                    power.SelectedIndex == 0 ? null : (string)power.SelectedItem, JsonSerializer.SerializeToElement(condition)));
        };
        saveScene = async () =>
        {
            if (saved != null && !await ConfirmAsync("Update saved scene?", $"Replace the settings for {saved.Name}? This won't change Windows.", "Update")) return;
            var value = snapshotDraft();
            var scene = JsonSerializer.SerializeToElement(value, WriteScene);
            await Load(await CallAsync(new { op = "save", revision, name = saved?.Name, scene }), selected: value.Name.Trim());
            Notify("Scene saved. Choose Apply to review it before changing Windows.", InfoBarSeverity.Success);
        };
        actions.Children.Add(ActionButton("Save scene", () => Work(saveScene), true));
        if (saved != null)
        {
            actions.Children.Add(ActionButton("Apply saved…", () => Work(() => Apply(saved.Name))));
            actions.Children.Add(ActionButton("Delete…", () => Work(async () =>
            {
                if (await ConfirmAsync("Delete scene?", $"Remove {saved.Name}, its rule and any unsaved edits? Image files and Windows remain unchanged.", "Delete"))
                    await Load(await CallAsync(new { op = "remove", revision, name = saved.Name }));
            })));
        }
    }

    private void Render(Canvas canvas, Screen[] screens, string layout, Color color, Photo? baseline, Dictionary<string, Photo> overrides, Action<int> select)
    {
        canvas.Children.Clear();
        if (canvas.ActualWidth <= 4 || screens.Length == 0) return;
        int left = screens.Min(s => s.X), top = screens.Min(s => s.Y);
        int width = screens.Max(s => s.X + s.Width) - left, height = screens.Max(s => s.Y + s.Height) - top;
        double scale = Math.Min(canvas.ActualWidth / Math.Max(width, 1), canvas.Height / Math.Max(height, 1));
        for (int i = 0; i < screens.Length; i++)
        {
            var s = screens[i];
            double w = Math.Max(1, s.Width * scale - 3), h = Math.Max(1, s.Height * scale - 3);
            var frame = new Canvas
            {
                Width = w, Height = h, Background = new SolidColorBrush(color),
                Clip = new RectangleGeometry { Rect = new Rect(0, 0, w, h) }
            };
            int index = i;
            frame.Tapped += (_, _) => select(index);
            string screenName = $"Display {index + 1} · {s.Width} × {s.Height}";
            AutomationProperties.SetName(frame, screenName);
            ToolTipService.SetToolTip(frame, $"{screenName}\nChoose this display for your next picture");
            if ((overrides.GetValueOrDefault(s.Id) ?? baseline) is Photo photo && thumbnails.TryGetValue(photo, out var image))
            {
                double factor = layout switch
                {
                    "Fill" => Math.Max(w / image.Width, h / image.Height),
                    "Fit" => Math.Min(w / image.Width, h / image.Height),
                    _ => scale
                };
                var picture = new Image
                {
                    Source = image.Image, Stretch = Stretch.Fill,
                    Width = layout == "Stretch" ? w : image.Width * factor,
                    Height = layout == "Stretch" ? h : image.Height * factor
                };
                Canvas.SetLeft(picture, (w - picture.Width) / 2);
                Canvas.SetTop(picture, (h - picture.Height) / 2);
                frame.Children.Add(picture);
            }
            var badge = RustyUi.Badge($"{i + 1}");
            Canvas.SetLeft(badge, 5);
            Canvas.SetTop(badge, 5);
            frame.Children.Add(badge);
            if (s.Id == displayTarget) frame.Children.Add(new Border
            {
                Width = w, Height = h, BorderThickness = new(3),
                BorderBrush = (Brush)Application.Current.Resources["PreviewAccent"]
            });
            Canvas.SetLeft(frame, (canvas.ActualWidth - width * scale) / 2 + (s.X - left) * scale);
            Canvas.SetTop(frame, (canvas.Height - height * scale) / 2 + (s.Y - top) * scale);
            canvas.Children.Add(frame);
        }
    }

    private static string Describe(Desktop goal) =>
        $"{goal.Style}  ·  #{goal.Color[0]:X2}{goal.Color[1]:X2}{goal.Color[2]:X2}\n" +
        string.Join("\n", goal.Screens.Select((s, i) => $"Display {i + 1} · {s.Width} × {s.Height}\n{s.Wallpaper}"));

    private async Task Apply(string? name)
    {
        if (!await Discard()) return;
        var review = await CallAsync(new { op = "prepare", revision, name, restore = name == null });
        revision = review.GetProperty("revision").GetInt64();
        var goal = review.GetProperty("desired").Deserialize<Desktop>(SceneJson)
            ?? throw new InvalidOperationException("Refresh to review the display layout.");
        if (review.GetProperty("same").GetBoolean())
        {
            await CallAsync(new { op = "cancel", revision });
            Notify("This wallpaper is already in place.");
            return;
        }
        string note = name == null ? "Restore the previous static wallpaper on all displays." :
            "Replace the recovery point, then change all connected displays. Do not apply over Spotlight.";
        if (!await ConfirmAsync(name == null ? "Restore wallpapers?" : $"Apply {name}?",
                $"{Describe(goal)}\n\n{note}", name == null ? "Restore" : "Apply"))
        {
            await CallAsync(new { op = "cancel", revision });
            return;
        }
        await Load(await CallAsync(new { op = "apply", revision }), selected: name);
        Notify("Windows confirmed the wallpaper change.", InfoBarSeverity.Success);
    }

    private void DrawSchedule(SceneData data)
    {
        weekly.Children.Clear();
        var control = scheduleRunning ? ActionButton("Pause schedule", PauseSchedule, true) :
            ActionButton("Start schedule…", () => Work(StartSchedule), true);
        bool enabled = data.Profiles.Any(p => p.Rule.Enabled);
        control.IsEnabled = scheduleRunning || enabled;
        var session = Stack(Heading(scheduleRunning ? "Schedule on · this session" : "Schedule paused"), control);
        if (!enabled) session.Children.Add(SceneText("Enable a weekly rule in Studio and save the scene before starting."));
        session.Children.Add(SceneText("Checks run about every 15 seconds " +
            (scheduleRunning && allowBackground ? "while Scenes is open." : "in the foreground, unless you explicitly allow background checks.") +
            " Returning to Scenes evaluates the current time, not missed changes. No match keeps your current wallpaper."));
        if (data.Blocked != null) session.Children.Add(Wrap(data.Blocked));
        if (data.Schedule is not { } schedule)
        {
            if (data.Blocked == null) session.Children.Add(Wrap("Windows context is unavailable."));
            weekly.Children.Add(Card(session));
            return;
        }
        session.Children.Insert(1, Lines(SceneText($"{schedule.Time}  ·  {schedule.Power ?? "Unknown power"}"),
            Wrap($"Current match: {schedule.Winner ?? "Keep current wallpaper"}")));
        var timeline = Stack(Heading("Upcoming changes"));
        static Grid TransitionRow(string time, string name, bool header = false) =>
            RustyUi.Cells((RustyUi.Cell(time, true, header), 1), (header ? SceneText(name) : Wrap(name), 2.25));
        if (schedule.Changes.Length > 0) timeline.Children.Add(TransitionRow("Local time", "Scene", true));
        foreach (var entry in schedule.Changes)
            timeline.Children.Add(TransitionRow(entry.Time, entry.Name ?? "Keep current wallpaper"));
        if (schedule.Changes.Length == 0) timeline.Children.Add(SceneText("No transitions this week for the current display and power conditions."));
        weekly.Children.Add(RustyUi.Pair(Card(session), Card(timeline), 700));
        if (data.Profiles.Length == 0)
        {
            weekly.Children.Add(RustyUi.Empty("\uE787", "No saved scenes", "Create a scene in Studio to set its days, time, power and display conditions."));
            return;
        }
        weekly.Children.Add(Lines(Heading("Rule priority"), SceneText("The first matching rule wins. Manual scenes never run automatically.")));
        for (int i = 0; i < data.Profiles.Length; i++)
        {
            var profile = data.Profiles[i];
            string name = profile.Name;
            string match = !schedule.Matches[i] ? "" : schedule.Winner == name ? " · Matches now" : " · Lower priority";
            var order = RustyUi.Cell($"{i + 1}", true, true);
            order.Width = 22;
            var rule = Row(order, Lines(SceneText(name + match, true), SceneText(schedule.Rules[i])),
                ColorChip(SceneColor(profile.Color)));
            if (scheduleRunning)
            {
                weekly.Children.Add(Card(rule));
                continue;
            }
            var actions = RustyUi.Toolbar(ActionButton("View in Studio", () => Work(async () =>
            {
                if (!await Discard()) return;
                GoTo(0);
                await OpenScene(profile);
            })), ActionButton("Apply…", () => Work(() => Apply(name))));
            async Task Move(string op)
            {
                if (dirty) throw new InvalidOperationException("Save or discard the Studio draft before reordering scenes.");
                await Load(await CallAsync(new { op, name, revision }));
            }
            var up = IconButton("\uE74A", $"Move {name} up");
            var down = IconButton("\uE74B", $"Move {name} down");
            up.IsEnabled = i > 0;
            down.IsEnabled = i < data.Profiles.Length - 1;
            up.Click += async (_, _) => await GuardAsync(() => Work(() => Move("up")));
            down.Click += async (_, _) => await GuardAsync(() => Work(() => Move("down")));
            actions.Children.Add(up);
            actions.Children.Add(down);
            actions.VerticalAlignment = VerticalAlignment.Center;
            weekly.Children.Add(Card(RustyUi.Pair(rule, actions, 705, 1.14)));
        }
    }
}
