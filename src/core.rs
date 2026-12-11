//! Estado compartido entre los servicios y la interfaz: ajustes, aviso de cambios y la
//! barrera que arranca los efectos de luz a la vez.

use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::settings::AppSettings;

/// Avisa a la interfaz que algo cambio (redibuja si la ventana esta abierta).
#[derive(Default)]
pub struct Notifier {
    ctx: Mutex<Option<egui::Context>>,
}

impl Notifier {
    pub fn set(&self, ctx: egui::Context) {
        *self.ctx.lock().unwrap() = Some(ctx);
    }

    pub fn changed(&self) {
        if let Some(c) = self.ctx.lock().unwrap().as_ref() {
            c.request_repaint();
        }
    }

    pub fn ctx(&self) -> Option<egui::Context> {
        self.ctx.lock().unwrap().clone()
    }
}

/// Lo que comparten todos: ajustes y aviso.
pub struct Shared {
    settings: Mutex<AppSettings>,
    pub notify: Notifier,
    save_pending: Mutex<Option<Instant>>,
}

pub type SharedRef = Arc<Shared>;

impl Shared {
    pub fn new(settings: AppSettings) -> SharedRef {
        let s = Arc::new(Shared { settings: Mutex::new(settings), notify: Notifier::default(), save_pending: Mutex::new(None) });
        // Guardado diferido: un slider manda decenas de cambios por segundo.
        let w = Arc::downgrade(&s);
        crate::util::spawn("guardar-ajustes", move || loop {
            std::thread::sleep(Duration::from_millis(400));
            let Some(s) = w.upgrade() else { return };
            let due = {
                let mut p = s.save_pending.lock().unwrap();
                match *p {
                    Some(t) if t.elapsed() >= Duration::from_millis(600) => {
                        *p = None;
                        true
                    }
                    _ => false,
                }
            };
            if due {
                s.save_now();
            }
        });
        s
    }

    pub fn settings(&self) -> MutexGuard<'_, AppSettings> {
        self.settings.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Copia de los ajustes (para leer sin retener el candado).
    pub fn snapshot(&self) -> AppSettings {
        self.settings().clone()
    }

    pub fn save_soon(&self) {
        *self.save_pending.lock().unwrap() = Some(Instant::now());
    }

    pub fn save_now(&self) {
        let s = crate::games::save_view(self);
        s.save();
    }
}

/// Arranque simultaneo de un efecto en mouse, RAM y grafica ("todos juntos"). Cada uno
/// prepara su cambio y espera aca antes del comando que arranca la animacion.
pub struct LightSync {
    state: Mutex<(usize, usize, bool)>, // (llegados, participantes, liberado)
    cv: Condvar,
}

impl LightSync {
    pub fn new(participants: usize) -> Arc<LightSync> {
        Arc::new(LightSync { state: Mutex::new((0, participants, false)), cv: Condvar::new() })
    }

    /// Llega al punto de arranque y espera a los demas (como mucho 3 s).
    pub fn arrive(&self) {
        let mut st = self.state.lock().unwrap();
        st.0 += 1;
        if st.0 >= st.1 {
            st.2 = true;
            self.cv.notify_all();
            return;
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        while !st.2 {
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            st = self.cv.wait_timeout(st, deadline - now).unwrap().0;
        }
    }

    /// Este dispositivo no va a llegar: los demas no lo esperan.
    pub fn leave(&self) {
        let mut st = self.state.lock().unwrap();
        st.1 = st.1.saturating_sub(1);
        if st.0 >= st.1 {
            st.2 = true;
            self.cv.notify_all();
        }
    }
}

/// Envoltorio: llama a `arrive` una sola vez, o `leave` si nunca llego.
pub struct SyncPoint {
    sync: Option<Arc<LightSync>>,
    arrived: bool,
}

impl SyncPoint {
    pub fn new(sync: Option<Arc<LightSync>>) -> Self {
        Self { sync, arrived: false }
    }

    pub fn start(&mut self) {
        if !self.arrived {
            self.arrived = true;
            if let Some(s) = &self.sync {
                s.arrive();
            }
        }
    }
}

impl Drop for SyncPoint {
    fn drop(&mut self) {
        if !self.arrived {
            if let Some(s) = &self.sync {
                s.leave();
            }
        }
    }
}
