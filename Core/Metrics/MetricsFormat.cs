using System.Globalization;

namespace Colmillo.Core.Metrics;

/// <summary>Una linea del overlay: etiqueta y sus valores; cada valor puede pedir su color.</summary>
public sealed record OverlayLine(string Label, List<OverlayValue> Values, bool Graph = false);

/// <summary>Un valor del overlay. Tone: null (color normal), "bien", "medio" o "mal" (colores de FPS).</summary>
public sealed record OverlayValue(string Key, string Text, string? Tone = null);

/// <summary>Texto de cada metrica y las lineas del overlay, al estilo de RivaTuner.</summary>
public static class MetricsFormat
{
    static readonly CultureInfo Es = CultureInfo.GetCultureInfo("es");

    /// <summary>Valor de una metrica, o null si no hay dato (sin juego no hay FPS, etc.).</summary>
    public static string? Value(MetricsSnapshot s, string key, bool units = true)
    {
        var g = s.Gpu;
        var f = s.Frames;
        string U(string text, string unit) => units ? $"{text} {unit}" : text;
        return key switch
        {
            // Con ETW se cuentan los cuadros de la ventana en primer plano; si no, los del driver.
            "fps" => f is not null ? $"{f.Fps:0}" : g?.Fps is { } fps ? $"{fps}" : null,
            "fps_avg" => f is not null ? $"{f.Average:0}" : null,
            "fps_low1" => f is not null ? $"{f.Low1:0}" : null,
            "fps_low01" => f is not null ? $"{f.Low01:0}" : null,
            "fps_min" => f is not null ? $"{f.Min:0}" : null,
            "fps_max" => f is not null ? $"{f.Max:0}" : null,
            "frametime" => f is not null ? U(f.FrameTimeMs.ToString("0.0", Es), "ms") : null,
            "frame_graph" => null,
            "gpu_usage" => g?.Usage is { } u ? U($"{u:0}", "%") : null,
            "gpu_temp" => g?.Temperature is { } t and > 0 ? U($"{t:0}", "°C") : null,
            "gpu_hotspot" => g?.Hotspot is { } h and > 0 ? U($"{h:0}", "°C") : null,
            "gpu_clock" => g?.Clock is { } c ? U($"{c}", "MHz") : null,
            "vram_clock" => g?.VramClock is { } v ? U($"{v}", "MHz") : null,
            "vram" => g?.VramMb is { } m ? Gb(m, units) : null,
            "gpu_power" => g?.BoardPower is { } p and > 0 ? U($"{p:0}", "W") : null,
            "gpu_fan" => g?.FanRpm is { } r ? U($"{Math.Max(r, 0)}", "RPM") : null,
            "cpu_usage" => s.Cores.Length > 0 || s.CpuTotal.Usage > 0 ? U($"{s.CpuTotal.Usage:0}", "%") : g?.CpuUsage is { } cu ? U($"{cu:0}", "%") : null,
            "cpu_clock" => s.CpuTotal.Mhz > 0 ? Ghz(s.Cores.Length > 0 ? s.Cores.Max(c => c.Mhz) : s.CpuTotal.Mhz, units) : null,
            "cpu_temp" => s.CpuTctl is { } tc ? U($"{tc:0}", "°C") : null,
            "cpu_ccd" => s.CpuCcds.Length > 0 ? string.Join(" · ", s.CpuCcds.Select((c, i) => $"CCD{i + 1} {U($"{c:0}", "°C")}")) : null,
            "cpu_cores" => s.Cores.Length > 0 ? $"{s.Cores.Length} núcleos" : null,
            "ram" => s.RamTotalMb > 0 ? units ? $"{Gb(s.RamUsedMb, true)} de {Gb(s.RamTotalMb, true)}" : Gb(s.RamUsedMb, false) : null,
            _ => null,
        };
    }

    static string Gb(double mb, bool units) => (mb / 1024).ToString(mb >= 10240 ? "0" : "0.0", Es) + (units ? " GB" : "");
    static string Ghz(double mhz, bool units) => (mhz / 1000).ToString("0.00", Es) + (units ? " GHz" : "");

    /// <summary>Etiqueta corta de cada metrica para el modo lista y una linea.</summary>
    public static string ShortLabel(string key) => key switch
    {
        "fps" => "FPS",
        "fps_avg" => "PROM",
        "fps_low1" => "1%",
        "fps_low01" => "0,1%",
        "fps_min" => "MÍN",
        "fps_max" => "MÁX",
        "frametime" => "FT",
        "frame_graph" => "FT",
        "gpu_usage" => "GPU",
        "gpu_temp" => "GPU °",
        "gpu_hotspot" => "HOT",
        "gpu_clock" => "GPU MHz",
        "vram_clock" => "VRAM MHz",
        "vram" => "VRAM",
        "gpu_power" => "GPU W",
        "gpu_fan" => "FAN",
        "cpu_usage" => "CPU",
        "cpu_clock" => "CPU GHz",
        "cpu_temp" => "CPU °",
        "cpu_ccd" => "CCD",
        "cpu_cores" => "NÚCLEOS",
        "ram" => "RAM",
        _ => key,
    };

    /// <summary>Todas las metricas en el orden elegido (las que no estan en el orden van al final).</summary>
    public static List<MetricCatalog.Item> Ordered(MetricsProfile profile)
    {
        var all = MetricCatalog.All.ToDictionary(m => m.Key);
        var list = profile.Order.Where(all.ContainsKey).Distinct().Select(k => all[k]).ToList();
        list.AddRange(MetricCatalog.All.Where(m => !list.Contains(m)));
        return list;
    }

    static string? Tone(MetricsSnapshot s, string key, MetricsProfile p)
    {
        if (!p.FpsColors || !key.StartsWith("fps")) return null;
        var text = Value(s, key, units: false);
        if (!double.TryParse(text, NumberStyles.Float, Es, out var v)) return null;
        return v < p.FpsBad ? "mal" : v < p.FpsWarn ? "medio" : "bien";
    }

    /// <summary>Lineas del overlay segun la disposicion elegida.</summary>
    public static List<OverlayLine> Lines(MetricsSnapshot s, MetricsProfile p)
    {
        var shown = Ordered(p).Where(m => p.Shown.Contains(m.Key)).ToList();
        var lines = new List<OverlayLine>();
        OverlayValue? V(MetricCatalog.Item m) =>
            Value(s, m.Key, p.ShowUnits) is { } text ? new OverlayValue(m.Key, text, Tone(s, m.Key, p)) : null;
        var graph = shown.Any(m => m.Key == "frame_graph") && s.Frames is { Recent.Length: > 2 };

        switch (p.Layout)
        {
            case "lista":
                foreach (var m in shown)
                {
                    if (m.Key == "frame_graph")
                    {
                        if (graph) lines.Add(new OverlayLine("FT", [], Graph: true));
                        continue;
                    }
                    if (m.Key == "cpu_cores")
                    {
                        foreach (var c in s.Cores)
                            lines.Add(new OverlayLine($"C{c.Index + 1}", [new("cpu_cores", $"{c.Usage,3:0} %   {Ghz(c.Mhz, p.ShowUnits)}")]));
                        continue;
                    }
                    if (V(m) is { } v) lines.Add(new OverlayLine(ShortLabel(m.Key), [v]));
                }
                break;

            case "linea":
                var values = new List<OverlayValue>();
                foreach (var m in shown.Where(m => m.Key is not "frame_graph" and not "cpu_cores"))
                    if (V(m) is { } v)
                        values.Add(p.ShowLabels ? v with { Text = $"{ShortLabel(m.Key)} {v.Text}" } : v);
                if (values.Count > 0) lines.Add(new OverlayLine("", values));
                if (graph) lines.Add(new OverlayLine("", [], Graph: true));
                break;

            default:
                // Un grupo por linea, en el orden en que aparece su primera metrica.
                foreach (var group in shown.GroupBy(m => m.Group))
                {
                    var vs = group.Where(m => m.Key is not "cpu_cores" and not "frame_graph").Select(V).OfType<OverlayValue>().ToList();
                    if (vs.Count > 0) lines.Add(new OverlayLine(group.Key, vs));
                    if (group.Key == "FPS" && graph) lines.Add(new OverlayLine("", [], Graph: true));
                    if (group.Any(m => m.Key == "cpu_cores"))
                        foreach (var c in s.Cores)
                            lines.Add(new OverlayLine($"C{c.Index + 1}", [new("cpu_cores", $"{c.Usage,3:0} %   {Ghz(c.Mhz, p.ShowUnits)}")]));
                }
                break;
        }
        return lines;
    }
}
