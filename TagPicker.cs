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
        var remove = new Button { Content = "Remove", Width = 74, Margin = new Thickness(0, 0, 8, 0), Padding = new Thickness(0, 4, 0, 4) };
        remove.Click += (_, _) => { result = (string.Empty, null); dlg.DialogResult = true; };
        var cancel = new Button { Content = "Cancel", Width = 74, IsCancel = true, Padding = new Thickness(0, 4, 0, 4) };
        buttons.Children.Add(save);
        buttons.Children.Add(remove);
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
