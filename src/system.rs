//! Integracion con Windows: tareas programadas (abrir elevado sin UAC), inicio con Windows,
//! abrir archivos, instalacion en %LOCALAPPDATA%\Programs\Control y migracion desde Colmillo.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use windows::core::PCWSTR;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::registry::{self, Hive};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const TASK: &str = "Control";
pub const OPEN_TASK: &str = "Control Abrir";
const NO_WINDOW: u32 = 0x0800_0000;

pub fn exe_path() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("Control.exe"))
}

/// Carpeta de instalacion por usuario.
pub fn install_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("Programs").join("Control")
}

pub fn installed_exe() -> PathBuf {
    install_dir().join("Control.exe")
}

fn schtasks(args: &[&str]) -> i32 {
    Command::new("schtasks.exe")
        .args(args)
        .creation_flags(NO_WINDOW)
        .output()
        .map(|o| o.status.code().unwrap_or(-1))
        .unwrap_or(-1)
}

pub fn task_exists(name: &str) -> bool {
    schtasks(&["/Query", "/TN", name]) == 0
}

/// Ruta del programa que corre una tarea (para saber si es la de esta copia).
pub fn task_command(name: &str) -> Option<String> {
    let out = Command::new("schtasks.exe").args(["/Query", "/TN", name, "/XML"]).creation_flags(NO_WINDOW).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let text = if text.contains("<Command>") { text } else { String::from_utf16_lossy(&out.stdout.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()) };
    let a = text.find("<Command>")? + 9;
    let b = text[a..].find("</Command>")?;
    Some(text[a..a + b].to_string())
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn user() -> String {
    let domain = std::env::var("USERDOMAIN").unwrap_or_default();
    let name = std::env::var("USERNAME").unwrap_or_default();
    if domain.is_empty() {
        name
    } else {
        format!("{domain}\\{name}")
    }
}

/// Crea una tarea que corre Control elevado (HighestAvailable) sin UAC. Solo con administrador.
fn create_task(name: &str, logon: bool, args: &str) -> bool {
    let u = xml_escape(&user());
    let exe = xml_escape(&exe_path().to_string_lossy());
    let trigger = if logon { format!("<LogonTrigger><Enabled>true</Enabled><UserId>{u}</UserId></LogonTrigger>") } else { String::new() };
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.4" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>Abre Control como administrador (RAM, temperatura del CPU y FPS).</Description></RegistrationInfo>
  <Triggers>{trigger}</Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>{u}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>Parallel</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>4</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{exe}</Command>
      <Arguments>{args}</Arguments>
    </Exec>
  </Actions>
</Task>"#
    );
    let file = std::env::temp_dir().join("control-tarea.xml");
    let mut bytes = vec![0xFF, 0xFE];
    for u in xml.encode_utf16() {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    if std::fs::write(&file, bytes).is_err() {
        return false;
    }
    let ok = schtasks(&["/Create", "/TN", name, "/XML", &file.to_string_lossy(), "/F"]) == 0;
    let _ = std::fs::remove_file(file);
    ok
}

/// Inicio con Windows: con administrador, por tarea (elevada); si no, por la clave Run.
pub fn set_start_with_windows(enabled: bool) {
    let elevated = crate::util::is_elevated();
    if enabled && !elevated && !task_exists(OPEN_TASK) {
        registry::write_string(Hive::CurrentUser, RUN_KEY, "Control", &format!("\"{}\" --bandeja", exe_path().display()));
    } else {
        registry::delete_value(Hive::CurrentUser, RUN_KEY, "Control");
    }
    if !elevated {
        return;
    }
    create_task(OPEN_TASK, false, "");
    if enabled {
        create_task(TASK, true, "--bandeja");
    } else {
        schtasks(&["/Delete", "/TN", TASK, "/F"]);
    }
}

pub fn has_startup_task() -> bool {
    task_exists(OPEN_TASK)
}

/// Abre Control elevado por la tarea (sin UAC).
pub fn run_task(tray: bool) -> bool {
    (tray && schtasks(&["/Run", "/TN", TASK]) == 0) || schtasks(&["/Run", "/TN", OPEN_TASK]) == 0
}

pub fn remove_startup() {
    registry::delete_value(Hive::CurrentUser, RUN_KEY, "Control");
    schtasks(&["/Delete", "/TN", TASK, "/F"]);
    schtasks(&["/Delete", "/TN", OPEN_TASK, "/F"]);
}

/// Pide UAC y relanza elevado.
pub fn relaunch_elevated() -> bool {
    let exe = crate::util::wide(&exe_path().to_string_lossy());
    let verb = crate::util::wide("runas");
    let args = crate::util::wide("--relanzado");
    unsafe {
        let r = ShellExecuteW(None, PCWSTR(verb.as_ptr()), PCWSTR(exe.as_ptr()), PCWSTR(args.as_ptr()), PCWSTR::null(), SW_SHOWNORMAL);
        r.0 as isize > 32
    }
}

/// Abre un archivo, carpeta o URL con el programa asociado.
pub fn open(path: &str) {
    let p = crate::util::wide(path);
    unsafe {
        ShellExecuteW(None, PCWSTR::null(), PCWSTR(p.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

/// Corre un programa con argumentos, sin esperar.
pub fn run(exe: &Path, args: &str) -> bool {
    let e = crate::util::wide(&exe.to_string_lossy());
    let a = crate::util::wide(args);
    unsafe { ShellExecuteW(None, PCWSTR::null(), PCWSTR(e.as_ptr()), PCWSTR(a.as_ptr()), PCWSTR::null(), SW_SHOWNORMAL).0 as isize > 32 }
}

/// El tema de las apps de Windows es claro.
pub fn system_light_theme() -> bool {
    registry::read_dword(Hive::CurrentUser, r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "AppsUseLightTheme")
        .map(|v| v != 0)
        .unwrap_or(true)
}

/// Memoria de este proceso (privada), en MB.
pub fn private_mb() -> f64 {
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
    use windows::Win32::System::Threading::GetCurrentProcess;
    let mut c = PROCESS_MEMORY_COUNTERS_EX { cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32, ..Default::default() };
    unsafe {
        let _ = GetProcessMemoryInfo(GetCurrentProcess(), &mut c as *mut _ as *mut _, c.cb);
    }
    c.PrivateUsage as f64 / 1048576.0
}

/// Devuelve al sistema la memoria que no se usa (al ocultar la ventana).
pub fn trim_memory() {
    use windows::Win32::System::ProcessStatus::EmptyWorkingSet;
    use windows::Win32::System::Threading::GetCurrentProcess;
    unsafe {
        let _ = EmptyWorkingSet(GetCurrentProcess());
    }
}

// ---------- Instalacion y migracion desde Colmillo ----------

/// Registra Control en "Aplicaciones instaladas" (por usuario).
pub fn register_uninstall(version: &str) {
    let key = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Control";
    let exe = installed_exe();
    let e = exe.to_string_lossy();
    registry::write_string(Hive::CurrentUser, key, "DisplayName", "Control");
    registry::write_string(Hive::CurrentUser, key, "DisplayVersion", version);
    registry::write_string(Hive::CurrentUser, key, "Publisher", "MesshM");
    registry::write_string(Hive::CurrentUser, key, "DisplayIcon", &e);
    registry::write_string(Hive::CurrentUser, key, "InstallLocation", &install_dir().to_string_lossy());
    registry::write_string(Hive::CurrentUser, key, "UninstallString", &format!("\"{e}\" --desinstalar"));
    registry::write_dword(Hive::CurrentUser, key, "NoModify", 1);
    registry::write_dword(Hive::CurrentUser, key, "NoRepair", 1);
}

/// Acceso directo en el menu Inicio (por PowerShell y WScript.Shell, sin COM propio).
pub fn create_start_menu_shortcut() {
    let Some(appdata) = std::env::var_os("APPDATA") else { return };
    let lnk = PathBuf::from(appdata).join(r"Microsoft\Windows\Start Menu\Programs\Control.lnk");
    let target = installed_exe();
    let script = format!(
        "$s=(New-Object -ComObject WScript.Shell).CreateShortcut('{}');$s.TargetPath='{}';$s.WorkingDirectory='{}';$s.Description='Control';$s.Save()",
        lnk.display(),
        target.display(),
        install_dir().display()
    );
    let _ = Command::new("powershell.exe").args(["-NoProfile", "-NonInteractive", "-Command", &script]).creation_flags(NO_WINDOW).output();
}

/// Si esta copia no es la instalada, se copia a %LOCALAPPDATA%\Programs\Control. Devuelve
/// la ruta instalada si cambio algo.
pub fn install_self() -> Option<PathBuf> {
    let me = exe_path();
    let target = installed_exe();
    if me.canonicalize().ok() == target.canonicalize().ok() && target.exists() {
        return None;
    }
    let _ = std::fs::create_dir_all(install_dir());
    // Si la instalada esta corriendo, se renombra (Windows deja renombrar un exe en uso).
    if target.exists() {
        let old = target.with_extension("exe.viejo");
        let _ = std::fs::remove_file(&old);
        let _ = std::fs::rename(&target, &old);
    }
    std::fs::copy(&me, &target).ok()?;
    register_uninstall(env!("CARGO_PKG_VERSION"));
    create_start_menu_shortcut();
    Some(target)
}

/// Quita lo de Colmillo que arrancaria la app vieja: sus tareas, su clave Run y su acceso
/// directo. Cierra la Colmillo que este corriendo. No borra sus archivos ni sus ajustes.
pub fn retire_colmillo() {
    // La Colmillo elevada acepta su mensaje registrado de cierre.
    crate::tray::broadcast("Colmillo.Cerrar");
    // Esta copia puede llamarse Colmillo.exe (la lanzo la tarea vieja): no se cuenta.
    let me = std::process::id();
    let others = || crate::util::pids_by_name("Colmillo").into_iter().filter(|p| *p != me).collect::<Vec<_>>();
    for _ in 0..30 {
        if others().is_empty() {
            break;
        }
        crate::util::sleep_ms(200);
    }
    for pid in others() {
        crate::util::kill_pid(pid, 3000);
    }
    let mut removed = Vec::new();
    for t in ["Colmillo", "Colmillo Abrir"] {
        if task_exists(t) && schtasks(&["/Delete", "/TN", t, "/F"]) == 0 {
            removed.push(t);
        }
    }
    registry::delete_value(Hive::CurrentUser, RUN_KEY, "Colmillo");
    if let Some(appdata) = std::env::var_os("APPDATA") {
        let _ = std::fs::remove_file(PathBuf::from(appdata).join(r"Microsoft\Windows\Start Menu\Programs\Colmillo.lnk"));
    }
    crate::log::device(format!("Migración: Colmillo cerrada; tareas quitadas: {}", if removed.is_empty() { "ninguna".to_string() } else { removed.join(", ") }));
}

/// Dialogo "Abrir" de Windows. `filter`: pares "nombre\0patrones\0" terminados en "\0".
pub fn pick_file(filter: &str) -> Option<String> {
    use windows::Win32::UI::Controls::Dialogs::{GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OPENFILENAMEW};
    let f: Vec<u16> = filter.encode_utf16().chain(std::iter::once(0)).collect();
    let mut buf = vec![0u16; 1024];
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        lpstrFilter: PCWSTR(f.as_ptr()),
        lpstrFile: windows::core::PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        Flags: OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    unsafe { GetOpenFileNameW(&mut ofn).as_bool().then(|| crate::util::from_wide(&buf)) }
}
