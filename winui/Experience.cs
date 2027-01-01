using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using System.Text.Json;
using Windows.ApplicationModel.DataTransfer;
using Windows.System;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private sealed record Snapshot(string Id, string Name, string Label, string Date, int[] Counts, int Warnings);

    private Snapshot[] _cards = [];
    private Snapshot[] _matches = [];
    private Snapshot? _selected;
    private bool _busy, _pending, _capturing, _stopping, _full;
    private string? _captureDraft;
    private readonly Dictionary<string, string> _renameDrafts = [];
    private readonly List<(StackPanel Panel, ProgressBar Bar, TextBlock Label)> _progress = [];
    private readonly TextBox _librarySearch = new() { PlaceholderText = "Find by name or date" };
    private readonly SnapshotList _library = new();
    private readonly ScrollViewer _details = new();
    private readonly Border _libraryEmpty = new();
    private readonly Border _libraryRecords = new();
    private readonly TextBlock _libraryStatus = Note("");
    private readonly Expander _issues = new() { HorizontalAlignment = HorizontalAlignment.Stretch, Visibility = Visibility.Collapsed };
    private readonly TextBox _name = new() { Header = "Snapshot name", MaxLength = 160 };
    private readonly TextBlock _nameHint = Note("");
    private readonly StackPanel _captureIntro = Stack();
    private readonly StackPanel _review = Stack();
    private readonly Button _cancel = new() { Content = "Cancel capture", Visibility = Visibility.Collapsed };
    private readonly Browser _comparison = new(true);
    private readonly Browser _inventory = new(false);

    private static StackPanel Stack(params UIElement[] children)
    {
        var panel = new StackPanel { Spacing = 10 };
        foreach (var child in children) panel.Children.Add(child);
        return panel;
    }

    private static TextBlock Note(string text)
    {
        var note = Caption(text);
        note.TextWrapping = TextWrapping.Wrap;
        note.TextTrimming = TextTrimming.None;
        note.IsTextSelectionEnabled = true;
        return note;
    }

    private static TextBlock TitleText(string text)
    {
        var title = Heading(text);
        title.TextWrapping = TextWrapping.Wrap;
        title.TextTrimming = TextTrimming.None;
        title.IsTextSelectionEnabled = true;
        return title;
    }

    private static Grid SnapshotCounts(int[] counts)
    {
        string[] labels = ["Software", "Updates", "Drivers", "Startup"];
        return RustyUi.Tiles(labels.Select((label, i) => RustyUi.Cells(
            (RustyUi.Cell(label, muted: true), 1.1), (RustyUi.Cell(counts[i].ToString("N0"), true), 1))), 148, 4);
    }

    private sealed partial class SnapshotList : ListView
    {
        private sealed record Entry(Snapshot Snapshot, string Role);

        public void Show(Snapshot[] snapshots, string? a, string? b) =>
            ItemsSource = snapshots.Select(s => new Entry(s, s.Id == a ? s.Id == b ? "A + B" : "A" : s.Id == b ? "B" : "")).ToArray();

        protected override void PrepareContainerForItemOverride(DependencyObject element, object item)
        {
            base.PrepareContainerForItemOverride(element, item);
            if (element is not ListViewItem container || item is not Entry entry) return;
            var card = entry.Snapshot;
            string status = card.Warnings == 0 ? "All sources read" : $"{card.Warnings} limited sources";
            var identity = Stack(RustyUi.Cell(card.Name), RustyUi.Cell(card.Date, muted: true));
            var counts = Stack(RustyUi.Cell($"{card.Counts.Sum():N0} items", true), RustyUi.Cell(status, true, true));
            identity.Spacing = counts.Spacing = 3;
            FrameworkElement role = entry.Role.Length > 0 ? RustyUi.Badge(entry.Role) : new Grid();
            container.Content = RustyUi.Cells((identity, 1.75), (counts, 1.15), (role, .5));
            var description = $"{entry.Role} {card.Label}   •   {card.Counts.Sum():N0} items   •   {status}";
            AutomationProperties.SetName(container, description);
            ToolTipService.SetToolTip(container, description);
        }
    }

    private static ScrollViewer Workspace(FrameworkElement header, FrameworkElement content, ListView list, ScrollViewer details)
    {
        var page = new ScrollViewer { Content = Stack(header, content) };
        list.ItemContainerStyle = StyleFor("ResultItem");
        list.MaxHeight = 400;
        void Fit()
        {
            double room = Math.Clamp(page.ActualHeight - header.ActualHeight - 12, 320, 960);
            list.MaxHeight = room - 32;
            details.MaxHeight = page.ActualWidth >= 790 ? room : double.PositiveInfinity;
        }
        page.SizeChanged += (_, _) => Fit();
        header.SizeChanged += (_, _) => Fit();
        return page;
    }

    private static TextBlock Body(string text) => new()
    {
        Text = text, TextWrapping = TextWrapping.Wrap, IsTextSelectionEnabled = true
    };

    private StackPanel Progress()
    {
        var bar = new ProgressBar();
        var label = Note("");
        var panel = Stack(label, bar);
        panel.Visibility = Visibility.Collapsed;
        _progress.Add((panel, bar, label));
        return panel;
    }

    private void ShowProgress(string? text)
    {
        foreach (var (panel, bar, label) in _progress)
        {
            panel.Visibility = ShowIf(text != null);
            bar.IsIndeterminate = text != null;
            label.Text = text ?? "";
            AutomationProperties.SetName(bar, label.Text);
        }
    }

    private async Task Run(string message, Func<Task> task)
    {
        if (_busy) { Notify("Wait for the current operation to finish."); return; }
        _busy = true;
        _comparison.A.IsEnabled = _comparison.B.IsEnabled = _inventory.B.IsEnabled = false;
        ShowProgress(message);
        try { await task(); }
        finally
        {
            _comparison.A.IsEnabled = _comparison.B.IsEnabled = _inventory.B.IsEnabled = true;
            _busy = false;
            ShowProgress(null);
        }
    }

    private void BuildPages()
    {
        BuildLibrary();
        BuildBrowser(_comparison);
        BuildBrowser(_inventory);
        BuildCapture();
        AddPage("Guide", "\uE946", new ScrollViewer { Content = Stack(
            RustyUi.Pair(Card(Stack(Heading("Compare two points in time"),
                Body("Capture before making a change. Inspect coverage, save, repeat after the change and use Compare latest two. For a different pair, use A and B in Library. Compare the same PC and account; Drift cannot verify their identity."),
                RustyUi.Toolbar(ActionButton("Library", () => { GoTo(0); return Task.CompletedTask; }), ActionButton("Capture", () => { GoTo(3); return Task.CompletedTask; })))),
            Card(Stack(Heading("What the inventory measures"),
                Body("Software uses visible desktop Uninstall registrations, not portable apps or the complete Store catalog. QFE is not the complete update history. Driver data comes from signed-driver inventory."),
                Body("Startup records selected Run names and approval hints, not commands, services or scheduled tasks. Dates are supplied by Windows. Captures are sequential, not an atomic image."))), 700),
            RustyUi.Pair(Card(Stack(Heading("Interpreting changes"),
                Body("Items match by fingerprint within a source. In a complete software source, a unique name and publisher can also link a replacement registration. Verify those matches. Missing entries on a partial side stay unverified."),
                Body("Category totals include every row before filtering. Select a category or provider to see its records. All changes CSV includes changed and unverified fields regardless of filters; it cannot be imported."))),
            Card(Stack(Heading("Privacy and recovery"),
                Body("Snapshots are unencrypted and can identify software, devices, versions and dates. Export private JSON backups. Refresh after external file changes. Inaccessible files are left untouched. Delete only removes the confirmed local copy. Drift cannot roll back system changes."),
                Note("Ctrl+N capture   •   Ctrl+O import   •   Ctrl+E export   •   F5 refresh Library   •   Ctrl+F search   •   Ctrl+1–5 views"))), 700)) });
        ReceivePathsAsync = inputs => _busy || _pending
            ? throw new InvalidOperationException("Finish the active operation or save or discard your pending snapshot before importing.")
            : Import(inputs);
        CanClosePreviewAsync = async () =>
        {
            if (_busy)
            {
                Notify(_capturing ? "Cancel on Capture or wait for inventory to finish." : "Wait for the operation to finish.");
                return false;
            }
            if (!_pending && _renameDrafts.Count == 0) return true;
            return await ConfirmAsync("Discard unsaved changes?",
                "Any unsaved snapshot preview and pending name edits will be lost. Saved snapshots and imported files will stay unchanged.", "Discard");
        };
        AddAccelerator(VirtualKey.N, VirtualKeyModifiers.Control, () =>
        {
            GoTo(3);
            _name.Focus(FocusState.Keyboard);
            _name.SelectAll();
        });
        AddAccelerator(VirtualKey.O, VirtualKeyModifiers.Control, async () => await GuardAsync(() => Import(null)));
        AddAccelerator(VirtualKey.F5, VirtualKeyModifiers.None, async () =>
        {
            if (_busy) { Notify("Wait for the current operation to finish."); return; }
            GoTo(0);
            await GuardAsync(Refresh);
        });
        AddAccelerator(VirtualKey.F, VirtualKeyModifiers.Control, () =>
        {
            var browser = hostIndex switch { 1 => _comparison, 2 => _inventory, _ => null };
            if (browser != null && browser.Overview.ValueKind == JsonValueKind.Object) browser.Mode.SelectedIndex = 0;
            else if (hostIndex is not (0 or 3)) GoTo(0);
            var box = hostIndex switch { 0 => _librarySearch, 1 => _comparison.Query, 2 => _inventory.Query, _ => _name };
            box.Focus(FocusState.Keyboard);
            box.SelectAll();
        });
        AddAccelerator(VirtualKey.E, VirtualKeyModifiers.Control, async () => await GuardAsync(() => hostIndex switch
        {
            0 when _selected != null => Export(_selected.Id, _selected.Name),
            1 => ExportBrowser(_comparison),
            2 => ExportBrowser(_inventory),
            _ => Task.CompletedTask
        }));
        Root.AllowDrop = true;
        Root.DragOver += (_, args) =>
        {
            if (!_busy && !_pending && args.DataView.Contains(StandardDataFormats.StorageItems))
                args.AcceptedOperation = DataPackageOperation.Copy;
        };
        Root.Drop += async (_, args) =>
        {
            if (!args.DataView.Contains(StandardDataFormats.StorageItems)) return;
            var deferral = args.GetDeferral();
            try
            {
                await GuardAsync(async () =>
                {
                    var files = await args.DataView.GetStorageItemsAsync();
                    await Import(files.Select(item => item.Path).ToArray());
                });
            }
            finally { deferral.Complete(); }
        };
    }

    private Task Refresh() => Run("Checking saved snapshots…", async () =>
        SetCatalog(await CallAsync(new { op = "refresh" })));

    private void SetCatalog(JsonElement report, bool saved = false)
    {
        string? oldA = _cards.ElementAtOrDefault(_comparison.A.SelectedIndex)?.Id;
        string? oldB = _cards.ElementAtOrDefault(_comparison.B.SelectedIndex)?.Id;
        string? oldInventory = _cards.ElementAtOrDefault(_inventory.B.SelectedIndex)?.Id;
        _cards = report.GetProperty("cards").EnumerateArray().Select(c => new Snapshot(
            c.GetProperty("id").ToString(), c.GetProperty("name").ToString(),
            c.GetProperty("label").ToString(), c.GetProperty("date").ToString(),
            c.GetProperty("counts").EnumerateArray().Select(x => x.GetInt32()).ToArray(),
            c.GetProperty("warnings").GetInt32())).ToArray();
        var issues = report.GetProperty("issues").EnumerateArray().Select(i => i.ToString()).ToArray();
        _issues.Header = $"{issues.Length} library issues • Unreadable files were left untouched";
        _issues.Content = new ScrollViewer { MaxHeight = 120, Content = Body(string.Join("\n", issues)) };
        _issues.Visibility = ShowIf(issues.Length != 0);
        _full = report.GetProperty("full").GetBoolean();
        CheckName();
        string? selected = report.GetProperty("selected").GetString();
        string[] choices = _cards.Select(c => c.Label).ToArray();
        int Find(string? id) => Array.FindIndex(_cards, c => c.Id == id);
        foreach (var missing in _renameDrafts.Keys.Where(key => Find(key) < 0).ToArray()) _renameDrafts.Remove(missing);
        int target = Math.Max(0, Find(saved ? selected : oldB));
        int baseline = saved ? -1 : Find(oldA);
        if (baseline < 0 || baseline == target) baseline = target + 1 < choices.Length ? target + 1 : 0;
        _inventory.Reset(choices, Math.Max(0, Find(selected ?? oldInventory)), -1);
        _comparison.Reset(choices, target, baseline);
        if (selected != null) _librarySearch.Text = "";
        ShowLibrary(selected ?? _selected?.Id);
    }

    private void BuildLibrary()
    {
        AutomationProperties.SetName(_librarySearch, "Search saved snapshots by name or date");
        AutomationProperties.SetName(_library, "Saved snapshots, newest first");
        _librarySearch.TextChanged += (_, _) => ShowLibrary(_selected?.Id);
        _librarySearch.KeyDown += (_, args) => { if (args.Key == VirtualKey.Escape) _librarySearch.Text = ""; };
        _library.SelectionChanged += (_, _) =>
        {
            int index = _library.SelectedIndex;
            _selected = index >= 0 && index < _matches.Length ? _matches[index] : null;
            if (_selected is { } card) LibraryDetails(card);
        };
        var latest = ActionButton("Compare latest two", () =>
        {
            if (_cards.Length < 2) { Notify("Save or import two snapshots to compare them."); return Task.CompletedTask; }
            if (_busy) return Task.CompletedTask;
            _comparison.A.SelectedIndex = 1;
            _comparison.B.SelectedIndex = 0;
            return OpenBrowser(_comparison);
        });
        var clear = IconButton("\uE711", "Clear library search");
        clear.Click += (_, _) => _librarySearch.Text = "";
        var search = Row(new FontIcon { Glyph = "\uE721", FontSize = 15 }, _librarySearch, clear);
        var tools = Stack(Progress(), _issues, Card(Stack(Row(new Grid(), search, latest), _libraryStatus)));
        var commands = RustyUi.Toolbar(ActionButton("Refresh", Refresh), ActionButton("Import…", () => Import(null)),
            ActionButton("Capture", () => { GoTo(3); return Task.CompletedTask; }, true));
        bool loaded = false;
        _libraryRecords.Child = RustyUi.Pair(Card(_library), _details, 790);
        _libraryRecords.Visibility = _libraryEmpty.Visibility = Visibility.Collapsed;
        AddPage("Library", "\uE8B7", Workspace(tools, Stack(_libraryEmpty, _libraryRecords), _library, _details), async () =>
        {
            if (loaded) { ShowLibrary(_selected?.Id); return; }
            await Refresh();
            loaded = true;
        }, commands);
    }

    private void ShowLibrary(string? selection)
    {
        _matches = _cards.Where(c => c.Label.Contains(_librarySearch.Text.Trim(), StringComparison.OrdinalIgnoreCase)).ToArray();
        _libraryRecords.Visibility = ShowIf(_matches.Length > 0);
        _libraryEmpty.Visibility = ShowIf(_matches.Length == 0);
        string? a = _cards.ElementAtOrDefault(_comparison.A.SelectedIndex)?.Id;
        string? b = _cards.ElementAtOrDefault(_comparison.B.SelectedIndex)?.Id;
        _library.Show(_matches, a, b);
        _libraryStatus.Text = $"{_matches.Length:N0} of {_cards.Length:N0} snapshots   •   Newest first   •   Refresh checks the local library only";
        if (_matches.Length == 0)
        {
            _selected = null;
            _details.Content = null;
            _libraryEmpty.Child = _cards.Length == 0
                ? Stack(RustyUi.Empty("\uE8B7", "Start with a baseline",
                    "Capture before an installation or update, then again afterwards to compare software, drivers, updates and startup entries."),
                    RustyUi.Toolbar(ActionButton("Capture a baseline", () => { GoTo(3); return Task.CompletedTask; }, true),
                        ActionButton("Import JSON…", () => Import(null))),
                    Note("Nothing is scanned automatically. You can also drop one Drift JSON file to review it without modifying the original."))
                : RustyUi.Empty("\uE721", "No matching snapshots", "Try a different name or date, or clear your search.");
            return;
        }
        _library.SelectedIndex = Math.Max(0, Array.FindIndex(_matches, c => c.Id == selection));
        if (selection != null) _library.ScrollIntoView(_library.SelectedItem);
    }

    private void LibraryDetails(Snapshot snapshot)
    {
        int index = Array.IndexOf(_cards, snapshot);
        var name = new TextBox { Header = "Saved name", Text = _renameDrafts.GetValueOrDefault(snapshot.Id, snapshot.Name), MaxLength = 160 };
        var nameHint = Note("");
        void EditName()
        {
            if (name.Text == snapshot.Name) _renameDrafts.Remove(snapshot.Id);
            else _renameDrafts[snapshot.Id] = name.Text;
            nameHint.Text = NameWarning(name.Text, snapshot.Id);
            nameHint.Visibility = ShowIf(nameHint.Text.Length > 0);
        }
        name.TextChanged += (_, _) => EditName();
        EditName();
        var info = Stack(TitleText(snapshot.Name), Note(snapshot.Date),
            RustyUi.Inset(SnapshotCounts(snapshot.Counts)),
            Note(snapshot.Warnings > 0 ? $"{snapshot.Warnings} sources have limited coverage." : "All eight sources were read."));
        Task Assign(bool baseline)
        {
            if (_busy) return Task.CompletedTask;
            (baseline ? _comparison.A : _comparison.B).SelectedIndex = index;
            ShowLibrary(snapshot.Id);
            Notify($"{snapshot.Name} set as {(baseline ? "baseline A" : "target B")}. Open Compare to review the pair.");
            return Task.CompletedTask;
        }
        info.Children.Add(RustyUi.Toolbar(ActionButton("Inspect", () =>
        {
            if (_busy) return Task.CompletedTask;
            _inventory.B.SelectedIndex = index;
            return OpenBrowser(_inventory);
        }, true), ActionButton("Export JSON…", () => Export(snapshot.Id, snapshot.Name)),
            ActionButton("Use as A", () => Assign(true)), ActionButton("Use as B", () => Assign(false))));
        var edits = RustyUi.Toolbar(ActionButton("Rename", () => Run("Checking the saved copy…", async () =>
        {
            if (name.Text == snapshot.Name) { Notify("Enter a different name."); return; }
            var catalog = await CallAsync(new { op = "rename", id = snapshot.Id, name = name.Text });
            _renameDrafts.Remove(snapshot.Id);
            SetCatalog(catalog);
            Notify("Saved the new name.", InfoBarSeverity.Success);
        })), ActionButton("Reset name", () => { name.Text = snapshot.Name; return Task.CompletedTask; }),
        ActionButton("Delete…", () => Run("Checking the saved copy…", async () =>
        {
            if (!await ConfirmAsync("Delete this snapshot permanently?",
                $"{snapshot.Label}\n\nOnly the local copy will be removed. Export it first if you might need it. Programs, settings and imported files are not affected.", "Delete permanently")) return;
            SetCatalog(await CallAsync(new { op = "delete", id = snapshot.Id, confirmed = true }));
            Notify("Deleted the local snapshot.", InfoBarSeverity.Success);
        })));
        info.Children.Add(Stack(name, nameHint, edits));
        _details.Content = Card(info);
        _details.ChangeView(null, 0, null, true);
    }

    private Task Export(string? id, string label) => Run("Preparing an export…", async () =>
    {
        string? folder = await OpenFolderAsync();
        if (folder is null) return;
        bool changes = id is null;
        string format = changes ? "changes" : "snapshot";
        string extension = changes ? "csv" : "json";
        string path = Path.Combine(folder, $"Drift-{format}-{DateTime.Now:yyyyMMdd-HHmmss}.{extension}");
        string scope = changes ? "Includes all changed and unverified fields, even when filtered." : "Includes every source, label and stable fingerprint.";
        if (!await ConfirmAsync($"Export {format}?",
            $"{label}\n{scope} Names, devices, dates and versions may be sensitive. Keep the file private.\n\nNew file: {path}", "Save new file")) return;
        await CallAsync(new { op = changes ? "csv" : "export", id, path, confirmed = true });
        Notify($"Saved {path}", InfoBarSeverity.Success);
    });

    private static string SuggestedName() => $"Snapshot {DateTime.UtcNow:yyyy-MM-dd HHmmss} UTC";

    private string NameWarning(string value, string? except = null)
    {
        string proposed = value.Trim();
        if (proposed.Length == 0 || proposed.EnumerateRunes().Count() > 80 || proposed.Any(char.IsControl))
            return "Use a name with 1–80 characters and no line breaks.";
        if (_cards.Any(c => c.Id != except && string.Equals(c.Name, proposed, StringComparison.OrdinalIgnoreCase)))
            return "This name is in Library. Choose a different name.";
        return except == null && _full ? "Library is full. Export and remove an older snapshot before saving." : "";
    }

    private void CheckName()
    {
        _nameHint.Text = NameWarning(_name.Text);
        _nameHint.Visibility = ShowIf(_nameHint.Text.Length > 0);
    }

    private void BuildCapture()
    {
        _name.Text = SuggestedName();
        _name.TextChanged += (_, _) => CheckName();
        CheckName();
        _cancel.Click += async (_, _) => await GuardAsync(async () =>
        {
            if (!_capturing || _stopping) return;
            _stopping = true;
            ShowProgress("Stopping inventory…");
            await CallAsync(new { op = "cancel" });
        });
        _captureIntro.Children.Add(RustyUi.Pair(Card(Stack(Heading("Read this PC once"),
            Body("Read visible uninstall registrations, Windows QFE updates, signed-driver inventory, selected Run names and approval markers. Windows PowerShell runs fixed local queries without a profile."),
            Note("Startup commands, product keys and device serials are not requested as fields. Identifiers are hashed, not anonymous. Review coverage before saving."),
            RustyUi.Toolbar(ActionButton("Start capture", Capture, true), ActionButton("Import JSON…", () => Import(null))))),
            Card(Stack(Heading("Local library"),
                Body(@"Saved copies are unencrypted under %LOCALAPPDATA%\Rusty\Drift.WinUI\snapshots. Keep names private. This library is separate from your classic snapshots."),
                Note("Up to 512 snapshots • 24 MiB and 20,000 entries each. Drop one Drift JSON file to review it."))), 710, 1.1));
        AddPage("Capture", "\uE8AB", new ScrollViewer { Content = Stack(Progress(), _cancel, Card(Stack(_name, _nameHint)), _captureIntro, _review) });
    }

    private Task Capture() => Run("Starting inventory…", async () =>
    {
        await CallAsync(new { op = "capture", name = _name.Text });
        _name.IsEnabled = false;
        _capturing = true;
        _cancel.Visibility = Visibility.Visible;
        _captureIntro.Visibility = Visibility.Collapsed;
        try
        {
            while (true)
            {
                await Task.Delay(250);
                var response = await CallAsync(new { op = "progress" });
                if (response.GetProperty("running").GetBoolean())
                {
                    if (!_stopping) ShowProgress(response.GetProperty("phase").ToString());
                    continue;
                }
                if (response.GetProperty("cancelled").GetBoolean()) Notify("Capture cancelled. Nothing was saved.");
                else Review(response.GetProperty("preview"), false);
                return;
            }
        }
        finally
        {
            _cancel.Visibility = Visibility.Collapsed;
            _capturing = _stopping = false;
            _name.IsEnabled = true;
            _captureIntro.Visibility = ShowIf(!_pending);
        }
    });

    private Task Import(string[]? inputs) => Run("Checking the snapshot…", async () =>
    {
        if (_pending) { GoTo(3); Notify("Save or discard the current preview first."); return; }
        if (inputs is null)
        {
            if (await OpenFileAsync(".json") is not string path) return;
            inputs = [path];
        }
        var preview = await CallAsync(new { op = "import", inputs });
        _captureDraft = _name.Text;
        Review(preview, true);
    });

    private void Review(JsonElement preview, bool imported)
    {
        _pending = true;
        _captureIntro.Visibility = Visibility.Collapsed;
        _name.Text = preview.GetProperty("name").ToString();
        _review.Children.Clear();
        var summary = Stack(Heading(imported ? "Review imported snapshot" : "Review capture"),
            Note($"{preview.GetProperty("total").GetInt32():N0} items   •   {preview.GetProperty("date")}   •   {preview.GetProperty("warnings")} limited sources"),
            SnapshotCounts(preview.GetProperty("counts").EnumerateArray().Select(x => x.GetInt32()).ToArray()));
        if (imported) summary.Children.Add(Body("Imported data is not authenticated. Verify the name, date and source coverage. The original file will stay untouched."));
        summary.Children.Add(RustyUi.Toolbar(ActionButton(imported ? "Save a local copy" : "Save snapshot", () => Run("Saving the snapshot…", async () =>
        {
            var catalog = await CallAsync(new { op = "save", name = _name.Text });
            EndReview();
            SetCatalog(catalog, saved: true);
            GoTo(0);
            Notify("Snapshot saved in the local library.", InfoBarSeverity.Success);
            await LoadBrowser(_inventory);
            Notify("Snapshot saved. Inspect its records or use it as target B.", InfoBarSeverity.Success);
        }), true), ActionButton("Discard", () => Run("Discarding the preview…", async () =>
        {
            await CallAsync(new { op = "discard" });
            EndReview();
            Notify("Preview discarded. Nothing was saved.");
        }))));
        _review.Children.Add(Card(summary));
        _review.Children.Add(Coverage(preview));
        GoTo(3);
    }

    private void EndReview()
    {
        _pending = false;
        _review.Children.Clear();
        _captureIntro.Visibility = Visibility.Visible;
        _name.Text = _captureDraft ?? SuggestedName();
        _captureDraft = null;
    }
}
