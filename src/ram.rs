//! Luz de la RAM Kingston FURY Beast DDR4 RGB por SMBus (PawnIO). Secuencia, tiempos e
//! indice por modulo de MSI Center (KingstonDDR5_Change de MBAPI_x86.dll), ver PROTOCOLO.md.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use crate::core::{LightSync, SharedRef, SyncPoint};
use crate::pawnio::{OpenError, Smbus};
use crate::settings::RamEffect;
use crate::util::{sleep_ms, Rgb};

const FIRST: u8 = 0x58;
const LAST: u8 = 0x5F;
const REG_MODEL: u8 = 0x06;
const REG_APPLY: u8 = 0x08;
const REG_MODE: u8 = 0x09;
const REG_INDEX: u8 = 0x0B;
const REG_DIRECTION: u8 = 0x0C;
const REG_DELAY: u8 = 0x0D;
const REG_SPEED: u8 = 0x0E;
const BEGIN: u8 = 0x53;
const END: u8 = 0x44;
const BOTTOM_TO_TOP: u8 = 0x01;
const MODEL_BEAST: u8 = 0x23;
const MODEL_BEAST_WHITE: u8 = 0x21;

/// Controladores de luz encontrados (SPD + 8 de cada modulo).
pub struct Fury {
    addresses: Vec<u8>,
    pub lost: bool,
}

impl Fury {
    pub fn modules(&self) -> usize {
        self.addresses.len()
    }

    /// Busca modulos FURY DDR4 RGB. Solo lee. Cuenta si da el modelo o si el SPD dice
    /// DDR4 de Kingston (asi detectan MSI Center y FURY CTRL).
    pub fn detect(bus: &Smbus) -> Option<Fury> {
        let mut found = Vec::new();
        let mut log = Vec::new();
        {
            let _hold = bus.lock();
            for a in FIRST..=LAST {
                let Some(word) = bus.read_word(a, REG_MODEL) else { continue };
                let model = (word >> 8) as u8;
                if model == MODEL_BEAST || model == MODEL_BEAST_WHITE {
                    found.push(a);
                    log.push(format!("0x{a:02X} modelo {model:02X}"));
                } else if let Some(part) = kingston_part(bus, a - 8) {
                    found.push(a);
                    log.push(format!("0x{a:02X} {part}"));
                } else {
                    log.push(format!("0x{a:02X} no es Kingston (modelo {model:02X})"));
                }
            }
        }
        crate::log::device(format!(
            "RAM: {}",
            if log.is_empty() { "ningún controlador responde".into() } else { log.join(", ") }
        ));
        (!found.is_empty()).then_some(Fury { addresses: found, lost: false })
    }

    fn all(&mut self, bus: &Smbus, reg: u8, value: u8) {
        for &a in &self.addresses {
            if !bus.write_byte(a, reg, value) {
                self.lost = true;
            }
        }
        sleep_ms(5);
    }

    fn open(&mut self, bus: &Smbus) {
        self.all(bus, REG_APPLY, BEGIN);
        sleep_ms(55);
    }

    /// Fondo (registros 0x23-0x25). FURY CTRL lo manda en decimas si algun canal pasa de 26.
    fn background(&mut self, bus: &Smbus, c: Rgb) {
        let c = c.to_led();
        let (r, g, b) = if c.r > 26 || c.g > 26 || c.b > 26 { (c.r / 10, c.g / 10, c.b / 10) } else { (c.r, c.g, c.b) };
        self.all(bus, 0x23, r);
        self.all(bus, 0x24, g);
        self.all(bus, 0x25, b);
    }

    fn colors(&mut self, bus: &Smbus, colors: &[Rgb]) {
        self.all(bus, 0x30, colors.len() as u8);
        for (i, c) in colors.iter().enumerate() {
            let base = 0x31 + (i * 3) as u8;
            self.all(bus, base, c.r);
            self.all(bus, base + 1, c.g);
            self.all(bus, base + 2, c.b);
        }
    }

    /// Aplica un efecto a todos los modulos a la vez, sincronizados.
    #[allow(clippy::too_many_arguments)]
    pub fn apply(
        &mut self,
        bus: &Smbus,
        effect: RamEffect,
        c1: Rgb,
        c2: Rgb,
        brightness: i32,
        speed: i32,
        two_colors: bool,
        palette: Option<&[Rgb]>,
        breath_step: Option<i32>,
        background: Rgb,
        start: &mut SyncPoint,
    ) {
        // Todo el cambio con el bus tomado.
        let _hold = bus.lock();
        self.lost = false;
        let speed = (speed.clamp(1, 5) - 1) as usize;
        let mut c1 = c1.to_led();
        let c2 = c2.to_led();
        let list: Option<Vec<Rgb>> = palette.filter(|p| !p.is_empty()).map(|p| p.iter().take(10).map(|c| c.to_led()).collect());
        let mut effect = effect;
        let mut brightness = brightness;
        if effect == RamEffect::Off {
            effect = RamEffect::Static;
            c1 = Rgb::new(0, 0, 0);
            brightness = 0;
        }

        // Preambulo: cada modulo recibe su posicion en la cadena (el primero, la mas alta).
        self.open(bus);
        let n = self.addresses.len();
        let no_roles = matches!(effect, RamEffect::Rain | RamEffect::Firework);
        if n > 1 {
            for i in 0..n {
                let role = if no_roles { 0 } else { (n - i - 1) as u8 };
                if !bus.write_byte(self.addresses[i], REG_INDEX, role) {
                    self.lost = true;
                }
            }
            sleep_ms(5);
        }
        self.all(bus, REG_APPLY, END);
        sleep_ms(30);

        self.open(bus);
        let mode = match effect {
            RamEffect::Static => 0x00,
            RamEffect::Rainbow | RamEffect::Spectrum => 0x01,
            RamEffect::Breathing => 0x03,
            RamEffect::Dynamic => 0x04,
            RamEffect::Comet => 0x06,
            RamEffect::Flame => 0x09,
            RamEffect::Twilight => 0x0A,
            RamEffect::Wave => 0x11,
            RamEffect::Ecg => 0x02,
            RamEffect::ElectricCurrent => 0x07,
            RamEffect::CountDown => 0x08,
            RamEffect::Fury => 0x0B,
            RamEffect::Running | RamEffect::Slide | RamEffect::Cross | RamEffect::Snake => 0x05,
            RamEffect::Rain | RamEffect::Firework => 0x06,
            RamEffect::Off => 0x00,
        };
        self.all(bus, REG_MODE, mode);

        match effect {
            RamEffect::Static | RamEffect::Off => self.colors(bus, &[c1]),
            RamEffect::Rainbow | RamEffect::Spectrum => {
                // Mismo modo; los distingue el retardo entre LEDs.
                self.all(bus, REG_DIRECTION, BOTTOM_TO_TOP);
                self.all(bus, REG_DELAY, if effect == RamEffect::Spectrum { 4 } else { 0 });
                self.all(bus, REG_SPEED, [64, 40, 25, 15, 6][speed]);
            }
            RamEffect::Breathing => {
                let s = breath_step.map(|s| s.clamp(1, 9)).unwrap_or([9, 7, 5, 3, 1][speed]) as u8;
                self.all(bus, 0x16, s * 3);
                self.all(bus, 0x17, s);
                self.all(bus, 0x18, s);
                self.all(bus, 0x19, s * 3);
                self.all(bus, 0x1A, 1);
                self.all(bus, 0x1B, 100);
                self.all(bus, 0x1C, 64);
                // MSI deja el minimo en 1, no en 0.
                self.all(bus, 0x1D, 1);
                self.all(bus, REG_DELAY, 0);
                self.all(bus, REG_SPEED, 0);
                if let Some(l) = &list {
                    self.colors(bus, l);
                } else if two_colors {
                    self.colors(bus, &[c1, c2]);
                } else {
                    self.colors(bus, &[c1]);
                }
            }
            RamEffect::Dynamic => {
                // Milisegundos en 16 bits (alto, bajo); MSI: 300 de espera y 1500 de fundido.
                let wait = [800u16, 500, 300, 200, 100][speed];
                let fade = wait * 5;
                self.all(bus, 0x12, (wait >> 8) as u8);
                self.all(bus, 0x13, wait as u8);
                self.all(bus, 0x14, (fade >> 8) as u8);
                self.all(bus, 0x15, fade as u8);
                self.all(bus, REG_DELAY, 0);
                self.all(bus, REG_SPEED, 0);
                let l = list.clone().unwrap_or(vec![c1, c2]);
                self.colors(bus, &l);
            }
            RamEffect::Comet => {
                self.all(bus, REG_DIRECTION, BOTTOM_TO_TOP);
                self.all(bus, REG_DELAY, 0);
                self.all(bus, REG_SPEED, [60, 40, 25, 12, 4][speed]);
                self.all(bus, 0x26, 7);
                let l = list.clone().unwrap_or(vec![c1]);
                self.colors(bus, &l);
            }
            RamEffect::Flame => {
                self.all(bus, REG_DIRECTION, BOTTOM_TO_TOP);
                self.all(bus, REG_SPEED, [64, 58, 52, 46, 40][speed]);
                self.all(bus, REG_DELAY, 0);
            }
            RamEffect::Wave => {
                self.all(bus, REG_DIRECTION, 1);
                self.all(bus, REG_DELAY, 2);
                self.all(bus, REG_SPEED, scale(40, speed));
            }
            RamEffect::Ecg | RamEffect::ElectricCurrent | RamEffect::CountDown | RamEffect::Fury => {
                // Valores de FURY CTRL (ddr5_*_mode): retardo, velocidad (de su rango) y un color.
                let (ir, sp) = match effect {
                    RamEffect::Ecg => (3, ranged(0.0, 10.0, speed)),
                    RamEffect::ElectricCurrent => (0, ranged(5.0, 18.0, speed)),
                    RamEffect::CountDown => (0, ranged(20.0, 76.0, speed)),
                    _ => (0, scale(76, speed)),
                };
                self.all(bus, REG_DIRECTION, 1);
                self.all(bus, REG_DELAY, ir);
                self.all(bus, REG_SPEED, sp);
                self.background(bus, background);
                let l = list.clone().unwrap_or(vec![c1]);
                self.colors(bus, &l);
            }
            RamEffect::Running | RamEffect::Slide | RamEffect::Cross | RamEffect::Snake => {
                // (direccion, retardo, velocidad, LED encendidos) de ddr5_running_mode.
                let (dir, ir, sp, leds) = match effect {
                    RamEffect::Running => (None, 0, 21, 12),
                    RamEffect::Slide => (Some(2), 3, 8, 4),
                    RamEffect::Cross => (None, 0, 8, 3),
                    _ => (None, 12, 40, 12),
                };
                let alternate = matches!(effect, RamEffect::Cross | RamEffect::Snake);
                for (i, &a) in self.addresses.clone().iter().enumerate() {
                    // Cruz y serpiente alternan el sentido de un modulo al siguiente.
                    let d = dir.unwrap_or(if alternate { [1, 2][i % 2] } else { 1 });
                    if !bus.write_byte(a, REG_DIRECTION, d) {
                        self.lost = true;
                    }
                }
                sleep_ms(5);
                self.all(bus, REG_DELAY, ir);
                self.all(bus, REG_SPEED, scale(sp, speed));
                self.all(bus, 0x26, leds);
                self.background(bus, background);
                let l = list.clone().unwrap_or(vec![c1, c2]);
                self.colors(bus, &l);
            }
            RamEffect::Rain | RamEffect::Firework => {
                // Cada modulo con un desfase de velocidad, para que no caigan juntos.
                let (dir, base, lo, hi, offsets, leds) = if effect == RamEffect::Rain {
                    (2, 8, 8.0, 28.0, [11u8, 0, 15, 9], 3)
                } else {
                    (1, 33, 33.0, 83.0, [15u8, 0, 19, 4], 7)
                };
                let _ = base;
                self.all(bus, REG_DIRECTION, dir);
                self.all(bus, REG_DELAY, 0);
                let sp = ranged(lo, hi, speed);
                for (i, &a) in self.addresses.clone().iter().enumerate() {
                    if !bus.write_byte(a, REG_SPEED, sp.saturating_add(offsets[i % 4])) {
                        self.lost = true;
                    }
                }
                sleep_ms(5);
                self.all(bus, 0x26, leds);
                let l = list.clone().unwrap_or(vec![c1, c2]);
                self.colors(bus, &l);
            }
            RamEffect::Twilight => {
                self.all(bus, REG_DELAY, 0);
                self.all(bus, REG_SPEED, [128, 96, 64, 40, 20][speed]);
            }
        }

        self.all(bus, 0x20, brightness.clamp(0, 100) as u8);
        self.all(bus, 0x27, n as u8);
        start.start();
        self.all(bus, REG_APPLY, END);
        sleep_ms(50);
    }
}

/// Velocidad 1..5 (lento..rapido) dentro del rango de FURY CTRL: el valor alto es el lento.
fn ranged(min: f64, max: f64, speed: usize) -> u8 {
    let p = speed as f64 * 25.0;
    (min + (max - min) * (100.0 - p) / 100.0).round().clamp(0.0, 255.0) as u8
}

/// Velocidad 1..5 alrededor del valor de fabrica de FURY CTRL (la 3, la del medio).
fn scale(default: u32, speed: usize) -> u8 {
    let f = [3.0, 1.8, 1.0, 0.6, 0.35][speed];
    (default as f64 * f).round().clamp(1.0, 255.0) as u8
}

/// Numero de parte si el modulo del SPD es un DDR4 de Kingston.
fn kingston_part(bus: &Smbus, spd: u8) -> Option<String> {
    if bus.read_byte(spd, 2) != Some(0x0C) {
        return None;
    }
    bus.spd_page(1);
    let result = (|| {
        // Pagina 1: fabricante (bytes 320-321, el bit 7 es paridad) y numero de parte (329-348).
        if bus.read_byte(spd, 64).map(|b| b & 0x7F) != Some(0x01) || bus.read_byte(spd, 65) != Some(0x98) {
            return None;
        }
        let part: String = (0..20).map(|i| bus.read_byte(spd, 73 + i).unwrap_or(0x20) as char).collect();
        let t = part.trim().to_string();
        Some(if t.is_empty() { "Kingston".into() } else { t })
    })();
    // Siempre de vuelta a la pagina 0: la que esperan la BIOS y los demas programas.
    bus.spd_page(0);
    result
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BusState {
    Ready,
    NoDriver,
    NeedsAdmin,
    Unsupported,
}

struct Inner {
    bus: Option<Smbus>,
    ram: Option<Fury>,
    state: BusState,
    expected: usize,
}

/// Servicio de la RAM: busca, aplica y recupera modulos perdidos.
pub struct RamService {
    shared: SharedRef,
    inner: Mutex<Inner>,
    searching: AtomicBool,
    recovering: AtomicBool,
    modules: AtomicUsize,
}

pub type RamRef = Arc<RamService>;

impl RamService {
    pub fn new(shared: SharedRef) -> RamRef {
        Arc::new(RamService {
            shared,
            inner: Mutex::new(Inner { bus: None, ram: None, state: BusState::NoDriver, expected: 0 }),
            searching: AtomicBool::new(true),
            recovering: AtomicBool::new(false),
            modules: AtomicUsize::new(0),
        })
    }

    pub fn available(&self) -> bool {
        self.modules.load(Ordering::Relaxed) > 0
    }

    pub fn status(&self) -> String {
        let st = self.inner.lock().map(|i| i.state).unwrap_or(BusState::NoDriver);
        let m = self.modules.load(Ordering::Relaxed);
        if self.searching.load(Ordering::Relaxed) && m == 0 {
            return "Buscando…".into();
        }
        match st {
            BusState::NoDriver => "Falta instalar PawnIO".into(),
            BusState::NeedsAdmin => "Control tiene que correr como administrador".into(),
            BusState::Unsupported => "La placa no tiene un SMBus compatible".into(),
            BusState::Ready if m == 0 => "No se encontraron módulos Kingston FURY RGB".into(),
            BusState::Ready => format!("Kingston FURY · {m} módulo{}", if m == 1 { "" } else { "s" }),
        }
    }

    /// Al arrancar: prepara el driver, cierra lo que pisa la luz, busca y aplica.
    pub fn connect_and_apply(self: &Arc<Self>) {
        let me = self.clone();
        crate::util::spawn("ram-buscar", move || {
            if crate::util::is_elevated() {
                if !crate::util::services::start("PawnIO") {
                    crate::log::device("RAM: no se pudo iniciar PawnIO");
                }
                let stop = me.shared.settings().stop_lighting_conflicts;
                if stop {
                    crate::conflicts::stop_ram_conflicts();
                }
            }
            me.run(true, None);
            for wait in [2u64, 5, 10] {
                let st = me.inner.lock().unwrap().state;
                if me.available() || st != BusState::Ready {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_secs(wait));
                me.run(true, None);
            }
            me.searching.store(false, Ordering::Relaxed);
            crate::log::device(format!("RAM: {}", me.status()));
            me.shared.notify.changed();
        });
    }

    /// Vuelve a buscar y reaplica (al volver de suspension o desde Reintentar).
    pub fn recheck(self: &Arc<Self>) {
        {
            let mut i = self.inner.lock().unwrap();
            i.ram = None;
        }
        self.modules.store(0, Ordering::Relaxed);
        self.searching.store(true, Ordering::Relaxed);
        self.shared.notify.changed();
        self.connect_and_apply();
    }

    pub fn apply(self: &Arc<Self>, sync: Option<Arc<LightSync>>) {
        let me = self.clone();
        crate::util::spawn("ram-aplicar", move || me.run(false, sync));
    }

    /// Aplica y espera (perfiles de juego, pruebas).
    pub fn apply_blocking(self: &Arc<Self>, sync: Option<Arc<LightSync>>) -> bool {
        self.run(false, sync);
        self.available()
    }

    fn run(self: &Arc<Self>, connect: bool, sync: Option<Arc<LightSync>>) {
        let mut start = SyncPoint::new(sync);
        let mut i = self.inner.lock().unwrap();
        let mut changed = false;
        if connect && i.bus.is_none() {
            match Smbus::open() {
                Ok(b) => {
                    i.bus = Some(b);
                    i.state = BusState::Ready;
                }
                Err(e) => {
                    i.state = match e {
                        OpenError::NoDriver => BusState::NoDriver,
                        OpenError::NeedsAdmin => BusState::NeedsAdmin,
                        OpenError::Unsupported => BusState::Unsupported,
                    }
                }
            }
            changed = true;
        }
        if connect && i.ram.is_none() {
            if let Some(bus) = &i.bus {
                i.ram = Fury::detect(bus);
                changed = true;
            }
        }
        let inner = &mut *i;
        let (Some(bus), Some(ram)) = (&inner.bus, &mut inner.ram) else {
            self.modules.store(0, Ordering::Relaxed);
            drop(i);
            if changed {
                self.shared.notify.changed();
            }
            return;
        };
        inner.expected = inner.expected.max(ram.modules());
        let s = self.shared.snapshot();
        apply_profile(&s, bus, ram, &mut start);
        if ram.lost || ram.modules() < inner.expected {
            // Un modulo no respondio ni con 30 reintentos: se vuelve a buscar y se repite.
            let again = Fury::detect(bus);
            crate::log::device(format!(
                "RAM: un módulo no respondió; al volver a buscar hay {} de {}",
                again.as_ref().map(|r| r.modules()).unwrap_or(0),
                inner.expected
            ));
            inner.ram = again;
            if let Some(r) = &mut inner.ram {
                let mut none = SyncPoint::new(None);
                apply_profile(&s, bus, r, &mut none);
            }
            if inner.ram.as_ref().map(|r| r.modules()).unwrap_or(0) < inner.expected {
                let me = self.clone();
                crate::util::spawn("ram-recuperar", move || me.recover_later());
            }
            changed = true;
        }
        self.modules.store(inner.ram.as_ref().map(|r| r.modules()).unwrap_or(0), Ordering::Relaxed);
        drop(i);
        if changed {
            self.shared.notify.changed();
        }
    }

    /// Vuelve a buscar el modulo perdido a los 2, 5, 15 y 60 s.
    fn recover_later(self: &Arc<Self>) {
        if self.recovering.swap(true, Ordering::SeqCst) {
            return;
        }
        for wait in [2u64, 5, 15, 60] {
            std::thread::sleep(std::time::Duration::from_secs(wait));
            let mut i = self.inner.lock().unwrap();
            let expected = i.expected;
            let Some(bus) = &i.bus else { break };
            let Some(mut found) = Fury::detect(bus) else { continue };
            if found.modules() < expected {
                continue;
            }
            let s = self.shared.snapshot();
            let mut none = SyncPoint::new(None);
            apply_profile(&s, bus, &mut found, &mut none);
            crate::log::device(format!("RAM: volvieron los {} módulos", found.modules()));
            self.modules.store(found.modules(), Ordering::Relaxed);
            i.ram = Some(found);
            drop(i);
            self.shared.notify.changed();
            self.recovering.store(false, Ordering::SeqCst);
            return;
        }
        crate::log::device("RAM: el módulo sigue sin responder; hace falta reiniciar la PC");
        self.recovering.store(false, Ordering::SeqCst);
    }
}

fn apply_profile(s: &crate::settings::AppSettings, bus: &Smbus, ram: &mut Fury, start: &mut SyncPoint) {
    let p = &s.ram;
    let together = s.lighting_together;
    // La paleta solo aplica por separado; juntos, la velocidad mas lenta y el ritmo calibrado.
    let palette: Option<Vec<Rgb>> = (p.use_palette && !together).then(|| p.palette.clone());
    ram.apply(
        bus,
        p.effect,
        p.color1,
        p.color2,
        p.brightness,
        if together { 1 } else { p.speed },
        p.two_colors,
        palette.as_deref(),
        together.then_some(s.sync_breath_step),
        p.background,
        start,
    );
}
