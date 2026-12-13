//! Ajustes en %APPDATA%\Control\ajustes.json. El formato es el mismo de Colmillo (claves en
//! PascalCase y enums por nombre): la primera vez se copian los de %APPDATA%\Colmillo.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::util::{data_dir, old_data_dir, Rgb};

// ---------- Mouse (Razer Cobra) ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum LightingEffect {
    Off,
    #[default]
    Static,
    Breathing,
    BreathingDual,
    BreathingRandom,
    Spectrum,
    Reactive,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ActionKind {
    #[default]
    Default,
    Disabled,
    MouseButton,
    Key,
    Media,
    Dpi,
    DoubleClick,
    Turbo,
    Hypershift,
    /// No existen en el firmware: el boton manda una tecla F13-F24 y Control la cambia.
    Macro,
    Launch,
}

/// Lo que hace un boton del mouse.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct ButtonAction {
    pub kind: ActionKind,
    /// MouseButton y Turbo: 1 izq, 2 der, 3 rueda, 4, 5, 9/10 rueda arriba/abajo.
    pub button: u8,
    /// Key: uso HID del teclado (pagina 0x07).
    pub key_usage: u8,
    /// Key: modificadores USB (1 Ctrl, 2 Shift, 4 Alt, 8 Win; x16 los derechos).
    pub modifiers: u8,
    /// Media: uso de la pagina Consumer (0x0C).
    pub media_usage: u16,
    /// Dpi: 1 sube, 2 baja, 6 ciclo adelante, 7 ciclo atras.
    pub dpi_op: u8,
    /// Turbo: pulsaciones por segundo.
    pub turbo_rate: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub macro_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub launch_path: Option<String>,
}

impl Default for ButtonAction {
    fn default() -> Self {
        Self {
            kind: ActionKind::Default,
            button: 0,
            key_usage: 0,
            modifiers: 0,
            media_usage: 0,
            dpi_op: 0,
            turbo_rate: 10,
            macro_id: None,
            launch_path: None,
        }
    }
}

impl ButtonAction {
    pub fn mouse(id: u8) -> Self {
        Self { kind: ActionKind::MouseButton, button: id, ..Default::default() }
    }

    pub fn is_software(&self) -> bool {
        matches!(self.kind, ActionKind::Macro | ActionKind::Launch)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct DeviceProfile {
    pub dpi_stages: Vec<i32>,
    /// Etapa activa, empieza en 1.
    pub active_stage: i32,
    pub polling_rate: i32,
    pub effect: LightingEffect,
    pub color1: Rgb,
    pub color2: Rgb,
    pub reactive_speed: i32,
    pub brightness: i32,
    /// Distancia de despegue 1-3 (Synapse: 3). None: no se toca.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lift_off: Option<i32>,
    /// Clave: id de boton, con sufijo "h" para la capa Hypershift.
    pub buttons: BTreeMap<String, ButtonAction>,
}

impl Default for DeviceProfile {
    fn default() -> Self {
        Self {
            dpi_stages: vec![400, 800, 1600, 3200, 6400],
            active_stage: 3,
            polling_rate: 1000,
            effect: LightingEffect::Spectrum,
            color1: Rgb::parse("#D7264F"),
            color2: Rgb::parse("#F5E6C8"),
            reactive_speed: 2,
            brightness: 100,
            lift_off: None,
            buttons: BTreeMap::new(),
        }
    }
}

impl DeviceProfile {
    pub fn key(id: u8, hypershift: bool) -> String {
        if hypershift {
            format!("{id}h")
        } else {
            format!("{id}")
        }
    }

    /// Accion efectiva: la asignada o la de fabrica.
    pub fn resolve(&self, id: u8, hypershift: bool) -> ButtonAction {
        match self.buttons.get(&Self::key(id, hypershift)) {
            Some(a) if a.kind != ActionKind::Default => a.clone(),
            _ => crate::razer::factory_action(id),
        }
    }
}

// ---------- Macros ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum StepKind {
    #[default]
    KeyDown,
    KeyUp,
    MouseDown,
    MouseUp,
    Wheel,
    Delay,
    Text,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct MacroStep {
    pub kind: StepKind,
    /// Tecla virtual (VK_*) para KeyDown/KeyUp.
    pub vk: u16,
    /// Boton: 1 izq, 2 der, 3 medio, 4 X1, 5 X2. En Wheel, el delta en muescas.
    pub button: i32,
    pub delay_ms: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum PlaybackMode {
    /// Una vez por pulsacion.
    #[default]
    Once,
    /// Repite mientras el boton siga apretado.
    WhileHeld,
    /// Una pulsacion arranca, otra detiene.
    Toggle,
    /// Repite N veces.
    Repeat,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Macro {
    pub id: String,
    pub name: String,
    pub mode: PlaybackMode,
    pub repeat_count: i32,
    pub steps: Vec<MacroStep>,
}

impl Default for Macro {
    fn default() -> Self {
        Self { id: new_id(), name: "Macro nuevo".into(), mode: PlaybackMode::Once, repeat_count: 3, steps: vec![] }
    }
}

/// Id corto al azar (10 hex), como el Guid recortado de Colmillo.
pub fn new_id() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let t = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let mut x = (t as u64) ^ 0x9E37_79B9_7F4A_7C15;
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51_afd7_ed55_8ccd);
    x ^= x >> 33;
    format!("{:010x}", x & 0xFF_FFFF_FFFF)
}

// ---------- RAM y grafica ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum RamEffect {
    Off,
    #[default]
    Static,
    Breathing,
    Spectrum,
    Rainbow,
    Dynamic,
    Comet,
    Flame,
    Twilight,
    // Los de Kingston FURY CTRL (API v2 de los Beast Refresh, ver PROTOCOLO.md).
    Wave,
    Ecg,
    ElectricCurrent,
    CountDown,
    Fury,
    Running,
    Slide,
    Cross,
    Snake,
    Rain,
    Firework,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct RamProfile {
    pub effect: RamEffect,
    pub color1: Rgb,
    pub color2: Rgb,
    pub brightness: i32,
    /// 1 lento ... 5 rapido.
    pub speed: i32,
    /// Respiracion alternando entre dos colores.
    pub two_colors: bool,
    /// Paleta propia (1-10 colores) para respiracion, dinamico y cometa por separado.
    pub palette: Vec<Rgb>,
    pub use_palette: bool,
    /// Color de fondo (los LED apagados) en ECG, corriente, cuenta regresiva, Fury y recorridos.
    pub background: Rgb,
}

impl Default for RamProfile {
    fn default() -> Self {
        Self {
            effect: RamEffect::Spectrum,
            color1: Rgb::parse("#D7264F"),
            color2: Rgb::parse("#F5E6C8"),
            brightness: 80,
            speed: 3,
            two_colors: false,
            palette: vec![Rgb::parse("#D7264F"), Rgb::parse("#F5E6C8"), Rgb::parse("#3D5AFE")],
            use_palette: false,
            background: Rgb::new(16, 16, 16),
        }
    }
}

/// Efectos con los numeros de la interfaz de Gigabyte (GvLedEx.LedEffect).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum GpuEffect {
    Off,
    #[default]
    Static,
    Pulse,
    Flash,
    DoubleFlash,
    Cycle,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct GpuProfile {
    pub effect: GpuEffect,
    pub color: Rgb,
    pub brightness: i32,
    /// 1 lento ... 5 rapido.
    pub speed: i32,
}

impl Default for GpuProfile {
    fn default() -> Self {
        Self { effect: GpuEffect::Cycle, color: Rgb::parse("#D7264F"), brightness: 80, speed: 3 }
    }
}

/// Un punto de la curva del ventilador: a esta temperatura, esta velocidad (%).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct FanPoint {
    pub temperature: i32,
    pub speed: i32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct GpuFanProfile {
    /// False: curva de fabrica del driver. True: la de abajo, aplicada al iniciar.
    pub custom: bool,
    /// Cinco puntos, como la curva de AMD Adrenalin. None hasta leer la del driver.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub points: Option<Vec<FanPoint>>,
    /// Ventilador detenido por debajo de ~50 °C (lo decide el firmware).
    pub zero_rpm: bool,
}

impl Default for GpuFanProfile {
    fn default() -> Self {
        Self { custom: false, points: None, zero_rpm: true }
    }
}

/// Perfil de la grafica. Unknown: no se toca.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum GpuTuning {
    #[default]
    Unknown,
    Quiet,
    Balanced,
    Rage,
    AutoOverclock,
    AutoUndervolt,
    /// Valores propios (frecuencia, voltaje, VRAM y potencia), como el ajuste manual de Adrenalin.
    Manual,
}

/// Ajuste manual de la grafica (ADLX). None: el valor de fabrica.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct GpuManual {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_frequency: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_frequency: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voltage: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vram_max: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory_timing: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub power_limit: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tdc_limit: Option<i32>,
}

/// Perfil de overclock con nombre: los valores del ajuste manual de la grafica. Se cambia
/// de uno a otro (o a "sin overclock") desde la pagina Overclock o el icono de la bandeja.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct GpuOcProfile {
    pub name: String,
    pub manual: GpuManual,
}

// ---------- Metricas ----------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct MetricsProfile {
    pub overlay: bool,
    /// Mostrarlo solo cuando hay un juego 3D contando cuadros.
    pub only_in_games: bool,
    /// arriba-izq, arriba-centro, arriba-der, abajo-izq, abajo-centro, abajo-der.
    pub corner: String,
    pub font_size: i32,
    pub shown: Vec<String>,
    pub order: Vec<String>,
    /// grupos, lista o linea.
    pub layout: String,
    pub font_family: String,
    pub bold: bool,
    /// Vacio = el acento de Control.
    pub label_color: String,
    pub value_color: String,
    pub background_color: String,
    /// 0 (sin fondo) a 100.
    pub background_opacity: i32,
    pub corner_radius: i32,
    pub shadow: bool,
    pub show_labels: bool,
    pub show_units: bool,
    pub offset_x: i32,
    pub offset_y: i32,
    /// Monitor (0 = principal).
    pub monitor: i32,
    pub fps_colors: bool,
    pub fps_warn: i32,
    pub fps_bad: i32,
    pub graph_width: i32,
    pub graph_height: i32,
    pub graph_color: String,
}

impl Default for MetricsProfile {
    fn default() -> Self {
        Self {
            overlay: false,
            only_in_games: true,
            corner: "arriba-izq".into(),
            font_size: 14,
            shown: ["fps", "fps_low1", "gpu_usage", "gpu_temp", "gpu_clock", "cpu_usage", "cpu_temp", "ram"]
                .iter()
                .map(|s| s.to_string())
                .collect(),
            order: vec![],
            layout: "grupos".into(),
            font_family: "Segoe UI Variable Display".into(),
            bold: true,
            label_color: String::new(),
            value_color: "#FFFFFF".into(),
            background_color: "#101014".into(),
            background_opacity: 44,
            corner_radius: 8,
            shadow: true,
            show_labels: true,
            show_units: true,
            offset_x: 14,
            offset_y: 14,
            monitor: 0,
            fps_colors: true,
            fps_warn: 60,
            fps_bad: 30,
            graph_width: 180,
            graph_height: 36,
            graph_color: String::new(),
        }
    }
}

// ---------- Audifonos ----------

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct EqBand {
    pub frequency: i32,
    /// Ancho: mas alto, mas angosto.
    pub q: f64,
    /// dB, de -12 a +12.
    pub gain: f64,
}

impl Default for EqBand {
    fn default() -> Self {
        Self { frequency: 1000, q: 1.0, gain: 0.0 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct HeadsetProfile {
    pub equalizer: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bands: Option<Vec<EqBand>>,
    pub preset: String,
    /// Cerrar G HUB al iniciar: si sigue abierto vuelve a poner su ecualizador.
    pub close_g_hub: bool,
}

impl Default for HeadsetProfile {
    fn default() -> Self {
        Self { equalizer: true, bands: None, preset: "plano".into(), close_g_hub: false }
    }
}

// ---------- Juegos ----------

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct LightingSnapshot {
    pub effect: LightingEffect,
    pub color1: Rgb,
    pub color2: Rgb,
    pub brightness: i32,
    pub reactive_speed: i32,
    pub ram: RamProfile,
    pub gpu: GpuProfile,
    pub together: bool,
}

impl Default for LightingSnapshot {
    fn default() -> Self {
        Self {
            effect: LightingEffect::Static,
            color1: Rgb::parse("#D7264F"),
            color2: Rgb::parse("#F5E6C8"),
            brightness: 100,
            reactive_speed: 2,
            ram: RamProfile::default(),
            gpu: GpuProfile::default(),
            together: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct GameProfile {
    pub game_id: String,
    pub name: String,
    pub enabled: bool,
    pub use_lighting: bool,
    pub lighting: LightingSnapshot,
    pub use_mouse: bool,
    pub dpi_stages: Vec<i32>,
    pub active_stage: i32,
    pub polling_rate: i32,
    pub use_gpu_tuning: bool,
    pub gpu_tuning: GpuTuning,
    pub use_fans: bool,
    pub fans: GpuFanProfile,
    pub use_metrics: bool,
    pub metrics: MetricsProfile,
    pub use_headset: bool,
    pub headset: HeadsetProfile,
}

impl Default for GameProfile {
    fn default() -> Self {
        Self {
            game_id: String::new(),
            name: String::new(),
            enabled: true,
            use_lighting: false,
            lighting: LightingSnapshot::default(),
            use_mouse: false,
            dpi_stages: vec![400, 800, 1600, 3200, 6400],
            active_stage: 3,
            polling_rate: 1000,
            use_gpu_tuning: false,
            gpu_tuning: GpuTuning::Balanced,
            use_fans: false,
            fans: GpuFanProfile::default(),
            use_metrics: false,
            metrics: MetricsProfile { overlay: true, ..Default::default() },
            use_headset: false,
            headset: HeadsetProfile::default(),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct CustomGame {
    pub name: String,
    pub exe: String,
}

// ---------- Todo ----------

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct AppSettings {
    pub theme: String,
    pub start_with_windows: bool,
    pub close_to_tray: bool,
    pub device: DeviceProfile,
    pub macros: Vec<Macro>,
    pub ram: RamProfile,
    pub gpu: GpuProfile,
    pub gpu_fans: GpuFanProfile,
    pub metrics: MetricsProfile,
    pub headset: HeadsetProfile,
    pub game_profiles: Vec<GameProfile>,
    pub custom_games: Vec<CustomGame>,
    pub game_profiles_on: bool,
    /// Instalacion de drivers: "abrir" el instalador del fabricante o "silenciosa".
    pub driver_install: String,
    pub gpu_tuning: GpuTuning,
    pub gpu_manual: GpuManual,
    /// De donde salieron los valores de `gpu_manual` cuando `gpu_tuning` es Manual: el driver
    /// no deja combinar sus perfiles con una curva propia, asi que se copian sus valores.
    pub gpu_tuning_origin: GpuTuning,
    /// Perfiles de overclock guardados.
    pub gpu_oc_profiles: Vec<GpuOcProfile>,
    /// Perfil de overclock puesto. None: ninguno (de fabrica, un perfil del driver o valores sueltos).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gpu_oc_active: Option<String>,
    /// Detener al iniciar el servicio de Kingston FURY CTRL y Mystic Light, que pisan la luz.
    pub stop_lighting_conflicts: bool,
    /// Ritmo de la respiracion de la RAM en "todos juntos" (1 rapido ... 9 lento).
    pub sync_breath_step: i32,
    pub lighting_together: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original_cursor_scheme: Option<String>,
    /// Promedio de los FPS (ms), como el "Framerate averaging interval" de RivaTuner.
    pub fps_averaging_ms: i32,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: "sistema".into(),
            start_with_windows: true,
            close_to_tray: true,
            device: DeviceProfile::default(),
            macros: vec![],
            ram: RamProfile::default(),
            gpu: GpuProfile::default(),
            gpu_fans: GpuFanProfile::default(),
            metrics: MetricsProfile::default(),
            headset: HeadsetProfile::default(),
            game_profiles: vec![],
            custom_games: vec![],
            game_profiles_on: true,
            driver_install: "abrir".into(),
            gpu_tuning: GpuTuning::Unknown,
            gpu_manual: GpuManual::default(),
            gpu_tuning_origin: GpuTuning::Unknown,
            gpu_oc_profiles: vec![],
            gpu_oc_active: None,
            stop_lighting_conflicts: true,
            sync_breath_step: 9,
            lighting_together: true,
            original_cursor_scheme: None,
            fps_averaging_ms: 1000,
        }
    }
}

impl AppSettings {
    pub fn path() -> PathBuf {
        data_dir().join("ajustes.json")
    }

    /// Carga los ajustes; la primera vez adopta los de Colmillo.
    pub fn load() -> AppSettings {
        let path = Self::path();
        let source = if path.exists() {
            path.clone()
        } else {
            let old = old_data_dir().join("ajustes.json");
            if old.exists() {
                crate::log::device("Ajustes: se adoptan los de Colmillo");
                old
            } else {
                return AppSettings::default();
            }
        };
        match fs::read_to_string(&source) {
            Ok(text) => match serde_json::from_str::<AppSettings>(text.trim_start_matches('\u{feff}')) {
                Ok(mut s) => {
                    s.adopt_manual_as_profile();
                    s
                }
                Err(e) => {
                    // Un archivo roto no puede impedir que la app arranque: se guarda aparte.
                    crate::log::error(format!("ajustes.json roto: {e}"));
                    if source == path {
                        let _ = fs::copy(&path, path.with_extension("json.roto"));
                    }
                    AppSettings::default()
                }
            },
            Err(_) => AppSettings::default(),
        }
    }

    /// Antes de los perfiles: un ajuste manual propio se guarda como el perfil "Overclock"
    /// (puesto), para poder apagarlo y volver a ponerlo.
    pub fn adopt_manual_as_profile(&mut self) {
        if self.gpu_oc_profiles.is_empty() && self.gpu_tuning == GpuTuning::Manual && self.gpu_manual != GpuManual::default() {
            self.gpu_oc_profiles.push(GpuOcProfile { name: "Overclock".into(), manual: self.gpu_manual.clone() });
            self.gpu_oc_active = Some("Overclock".into());
        }
    }

    /// Escritura atomica: si se corta la luz a mitad, queda el archivo anterior.
    pub fn save(&self) {
        let path = Self::path();
        let _ = fs::create_dir_all(path.parent().unwrap());
        let tmp = path.with_extension("json.tmp");
        if let Ok(text) = serde_json::to_string_pretty(self) {
            if fs::write(&tmp, text).is_ok() {
                let _ = fs::rename(&tmp, &path);
            }
        }
    }

    /// En "todos juntos" manda el mouse: RAM y grafica copian su efecto, colores y brillo.
    pub fn sync_to_mouse(&mut self) {
        use LightingEffect as L;
        self.gpu.effect = match self.device.effect {
            L::Off => GpuEffect::Off,
            L::Spectrum => GpuEffect::Cycle,
            L::Breathing | L::BreathingDual | L::BreathingRandom => GpuEffect::Pulse,
            _ => GpuEffect::Static,
        };
        self.gpu.color = self.device.color1;
        self.gpu.brightness = self.device.brightness;
        self.gpu.speed = self.ram.speed;
        self.ram.effect = match self.device.effect {
            L::Off => RamEffect::Off,
            L::Spectrum => RamEffect::Spectrum,
            L::Breathing | L::BreathingDual | L::BreathingRandom => RamEffect::Breathing,
            _ => RamEffect::Static,
        };
        self.ram.two_colors = self.device.effect == L::BreathingDual;
        self.ram.color1 = self.device.color1;
        self.ram.color2 = self.device.color2;
        self.ram.brightness = self.device.brightness;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manual_tuning_becomes_overclock_profile() {
        let json = r##"{"GpuTuning":"Manual","GpuManual":{"MaxFrequency":100,"Voltage":-80,"VramMax":2800,"MemoryTiming":1,"PowerLimit":10}}"##;
        let mut s: AppSettings = serde_json::from_str(json).unwrap();
        s.adopt_manual_as_profile();
        assert_eq!(s.gpu_oc_profiles.len(), 1);
        assert_eq!(s.gpu_oc_profiles[0].name, "Overclock");
        assert_eq!(s.gpu_oc_profiles[0].manual.voltage, Some(-80));
        assert_eq!(s.gpu_oc_active.as_deref(), Some("Overclock"));
        // Una segunda carga no duplica.
        s.adopt_manual_as_profile();
        assert_eq!(s.gpu_oc_profiles.len(), 1);
        // De fabrica no se crea nada.
        let mut d = AppSettings::default();
        d.adopt_manual_as_profile();
        assert!(d.gpu_oc_profiles.is_empty() && d.gpu_oc_active.is_none());
        let back: AppSettings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.gpu_oc_profiles, s.gpu_oc_profiles);
    }

    #[test]
    fn reads_colmillo_format() {
        let json = r##"{"Theme":"sistema","Device":{"DpiStages":[400,800],"ActiveStage":2,"Effect":"Static",
            "Color1":"#FF000F","Buttons":{"5":{"Kind":"Macro","MacroId":"abc"}}},
            "GpuFans":{"Custom":true,"Points":[{"Temperature":30,"Speed":35}],"ZeroRpm":false},
            "GpuTuning":"AutoOverclock","Headset":{"Bands":[{"Frequency":80,"Q":0.9,"Gain":6}]},
            "OriginalCursorScheme":"x"}"##;
        let s: AppSettings = serde_json::from_str(json).unwrap();
        assert_eq!(s.device.dpi_stages, vec![400, 800]);
        assert_eq!(s.device.color1, Rgb::new(255, 0, 15));
        assert_eq!(s.device.buttons["5"].kind, ActionKind::Macro);
        assert_eq!(s.gpu_tuning, GpuTuning::AutoOverclock);
        assert_eq!(s.gpu_fans.points.as_ref().unwrap()[0].speed, 35);
        assert_eq!(s.headset.bands.as_ref().unwrap()[0].gain, 6.0);
        assert_eq!(s.fps_averaging_ms, 1000);
        let back = serde_json::to_string(&s).unwrap();
        assert!(back.contains("\"GpuTuning\":\"AutoOverclock\""));
        assert!(back.contains("\"Color1\":\"#FF000F\""));
    }
}
