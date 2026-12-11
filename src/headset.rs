//! Audifonos Logitech G432 (USB, VID 046D PID 0A9C). El adaptador USB es un DSP Conexant
//! CX2089x con un ecualizador de 5 bandas en hardware: G HUB lo maneja con su
//! logi_audio_conexant.dll, que escribe la memoria del chip por HID (ver PROTOCOLO.md).
//! Reporte de salida 4 (39 bytes): `04 modo largo dirH dirL datos...`; modo 00 leer RAM, 40
//! escribir RAM, 20 leer EEPROM. Respuesta en el reporte 5 (35 bytes).
//! Ademas, el volumen de salida y del microfono por la topologia de WASAPI.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use windows::core::{Interface, GUID};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED, STGM_READ};
use windows::Win32::Foundation::PROPERTYKEY;

use crate::core::SharedRef;
use crate::hid::HidDevice;
use crate::settings::EqBand;

pub const VID: u16 = 0x046D;
pub const PID: u16 = 0x0A9C;
pub const BANDS: usize = 5;
const OUT_LEN: usize = 39;
const IN_LEN: usize = 35;
const READ_RAM: u8 = 0x00;
const WRITE_RAM: u8 = 0x40;
const READ_EEPROM: u8 = 0x20;
const REG_PROFILE: u16 = 0x1152;
/// Bit 0: el DSP toma los coeficientes nuevos. Los otros bits son del firmware (0x80 en
/// silencio, 0x92 sonando): hay que conservarlos.
const REG_APPLY: u16 = 0x1154;
const COEF_BASE: u16 = 0x0FE9;
const EEPROM_BANDS: u16 = 0x3F3C;
const SAMPLE_RATE: f64 = 48000.0;

#[derive(Debug)]
pub struct NoAnswer;

pub struct G432 {
    dev: HidDevice,
}

impl G432 {
    /// La coleccion HID con reportes de 39/35 bytes.
    pub fn open() -> Option<G432> {
        for path in crate::hid::find(VID, PID, &[]) {
            let Some(dev) = HidDevice::open(&path, true, true, true) else { continue };
            if let Some(c) = dev.caps() {
                if c.output_len as usize == OUT_LEN && c.input_len as usize == IN_LEN {
                    return Some(G432 { dev });
                }
            }
        }
        None
    }

    fn request(mode: u8, address: u16, len: u8, data: &[u8]) -> [u8; OUT_LEN] {
        let mut p = [0u8; OUT_LEN];
        p[0] = 4;
        p[1] = mode;
        p[2] = len;
        p[3] = (address >> 8) as u8;
        p[4] = address as u8;
        p[5..5 + data.len()].copy_from_slice(data);
        p
    }

    fn write(&self, p: &[u8]) -> Result<(), NoAnswer> {
        if self.dev.write_timeout(p, 1000) {
            Ok(())
        } else {
            Err(NoAnswer)
        }
    }

    fn read(&self, mode: u8, address: u16, len: u8) -> Result<Vec<u8>, NoAnswer> {
        self.write(&Self::request(mode, address, len, &[]))?;
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(400);
        let mut buf = [0u8; IN_LEN];
        while std::time::Instant::now() < deadline {
            let Some(n) = self.dev.read_timeout(&mut buf, 300) else { break };
            // Por la misma interfaz llegan los botones de volumen (otros reportes): se saltan.
            if n > 0 && buf[0] == 5 {
                return Ok(buf[1..1 + len as usize].to_vec());
            }
        }
        Err(NoAnswer)
    }

    pub fn active_profile(&self) -> Result<u8, NoAnswer> {
        Ok(self.read(READ_RAM, REG_PROFILE, 1)?[0] & 3)
    }

    /// Las bandas que dejo guardadas G HUB.
    pub fn saved_bands(&self) -> Result<Vec<EqBand>, NoAnswer> {
        let mut out = Vec::new();
        for i in 0..BANDS {
            let b = self.read(READ_EEPROM, EEPROM_BANDS + (i * 8) as u16, 8)?;
            let freq = b[0] as i32 | (b[1] as i32) << 8;
            let q = i16::from_le_bytes([b[2], b[3]]) as f64 / 256.0;
            let gain = i16::from_le_bytes([b[4], b[5]]) as f64 / 256.0;
            if !(20..=20000).contains(&freq) || q <= 0.0 {
                return Ok(vec![]);
            }
            out.push(EqBand { frequency: freq, q, gain });
        }
        Ok(out)
    }

    /// Escribe las 5 bandas en el perfil activo y las aplica (plano si `enabled` es false).
    pub fn set_equalizer(&self, bands: &[EqBand], enabled: bool) -> Result<(), NoAnswer> {
        let profile = self.active_profile()? as u16;
        // G HUB lee el registro de aplicar antes de escribir (si el DSP sigue ocupado, espera).
        for _ in 0..5 {
            if self.read(READ_RAM, REG_APPLY, 1)?[0] & 1 == 0 {
                break;
            }
            crate::util::sleep_ms(40);
        }
        for i in 0..BANDS {
            let band = if enabled { bands.get(i).copied().unwrap_or_default() } else { EqBand { frequency: 1000, q: 1.0, gain: 0.0 } };
            let address = COEF_BASE + profile * 0x37 + (i as u16) * 0x0B;
            self.write(&Self::request(WRITE_RAM, address, 0x0B, &coefficients(&band)))?;
        }
        // Como G HUB: leer, prender el bit 0, escribir, y 200 ms para que el DSP termine.
        let apply = self.read(READ_RAM, REG_APPLY, 1)?[0];
        self.write(&Self::request(WRITE_RAM, REG_APPLY, 1, &[apply | 1]))?;
        crate::util::sleep_ms(200);
        Ok(())
    }
}

/// Filtro de pico (RBJ) a 48 kHz en el formato del chip: b0, b1, b2, -a1, -a2 como enteros de
/// 16 bits con escala 2^(15-s), y detras s + 2 (lo mismo que logi_audio_conexant.dll).
pub fn coefficients(band: &EqBand) -> [u8; 11] {
    let gain = band.gain.clamp(-12.0, 12.0);
    let freq = band.frequency.clamp(20, 20000) as f64;
    let q = band.q.clamp(0.1, 20.0);
    let (mut b0, mut b1, mut b2, mut a1, mut a2) = (1.0, 0.0, 0.0, 0.0, 0.0);
    if gain.abs() >= 0.01 {
        let a = 10f64.powf(gain / 40.0);
        let w = 2.0 * std::f64::consts::PI * freq / SAMPLE_RATE;
        let alpha = w.sin() / (2.0 * q);
        let a0 = 1.0 + alpha / a;
        b0 = (1.0 + alpha * a) / a0;
        b1 = -2.0 * w.cos() / a0;
        b2 = (1.0 - alpha * a) / a0;
        a1 = -2.0 * w.cos() / a0;
        a2 = (1.0 - alpha / a) / a0;
    }
    let c = [b0, b1, b2, -a1, -a2];
    let max = c.iter().fold(0f64, |m, v| m.max(v.abs()));
    let shift = if max > 0.0 { (max.log2().floor() as i32 + 1).max(1) } else { 1 };
    let scale = 2f64.powi(15 - shift);
    let mut out = [0u8; 11];
    for (i, v) in c.iter().enumerate() {
        let x = (v * scale).round().clamp(i16::MIN as f64, i16::MAX as f64) as i16;
        out[i * 2..i * 2 + 2].copy_from_slice(&x.to_le_bytes());
    }
    out[10] = (shift + 2) as u8;
    out
}

/// Puntos de partida (dB por banda).
pub const PRESETS: [(&str, &str, [f64; 5]); 6] = [
    ("plano", "Plano", [0.0, 0.0, 0.0, 0.0, 0.0]),
    ("graves", "Más graves", [6.0, 3.0, 0.0, 0.0, 0.0]),
    ("fps", "Pasos (FPS)", [-4.0, -2.0, 1.0, 5.0, 3.0]),
    ("voz", "Voz", [-3.0, -1.0, 3.0, 4.0, 1.0]),
    ("musica", "Música", [3.0, 1.0, -1.0, 2.0, 3.0]),
    ("cine", "Cine", [4.0, 1.0, -1.0, 2.0, 4.0]),
];

pub fn default_bands(gains: Option<[f64; 5]>) -> Vec<EqBand> {
    let g = gains.unwrap_or([0.0; 5]);
    vec![
        EqBand { frequency: 80, q: 0.9, gain: g[0] },
        EqBand { frequency: 250, q: 1.0, gain: g[1] },
        EqBand { frequency: 1000, q: 1.0, gain: g[2] },
        EqBand { frequency: 4000, q: 1.0, gain: g[3] },
        EqBand { frequency: 12000, q: 0.9, gain: g[4] },
    ]
}

/// Respuesta en dB del EQ en una frecuencia (para dibujar la curva).
pub fn response_db(bands: &[EqBand], f: f64) -> f64 {
    let w = 2.0 * std::f64::consts::PI * f / SAMPLE_RATE;
    let mut total = 0.0;
    for b in bands {
        if b.gain.abs() < 0.01 {
            continue;
        }
        let a = 10f64.powf(b.gain / 40.0);
        let w0 = 2.0 * std::f64::consts::PI * b.frequency as f64 / SAMPLE_RATE;
        let alpha = w0.sin() / (2.0 * b.q.max(0.1));
        let (b0, b1, b2) = (1.0 + alpha * a, -2.0 * w0.cos(), 1.0 - alpha * a);
        let (a0, a1, a2) = (1.0 + alpha / a, -2.0 * w0.cos(), 1.0 - alpha / a);
        let (c1, s1, c2, s2) = (w.cos(), w.sin(), (2.0 * w).cos(), (2.0 * w).sin());
        let num = ((b0 + b1 * c1 + b2 * c2).powi(2) + (b1 * s1 + b2 * s2).powi(2)).sqrt();
        let den = ((a0 + a1 * c1 + a2 * c2).powi(2) + (a1 * s1 + a2 * s2).powi(2)).sqrt();
        total += 20.0 * (num / den).log10();
    }
    total
}

// ---------- Volumen por la topologia de WASAPI ----------

/// Un control de volumen del hardware de audio.
pub struct HardwareVolume {
    level: IAudioVolumeLevel,
    mute: Option<IAudioMute>,
    pub min_db: f32,
    pub max_db: f32,
}

impl HardwareVolume {
    pub fn db(&self) -> f32 {
        unsafe { self.level.GetLevel(0).unwrap_or(0.0) }
    }

    pub fn set_db(&self, v: f32) {
        unsafe {
            let n = self.level.GetChannelCount().unwrap_or(1);
            for c in 0..n {
                let _ = self.level.SetLevel(c, v.clamp(self.min_db, self.max_db), None);
            }
        }
    }

    pub fn percent(&self) -> i32 {
        if self.max_db > self.min_db {
            ((self.db() - self.min_db) / (self.max_db - self.min_db) * 100.0).round() as i32
        } else {
            0
        }
    }

    pub fn set_percent(&self, p: i32) {
        self.set_db(self.min_db + (self.max_db - self.min_db) * p.clamp(0, 100) as f32 / 100.0);
    }

    pub fn muted(&self) -> Option<bool> {
        self.mute.as_ref().and_then(|m| unsafe { m.GetMute().ok().map(|b| b.as_bool()) })
    }

    pub fn set_muted(&self, v: bool) {
        if let Some(m) = &self.mute {
            unsafe {
                let _ = m.SetMute(v, None);
            }
        }
    }
}

/// PKEY_DeviceInterface_FriendlyName: el nombre del adaptador ("Logitech G432 Gaming Headset").
const ADAPTER_NAME: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x026e516e_b814_414b_83cd_856d6fef4822), pid: 2 };

/// Primer control de volumen del camino de captura o salida del adaptador con ese nombre.
pub fn find_volume(adapter: &str, capture: bool) -> Option<HardwareVolume> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let devices = en.EnumAudioEndpoints(if capture { eCapture } else { eRender }, DEVICE_STATE_ACTIVE).ok()?;
        for i in 0..devices.GetCount().ok()? {
            let Ok(dev) = devices.Item(i) else { continue };
            let Ok(store) = dev.OpenPropertyStore(STGM_READ) else { continue };
            let Ok(v) = store.GetValue(&ADAPTER_NAME) else { continue };
            let name = v.to_string();
            if !name.to_lowercase().contains(&adapter.to_lowercase()) {
                continue;
            }
            let Ok(topo) = dev.Activate::<IDeviceTopology>(CLSCTX_ALL, None) else { continue };
            let Ok(conn) = topo.GetConnector(0) else { continue };
            let Ok(other) = conn.GetConnectedTo() else { continue };
            let Ok(part) = other.cast::<IPart>() else { continue };
            let mut seen = Vec::new();
            if let Some(v) = walk(&part, &mut seen, 0) {
                return Some(v);
            }
        }
    }
    None
}

unsafe fn activate<T: Interface>(part: &IPart) -> Option<T> {
    let mut out: *mut core::ffi::c_void = std::ptr::null_mut();
    part.Activate(CLSCTX_ALL.0, &T::IID, Some(&mut out)).ok()?;
    if out.is_null() {
        None
    } else {
        Some(T::from_raw(out))
    }
}

unsafe fn walk(part: &IPart, seen: &mut Vec<u32>, depth: usize) -> Option<HardwareVolume> {
    let id = part.GetLocalId().ok()?;
    if seen.contains(&id) || depth > 24 {
        return None;
    }
    seen.push(id);
    if let Some(level) = activate::<IAudioVolumeLevel>(part) {
        let (mut min, mut max, mut step) = (0f32, 0f32, 0f32);
        let _ = level.GetLevelRange(0, &mut min, &mut max, &mut step);
        return Some(HardwareVolume { level, mute: mute_near(part), min_db: min, max_db: max });
    }
    // Salida: el volumen esta hacia atras del conector del adaptador; captura: hacia adelante.
    for incoming in [true, false] {
        let list = if incoming { part.EnumPartsIncoming() } else { part.EnumPartsOutgoing() };
        let Ok(list) = list else { continue };
        for i in 0..list.GetCount().unwrap_or(0) {
            if let Ok(next) = list.GetPart(i) {
                if let Some(v) = walk(&next, seen, depth + 1) {
                    return Some(v);
                }
            }
        }
    }
    None
}

/// El mute va en una subunidad vecina del volumen.
unsafe fn mute_near(part: &IPart) -> Option<IAudioMute> {
    if let Some(m) = activate::<IAudioMute>(part) {
        return Some(m);
    }
    for out in [true, false] {
        let list = if out { part.EnumPartsOutgoing() } else { part.EnumPartsIncoming() };
        let Ok(list) = list else { continue };
        for i in 0..list.GetCount().unwrap_or(0) {
            if let Ok(next) = list.GetPart(i) {
                if let Some(m) = activate::<IAudioMute>(&next) {
                    return Some(m);
                }
            }
        }
    }
    None
}

// ---------- Servicio ----------

pub struct HeadsetService {
    shared: SharedRef,
    io: Mutex<()>,
    searched: AtomicBool,
    available: AtomicBool,
    last_error: Mutex<Option<String>>,
}

pub type HeadsetRef = Arc<HeadsetService>;

impl HeadsetService {
    pub fn new(shared: SharedRef) -> HeadsetRef {
        Arc::new(HeadsetService {
            shared,
            io: Mutex::new(()),
            searched: AtomicBool::new(false),
            available: AtomicBool::new(false),
            last_error: Mutex::new(None),
        })
    }

    pub fn available(&self) -> bool {
        self.available.load(Ordering::Relaxed)
    }

    pub fn last_error(&self) -> Option<String> {
        self.last_error.lock().unwrap().clone()
    }

    pub fn status(&self) -> String {
        if !self.searched.load(Ordering::Relaxed) {
            "Buscando…".into()
        } else if self.available() {
            if self.shared.settings().headset.equalizer { "Ecualizador activo".into() } else { "Conectado".into() }
        } else {
            "Desconectado".into()
        }
    }

    /// Busca el audifono y le pone el ecualizador guardado (la primera vez, adopta el de G HUB).
    pub fn connect_and_apply(self: &Arc<Self>) {
        let me = self.clone();
        crate::util::spawn("audifono", move || {
            let was = me.available();
            me.apply_now(true);
            if was != me.available() && me.searched.load(Ordering::Relaxed) {
                crate::log::device(format!("Audífono G432: {}", if me.available() { "conectado" } else { "desconectado" }));
            }
        });
    }

    pub fn apply(self: &Arc<Self>) {
        let me = self.clone();
        crate::util::spawn("audifono", move || {
            me.apply_now(false);
        });
    }

    /// Aplica y devuelve el error (para pruebas y perfiles).
    pub fn apply_now(&self, adopt: bool) -> Option<String> {
        let _io = self.io.lock().unwrap();
        let was = self.available();
        let h = G432::open();
        self.available.store(h.is_some(), Ordering::Relaxed);
        let result = match &h {
            None => Some("No se encontró el G432.".to_string()),
            Some(h) => {
                let r = (|| -> Result<(), NoAnswer> {
                    if adopt {
                        let need = self.shared.settings().headset.bands.as_ref().map(|b| b.len() != BANDS).unwrap_or(true);
                        if need {
                            let saved = h.saved_bands()?;
                            let from_ghub = saved.len() == BANDS;
                            let mut s = self.shared.settings();
                            s.headset.bands = Some(if from_ghub { saved } else { default_bands(None) });
                            s.headset.preset = if from_ghub { "ghub".into() } else { "plano".into() };
                            drop(s);
                            self.shared.save_soon();
                            crate::log::device(format!(
                                "Audífono: ecualizador de partida {}",
                                if from_ghub { "el que dejó G HUB" } else { "plano" }
                            ));
                        }
                    }
                    let (bands, on) = {
                        let s = self.shared.settings();
                        (s.headset.bands.clone().unwrap_or_else(|| default_bands(None)), s.headset.equalizer)
                    };
                    h.set_equalizer(&bands, on)
                })();
                r.err().map(|_| {
                    crate::log::device("Audífono: no respondió");
                    "El audífono no respondió. Si G HUB está abierto, ciérralo.".to_string()
                })
            }
        };
        self.searched.store(true, Ordering::Relaxed);
        *self.last_error.lock().unwrap() = result.clone();
        if was != self.available() || result.is_some() {
            self.shared.notify.changed();
        }
        result
    }

    pub fn microphone() -> Option<HardwareVolume> {
        find_volume("G432", true)
    }

    pub fn output() -> Option<HardwareVolume> {
        find_volume("G432", false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_band_is_unity() {
        let c = coefficients(&EqBand { frequency: 1000, q: 1.0, gain: 0.0 });
        // b0 = 0x4000 con s = 1 (escala 2^14).
        assert_eq!(i16::from_le_bytes([c[0], c[1]]), 0x4000);
        assert_eq!(c[10], 3);
    }

    #[test]
    fn response_peaks_at_center() {
        let b = [EqBand { frequency: 1000, q: 1.0, gain: 6.0 }];
        assert!((response_db(&b, 1000.0) - 6.0).abs() < 0.1);
        assert!(response_db(&b, 50.0).abs() < 0.5);
    }
}
