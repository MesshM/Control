using System.Windows;
using System.Windows.Controls;
using Colmillo.Core;
using Colmillo.Core.Games;
using Colmillo.Core.Gpu;
using Colmillo.Core.Razer;
using Colmillo.UI.Controls;

namespace Colmillo.UI.Pages;

/// <summary>
/// El perfil de un juego: que cambia mientras esta abierto. Cada parte se activa por separado;
/// lo que no se marca queda como esta.
/// </summary>
public sealed class GameProfilePage : PageBase
{
    static GameService Games => App.Current.Games;

    readonly Game _game;
    readonly GameProfile _p;
    readonly StackPanel _root = new() { MaxWidth = 900, HorizontalAlignment = HorizontalAlignment.Left };

    public GameProfilePage(Game game)
    {
        _game = game;
        _p = Games.GetOrCreateProfile(game);
        App.Current.SaveSoon();
        Content = _root;
        Build();
        Loading = false;
    }

    void Changed()
    {
        if (Loading) return;
        App.Current.SaveSoon();
        if (Games.Active?.Id == _game.Id) Games.Reapply();
    }

    void Build()
    {
        Loading = true;
        _root.Children.Clear();
        var back = new Button { Style = (Style)FindResource("Outline"), Height = 30, Content = "← Juegos", HorizontalAlignment = HorizontalAlignment.Left, Margin = new Thickness(0, 0, 0, 14) };
        back.Click += (_, _) => Back();
        _root.Children.Add(back);
        _root.Children.Add(Text(_game.Name, "H1"));
        var sub = Text($"{_game.Source} · {_game.InstallDir}", "Sub");
        sub.Margin = new Thickness(0, 4, 0, 18);
        _root.Children.Add(sub);

        // ---------- General ----------
        var general = new StackPanel();
        general.Children.Add(Switch("Perfil activo", "Se pone al abrir el juego y al cerrarlo vuelve lo de antes.", _p.Enabled, v => _p.Enabled = v));
        var row = new WrapPanel { Margin = new Thickness(0, 14, 0, 0) };
        row.Children.Add(Action("Copiar lo que está puesto ahora", false, () =>
        {
            Games.Capture(_p);
            Changed();
            Build();
        }));
        row.Children.Add(Action("Quitar el perfil", true, async () =>
        {
            if (!await Confirm("Quitar el perfil", $"{_game.Name} vuelve a no cambiar nada al abrirse.", "Quitar")) return;
            Settings.GameProfiles.Remove(_p);
            Changed();
            if (Games.Active?.Id == _game.Id) Games.Reapply();
            Back();
        }));
        general.Children.Add(row);
        general.Children.Add(Note("\"Copiar lo que está puesto ahora\" toma la iluminación, el mouse, la gráfica, el overlay y el audífono tal como están: ajústalos en sus páginas y cópialos acá."));
        _root.Children.Add(Card(null, general));

        // ---------- Iluminacion ----------
        var light = new StackPanel();
        light.Children.Add(Switch("Iluminación propia", "Mouse, RAM y gráfica.", _p.UseLighting, v => _p.UseLighting = v));
        var l = _p.Lighting;
        light.Children.Add(Label("EFECTO"));
        light.Children.Add(Segments("light", [("Apagado", LightingEffect.Off), ("Estático", LightingEffect.Static), ("Respiración", LightingEffect.Breathing), ("Espectro", LightingEffect.Spectrum)],
            l.Effect, v => { l.Effect = v; l.Together = true; }));
        var picker = new ColorPicker { Margin = new Thickness(0, 12, 0, 0) };
        picker.Set(l.Color1);
        picker.ColorChanged += hex =>
        {
            l.Color1 = hex;
            l.Together = true;
            Changed();
        };
        light.Children.Add(picker);
        light.Children.Add(Slider("BRILLO", 0, 100, l.Brightness, "%", v => l.Brightness = v));
        light.Children.Add(Switch("Todos juntos", "La RAM y la gráfica copian el efecto y el color del mouse. Apágalo para conservar lo copiado de cada una.", l.Together, v => l.Together = v));
        _root.Children.Add(Card("Iluminación", light));

        // ---------- Mouse ----------
        var mouse = new StackPanel();
        mouse.Children.Add(Switch("Mouse propio", "Sensibilidad y frecuencia de sondeo del Razer Cobra.", _p.UseMouse, v => _p.UseMouse = v));
        var stage = Math.Clamp(_p.ActiveStage, 1, Math.Max(1, _p.DpiStages.Count)) - 1;
        if (_p.DpiStages.Count == 0) _p.DpiStages.Add(800);
        mouse.Children.Add(Slider("DPI", 100, 8500, _p.DpiStages[stage], "DPI", v => _p.DpiStages[stage] = v / 50 * 50, step: 50));
        mouse.Children.Add(Label("FRECUENCIA DE SONDEO"));
        mouse.Children.Add(Segments("poll", [("125 Hz", 125), ("500 Hz", 500), ("1000 Hz", 1000)], _p.PollingRate, v => _p.PollingRate = v));
        mouse.Children.Add(Note($"Cambia la etapa activa ({stage + 1} de {_p.DpiStages.Count}). Las demás etapas quedan como estaban al copiar."));
        _root.Children.Add(Card("Mouse", mouse));

        // ---------- Grafica ----------
        var gpu = new StackPanel();
        gpu.Children.Add(Switch("Modo propio", "Perfil del driver de AMD mientras juegas.", _p.UseGpuTuning, v => _p.UseGpuTuning = v));
        gpu.Children.Add(Segments("tuning", [("Silencioso", GpuTuning.Quiet), ("Equilibrado", GpuTuning.Balanced), ("Rage", GpuTuning.Rage), ("Overclock automático", GpuTuning.AutoOverclock)],
            _p.GpuTuning, v => _p.GpuTuning = v));
        var fans = Switch("Curva de ventiladores propia", null, _p.UseFans, v => _p.UseFans = v);
        fans.Margin = new Thickness(0, 18, 0, 0);
        gpu.Children.Add(fans);
        gpu.Children.Add(Segments("fans", [("De fábrica", "fabrica"), .. FansPage.PresetCurves.Select(c => (c.Name, c.Name))],
            _p.Fans.Custom ? FansPage.PresetCurves.FirstOrDefault(c => Same(c.Points, _p.Fans)).Name ?? "" : "fabrica",
            v => SetFans(v)));
        gpu.Children.Add(Note("Para una curva hecha a mano, déjala en Ventiladores y usa \"Copiar lo que está puesto ahora\"."));
        _root.Children.Add(Card("Gráfica", gpu));

        // ---------- Metricas ----------
        var metrics = new StackPanel();
        metrics.Children.Add(Switch("Overlay propio", "Qué se muestra, dónde y cómo se ve, solo en este juego.", _p.UseMetrics, v => _p.UseMetrics = v));
        var configure = Action("Configurar el overlay de este juego", false, () =>
        {
            if (Window.GetWindow(this) is MainWindow w) w.Navigate(new MetricsPage(_p.Metrics, _game.Name), $"Métricas de {_game.Name}");
        });
        configure.Margin = new Thickness(0, 14, 0, 0);
        metrics.Children.Add(configure);
        _root.Children.Add(Card("Métricas", metrics));

        // ---------- Audifono ----------
        var headset = new StackPanel();
        headset.Children.Add(Switch("Ecualizador propio", "Logitech G432.", _p.UseHeadset, v => _p.UseHeadset = v));
        headset.Children.Add(Segments("eq", [.. HeadsetService.Presets.Select(x => (x.Name, x.Key)), ("El que tengo ahora", "actual")],
            _p.Headset.Preset, v =>
            {
                if (v == "actual")
                {
                    _p.Headset = Settings.Headset.Clone();
                    return;
                }
                _p.Headset.Bands = HeadsetService.DefaultBands(HeadsetService.Presets.First(x => x.Key == v).Gains);
                _p.Headset.Preset = v;
                _p.Headset.Equalizer = true;
            }));
        _root.Children.Add(Card("Audífono", headset));
        Loading = false;
    }

    static bool Same((int T, int S)[] preset, GpuFanProfile fans) =>
        fans.Points is { } pts && pts.Count == preset.Length && pts.Zip(preset).All(x => x.First.Temperature == x.Second.T && x.First.Speed == x.Second.S);

    void SetFans(string key)
    {
        if (key == "fabrica")
        {
            _p.Fans.Custom = false;
            return;
        }
        var preset = FansPage.PresetCurves.First(c => c.Name == key).Points;
        var c = App.Current.Amd.Curve;
        _p.Fans.Points = [.. preset.Select(p => new FanPoint(
            c is null ? p.T : Math.Clamp(p.T, c.TempMin, c.TempMax),
            c is null ? p.S : Math.Clamp(p.S, c.SpeedMin, c.SpeedMax)))];
        _p.Fans.Custom = true;
    }

    void Back()
    {
        if (Window.GetWindow(this) is MainWindow w) w.Navigate(new GamesPage(), "Juegos");
    }

    // ---------- Piezas ----------

    Border Card(string? title, FrameworkElement content)
    {
        var panel = new StackPanel();
        if (title is not null)
        {
            var h = Text(title, "H2");
            h.Margin = new Thickness(0, 0, 0, 12);
            panel.Children.Add(h);
        }
        panel.Children.Add(content);
        return new Border { Style = (Style)FindResource("Card"), Child = panel, Margin = new Thickness(0, 0, 0, 18) };
    }

    CheckBox Switch(string label, string? hint, bool value, Action<bool> set)
    {
        var texts = new StackPanel();
        texts.Children.Add(Text(label, "Body"));
        if (hint is not null)
        {
            var h = Text(hint, "Sub");
            h.FontSize = 12;
            texts.Children.Add(h);
        }
        var box = new CheckBox { Style = (Style)FindResource("Switch"), Content = texts, IsChecked = value };
        box.Checked += (_, _) => { set(true); Changed(); };
        box.Unchecked += (_, _) => { set(false); Changed(); };
        return box;
    }

    static TextBlock Label(string text)
    {
        var t = Text(text, "Label");
        t.Margin = new Thickness(2, 16, 0, 6);
        return t;
    }

    static TextBlock Note(string text)
    {
        var t = Text(text, "Sub");
        t.FontSize = 12;
        t.Margin = new Thickness(2, 10, 0, 0);
        return t;
    }

    WrapPanel Segments<T>(string group, (string Label, T Value)[] options, T current, Action<T> set)
    {
        var panel = new WrapPanel { Margin = new Thickness(0, 8, 0, 0) };
        var name = $"{group}-{Guid.NewGuid():N}";
        foreach (var (label, value) in options)
        {
            var r = new RadioButton { Style = (Style)FindResource("Segment"), GroupName = name, Content = label, IsChecked = Equals(value, current) };
            r.Checked += (_, _) =>
            {
                if (Loading) return;
                set(value);
                Changed();
            };
            panel.Children.Add(r);
        }
        return panel;
    }

    FrameworkElement Slider(string label, int min, int max, int value, string unit, Action<int> set, int step = 1)
    {
        var panel = new StackPanel { Margin = new Thickness(0, 14, 0, 0) };
        var head = new Grid();
        head.Children.Add(Text(label, "Label"));
        var shown = new TextBlock { Style = (Style)FindResource("Body"), HorizontalAlignment = HorizontalAlignment.Right, Foreground = Res("Accent600"), Text = $"{value} {unit}" };
        head.Children.Add(shown);
        var slider = new Slider { Minimum = min, Maximum = max, TickFrequency = step, IsSnapToTickEnabled = true, Value = value, Margin = new Thickness(0, 6, 0, 0) };
        slider.ValueChanged += (_, e) =>
        {
            shown.Text = $"{(int)e.NewValue} {unit}";
            if (Loading) return;
            set((int)e.NewValue);
            Commit(() =>
            {
                Changed();
                return Task.CompletedTask;
            });
        };
        panel.Children.Add(head);
        panel.Children.Add(slider);
        return panel;
    }

    Button Action(string label, bool danger, Action onClick)
    {
        var b = new Button { Style = (Style)FindResource(danger ? "DangerButton" : "Outline"), Height = 32, Content = label, Margin = new Thickness(0, 0, 10, 0) };
        b.Click += (_, _) => onClick();
        return b;
    }
}
