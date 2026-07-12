using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using Color = System.Windows.Media.Color;
using Brush = System.Windows.Media.Brush;
using ColorConverter = System.Windows.Media.ColorConverter;
using Orientation = System.Windows.Controls.Orientation;
using HorizontalAlignment = System.Windows.HorizontalAlignment;
using TextBox = System.Windows.Controls.TextBox;
using Button = System.Windows.Controls.Button;
using Cursors = System.Windows.Input.Cursors;
using Control = System.Windows.Controls.Control;
using Brushes = System.Windows.Media.Brushes;
using VerticalAlignment = System.Windows.VerticalAlignment;
using ClipboardApp.Models;

namespace ClipboardApp;

/// <summary>Small themed dialog for setting an item's tag (name + color).</summary>
public static class TagPicker
{
    private static readonly string[] Palette =
    {
        "#E5484D", "#F76808", "#F5D90A", "#46A758",
        "#12A594", "#4F5BD5", "#8E4EC6", "#E93D82",
    };

    /// <summary>
    /// Shows the dialog. Returns (name, color) to apply — an empty/blank name
    /// means "remove the tag" — or null if the user cancelled.
    /// </summary>
    public static (string? name, string? color)? Pick(Window owner, string? currentName, string? currentColor)
    {
        string selectedColor = !string.IsNullOrWhiteSpace(currentColor) ? currentColor! : Palette[0];

        var dlg = new Window
        {
            Title = "Tag item",
            Width = 320,
            SizeToContent = SizeToContent.Height,
            ResizeMode = ResizeMode.NoResize,
            WindowStartupLocation = WindowStartupLocation.CenterOwner,
            Owner = owner,
            ShowInTaskbar = false,
            Topmost = true,
            Background = (Brush)owner.FindResource("Bg"),
        };

        var panel = new StackPanel { Margin = new Thickness(16) };

        var nameLabel = new TextBlock { Text = "Name", Margin = new Thickness(0, 0, 0, 4), FontSize = 12 };
        nameLabel.SetResourceReference(TextBlock.ForegroundProperty, "FgDim");

        var box = new TextBox { Text = currentName ?? string.Empty, FontSize = 13, Padding = new Thickness(6, 4, 6, 4) };
        box.SetResourceReference(Control.BackgroundProperty, "BgPanel");
        box.SetResourceReference(Control.ForegroundProperty, "Fg");
        box.SetResourceReference(Control.BorderBrushProperty, "BorderColor");
        box.CaretBrush = (Brush)owner.FindResource("Fg");

        var colorLabel = new TextBlock { Text = "Color", Margin = new Thickness(0, 12, 0, 6), FontSize = 12 };
        colorLabel.SetResourceReference(TextBlock.ForegroundProperty, "FgDim");

        var swatchWrap = new WrapPanel();
        var swatches = new List<Border>();

        void UpdateHighlights()
        {
            foreach (var s in swatches)
            {
                bool sel = (string)s.Tag! == selectedColor;
                s.BorderBrush = sel ? Brushes.White : null;
                s.BorderThickness = new Thickness(sel ? 3 : 0);
            }
        }

        foreach (var hex in Palette)
        {
            var color = (Color)ColorConverter.ConvertFromString(hex);
            var sw = new Border
            {
                Width = 30,
                Height = 30,
                Margin = new Thickness(0, 0, 8, 8),
                CornerRadius = new CornerRadius(4),
                Background = new SolidColorBrush(color),
                Cursor = Cursors.Hand,
                Tag = hex,
            };
            sw.MouseLeftButtonUp += (_, _) => { selectedColor = hex; UpdateHighlights(); };
            swatches.Add(sw);
            swatchWrap.Children.Add(sw);
        }
        UpdateHighlights();

        (string? name, string? color)? result = null;

        var buttons = new StackPanel
        {
            Orientation = Orientation.Horizontal,
            HorizontalAlignment = HorizontalAlignment.Right,
            Margin = new Thickness(0, 16, 0, 0),
        };
        var save = new Button { Content = "Save", Width = 74, IsDefault = true, Margin = new Thickness(0, 0, 8, 0), Padding = new Thickness(0, 4, 0, 4) };
        save.Click += (_, _) => { result = (box.Text, selectedColor); dlg.DialogResult = true; };
        var cancel = new Button { Content = "Cancel", Width = 74, IsCancel = true, Padding = new Thickness(0, 4, 0, 4) };
        buttons.Children.Add(save);
        buttons.Children.Add(cancel);

        panel.Children.Add(nameLabel);
        panel.Children.Add(box);
        panel.Children.Add(colorLabel);
        panel.Children.Add(swatchWrap);
        panel.Children.Add(buttons);
        dlg.Content = panel;

        box.Loaded += (_, _) => { box.Focus(); box.SelectAll(); };

        return dlg.ShowDialog() == true ? result : null;
    }
}

/// <summary>Builds the dynamic "Tags" submenu (defined tags + New/Remove).</summary>
public static class TagMenu
{
    public static void Build(MenuItem tagsItem, ClipboardEntry entry, IList<TagDef> tags,
        Action<TagDef> onToggle, Action onAddNew, Action onManage)
    {
        tagsItem.Items.Clear();

        foreach (var tag in tags)
        {
            bool applied = string.Equals(entry.TagName, tag.Name, StringComparison.Ordinal);
            var mi = new MenuItem { Header = MakeHeader(tag.Name, tag.Color, applied) };
            var captured = tag;
            mi.Click += (_, _) => onToggle(captured);
            tagsItem.Items.Add(mi);
        }

        if (tags.Count > 0) tagsItem.Items.Add(new Separator());

        var add = new MenuItem { Header = "New tag…" };
        add.Click += (_, _) => onAddNew();
        tagsItem.Items.Add(add);

        var manage = new MenuItem { Header = "Manage tags…" };
        manage.Click += (_, _) => onManage();
        tagsItem.Items.Add(manage);
    }

    private static object MakeHeader(string name, string colorHex, bool applied)
    {
        var sp = new StackPanel { Orientation = Orientation.Horizontal };

        var dot = new Border
        {
            Width = 12, Height = 12,
            CornerRadius = new CornerRadius(3),
            Margin = new Thickness(0, 0, 8, 0),
            VerticalAlignment = VerticalAlignment.Center,
            Background = ColorBrush(colorHex),
        };
        sp.Children.Add(dot);

        var tb = new TextBlock { Text = name, VerticalAlignment = VerticalAlignment.Center };
        tb.SetResourceReference(TextBlock.ForegroundProperty, "Fg");
        if (applied) tb.FontWeight = FontWeights.Bold;
        sp.Children.Add(tb);

        if (applied)
        {
            var check = new TextBlock { Text = "✓", Margin = new Thickness(8, 0, 0, 0), VerticalAlignment = VerticalAlignment.Center };
            check.SetResourceReference(TextBlock.ForegroundProperty, "Accent");
            sp.Children.Add(check);
        }
        return sp;
    }

    private static Brush ColorBrush(string hex)
    {
        try
        {
            var c = (Color)ColorConverter.ConvertFromString(string.IsNullOrWhiteSpace(hex) ? "#4F5BD5" : hex);
            var b = new SolidColorBrush(c);
            b.Freeze();
            return b;
        }
        catch { return Brushes.Gray; }
    }
}
