//! Servicio de la grafica AMD por ADLX: ventiladores, perfil, ajuste manual y metricas.
//! ADLX admite una sola sesion por proceso: todo pasa por aca. Mientras una pagina o el
//! overlay la usan queda abierta (con contador); si no, se abre y cierra en cada uso.
//! Tras reiniciar, AMDADLXServ arranca despues que Control: la busqueda se reintenta ~4 min.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::adlx::{AmdGpu, FanCurve, FanReadings, GpuMetrics, ManualInfo, TuningInfo};
use crate::core::SharedRef;
use crate::settings::{FanPoint, GpuTuning};

#[derive(Default, Clone)]
pub struct GpuState {
    pub available: bool,
    pub name: String,
    pub curve: Option<FanCurve>,
    pub tuning: Option<TuningInfo>,
    pub manual: Option<ManualInfo>,
    pub vram_total_mb: Option<i32>,
}

pub struct GpuService {
    shared: SharedRef,
    session: Mutex<Option<AmdGpu>>,
    users: AtomicUsize,
    state: Mutex<GpuState>,
    searching: AtomicBool,
    connecting: AtomicBool,
}

pub type GpuRef = Arc<GpuService>;

impl GpuService {
    pub fn new(shared: SharedRef) -> GpuRef {
        Arc::new(GpuService {
            shared,
            session: Mutex::new(None),
            users: AtomicUsize::new(0),
            state: Mutex::new(GpuState::default()),
            searching: AtomicBool::new(true),
            connecting: AtomicBool::new(false),
        })
    }

    pub fn state(&self) -> GpuState {
        self.state.lock().unwrap().clone()
    }

    pub fn available(&self) -> bool {
        self.state.lock().unwrap().available
    }

    pub fn status(&self) -> String {
        let st = self.state.lock().unwrap();
        if st.available {
            if self.shared.settings().gpu_fans.custom { "Curva propia".into() } else { "Curva de fábrica".into() }
        } else if self.searching.load(Ordering::Relaxed) {
            "Buscando…".into()
        } else {
            "Sin control de la gráfica".into()
        }
    }

    /// Corre `f` con la sesion. ADLX admite una sola por proceso: todo pasa por este candado
    /// y nunca hay dos abiertas. Sin nadie mirando (paginas, overlay) se cierra al terminar.
    fn with<T>(&self, f: impl FnOnce(&AmdGpu) -> T) -> Option<T> {
        let mut s = self.session.lock().unwrap();
        if s.is_none() {
            *s = AmdGpu::open();
        }
        let r = match s.as_ref() {
            Some(g) => {
                self.set_available(true, g);
                Some(f(g))
            }
            None => {
                let was = std::mem::replace(&mut self.state.lock().unwrap().available, false);
                if was {
                    self.shared.notify.changed();
                }
                None
            }
        };
        if self.users.load(Ordering::SeqCst) == 0 {
            *s = None;
        }
        r
    }

    fn set_available(&self, v: bool, g: &AmdGpu) {
        let mut st = self.state.lock().unwrap();
        if st.available != v || st.name != g.name {
            st.available = v;
            st.name = g.name.clone();
            st.vram_total_mb = g.vram_total_mb;
            drop(st);
            self.shared.notify.changed();
        }
    }

    /// Al arrancar y al abrir una pagina: busca, adopta o reaplica lo guardado.
    pub fn connect_and_apply(self: &Arc<Self>) {
        if self.connecting.swap(true, Ordering::SeqCst) {
            return;
        }
        let me = self.clone();
        crate::util::spawn("grafica-adlx", move || {
            me.searching.store(true, Ordering::Relaxed);
            me.shared.notify.changed();
            me.connect();
            for wait in [2u64, 5, 10, 15, 30, 30, 60, 90] {
                if me.available() {
                    break;
                }
                std::thread::sleep(Duration::from_secs(wait));
                me.connect();
            }
            me.searching.store(false, Ordering::Relaxed);
            let st = me.state();
            crate::log::device(if st.available {
                format!("Gráfica (ADLX): {}", st.name)
            } else {
                "Gráfica (ADLX): no se encontró tras reintentar".into()
            });
            me.shared.notify.changed();
            me.connecting.store(false, Ordering::SeqCst);
        });
    }

    /// Si la grafica no quedo encontrada (driver lento al iniciar Windows), vuelve a buscarla.
    pub fn ensure_connected(self: &Arc<Self>) {
        let st = self.state();
        if !st.available || st.curve.is_none() || st.tuning.is_none() {
            self.connect_and_apply();
        }
    }

    fn connect(&self) {
        let shared = self.shared.clone();
        let r = self.with(|g| {
            let curve = g.read_curve();
            let (custom, points, zero, wanted) = {
                let s = shared.settings();
                (s.gpu_fans.custom, s.gpu_fans.points.clone(), s.gpu_fans.zero_rpm, s.gpu_tuning)
            };
            if points.as_ref().map(|p| p.len()) != Some(curve.current.len()) {
                // Primera vez: se adopta lo que tiene el driver para no cambiar nada sin pedirlo.
                let mut s = shared.settings();
                s.gpu_fans.points = Some(curve.current.clone());
                s.gpu_fans.zero_rpm = curve.zero_rpm;
                s.gpu_fans.custom = curve.current != curve.default || curve.zero_rpm != curve.default_zero_rpm;
                drop(s);
                shared.save_soon();
            } else {
                let tuning = g.read_tuning();
                let auto_in_place = wanted != GpuTuning::Manual && tuning.current == wanted;
                if wanted == GpuTuning::Unknown || auto_in_place && !custom {
                    if custom {
                        if let Some(e) = curve_keeping_tuning(g, points.as_ref().unwrap(), zero) {
                            crate::log::device(format!("Gráfica: curva rechazada al iniciar: {e}"));
                        }
                    }
                } else {
                    let e = apply_tuning(&shared, g, wanted);
                    crate::log::device(format!("Gráfica: perfil {wanted:?} al iniciar -> {}", e.unwrap_or("aplicado".into())));
                }
            }
            (g.read_curve(), g.read_tuning(), g.manual_supported().then(|| g.read_manual()))
        });
        if let Some((curve, tuning, manual)) = r {
            let mut st = self.state.lock().unwrap();
            st.curve = Some(curve);
            st.tuning = Some(tuning);
            st.manual = manual;
            drop(st);
            self.shared.notify.changed();
        }
    }

    /// Aplica la curva propia, o la de fabrica si se eligio automatico, sin perder el ajuste
    /// de la grafica. None si salio bien.
    pub fn apply_fans(&self) -> Option<String> {
        let (custom, points, zero) = {
            let s = self.shared.settings();
            (s.gpu_fans.custom, s.gpu_fans.points.clone(), s.gpu_fans.zero_rpm)
        };
        let r = self.with(|g| {
            let curve = g.read_curve();
            let e = match (custom, &points) {
                (true, Some(p)) => curve_keeping_tuning(g, p, zero),
                _ => curve_keeping_tuning(g, &curve.default, curve.default_zero_rpm),
            };
            (e, g.read_curve(), g.read_tuning(), g.manual_supported().then(|| g.read_manual()))
        });
        match r {
            Some((e, curve, tuning, manual)) => {
                let mut st = self.state.lock().unwrap();
                st.curve = Some(curve);
                st.tuning = Some(tuning);
                st.manual = manual;
                drop(st);
                self.shared.notify.changed();
                e
            }
            None => Some("No se encontró la gráfica.".into()),
        }
    }

    /// Cambia el perfil (o el ajuste manual) y lo guarda para reaplicarlo al iniciar.
    /// None si salio bien.
    pub fn set_tuning(&self, t: GpuTuning) -> Option<String> {
        {
            let mut s = self.shared.settings();
            s.gpu_tuning = t;
            if t != GpuTuning::Manual {
                s.gpu_tuning_origin = GpuTuning::Unknown;
            }
        }
        self.shared.save_soon();
        let shared = self.shared.clone();
        let r = self.with(|g| {
            let error = apply_tuning(&shared, g, t);
            (error, g.read_tuning(), g.read_curve(), g.manual_supported().then(|| g.read_manual()))
        });
        self.shared.save_soon();
        match r {
            Some((error, tuning, curve, manual)) => {
                crate::log::device(format!("Gráfica: perfil {t:?} -> {}", error.clone().unwrap_or("aplicado".into())));
                let mut st = self.state.lock().unwrap();
                st.tuning = Some(tuning);
                st.curve = Some(curve);
                st.manual = manual;
                drop(st);
                self.shared.notify.changed();
                error
            }
            None => Some("No se encontró la gráfica.".into()),
        }
    }

    /// Pone un perfil de overclock guardado, o ninguno (None: la grafica a fabrica, que es lo
    /// que se reaplica al iniciar). None si salio bien.
    pub fn apply_oc_profile(&self, name: Option<&str>) -> Option<String> {
        let Some(name) = name else {
            let e = self.reset_factory();
            self.shared.settings().gpu_oc_active = None;
            self.shared.save_soon();
            crate::log::device("Gráfica: sin overclock");
            return e;
        };
        let manual = {
            let s = self.shared.settings();
            s.gpu_oc_profiles.iter().find(|p| p.name == name).map(|p| p.manual.clone())
        };
        let Some(mut m) = manual else {
            return Some(format!("No existe el perfil \"{name}\"."));
        };
        // Los tiempos de memoria no tienen "de fabrica" en ADLX: sin valor, los normales.
        m.memory_timing.get_or_insert(0);
        {
            let mut s = self.shared.settings();
            s.gpu_manual = m;
            s.gpu_tuning_origin = GpuTuning::Unknown;
            s.gpu_oc_active = Some(name.to_string());
        }
        crate::log::device(format!("Gráfica: perfil de overclock \"{name}\""));
        self.set_tuning(GpuTuning::Manual)
    }

    /// Vuelve la grafica a fabrica (perfil, ajuste manual y ventiladores) y repone la curva propia.
    pub fn reset_factory(&self) -> Option<String> {
        {
            let mut s = self.shared.settings();
            s.gpu_tuning = GpuTuning::Unknown;
            s.gpu_manual = Default::default();
        }
        self.shared.save_soon();
        let (custom, points, zero) = {
            let s = self.shared.settings();
            (s.gpu_fans.custom, s.gpu_fans.points.clone(), s.gpu_fans.zero_rpm)
        };
        let r = self.with(|g| {
            let code = g.reset_to_factory();
            if custom {
                if let Some(p) = &points {
                    g.set_curve(p, zero);
                }
            }
            (code, g.read_tuning(), g.read_curve(), g.manual_supported().then(|| g.read_manual()))
        });
        match r {
            Some((code, tuning, curve, manual)) => {
                let mut st = self.state.lock().unwrap();
                st.tuning = Some(tuning);
                st.curve = Some(curve);
                st.manual = manual;
                drop(st);
                self.shared.notify.changed();
                (code != 0).then(|| format!("El driver respondió {code}."))
            }
            None => Some("No se encontró la gráfica.".into()),
        }
    }

    /// Relee el estado del driver (perfil, ajuste manual, curva).
    pub fn refresh(&self) {
        if let Some((t, c, m)) = self.with(|g| (g.read_tuning(), g.read_curve(), g.manual_supported().then(|| g.read_manual()))) {
            let mut st = self.state.lock().unwrap();
            st.tuning = Some(t);
            st.curve = Some(c);
            st.manual = m;
        }
    }

    /// Mantiene ADLX abierto (pagina de la grafica, overlay de metricas).
    pub fn begin_monitor(self: &Arc<Self>) {
        let prev = self.users.fetch_add(1, Ordering::SeqCst);
        if prev == 0 {
            let me = self.clone();
            crate::util::spawn("adlx-abrir", move || {
                let ok = me.with(|_| ()).is_some();
                if ok && me.state().curve.is_none() {
                    // La busqueda del arranque se rindio pero el driver ya responde.
                    me.connect_and_apply();
                }
            });
        }
    }

    /// Suelta la sesion sin bloquear la interfaz.
    pub fn end_monitor(self: &Arc<Self>) {
        let prev = self.users.fetch_sub(1, Ordering::SeqCst);
        if prev <= 1 {
            self.users.store(0, Ordering::SeqCst);
            let me = self.clone();
            crate::util::spawn("adlx-cerrar", move || {
                let mut s = me.session.lock().unwrap();
                if me.users.load(Ordering::SeqCst) == 0 {
                    *s = None;
                }
            });
        }
    }

    pub fn read_fans(&self) -> Option<FanReadings> {
        self.with(|g| g.read_fans())
    }

    pub fn read_metrics(&self) -> Option<GpuMetrics> {
        self.with(|g| g.read_metrics())
    }

    /// Curva en el formato de los ajustes.
    pub fn curve_points(&self) -> Option<Vec<FanPoint>> {
        self.state.lock().unwrap().curve.as_ref().map(|c| c.current.clone())
    }
}

/// Pone la curva sin perder el ajuste: el driver devuelve frecuencia, voltaje y potencia a
/// fabrica al cambiar la curva (en Adrenalin la curva solo existe en el modo "Personalizado").
/// Se leen antes y se reponen despues.
fn curve_keeping_tuning(g: &AmdGpu, points: &[FanPoint], zero: bool) -> Option<String> {
    let before = g.manual_supported().then(|| g.read_manual()).filter(|m| !m.is_default());
    let e = g.set_curve(points, zero);
    if let Some(b) = before {
        for err in g.set_manual(&b.values()) {
            crate::log::device(format!("Gráfica: al reponer el ajuste tras la curva: {err}"));
        }
    }
    e
}

/// Aplica un perfil del driver, o los valores manuales. Con curva propia, los perfiles del
/// driver (silencioso, rage, overclock automatico...) se aplican, se copian sus valores, se
/// pone la curva y se reponen como ajuste manual: es la unica forma de tener los dos.
fn apply_tuning(shared: &crate::core::Shared, g: &AmdGpu, t: GpuTuning) -> Option<String> {
    let (custom, points, zero, manual) = {
        let s = shared.settings();
        (s.gpu_fans.custom, s.gpu_fans.points.clone(), s.gpu_fans.zero_rpm, s.gpu_manual.clone())
    };
    let curve = |g: &AmdGpu| {
        if custom {
            if let Some(p) = &points {
                return g.set_curve(p, zero);
            }
        }
        None
    };
    match t {
        GpuTuning::Unknown => match (&points, custom) {
            (Some(p), true) => curve_keeping_tuning(g, p, zero),
            _ => None,
        },
        GpuTuning::Manual => {
            // La curva primero: el driver vuelve el ajuste a fabrica al cambiarla.
            let mut errors: Vec<String> = curve(g).into_iter().collect();
            errors.extend(g.set_manual(&manual));
            (!errors.is_empty()).then(|| errors.join("\n"))
        }
        _ => {
            let (e, _reset) = g.set_tuning(t);
            if e.is_some() || !custom || !g.manual_supported() {
                if e.is_none() {
                    return None;
                }
                // Si fallo y habia curva propia, que no se pierda.
                let _ = curve(g);
                return e;
            }
            let values = g.read_manual().values();
            let ce = curve(g);
            let errs = g.set_manual(&values);
            {
                let mut s = shared.settings();
                s.gpu_manual = values;
                s.gpu_tuning = GpuTuning::Manual;
                s.gpu_tuning_origin = t;
            }
            shared.save_soon();
            let mut all: Vec<String> = ce.into_iter().collect();
            all.extend(errs);
            (!all.is_empty()).then(|| all.join("\n"))
        }
    }
}
