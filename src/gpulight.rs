//! Luz de las graficas Gigabyte con el controlador RGB Fusion nuevo (RX 9060 XT). Va por I2C
//! de la API del driver de AMD (ADL), linea 1, direccion 0x75, paquetes de 64 bytes. Sacado
//! de ucVga.dll de Gigabyte Control Center (GvLedApiEx / I2CApiEx). Ver PROTOCOLO.md.
//! No queda nada cargado entre usos: cada sesion carga atiadlxx.dll y la libera.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::core::{PCSTR, PCWSTR};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Foundation::FreeLibrary;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

use crate::core::{LightSync, SharedRef, SyncPoint};
use crate::settings::GpuEffect;
use crate::util::{sleep_ms, wide, Rgb};

const LINE: i32 = 1;
const ADDRESS: i32 = 0x75 << 1;
const READ: i32 = 1;
const WRITE: i32 = 2;
const WRITE_SPEED: i32 = 50;
const READ_SPEED: i32 = 100;
const CMD_MODEL: u8 = 0x11;
const CMD_SET: u8 = 0x12;
const CMD_SAVE: u8 = 0x13;
/// Tras una lectura que falla, el controlador rechaza las escrituras durante ~0,6 s.
const BUSY_AFTER_FAIL_MS: u64 = 700;

#[repr(C)]
struct AdlI2c {
    size: i32,
    line: i32,
    address: i32,
    offset: i32,
    action: i32,
    speed: i32,
    data_size: i32,
    data: *mut u8,
}

#[repr(C)]
struct AdapterInfo {
    size: i32,
    index: i32,
    udid: [u8; 256],
    bus: i32,
    device: i32,
    function: i32,
    vendor: i32,
    name: [u8; 256],
    display: [u8; 256],
    present: i32,
    exist: i32,
    driver_path: [u8; 256],
    driver_path_ext: [u8; 256],
    pnp: [u8; 256],
    os_display_index: i32,
}

type Malloc = unsafe extern "system" fn(i32) -> *mut c_void;
type CreateFn = unsafe extern "system" fn(Malloc, i32, *mut *mut c_void) -> i32;
type DestroyFn = unsafe extern "system" fn(*mut c_void) -> i32;
type I2cFn = unsafe extern "system" fn(*mut c_void, i32, *mut AdlI2c) -> i32;
type CountFn = unsafe extern "system" fn(*mut c_void, *mut i32) -> i32;
type InfoFn = unsafe extern "system" fn(*mut c_void, *mut AdapterInfo, i32) -> i32;
type ActiveFn = unsafe extern "system" fn(*mut c_void, i32, *mut i32) -> i32;

unsafe extern "system" fn adl_alloc(size: i32) -> *mut c_void {
    windows::Win32::System::Com::CoTaskMemAlloc(size.max(0) as usize)
}

/// Una sesion de ADL (atiadlxx.dll cargada y un contexto).
pub struct Adl {
    lib: HMODULE,
    ctx: *mut c_void,
    destroy: DestroyFn,
}

impl Adl {
    pub fn open() -> Option<Adl> {
        unsafe {
            let w = wide("atiadlxx.dll");
            let lib = LoadLibraryW(PCWSTR(w.as_ptr())).ok()?;
            let create = GetProcAddress(lib, PCSTR(b"ADL2_Main_Control_Create\0".as_ptr()));
            let destroy = GetProcAddress(lib, PCSTR(b"ADL2_Main_Control_Destroy\0".as_ptr()));
            let (Some(c), Some(d)) = (create, destroy) else {
                let _ = FreeLibrary(lib);
                return None;
            };
            let create: CreateFn = std::mem::transmute(c);
            let mut ctx = std::ptr::null_mut();
            if create(adl_alloc, 1, &mut ctx) != 0 {
                let _ = FreeLibrary(lib);
                return None;
            }
            Some(Adl { lib, ctx, destroy: std::mem::transmute(d) })
        }
    }

    pub fn proc<T>(&self, name: &str) -> Option<T> {
        let n = std::ffi::CString::new(name).ok()?;
        unsafe { GetProcAddress(self.lib, PCSTR(n.as_ptr() as *const u8)).map(|p| std::mem::transmute_copy(&p)) }
    }

    pub fn ctx(&self) -> *mut c_void {
        self.ctx
    }
}

impl Drop for Adl {
    fn drop(&mut self) {
        unsafe {
            (self.destroy)(self.ctx);
            let _ = FreeLibrary(self.lib);
        }
    }
}

/// Adaptadores AMD de Gigabyte (activos primero) y el SSID que tiene que contestar el modelo.
fn candidates() -> Vec<(i32, i32)> {
    let Some(adl) = Adl::open() else { return vec![] };
    let (Some(count), Some(info), Some(active)) = (
        adl.proc::<CountFn>("ADL2_Adapter_NumberOfAdapters_Get"),
        adl.proc::<InfoFn>("ADL2_Adapter_AdapterInfo_Get"),
        adl.proc::<ActiveFn>("ADL2_Adapter_Active_Get"),
    ) else {
        return vec![];
    };
    let mut n = 0;
    unsafe {
        if count(adl.ctx(), &mut n) != 0 || n <= 0 {
            return vec![];
        }
        let size = std::mem::size_of::<AdapterInfo>();
        let mut buf: Vec<AdapterInfo> = Vec::with_capacity(n as usize);
        std::ptr::write_bytes(buf.as_mut_ptr(), 0, n as usize);
        buf.set_len(n as usize);
        if info(adl.ctx(), buf.as_mut_ptr(), (size * n as usize) as i32) != 0 {
            return (0..n).map(|i| (i, 0)).collect();
        }
        let mut out: Vec<(i32, i32, bool)> = Vec::new();
        for a in &buf {
            let udid = String::from_utf8_lossy(&a.udid).to_uppercase();
            // "PCI_VEN_1002&DEV_7590&SUBSYS_24291458&...": SSID 2429, fabricante 1458 (Gigabyte).
            let Some(pos) = udid.find("SUBSYS_") else { continue };
            let sub = &udid[pos + 7..];
            if sub.len() < 8 || &sub[4..8] != "1458" {
                continue;
            }
            let Ok(ssid) = i32::from_str_radix(&sub[0..4], 16) else { continue };
            let mut on = 0;
            let is_active = active(adl.ctx(), a.index, &mut on) == 0 && on != 0;
            out.push((a.index, ssid, is_active));
        }
        out.sort_by_key(|(i, _, act)| (!*act, *i));
        out.dedup_by_key(|(i, _, _)| *i);
        out.into_iter().map(|(i, s, _)| (i, s)).collect()
    }
}

/// El controlador de luz de la grafica en un adaptador conocido.
pub struct Fusion {
    adl: Adl,
    i2c: I2cFn,
    pub adapter: i32,
    pub last_error: i32,
}

impl Fusion {
    fn session(adapter: i32) -> Option<Fusion> {
        let adl = Adl::open()?;
        let i2c = adl.proc::<I2cFn>("ADL2_Display_WriteAndReadI2C")?;
        Some(Fusion { adl, i2c, adapter, last_error: 0 })
    }

    /// Busca la grafica: un adaptador por sesion, solo los de Gigabyte, y el modelo tiene que
    /// ser el SSID de la tarjeta.
    pub fn find() -> Option<i32> {
        for (index, ssid) in candidates() {
            let model = {
                let mut probe = Fusion::session(index)?;
                probe.query(CMD_MODEL)
            };
            if let Some(m) = model {
                let got = (m[2] as i32) << 8 | m[3] as i32;
                if (m[2] | m[3]) != 0 && (ssid == 0 || got == ssid) {
                    crate::log::device(format!(
                        "Gráfica: controlador de luz en el adaptador {index} (modelo {:02X}{:02X})",
                        m[2], m[3]
                    ));
                    return Some(index);
                }
            }
            sleep_ms(BUSY_AFTER_FAIL_MS);
        }
        None
    }

    fn transfer(&mut self, action: i32, speed: i32, data: &mut [u8]) -> i32 {
        let mut r = AdlI2c {
            size: std::mem::size_of::<AdlI2c>() as i32,
            line: LINE,
            address: ADDRESS,
            offset: 0,
            action,
            speed,
            data_size: data.len() as i32,
            data: data.as_mut_ptr(),
        };
        unsafe { (self.i2c)(self.adl.ctx(), self.adapter, &mut r) }
    }

    fn packet(cmd: u8) -> [u8; 64] {
        let mut p = [0u8; 64];
        p[0] = cmd;
        p[1] = 1;
        p
    }

    fn query(&mut self, cmd: u8) -> Option<[u8; 4]> {
        let mut p = Self::packet(cmd);
        if self.transfer(WRITE, WRITE_SPEED, &mut p) != 0 {
            return None;
        }
        sleep_ms(50);
        let mut answer = [0u8; 4];
        let ok = self.transfer(READ, READ_SPEED, &mut answer) == 0;
        sleep_ms(200);
        ok.then_some(answer)
    }

    fn write(&mut self, packet: &mut [u8; 64]) -> bool {
        for i in 0..4 {
            let r = self.transfer(WRITE, WRITE_SPEED, packet);
            if r == 0 {
                sleep_ms(120);
                return true;
            }
            self.last_error = r;
            sleep_ms(if i == 0 { 30 } else { BUSY_AFTER_FAIL_MS });
        }
        false
    }

    /// Cambia el efecto al instante (no se guarda). Brillo 0-100 y velocidad 1-5; el
    /// firmware usa 0-10. Como GvLedApiEx.LedSet: solo 0x12.
    pub fn apply(&mut self, effect: GpuEffect, color: Rgb, brightness: i32, speed: i32, start: &mut SyncPoint) -> bool {
        let c = if effect == GpuEffect::Off { Rgb::default() } else { color.to_led() };
        let mut p = Self::packet(CMD_SET);
        p[2] = firmware_effect(effect);
        p[3] = (speed.clamp(1, 5) * 2) as u8;
        p[4] = ((brightness as f64 / 10.0).round() as i32).clamp(0, 10) as u8;
        p[5] = c.r;
        p[6] = c.g;
        p[7] = c.b;
        start.start();
        self.write(&mut p)
    }

    /// Guarda el efecto actual en la memoria de la grafica (sigue sin Control).
    pub fn save(&mut self) -> bool {
        let mut p = Self::packet(CMD_SAVE);
        self.write(&mut p)
    }
}

/// Ids del firmware (GvLedApiEx.MatchExEffectId): destello y ciclo no son los de la interfaz.
fn firmware_effect(e: GpuEffect) -> u8 {
    match e {
        GpuEffect::Static => 1,
        GpuEffect::Pulse => 2,
        GpuEffect::Flash => 5,
        GpuEffect::DoubleFlash => 3,
        GpuEffect::Cycle => 7,
        GpuEffect::Off => 0,
    }
}

/// Servicio de la luz de la grafica: busca con reintentos y guarda en la tarjeta 3 s
/// despues del ultimo cambio.
pub struct GpuLightService {
    shared: SharedRef,
    io: Mutex<()>,
    adapter: Mutex<Option<i32>>,
    searched: AtomicBool,
    searching: AtomicBool,
    failures: AtomicU32,
    save_at: Mutex<Option<Instant>>,
}

pub type GpuLightRef = Arc<GpuLightService>;

impl GpuLightService {
    pub fn new(shared: SharedRef) -> GpuLightRef {
        let s = Arc::new(GpuLightService {
            shared,
            io: Mutex::new(()),
            adapter: Mutex::new(None),
            searched: AtomicBool::new(false),
            searching: AtomicBool::new(false),
            failures: AtomicU32::new(0),
            save_at: Mutex::new(None),
        });
        let w = Arc::downgrade(&s);
        crate::util::spawn("grafica-guardar", move || loop {
            std::thread::sleep(Duration::from_millis(500));
            let Some(me) = w.upgrade() else { return };
            let due = {
                let mut t = me.save_at.lock().unwrap();
                match *t {
                    Some(at) if Instant::now() >= at => {
                        *t = None;
                        true
                    }
                    _ => false,
                }
            };
            if due {
                me.use_gpu(|g| g.save());
            }
        });
        s
    }

    pub fn available(&self) -> bool {
        self.adapter.lock().unwrap().is_some()
    }

    pub fn status(&self) -> String {
        if !self.searched.load(Ordering::Relaxed) || self.searching.load(Ordering::Relaxed) && !self.available() {
            "Buscando…".into()
        } else if self.available() {
            "RGB Fusion · lista".into()
        } else {
            "No se encontró una gráfica Gigabyte compatible".into()
        }
    }

    /// Al arrancar: busca (con reintentos) y aplica el perfil sin guardarlo.
    pub fn connect_and_apply(self: &Arc<Self>) {
        let me = self.clone();
        crate::util::spawn("grafica-luz-buscar", move || {
            me.searching.store(true, Ordering::Relaxed);
            me.run(true, None);
            for wait in [1u64, 3, 5, 10, 20, 30] {
                if me.available() {
                    break;
                }
                std::thread::sleep(Duration::from_secs(wait));
                me.searched.store(false, Ordering::Relaxed);
                me.run(true, None);
            }
            me.searching.store(false, Ordering::Relaxed);
            crate::log::device(format!("Gráfica: {}", me.status()));
            me.shared.notify.changed();
        });
    }

    pub fn recheck(self: &Arc<Self>) {
        *self.adapter.lock().unwrap() = None;
        self.searched.store(false, Ordering::Relaxed);
        self.shared.notify.changed();
        self.connect_and_apply();
    }

    pub fn apply(self: &Arc<Self>, sync: Option<Arc<LightSync>>) {
        let me = self.clone();
        crate::util::spawn("grafica-luz", move || {
            me.run(false, sync);
            if me.available() {
                *me.save_at.lock().unwrap() = Some(Instant::now() + Duration::from_secs(3));
            }
        });
    }

    pub fn apply_blocking(self: &Arc<Self>) -> bool {
        self.run(false, None)
    }

    /// Al cerrar: si quedo un guardado pendiente, se hace ya.
    pub fn flush(&self) {
        if self.save_at.lock().unwrap().take().is_some() {
            self.use_gpu(|g| g.save());
        }
    }

    fn run(self: &Arc<Self>, connect: bool, sync: Option<Arc<LightSync>>) -> bool {
        let mut start = SyncPoint::new(sync);
        if !self.searched.load(Ordering::Relaxed) {
            {
                let _io = self.io.lock().unwrap();
                *self.adapter.lock().unwrap() = Fusion::find();
                self.searched.store(true, Ordering::Relaxed);
            }
            self.shared.notify.changed();
            let _ = connect;
        }
        let g = self.shared.settings().gpu.clone();
        let together = self.shared.settings().lighting_together;
        let speed = if together { 1 } else { g.speed };
        self.use_gpu(|f| f.apply(g.effect, g.color, g.brightness, speed, &mut start))
    }

    fn use_gpu(&self, action: impl FnOnce(&mut Fusion) -> bool) -> bool {
        let Some(adapter) = *self.adapter.lock().unwrap() else { return false };
        let _io = self.io.lock().unwrap();
        let mut gpu = Fusion::session(adapter);
        let ok = gpu.as_mut().map(|g| action(g)).unwrap_or(false);
        if ok {
            self.failures.store(0, Ordering::Relaxed);
        } else {
            crate::log::device(format!(
                "Gráfica: el controlador de luz no aceptó el comando (adaptador {adapter}, ADL {})",
                gpu.as_ref().map(|g| g.last_error).unwrap_or(0)
            ));
            // Tras reiniciar puede responder otro adaptador: con dos fallos se vuelve a buscar.
            if self.failures.fetch_add(1, Ordering::Relaxed) + 1 >= 2 {
                self.failures.store(0, Ordering::Relaxed);
                self.searched.store(false, Ordering::Relaxed);
            }
        }
        ok
    }
}
