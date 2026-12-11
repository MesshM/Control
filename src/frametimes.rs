//! Tiempos de cuadro como PresentMon: los eventos de "Present" que Windows registra por ETW
//! (DXGI para DirectX 10-12, D3D9, y DxgKrnl para Vulkan/OpenGL) del proceso en primer plano.
//! No toca el juego (seguro con antitrampas). Es la misma fuente alternativa que admite
//! RivaTuner ("PresentMon data provider"); RivaTuner por defecto engancha el juego.
//!
//! Las cuentas son las de RivaTuner (RTSSHooks64.dll y su ayuda):
//! - FPS actual: cuadros / tiempo, promediado en `FramerateAveragingInterval` (1000 ms).
//! - 1 % y 0,1 % bajo: FPS de un solo tiempo de cuadro, el del borde P99 / P99.9 de los
//!   tiempos ordenados (modo "lineal", el de fabrica), en un buffer movil.
//! Necesita administrador.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use windows::core::{GUID, PCWSTR, PWSTR};
use windows::Win32::System::Diagnostics::Etw::*;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

const SESSION: &str = "Control-Cuadros";
/// Cuanto historial entra en el promedio y en los "bajos".
const WINDOW_S: f64 = 30.0;

const DXGI: GUID = GUID::from_u128(0xCA11C036_0102_4A2D_A6AD_F03CFED5D3C9);
const D3D9: GUID = GUID::from_u128(0x783ACA0A_790E_4D7F_8451_AA850511C6B9);
const DXGKRNL: GUID = GUID::from_u128(0x802EC45A_1E99_4B83_9920_87C98277BA9D);
const DXGI_PRESENT: u16 = 42;
const D3D9_PRESENT: u16 = 1;
const KRNL_PRESENT: u16 = 184;
const KRNL_FLIP: u16 = 168;
const KRNL_MPO_FLIP: u16 = 252;
const KRNL_KEYWORDS: u64 = 0x1 | 0x800_0000;
const DXGI_KEYWORDS: u64 = 0x8000_0000_0000_0002;

#[derive(Clone, Debug, Default)]
pub struct FrameStats {
    pub pid: u32,
    pub fps: f64,
    pub average: f64,
    pub low1: f64,
    pub low01: f64,
    pub min: f64,
    pub max: f64,
    pub frame_time_ms: f64,
    pub recent: Vec<f32>,
}

#[derive(Default)]
struct State {
    pid: u32,
    frames: VecDeque<(i64, f64)>,
    last: i64,
    source: u8,
    source_seen: i64,
    krnl_id: u16,
}

struct Ctx {
    state: Mutex<State>,
    seen: [AtomicU64; 4],
    pid: AtomicU32,
    freq: i64,
}

pub struct FrameTimes {
    ctx: Arc<Ctx>,
    session: CONTROLTRACE_HANDLE,
    trace: PROCESSTRACE_HANDLE,
    thread: Option<std::thread::JoinHandle<()>>,
}

fn qpc() -> i64 {
    let mut v = 0i64;
    unsafe {
        let _ = QueryPerformanceCounter(&mut v);
    }
    v
}

fn qpf() -> i64 {
    let mut v = 0i64;
    unsafe {
        let _ = QueryPerformanceFrequency(&mut v);
    }
    v.max(1)
}

/// EVENT_TRACE_PROPERTIES con lugar para el nombre detras.
fn properties() -> Vec<u8> {
    let base = std::mem::size_of::<EVENT_TRACE_PROPERTIES>();
    let mut buf = vec![0u8; base + 1024];
    let p = buf.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES;
    unsafe {
        (*p).Wnode.BufferSize = buf.len() as u32;
        (*p).Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        // 1: marcas de tiempo en QPC.
        (*p).Wnode.ClientContext = 1;
        (*p).LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
        (*p).BufferSize = 64;
        (*p).FlushTimer = 1;
        (*p).LoggerNameOffset = base as u32;
    }
    buf
}

fn stop_session() {
    let mut buf = properties();
    let name = crate::util::wide(SESSION);
    unsafe {
        let _ = ControlTraceW(
            CONTROLTRACE_HANDLE::default(),
            PCWSTR(name.as_ptr()),
            buf.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES,
            EVENT_TRACE_CONTROL_STOP,
        );
    }
}

unsafe extern "system" fn on_event(e: *mut EVENT_RECORD) {
    let e = &*e;
    if e.UserContext.is_null() {
        return;
    }
    let ctx = &*(e.UserContext as *const Ctx);
    let h = &e.EventHeader;
    let id = h.EventDescriptor.Id;
    let source = if h.ProviderId == DXGI && id == DXGI_PRESENT {
        3
    } else if h.ProviderId == D3D9 && id == D3D9_PRESENT {
        2
    } else if h.ProviderId == DXGKRNL && (id == KRNL_PRESENT || id == KRNL_FLIP || id == KRNL_MPO_FLIP) {
        1
    } else {
        return;
    };
    ctx.seen[source as usize].fetch_add(1, Ordering::Relaxed);
    if h.ProcessId != ctx.pid.load(Ordering::Relaxed) {
        return;
    }
    let now = h.TimeStamp;
    let mut st = ctx.state.lock().unwrap();
    // Prioridad DXGI > D3D9 > DxgKrnl: un cuadro de DXGI tambien genera eventos de DxgKrnl.
    let stale = now - st.source_seen > ctx.freq * 2;
    if source > st.source || stale && source != st.source {
        st.source = source;
        st.last = 0;
    }
    if source != st.source {
        return;
    }
    // Con DxgKrnl un mismo cuadro puede dar Present_Info y Flip: se queda con uno.
    if source == 1 && st.krnl_id != id {
        if st.krnl_id != 0 && !stale {
            return;
        }
        st.krnl_id = id;
    }
    st.source_seen = now;
    if st.last != 0 {
        let ms = (now - st.last) as f64 * 1000.0 / ctx.freq as f64;
        if ms > 0.05 && ms < 2000.0 {
            st.frames.push_back((now, ms));
        }
    }
    st.last = now;
    let oldest = now - (WINDOW_S * ctx.freq as f64) as i64;
    while st.frames.front().map(|f| f.0 < oldest).unwrap_or(false) {
        st.frames.pop_front();
    }
}

impl FrameTimes {
    /// None si no se pudo abrir la sesion (sin administrador, o no la deja Windows).
    pub fn start() -> Option<FrameTimes> {
        // Si Control se cerro mal, la sesion anterior sigue abierta: se para antes.
        stop_session();
        let ctx = Arc::new(Ctx {
            state: Mutex::new(State::default()),
            seen: Default::default(),
            pid: AtomicU32::new(0),
            freq: qpf(),
        });
        let mut name = crate::util::wide(SESSION);
        let mut buf = properties();
        let mut session = CONTROLTRACE_HANDLE::default();
        unsafe {
            if StartTraceW(&mut session, PCWSTR(name.as_ptr()), buf.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES).0 != 0 {
                return None;
            }
            for (g, k) in [(DXGI, DXGI_KEYWORDS), (D3D9, 0), (DXGKRNL, KRNL_KEYWORDS)] {
                let _ = EnableTraceEx2(session, &g, EVENT_CONTROL_CODE_ENABLE_PROVIDER.0, 4, k, 0, 0, None);
            }
            let mut log = EVENT_TRACE_LOGFILEW::default();
            log.LoggerName = PWSTR(name.as_mut_ptr());
            log.Anonymous1.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
            log.Anonymous2.EventRecordCallback = Some(on_event);
            log.Context = Arc::as_ptr(&ctx) as *mut _;
            let trace = OpenTraceW(&mut log);
            if trace.Value == u64::MAX {
                stop_session();
                return None;
            }
            let handle = trace;
            let thread = std::thread::Builder::new()
                .name("cuadros".into())
                .spawn(move || {
                    let _ = ProcessTrace(&[handle], None, None);
                })
                .ok();
            Some(FrameTimes { ctx, session, trace, thread })
        }
    }

    /// Eventos recibidos de cada fuente, de cualquier proceso (para el registro).
    pub fn counts(&self) -> String {
        let s = &self.ctx.seen;
        format!(
            "DXGI {}, D3D9 {}, DxgKrnl {}",
            s[3].load(Ordering::Relaxed),
            s[2].load(Ordering::Relaxed),
            s[1].load(Ordering::Relaxed)
        )
    }

    /// Cambia el proceso medido (el de la ventana en primer plano) y borra lo anterior.
    pub fn track(&self, pid: u32) {
        if self.ctx.pid.load(Ordering::Relaxed) == pid {
            return;
        }
        let mut st = self.ctx.state.lock().unwrap();
        self.ctx.pid.store(pid, Ordering::Relaxed);
        *st = State { pid, ..Default::default() };
    }

    /// Estadisticas. None si el proceso no presento cuadros hace 2 s.
    pub fn read(&self, averaging_ms: f64) -> Option<FrameStats> {
        let (frames, pid): (Vec<(i64, f64)>, u32) = {
            let st = self.ctx.state.lock().unwrap();
            (st.frames.iter().copied().collect(), st.pid)
        };
        stats(&frames, pid, qpc(), self.ctx.freq, averaging_ms)
    }

    pub fn _session(&self) -> u64 {
        self.session.Value
    }
}

/// Las cuentas de RivaTuner sobre una lista de (marca QPC, ms).
pub fn stats(frames: &[(i64, f64)], pid: u32, now: i64, freq: i64, averaging_ms: f64) -> Option<FrameStats> {
    let last = frames.last()?;
    if frames.len() < 2 || now - last.0 > freq * 2 {
        return None;
    }
    // FPS actual: cuadros / tiempo dentro del intervalo de promedio.
    let avg_ticks = (averaging_ms.max(100.0) / 1000.0 * freq as f64) as i64;
    let recent: Vec<f64> = frames.iter().filter(|f| f.0 >= now - avg_ticks).map(|f| f.1).collect();
    let (fps, frame_time) = if recent.is_empty() {
        (1000.0 / last.1, last.1)
    } else {
        let sum: f64 = recent.iter().sum();
        (recent.len() as f64 * 1000.0 / sum, sum / recent.len() as f64)
    };
    let mut sorted: Vec<f64> = frames.iter().map(|f| f.1).collect();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let total: f64 = sorted.iter().sum();
    let average = sorted.len() as f64 * 1000.0 / total;
    let pct = |p: f64| {
        let i = ((p * sorted.len() as f64).ceil() as isize - 1).clamp(0, sorted.len() as isize - 1) as usize;
        sorted[i]
    };
    let low1 = 1000.0 / pct(0.99);
    let low01 = 1000.0 / pct(0.999);
    // Minimo y maximo por segundo completo.
    let mut per_second: std::collections::BTreeMap<i64, u32> = Default::default();
    for f in frames {
        let k = (now - f.0) / freq;
        if k > 0 {
            *per_second.entry(k).or_default() += 1;
        }
    }
    let min = per_second.values().copied().min().map(|v| v as f64).unwrap_or(fps);
    let max = per_second.values().copied().max().map(|v| v as f64).unwrap_or(fps).max(fps);
    let recent_graph: Vec<f32> = frames.iter().skip(frames.len().saturating_sub(160)).map(|f| f.1 as f32).collect();
    Some(FrameStats { pid, fps, average, low1, low01, min, max, frame_time_ms: frame_time, recent: recent_graph })
}

impl Drop for FrameTimes {
    fn drop(&mut self) {
        stop_session();
        unsafe {
            let _ = CloseTrace(self.trace);
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::stats;

    #[test]
    fn rtss_math() {
        // 60 FPS fijos durante 10 s, con un tirón de 50 ms cada segundo.
        let freq = 1_000_000i64;
        let mut t = 0i64;
        let mut frames = vec![];
        for i in 0..600 {
            let ms = if i % 60 == 59 { 50.0 } else { 16.0 };
            t += (ms * 1000.0) as i64;
            frames.push((t, ms));
        }
        let s = stats(&frames, 1, t, freq, 1000.0).unwrap();
        assert!((s.fps - 1000.0 * 61.0 / (16.0 * 60.0 + 50.0)).abs() < 3.0, "fps {}", s.fps);
        assert!((s.low1 - 20.0).abs() < 0.01, "low1 {}", s.low1);
        assert!(s.average > 55.0 && s.average < 62.0);
    }
}
