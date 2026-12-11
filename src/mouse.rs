//! Servicio del Razer Cobra: conexion, aplicar el perfil y los avisos del boton de DPI.
//! Todo el I/O HID corre fuera de la interfaz y en serie (un comando a la vez).

use std::sync::{Arc, Mutex};

use crate::core::{LightSync, SharedRef, SyncPoint};
use crate::hid::HidDevice;
use crate::razer::{self, Cobra, Gone};
use crate::settings::{ButtonAction, DeviceProfile};

struct Conn {
    mouse: Cobra,
    events: Option<Arc<HidDevice>>,
}

#[derive(Default, Clone)]
pub struct MouseState {
    pub connected: bool,
    pub firmware: String,
    pub last_error: Option<String>,
    /// DPI que mando el boton del mouse (para el aviso en pantalla).
    pub last_dpi_event: Option<(i32, std::time::Instant)>,
}

pub struct MouseService {
    shared: SharedRef,
    io: Mutex<Option<Conn>>,
    state: Mutex<MouseState>,
}

pub type MouseRef = Arc<MouseService>;

impl MouseService {
    pub fn new(shared: SharedRef) -> MouseRef {
        Arc::new(MouseService { shared, io: Mutex::new(None), state: Mutex::new(MouseState::default()) })
    }

    pub fn state(&self) -> MouseState {
        self.state.lock().unwrap().clone()
    }

    pub fn connected(&self) -> bool {
        self.state.lock().unwrap().connected
    }

    /// Conecta si hace falta y aplica el perfil completo.
    pub fn connect_and_apply(self: &Arc<Self>) {
        let me = self.clone();
        crate::util::spawn("mouse", move || {
            me.run(true, |m, p, sync| apply_all(m, p, sync), None);
        });
    }

    /// Tras un cambio de dispositivos USB: revisa si sigue ahi y, si no estaba, conecta.
    pub fn recheck(self: &Arc<Self>) {
        let me = self.clone();
        crate::util::spawn("mouse", move || {
            {
                let mut io = me.io.lock().unwrap();
                if let Some(c) = io.as_ref() {
                    if c.mouse.device_mode().is_err() {
                        me.disconnect(&mut io);
                    }
                }
            }
            let connected = me.io.lock().unwrap().is_some();
            if !connected {
                me.run(true, |m, p, sync| apply_all(m, p, sync), None);
            } else {
                me.shared.notify.changed();
            }
        });
    }

    pub fn apply_performance(self: &Arc<Self>) {
        let me = self.clone();
        crate::util::spawn("mouse", move || {
            me.run(false, |m, p, _| {
                m.set_polling(p.polling_rate)?;
                apply_lift(m, p)?;
                apply_dpi(m, p)
            }, None);
        });
    }

    pub fn apply_lighting(self: &Arc<Self>, sync: Option<Arc<LightSync>>) {
        let me = self.clone();
        crate::util::spawn("mouse", move || {
            me.run(false, |m, p, sync| apply_lighting(m, p, sync), sync);
        });
    }

    pub fn apply_buttons(self: &Arc<Self>) {
        let me = self.clone();
        crate::util::spawn("mouse", move || {
            me.run(false, |m, p, _| apply_buttons(m, p), None);
            me.rebind_software();
        });
    }

    /// Aplica todo y espera (pruebas y perfiles de juego).
    pub fn apply_all_blocking(self: &Arc<Self>) -> bool {
        self.run(true, |m, p, sync| apply_all(m, p, sync), None);
        self.connected()
    }

    fn run(
        self: &Arc<Self>,
        connect: bool,
        work: impl FnOnce(&Cobra, &DeviceProfile, &mut SyncPoint) -> Result<(), Gone>,
        sync: Option<Arc<LightSync>>,
    ) {
        let mut sp = SyncPoint::new(sync);
        let mut io = self.io.lock().unwrap();
        let mut changed = false;
        if io.is_none() && connect {
            if let Some(mouse) = Cobra::connect() {
                let me = Arc::downgrade(self);
                let events = razer::listen_events(Arc::new(move |dpi| {
                    if let Some(me) = me.upgrade() {
                        me.on_dpi(dpi);
                    }
                }));
                *io = Some(Conn { mouse, events });
            }
            changed = true;
        }
        let profile = self.shared.settings().device.clone();
        let result = match io.as_ref() {
            None => {
                self.state.lock().unwrap().last_error = Some("No se encontró el Razer Cobra. Revisa que esté conectado por USB.".into());
                Ok(())
            }
            Some(c) => work(&c.mouse, &profile, &mut sp),
        };
        match result {
            Ok(()) => {
                if io.is_some() {
                    self.state.lock().unwrap().last_error = None;
                }
            }
            Err(Gone) => {
                self.state.lock().unwrap().last_error = Some("Se perdió la conexión con el mouse.".into());
                self.disconnect(&mut io);
                changed = true;
            }
        }
        {
            let mut st = self.state.lock().unwrap();
            st.connected = io.is_some();
            st.firmware = io.as_ref().map(|c| c.mouse.firmware.clone()).unwrap_or_default();
        }
        let had_buttons = io.is_some();
        drop(io);
        if changed && had_buttons {
            self.rebind_software();
        }
        self.shared.notify.changed();
    }

    fn disconnect(&self, io: &mut Option<Conn>) {
        if let Some(c) = io.take() {
            if let Some(e) = c.events {
                e.cancel();
            }
        }
    }

    /// El boton de DPI del mouse cambio la sensibilidad (desde el hilo de avisos).
    fn on_dpi(&self, dpi: i32) {
        {
            let mut s = self.shared.settings();
            if let Some(i) = s.device.dpi_stages.iter().position(|d| *d == dpi) {
                s.device.active_stage = i as i32 + 1;
            }
        }
        self.shared.save_soon();
        self.state.lock().unwrap().last_dpi_event = Some((dpi, std::time::Instant::now()));
        crate::toast::dpi(dpi);
        self.shared.notify.changed();
    }

    /// Asigna F13..F24 a las acciones por software y actualiza el hook.
    pub fn rebind_software(&self) {
        let (profile, macros) = {
            let s = self.shared.settings();
            (s.device.clone(), s.macros.clone())
        };
        let bindings: Vec<(u8, ButtonAction)> = plan(&profile).into_iter().filter(|p| p.3 != 0).map(|p| (p.3, p.2)).collect();
        crate::input::set_bindings(bindings, macros);
    }
}

fn apply_all(m: &Cobra, p: &DeviceProfile, sync: &mut SyncPoint) -> Result<(), Gone> {
    // Modo normal: en modo driver (como lo deja Synapse) el boton de DPI espera a un software.
    m.set_device_mode(0)?;
    m.set_polling(p.polling_rate)?;
    apply_dpi(m, p)?;
    apply_lift(m, p)?;
    apply_lighting(m, p, sync)?;
    apply_buttons(m, p)
}

fn apply_lift(m: &Cobra, p: &DeviceProfile) -> Result<(), Gone> {
    if let Some(d) = p.lift_off {
        m.set_lift_off(d.clamp(1, 3) as u8)?;
    }
    Ok(())
}

fn apply_dpi(m: &Cobra, p: &DeviceProfile) -> Result<(), Gone> {
    let stages = if p.dpi_stages.is_empty() { vec![800] } else { p.dpi_stages.clone() };
    let active = p.active_stage.clamp(1, stages.len() as i32);
    m.set_dpi_stages(&stages, active)?;
    m.set_dpi(stages[(active - 1) as usize])?;
    Ok(())
}

fn apply_lighting(m: &Cobra, p: &DeviceProfile, sync: &mut SyncPoint) -> Result<(), Gone> {
    sync.start();
    m.set_effect(p.effect, p.color1, p.color2, p.reactive_speed)?;
    m.set_brightness(p.brightness)?;
    Ok(())
}

fn apply_buttons(m: &Cobra, p: &DeviceProfile) -> Result<(), Gone> {
    for (id, hypershift, action, key) in plan(p) {
        m.set_button(id, hypershift, &action, key)?;
    }
    Ok(())
}

/// Asigna F13..F24 en orden fijo a las acciones por software. Si se acaban las teclas, el
/// boton queda con su funcion de fabrica.
pub fn plan(p: &DeviceProfile) -> Vec<(u8, bool, ButtonAction, u8)> {
    let mut out = Vec::new();
    let mut next = razer::FIRST_SOFTWARE_KEY;
    for hypershift in [false, true] {
        for info in razer::BUTTONS.iter().filter(|b| b.remappable) {
            let mut action = p.resolve(info.id, hypershift);
            let mut key = 0;
            if action.is_software() {
                if next < razer::FIRST_SOFTWARE_KEY + razer::SOFTWARE_KEY_COUNT {
                    key = next;
                    next += 1;
                } else {
                    action = razer::factory_action(info.id);
                }
            }
            out.push((info.id, hypershift, action, key));
        }
    }
    out
}
