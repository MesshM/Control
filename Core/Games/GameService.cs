using System.ComponentModel;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Windows.Threading;

namespace Colmillo.Core.Games;

/// <summary>
/// Detecta cuando se abre un juego de la biblioteca y le pone su perfil (luz, mouse, grafica,
/// overlay, audifono); al cerrarlo vuelve todo como estaba. Revisa los procesos cada 3 s:
/// sin juego no hace nada mas.
/// <para>
/// Mientras el perfil esta puesto, los ajustes en memoria son los del juego pero en disco se
/// guardan los de antes (<see cref="AppSettings.SaveSource"/>): si Colmillo se cierra en medio
/// de una partida no queda el perfil del juego como el general.
/// </para>
/// </summary>
public sealed class GameService : IDisposable
{
    static readonly TimeSpan Poll = TimeSpan.FromSeconds(3);
    static readonly TimeSpan Rescan = TimeSpan.FromMinutes(10);

    /// <summary>Procesos que viven en la carpeta del juego pero no son el juego.</summary>
    static readonly string[] NotTheGame =
    [
        "crash", "report", "launcher", "setup", "unins", "redist", "helper", "anticheat", "easyanticheat",
        "battleye", "beservice", "update", "vc_redist", "dxsetup", "cefsharp", "qtwebengine", "client",
        "overlay", "webhelper", "install",
    ];

    readonly AppSettings _settings;
    readonly Dispatcher _ui;
    readonly Dictionary<int, string?> _paths = [];
    CancellationTokenSource? _stop;
    DateTime _scanned;
    AppSettings? _baseline;
    GameProfile? _applied;

    public List<Game> Library { get; private set; } = [];
    /// <summary>El juego abierto (de la biblioteca), con o sin perfil.</summary>
    public Game? Active { get; private set; }
    public int ActivePid { get; private set; }
    /// <summary>El perfil puesto ahora (null si no hay juego o no tiene perfil activo).</summary>
    public GameProfile? ActiveProfile => _applied;
    public event Action? Changed;

    public GameService(AppSettings settings, Dispatcher ui)
    {
        _settings = settings;
        _ui = ui;
    }

    public GameProfile? ProfileFor(string gameId) => _settings.GameProfiles.FirstOrDefault(p => p.GameId == gameId);

    public GameProfile GetOrCreateProfile(Game game)
    {
        if (ProfileFor(game.Id) is { } p) return p;
        p = new GameProfile { GameId = game.Id, Name = game.Name, Enabled = true };
        Capture(p);
        _settings.GameProfiles.Add(p);
        return p;
    }

    /// <summary>Llena un perfil con lo que esta puesto ahora (punto de partida para editarlo).</summary>
    public void Capture(GameProfile p)
    {
        var s = _baseline ?? _settings;
        p.Lighting = new LightingSnapshot
        {
            Effect = s.Device.Effect, Color1 = s.Device.Color1, Color2 = s.Device.Color2,
            Brightness = s.Device.Brightness, ReactiveSpeed = s.Device.ReactiveSpeed,
            Ram = Copy(s.Ram), Gpu = Copy(s.Gpu), Together = s.LightingTogether,
        };
        p.DpiStages = [.. s.Device.DpiStages];
        p.ActiveStage = s.Device.ActiveStage;
        p.PollingRate = s.Device.PollingRate;
        p.GpuTuning = s.GpuTuning == Gpu.GpuTuning.Unknown ? Gpu.GpuTuning.Balanced : s.GpuTuning;
        p.Fans = Copy(s.GpuFans);
        p.Metrics = s.Metrics.Clone();
        p.Metrics.Overlay = true;
        p.Headset = s.Headset.Clone();
    }

    static T Copy<T>(T value) =>
        System.Text.Json.JsonSerializer.Deserialize<T>(System.Text.Json.JsonSerializer.Serialize(value))!;

    public void Start()
    {
        _stop = new CancellationTokenSource();
        var token = _stop.Token;
        _ = Task.Run(async () =>
        {
            while (!token.IsCancellationRequested)
            {
                try
                {
                    Tick();
                }
                catch (Exception e) when (e is Win32Exception or InvalidOperationException or IOException)
                {
                }
                try { await Task.Delay(Poll, token); }
                catch (TaskCanceledException) { break; }
            }
        }, token);
    }

    /// <summary>Vuelve a leer la biblioteca (al abrir la seccion Juegos o al agregar uno).</summary>
    public List<Game> Refresh()
    {
        Library = GameLibrary.Scan(_settings.CustomGames);
        _scanned = DateTime.UtcNow;
        return Library;
    }

    void Tick()
    {
        if (DateTime.UtcNow - _scanned > Rescan) Refresh();
        var (game, pid) = FindRunning();
        if (game?.Id == Active?.Id) return;
        Active = game;
        ActivePid = pid;
        DeviceLog.Write(game is null ? "Juegos: se cerró el juego" : $"Juegos: abierto {game.Name} ({game.Source})");
        _ui.BeginInvoke(() =>
        {
            Apply(game is not null && _settings.GameProfilesOn ? ProfileFor(game.Id) is { Enabled: true } p ? p : null : null);
            Changed?.Invoke();
        });
    }

    /// <summary>El primer juego de la biblioteca con un proceso abierto (el que no es su lanzador).</summary>
    (Game?, int) FindRunning()
    {
        if (Library.Count == 0) return (null, 0);
        var dirs = Library.Select(g => (Game: g, Dir: Norm(g.InstallDir), Exe: g.Exe is null ? null : Norm(g.Exe))).ToArray();
        var alive = new HashSet<int>();
        foreach (var p in Process.GetProcesses())
        {
            using (p)
            {
                alive.Add(p.Id);
                if (p.Id <= 4) continue;
                if (!_paths.TryGetValue(p.Id, out var path)) _paths[p.Id] = path = ImagePath(p.Id);
                if (path is null) continue;
                var file = Path.GetFileNameWithoutExtension(path).ToLowerInvariant();
                foreach (var (game, dir, exe) in dirs)
                {
                    if (exe is not null ? path == exe : path.StartsWith(dir) && !NotTheGame.Any(file.Contains))
                        return (game, p.Id);
                }
            }
        }
        foreach (var dead in _paths.Keys.Where(k => !alive.Contains(k)).ToList()) _paths.Remove(dead);
        return (null, 0);
    }

    static string Norm(string path) => Path.GetFullPath(path).TrimEnd('\\').ToLowerInvariant() + (Path.HasExtension(path) ? "" : "\\");

    [DllImport("kernel32.dll", SetLastError = true)]
    static extern IntPtr OpenProcess(uint access, bool inherit, int pid);

    [DllImport("kernel32.dll")]
    static extern bool CloseHandle(IntPtr handle);

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)]
    static extern bool QueryFullProcessImageName(IntPtr process, int flags, StringBuilder name, ref int size);

    static string? ImagePath(int pid)
    {
        var h = OpenProcess(0x1000 /* QUERY_LIMITED_INFORMATION */, false, pid);
        if (h == IntPtr.Zero) return null;
        try
        {
            var sb = new StringBuilder(1024);
            var size = sb.Capacity;
            return QueryFullProcessImageName(h, 0, sb, ref size) ? sb.ToString().ToLowerInvariant() : null;
        }
        finally
        {
            CloseHandle(h);
        }
    }

    /// <summary>Pone el perfil (o vuelve a lo de antes con null) y lo manda a cada dispositivo.</summary>
    void Apply(GameProfile? profile)
    {
        if (_applied is not null) Restore();
        if (profile is null)
        {
            App.Current.UpdateOverlay(rebuild: true);
            return;
        }
        _baseline = _settings.Clone();
        _applied = profile;
        _settings.SaveSource = ForSave;
        var s = _settings;
        if (profile.UseLighting)
        {
            var l = profile.Lighting;
            s.Device.Effect = l.Effect;
            s.Device.Color1 = l.Color1;
            s.Device.Color2 = l.Color2;
            s.Device.Brightness = l.Brightness;
            s.Device.ReactiveSpeed = l.ReactiveSpeed;
            s.Ram = Copy(l.Ram);
            s.Gpu = Copy(l.Gpu);
            s.LightingTogether = l.Together;
            if (l.Together) s.SyncToMouse();
        }
        if (profile.UseMouse)
        {
            s.Device.DpiStages = [.. profile.DpiStages];
            s.Device.ActiveStage = profile.ActiveStage;
            s.Device.PollingRate = profile.PollingRate;
        }
        if (profile.UseGpuTuning) s.GpuTuning = profile.GpuTuning;
        if (profile.UseFans) s.GpuFans = Copy(profile.Fans);
        if (profile.UseHeadset) s.Headset = profile.Headset.Clone();
        DeviceLog.Write($"Juegos: perfil de {profile.Name} puesto");
        _ = Send(profile, _baseline);
        App.Current.UpdateOverlay(rebuild: true);
    }

    void Restore(bool send = true)
    {
        var b = _baseline!;
        var p = _applied!;
        var s = _settings;
        if (p.UseLighting)
        {
            s.Device.Effect = b.Device.Effect;
            s.Device.Color1 = b.Device.Color1;
            s.Device.Color2 = b.Device.Color2;
            s.Device.Brightness = b.Device.Brightness;
            s.Device.ReactiveSpeed = b.Device.ReactiveSpeed;
            s.Ram = b.Ram;
            s.Gpu = b.Gpu;
            s.LightingTogether = b.LightingTogether;
        }
        if (p.UseMouse)
        {
            s.Device.DpiStages = b.Device.DpiStages;
            s.Device.ActiveStage = b.Device.ActiveStage;
            s.Device.PollingRate = b.Device.PollingRate;
        }
        if (p.UseGpuTuning) s.GpuTuning = b.GpuTuning;
        if (p.UseFans) s.GpuFans = b.GpuFans;
        if (p.UseHeadset) s.Headset = b.Headset;
        s.SaveSource = null;
        _applied = null;
        _baseline = null;
        DeviceLog.Write($"Juegos: vuelve lo de antes de {p.Name}");
        // Lo que el perfil toco se manda de nuevo con lo de antes.
        if (send) _ = Send(p, null);
    }

    /// <summary>Manda a cada dispositivo lo que el perfil cambia.</summary>
    static async Task Send(GameProfile p, AppSettings? before)
    {
        var app = App.Current;
        var tasks = new List<Task>();
        if (p.UseLighting) tasks.Add(app.ApplyLightingTogetherAsync());
        if (p.UseMouse) tasks.Add(app.Device.ApplyPerformanceAsync());
        if (p.UseHeadset) tasks.Add(app.Headset.ApplyAsync());
        if (p.UseFans) tasks.Add(app.Amd.ApplyAsync());
        await Task.WhenAll(tasks);
        // El tuning va despues de la curva: volver a fabrica (lo pide el driver) la borraria.
        if (p.UseGpuTuning && app.Settings.GpuTuning != Gpu.GpuTuning.Unknown && app.Settings.GpuTuning != before?.GpuTuning)
            await app.Amd.SetTuningAsync(app.Settings.GpuTuning);
        _ = app.Dispatcher.BeginInvoke(app.MainWindowRefresh);
    }

    /// <summary>Lo que va a disco durante el juego: lo de ahora, con las partes del perfil como estaban antes.</summary>
    AppSettings ForSave()
    {
        var b = _baseline;
        var p = _applied;
        if (b is null || p is null) return _settings;
        var save = _settings.Clone();
        if (p.UseLighting)
        {
            save.Device.Effect = b.Device.Effect;
            save.Device.Color1 = b.Device.Color1;
            save.Device.Color2 = b.Device.Color2;
            save.Device.Brightness = b.Device.Brightness;
            save.Device.ReactiveSpeed = b.Device.ReactiveSpeed;
            save.Ram = b.Ram;
            save.Gpu = b.Gpu;
            save.LightingTogether = b.LightingTogether;
        }
        if (p.UseMouse)
        {
            save.Device.DpiStages = b.Device.DpiStages;
            save.Device.ActiveStage = b.Device.ActiveStage;
            save.Device.PollingRate = b.Device.PollingRate;
        }
        if (p.UseGpuTuning) save.GpuTuning = b.GpuTuning;
        if (p.UseFans) save.GpuFans = b.GpuFans;
        if (p.UseHeadset) save.Headset = b.Headset;
        return save;
    }

    /// <summary>Al editar el perfil del juego que esta abierto: se vuelve a poner con los cambios.</summary>
    public void Reapply()
    {
        if (Active is null) return;
        Apply(_settings.GameProfilesOn && ProfileFor(Active.Id) is { Enabled: true } p ? p : null);
        Changed?.Invoke();
    }

    public void Dispose()
    {
        _stop?.Cancel();
        // Al salir de Colmillo solo se devuelven los ajustes (ya se guardaron los de antes del juego).
        if (_applied is not null) Restore(send: false);
    }
}
