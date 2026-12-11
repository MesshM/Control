using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Media.Effects;
using System.Windows.Shapes;
using Colmillo.Core;
using Colmillo.Core.Metrics;
using Colmillo.UI.Controls;

namespace Colmillo.UI;

/// <summary>
/// Lo que se dibuja en el overlay de metricas, con la apariencia elegida. Lo usan el overlay
/// y la vista previa de la pagina de Metricas, asi se ve igual en los dos.
/// </summary>
public static class OverlayView
{
    static readonly Color Good = Color.FromRgb(0x4C, 0xD9, 0x64);
    static readonly Color Medium = Color.FromRgb(0xFF, 0xC8, 0x3D);
    static readonly Color Bad = Color.FromRgb(0xFF, 0x4D, 0x4D);

    public static Border Build(MetricsSnapshot s, MetricsProfile p)
    {
        var lines = MetricsFormat.Lines(s, p);
        var label = p.LabelColor is { Length: 7 } lc
            ? new SolidColorBrush(ColorPicker.Parse(lc))
            : (Brush)Application.Current.FindResource("Accent500");
        var value = new SolidColorBrush(Safe(p.ValueColor, Colors.White));
        var font = new FontFamily($"{p.FontFamily}, Segoe UI");
        Effect? shadow = p.Shadow ? new DropShadowEffect { BlurRadius = 3, ShadowDepth = 1, Opacity = 0.9, Color = Colors.Black } : null;

        var table = new Grid();
        table.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        table.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        var labels = p.ShowLabels && p.Layout != "linea";
        for (var i = 0; i < lines.Count; i++)
        {
            var line = lines[i];
            table.RowDefinitions.Add(new RowDefinition());
            FrameworkElement content;
            if (line.Graph)
            {
                content = Graph(s.Frames!.Recent, p, value);
            }
            else
            {
                var text = new TextBlock { FontFamily = font, FontSize = p.FontSize, Effect = shadow };
                for (var j = 0; j < line.Values.Count; j++)
                {
                    var v = line.Values[j];
                    if (j > 0) text.Inlines.Add(new System.Windows.Documents.Run(p.Layout == "linea" ? "   " : "   "));
                    text.Inlines.Add(new System.Windows.Documents.Run(v.Text)
                    {
                        Foreground = v.Tone switch
                        {
                            "bien" => new SolidColorBrush(Good),
                            "medio" => new SolidColorBrush(Medium),
                            "mal" => new SolidColorBrush(Bad),
                            _ => value,
                        },
                        FontWeight = p.Bold ? FontWeights.SemiBold : FontWeights.Normal,
                    });
                }
                content = text;
            }
            if (labels && line.Label.Length > 0)
            {
                var l = new TextBlock
                {
                    Text = line.Label, Foreground = label, FontFamily = font, FontSize = p.FontSize,
                    FontWeight = p.Bold ? FontWeights.Bold : FontWeights.SemiBold, Effect = shadow,
                    VerticalAlignment = VerticalAlignment.Center,
                };
                Grid.SetRow(l, i);
                table.Children.Add(l);
                content.Margin = new Thickness(12, 0, 0, 0);
                Grid.SetColumn(content, 1);
            }
            else
            {
                Grid.SetColumnSpan(content, 2);
            }
            Grid.SetRow(content, i);
            table.Children.Add(content);
        }

        var bg = Safe(p.BackgroundColor, Color.FromRgb(0x10, 0x10, 0x14));
        bg.A = (byte)Math.Round(Math.Clamp(p.BackgroundOpacity, 0, 100) * 2.55);
        return new Border
        {
            Child = table,
            Padding = p.BackgroundOpacity > 0 ? new Thickness(10, 6, 12, 6) : new Thickness(2),
            CornerRadius = new CornerRadius(p.CornerRadius),
            Background = new SolidColorBrush(bg),
            Visibility = lines.Count > 0 ? Visibility.Visible : Visibility.Collapsed,
        };
    }

    /// <summary>Tiempo de cuadro de los ultimos ~160 cuadros: los picos son los tirones.</summary>
    static FrameworkElement Graph(float[] ms, MetricsProfile p, Brush fallback)
    {
        var w = Math.Max(60, p.GraphWidth);
        var h = Math.Max(16, p.GraphHeight);
        var canvas = new Canvas { Width = w, Height = h, Margin = new Thickness(0, 3, 0, 3), ClipToBounds = true };
        // Escala: de 0 al doble de la mediana (asi un tiron se ve aunque el resto este plano).
        var sorted = ms.Order().ToArray();
        var top = Math.Max(sorted[sorted.Length / 2] * 2, 4f);
        var line = new Polyline
        {
            Stroke = p.GraphColor is { Length: 7 } gc ? new SolidColorBrush(ColorPicker.Parse(gc)) : fallback,
            StrokeThickness = 1.4,
            StrokeLineJoin = PenLineJoin.Round,
        };
        for (var i = 0; i < ms.Length; i++)
        {
            var x = ms.Length == 1 ? 0 : i * (w - 1.0) / (ms.Length - 1);
            var y = h - 1 - Math.Min(ms[i] / top, 1) * (h - 2);
            line.Points.Add(new Point(x, y));
        }
        canvas.Children.Add(new Rectangle { Width = w, Height = 1, Fill = new SolidColorBrush(Color.FromArgb(50, 255, 255, 255)), Margin = new Thickness(0, h / 2, 0, 0) });
        canvas.Children.Add(line);
        return canvas;
    }

    static Color Safe(string hex, Color fallback)
    {
        try
        {
            return hex is { Length: 7 } ? ColorPicker.Parse(hex) : fallback;
        }
        catch (FormatException)
        {
            return fallback;
        }
    }

    /// <summary>Un juego de ejemplo para la vista previa cuando no hay nada midiendo.</summary>
    public static MetricsSnapshot Sample()
    {
        var rng = new Random(7);
        var recent = Enumerable.Range(0, 160).Select(i => (float)(6.9 + rng.NextDouble() * 0.8 + (i % 53 == 0 ? 9 : 0))).ToArray();
        return new MetricsSnapshot(
            new Core.Gpu.GpuMetrics(97, 3120, 2518, 9830, 168, 64, 78, 1620, 144, 38, 15400),
            new CoreReading(-1, 38, 4650), [new CoreReading(0, 52, 4700), new CoreReading(1, 31, 4650)],
            71, [69], 15400, 32768,
            new FrameStats(0, 144, 141, 112, 96, 128, 151, 6.9, recent));
    }
}
