//! Graficas AMD por ADLX (amdadlx64.dll, viene con el driver), lo mismo que usa Adrenalin:
//! ventiladores, perfiles, overclock automatico, ajuste manual (frecuencia, voltaje, VRAM,
//! potencia) y metricas. ADLX es C++ con tablas virtuales; se llaman por indice, sacado de los
//! encabezados del SDK (GPUOpen-LibrariesAndSDKs/ADLX, SDK/Include). No necesita administrador.

use std::ffi::c_void;
use std::sync::atomic::{AtomicI32, Ordering};

use windows::core::{PCSTR, PCWSTR};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Foundation::FreeLibrary;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

use crate::settings::{FanPoint, GpuManual, GpuTuning};
use crate::util::wide;

type Obj = *mut c_void;

pub const OK: i32 = 0;
pub const NOT_SUPPORTED: i32 = 12;
pub const TIMEOUT: i32 = 16;
pub const RESET_NEEDED: i32 = 18;
/// Version del SDK si el driver no informa la suya (2.0.0.125).
const SDK_VERSION: u64 = 0x0002_0000_0000_007D;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IntRange {
    pub min: i32,
    pub max: i32,
    pub step: i32,
}

/// Puntero a la funcion `index` de la tabla virtual de `obj`.
unsafe fn vt<T>(obj: Obj, index: usize) -> T {
    let table = *(obj as *const *const *const c_void);
    let f = *table.add(index);
    std::mem::transmute_copy(&f)
}

unsafe fn release(obj: Obj) {
    if !obj.is_null() {
        let f: unsafe extern "system" fn(Obj) -> i32 = vt(obj, 1);
        f(obj);
    }
}

unsafe fn query(obj: Obj, iid: &str) -> Obj {
    if obj.is_null() {
        return std::ptr::null_mut();
    }
    let id = wide(iid);
    let mut out: Obj = std::ptr::null_mut();
    let f: unsafe extern "system" fn(Obj, *const u16, *mut Obj) -> i32 = vt(obj, 2);
    f(obj, id.as_ptr(), &mut out);
    out
}

unsafe fn get_obj(obj: Obj, index: usize) -> Obj {
    let mut out: Obj = std::ptr::null_mut();
    if obj.is_null() {
        return out;
    }
    let f: unsafe extern "system" fn(Obj, *mut Obj) -> i32 = vt(obj, index);
    f(obj, &mut out);
    out
}

unsafe fn get_obj_for(obj: Obj, index: usize, gpu: Obj) -> Obj {
    let mut out: Obj = std::ptr::null_mut();
    if obj.is_null() {
        return out;
    }
    let f: unsafe extern "system" fn(Obj, Obj, *mut Obj) -> i32 = vt(obj, index);
    f(obj, gpu, &mut out);
    out
}

unsafe fn flag(obj: Obj, index: usize) -> bool {
    if obj.is_null() {
        return false;
    }
    let mut v: u8 = 0;
    let f: unsafe extern "system" fn(Obj, *mut u8) -> i32 = vt(obj, index);
    f(obj, &mut v) == OK && v != 0
}

unsafe fn flag_for(obj: Obj, index: usize, gpu: Obj) -> bool {
    if obj.is_null() {
        return false;
    }
    let mut v: u8 = 0;
    let f: unsafe extern "system" fn(Obj, Obj, *mut u8) -> i32 = vt(obj, index);
    f(obj, gpu, &mut v) == OK && v != 0
}

unsafe fn get_i32(obj: Obj, index: usize) -> Option<i32> {
    if obj.is_null() {
        return None;
    }
    let mut v = 0i32;
    let f: unsafe extern "system" fn(Obj, *mut i32) -> i32 = vt(obj, index);
    (f(obj, &mut v) == OK).then_some(v)
}

unsafe fn get_f64(obj: Obj, index: usize) -> Option<f64> {
    if obj.is_null() {
        return None;
    }
    let mut v = 0f64;
    let f: unsafe extern "system" fn(Obj, *mut f64) -> i32 = vt(obj, index);
    (f(obj, &mut v) == OK).then_some(v)
}

unsafe fn set_i32(obj: Obj, index: usize, v: i32) -> i32 {
    if obj.is_null() {
        return NOT_SUPPORTED;
    }
    let f: unsafe extern "system" fn(Obj, i32) -> i32 = vt(obj, index);
    f(obj, v)
}

unsafe fn range(obj: Obj, index: usize) -> Option<IntRange> {
    if obj.is_null() {
        return None;
    }
    let mut r = IntRange::default();
    let f: unsafe extern "system" fn(Obj, *mut IntRange) -> i32 = vt(obj, index);
    (f(obj, &mut r) == OK).then_some(r)
}

#[derive(Clone, Copy, Debug, Default)]
pub struct FanReadings {
    pub temperature: f64,
    pub hotspot: f64,
    pub rpm: i32,
}

#[derive(Clone, Debug, Default)]
pub struct FanCurve {
    pub current: Vec<FanPoint>,
    pub default: Vec<FanPoint>,
    pub speed: IntRange,
    pub temp: IntRange,
    pub zero_rpm_supported: bool,
    pub zero_rpm: bool,
    pub default_zero_rpm: bool,
}

#[derive(Clone, Debug, Default)]
pub struct TuningInfo {
    pub quiet: bool,
    pub balanced: bool,
    pub rage: bool,
    pub auto_overclock: bool,
    pub auto_undervolt: bool,
    pub current: GpuTuning,
    pub at_factory: bool,
}

/// Un control del ajuste manual: rango, valor actual y de fabrica.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Knob {
    pub range: IntRange,
    pub value: i32,
    pub default: Option<i32>,
}

#[derive(Clone, Debug, Default)]
pub struct ManualInfo {
    pub min_frequency: Option<Knob>,
    pub max_frequency: Option<Knob>,
    pub voltage: Option<Knob>,
    pub vram_max: Option<Knob>,
    /// Tiempos de memoria: los que admite y el actual (0 por defecto, 1 rapido, 2 rapido nivel 2...).
    pub memory_timings: Vec<i32>,
    pub memory_timing: Option<i32>,
    pub power_limit: Option<Knob>,
    pub tdc_limit: Option<Knob>,
}

impl ManualInfo {
    /// Los valores actuales, en el formato de los ajustes.
    pub fn values(&self) -> GpuManual {
        GpuManual {
            min_frequency: self.min_frequency.map(|k| k.value),
            max_frequency: self.max_frequency.map(|k| k.value),
            voltage: self.voltage.map(|k| k.value),
            vram_max: self.vram_max.map(|k| k.value),
            memory_timing: self.memory_timing,
            power_limit: self.power_limit.map(|k| k.value),
            tdc_limit: self.tdc_limit.map(|k| k.value),
        }
    }

    /// Todo en el valor de fabrica.
    pub fn is_default(&self) -> bool {
        let d = |k: &Option<Knob>| k.map(|k| k.default.map(|d| d == k.value).unwrap_or(true)).unwrap_or(true);
        d(&self.min_frequency)
            && d(&self.max_frequency)
            && d(&self.voltage)
            && d(&self.vram_max)
            && d(&self.power_limit)
            && d(&self.tdc_limit)
            && self.memory_timing.unwrap_or(0) == 0
    }
}

#[derive(Clone, Debug, Default)]
pub struct GpuMetrics {
    pub usage: Option<f64>,
    pub clock: Option<i32>,
    pub vram_clock: Option<i32>,
    pub vram_mb: Option<i32>,
    pub power: Option<f64>,
    pub board_power: Option<f64>,
    pub voltage: Option<i32>,
    pub temperature: Option<f64>,
    pub hotspot: Option<f64>,
    pub fan_rpm: Option<i32>,
    pub fps: Option<i32>,
    pub cpu_usage: Option<f64>,
    pub system_ram_mb: Option<i32>,
}

/// Una sesion de ADLX con la grafica elegida y sus servicios.
pub struct AmdGpu {
    lib: HMODULE,
    gpu: Obj,
    fan: Obj,
    fan1: Obj,
    perf: Obj,
    tuning: Obj,
    auto: Obj,
    preset: Obj,
    gfx: Obj,
    gfx_has_defaults: bool,
    vram: Obj,
    vram_has_default: bool,
    power: Obj,
    power_has_defaults: bool,
    pub name: String,
    pub vram_total_mb: Option<i32>,
}

unsafe impl Send for AmdGpu {}

impl AmdGpu {
    /// None si no hay driver de AMD o ninguna grafica admite control manual del ventilador.
    pub fn open() -> Option<AmdGpu> {
        unsafe {
            let w = wide("amdadlx64.dll");
            let lib = LoadLibraryW(PCWSTR(w.as_ptr())).ok()?;
            let result = Self::open_in(lib);
            if result.is_none() {
                terminate(lib);
                let _ = FreeLibrary(lib);
            }
            result
        }
    }

    unsafe fn open_in(lib: HMODULE) -> Option<AmdGpu> {
        let q = GetProcAddress(lib, PCSTR(b"ADLXQueryFullVersion\0".as_ptr()))?;
        let i = GetProcAddress(lib, PCSTR(b"ADLXInitialize\0".as_ptr()))?;
        let query_version: unsafe extern "system" fn(*mut u64) -> i32 = std::mem::transmute(q);
        let init: unsafe extern "system" fn(u64, *mut Obj) -> i32 = std::mem::transmute(i);
        let mut version = 0u64;
        if query_version(&mut version) != OK {
            version = SDK_VERSION;
        }
        let mut sys: Obj = std::ptr::null_mut();
        if init(version, &mut sys) != OK || sys.is_null() {
            return None;
        }
        // IADLXSystem: 1 GetGPUs, 8 GetGPUTuningServices, 9 GetPerformanceMonitoringServices.
        let gpus = get_obj(sys, 1);
        let tuning = get_obj(sys, 8);
        let perf = get_obj(sys, 9);
        if gpus.is_null() || tuning.is_null() {
            release(gpus);
            release(tuning);
            release(perf);
            return None;
        }
        let size: unsafe extern "system" fn(Obj) -> u32 = vt(gpus, 3);
        let at: unsafe extern "system" fn(Obj, u32, *mut Obj) -> i32 = vt(gpus, 11);
        let mut found: Option<AmdGpu> = None;
        for idx in 0..size(gpus) {
            let mut gpu: Obj = std::ptr::null_mut();
            if at(gpus, idx, &mut gpu) != OK || gpu.is_null() {
                continue;
            }
            // 10 IsSupportedManualFanTuning, 16 GetManualFanTuning (devuelve la base).
            let item = if flag_for(tuning, 10, gpu) { get_obj_for(tuning, 16, gpu) } else { std::ptr::null_mut() };
            if item.is_null() {
                release(gpu);
                continue;
            }
            let fan = query(item, "IADLXManualFanTuning");
            let fan1 = query(item, "IADLXManualFanTuning1");
            release(item);
            if fan.is_null() {
                release(fan1);
                release(gpu);
                continue;
            }
            // IADLXGPU: 7 Name, 11 TotalVRAM.
            let mut name_ptr: *const u8 = std::ptr::null();
            let name_fn: unsafe extern "system" fn(Obj, *mut *const u8) -> i32 = vt(gpu, 7);
            name_fn(gpu, &mut name_ptr);
            let name = if name_ptr.is_null() {
                "Gráfica AMD".to_string()
            } else {
                std::ffi::CStr::from_ptr(name_ptr as *const i8).to_string_lossy().into_owned()
            };
            let vram_total_mb = {
                let mut v = 0u32;
                let f: unsafe extern "system" fn(Obj, *mut u32) -> i32 = vt(gpu, 11);
                (f(gpu, &mut v) == OK).then_some(v as i32)
            };
            let tuning_item = |index: usize, iids: &[&str]| -> (Obj, usize) {
                let base = get_obj_for(tuning, index, gpu);
                if base.is_null() {
                    return (std::ptr::null_mut(), 0);
                }
                for (n, iid) in iids.iter().enumerate() {
                    let r = query(base, iid);
                    if !r.is_null() {
                        release(base);
                        return (r, n);
                    }
                }
                release(base);
                (std::ptr::null_mut(), 0)
            };
            // 12 GetAutoTuning, 13 GetPresetTuning, 14 ManualGFX, 15 ManualVRAM, 17 ManualPower.
            let (auto, _) = if flag_for(tuning, 6, gpu) { tuning_item(12, &["IADLXGPUAutoTuning"]) } else { (std::ptr::null_mut(), 0) };
            let (preset, _) =
                if flag_for(tuning, 7, gpu) { tuning_item(13, &["IADLXGPUPresetTuning"]) } else { (std::ptr::null_mut(), 0) };
            let (gfx, gfx_v) = if flag_for(tuning, 8, gpu) {
                tuning_item(14, &["IADLXManualGraphicsTuning2_1", "IADLXManualGraphicsTuning2"])
            } else {
                (std::ptr::null_mut(), 0)
            };
            let (vram, vram_v) = if flag_for(tuning, 9, gpu) {
                tuning_item(15, &["IADLXManualVRAMTuning2_1", "IADLXManualVRAMTuning2"])
            } else {
                (std::ptr::null_mut(), 0)
            };
            let (power, power_v) = if flag_for(tuning, 11, gpu) {
                tuning_item(17, &["IADLXManualPowerTuning1", "IADLXManualPowerTuning"])
            } else {
                (std::ptr::null_mut(), 0)
            };
            found = Some(AmdGpu {
                lib,
                gpu,
                fan,
                fan1,
                perf,
                tuning,
                auto,
                preset,
                gfx,
                gfx_has_defaults: gfx_v == 0 && !gfx.is_null(),
                vram,
                vram_has_default: vram_v == 0 && !vram.is_null(),
                power,
                power_has_defaults: power_v == 0 && !power.is_null(),
                name,
                vram_total_mb,
            });
            break;
        }
        release(gpus);
        if found.is_none() {
            release(tuning);
            release(perf);
        }
        found
    }

    // ---------- Ventiladores ----------

    pub fn read_curve(&self) -> FanCurve {
        unsafe {
            let mut speed = IntRange::default();
            let mut temp = IntRange::default();
            let ranges: unsafe extern "system" fn(Obj, *mut IntRange, *mut IntRange) -> i32 = vt(self.fan, 3);
            ranges(self.fan, &mut speed, &mut temp);
            let current = points(get_obj(self.fan, 4));
            let mut default = current.clone();
            let zero_supported = flag(self.fan, 8);
            let zero = zero_supported && flag(self.fan, 9);
            let mut default_zero = true;
            if !self.fan1.is_null() {
                let d = get_obj(self.fan1, 23);
                if !d.is_null() {
                    default = points(d);
                }
                let mut v = 1u8;
                let f: unsafe extern "system" fn(Obj, *mut u8) -> i32 = vt(self.fan1, 27);
                if f(self.fan1, &mut v) == OK {
                    default_zero = v != 0;
                }
            }
            FanCurve { current, default, speed, temp, zero_rpm_supported: zero_supported, zero_rpm: zero, default_zero_rpm: default_zero }
        }
    }

    /// Escribe la curva y el cero RPM. None si salio bien, o el motivo.
    pub fn set_curve(&self, pts: &[FanPoint], zero_rpm: bool) -> Option<String> {
        unsafe {
            let list = get_obj(self.fan, 5);
            if list.is_null() {
                return Some("El driver no entregó la curva para editar.".into());
            }
            let result = (|| {
                let size: unsafe extern "system" fn(Obj) -> u32 = vt(list, 3);
                let n = size(list) as usize;
                if n != pts.len() {
                    return Some(format!("El driver espera {n} puntos."));
                }
                let at: unsafe extern "system" fn(Obj, u32, *mut Obj) -> i32 = vt(list, 11);
                for (i, p) in pts.iter().enumerate() {
                    let mut st: Obj = std::ptr::null_mut();
                    at(list, i as u32, &mut st);
                    if st.is_null() {
                        return Some("El driver no entregó la curva para editar.".into());
                    }
                    set_i32(st, 4, p.speed);
                    set_i32(st, 6, p.temperature);
                    release(st);
                }
                let mut bad = -1i32;
                let valid: unsafe extern "system" fn(Obj, Obj, *mut i32) -> i32 = vt(self.fan, 6);
                if valid(self.fan, list, &mut bad) != OK {
                    return Some(if bad >= 0 {
                        format!("El driver rechazó el punto {}.", bad + 1)
                    } else {
                        "El driver rechazó la curva.".into()
                    });
                }
                let set: unsafe extern "system" fn(Obj, Obj) -> i32 = vt(self.fan, 7);
                if set(self.fan, list) != OK {
                    return Some("El driver no aceptó la curva.".into());
                }
                None
            })();
            release(list);
            if result.is_some() {
                return result;
            }
            if flag(self.fan, 8) {
                let f: unsafe extern "system" fn(Obj, u8) -> i32 = vt(self.fan, 10);
                f(self.fan, zero_rpm as u8);
            }
            None
        }
    }

    pub fn read_fans(&self) -> FanReadings {
        let m = self.read_metrics();
        FanReadings { temperature: m.temperature.unwrap_or(0.0), hotspot: m.hotspot.unwrap_or(0.0), rpm: m.fan_rpm.unwrap_or(0) }
    }

    // ---------- Perfiles y overclock automatico ----------

    fn preset_index(t: GpuTuning) -> usize {
        match t {
            GpuTuning::Quiet => 4,
            GpuTuning::Balanced => 5,
            _ => 7, // Rage
        }
    }

    pub fn read_tuning(&self) -> TuningInfo {
        unsafe {
            // IADLXGPUPresetTuning: 3-7 IsSupported, 8-12 IsCurrent (PowerSaver, Quiet, Balanced, Turbo, Rage).
            // IADLXGPUAutoTuning: 3 IsSupportedUndervolt, 4 IsSupportedOverclockGPU, 6/7 IsCurrent.
            let current = if flag(self.auto, 7) {
                GpuTuning::AutoOverclock
            } else if flag(self.auto, 6) {
                GpuTuning::AutoUndervolt
            } else if flag(self.preset, 7 + 5) {
                GpuTuning::Rage
            } else if flag(self.preset, 4 + 5) {
                GpuTuning::Quiet
            } else if flag(self.preset, 5 + 5) {
                GpuTuning::Balanced
            } else {
                GpuTuning::Unknown
            };
            let mut at_factory = 0u8;
            let f: unsafe extern "system" fn(Obj, Obj, *mut u8) -> i32 = vt(self.tuning, 4);
            f(self.tuning, self.gpu, &mut at_factory);
            TuningInfo {
                quiet: flag(self.preset, 4),
                balanced: flag(self.preset, 5),
                rage: flag(self.preset, 7),
                auto_overclock: flag(self.auto, 4),
                auto_undervolt: flag(self.auto, 3),
                current,
                at_factory: at_factory != 0,
            }
        }
    }

    /// Vuelve todo a fabrica (borra tambien la curva del ventilador).
    pub fn reset_to_factory(&self) -> i32 {
        unsafe {
            let f: unsafe extern "system" fn(Obj, Obj) -> i32 = vt(self.tuning, 5);
            f(self.tuning, self.gpu)
        }
    }

    /// Aplica un perfil. Si el driver pide volver a fabrica, lo hace (quien llama repone la
    /// curva). Devuelve (error, se reinicio).
    pub fn set_tuning(&self, t: GpuTuning) -> (Option<String>, bool) {
        let mut reset = false;
        let mut r = self.start(t);
        if r == RESET_NEEDED {
            self.reset_to_factory();
            reset = true;
            r = self.start(t);
        }
        let e = match r {
            OK => None,
            NOT_SUPPORTED => Some("La gráfica no admite este modo.".into()),
            TIMEOUT => Some("El ajuste automático no terminó a tiempo.".into()),
            _ => Some(format!("El driver no aceptó el cambio (código {r}).")),
        };
        (e, reset)
    }

    fn start(&self, t: GpuTuning) -> i32 {
        unsafe {
            match t {
                GpuTuning::AutoOverclock | GpuTuning::AutoUndervolt => {
                    if self.auto.is_null() {
                        return NOT_SUPPORTED;
                    }
                    let (index, current) = if t == GpuTuning::AutoOverclock { (10, 7) } else { (9, 6) };
                    let listener = Listener::new();
                    let f: unsafe extern "system" fn(Obj, *mut Listener) -> i32 = vt(self.auto, index);
                    let r = f(self.auto, &*listener as *const Listener as *mut Listener);
                    if r != OK {
                        return r;
                    }
                    for _ in 0..1200 {
                        if listener.done.load(Ordering::SeqCst) != 0 {
                            break;
                        }
                        crate::util::sleep_ms(100);
                    }
                    let finished = listener.done.load(Ordering::SeqCst) != 0;
                    if !finished {
                        // El driver puede avisar mas tarde: el aviso no se libera.
                        Box::leak(listener);
                    }
                    if finished || flag(self.auto, current) {
                        OK
                    } else {
                        TIMEOUT
                    }
                }
                GpuTuning::Quiet | GpuTuning::Balanced | GpuTuning::Rage => {
                    if self.preset.is_null() {
                        return NOT_SUPPORTED;
                    }
                    let f: unsafe extern "system" fn(Obj) -> i32 = vt(self.preset, Self::preset_index(t) + 10);
                    f(self.preset)
                }
                GpuTuning::Manual | GpuTuning::Unknown => OK,
            }
        }
    }

    // ---------- Ajuste manual (como Adrenalin) ----------

    pub fn manual_supported(&self) -> bool {
        !self.gfx.is_null() || !self.vram.is_null() || !self.power.is_null()
    }

    pub fn read_manual(&self) -> ManualInfo {
        unsafe {
            let knob = |obj: Obj, r: usize, g: usize, d: Option<usize>| -> Option<Knob> {
                let range = range(obj, r)?;
                let value = get_i32(obj, g)?;
                Some(Knob { range, value, default: d.and_then(|i| get_i32(obj, i)) })
            };
            let gd = self.gfx_has_defaults;
            let mut info = ManualInfo {
                // IADLXManualGraphicsTuning2: 3/4 min, 6/7 max, 9/10 voltaje; 2_1: 12-14 de fabrica.
                min_frequency: knob(self.gfx, 3, 4, gd.then_some(12)),
                max_frequency: knob(self.gfx, 6, 7, gd.then_some(13)),
                voltage: knob(self.gfx, 9, 10, gd.then_some(14)),
                // IADLXManualVRAMTuning2: 7/8 max; 2_1: 10 de fabrica.
                vram_max: knob(self.vram, 7, 8, self.vram_has_default.then_some(10)),
                // IADLXManualPowerTuning: 3/4 limite; 7/8 TDC; Tuning1: 10/11 de fabrica.
                power_limit: knob(self.power, 3, 4, self.power_has_defaults.then_some(10)),
                tdc_limit: if flag(self.power, 6) { knob(self.power, 7, 8, self.power_has_defaults.then_some(11)) } else { None },
                ..Default::default()
            };
            if flag(self.vram, 3) {
                info.memory_timing = get_i32(self.vram, 5);
                let list = get_obj(self.vram, 4);
                if !list.is_null() {
                    let size: unsafe extern "system" fn(Obj) -> u32 = vt(list, 3);
                    let at: unsafe extern "system" fn(Obj, u32, *mut Obj) -> i32 = vt(list, 11);
                    for i in 0..size(list) {
                        let mut item: Obj = std::ptr::null_mut();
                        if at(list, i, &mut item) == OK && !item.is_null() {
                            // IADLXMemoryTimingDescription: 3 GetDescription.
                            if let Some(v) = get_i32(item, 3) {
                                info.memory_timings.push(v);
                            }
                            release(item);
                        }
                    }
                    release(list);
                }
            }
            info
        }
    }

    /// Aplica los valores del ajuste manual. Lo que es None vuelve al de fabrica si se conoce.
    /// Devuelve los errores (uno por control rechazado).
    pub fn set_manual(&self, m: &GpuManual) -> Vec<String> {
        let info = self.read_manual();
        let mut errors = Vec::new();
        let mut apply = |name: &str, knob: Option<Knob>, want: Option<i32>, obj: Obj, index: usize| {
            let Some(k) = knob else { return };
            let target = want.or(k.default);
            let Some(v) = target else { return };
            let v = v.clamp(k.range.min, k.range.max);
            if v == k.value {
                return;
            }
            let r = unsafe { set_i32(obj, index, v) };
            if r != OK {
                errors.push(format!("{name}: el driver no aceptó {v} (código {r})"));
            }
        };
        // Primero la maxima y despues la minima: la minima no puede pasar a la maxima.
        apply("Frecuencia máxima", info.max_frequency, m.max_frequency, self.gfx, 8);
        apply("Frecuencia mínima", info.min_frequency, m.min_frequency, self.gfx, 5);
        apply("Voltaje", info.voltage, m.voltage, self.gfx, 11);
        apply("VRAM", info.vram_max, m.vram_max, self.vram, 9);
        apply("Límite de potencia", info.power_limit, m.power_limit, self.power, 5);
        apply("Límite de corriente", info.tdc_limit, m.tdc_limit, self.power, 9);
        if let (Some(cur), Some(want)) = (info.memory_timing, m.memory_timing) {
            if cur != want {
                let r = unsafe { set_i32(self.vram, 6, want) };
                if r != OK {
                    errors.push(format!("Tiempos de memoria: el driver no aceptó el cambio (código {r})"));
                }
            }
        }
        errors
    }

    // ---------- Metricas ----------

    pub fn read_metrics(&self) -> GpuMetrics {
        let mut out = GpuMetrics::default();
        if self.perf.is_null() {
            return out;
        }
        unsafe {
            // 18 GetCurrentGPUMetrics: 4 uso, 5 reloj, 6 reloj VRAM, 7 temp, 8 punto caliente,
            // 9 potencia, 10 placa, 11 RPM, 12 VRAM, 13 voltaje.
            let m = get_obj_for(self.perf, 18, self.gpu);
            if !m.is_null() {
                out.usage = get_f64(m, 4);
                out.clock = get_i32(m, 5);
                out.vram_clock = get_i32(m, 6);
                out.temperature = get_f64(m, 7);
                out.hotspot = get_f64(m, 8);
                out.power = get_f64(m, 9);
                out.board_power = get_f64(m, 10);
                out.fan_rpm = get_i32(m, 11);
                out.vram_mb = get_i32(m, 12);
                out.voltage = get_i32(m, 13);
                release(m);
            }
            // 20 GetCurrentFPS: sin un juego 3D da -1.
            let f = get_obj(self.perf, 20);
            if !f.is_null() {
                out.fps = get_i32(f, 4).filter(|v| *v > 0);
                release(f);
            }
            let s = get_obj(self.perf, 19);
            if !s.is_null() {
                out.cpu_usage = get_f64(s, 4);
                out.system_ram_mb = get_i32(s, 5);
                release(s);
            }
        }
        out
    }
}

/// Lee y libera una lista de estados de ventilador.
unsafe fn points(list: Obj) -> Vec<FanPoint> {
    if list.is_null() {
        return vec![];
    }
    let size: unsafe extern "system" fn(Obj) -> u32 = vt(list, 3);
    let at: unsafe extern "system" fn(Obj, u32, *mut Obj) -> i32 = vt(list, 11);
    let n = size(list);
    let mut out = Vec::with_capacity(n as usize);
    for i in 0..n {
        let mut st: Obj = std::ptr::null_mut();
        at(list, i, &mut st);
        let (mut s, mut t) = (0, 0);
        if !st.is_null() {
            s = get_i32(st, 3).unwrap_or(0);
            t = get_i32(st, 5).unwrap_or(0);
            release(st);
        }
        out.push(FanPoint { temperature: t, speed: s });
    }
    release(list);
    out
}

unsafe fn terminate(lib: HMODULE) {
    if let Some(t) = GetProcAddress(lib, PCSTR(b"ADLXTerminate\0".as_ptr())) {
        let t: unsafe extern "system" fn() -> i32 = std::mem::transmute(t);
        t();
    }
}

impl Drop for AmdGpu {
    fn drop(&mut self) {
        unsafe {
            for o in [self.auto, self.preset, self.gfx, self.vram, self.power, self.tuning, self.fan1, self.fan, self.perf, self.gpu] {
                release(o);
            }
            terminate(self.lib);
            let _ = FreeLibrary(self.lib);
        }
    }
}

/// IADLXGPUAutoTuningCompleteListener: tabla con un solo metodo (OnGPUAutoTuningComplete)
/// y, detras, la marca de terminado.
#[repr(C)]
struct Listener {
    vtbl: *const ListenerVtbl,
    done: AtomicI32,
}

#[repr(C)]
struct ListenerVtbl {
    on_complete: unsafe extern "system" fn(*mut Listener, Obj) -> u8,
}

unsafe extern "system" fn on_complete(this: *mut Listener, _e: Obj) -> u8 {
    (*this).done.store(1, Ordering::SeqCst);
    1
}

static LISTENER_VTBL: ListenerVtbl = ListenerVtbl { on_complete };

impl Listener {
    fn new() -> Box<Listener> {
        Box::new(Listener { vtbl: &LISTENER_VTBL, done: AtomicI32::new(0) })
    }
}
