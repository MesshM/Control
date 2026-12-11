//! Registro corto de lo que pasa con los dispositivos (busquedas, reintentos, modulos que
//! dejan de responder) en %APPDATA%\Control\dispositivos.log. Pasado 256 KB empieza de nuevo.
//! Los errores inesperados van a errores.log.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::sync::Mutex;

static GATE: Mutex<()> = Mutex::new(());
const MAX_BYTES: u64 = 256 * 1024;

fn now() -> String {
    use windows::Win32::System::SystemInformation::GetLocalTime;
    let t = unsafe { GetLocalTime() };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    )
}

fn append(file: &str, message: &str) {
    let _g = GATE.lock();
    let dir = crate::util::data_dir();
    let _ = fs::create_dir_all(&dir);
    let path = dir.join(file);
    if fs::metadata(&path).map(|m| m.len() > MAX_BYTES).unwrap_or(false) {
        let _ = fs::remove_file(&path);
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "[{}] {}", now(), message);
    }
}

/// Una linea en dispositivos.log.
pub fn device(message: impl AsRef<str>) {
    append("dispositivos.log", message.as_ref());
}

/// Una linea en errores.log.
pub fn error(message: impl AsRef<str>) {
    append("errores.log", message.as_ref());
}

/// Los paneles de la app (Ajustes) muestran el final del registro.
pub fn tail(lines: usize) -> Vec<String> {
    let path = crate::util::data_dir().join("dispositivos.log");
    let text = fs::read_to_string(path).unwrap_or_default();
    let all: Vec<&str> = text.lines().collect();
    all[all.len().saturating_sub(lines)..].iter().map(|s| s.to_string()).collect()
}
