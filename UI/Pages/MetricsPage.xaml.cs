using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using Colmillo.Core;
using Colmillo.Core.Metrics;
using Colmillo.Shell;

namespace Colmillo.UI.Pages;

/// <summary>
/// Overlay de metricas: encenderlo, donde va, como se ve y que muestra, con vista previa en
/// vivo. Tambien edita el overlay de un perfil de juego (lo abre la seccion Juegos).
/// </summary>
public partial class MetricsPage : PageBase
{
    static MetricsService Metrics => App.Current.Metrics;

    readonly MetricsProfile _m;
    readonly bool _forGame;
    readonly Dictionary<string, TextBlock> _values = [];
    readonly List<(Slider Slider, Func<int> Get)> _sliders = [];
    readonly List<(CheckBox Box, Func<bool> Get)> _switches = [];
    string _colorTarget = "label";
    MetricsSnapshot? _last;

    MetricsProfile M => _m;

    /// <param name="profile">El overlay de un perfil de juego; null para el general.</param>
    public MetricsPage(MetricsProfile? profile = null, string? gameName = null)
    {
        _m = profile ?? App.Current.Settings.Metrics;
        _forGame = profile is not null;
        InitializeComponent();
        if (gameName is not null)
        {
            ((TextBlock)((StackPanel)Content).Children[0]).Text = $"Métricas · {gameName}";
            ((TextBlock)((StackPanel)Content).Children[1]).Text = "El overlay mientras este juego está abierto. Al cerrarlo vuelve el general.";
        }
        BuildControls();
        BuildGroups();
        Picker.ColorChanged += hex =>
        {
            if (Loading) return;
            switch (_colorTarget)
            {
                case "label": M.LabelColor = hex; break;
                case "value": M.ValueColor = hex; break;
                case "background": M.BackgroundColor = hex; break;
                default: M.GraphColor = hex; break;
            }
            Changed();
        };
        Metrics.Updated += OnUpdated;
        Metrics.Start();
        Unloaded += (_, _) =>
        {
            Metrics.Updated -= OnUpdated;
            Metrics.Stop();
        };
        Reload();
    }

    public override void Reload()
    {
        Loading = true;
        OverlayOn.IsChecked = M.Overlay;
        OnlyGames.IsChecked = M.OnlyInGames;
        foreach (var r in Corners.Children.OfType<RadioButton>())
            r.IsChecked = (string)r.Tag == M.Corner;
        foreach (var r in Layouts.Children.OfType<RadioButton>())
            r.IsChecked = (string)r.Tag == M.Layout;
        foreach (var r in ColorTargets.Children.OfType<RadioButton>())
            r.IsChecked = (string)r.Tag == _colorTarget;
        FontBox.SelectedItem = FontBox.Items.OfType<string>().FirstOrDefault(f => f == M.FontFamily) ?? FontBox.Items.OfType<string>().FirstOrDefault();
        var monitors = MetricsOverlay.Monitors();
        MonitorBox.Items.Clear();
        for (var i = 0; i < monitors.Count; i++)
            MonitorBox.Items.Add(i == 0 ? $"Principal ({monitors[i].Width:0}×{monitors[i].Height:0})" : $"Monitor {i + 1} ({monitors[i].Width:0}×{monitors[i].Height:0})");
        MonitorBox.SelectedIndex = Math.Clamp(M.Monitor, 0, Math.Max(0, monitors.Count - 1));
        MonitorRow.Visibility = monitors.Count > 1 ? Visibility.Visible : Visibility.Collapsed;
        foreach (var (slider, get) in _sliders) slider.Value = get();
        foreach (var (box, get) in _switches) box.IsChecked = get();
        SetPicker();
        HotKeyText.Text = App.Current.OverlayHotKeyRegistered
            ? "Ctrl + Shift + O lo muestra u oculta en cualquier momento, también jugando."
            : "Ctrl + Shift + O no se pudo registrar: otro programa ya lo usa.";
        CpuNote.Text = !RyzenTemperature.ModuleBundled
            ? "La temperatura del CPU necesita el módulo AMDFamily17 de PawnIO, que todavía no está incluido."
            : !SystemIntegration.IsElevated
                ? "La temperatura del CPU necesita que Colmillo corra como administrador (como la RAM)."
                : "Los Ryzen no tienen un sensor por núcleo: se muestra Tctl (la del ventilador) y una por CCD. Por núcleo hay uso y reloj.";
        FpsNote.Text = SystemIntegration.IsElevated
            ? "Promedio, 1 % y 0,1 % bajo, mínimo, máximo y tiempo de cuadro se miden como PresentMon (eventos de Windows de cada cuadro de la ventana en primer plano), sobre los últimos 30 s."
            : "Promedio, 1 % bajo y tiempo de cuadro necesitan que Colmillo corra como administrador; sin eso quedan solo los FPS del driver.";
        Loading = false;
        RenderPreview();
    }

    void BuildControls()
    {
        foreach (var name in Fonts.SystemFontFamilies.Select(f => f.Source).Order())
            FontBox.Items.Add(name);
        if (!FontBox.Items.Contains(M.FontFamily)) FontBox.Items.Insert(0, M.FontFamily);

        Offsets.Children.Add(SliderRow("DESPLAZAMIENTO HORIZONTAL", 0, 600, () => M.OffsetX, v => M.OffsetX = v, "px"));
        Offsets.Children.Add(SliderRow("DESPLAZAMIENTO VERTICAL", 0, 600, () => M.OffsetY, v => M.OffsetY = v, "px"));

        Sliders.Children.Add(SliderRow("TAMAÑO DEL TEXTO", 9, 32, () => M.FontSize, v => M.FontSize = v, "px"));
        Sliders.Children.Add(SliderRow("OPACIDAD DEL FONDO", 0, 100, () => M.BackgroundOpacity, v => M.BackgroundOpacity = v, "%"));
        Sliders.Children.Add(SliderRow("ESQUINAS", 0, 20, () => M.CornerRadius, v => M.CornerRadius = v, "px"));
        Sliders.Children.Add(SliderRow("ANCHO DEL GRÁFICO", 80, 480, () => M.GraphWidth, v => M.GraphWidth = v, "px"));
        Sliders.Children.Add(SliderRow("ALTO DEL GRÁFICO", 16, 120, () => M.GraphHeight, v => M.GraphHeight = v, "px"));
        Sliders.Children.Add(SliderRow("FPS EN AMARILLO POR DEBAJO DE", 10, 240, () => M.FpsWarn, v => M.FpsWarn = v, "FPS"));
        Sliders.Children.Add(SliderRow("FPS EN ROJO POR DEBAJO DE", 5, 200, () => M.FpsBad, v => M.FpsBad = v, "FPS"));

        Switches.Children.Add(SwitchItem("Etiquetas", () => M.ShowLabels, v => M.ShowLabels = v));
        Switches.Children.Add(SwitchItem("Unidades", () => M.ShowUnits, v => M.ShowUnits = v));
        Switches.Children.Add(SwitchItem("Negrita", () => M.Bold, v => M.Bold = v));
        Switches.Children.Add(SwitchItem("Sombra", () => M.Shadow, v => M.Shadow = v));
        Switches.Children.Add(SwitchItem("FPS con color", () => M.FpsColors, v => M.FpsColors = v));
    }

    FrameworkElement SliderRow(string label, int min, int max, Func<int> get, Action<int> set, string unit)
    {
        var panel = new StackPanel { Margin = new Thickness(0, 0, 0, 10) };
        var head = new Grid();
        head.Children.Add(new TextBlock { Style = (Style)FindResource("Label"), Text = label, Margin = new Thickness(2, 0, 0, 4) });
        var value = new TextBlock { Style = (Style)FindResource("Body"), HorizontalAlignment = HorizontalAlignment.Right, Foreground = Res("Accent600") };
        head.Children.Add(value);
        var slider = new Slider { Minimum = min, Maximum = max, IsSnapToTickEnabled = true, TickFrequency = 1 };
        slider.ValueChanged += (_, e) =>
        {
            value.Text = $"{(int)e.NewValue} {unit}";
            if (Loading) return;
            set((int)e.NewValue);
            Changed();
        };
        panel.Children.Add(head);
        panel.Children.Add(slider);
        _sliders.Add((slider, get));
        return panel;
    }

    FrameworkElement SwitchItem(string label, Func<bool> get, Action<bool> set)
    {
        var box = new CheckBox
        {
            Style = (Style)FindResource("Switch"),
            Content = new TextBlock { Style = (Style)FindResource("Body"), Text = label },
            Margin = new Thickness(0, 0, 22, 8),
        };
        box.Checked += (_, _) => { if (!Loading) { set(true); Changed(); } };
        box.Unchecked += (_, _) => { if (!Loading) { set(false); Changed(); } };
        _switches.Add((box, get));
        return box;
    }

    void BuildGroups()
    {
        Groups.Children.Clear();
        _values.Clear();
        var ordered = MetricsFormat.Ordered(M);
        for (var i = 0; i < ordered.Count; i++)
        {
            var item = ordered[i];
            var value = new TextBlock { Style = (Style)FindResource("Body"), Foreground = Res("Accent600"), MinWidth = 110, TextAlignment = TextAlignment.Right, VerticalAlignment = VerticalAlignment.Center };
            _values[item.Key] = value;
            var row = new DockPanel { Margin = new Thickness(0, 4, 0, 0) };
            var up = Arrow("", i > 0, () => Move(item.Key, -1));
            var down = Arrow("", i < ordered.Count - 1, () => Move(item.Key, +1));
            var group = new TextBlock
            {
                Style = (Style)FindResource("Label"), Width = 66, VerticalAlignment = VerticalAlignment.Center,
                Text = item.Group switch { "GPU" => "GRÁFICA", var g => g },
            };
            var check = new CheckBox { Style = (Style)FindResource("Switch"), IsChecked = M.Shown.Contains(item.Key), Content = new TextBlock { Style = (Style)FindResource("Body"), Text = item.Label } };
            check.Checked += (_, _) => Toggle(item.Key, true);
            check.Unchecked += (_, _) => Toggle(item.Key, false);
            DockPanel.SetDock(down, Dock.Right);
            DockPanel.SetDock(up, Dock.Right);
            DockPanel.SetDock(value, Dock.Right);
            DockPanel.SetDock(group, Dock.Left);
            row.Children.Add(down);
            row.Children.Add(up);
            row.Children.Add(value);
            row.Children.Add(group);
            row.Children.Add(check);
            Groups.Children.Add(row);
        }
        if ((_last ?? Metrics.Last) is { } last) Show(last);
    }

    Button Arrow(string glyph, bool enabled, Action onClick)
    {
        var b = new Button
        {
            Style = (Style)FindResource("IconButton"), Content = glyph, Width = 30, Height = 30,
            IsEnabled = enabled, Opacity = enabled ? 1 : 0.3, Margin = new Thickness(4, 0, 0, 0),
            ToolTip = glyph == "" ? "Subir" : "Bajar",
        };
        b.Click += (_, _) => onClick();
        return b;
    }

    void Move(string key, int delta)
    {
        var order = MetricsFormat.Ordered(M).Select(m => m.Key).ToList();
        var i = order.IndexOf(key);
        var j = i + delta;
        if (i < 0 || j < 0 || j >= order.Count) return;
        (order[i], order[j]) = (order[j], order[i]);
        M.Order = order;
        BuildGroups();
        Changed();
    }

    void OnUpdated(MetricsSnapshot s) => Dispatcher.BeginInvoke(() =>
    {
        _last = s;
        Show(s);
        RenderPreview();
    });

    void Show(MetricsSnapshot s)
    {
        foreach (var (key, block) in _values)
            block.Text = key == "frame_graph" ? (s.Frames is null ? "–" : "") : MetricsFormat.Value(s, key, M.ShowUnits) ?? "–";
    }

    void RenderPreview()
    {
        // Sin juego abierto no hay FPS: la vista previa usa uno de ejemplo para que se vea todo.
        var live = _last is { } l && (l.Frames is not null || l.Gpu?.Fps is not null);
        Preview.Content = OverlayView.Build(live ? _last! : Merge(_last), M);
        PreviewNote.Text = live ? "Vista previa con los valores de ahora." : "Vista previa con valores de ejemplo para FPS (no hay un juego abierto).";
    }

    /// <summary>Los valores reales del sistema con FPS de ejemplo.</summary>
    static MetricsSnapshot Merge(MetricsSnapshot? real)
    {
        var sample = OverlayView.Sample();
        if (real is null) return sample;
        var gpu = real.Gpu is { } g ? g with { Fps = sample.Gpu!.Fps } : sample.Gpu;
        return real with { Gpu = gpu, Frames = sample.Frames };
    }

    void SetPicker()
    {
        var hex = _colorTarget switch
        {
            "label" => M.LabelColor is { Length: 7 } c ? c : "#D7264F",
            "value" => M.ValueColor,
            "background" => M.BackgroundColor,
            _ => M.GraphColor is { Length: 7 } g ? g : M.ValueColor,
        };
        Picker.Set(hex);
        AccentButton.Visibility = _colorTarget is "label" or "graph" ? Visibility.Visible : Visibility.Collapsed;
        AccentButton.Content = _colorTarget == "label" ? "Usar el color de Colmillo" : "Igual que los valores";
    }

    /// <summary>Guarda, rehace la vista previa; el overlay toma el cambio en su proximo segundo.</summary>
    void Changed()
    {
        App.Current.SaveSoon();
        RenderPreview();
        App.Current.RefreshOverlay();
    }

    void Toggle(string key, bool on)
    {
        if (Loading) return;
        M.Shown.Remove(key);
        if (on) M.Shown.Add(key);
        Changed();
    }

    void Overlay_Changed(object sender, RoutedEventArgs e)
    {
        if (Loading) return;
        M.Overlay = OverlayOn.IsChecked == true;
        App.Current.SaveSoon();
        // El de un juego solo cuenta mientras ese juego esta abierto.
        if (_forGame) App.Current.RefreshOverlay();
        else App.Current.UpdateOverlay();
    }

    void OnlyGames_Changed(object sender, RoutedEventArgs e)
    {
        if (Loading) return;
        M.OnlyInGames = OnlyGames.IsChecked == true;
        Changed();
    }

    void Corner_Checked(object sender, RoutedEventArgs e)
    {
        if (Loading) return;
        M.Corner = (string)((RadioButton)sender).Tag;
        Changed();
    }

    void Layout_Checked(object sender, RoutedEventArgs e)
    {
        if (Loading) return;
        M.Layout = (string)((RadioButton)sender).Tag;
        Changed();
    }

    void ColorTarget_Checked(object sender, RoutedEventArgs e)
    {
        _colorTarget = (string)((RadioButton)sender).Tag;
        Loading = true;
        SetPicker();
        Loading = false;
    }

    void Accent_Click(object sender, RoutedEventArgs e)
    {
        if (_colorTarget == "label") M.LabelColor = "";
        else M.GraphColor = "";
        Loading = true;
        SetPicker();
        Loading = false;
        Changed();
    }

    void Font_Changed(object sender, SelectionChangedEventArgs e)
    {
        if (Loading || FontBox.SelectedItem is not string font) return;
        M.FontFamily = font;
        Changed();
    }

    void Monitor_Changed(object sender, SelectionChangedEventArgs e)
    {
        if (Loading || MonitorBox.SelectedIndex < 0) return;
        M.Monitor = MonitorBox.SelectedIndex;
        Changed();
    }

    async void Reset_Click(object sender, RoutedEventArgs e)
    {
        if (!await Confirm("Restablecer la apariencia", "Vuelve fuente, colores, tamaños, posición y orden a como venían. Lo que se muestra no cambia.", "Restablecer", danger: false)) return;
        var d = new MetricsProfile();
        M.Layout = d.Layout;
        M.FontFamily = d.FontFamily;
        M.FontSize = d.FontSize;
        M.Bold = d.Bold;
        M.LabelColor = d.LabelColor;
        M.ValueColor = d.ValueColor;
        M.BackgroundColor = d.BackgroundColor;
        M.BackgroundOpacity = d.BackgroundOpacity;
        M.CornerRadius = d.CornerRadius;
        M.Shadow = d.Shadow;
        M.ShowLabels = d.ShowLabels;
        M.ShowUnits = d.ShowUnits;
        M.Corner = d.Corner;
        M.OffsetX = d.OffsetX;
        M.OffsetY = d.OffsetY;
        M.Monitor = d.Monitor;
        M.FpsColors = d.FpsColors;
        M.FpsWarn = d.FpsWarn;
        M.FpsBad = d.FpsBad;
        M.GraphWidth = d.GraphWidth;
        M.GraphHeight = d.GraphHeight;
        M.GraphColor = d.GraphColor;
        M.Order = [];
        BuildGroups();
        Reload();
        Changed();
    }
}
