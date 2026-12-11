//! CPU como lo mide MSI Afterburner (RTHAL.dll, CHAL::GetCpuUsage / GetAMDCpuClock /
//! GetAMDCpuTemperature / GetAMDCpuPower, decompilados con Ghidra):
//!
//! - Uso por hilo: `NtQuerySystemInformation(SystemProcessorIdleInformation = 42)`, como mucho
//!   cada 100 ms: `uso = 100 - Δidle(100 ns) * 0,01 / Δt(ms)`, entre 0 y 100. El total es el
//!   promedio de los hilos.
//! - Reloj por nucleo (Ryzen, con administrador): MSR 0xC0010293 en ese nucleo.
//!   Zen 1-4: `FID * 200 / DFS` (bits 7:0 y 13:8); Zen 5: `(bits 11:0) * 5`.
//! - Consumo del paquete: contador de energia MSR 0xC001029B por la unidad de 0xC0010299.
//! - Temperatura: SMN 0x59800 (Tctl), con las correcciones de Afterburner por modelo.
//!
//! Sin administrador (o sin PawnIO) el reloj sale de los contadores de Windows (PDH), como el
//! Administrador de tareas.

use std::time::Instant;

use windows::core::{PCSTR, PCWSTR};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Performance::*;
use windows::Win32::System::SystemInformation::{
    GetLogicalProcessorInformation, GlobalMemoryStatusEx, MEMORYSTATUSEX, RelationProcessorCore,
    SYSTEM_LOGICAL_PROCESSOR_INFORMATION,
};
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadAffinityMask};

use crate::pawnio::Amd;

#[derive(Clone, Copy, Debug, Default)]
pub struct CoreReading {
    pub index: usize,
    pub usage: f64,
    pub mhz: f64,
}

type NtQsi = unsafe extern "system" fn(u32, *mut core::ffi::c_void, u32, *mut u32) -> i32;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct IdleInfo {
    idle: u64,
    c1: u64,
    c2: u64,
    c3: u64,
    c1t: u32,
    c2t: u32,
    c3t: u32,
    pad: u32,
}

/// Uso por hilo logico con el metodo de Afterburner.
pub struct IdleUsage {
    ntqsi: Option<NtQsi>,
    last: Vec<u64>,
    at: Option<Instant>,
    usage: Vec<f64>,
}

impl IdleUsage {
    pub fn new() -> Self {
        let ntqsi = unsafe {
            let n = crate::util::wide("ntdll.dll");
            GetModuleHandleW(PCWSTR(n.as_ptr()))
                .ok()
                .and_then(|m| GetProcAddress(m, PCSTR(b"NtQuerySystemInformation\0".as_ptr())))
                .map(|p| std::mem::transmute::<_, NtQsi>(p))
        };
        let mut s = IdleUsage { ntqsi, last: vec![], at: None, usage: vec![] };
        s.sample();
        s
    }

    fn sample(&mut self) {
        let Some(f) = self.ntqsi else { return };
        let mut buf = vec![IdleInfo::default(); 256];
        let mut ret = 0u32;
        let st = unsafe {
            f(42, buf.as_mut_ptr() as *mut _, (buf.len() * std::mem::size_of::<IdleInfo>()) as u32, &mut ret)
        };
        if st < 0 {
            return;
        }
        let n = (ret as usize / std::mem::size_of::<IdleInfo>()).min(buf.len());
        let now = Instant::now();
        if let Some(at) = self.at {
            let ms = now.duration_since(at).as_secs_f64() * 1000.0;
            if ms < 100.0 {
                return;
            }
            self.usage = (0..n)
                .map(|i| {
                    let prev = *self.last.get(i).unwrap_or(&buf[i].idle);
                    let d = buf[i].idle.saturating_sub(prev) as f64;
                    (100.0 - d * 0.01 / ms).clamp(0.0, 100.0)
                })
                .collect();
        }
        self.last = buf[..n].iter().map(|x| x.idle).collect();
        self.at = Some(now);
    }

    /// Uso de cada hilo logico (0-100).
    pub fn read(&mut self) -> Vec<f64> {
        self.sample();
        self.usage.clone()
    }
}

/// Frecuencias por PDH (sin administrador): frecuencia nominal x "% Processor Performance".
pub struct PdhClocks {
    query: PDH_HQUERY,
    perf: PDH_HCOUNTER,
    freq: PDH_HCOUNTER,
}

unsafe impl Send for PdhClocks {}

impl PdhClocks {
    pub fn open() -> Option<PdhClocks> {
        unsafe {
            let mut q = PDH_HQUERY::default();
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut q) != 0 {
                return None;
            }
            let mut p = PDH_HCOUNTER::default();
            let mut f = PDH_HCOUNTER::default();
            let pp = crate::util::wide(r"\Processor Information(*)\% Processor Performance");
            let fp = crate::util::wide(r"\Processor Information(*)\Processor Frequency");
            if PdhAddEnglishCounterW(q, PCWSTR(pp.as_ptr()), 0, &mut p) != 0
                || PdhAddEnglishCounterW(q, PCWSTR(fp.as_ptr()), 0, &mut f) != 0
            {
                PdhCloseQuery(q);
                return None;
            }
            PdhCollectQueryData(q);
            Some(PdhClocks { query: q, perf: p, freq: f })
        }
    }

    fn values(&self, counter: PDH_HCOUNTER) -> Vec<(String, f64)> {
        let mut out = Vec::new();
        unsafe {
            let mut size = 0u32;
            let mut count = 0u32;
            let r = PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut size, &mut count, None);
            if r != PDH_MORE_DATA || size == 0 {
                return out;
            }
            let mut buf = vec![0u8; size as usize];
            let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
            if PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut size, &mut count, Some(items)) != 0 {
                return out;
            }
            for i in 0..count as usize {
                let it = &*items.add(i);
                if it.FmtValue.CStatus == 0 {
                    out.push((it.szName.to_string().unwrap_or_default(), it.FmtValue.Anonymous.doubleValue));
                }
            }
        }
        out
    }

    /// MHz de cada hilo logico, en orden.
    pub fn read(&self) -> Vec<f64> {
        unsafe {
            PdhCollectQueryData(self.query);
        }
        let perf = self.values(self.perf);
        let freq = self.values(self.freq);
        let mut cores: Vec<(usize, f64)> = freq
            .iter()
            .filter(|(n, _)| !n.contains("_Total"))
            .filter_map(|(n, f)| {
                let idx: usize = n.rsplit(',').next()?.parse().ok()?;
                let p = perf.iter().find(|(pn, _)| pn == n).map(|(_, v)| *v).unwrap_or(100.0);
                Some((idx, f * p / 100.0))
            })
            .collect();
        cores.sort_by_key(|(i, _)| *i);
        cores.into_iter().map(|(_, v)| v).collect()
    }
}

impl Drop for PdhClocks {
    fn drop(&mut self) {
        unsafe {
            PdhCloseQuery(self.query);
        }
    }
}

/// Hilos de cada nucleo fisico (los hermanos SMT van juntos).
pub fn physical_cores() -> Vec<Vec<usize>> {
    unsafe {
        let mut len = 0u32;
        let _ = GetLogicalProcessorInformation(None, &mut len);
        if len == 0 {
            return vec![];
        }
        let n = len as usize / std::mem::size_of::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION>();
        let mut buf = vec![SYSTEM_LOGICAL_PROCESSOR_INFORMATION::default(); n];
        if GetLogicalProcessorInformation(Some(buf.as_mut_ptr()), &mut len).is_err() {
            return vec![];
        }
        let mut cores: Vec<Vec<usize>> = buf
            .iter()
            .filter(|i| i.Relationship == RelationProcessorCore)
            .map(|i| (0..64).filter(|b| i.ProcessorMask & (1usize << b) != 0).collect())
            .collect();
        cores.sort_by_key(|c: &Vec<usize>| c.first().copied().unwrap_or(0));
        cores
    }
}

/// Nombre del procesador (registro).
pub fn brand() -> String {
    crate::registry::read_string(
        crate::registry::Hive::LocalMachine,
        r"HARDWARE\DESCRIPTION\System\CentralProcessor\0",
        "ProcessorNameString",
    )
    .unwrap_or_default()
    .trim()
    .to_string()
}

/// Familia del CPU (cpuid), con la extendida sumada.
pub fn family() -> u32 {
    #[cfg(target_arch = "x86_64")]
    unsafe {
        let r = std::arch::x86_64::__cpuid(1);
        let base = (r.eax >> 8) & 0xF;
        let ext = (r.eax >> 20) & 0xFF;
        if base == 0xF {
            base + ext
        } else {
            base
        }
    }
    #[cfg(not(target_arch = "x86_64"))]
    0
}

/// Lecturas del Ryzen por PawnIO (administrador).
pub struct Ryzen {
    amd: Amd,
    ccds: usize,
    zen5: bool,
    tctl_offset: f64,
    energy_unit: f64,
    last_energy: Option<(u32, Instant)>,
    power: Option<f64>,
}

impl Ryzen {
    pub fn open() -> Option<Ryzen> {
        let amd = Amd::open().ok()?;
        let mut ccds = 0;
        for i in 0..8u32 {
            if amd.smn(0x59954 + i * 4).map(|v| v & 0x800 != 0).unwrap_or(false) {
                ccds = i as usize + 1;
            }
        }
        // Correcciones de Afterburner (GetAMDCpuTemperature): Tctl lleva un desfase en algunos modelos.
        let b = brand();
        let tctl_offset = if b.contains("AMD Ryzen 7 2700X") {
            10.0
        } else if b.contains("AMD Ryzen 7 1800X") || b.contains("AMD Ryzen 7 1700X") || b.contains("AMD Ryzen 5 1600X") {
            20.0
        } else if b.contains("AMD Ryzen Threadripper 19") || b.contains("AMD Ryzen Threadripper 29") {
            27.0
        } else {
            0.0
        };
        // RAPL: unidad de energia en 0xC0010299, bits 12:8 (1/2^ESU julios).
        let energy_unit = on_core(0, || amd.msr(0xC001_0299)).map(|v| 1.0 / (1u64 << ((v >> 8) & 0x1F)) as f64).unwrap_or(0.0);
        Some(Ryzen { amd, ccds, zen5: family() >= 0x1A, tctl_offset, energy_unit, last_energy: None, power: None })
    }

    /// Tctl (ya corregida) y la de cada CCD, en °C.
    pub fn temperatures(&self) -> (Option<f64>, Vec<f64>) {
        let tctl = self.amd.smn(0x59800).map(|v| {
            let mut t = ((v >> 21) & 0x7FF) as f64 * 0.125;
            if v & (1 << 19) != 0 {
                t -= 49.0;
            }
            t - self.tctl_offset
        });
        let ccds = (0..self.ccds as u32)
            .filter_map(|i| self.amd.smn(0x59954 + i * 4))
            .filter(|c| c & 0x800 != 0)
            .map(|c| (c & 0x7FF) as f64 * 0.125 - 49.0)
            .collect();
        (tctl, ccds)
    }

    /// MHz del nucleo donde corre `cpu` (hilo logico), por el estado P actual.
    pub fn clock(&self, cpu: usize) -> Option<f64> {
        let v = on_core(cpu, || self.amd.msr(0xC001_0293))?;
        if self.zen5 {
            return Some((v & 0xFFF) as f64 * 5.0);
        }
        let fid = (v & 0xFF) as f64;
        let dfs = ((v >> 8) & 0x3F) as f64;
        (dfs > 0.0).then(|| fid * 200.0 / dfs)
    }

    /// Consumo del paquete en W (contador de energia, como mucho cada 100 ms).
    pub fn package_power(&mut self) -> Option<f64> {
        if self.energy_unit <= 0.0 {
            return None;
        }
        let raw = on_core(0, || self.amd.msr(0xC001_029B))? as u32;
        let now = Instant::now();
        if let Some((prev, at)) = self.last_energy {
            let ms = now.duration_since(at).as_secs_f64() * 1000.0;
            if ms < 100.0 {
                return self.power;
            }
            let delta = raw.wrapping_sub(prev) as f64;
            self.power = Some(delta * self.energy_unit / (ms / 1000.0));
        }
        self.last_energy = Some((raw, now));
        self.power
    }
}

/// Corre `f` con el hilo fijado al procesador logico `cpu` (los MSR se leen del nucleo actual).
fn on_core<T>(cpu: usize, f: impl FnOnce() -> Option<T>) -> Option<T> {
    if cpu >= 64 {
        return None;
    }
    unsafe {
        let th = GetCurrentThread();
        let prev = SetThreadAffinityMask(th, 1usize << cpu);
        if prev == 0 {
            return None;
        }
        std::thread::yield_now();
        let r = f();
        SetThreadAffinityMask(th, prev);
        r
    }
}

/// RAM en uso y total, en MB (GlobalMemoryStatusEx, como Afterburner).
pub fn memory() -> (f64, f64) {
    let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    unsafe {
        if GlobalMemoryStatusEx(&mut m).is_err() {
            return (0.0, 0.0);
        }
    }
    ((m.ullTotalPhys - m.ullAvailPhys) as f64 / 1048576.0, m.ullTotalPhys as f64 / 1048576.0)
}

/// Todo el CPU: uso y reloj por nucleo fisico y total, temperatura y consumo.
pub struct CpuMonitor {
    idle: IdleUsage,
    pdh: Option<PdhClocks>,
    ryzen: Option<Ryzen>,
    map: Vec<Vec<usize>>,
}

#[derive(Clone, Debug, Default)]
pub struct CpuReading {
    pub total: CoreReading,
    pub threads: Vec<f64>,
    pub cores: Vec<CoreReading>,
    pub tctl: Option<f64>,
    pub ccds: Vec<f64>,
    pub power: Option<f64>,
    /// De donde sale el reloj: "MSR" o "PDH".
    pub clock_source: &'static str,
}

impl CpuMonitor {
    pub fn open(elevated: bool) -> CpuMonitor {
        let ryzen = if elevated { Ryzen::open() } else { None };
        CpuMonitor { idle: IdleUsage::new(), pdh: PdhClocks::open(), ryzen, map: physical_cores() }
    }

    pub fn has_temperature(&self) -> bool {
        self.ryzen.is_some()
    }

    pub fn read(&mut self) -> CpuReading {
        let threads = self.idle.read();
        let pdh = self.pdh.as_ref().map(|p| p.read()).unwrap_or_default();
        let mut cores = Vec::new();
        let mut source = "PDH";
        for (i, t) in self.map.iter().enumerate() {
            let usage = {
                let u: Vec<f64> = t.iter().filter_map(|x| threads.get(*x).copied()).collect();
                if u.is_empty() {
                    0.0
                } else {
                    u.iter().sum::<f64>() / u.len() as f64
                }
            };
            let msr = self.ryzen.as_ref().and_then(|r| t.first().and_then(|c| r.clock(*c)));
            let mhz = match msr {
                Some(m) => {
                    source = "MSR";
                    m
                }
                None => t.iter().filter_map(|x| pdh.get(*x).copied()).fold(0.0, f64::max),
            };
            cores.push(CoreReading { index: i, usage, mhz });
        }
        let total_usage = if threads.is_empty() { 0.0 } else { threads.iter().sum::<f64>() / threads.len() as f64 };
        let total_mhz = cores.iter().map(|c| c.mhz).fold(0.0, f64::max);
        let (tctl, ccds) = self.ryzen.as_ref().map(|r| r.temperatures()).unwrap_or((None, vec![]));
        let power = self.ryzen.as_mut().and_then(|r| r.package_power());
        CpuReading {
            total: CoreReading { index: usize::MAX, usage: total_usage, mhz: total_mhz },
            threads,
            cores,
            tctl,
            ccds,
            power,
            clock_source: source,
        }
    }
}
