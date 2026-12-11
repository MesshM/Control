using System.Globalization;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Shapes;
using System.Windows.Threading;
using Colmillo.Core;
using Colmillo.Core.Audio;
using Colmillo.Core.Logitech;

namespace Colmillo.UI.Pages;

/// <summary>Ecualizador y volumen del G432.</summary>
public partial class HeadsetPage : PageBase
{
    static HeadsetService Headset => App.Current.Headset;
    static HeadsetProfile H => App.Current.Settings.Headset;
    static readonly CultureInfo Es = CultureInfo.GetCultureInfo("es");

    readonly DispatcherTimer _ghub = new() { Interval = TimeSpan.FromSeconds(3) };
    HardwareVolume? _mic, _output;

    public HeadsetPage()
    {
        InitializeComponent();
        foreach (var (key, name, gains) in HeadsetService.Presets)
        {
            var b = new Button { Style = (Style)FindResource("Outline"), Content = name, Height = 32, Margin = new Thickness(0, 0, 8, 8) };
            b.Click += (_, _) =>
            {
                H.Bands = HeadsetService.DefaultBands(gains);
                H.Preset = key;
                Reload();
                Apply();
            };
            PresetButtons.Children.Add(b);
        }
        _ghub.Tick += (_, _) => GHubWarning.Visibility = HeadsetService.GHubRunning() ? Visibility.Visible : Visibility.Collapsed;
        _ghub.Start();
        Unloaded += (_, _) => _ghub.Stop();
        Headset.StateChanged += OnChanged;
        Unloaded += (_, _) => Headset.StateChanged -= OnChanged;
        Reload();
    }

    void OnChanged() => Dispatcher.BeginInvoke(Reload);

    public override void Reload()
    {
        Loading = true;
        var ok = Headset.Available && H.Bands is { Count: G432Headset.Bands };
        EqCard.Visibility = ok ? Visibility.Visible : Visibility.Collapsed;
        Missing.Visibility = ok || Headset.Status == "Buscando…" ? Visibility.Collapsed : Visibility.Visible;
        GHubWarning.Visibility = HeadsetService.GHubRunning() ? Visibility.Visible : Visibility.Collapsed;
        EqOn.IsChecked = H.Equalizer;
        CloseAtStart.IsChecked = H.CloseGHub;
        if (ok) BuildBands();
        BuildVolumes();
        Loading = false;
        DrawCurve();
    }

    void BuildBands()
    {
        BandRows.Children.Clear();
        for (var i = 0; i < H.Bands!.Count; i++)
        {
            var band = H.Bands[i];
            var grid = new Grid { Margin = new Thickness(0, 6, 0, 0) };
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(96) });
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(70) });
            grid.ColumnDefinitions.Add(new ColumnDefinition());
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(72) });

            var freq = new TextBox { Text = $"{band.Frequency}", Margin = new Thickness(0, 0, 8, 0), ToolTip = "Frecuencia (Hz)", VerticalAlignment = VerticalAlignment.Center };
            var q = new TextBox { Text = band.Q.ToString("0.##", Es), Margin = new Thickness(0, 0, 10, 0), ToolTip = "Q: más alto, más angosto", VerticalAlignment = VerticalAlignment.Center };
            var value = new TextBlock { Style = (Style)FindResource("Body"), Foreground = Res("Accent600"), TextAlignment = TextAlignment.Right, VerticalAlignment = VerticalAlignment.Center };
            var gain = new Slider { Minimum = -12, Maximum = 12, TickFrequency = 0.5, IsSnapToTickEnabled = true, Value = band.Gain, VerticalAlignment = VerticalAlignment.Center };
            value.Text = $"{band.Gain:+0.0;-0.0;0} dB";
            gain.ValueChanged += (_, e) =>
            {
                value.Text = $"{e.NewValue:+0.0;-0.0;0} dB";
                if (Loading) return;
                band.Gain = e.NewValue;
                Touched();
            };
            freq.LostFocus += (_, _) =>
            {
                if (int.TryParse(freq.Text, out var f) && f is >= 20 and <= 20000) band.Frequency = f;
                freq.Text = $"{band.Frequency}";
                Touched();
            };
            q.LostFocus += (_, _) =>
            {
                if (double.TryParse(q.Text.Replace('.', ','), NumberStyles.Float, Es, out var v) && v is >= 0.1 and <= 20) band.Q = v;
                q.Text = band.Q.ToString("0.##", Es);
                Touched();
            };
            Grid.SetColumn(q, 1);
            Grid.SetColumn(gain, 2);
            Grid.SetColumn(value, 3);
            grid.Children.Add(freq);
            grid.Children.Add(q);
            grid.Children.Add(gain);
            grid.Children.Add(value);
            BandRows.Children.Add(grid);
        }
        BandRows.Children.Insert(0, new TextBlock
        {
            Style = (Style)FindResource("Sub"), FontSize = 12,
            Text = H.Preset == "ghub" ? "Frecuencia (Hz), Q y ganancia de cada banda. Empezó con el ecualizador que tenías en G HUB." : "Frecuencia (Hz), Q y ganancia de cada banda.",
        });
    }

    void Touched()
    {
        H.Preset = "propio";
        DrawCurve();
        Apply();
    }

    void BuildVolumes()
    {
        Volumes.Children.Clear();
        _mic = HeadsetService.Microphone();
        _output = HeadsetService.Output();
        if (_output is not null) Volumes.Children.Add(VolumeRow("SALIDA", _output));
        if (_mic is not null) Volumes.Children.Add(VolumeRow("MICRÓFONO", _mic));
        VolumeCard.Visibility = Volumes.Children.Count > 0 ? Visibility.Visible : Visibility.Collapsed;
    }

    FrameworkElement VolumeRow(string label, HardwareVolume volume)
    {
        var panel = new StackPanel { Margin = new Thickness(0, 0, 0, 12) };
        var head = new DockPanel();
        var mute = new CheckBox { Style = (Style)FindResource("Switch"), Content = new TextBlock { Style = (Style)FindResource("Body"), Text = "Silenciado" }, IsChecked = volume.Muted == true };
        DockPanel.SetDock(mute, Dock.Right);
        var value = new TextBlock { Style = (Style)FindResource("Body"), Foreground = Res("Accent600"), Margin = new Thickness(0, 0, 16, 0) };
        DockPanel.SetDock(value, Dock.Right);
        head.Children.Add(mute);
        head.Children.Add(value);
        head.Children.Add(new TextBlock { Style = (Style)FindResource("Label"), Text = label, VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(2, 0, 0, 0) });
        var slider = new Slider { Minimum = 0, Maximum = 100, Value = volume.Percent, Margin = new Thickness(0, 6, 0, 0) };
        value.Text = $"{volume.Percent} % · {volume.Db:0.0} dB";
        slider.ValueChanged += (_, e) =>
        {
            volume.Percent = (int)e.NewValue;
            value.Text = $"{(int)e.NewValue} % · {volume.Db:0.0} dB";
        };
        mute.Visibility = volume.Muted is null ? Visibility.Collapsed : Visibility.Visible;
        mute.Checked += (_, _) => volume.Muted = true;
        mute.Unchecked += (_, _) => volume.Muted = false;
        panel.Children.Add(head);
        panel.Children.Add(slider);
        return panel;
    }

    /// <summary>Respuesta del ecualizador (las 5 bandas juntas) de 20 Hz a 20 kHz, escala de -12 a +12 dB.</summary>
    void DrawCurve()
    {
        Curve.Children.Clear();
        double w = Curve.ActualWidth, h = Curve.ActualHeight;
        if (w < 10 || h < 10 || H.Bands is null) return;
        var grid = Res("Line");
        foreach (var f in new[] { 100, 1000, 10000 })
        {
            var x = X(f, w);
            Curve.Children.Add(new Line { X1 = x, X2 = x, Y1 = 0, Y2 = h, Stroke = grid, StrokeThickness = 1 });
            var t = new TextBlock { Text = f >= 1000 ? $"{f / 1000} kHz" : $"{f} Hz", FontSize = 10, Foreground = Res("Ink400") };
            Canvas.SetLeft(t, x + 4);
            Canvas.SetTop(t, h - 16);
            Curve.Children.Add(t);
        }
        Curve.Children.Add(new Line { X1 = 0, X2 = w, Y1 = h / 2, Y2 = h / 2, Stroke = grid, StrokeThickness = 1 });
        var line = new Polyline { Stroke = H.Equalizer ? Res("Accent600") : Res("Ink300"), StrokeThickness = 2.2, StrokeLineJoin = PenLineJoin.Round };
        for (var px = 0; px <= (int)w; px += 2)
        {
            var f = 20 * Math.Pow(1000, px / w);
            var db = H.Equalizer ? H.Bands.Sum(b => Response(b, f)) : 0;
            line.Points.Add(new Point(px, h / 2 - Math.Clamp(db, -15, 15) / 15 * (h / 2 - 8)));
        }
        Curve.Children.Add(line);
        foreach (var b in H.Bands)
        {
            var dot = new Ellipse { Width = 9, Height = 9, Fill = Res("Accent600") };
            Canvas.SetLeft(dot, X(b.Frequency, w) - 4.5);
            Canvas.SetTop(dot, h / 2 - Math.Clamp(b.Gain, -15, 15) / 15 * (h / 2 - 8) - 4.5);
            Curve.Children.Add(dot);
        }
    }

    static double X(double f, double w) => Math.Log(f / 20) / Math.Log(1000) * w;

    /// <summary>Ganancia en dB del filtro de pico de una banda a la frecuencia f.</summary>
    static double Response(EqBand b, double f)
    {
        var c = G432Headset.Coefficients(b);
        var shift = c[10] - 2;
        var scale = Math.Pow(2, 15 - shift);
        double S(int i) => (short)(c[i * 2] | c[i * 2 + 1] << 8) / scale;
        double b0 = S(0), b1 = S(1), b2 = S(2), a1 = -S(3), a2 = -S(4);
        var w = 2 * Math.PI * f / 48000;
        var (cos1, sin1, cos2, sin2) = (Math.Cos(w), Math.Sin(w), Math.Cos(2 * w), Math.Sin(2 * w));
        var nr = b0 + b1 * cos1 + b2 * cos2;
        var ni = -(b1 * sin1 + b2 * sin2);
        var dr = 1 + a1 * cos1 + a2 * cos2;
        var di = -(a1 * sin1 + a2 * sin2);
        return 10 * Math.Log10((nr * nr + ni * ni) / (dr * dr + di * di));
    }

    void Curve_SizeChanged(object sender, SizeChangedEventArgs e) => DrawCurve();

    void Apply()
    {
        ApplyStatus.Text = "Aplicando…";
        Commit(async () =>
        {
            var error = await Headset.ApplyAsync();
            ApplyStatus.Text = error ?? "Aplicado en el audífono.";
        });
    }

    void EqOn_Changed(object sender, RoutedEventArgs e)
    {
        if (Loading) return;
        H.Equalizer = EqOn.IsChecked == true;
        DrawCurve();
        Apply();
    }

    void CloseAtStart_Changed(object sender, RoutedEventArgs e)
    {
        if (Loading) return;
        H.CloseGHub = CloseAtStart.IsChecked == true;
        App.Current.SaveSoon();
    }

    async void CloseGHub_Click(object sender, RoutedEventArgs e)
    {
        HeadsetService.CloseGHub();
        GHubWarning.Visibility = Visibility.Collapsed;
        await Headset.ConnectAndApplyAsync();
        Reload();
    }

    async void Retry_Click(object sender, RoutedEventArgs e)
    {
        await Headset.ConnectAndApplyAsync();
        Reload();
    }
}
