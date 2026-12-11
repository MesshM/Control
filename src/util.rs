//! Utilidades compartidas: colores, cadenas anchas, procesos, servicios y elevacion.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW, TerminateProcess,
    WaitForSingleObject, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    PROCESS_TERMINATE,
};

/// Cadena terminada en cero para las API "W".
pub fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

pub fn pcwstr(v: &[u16]) -> PCWSTR {
    PCWSTR(v.as_ptr())
}

pub fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// Color RGB de 8 bits. En los ajustes se guarda como "#RRGGBB".
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    pub fn parse(hex: &str) -> Rgb {
        let h = hex.trim().trim_start_matches('#');
        if h.len() != 6 {
            return Rgb::new(255, 255, 255);
        }
        match u32::from_str_radix(h, 16) {
            Ok(v) => Rgb::new((v >> 16) as u8, (v >> 8) as u8, v as u8),
            Err(_) => Rgb::new(255, 255, 255),
        }
    }

    pub fn hex(&self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }

    /// Color de pantalla (sRGB, con gamma) a intensidad de LED (lineal). Sin esto, el 20 % de
    /// verde y azul de un rojo como #FF3B30 se ve fuerte en el LED y el rojo sale fucsia.
    pub fn to_led(&self) -> Rgb {
        fn lin(v: u8) -> u8 {
            let c = v as f64 / 255.0;
            let l = if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
            (l * 255.0).round() as u8
        }
        Rgb::new(lin(self.r), lin(self.g), lin(self.b))
    }
}

impl Serialize for Rgb {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.hex())
    }
}

impl<'de> Deserialize<'de> for Rgb {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Ok(Rgb::parse(&s))
    }
}

/// %APPDATA%\Control (ajustes y registros).
pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("Control")
}

/// %APPDATA%\Colmillo: de donde se migran los ajustes la primera vez.
pub fn old_data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("Colmillo")
}

/// Un proceso en ejecucion.
#[derive(Clone, Debug)]
pub struct ProcInfo {
    pub pid: u32,
    pub name: String,
}

/// Todos los procesos (nombre del ejecutable con extension).
pub fn processes() -> Vec<ProcInfo> {
    let mut out = Vec::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        if Process32FirstW(snap, &mut e).is_ok() {
            loop {
                out.push(ProcInfo { pid: e.th32ProcessID, name: from_wide(&e.szExeFile) });
                if Process32NextW(snap, &mut e).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    out
}

fn stem_eq(exe: &str, name: &str) -> bool {
    let stem = exe.strip_suffix(".exe").or_else(|| exe.strip_suffix(".EXE")).unwrap_or(exe);
    stem.eq_ignore_ascii_case(name)
}

/// Procesos por nombre, sin ".exe" (como Process.GetProcessesByName).
pub fn pids_by_name(name: &str) -> Vec<u32> {
    processes().into_iter().filter(|p| stem_eq(&p.name, name)).map(|p| p.pid).collect()
}

pub fn running(name: &str) -> bool {
    !pids_by_name(name).is_empty()
}

/// Ruta completa del ejecutable de un proceso (si se puede abrir).
pub fn process_path(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = vec![0u16; 1024];
        let mut len = buf.len() as u32;
        let r = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(h);
        r.ok()?;
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// Cierra todos los procesos con ese nombre. Devuelve cuantos se cerraron.
pub fn kill_by_name(name: &str, wait_ms: u32) -> usize {
    let mut n = 0;
    for pid in pids_by_name(name) {
        unsafe {
            if let Ok(h) = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, pid) {
                if TerminateProcess(h, 1).is_ok() {
                    n += 1;
                    WaitForSingleObject(h, wait_ms);
                }
                let _ = CloseHandle(h);
            }
        }
    }
    n
}

/// Cierra un proceso por su id.
pub fn kill_pid(pid: u32, wait_ms: u32) -> bool {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, pid) else { return false };
        let ok = TerminateProcess(h, 1).is_ok();
        if ok {
            WaitForSingleObject(h, wait_ms);
        }
        let _ = CloseHandle(h);
        ok
    }
}

/// El proceso corre con privilegios de administrador (token elevado).
pub fn is_elevated() -> bool {
    use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut e = TOKEN_ELEVATION::default();
        let mut len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut e as *mut _ as *mut _),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && e.TokenIsElevated != 0
    }
}

/// Servicios de Windows: consultar, iniciar y detener.
pub mod services {
    use super::wide;
    use windows::core::PCWSTR;
    use windows::Win32::System::Services::*;

    pub const STOPPED: u32 = 1;
    pub const STOP_PENDING: u32 = 3;
    pub const RUNNING: u32 = 4;

    fn with<T: Default>(name: &str, access: u32, f: impl FnOnce(SC_HANDLE) -> T) -> T {
        unsafe {
            let Ok(mgr) = OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT) else {
                return T::default();
            };
            let n = wide(name);
            let r = match OpenServiceW(mgr, PCWSTR(n.as_ptr()), access) {
                Ok(svc) => {
                    let r = f(svc);
                    let _ = CloseServiceHandle(svc);
                    r
                }
                Err(_) => T::default(),
            };
            let _ = CloseServiceHandle(mgr);
            r
        }
    }

    fn query(svc: SC_HANDLE) -> Option<u32> {
        let mut st = SERVICE_STATUS::default();
        unsafe { QueryServiceStatus(svc, &mut st).ok().map(|_| st.dwCurrentState.0) }
    }

    fn wait_for(svc: SC_HANDLE, state: u32) -> bool {
        for _ in 0..50 {
            if query(svc) == Some(state) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        false
    }

    /// Estado del servicio, o 0 si no existe o no se puede consultar.
    pub fn state(name: &str) -> u32 {
        with(name, SERVICE_QUERY_STATUS, |s| query(s).unwrap_or(0))
    }

    pub fn start(name: &str) -> bool {
        with(name, SERVICE_QUERY_STATUS | SERVICE_START, |s| unsafe {
            match query(s) {
                Some(RUNNING) => true,
                Some(STOPPED) => StartServiceW(s, None).is_ok() && wait_for(s, RUNNING),
                Some(_) => wait_for(s, RUNNING),
                None => false,
            }
        })
    }

    pub fn stop(name: &str) -> bool {
        with(name, SERVICE_QUERY_STATUS | SERVICE_STOP, |s| unsafe {
            match query(s) {
                Some(STOPPED) => true,
                Some(STOP_PENDING) => wait_for(s, STOPPED),
                Some(_) => {
                    let mut st = SERVICE_STATUS::default();
                    ControlService(s, SERVICE_CONTROL_STOP, &mut st).is_ok() && wait_for(s, STOPPED)
                }
                None => false,
            }
        })
    }
}

/// Dorme el hilo actual.
pub fn sleep_ms(ms: u64) {
    std::thread::sleep(std::time::Duration::from_millis(ms));
}

/// Corre una funcion en un hilo con nombre.
pub fn spawn<F: FnOnce() + Send + 'static>(name: &str, f: F) {
    let _ = std::thread::Builder::new().name(name.to_string()).spawn(f);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgb_roundtrip_and_led() {
        let c = Rgb::parse("#FF3B30");
        assert_eq!(c.hex(), "#FF3B30");
        let l = c.to_led();
        assert_eq!(l.r, 255);
        assert!(l.g < 15 && l.b < 10);
        assert_eq!(Rgb::parse("nada"), Rgb::new(255, 255, 255));
    }
}
