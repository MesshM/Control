//! Razer Cobra (USB, VID 0x1532 PID 0x00A3): protocolo 2.5 sobre reportes feature de 90 bytes,
//! sacado de Razer Synapse 4 (ver PROTOCOLO.md), y los avisos del firmware (boton de DPI).

use std::sync::Arc;

use crate::hid::{self, HidDevice};
use crate::settings::{ActionKind, ButtonAction, LightingEffect};
use crate::util::Rgb;

pub const VID: u16 = 0x1532;
pub const PID: u16 = 0x00A3;
pub const MIN_DPI: i32 = 200;
pub const MAX_DPI: i32 = 8500;
pub const DPI_STEP: i32 = 100;
pub const MAX_STAGES: usize = 5;

/// Unico slot de memoria del Cobra.
const PROFILE: u8 = 1;
/// Region del manifest de iluminacion: una sola, el logo.
const LOGO: u8 = 4;
const REPORT_LEN: usize = 91;
/// Synapse rota el id 0..30; el firmware no lo valida. 0x1F es el de OpenRazer.
const TRANSACTION: u8 = 0x1F;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    New = 0,
    Busy = 1,
    Success = 2,
    Failure = 3,
    Timeout = 4,
    NotSupported = 5,
}

#[derive(Debug)]
pub struct Reply {
    pub status: Status,
    pub args: Vec<u8>,
}

impl Reply {
    pub fn ok(&self) -> bool {
        self.status == Status::Success
    }
}

/// Error de E/S: el mouse se desconecto.
#[derive(Debug)]
pub struct Gone;

/// Transporte: interfaz 0 (MI_00), reporte feature de 91 bytes. Un comando a la vez.
pub struct Transport {
    dev: HidDevice,
}

impl Transport {
    pub fn open() -> Option<Transport> {
        for path in hid::find(VID, PID, &["&mi_00"]) {
            // Acceso 0: Windows tiene el mouse en exclusiva, pero los reportes feature pasan igual.
            if let Some(dev) = HidDevice::open(&path, false, false, false) {
                if dev.caps().map(|c| c.feature_len as usize >= REPORT_LEN).unwrap_or(false) {
                    return Some(Transport { dev });
                }
            }
        }
        None
    }

    pub fn send(&self, class: u8, id: u8, size: u8, args: &[u8]) -> Result<Reply, Gone> {
        let mut report = [0u8; REPORT_LEN];
        report[2] = TRANSACTION;
        report[6] = size;
        report[7] = class;
        report[8] = id;
        let n = args.len().min(80);
        report[9..9 + n].copy_from_slice(&args[..n]);
        let mut crc = 0u8;
        for b in &report[3..89] {
            crc ^= b;
        }
        report[89] = crc;
        if !self.dev.set_feature(&report) {
            return Err(Gone);
        }
        // Tiempos de rzDevice25 en Synapse: 5 ms entre escritura y lectura, hasta 30 lecturas.
        let mut reply = [0u8; REPORT_LEN];
        for _ in 0..30 {
            crate::util::sleep_ms(5);
            reply.fill(0);
            if !self.dev.get_feature(&mut reply) {
                return Err(Gone);
            }
            let status = match reply[1] {
                0 => Status::New,
                1 => Status::Busy,
                2 => Status::Success,
                3 => Status::Failure,
                4 => Status::Timeout,
                _ => Status::NotSupported,
            };
            if status == Status::Busy {
                continue;
            }
            // Una respuesta de otro comando (de Synapse si sigue abierto) no es nuestra.
            if reply[7] != class || (reply[8] & 0x7F) != (id & 0x7F) {
                continue;
            }
            let len = (reply[6] as usize).min(80);
            return Ok(Reply { status, args: reply[9..9 + len].to_vec() });
        }
        Ok(Reply { status: Status::Timeout, args: vec![] })
    }
}

fn hi(v: i32) -> u8 {
    (v >> 8) as u8
}
fn lo(v: i32) -> u8 {
    v as u8
}

pub fn clamp_dpi(dpi: i32) -> i32 {
    (dpi / DPI_STEP * DPI_STEP).clamp(MIN_DPI, MAX_DPI)
}

/// Operaciones de alto nivel del Cobra.
pub struct Cobra {
    t: Transport,
    pub firmware: String,
    pub serial: String,
}

impl Cobra {
    pub fn connect() -> Option<Cobra> {
        let t = Transport::open()?;
        let fw = t.send(0x00, 0x81, 2, &[]).ok()?;
        let firmware = if fw.ok() && fw.args.len() >= 2 { format!("{}.{:02}", fw.args[0], fw.args[1]) } else { "?".into() };
        let sn = t.send(0x00, 0x82, 22, &[]).ok()?;
        let serial = if sn.ok() { String::from_utf8_lossy(&sn.args).trim_end_matches('\0').to_string() } else { String::new() };
        Some(Cobra { t, firmware, serial })
    }

    /// Modo normal (0) o driver (3). Sin Synapse hay que volverlo a normal para que el boton
    /// de DPI funcione solo.
    pub fn set_device_mode(&self, mode: u8) -> Result<bool, Gone> {
        Ok(self.t.send(0x00, 0x04, 2, &[mode, 0])?.ok())
    }

    pub fn device_mode(&self) -> Result<Option<u8>, Gone> {
        let r = self.t.send(0x00, 0x84, 2, &[])?;
        Ok(if r.ok() { r.args.first().copied() } else { None })
    }

    pub fn set_polling(&self, hz: i32) -> Result<bool, Gone> {
        let code = if hz >= 1000 { 1 } else if hz >= 500 { 2 } else { 8 };
        Ok(self.t.send(0x00, 0x05, 1, &[code])?.ok())
    }

    pub fn polling(&self) -> Result<Option<i32>, Gone> {
        let r = self.t.send(0x00, 0x85, 1, &[])?;
        Ok(if !r.ok() {
            None
        } else {
            match r.args.first() {
                Some(1) => Some(1000),
                Some(2) => Some(500),
                Some(8) => Some(125),
                _ => None,
            }
        })
    }

    pub fn set_dpi(&self, dpi: i32) -> Result<bool, Gone> {
        let d = clamp_dpi(dpi);
        Ok(self.t.send(0x04, 0x05, 7, &[PROFILE, hi(d), lo(d), hi(d), lo(d), 0, 0])?.ok())
    }

    pub fn dpi(&self) -> Result<Option<i32>, Gone> {
        let r = self.t.send(0x04, 0x85, 7, &[PROFILE])?;
        Ok(if r.ok() && r.args.len() >= 3 { Some((r.args[1] as i32) << 8 | r.args[2] as i32) } else { None })
    }

    /// Etapas que recorre el boton de DPI. `active` empieza en 1.
    pub fn set_dpi_stages(&self, stages: &[i32], active: i32) -> Result<bool, Gone> {
        let n = stages.len().clamp(1, MAX_STAGES);
        let mut args = vec![0u8; 3 + 7 * n];
        args[0] = PROFILE;
        args[1] = active.clamp(1, n as i32) as u8;
        args[2] = n as u8;
        for i in 0..n {
            let d = clamp_dpi(*stages.get(i).unwrap_or(&800));
            let o = 3 + 7 * i;
            args[o] = (i + 1) as u8;
            args[o + 1] = hi(d);
            args[o + 2] = lo(d);
            args[o + 3] = hi(d);
            args[o + 4] = lo(d);
        }
        Ok(self.t.send(0x04, 0x06, args.len() as u8, &args)?.ok())
    }

    pub fn dpi_stages(&self) -> Result<Option<(Vec<i32>, i32)>, Gone> {
        let r = self.t.send(0x04, 0x86, 80, &[PROFILE])?;
        if !r.ok() || r.args.len() < 3 {
            return Ok(None);
        }
        let n = r.args[2] as usize;
        let mut list = Vec::new();
        for i in 0..n {
            let o = 3 + 7 * i;
            if o + 4 >= r.args.len() {
                break;
            }
            list.push((r.args[o + 1] as i32) << 8 | r.args[o + 2] as i32);
        }
        Ok(Some((list, r.args[1] as i32)))
    }

    pub fn set_effect(&self, effect: LightingEffect, c1: Rgb, c2: Rgb, speed: i32) -> Result<bool, Gone> {
        let a = c1.to_led();
        let b = c2.to_led();
        let args: Vec<u8> = match effect {
            LightingEffect::Off => vec![PROFILE, LOGO, 0, 0, 0, 0],
            LightingEffect::Static => vec![PROFILE, LOGO, 1, 0, 0, 1, a.r, a.g, a.b],
            LightingEffect::Breathing => vec![PROFILE, LOGO, 2, 1, 0, 1, a.r, a.g, a.b],
            LightingEffect::BreathingDual => vec![PROFILE, LOGO, 2, 2, 0, 2, a.r, a.g, a.b, b.r, b.g, b.b],
            LightingEffect::BreathingRandom => vec![PROFILE, LOGO, 2, 0, 0, 0],
            LightingEffect::Spectrum => vec![PROFILE, LOGO, 3, 0, 0, 0],
            LightingEffect::Reactive => vec![PROFILE, LOGO, 5, 0, speed.clamp(1, 4) as u8, 1, a.r, a.g, a.b],
        };
        Ok(self.t.send(0x0F, 0x02, args.len() as u8, &args)?.ok())
    }

    /// Brillo 0-100. El firmware no responde al Get, solo al Set.
    pub fn set_brightness(&self, percent: i32) -> Result<bool, Gone> {
        let v = (percent.clamp(0, 100) as f64 / 100.0 * 255.0).round() as u8;
        Ok(self.t.send(0x0F, 0x04, 3, &[PROFILE, LOGO, v])?.ok())
    }

    /// Distancia de despegue, como Synapse para el Cobra (motor pixart3349CalibrationEngine,
    /// chunk 5862): sensor de proximidad 4 de la clase de calibracion nueva (1). Activa el
    /// sensor (`0B:03 [1, 4, 1]`) y escribe la distancia (`0B:05 [1, 4, d]`). Synapse usa 1-3
    /// (3 de fabrica). Una vez activado, el firmware no lo apaga hasta reconectar el mouse.
    pub fn set_lift_off(&self, distance: u8) -> Result<bool, Gone> {
        if !self.t.send(0x0B, 0x03, 3, &[1, 4, 1])?.ok() {
            return Ok(false);
        }
        Ok(self.t.send(0x0B, 0x05, 10, &[1, 4, distance])?.ok())
    }

    /// (sensor activo, distancia) de despegue.
    pub fn lift_off(&self) -> Result<Option<(bool, u8)>, Gone> {
        let st = self.t.send(0x0B, 0x83, 3, &[1, 4])?;
        let cfg = self.t.send(0x0B, 0x85, 10, &[1, 4])?;
        Ok(if st.ok() && cfg.ok() && st.args.len() >= 3 && cfg.args.len() >= 3 { Some((st.args[2] != 0, cfg.args[2])) } else { None })
    }

    /// Comando crudo (diagnostico).
    pub fn raw(&self, class: u8, id: u8, size: u8, args: &[u8]) -> Result<Reply, Gone> {
        self.t.send(class, id, size, args)
    }


    /// Ids de boton que acepta el firmware (02:84). En el Cobra: 1 2 3 4 5 96 9 10.
    pub fn button_ids(&self) -> Result<Vec<u8>, Gone> {
        let r = self.t.send(0x02, 0x84, 80, &[PROFILE])?;
        if !r.ok() || r.args.is_empty() {
            return Ok(vec![]);
        }
        let n = r.args[0] as usize;
        Ok(r.args.iter().skip(1).take(n).copied().collect())
    }

    /// `software_key`: uso HID F13-F24 que manda el boton si la accion es por software.
    pub fn set_button(&self, id: u8, hypershift: bool, action: &ButtonAction, software_key: u8) -> Result<bool, Gone> {
        let (f, data) = encode(action, software_key);
        let mut args = [0u8; 80];
        args[0] = PROFILE;
        args[1] = id;
        args[2] = hypershift as u8;
        args[3] = f;
        args[4] = data.len() as u8;
        args[5..5 + data.len()].copy_from_slice(&data);
        Ok(self.t.send(0x02, 0x0C, 80, &args)?.ok())
    }
}

/// Funcion y datos de firmware de una accion (codificadores de Synapse, mw/6120).
pub fn encode(a: &ButtonAction, software_key: u8) -> (u8, Vec<u8>) {
    let ms = (1000 / a.turbo_rate.max(1)).clamp(1, 1000) as u16;
    match a.kind {
        ActionKind::Disabled => (0, vec![]),
        ActionKind::MouseButton => (1, vec![a.button]),
        ActionKind::Key => (2, vec![a.modifiers, a.key_usage]),
        ActionKind::Media => (10, vec![(a.media_usage >> 8) as u8, a.media_usage as u8]),
        ActionKind::Dpi => (6, vec![a.dpi_op]),
        ActionKind::DoubleClick => (11, vec![1]),
        ActionKind::Turbo => (14, vec![a.button, (ms >> 8) as u8, ms as u8]),
        ActionKind::Hypershift => (12, vec![1]),
        ActionKind::Macro | ActionKind::Launch => (2, vec![0, software_key]),
        ActionKind::Default => (1, vec![a.button]),
    }
}

/// Un boton fisico del Cobra.
pub struct ButtonInfo {
    pub id: u8,
    pub name: &'static str,
    pub short: &'static str,
    pub remappable: bool,
}

pub const BUTTONS: [ButtonInfo; 8] = [
    ButtonInfo { id: 1, name: "Clic izquierdo", short: "Izq", remappable: false },
    ButtonInfo { id: 2, name: "Clic derecho", short: "Der", remappable: true },
    ButtonInfo { id: 3, name: "Clic de rueda", short: "Med", remappable: true },
    ButtonInfo { id: 9, name: "Rueda arriba", short: "R▲", remappable: true },
    ButtonInfo { id: 10, name: "Rueda abajo", short: "R▼", remappable: true },
    ButtonInfo { id: 5, name: "Lateral delantero", short: "Adelante", remappable: true },
    ButtonInfo { id: 4, name: "Lateral trasero", short: "Atrás", remappable: true },
    ButtonInfo { id: 96, name: "Botón de DPI", short: "DPI", remappable: true },
];

pub fn button_info(id: u8) -> &'static ButtonInfo {
    BUTTONS.iter().find(|b| b.id == id).unwrap_or(&BUTTONS[0])
}

/// Accion de fabrica de un boton.
pub fn factory_action(id: u8) -> ButtonAction {
    if id == 96 {
        ButtonAction { kind: ActionKind::Dpi, dpi_op: 6, ..Default::default() }
    } else {
        ButtonAction::mouse(id)
    }
}

/// F13..F24 (usos HID 0x68..0x73): lo que manda el boton en lugar de un macro.
pub const FIRST_SOFTWARE_KEY: u8 = 0x68;
pub const SOFTWARE_KEY_COUNT: u8 = 12;

/// Avisos del firmware en MI_01&COL05: `[05 aviso, 02 DPI, xH, xL, yH, yL]` al apretar el
/// boton de DPI. Un hilo bloqueado en ReadFile, sin consumo mientras espera.
pub fn listen_events(on_dpi: Arc<dyn Fn(i32) + Send + Sync>) -> Option<Arc<HidDevice>> {
    for path in hid::find(VID, PID, &["&mi_01", "&col05"]) {
        let Some(dev) = HidDevice::open(&path, true, false, false) else { continue };
        let len = dev.caps().map(|c| c.input_len as usize).unwrap_or(0);
        if len == 0 {
            continue;
        }
        let dev = Arc::new(dev);
        let d = dev.clone();
        crate::util::spawn("avisos-razer", move || {
            let mut buf = vec![0u8; len];
            // Termina cuando se desconecta el mouse o se cierra el handle.
            while let Some(n) = d.read_blocking(&mut buf) {
                if n >= 6 && buf[0] == 0x05 && buf[1] == 0x02 {
                    on_dpi((buf[2] as i32) << 8 | buf[3] as i32);
                }
            }
        });
        return Some(dev);
    }
    None
}
