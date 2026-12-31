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
        public TextBlock Metrics { get; } = Body("");
        public StackPanel Commands { get; } = Line();
        public StackPanel Summary { get; } = Stack();
        public TextBlock Range { get; } = Caption("");
        public Button Previous { get; } = new() { Content = "Previous" };
        public Button Next { get; } = new() { Content = "Next" };
        public ListView List { get; } = new();
        public ScrollViewer Detail { get; } = new();
        public Grid Records { get; } = new();
        public ScrollViewer Other { get; } = new();
        public ScrollViewer Intro { get; } = new();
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
            List.ItemsSource = null;
            Detail.Content = Other.Content = null;
            Commands.Visibility = Summary.Visibility = Records.Visibility = Other.Visibility = Visibility.Collapsed;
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
        var buttons = Line();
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
        var choices = Row(new Grid(), comparison ? Across(view.A, view.B) : view.B, buttons);
        view.A.SelectionChanged += (_, _) => view.Clear();
        view.B.SelectionChanged += (_, _) => view.Clear();
        view.Commands.Children.Add(ActionButton(comparison ? "All changes CSV…" : "Export JSON…", () => ExportBrowser(view)));
        view.Intro.Content = Card(Stack(Heading(comparison ? "Compare two points in time" : "Explore a saved snapshot"),
            Body(comparison
                ? "Use an earlier snapshot as A and a later snapshot as B. Compare the same PC and account; Drift cannot verify their origin. Check coverage before interpreting missing items."
                : "Select a saved snapshot to inspect software, updates, drivers and startup entries. This does not read the current PC."),
            Line(ActionButton("Library", () => { GoTo(0); return Task.CompletedTask; }),
                ActionButton("Capture", () => { GoTo(3); return Task.CompletedTask; }))));
        view.Summary.Children.Add(Row(view.Mode, view.Metrics, new Grid()));
        view.Mode.SelectionChanged += (_, _) => ShowMode(view);
        AutomationProperties.SetName(view.Query, $"Search {title} by name or field");
        AutomationProperties.SetName(view.Sort, "Sort by name across categories");
        AutomationProperties.SetName(view.List, comparison ? "Comparison records" : "Inventory records");
        view.Status.Visibility = ShowIf(comparison);
        view.Query.KeyDown += async (_, args) =>
        {
            if (args.Key is not (VirtualKey.Enter or VirtualKey.Escape)) return;
            args.Handled = true;
            if (args.Key == VirtualKey.Escape) view.ResetFilters();
            await GuardAsync(() => Filter(view, 0));
        };
        view.Previous.Click += async (_, _) => await GuardAsync(() => Filter(view, Math.Max(0, view.Offset - 100)));
        view.Next.Click += async (_, _) => await GuardAsync(() => Filter(view, view.Offset + 100));
        var filters = Stack(Row(new Grid(), Across(view.Category, view.Source, view.Query), Line(view.Status, view.Sort)),
            Row(Line(ActionButton("Apply", () => Filter(view, 0), true), ActionButton("Reset", () =>
            {
                view.ResetFilters();
                return Filter(view, 0);
            })), view.Range, Line(view.Previous, view.Next)));
        var split = Across(view.List, view.Detail);
        split.ColumnDefinitions[1].Width = new GridLength(1.25, GridUnitType.Star);
        view.Records.Children.Add(Pane(filters, split));
        view.List.SelectionChanged += (_, _) =>
        {
            int index = view.List.SelectedIndex;
            if (index < 0 || index >= view.Items.Length) return;
            view.Detail.Content = Fields(view.Items[index], view);
            view.Detail.ChangeView(null, 0, null, true);
        };
        var body = new Grid();
        body.Children.Add(view.Intro);
        body.Children.Add(view.Records);
        body.Children.Add(view.Other);
        view.Clear();
        AddPage(title, comparison ? "\uE8AB" : "\uE9F9", Pane(Stack(Progress(), choices, view.Summary), body), commands: view.Commands);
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
        string summary = comparison
            ? $"{data.GetProperty("added")} added   •   {data.GetProperty("removed")} removed   •   {data.GetProperty("changed")} changed   •   {data.GetProperty("unverified")} unverified   •   {data.GetProperty("same")} unchanged"
            : $"{after.GetProperty("total")} items   •   {after.GetProperty("date")}";
        if (warnings != 0) summary += $"\n{warnings} limited source readings. Review Source coverage.";
        if (data.GetProperty("reverse").GetBoolean()) summary += "\nA is newer than B. Changes are shown in reverse time order.";
        view.Metrics.Text = summary;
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
        view.List.ItemsSource = view.Items.Select(row =>
            $"{row.GetProperty(view.Comparison ? "status" : "category")}   •   {row.GetProperty("name")}\n{row.GetProperty("summary")}").ToArray();
        view.Range.Text = total == 0 ? "No matches" : $"{offset + 1:N0}–{offset + view.Items.Length:N0} of {total:N0}";
        view.Previous.Visibility = view.Next.Visibility = ShowIf(total > 100);
        view.Previous.IsEnabled = offset > 0;
        view.Next.IsEnabled = offset + 100 < total;
        if (view.Items.Length > 0) view.List.SelectedIndex = 0;
        else view.Detail.Content = Card(Body(status == "Differences" && view.Query.Text.Trim().Length == 0
            ? "No observed differences in this selection. Show unchanged items or review source coverage."
            : "No records match these filters. Reset the filters or check the source coverage."));
    }

    private void ShowMode(Browser view)
    {
        if (view.Overview.ValueKind != JsonValueKind.Object) return;
        int mode = view.Mode.SelectedIndex;
        view.Records.Visibility = ShowIf(mode == 0);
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
            var target = Coverage(data.GetProperty("after"), view.Comparison ? "B • " : "", ShowSource);
            view.Other.Content = Stack(Body("Missing entries on incomplete sides are unverified, not confirmed additions or removals."),
                view.Comparison ? Across(Coverage(data.GetProperty("before"), "A • ", ShowSource), target) : target);
        }
        if (mode != 1) return;
        var items = data.GetProperty("categories").EnumerateArray().ToArray();
        int peak = Math.Max(1, items.Max(c => Math.Max(c.GetProperty("count").GetInt32(), c.GetProperty("unverified").GetInt32())));
        var breakdown = Stack(Heading(view.Comparison ? "Confirmed changes by category" : "Inventory by category"),
            Body("Counts include every item before filtering. Choose a category to see the matching records."));
        foreach (var item in items)
        {
            int count = item.GetProperty("count").GetInt32();
            string name = item.GetProperty("name").ToString();
            int unverified = item.GetProperty("unverified").GetInt32();
            Grid CategoryRow(int amount, string? status)
            {
                var bar = new ProgressBar { Maximum = peak, Value = amount, Opacity = status == "Unverified" ? .55 : 1 };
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
                action.Width = 112;
                action.IsEnabled = amount > 0;
                AutomationProperties.SetName(action, $"Show {status} {name} records");
                return Row(action, bar, Label($"{amount:N0}"));
            }
            if (view.Comparison)
            {
                breakdown.Children.Add(Label(name));
                breakdown.Children.Add(CategoryRow(count, "Confirmed"));
                breakdown.Children.Add(CategoryRow(unverified, "Unverified"));
            }
            else breakdown.Children.Add(CategoryRow(count, null));
        }
        view.Other.Content = Card(breakdown);
    }

    private Border Coverage(JsonElement snapshot, string prefix, Func<string, Task>? inspect = null)
    {
        var panel = Stack(Heading($"{prefix}{snapshot.GetProperty("name")}"), Body(snapshot.GetProperty("date").ToString()));
        foreach (var source in snapshot.GetProperty("coverage").EnumerateArray())
        {
            string sourceName = source.GetProperty("source").ToString();
            if (inspect == null) panel.Children.Add(Label(sourceName));
            else panel.Children.Add(ActionButton(sourceName, () => inspect(sourceName)));
            panel.Children.Add(Body($"{source.GetProperty("status")}    •    {source.GetProperty("count")} items"));
            if (source.GetProperty("note").ToString() is { Length: > 0 } note) panel.Children.Add(Body(note));
        }
        return Card(panel);
    }

    private static Border Fields(JsonElement item, Browser view)
    {
        bool comparison = view.Comparison;
        var title = Heading(item.GetProperty("name").ToString());
        title.TextWrapping = TextWrapping.Wrap;
        string status = item.GetProperty("status").ToString();
        var panel = Stack(title, Body($"{status}   •   {item.GetProperty("source")}"));
        if (status == "Unverified")
            panel.Children.Add(Body("An item or field is missing where coverage is limited. Check Sources before interpreting this result."));
        if (item.GetProperty("rekeyed").GetBoolean())
            panel.Children.Add(Body("Registration changed. Matched by unique name and publisher within one complete source. Verify the match."));
        if (item.GetProperty("category").ToString() == "Startup")
            panel.Children.Add(Body("Approval markers are undocumented hints, not proof of launch state. No command text is recorded."));
        if (comparison) panel.Children.Add(Across(
            Body($"A • {view.Overview.GetProperty("before").GetProperty("name")}"),
            Body($"B • {view.Overview.GetProperty("after").GetProperty("name")}")));
        foreach (var field in item.GetProperty("fields").EnumerateArray())
        {
            string? left = field[1].GetString(), right = field[2].GetString();
            panel.Children.Add(Caption(comparison && left != right ? $"{field[0]}   •   different" : field[0].ToString()));
            panel.Children.Add(comparison ? Across(Body(left ?? "—"), Body(right ?? "—")) : Body(right ?? "—"));
        }
        panel.Children.Add(Caption($"Identity: {item.GetProperty("identity")}…   •   — means not recorded"));
        return Card(panel);
    }
}
