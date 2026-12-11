using System.IO;
using System.Text.Json;
using System.Text.Json.Serialization;
using Colmillo.Core.Macros;
using Colmillo.Core.Razer;

namespace Colmillo.Core;

public sealed class DeviceProfile
{
    public List<int> DpiStages { get; set; } = [400, 800, 1600, 3200, 6400];
    /// <summary>Etapa activa, empieza en 1.</summary>
    public int ActiveStage { get; set; } = 3;
    public int PollingRate { get; set; } = 1000;
    public LightingEffect Effect { get; set; } = LightingEffect.Spectrum;
    public string Color1 { get; set; } = "#D7264F";
    public string Color2 { get; set; } = "#F5E6C8";
    public int ReactiveSpeed { get; set; } = 2;
    public int Brightness { get; set; } = 100;
    /// <summary>Clave: id de boton, con sufijo "h" para la capa Hypershift.</summary>
    public Dictionary<string, ButtonAction> Buttons { get; set; } = [];

    public static string Key(byte id, bool hypershift) => hypershift ? $"{id}h" : $"{id}";

    public ButtonAction Resolve(byte id, bool hypershift)
    {
        if (Buttons.TryGetValue(Key(id, hypershift), out var a) && a.Kind != ActionKind.Default) return a;
        return CobraButtons.Get(id).Factory;
    }
}

public sealed class RamProfile
{
    public Ram.RamEffect Effect { get; set; } = Ram.RamEffect.Spectrum;
    public string Color1 { get; set; } = "#D7264F";
    public string Color2 { get; set; } = "#F5E6C8";
    public int Brightness { get; set; } = 80;
    /// <summary>1 lento ... 5 rapido.</summary>
    public int Speed { get; set; } = 3;
    /// <summary>Respiracion alternando entre dos colores.</summary>
    public bool TwoColors { get; set; }
    /// <summary>Paleta propia (1-10 colores) para respiracion, dinamico y cometa por separado.</summary>
    public List<string> Palette { get; set; } = ["#D7264F", "#F5E6C8", "#3D5AFE"];
    /// <summary>Usar la paleta en vez de color 1 / color 2.</summary>
    public bool UsePalette { get; set; }
}

public sealed class GpuProfile
{
    public Gpu.GpuEffect Effect { get; set; } = Gpu.GpuEffect.Cycle;
    public string Color { get; set; } = "#D7264F";
    public int Brightness { get; set; } = 80;
    /// <summary>1 lento ... 5 rapido.</summary>
    public int Speed { get; set; } = 3;
}

/// <summary>Un punto de la curva del ventilador: a esta temperatura, esta velocidad.</summary>
public sealed class FanPoint
{
    public int Temperature { get; set; }
    /// <summary>Porcentaje de la velocidad maxima.</summary>
    public int Speed { get; set; }

    public FanPoint() { }
    public FanPoint(int temperature, int speed) => (Temperature, Speed) = (temperature, speed);
}

public sealed class GpuFanProfile
{
    /// <summary>False: curva de fabrica del driver. True: la curva de abajo, aplicada al iniciar.</summary>
    public bool Custom { get; set; }
    /// <summary>Cinco puntos, como la curva de AMD Adrenalin. Null hasta leer la del driver.</summary>
    public List<FanPoint>? Points { get; set; }
    /// <summary>Ventilador detenido por debajo de ~50 °C (lo decide el firmware).</summary>
    public bool ZeroRpm { get; set; } = true;
}

/// <summary>Overlay de metricas sobre los juegos (como RivaTuner con Afterburner).</summary>
public sealed class MetricsProfile
{
    public bool Overlay { get; set; }
    /// <summary>Mostrarlo solo cuando el driver cuenta FPS (hay un juego 3D abierto).</summary>
    public bool OnlyInGames { get; set; } = true;
    /// <summary>arriba-izq, arriba-der, abajo-izq, abajo-der.</summary>
    public string Corner { get; set; } = "arriba-izq";
    public int FontSize { get; set; } = 14;
    /// <summary>Claves de <see cref="Metrics.MetricCatalog"/> que se muestran.</summary>
    public List<string> Shown { get; set; } = ["fps", "fps_low1", "gpu_usage", "gpu_temp", "gpu_clock", "cpu_usage", "cpu_temp", "ram"];
    /// <summary>
    /// Orden de las metricas en el overlay (las que faltan van al final, en el orden del
    /// catalogo). Con "grupos", ordena tambien los grupos: manda la primera de cada uno.
    /// </summary>
    public List<string> Order { get; set; } = [];

    /// <summary>grupos (FPS, GPU, CPU...: una linea cada uno), lista (una por linea) o linea (todo en una).</summary>
    public string Layout { get; set; } = "grupos";
    public string FontFamily { get; set; } = "Segoe UI Variable Display";
    public bool Bold { get; set; } = true;
    /// <summary>Color de las etiquetas; vacio = el acento de Colmillo.</summary>
    public string LabelColor { get; set; } = "";
    public string ValueColor { get; set; } = "#FFFFFF";
    public string BackgroundColor { get; set; } = "#101014";
    /// <summary>0 (sin fondo) a 100.</summary>
    public int BackgroundOpacity { get; set; } = 44;
    public int CornerRadius { get; set; } = 8;
    public bool Shadow { get; set; } = true;
    public bool ShowLabels { get; set; } = true;
    /// <summary>Unidades (°C, MHz, %) junto a los valores.</summary>
    public bool ShowUnits { get; set; } = true;
    /// <summary>Distancia al borde de la pantalla, en px.</summary>
    public int OffsetX { get; set; } = 14;
    public int OffsetY { get; set; } = 14;
    /// <summary>Monitor (0 = principal) en el que va.</summary>
    public int Monitor { get; set; }
    /// <summary>Color de los FPS segun su valor: verde, amarillo bajo este, rojo bajo el otro.</summary>
    public bool FpsColors { get; set; } = true;
    public int FpsWarn { get; set; } = 60;
    public int FpsBad { get; set; } = 30;
    public int GraphWidth { get; set; } = 180;
    public int GraphHeight { get; set; } = 36;
    public string GraphColor { get; set; } = "";

    /// <summary>Copia (los perfiles de juego guardan la suya).</summary>
    public MetricsProfile Clone()
    {
        var c = (MetricsProfile)MemberwiseClone();
        c.Shown = [.. Shown];
        c.Order = [.. Order];
        return c;
    }
}

/// <summary>Audifonos Logitech G432.</summary>
public sealed class HeadsetProfile
{
    /// <summary>False: EQ plano en el audifono.</summary>
    public bool Equalizer { get; set; } = true;
    /// <summary>Las 5 bandas. Null hasta conectar la primera vez (se adopta lo que dejo G HUB).</summary>
    public List<Logitech.EqBand>? Bands { get; set; }
    /// <summary>Clave del punto de partida elegido ("ghub" si vino de G HUB, "propio" si se toco).</summary>
    public string Preset { get; set; } = "plano";
    /// <summary>Cerrar G HUB al iniciar: si sigue abierto vuelve a poner su ecualizador.</summary>
    public bool CloseGHub { get; set; }

    public HeadsetProfile Clone() => new()
    {
        Equalizer = Equalizer,
        Bands = Bands?.Select(b => new Logitech.EqBand(b.Frequency, b.Q, b.Gain)).ToList(),
        Preset = Preset,
        CloseGHub = CloseGHub,
    };
}

/// <summary>Iluminacion guardada en un perfil de juego: la de todos los dispositivos.</summary>
public sealed class LightingSnapshot
{
    public LightingEffect Effect { get; set; } = LightingEffect.Static;
    public string Color1 { get; set; } = "#D7264F";
    public string Color2 { get; set; } = "#F5E6C8";
    public int Brightness { get; set; } = 100;
    public int ReactiveSpeed { get; set; } = 2;
    public RamProfile Ram { get; set; } = new();
    public GpuProfile Gpu { get; set; } = new();
    public bool Together { get; set; }
}

/// <summary>
/// Lo que cambia mientras un juego esta abierto. Cada parte tiene su "Use...": lo que no se
/// marca queda como esta. Al cerrar el juego vuelve todo a lo de antes.
/// </summary>
public sealed class GameProfile
{
    public string GameId { get; set; } = "";
    public string Name { get; set; } = "";
    public bool Enabled { get; set; } = true;

    public bool UseLighting { get; set; }
    public LightingSnapshot Lighting { get; set; } = new();

    public bool UseMouse { get; set; }
    public List<int> DpiStages { get; set; } = [400, 800, 1600, 3200, 6400];
    public int ActiveStage { get; set; } = 3;
    public int PollingRate { get; set; } = 1000;

    public bool UseGpuTuning { get; set; }
    public Core.Gpu.GpuTuning GpuTuning { get; set; } = Core.Gpu.GpuTuning.Balanced;

    public bool UseFans { get; set; }
    public GpuFanProfile Fans { get; set; } = new();

    public bool UseMetrics { get; set; }
    public MetricsProfile Metrics { get; set; } = new() { Overlay = true };

    public bool UseHeadset { get; set; }
    public HeadsetProfile Headset { get; set; } = new();
}

public sealed class AppSettings
{
    public string Theme { get; set; } = "sistema";
    public bool StartWithWindows { get; set; } = true;
    public bool CloseToTray { get; set; } = true;
    public DeviceProfile Device { get; set; } = new();
    public List<Macro> Macros { get; set; } = [];
    public RamProfile Ram { get; set; } = new();
    public GpuProfile Gpu { get; set; } = new();
    public GpuFanProfile GpuFans { get; set; } = new();
    public MetricsProfile Metrics { get; set; } = new();
    public HeadsetProfile Headset { get; set; } = new();
    public List<GameProfile> GameProfiles { get; set; } = [];
    public List<Games.CustomGame> CustomGames { get; set; } = [];
    /// <summary>Aplicar los perfiles de juego al abrirlos.</summary>
    public bool GameProfilesOn { get; set; } = true;
    /// <summary>Instalacion de drivers: "abrir" el instalador del fabricante o "silenciosa".</summary>
    public string DriverInstall { get; set; } = "abrir";

    /// <summary>
    /// Mientras un perfil de juego esta puesto, lo que se guarda en disco es esto (los ajustes
    /// de antes del juego en las partes que el perfil cambio). Lo pone el servicio de juegos.
    /// </summary>
    [JsonIgnore]
    public Func<AppSettings>? SaveSource { get; set; }

    /// <summary>Copia completa (por JSON: no comparte listas con el original).</summary>
    public AppSettings Clone() => JsonSerializer.Deserialize<AppSettings>(JsonSerializer.Serialize(this, Json), Json)!;
    /// <summary>Perfil de la grafica (silencioso, equilibrado, rage, overclock automatico). Unknown: no tocar.</summary>
    public Core.Gpu.GpuTuning GpuTuning { get; set; } = Core.Gpu.GpuTuning.Unknown;
    /// <summary>Detener al iniciar el servicio de Kingston FURY CTRL, que pisa la luz de la RAM.</summary>
    public bool StopLightingConflicts { get; set; } = true;
    /// <summary>
    /// Ritmo de la respiracion de la RAM en "todos juntos" (1 rapido ... 9 lento), para que
    /// siga a la del mouse, que el firmware fija. Se calibra en Ajustes.
    /// </summary>
    public int SyncBreathStep { get; set; } = 9;
    /// <summary>Iluminacion de todos los dispositivos junta (solo efectos que tienen todos).</summary>
    public bool LightingTogether { get; set; } = true;
    /// <summary>Esquema de cursores de Windows que habia antes del primer cambio, para poder volver.</summary>
    public string? OriginalCursorScheme { get; set; }

    /// <summary>
    /// En "todos juntos" manda el mouse: la RAM y la grafica copian su efecto, colores y
    /// brillo. Lo que no existe en ellas (reactivo) queda en estatico; la grafica solo
    /// tiene un color, el primero.
    /// </summary>
    public void SyncToMouse()
    {
        Gpu.Effect = Device.Effect switch
        {
            LightingEffect.Off => Core.Gpu.GpuEffect.Off,
            LightingEffect.Spectrum => Core.Gpu.GpuEffect.Cycle,
            LightingEffect.Breathing or LightingEffect.BreathingDual or LightingEffect.BreathingRandom => Core.Gpu.GpuEffect.Pulse,
            _ => Core.Gpu.GpuEffect.Static,
        };
        Gpu.Color = Device.Color1;
        Gpu.Brightness = Device.Brightness;
        Gpu.Speed = Ram.Speed;

        Ram.Effect = Device.Effect switch
        {
            LightingEffect.Off => Core.Ram.RamEffect.Off,
            LightingEffect.Spectrum => Core.Ram.RamEffect.Spectrum,
            LightingEffect.Breathing or LightingEffect.BreathingDual or LightingEffect.BreathingRandom => Core.Ram.RamEffect.Breathing,
            _ => Core.Ram.RamEffect.Static,
        };
        Ram.TwoColors = Device.Effect == LightingEffect.BreathingDual;
        Ram.Color1 = Device.Color1;
        Ram.Color2 = Device.Color2;
        Ram.Brightness = Device.Brightness;
    }

    static readonly string Dir = Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "Colmillo");
    static readonly string FilePath = Path.Combine(Dir, "ajustes.json");

    static readonly JsonSerializerOptions Json = new()
    {
        WriteIndented = true,
        Converters = { new JsonStringEnumConverter() },
        DefaultIgnoreCondition = JsonIgnoreCondition.WhenWritingNull,
    };

    public static AppSettings Load()
    {
        try
        {
            if (File.Exists(FilePath))
                return JsonSerializer.Deserialize<AppSettings>(File.ReadAllText(FilePath), Json) ?? new();
        }
        catch (JsonException)
        {
            // Un archivo roto no puede impedir que la app arranque: se guarda aparte y se empieza de cero.
            File.Copy(FilePath, FilePath + ".roto", overwrite: true);
        }
        return new();
    }

    public void Save()
    {
        Directory.CreateDirectory(Dir);
        // Escritura atomica: si se corta la luz a mitad, queda el archivo anterior.
        var tmp = FilePath + ".tmp";
        File.WriteAllText(tmp, JsonSerializer.Serialize(SaveSource?.Invoke() ?? this, Json));
        File.Move(tmp, FilePath, overwrite: true);
    }
}
