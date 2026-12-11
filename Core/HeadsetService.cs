using System.Diagnostics;
using System.IO;
using Colmillo.Core.Audio;
using Colmillo.Core.Logitech;

namespace Colmillo.Core;

/// <summary>
/// Audifonos Logitech G432: ecualizador en el propio audifono y volumen del microfono. Se abre
/// en cada uso (en la bandeja no queda nada abierto) y se reaplica al enchufarlo.
/// </summary>
public sealed class HeadsetService
{
    /// <summary>Puntos de partida (dB por banda, en las frecuencias de <see cref="DefaultBands"/>).</summary>
    public static readonly (string Key, string Name, double[] Gains)[] Presets =
    [
        ("plano", "Plano", [0, 0, 0, 0, 0]),
        ("graves", "Más graves", [6, 3, 0, 0, 0]),
        ("fps", "Pasos (FPS)", [-4, -2, 1, 5, 3]),
        ("voz", "Voz", [-3, -1, 3, 4, 1]),
        ("musica", "Música", [3, 1, -1, 2, 3]),
        ("cine", "Cine", [4, 1, -1, 2, 4]),
    ];

    public static List<EqBand> DefaultBands(double[]? gains = null) =>
    [
        new(80, 0.9, gains?[0] ?? 0),
        new(250, 1.0, gains?[1] ?? 0),
        new(1000, 1.0, gains?[2] ?? 0),
        new(4000, 1.0, gains?[3] ?? 0),
        new(12000, 0.9, gains?[4] ?? 0),
    ];

    readonly AppSettings _settings;
    readonly SemaphoreSlim _io = new(1, 1);
    bool _searched;

    public bool Available { get; private set; }
    public string? LastError { get; private set; }
    public event Action? StateChanged;

    public HeadsetService(AppSettings settings) => _settings = settings;

    HeadsetProfile H => _settings.Headset;

    public string Status =>
        !_searched ? "Buscando…" :
        Available ? (H.Equalizer ? "Ecualizador activo" : "Conectado") :
        "Desconectado";

    /// <summary>G HUB reaplica su ecualizador al abrirse y cada vez que detecta el audifono.</summary>
    public static bool GHubRunning()
    {
        var procs = Process.GetProcessesByName("lghub_agent");
        foreach (var p in procs) p.Dispose();
        return procs.Length > 0;
    }

    public static void CloseGHub()
    {
        foreach (var name in new[] { "lghub", "lghub_agent", "lghub_system_tray" })
            foreach (var p in Process.GetProcessesByName(name))
            {
                try { p.Kill(entireProcessTree: true); }
                catch (Exception e) when (e is InvalidOperationException or System.ComponentModel.Win32Exception) { }
                finally { p.Dispose(); }
            }
    }

    /// <summary>Busca el audifono y le pone el ecualizador guardado (la primera vez, adopta el de G HUB).</summary>
    public Task ConnectAndApplyAsync() => Use(h =>
    {
        if (H.Bands is not { Count: G432Headset.Bands })
        {
            var saved = h.ReadSavedBands();
            H.Bands = saved.Count == G432Headset.Bands ? saved : DefaultBands();
            H.Preset = saved.Count == G432Headset.Bands ? "ghub" : "plano";
            App.Current.Dispatcher.BeginInvoke(App.Current.SaveSoon);
            DeviceLog.Write($"Audífono: ecualizador de partida {(H.Preset == "ghub" ? "el que dejó G HUB" : "plano")}");
        }
        h.SetEqualizer(H.Bands, H.Equalizer);
    });

    /// <summary>Tras un cambio de dispositivos USB: se busca de nuevo y, si aparecio, se aplica.</summary>
    public Task RecheckAsync()
    {
        var was = Available;
        return Task.Run(async () =>
        {
            await ConnectAndApplyAsync();
            if (was != Available) DeviceLog.Write($"Audífono G432: {(Available ? "conectado" : "desconectado")}");
        });
    }

    public Task<string?> ApplyAsync() => Task.Run(async () =>
    {
        await Use(h => h.SetEqualizer(H.Bands ?? DefaultBands(), H.Equalizer));
        return LastError;
    });

    async Task Use(Action<G432Headset> action)
    {
        await _io.WaitAsync().ConfigureAwait(false);
        var was = Available;
        try
        {
            await Task.Run(() =>
            {
                using var h = G432Headset.Open();
                Available = h is not null;
                if (h is null)
                {
                    LastError = "No se encontró el G432.";
                    return;
                }
                action(h);
                LastError = null;
            }).ConfigureAwait(false);
        }
        catch (Exception e) when (e is IOException or OperationCanceledException or UnauthorizedAccessException)
        {
            LastError = "El audífono no respondió. Si G HUB está abierto, ciérralo.";
            DeviceLog.Write($"Audífono: {e.Message}");
        }
        finally
        {
            _searched = true;
            _io.Release();
            if (was != Available || LastError is not null) StateChanged?.Invoke();
        }
    }

    /// <summary>Volumen del microfono del G432 (el control del propio adaptador USB). Null si no esta.</summary>
    public static HardwareVolume? Microphone() => AudioTopology.Find("G432", capture: true);

    /// <summary>Volumen de salida del G432.</summary>
    public static HardwareVolume? Output() => AudioTopology.Find("G432", capture: false);
}
