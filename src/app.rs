//! El centro de Control: crea los servicios, arranca la bandeja, el overlay y los juegos, y
//! atiende a la interfaz (mostrar, salir) y a Windows (USB, suspension).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use crate::core::{LightSync, Shared, SharedRef};
use crate::games::{GameService, GamesRef};
use crate::gpu::{GpuRef, GpuService};
use crate::gpulight::{GpuLightRef, GpuLightService};
use crate::headset::{HeadsetRef, HeadsetService};
use crate::metrics::{MetricsRef, MetricsService};
use crate::mouse::{MouseRef, MouseService};
use crate::ram::{RamRef, RamService};
use crate::settings::{AppSettings, MetricsProfile};

pub struct App {
    pub shared: SharedRef,
    pub mouse: MouseRef,
    pub ram: RamRef,
    pub gpu_light: GpuLightRef,
    pub gpu: GpuRef,
    pub headset: HeadsetRef,
    pub metrics: MetricsRef,
    pub games: GamesRef,
    pub elevated: bool,
    window_visible: AtomicBool,
    quitting: AtomicBool,
}

static APP: OnceLock<Arc<App>> = OnceLock::new();

pub fn get() -> Option<&'static Arc<App>> {
    APP.get()
}

impl App {
    pub fn create(settings: AppSettings) -> &'static Arc<App> {
        let shared = Shared::new(settings);
        let gpu = GpuService::new(shared.clone());
        let app = Arc::new(App {
            mouse: MouseService::new(shared.clone()),
            ram: RamService::new(shared.clone()),
            gpu_light: GpuLightService::new(shared.clone()),
            metrics: MetricsService::new(gpu.clone(), shared.clone()),
            headset: HeadsetService::new(shared.clone()),
            games: GameService::new(shared.clone()),
            gpu,
            shared,
            elevated: crate::util::is_elevated(),
            window_visible: AtomicBool::new(false),
            quitting: AtomicBool::new(false),
        });
        let _ = APP.set(app);
        APP.get().unwrap()
    }

    /// Conecta todo y aplica lo guardado.
    pub fn start_services(self: &Arc<Self>) {
        if self.shared.settings().lighting_together {
            self.shared.settings().sync_to_mouse();
        }
        let close_ghub = self.shared.settings().headset.close_g_hub;
        if close_ghub && crate::conflicts::ghub_running() {
            crate::conflicts::close_ghub();
        }
        self.mouse.connect_and_apply();
        self.ram.connect_and_apply();
        self.gpu_light.connect_and_apply();
        self.gpu.connect_and_apply();
        self.headset.connect_and_apply();
        let me = self.clone();
        crate::util::spawn("arranque", move || {
            // Cada uno se conecta a su ritmo: en "todos juntos" se vuelve a arrancar el efecto a la vez.
            for _ in 0..40 {
                std::thread::sleep(std::time::Duration::from_millis(500));
                if me.ram.status() != "Buscando…" && me.gpu_light.status() != "Buscando…" {
                    break;
                }
            }
            if me.shared.settings().lighting_together {
                me.apply_lighting_together();
            }
            log_cpu();
            me.games.start();
            me.update_tray_tip();
        });
        crate::overlay::rebuild();
    }

    /// Luz de todos a la vez (mouse, RAM y grafica arrancan juntos).
    pub fn apply_lighting_together(&self) {
        let n = 1 + self.ram.available() as usize + self.gpu_light.available() as usize;
        let sync = LightSync::new(n);
        self.mouse.apply_lighting(Some(sync.clone()));
        self.ram.apply(Some(sync.clone()));
        self.gpu_light.apply(Some(sync));
    }

    /// Las metricas del overlay: las del perfil de juego si tiene, si no las propias.
    pub fn overlay_profile(&self) -> MetricsProfile {
        if let Some(p) = self.games.active_profile() {
            if p.use_metrics {
                return p.metrics;
            }
        }
        self.shared.settings().metrics.clone()
    }

    pub fn toggle_overlay(&self) {
        let in_game = self.games.active_profile().map(|p| p.use_metrics).unwrap_or(false);
        if in_game {
            let id = self.games.active().map(|g| g.id);
            let mut s = self.shared.settings();
            if let Some(p) = s.game_profiles.iter_mut().find(|p| Some(&p.game_id) == id.as_ref()) {
                p.metrics.overlay = !p.metrics.overlay;
            }
            drop(s);
            self.games.reapply();
        } else {
            let mut s = self.shared.settings();
            s.metrics.overlay = !s.metrics.overlay;
        }
        self.shared.save_soon();
        self.shared.notify.changed();
    }

    pub fn show_window(&self) {
        self.window_visible.store(true, Ordering::SeqCst);
        if let Some(ctx) = self.shared.notify.ctx() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            ctx.request_repaint();
        }
    }

    pub fn hide_window(&self) {
        self.window_visible.store(false, Ordering::SeqCst);
        if let Some(ctx) = self.shared.notify.ctx() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
        crate::util::spawn("recortar", || {
            std::thread::sleep(std::time::Duration::from_millis(800));
            crate::system::trim_memory();
        });
    }

    pub fn window_visible(&self) -> bool {
        self.window_visible.load(Ordering::SeqCst)
    }

    pub fn quitting(&self) -> bool {
        self.quitting.load(Ordering::SeqCst)
    }

    pub fn quit(&self) {
        if self.quitting.swap(true, Ordering::SeqCst) {
            return;
        }
        self.games.shutdown();
        self.gpu_light.flush();
        self.shared.save_now();
        crate::tray::remove();
        match self.shared.notify.ctx() {
            Some(ctx) => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                ctx.request_repaint();
                // Si la ventana no responde, se sale igual.
                crate::util::spawn("salir", || {
                    std::thread::sleep(std::time::Duration::from_secs(3));
                    std::process::exit(0);
                });
            }
            None => std::process::exit(0),
        }
    }

    pub fn devices_changed(&self) {
        self.mouse.recheck();
        self.headset.connect_and_apply();
    }

    /// Al volver de la suspension la RAM y la grafica pueden perder la luz un rato.
    pub fn resumed(&self) {
        crate::log::device("Volvió de la suspensión: se reaplica todo");
        self.mouse.connect_and_apply();
        self.ram.recheck();
        self.gpu_light.recheck();
        self.gpu.connect_and_apply();
        self.headset.connect_and_apply();
    }

    pub fn update_tray_tip(&self) {
        let mut parts = vec!["Control".to_string()];
        if self.mouse.connected() {
            parts.push(format!("Cobra · {} DPI", {
                let s = self.shared.settings();
                s.device.dpi_stages.get((s.device.active_stage - 1).max(0) as usize).copied().unwrap_or(0)
            }));
        }
        if self.gpu.available() {
            parts.push("Gráfica lista".into());
        }
        crate::tray::set_tip(&parts.join("\n"));
    }
}

/// Deja en el registro si hay temperatura del CPU y cuanto marca.
fn log_cpu() {
    let mut m = crate::cpu::CpuMonitor::open(crate::util::is_elevated());
    std::thread::sleep(std::time::Duration::from_millis(300));
    let r = m.read();
    crate::log::device(match r.tctl {
        Some(t) => format!(
            "CPU: Tctl {t:.1} °C, {} CCD ({}), reloj {:.0} MHz por {}, paquete {} W",
            r.ccds.len(),
            r.ccds.iter().map(|c| format!("{c:.1} °C")).collect::<Vec<_>>().join(", "),
            r.total.mhz,
            r.clock_source,
            r.power.map(|p| format!("{p:.0}")).unwrap_or("?".into())
        ),
        None => format!("CPU: sin temperatura (administrador: {})", crate::util::is_elevated()),
    });
}

/// Mensaje "Control.Probar": corre el diagnostico con los privilegios de esta copia (elevada)
/// y lo deja en %USERPROFILE%\.control-prueba\prueba.log. Los argumentos van en prueba.txt.
pub fn run_requested_test() {
    // En el perfil y fuera de AppData: las apps empaquetadas (MSIX) ven AppData virtualizado.
    let base = std::env::var_os("USERPROFILE").map(std::path::PathBuf::from).unwrap_or_default().join(".control-prueba");
    let args = std::fs::read_to_string(base.join("prueba.txt")).unwrap_or_else(|_| "todo".into());
    let allowed = ["gpu", "cpu", "fps", "ram", "mouse", "audifonos", "luzgpu", "todo"];
    let words: Vec<String> = args.split_whitespace().map(|s| s.to_string()).collect();
    if words.first().map(|w| !allowed.contains(&w.as_str())).unwrap_or(true) {
        return;
    }
    let log = base.join("prueba.log");
    let _ = std::fs::remove_file(&log);
    let mut cmd = std::process::Command::new(crate::system::exe_path());
    cmd.arg("--probar").args(&words).env("CONTROL_PROBE_LOG", &log);
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000);
    let _ = cmd.output();
    let _ = std::fs::write(base.join("prueba.fin"), "ok");
}
