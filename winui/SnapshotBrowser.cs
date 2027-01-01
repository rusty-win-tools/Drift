using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using System.Text.Json;
using Windows.System;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private static ComboBox Choices(string title, params string[] choices)
    {
        var box = new ComboBox
        {
            ItemsSource = choices, SelectedIndex = choices.Length == 0 ? -1 : 0,
            PlaceholderText = title, HorizontalAlignment = HorizontalAlignment.Stretch
        };
        AutomationProperties.SetName(box, title);
        return box;
    }

    private sealed class Browser(bool comparison)
    {
        public bool Comparison { get; } = comparison;
        public ComboBox A { get; } = Choices("Baseline A");
        public ComboBox B { get; } = Choices(comparison ? "Target B" : "Saved inventory");
        public ComboBox Mode { get; } = Choices("View", "Records", "Category totals", "Source coverage");
        public ComboBox Category { get; } = Choices("Category", "All categories", "Software", "Updates", "Drivers", "Startup");
        public ComboBox Status { get; } = Choices("Status", "Differences", "Confirmed", "Added", "Removed", "Changed", "Unverified", "Unchanged", "All");
        public ComboBox Source { get; } = Choices("Source", "All sources");
        public TextBox Query { get; } = new() { PlaceholderText = "Name, version, publisher or field" };
        public CheckBox Sort { get; } = new() { Content = "A–Z", MinWidth = 64 };
        public StackPanel Metrics { get; } = Stack();
        public Panel Commands { get; } = RustyUi.Toolbar();
        public StackPanel Summary { get; } = Stack();
        public TextBlock Range { get; } = Note("");
        public Button Previous { get; } = IconButton("\uE76B", "Previous records");
        public Button Next { get; } = IconButton("\uE76C", "Next records");
        public ListView List { get; } = new();
        public ScrollViewer Detail { get; } = new();
        public StackPanel Filters { get; } = Stack();
        public StackPanel Records { get; } = Stack();
        public Border Results { get; } = new();
        public StackPanel Empty { get; } = Stack();
        public Border Other { get; } = new();
        public Border Intro { get; } = new();
        public JsonElement Overview { get; set; }
        public JsonElement[] Items { get; set; } = [];
        public int Offset { get; set; }
        public string? Id { get; set; }

        public void Reset(string[] choices, int target, int baseline)
        {
            A.ItemsSource = B.ItemsSource = choices;
            B.SelectedIndex = choices.Length == 0 ? -1 : target;
            A.SelectedIndex = choices.Length < 2 ? -1 : baseline;
            Clear();
        }

        public void Clear()
        {
            Overview = default;
            Id = null;
            Items = [];
            List.Items.Clear();
            Detail.Content = Other.Child = null;
            Empty.Visibility = Results.Visibility = Visibility.Collapsed;
            Commands.Visibility = Summary.Visibility = Filters.Visibility = Records.Visibility = Other.Visibility = Visibility.Collapsed;
            Intro.Visibility = Visibility.Visible;
        }

        public void ResetFilters()
        {
            Query.Text = "";
            Category.SelectedIndex = Source.SelectedIndex = Status.SelectedIndex = 0;
            Sort.IsChecked = false;
        }
    }

    private void BuildBrowser(Browser view)
    {
        bool comparison = view.Comparison;
        var title = comparison ? "Compare" : "Inventory";
        view.A.Header = "A • Baseline";
        view.B.Header = comparison ? "B • Target" : "Saved snapshot";
        var buttons = RustyUi.Toolbar();
        buttons.VerticalAlignment = VerticalAlignment.Bottom;
        if (comparison)
        {
            buttons.Children.Add(ActionButton("Swap", () =>
            {
                if (!_busy) (view.A.SelectedIndex, view.B.SelectedIndex) = (view.B.SelectedIndex, view.A.SelectedIndex);
                return Task.CompletedTask;
            }));
        }
        else
        {
            buttons.Children.Add(ActionButton("Use as target B", () =>
            {
                if (_busy) return Task.CompletedTask;
                int target = view.B.SelectedIndex;
                if (target < 0 || _cards.Length < 2)
                {
                    Notify("Save or import two snapshots before comparing.");
                    return Task.CompletedTask;
                }
                _comparison.B.SelectedIndex = target;
                if (_comparison.A.SelectedIndex == target || _comparison.A.SelectedIndex < 0)
                    _comparison.A.SelectedIndex = target + 1 < _cards.Length ? target + 1 : 0;
                GoTo(1);
                return Task.CompletedTask;
            }));
        }
        buttons.Children.Add(ActionButton(comparison ? "Compare A → B" : "Inspect", () => OpenBrowser(view), true));
        var choices = Row(new Grid(), comparison ? RustyUi.Pair(view.A, view.B, 510) : view.B, buttons);
        view.A.SelectionChanged += (_, _) => view.Clear();
        view.B.SelectionChanged += (_, _) => view.Clear();
        view.Commands.Children.Add(ActionButton(comparison ? "All changes CSV…" : "Export JSON…", () => ExportBrowser(view)));
        view.Intro.Child = Stack(RustyUi.Empty(comparison ? "\uE8AB" : "\uE9F9",
            comparison ? "Compare two points in time" : "Explore a saved snapshot", comparison
                ? "Use an earlier snapshot as A and a later snapshot as B. Compare the same PC and account; Drift cannot verify their origin. Check coverage before interpreting missing items."
                : "Select a saved snapshot to inspect software, updates, drivers and startup entries. This does not read the current PC."),
            RustyUi.Toolbar(ActionButton("Library", () => { GoTo(0); return Task.CompletedTask; }),
                ActionButton("Capture", () => { GoTo(3); return Task.CompletedTask; })));
        view.Mode.Width = 184;
        view.Summary.Children.Add(Row(view.Mode, view.Metrics, new Grid()));
        view.Mode.SelectionChanged += (_, _) => ShowMode(view);
        AutomationProperties.SetName(view.Query, $"Search {title} by name or field");
        AutomationProperties.SetName(view.Sort, "Sort by name across categories");
        AutomationProperties.SetName(view.List, comparison ? "Comparison records" : "Inventory records");
        view.Query.KeyDown += async (_, args) =>
        {
            if (args.Key is not (VirtualKey.Enter or VirtualKey.Escape)) return;
            args.Handled = true;
            if (args.Key == VirtualKey.Escape) view.ResetFilters();
            await GuardAsync(() => Filter(view, 0));
        };
        view.Previous.Click += async (_, _) => await GuardAsync(() => Filter(view, Math.Max(0, view.Offset - 100)));
        view.Next.Click += async (_, _) => await GuardAsync(() => Filter(view, view.Offset + 100));
        var fields = new List<FrameworkElement> { view.Query, view.Category, view.Source };
        if (comparison) fields.Add(view.Status);
        view.Filters.Children.Add(RustyUi.Tiles(fields, 185, fields.Count));
        view.Filters.Children.Add(Row(new Grid(), RustyUi.Toolbar(view.Sort, ActionButton("Apply", () => Filter(view, 0), true), ActionButton("Reset", () =>
            {
                view.ResetFilters();
                return Filter(view, 0);
            })), RustyUi.Toolbar(view.Range, view.Previous, view.Next)));
        view.Results.Child = RustyUi.Pair(Card(view.List), view.Detail, 790, .8);
        view.Records.Children.Add(view.Empty);
        view.Records.Children.Add(view.Results);
        view.List.SelectionChanged += (_, _) =>
        {
            int index = view.List.SelectedIndex;
            if (index < 0 || index >= view.Items.Length) return;
            view.Detail.Content = Fields(view.Items[index], view);
            view.Detail.ChangeView(null, 0, null, true);
        };
        var tools = Stack(Progress(), Card(Stack(choices, view.Summary, view.Filters)));
        var page = Workspace(tools, Stack(view.Intro, view.Records, view.Other), view.List, view.Detail);
        view.Clear();
        AddPage(title, comparison ? "\uE8AB" : "\uE9F9", page, commands: view.Commands);
    }

    private Task OpenBrowser(Browser view) => Run(view.Comparison ? "Matching identities and comparing fields…" : "Reading inventory…", () => LoadBrowser(view));

    private async Task LoadBrowser(Browser view)
    {
        bool comparison = view.Comparison;
        int a = view.A.SelectedIndex, b = view.B.SelectedIndex;
        if (b < 0 || comparison && (a < 0 || a == b))
        {
            Notify(comparison ? "Select two different snapshots." : "Select a saved snapshot.");
            return;
        }
        GoTo(comparison ? 1 : 2);
        view.Clear();
        string id = _cards[b].Id;
        var data = comparison
            ? await CallAsync(new { op = "compare", a = _cards[a].Id, b = id })
            : await CallAsync(new { op = "inventory", id });
        view.Id = id;
        view.Overview = data;
        var after = data.GetProperty("after");
        int warnings = after.GetProperty("warnings").GetInt32();
        if (comparison) warnings += data.GetProperty("before").GetProperty("warnings").GetInt32();
        view.Metrics.Children.Clear();
        Border Count(string key, string label) => RustyUi.Badge($"{data.GetProperty(key).GetInt32():N0} {label}");
        view.Metrics.Children.Add(comparison
            ? RustyUi.Toolbar(Count("added", "added"), Count("removed", "removed"), Count("changed", "changed"),
                Count("unverified", "unverified"), Count("same", "unchanged"))
            : Note($"{after.GetProperty("total").GetInt32():N0} items   •   {after.GetProperty("date")}"));
        if (warnings != 0) view.Metrics.Children.Add(Note($"{warnings} limited source readings. Review Source coverage."));
        if (data.GetProperty("reverse").GetBoolean()) view.Metrics.Children.Add(Note("A is newer than B. Changes are shown in reverse time order."));
        view.Intro.Visibility = Visibility.Collapsed;
        view.Commands.Visibility = view.Summary.Visibility = Visibility.Visible;
        view.Source.ItemsSource = after.GetProperty("coverage").EnumerateArray()
            .Select(s => s.GetProperty("source").ToString()).Prepend("All sources").ToArray();
        view.ResetFilters();
        view.Mode.SelectedIndex = 0;
        ShowMode(view);
        await LoadRows(view, 0);
    }

    private Task ExportBrowser(Browser view)
    {
        if (view.Overview.ValueKind != JsonValueKind.Object)
        {
            if (!view.Comparison && view.B.SelectedIndex >= 0)
            {
                var selected = _cards[view.B.SelectedIndex];
                return Export(selected.Id, selected.Name);
            }
            Notify(view.Comparison ? "Compare two snapshots first." : "Open an inventory first.");
            return Task.CompletedTask;
        }
        string title = view.Overview.GetProperty("after").GetProperty("name").ToString();
        if (view.Comparison) title = $"{view.Overview.GetProperty("before").GetProperty("name")} → {title}";
        return Export(view.Comparison ? null : view.Id, title);
    }

    private Task Filter(Browser view, int offset) => Run("Filtering records…", () => LoadRows(view, offset));

    private async Task LoadRows(Browser view, int offset)
    {
        string? status = view.Comparison && view.Status.SelectedItem?.ToString() != "All" ? view.Status.SelectedItem?.ToString() : null;
        var response = await CallAsync(new
        {
            op = "rows", comparison = view.Comparison, offset, status,
            category = view.Category.SelectedIndex > 0 ? view.Category.SelectedItem?.ToString() : null,
            source = view.Source.SelectedIndex > 0 ? view.Source.SelectedItem?.ToString() : null,
            query = view.Query.Text, alphabetical = view.Sort.IsChecked == true
        });
        int total = response.GetProperty("total").GetInt32();
        if (offset >= total && offset != 0) { await LoadRows(view, 0); return; }
        view.Offset = offset;
        view.Items = response.GetProperty("rows").EnumerateArray().ToArray();
        view.List.Items.Clear();
        foreach (var row in view.Items)
        {
            string label = row.GetProperty(view.Comparison ? "status" : "category").ToString();
            string name = row.GetProperty("name").ToString();
            string summary = row.GetProperty("summary").ToString();
            var heading = RustyUi.Cell(name);
            heading.TextWrapping = TextWrapping.Wrap;
            heading.MaxLines = 2;
            var subject = Stack(heading, RustyUi.Cell(summary, muted: true));
            subject.Spacing = 3;
            var entry = new ListViewItem { Content = RustyUi.Cells((subject, 2.3), (RustyUi.Cell(label), 1)) };
            AutomationProperties.SetName(entry, $"{label}   •   {name}\n{summary}");
            ToolTipService.SetToolTip(entry, $"{name}\n{summary}");
            view.List.Items.Add(entry);
        }
        view.Range.Text = total == 0 ? "No matches" : $"{offset + 1:N0}–{offset + view.Items.Length:N0} of {total:N0}";
        view.Previous.Visibility = view.Next.Visibility = ShowIf(total > 100);
        view.Previous.IsEnabled = offset > 0;
        view.Next.IsEnabled = offset + 100 < total;
        view.Results.Visibility = ShowIf(view.Items.Length > 0);
        view.Empty.Visibility = ShowIf(view.Items.Length == 0);
        if (view.Items.Length > 0)
        {
            view.List.SelectedIndex = 0;
            view.List.ScrollIntoView(view.List.SelectedItem);
        }
        else
        {
            view.Detail.Content = null;
            bool unchanged = status == "Differences" && view.Query.Text.Trim().Length == 0;
            view.Empty.Children.Clear();
            view.Empty.Children.Add(RustyUi.Empty("\uE721", unchanged ? "No observed differences" : "No matching records",
                unchanged ? "Show unchanged items or check how completely each source was read."
                    : "Reset the filters or review source coverage."));
            var actions = RustyUi.Toolbar(ActionButton("Review coverage", () => { view.Mode.SelectedIndex = 2; return Task.CompletedTask; }));
            if (unchanged) actions.Children.Add(ActionButton("Include unchanged", () =>
            {
                view.Status.SelectedItem = "All";
                return Filter(view, 0);
            }));
            view.Empty.Children.Add(actions);
        }
    }

    private void ShowMode(Browser view)
    {
        if (view.Overview.ValueKind != JsonValueKind.Object) return;
        int mode = view.Mode.SelectedIndex;
        view.Filters.Visibility = view.Records.Visibility = ShowIf(mode == 0);
        view.Other.Visibility = ShowIf(mode != 0);
        var data = view.Overview;
        Task ShowSource(string source)
        {
            if (_busy) return Task.CompletedTask;
            view.ResetFilters();
            view.Source.SelectedItem = source;
            view.Status.SelectedItem = "All";
            view.Mode.SelectedIndex = 0;
            return Filter(view, 0);
        }
        if (mode == 2)
        {
            view.Other.Child = Coverage(data.GetProperty("after"), ShowSource, view.Comparison ? data.GetProperty("before") : null);
            return;
        }
        if (mode != 1) return;
        var items = data.GetProperty("categories").EnumerateArray().ToArray();
        int peak = Math.Max(1, items.Max(c => Math.Max(c.GetProperty("count").GetInt32(), c.GetProperty("unverified").GetInt32())));
        var breakdown = Stack(Heading(view.Comparison ? "Changes by category" : "Inventory by category"),
            Note("Counts include every item before filtering. Select a bar to open the matching records."));
        Grid CategoryLine(FrameworkElement label, FrameworkElement amount, FrameworkElement? unknown = null) =>
            unknown == null ? RustyUi.Cells((label, 1), (amount, 3))
                : RustyUi.Cells((label, 1), (amount, 1.6), (unknown, 1.6));
        breakdown.Children.Add(CategoryLine(Caption("Category"), Caption(view.Comparison ? "Confirmed" : "Items"),
            view.Comparison ? Caption("Unverified") : null));
        foreach (var item in items)
        {
            int count = item.GetProperty("count").GetInt32();
            string name = item.GetProperty("name").ToString();
            int unverified = item.GetProperty("unverified").GetInt32();
            Button CategoryAction(int amount, string? status)
            {
                var bar = new ProgressBar { Maximum = peak, Value = amount, Opacity = status == "Unverified" ? .55 : 1,
                    VerticalAlignment = VerticalAlignment.Center };
                AutomationProperties.SetName(bar, $"{name} {status}: {amount:N0}");
                var action = ActionButton(status ?? name, () =>
                {
                    if (_busy) return Task.CompletedTask;
                    view.ResetFilters();
                    view.Category.SelectedItem = name;
                    if (status != null) view.Status.SelectedItem = status;
                    view.Mode.SelectedIndex = 0;
                    return Filter(view, 0);
                });
                var number = RustyUi.Cell($"{amount:N0}", true);
                number.MinWidth = 59;
                action.Content = Row(new Grid(), bar, number);
                action.HorizontalAlignment = action.HorizontalContentAlignment = HorizontalAlignment.Stretch;
                action.IsEnabled = amount > 0;
                AutomationProperties.SetName(action, $"Show {amount:N0} {status} {name} records");
                return action;
            }
            breakdown.Children.Add(CategoryLine(RustyUi.Cell(name), CategoryAction(count, view.Comparison ? "Confirmed" : null),
                view.Comparison ? CategoryAction(unverified, "Unverified") : null));
        }
        view.Other.Child = Card(breakdown);
    }

    private Border Coverage(JsonElement snapshot, Func<string, Task>? inspect = null, JsonElement? before = null)
    {
        var panel = Stack(Heading("Source coverage"));
        var baseline = before?.GetProperty("coverage").EnumerateArray().ToDictionary(s => s.GetProperty("source").ToString());
        if (before is JsonElement a)
        {
            panel.Children.Add(RustyUi.Pair(
                Note($"A · {a.GetProperty("name")}\n{a.GetProperty("date")}"),
                Note($"B · {snapshot.GetProperty("name")}\n{snapshot.GetProperty("date")}"), 580));
            panel.Children.Add(Note("Missing entries on incomplete sides are unverified, not confirmed additions or removals."));
        }
        Grid Reading(string name, JsonElement? target = null)
        {
            bool header = target == null;
            var cells = new List<(FrameworkElement, double)>();
            var label = RustyUi.Cell(name, muted: header);
            label.TextWrapping = TextWrapping.Wrap;
            cells.Add((label, 2.35));
            void Add(string prefix, JsonElement? reading)
            {
                var state = RustyUi.Cell(reading?.GetProperty("status").ToString() ?? $"{prefix}Status", muted: header);
                state.TextWrapping = TextWrapping.Wrap;
                cells.Add((state, 1.22));
                cells.Add((RustyUi.Cell(reading?.GetProperty("count").GetInt32().ToString("N0") ?? $"{prefix}Items", true, header), .85));
            }
            if (baseline != null) Add("A · ", header ? null : baseline[name]);
            Add(baseline == null ? "" : "B · ", target);
            var row = RustyUi.Cells(cells.ToArray());
            row.Padding = new Thickness(8, 3, 8, 3);
            return row;
        }
        panel.Children.Add(Reading("Source"));
        foreach (var source in snapshot.GetProperty("coverage").EnumerateArray())
        {
            string sourceName = source.GetProperty("source").ToString();
            var line = Reading(sourceName, source);
            if (inspect == null) panel.Children.Add(line);
            else
            {
                var action = ActionButton(sourceName, () => inspect(sourceName));
                action.Style = StyleFor("SubtleButtonStyle");
                action.HorizontalAlignment = action.HorizontalContentAlignment = HorizontalAlignment.Stretch;
                action.Padding = new Thickness(0);
                action.Content = line;
                string summary = $"{source.GetProperty("status")}, {source.GetProperty("count")} items";
                if (baseline != null)
                {
                    var previous = baseline[sourceName];
                    summary = $"A: {previous.GetProperty("status")}, {previous.GetProperty("count")} items. B: {summary}";
                }
                AutomationProperties.SetName(action, $"Show records for {sourceName}. {summary}");
                ToolTipService.SetToolTip(action, $"Show {sourceName} records");
                panel.Children.Add(action);
            }
            if (baseline != null && baseline[sourceName].GetProperty("note").ToString() is { Length: > 0 } previousNote)
                panel.Children.Add(Note($"A · {previousNote}"));
            if (source.GetProperty("note").ToString() is { Length: > 0 } note)
                panel.Children.Add(Note(baseline == null ? note : $"B · {note}"));
        }
        return Card(panel);
    }

    private static Border Fields(JsonElement item, Browser view)
    {
        bool comparison = view.Comparison;
        string status = item.GetProperty("status").ToString();
        var panel = Stack(TitleText(item.GetProperty("name").ToString()),
            RustyUi.Toolbar(RustyUi.Badge(status), Note(item.GetProperty("source").ToString())));
        if (status == "Unverified")
            panel.Children.Add(Note("An item or field is missing where coverage is limited. Check Source coverage before interpreting this result."));
        if (item.GetProperty("rekeyed").GetBoolean())
            panel.Children.Add(Note("Registration changed. Matched by unique name and publisher within one complete source. Verify the match."));
        if (item.GetProperty("category").ToString() == "Startup")
            panel.Children.Add(Note("Approval markers are undocumented hints, not proof of launch state. No command text is recorded."));
        if (comparison) panel.Children.Add(RustyUi.Cells(
            (Note($"A • {view.Overview.GetProperty("before").GetProperty("name")}"), 1),
            (Note($"B • {view.Overview.GetProperty("after").GetProperty("name")}"), 1)));
        foreach (var field in item.GetProperty("fields").EnumerateArray())
        {
            string? left = field[1].GetString(), right = field[2].GetString();
            string label = field[0].ToString();
            if (label == "Name" && (!comparison || left == right)) continue;
            if (comparison)
            {
                var values = RustyUi.Cells((Body(left ?? "—"), 1), (Body(right ?? "—"), 1));
                var fieldName = Note(left != right ? $"{label}   •   different" : label);
                if (left != right) fieldName.FontWeight = Microsoft.UI.Text.FontWeights.SemiBold;
                var row = Stack(fieldName, values);
                row.Spacing = 4;
                panel.Children.Add(row);
            }
            else panel.Children.Add(RustyUi.Cells((Note(label), 1), (Body(right ?? "—"), 1.85)));
        }
        panel.Children.Add(Note($"Identity: {item.GetProperty("identity")}…   •   — means not recorded"));
        return Card(panel);
    }
}
