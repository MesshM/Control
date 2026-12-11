//! Metricas del overlay y de la pagina: se juntan una vez por segundo mientras alguien las
//! mire. Grafica de ADLX; CPU y RAM como Afterburner (cpu.rs); cuadros por ETW (frametimes.rs).

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::adlx::GpuMetrics;
use crate::cpu::{CoreReading, CpuMonitor};
use crate::frametimes::{FrameStats, FrameTimes};
use crate::gpu::GpuRef;
use crate::settings::MetricsProfile;

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub gpu: Option<GpuMetrics>,
    pub cpu_total: CoreReading,
    pub cores: Vec<CoreReading>,
    pub cpu_tctl: Option<f64>,
    pub cpu_ccds: Vec<f64>,
    pub cpu_power: Option<f64>,
    pub ram_used_mb: f64,
    pub ram_total_mb: f64,
    pub frames: Option<FrameStats>,
}

pub struct Item {
    pub key: &'static str,
    pub group: &'static str,
    pub label: &'static str,
}

pub const CATALOG: &[Item] = &[
    Item { key: "fps", group: "FPS", label: "Cuadros por segundo" },
    Item { key: "fps_avg", group: "FPS", label: "Promedio (30 s)" },
    Item { key: "fps_low1", group: "FPS", label: "1 % bajo" },
    Item { key: "fps_low01", group: "FPS", label: "0,1 % bajo" },
    Item { key: "fps_min", group: "FPS", label: "Mínimo por segundo" },
    Item { key: "fps_max", group: "FPS", label: "Máximo por segundo" },
    Item { key: "frametime", group: "FPS", label: "Tiempo de cuadro (ms)" },
    Item { key: "frame_graph", group: "FPS", label: "Gráfico de tiempo de cuadro" },
    Item { key: "gpu_usage", group: "GPU", label: "Uso" },
    Item { key: "gpu_temp", group: "GPU", label: "Temperatura" },
    Item { key: "gpu_hotspot", group: "GPU", label: "Punto caliente" },
    Item { key: "gpu_clock", group: "GPU", label: "Reloj" },
    Item { key: "vram_clock", group: "GPU", label: "Reloj de la VRAM" },
    Item { key: "vram", group: "GPU", label: "VRAM en uso" },
    Item { key: "gpu_power", group: "GPU", label: "Consumo (placa)" },
    Item { key: "gpu_voltage", group: "GPU", label: "Voltaje" },
    Item { key: "gpu_fan", group: "GPU", label: "Ventilador" },
    Item { key: "cpu_usage", group: "CPU", label: "Uso" },
    Item { key: "cpu_clock", group: "CPU", label: "Reloj" },
    Item { key: "cpu_temp", group: "CPU", label: "Temperatura (Tctl)" },
    Item { key: "cpu_ccd", group: "CPU", label: "Temperatura por CCD" },
    Item { key: "cpu_power", group: "CPU", label: "Consumo del paquete" },
    Item { key: "cpu_cores", group: "CPU", label: "Cada núcleo (uso y reloj)" },
    Item { key: "ram", group: "RAM", label: "En uso" },
];

pub fn item(key: &str) -> Option<&'static Item> {
    CATALOG.iter().find(|i| i.key == key)
}

fn es(v: f64, decimals: usize) -> String {
    format!("{v:.decimals$}").replace('.', ",")
}

fn gb(mb: f64, units: bool) -> String {
    let v = mb / 1024.0;
    format!("{}{}", es(v, if mb >= 10240.0 { 0 } else { 1 }), if units { " GB" } else { "" })
}

fn ghz(mhz: f64, units: bool) -> String {
    format!("{}{}", es(mhz / 1000.0, 2), if units { " GHz" } else { "" })
}

/// Texto de una metrica, o None si no hay dato.
pub fn value(s: &Snapshot, key: &str, units: bool) -> Option<String> {
    let u = |t: String, unit: &str| if units { format!("{t} {unit}") } else { t };
    let g = s.gpu.as_ref();
    let f = s.frames.as_ref();
    Some(match key {
        // Con ETW se cuentan los cuadros de la ventana en primer plano; si no, los del driver.
        "fps" => match (f, g.and_then(|g| g.fps)) {
            (Some(f), _) => format!("{:.0}", f.fps),
            (None, Some(v)) => format!("{v}"),
            _ => return None,
        },
        "fps_avg" => format!("{:.0}", f?.average),
        "fps_low1" => format!("{:.0}", f?.low1),
        "fps_low01" => format!("{:.0}", f?.low01),
        "fps_min" => format!("{:.0}", f?.min),
        "fps_max" => format!("{:.0}", f?.max),
        "frametime" => u(es(f?.frame_time_ms, 1), "ms"),
        "gpu_usage" => u(format!("{:.0}", g?.usage?), "%"),
        "gpu_temp" => u(format!("{:.0}", g?.temperature.filter(|t| *t > 0.0)?), "°C"),
        "gpu_hotspot" => u(format!("{:.0}", g?.hotspot.filter(|t| *t > 0.0)?), "°C"),
        "gpu_clock" => u(format!("{}", g?.clock?), "MHz"),
        "vram_clock" => u(format!("{}", g?.vram_clock?), "MHz"),
        "vram" => gb(g?.vram_mb? as f64, units),
        "gpu_power" => u(format!("{:.0}", g?.board_power.or(g?.power).filter(|p| *p > 0.0)?), "W"),
        "gpu_voltage" => u(format!("{}", g?.voltage.filter(|v| *v > 0)?), "mV"),
        "gpu_fan" => u(format!("{}", g?.fan_rpm?.max(0)), "RPM"),
        "cpu_usage" => {
            if !s.cores.is_empty() || s.cpu_total.usage > 0.0 {
                u(format!("{:.0}", s.cpu_total.usage), "%")
            } else {
                u(format!("{:.0}", g?.cpu_usage?), "%")
            }
        }
        "cpu_clock" => {
            if s.cpu_total.mhz <= 0.0 {
                return None;
            }
            ghz(s.cpu_total.mhz, units)
        }
        "cpu_temp" => u(format!("{:.0}", s.cpu_tctl?), "°C"),
        "cpu_ccd" => {
            if s.cpu_ccds.is_empty() {
                return None;
            }
            s.cpu_ccds.iter().enumerate().map(|(i, c)| format!("CCD{} {}", i + 1, u(format!("{c:.0}"), "°C"))).collect::<Vec<_>>().join(" · ")
        }
        "cpu_power" => u(format!("{:.0}", s.cpu_power?), "W"),
        "cpu_cores" => {
            if s.cores.is_empty() {
                return None;
            }
            format!("{} núcleos", s.cores.len())
        }
        "ram" => {
            if s.ram_total_mb <= 0.0 {
                return None;
            }
            if units {
                format!("{} de {}", gb(s.ram_used_mb, true), gb(s.ram_total_mb, true))
            } else {
                gb(s.ram_used_mb, false)
            }
        }
        _ => return None,
    })
}

/// Etiqueta corta (modo lista y una linea).
pub fn short_label(key: &str) -> &'static str {
    match key {
        "fps" => "FPS",
        "fps_avg" => "PROM",
        "fps_low1" => "1%",
        "fps_low01" => "0,1%",
        "fps_min" => "MÍN",
        "fps_max" => "MÁX",
        "frametime" | "frame_graph" => "FT",
        "gpu_usage" => "GPU",
        "gpu_temp" => "GPU °",
        "gpu_hotspot" => "HOT",
        "gpu_clock" => "GPU MHz",
        "vram_clock" => "VRAM MHz",
        "vram" => "VRAM",
        "gpu_power" => "GPU W",
        "gpu_voltage" => "GPU mV",
        "gpu_fan" => "FAN",
        "cpu_usage" => "CPU",
        "cpu_clock" => "CPU GHz",
        "cpu_temp" => "CPU °",
        "cpu_ccd" => "CCD",
        "cpu_power" => "CPU W",
        "cpu_cores" => "NÚCLEOS",
        "ram" => "RAM",
        _ => "",
    }
}

/// Todas las metricas en el orden elegido (las que faltan van al final, en el del catalogo).
pub fn ordered(p: &MetricsProfile) -> Vec<&'static Item> {
    let mut list: Vec<&'static Item> = Vec::new();
    for k in &p.order {
        if let Some(i) = item(k) {
            if !list.iter().any(|x| x.key == i.key) {
                list.push(i);
            }
        }
    }
    for i in CATALOG {
        if !list.iter().any(|x| x.key == i.key) {
            list.push(i);
        }
    }
    list
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Normal,
    Good,
    Warn,
    Bad,
}

#[derive(Clone, Debug)]
pub struct OverlayValue {
    pub key: String,
    pub text: String,
    pub tone: Tone,
}

#[derive(Clone, Debug)]
pub struct OverlayLine {
    pub label: String,
    pub values: Vec<OverlayValue>,
    pub graph: bool,
}

fn tone(s: &Snapshot, key: &str, p: &MetricsProfile) -> Tone {
    if !p.fps_colors || !key.starts_with("fps") {
        return Tone::Normal;
    }
    let Some(v) = value(s, key, false).and_then(|t| t.replace(',', ".").parse::<f64>().ok()) else { return Tone::Normal };
    if v < p.fps_bad as f64 {
        Tone::Bad
    } else if v < p.fps_warn as f64 {
        Tone::Warn
    } else {
        Tone::Good
    }
}

/// Lineas del overlay segun la disposicion elegida.
pub fn lines(s: &Snapshot, p: &MetricsProfile) -> Vec<OverlayLine> {
    let shown: Vec<&Item> = ordered(p).into_iter().filter(|m| p.shown.iter().any(|k| k == m.key)).collect();
    let v = |m: &Item| value(s, m.key, p.show_units).map(|text| OverlayValue { key: m.key.into(), text, tone: tone(s, m.key, p) });
    let graph = shown.iter().any(|m| m.key == "frame_graph") && s.frames.as_ref().map(|f| f.recent.len() > 2).unwrap_or(false);
    let core_lines = |out: &mut Vec<OverlayLine>| {
        for c in &s.cores {
            out.push(OverlayLine {
                label: format!("C{}", c.index + 1),
                values: vec![OverlayValue {
                    key: "cpu_cores".into(),
                    text: format!("{:>3.0} %   {}", c.usage, ghz(c.mhz, p.show_units)),
                    tone: Tone::Normal,
                }],
                graph: false,
            });
        }
    };
    let mut out = Vec::new();
    match p.layout.as_str() {
        "lista" => {
            for m in &shown {
                match m.key {
                    "frame_graph" => {
                        if graph {
                            out.push(OverlayLine { label: "FT".into(), values: vec![], graph: true })
                        }
                    }
                    "cpu_cores" => core_lines(&mut out),
                    _ => {
                        if let Some(x) = v(m) {
                            out.push(OverlayLine { label: short_label(m.key).into(), values: vec![x], graph: false })
                        }
                    }
                }
            }
        }
        "linea" => {
            let mut values = Vec::new();
            for m in shown.iter().filter(|m| m.key != "frame_graph" && m.key != "cpu_cores") {
                if let Some(mut x) = v(m) {
                    if p.show_labels {
                        x.text = format!("{} {}", short_label(m.key), x.text);
                    }
                    values.push(x);
                }
            }
            if !values.is_empty() {
                out.push(OverlayLine { label: String::new(), values, graph: false });
            }
            if graph {
                out.push(OverlayLine { label: String::new(), values: vec![], graph: true });
            }
        }
        _ => {
            // Un grupo por linea, en el orden en que aparece su primera metrica.
            let mut groups: Vec<&str> = Vec::new();
            for m in &shown {
                if !groups.contains(&m.group) {
                    groups.push(m.group);
                }
            }
            for g in groups {
                let members: Vec<&&Item> = shown.iter().filter(|m| m.group == g).collect();
                let vs: Vec<OverlayValue> =
                    members.iter().filter(|m| m.key != "cpu_cores" && m.key != "frame_graph").filter_map(|m| v(m)).collect();
                if !vs.is_empty() {
                    out.push(OverlayLine { label: g.into(), values: vs, graph: false });
                }
                if g == "FPS" && graph {
                    out.push(OverlayLine { label: String::new(), values: vec![], graph: true });
                }
                if members.iter().any(|m| m.key == "cpu_cores") {
                    core_lines(&mut out);
                }
            }
        }
    }
    out
}

/// Proceso de la ventana en primer plano (el juego, si se esta jugando).
pub fn foreground_pid() -> u32 {
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid));
    }
    pid
}

/// Servicio: un hilo que lee una vez por segundo mientras haya alguien mirando.
pub struct MetricsService {
    gpu: GpuRef,
    shared: crate::core::SharedRef,
    users: AtomicUsize,
    running: AtomicBool,
    last: Mutex<Option<Snapshot>>,
    pub cpu_temperature: AtomicBool,
    pub frame_times: AtomicBool,
}

pub type MetricsRef = Arc<MetricsService>;

impl MetricsService {
    pub fn new(gpu: GpuRef, shared: crate::core::SharedRef) -> MetricsRef {
        Arc::new(MetricsService {
            gpu,
            shared,
            users: AtomicUsize::new(0),
            running: AtomicBool::new(false),
            last: Mutex::new(None),
            cpu_temperature: AtomicBool::new(false),
            frame_times: AtomicBool::new(false),
        })
    }

    pub fn last(&self) -> Option<Snapshot> {
        self.last.lock().unwrap().clone()
    }

    pub fn start(self: &Arc<Self>) {
        if self.users.fetch_add(1, Ordering::SeqCst) > 0 {
            return;
        }
        if self.running.swap(true, Ordering::SeqCst) {
            return;
        }
        let me = self.clone();
        crate::util::spawn("metricas", move || me.run());
    }

    pub fn stop(&self) {
        let prev = self.users.fetch_sub(1, Ordering::SeqCst);
        if prev <= 1 {
            self.users.store(0, Ordering::SeqCst);
        }
    }

    fn run(self: Arc<Self>) {
        self.gpu.begin_monitor();
        let elevated = crate::util::is_elevated();
        let mut cpu = CpuMonitor::open(elevated);
        let frames = if elevated { FrameTimes::start() } else { None };
        self.cpu_temperature.store(cpu.has_temperature(), Ordering::Relaxed);
        self.frame_times.store(frames.is_some(), Ordering::Relaxed);
        let started = Instant::now();
        let mut logged = false;
        while self.users.load(Ordering::SeqCst) > 0 {
            let t0 = Instant::now();
            let gpu = self.gpu.read_metrics();
            if let Some(f) = &frames {
                f.track(foreground_pid());
            }
            let c = cpu.read();
            let (used, total) = crate::cpu::memory();
            let avg = self.shared.settings().fps_averaging_ms as f64;
            let snap = Snapshot {
                gpu,
                cpu_total: c.total,
                cores: c.cores,
                cpu_tctl: c.tctl,
                cpu_ccds: c.ccds,
                cpu_power: c.power,
                ram_used_mb: used,
                ram_total_mb: total,
                frames: frames.as_ref().and_then(|f| f.read(avg)),
            };
            if !logged && started.elapsed() > Duration::from_secs(20) {
                logged = true;
                crate::log::device(match &frames {
                    Some(f) => format!("Cuadros (ETW): {} eventos en 20 s", f.counts()),
                    None => format!("Cuadros: sin ETW (administrador: {elevated}); se usan los FPS del driver"),
                });
            }
            *self.last.lock().unwrap() = Some(snap);
            self.shared.notify.changed();
            crate::overlay::refresh();
            let spent = t0.elapsed();
            std::thread::sleep(Duration::from_millis(1000).saturating_sub(spent));
        }
        drop(frames);
        self.gpu.end_monitor();
        self.running.store(false, Ordering::SeqCst);
        // Alguien pudo pedir de nuevo mientras se cerraba.
        if self.users.load(Ordering::SeqCst) > 0 && !self.running.swap(true, Ordering::SeqCst) {
            let me = self.clone();
            crate::util::spawn("metricas", move || me.run());
        }
    }
}
