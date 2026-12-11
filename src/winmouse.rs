//! Ajustes de puntero de Windows (como el Panel de control): SystemParametersInfo con
//! SPIF_UPDATEINIFILE | SPIF_SENDCHANGE, y los esquemas de punteros del registro.

use std::ffi::c_void;

use windows::Win32::UI::WindowsAndMessaging::*;

use crate::registry::{self, Hive};

const PERSIST: SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS = SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0x03);

fn get_int(action: SYSTEM_PARAMETERS_INFO_ACTION) -> i32 {
    let mut v = 0i32;
    unsafe {
        let _ = SystemParametersInfoW(action, 0, Some(&mut v as *mut _ as *mut c_void), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
    }
    v
}

fn set_param(action: SYSTEM_PARAMETERS_INFO_ACTION, value: u32) {
    unsafe {
        let _ = SystemParametersInfoW(action, value, None, PERSIST);
    }
}

fn set_ptr(action: SYSTEM_PARAMETERS_INFO_ACTION, value: usize) {
    unsafe {
        let _ = SystemParametersInfoW(action, 0, Some(value as *mut c_void), PERSIST);
    }
}

/// Velocidad del puntero, 1-20 (10 de fabrica).
pub fn pointer_speed() -> i32 {
    get_int(SPI_GETMOUSESPEED)
}
pub fn set_pointer_speed(v: i32) {
    // SPI_SETMOUSESPEED recibe el valor en pvParam.
    set_ptr(SPI_SETMOUSESPEED, v.clamp(1, 20) as usize);
}

/// "Mejorar la precision del puntero" (aceleracion de Windows).
pub fn enhance_precision() -> bool {
    let mut v = [0i32; 3];
    unsafe {
        let _ = SystemParametersInfoW(SPI_GETMOUSE, 0, Some(v.as_mut_ptr() as *mut c_void), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
    }
    v[2] != 0
}
pub fn set_enhance_precision(on: bool) {
    // 6/10/1 son los umbrales del Panel de control.
    let mut v: [i32; 3] = if on { [6, 10, 1] } else { [0, 0, 0] };
    unsafe {
        let _ = SystemParametersInfoW(SPI_SETMOUSE, 0, Some(v.as_mut_ptr() as *mut c_void), PERSIST);
    }
}

/// Lineas por muesca de la rueda. -1 = una pantalla por muesca.
pub fn scroll_lines() -> i32 {
    get_int(SPI_GETWHEELSCROLLLINES)
}
pub fn set_scroll_lines(v: i32) {
    set_param(SPI_SETWHEELSCROLLLINES, if v < 0 { u32::MAX } else { v.clamp(1, 100) as u32 });
}

pub fn scroll_chars() -> i32 {
    get_int(SPI_GETWHEELSCROLLCHARS)
}
pub fn set_scroll_chars(v: i32) {
    set_param(SPI_SETWHEELSCROLLCHARS, v.clamp(1, 100) as u32);
}

/// Tiempo maximo de un doble clic, 200-900 ms.
pub fn double_click_time() -> i32 {
    unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime() as i32 }
}
pub fn set_double_click_time(v: i32) {
    set_param(SPI_SETDOUBLECLICKTIME, v.clamp(200, 900) as u32);
}

/// Intercambiar botones primario y secundario.
pub fn swap_buttons() -> bool {
    unsafe { GetSystemMetrics(SM_SWAPBUTTON) != 0 }
}
pub fn set_swap_buttons(v: bool) {
    set_param(SPI_SETMOUSEBUTTONSWAP, v as u32);
}

/// Mostrar la ubicacion del puntero al apretar Ctrl.
pub fn sonar() -> bool {
    get_int(SPI_GETMOUSESONAR) != 0
}
pub fn set_sonar(v: bool) {
    set_ptr(SPI_SETMOUSESONAR, v as usize);
}

/// Ocultar el puntero mientras se escribe.
pub fn hide_while_typing() -> bool {
    get_int(SPI_GETMOUSEVANISH) != 0
}
pub fn set_hide_while_typing(v: bool) {
    set_ptr(SPI_SETMOUSEVANISH, v as usize);
}

/// Saltar al boton predeterminado de los dialogos.
pub fn snap_to_default() -> bool {
    get_int(SPI_GETSNAPTODEFBUTTON) != 0
}
pub fn set_snap_to_default(v: bool) {
    set_param(SPI_SETSNAPTODEFBUTTON, v as u32);
}

/// Estela del puntero: 0 apagada, 2-7 largo.
pub fn trails() -> i32 {
    get_int(SPI_GETMOUSETRAILS)
}
pub fn set_trails(v: i32) {
    set_param(SPI_SETMOUSETRAILS, if v <= 1 { 0 } else { v.min(7) as u32 });
}

const SPI_GETCURSORBASESIZE: SYSTEM_PARAMETERS_INFO_ACTION = SYSTEM_PARAMETERS_INFO_ACTION(0x2028);
const SPI_SETCURSORBASESIZE: SYSTEM_PARAMETERS_INFO_ACTION = SYSTEM_PARAMETERS_INFO_ACTION(0x2029);

/// Tamano del puntero 1-15, la escala de Configuracion de Windows.
pub fn cursor_size() -> i32 {
    let px = get_int(SPI_GETCURSORBASESIZE);
    if px <= 0 {
        1
    } else {
        ((px - 32) / 16 + 1).clamp(1, 15)
    }
}
pub fn set_cursor_size(v: i32) {
    let v = v.clamp(1, 15);
    // Configuracion escribe el tamano base y el valor de la barra en Accessibility.
    set_ptr(SPI_SETCURSORBASESIZE, (32 + (v - 1) * 16) as usize);
    registry::write_dword(Hive::CurrentUser, r"Software\Microsoft\Accessibility", "CursorSize", v as u32);
}

// ---------- Esquemas de punteros ----------

#[derive(Clone, Debug)]
pub struct CursorScheme {
    pub name: String,
    pub files: Vec<String>,
    pub is_system: bool,
}

/// Orden fijo del valor de esquema en el registro (ver main.cpl).
pub const ROLES: [(&str, &str); 17] = [
    ("Arrow", "Selección normal"),
    ("Help", "Selección de ayuda"),
    ("AppStarting", "Trabajando en segundo plano"),
    ("Wait", "Ocupado"),
    ("Crosshair", "Selección de precisión"),
    ("IBeam", "Selección de texto"),
    ("NWPen", "Escritura a mano"),
    ("No", "No disponible"),
    ("SizeNS", "Cambio de tamaño vertical"),
    ("SizeWE", "Cambio de tamaño horizontal"),
    ("SizeNWSE", "Cambio de tamaño diagonal 1"),
    ("SizeNESW", "Cambio de tamaño diagonal 2"),
    ("SizeAll", "Mover"),
    ("UpArrow", "Selección alternativa"),
    ("Hand", "Selección de vínculo"),
    ("Pin", "Selección de ubicación"),
    ("Person", "Selección de persona"),
];

const USER_CURSORS: &str = r"Control Panel\Cursors";
const USER_SCHEMES: &str = r"Control Panel\Cursors\Schemes";
const SYSTEM_SCHEMES: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Control Panel\Cursors\Schemes";

fn read_schemes(hive: Hive, path: &str, is_system: bool, into: &mut Vec<CursorScheme>) {
    for name in registry::value_names(hive, path) {
        let Some(raw) = registry::read_string(hive, path, &name) else { continue };
        let mut files: Vec<String> = raw.split(',').map(|s| s.to_string()).collect();
        files.resize(ROLES.len(), String::new());
        into.push(CursorScheme { name, files, is_system });
    }
}

pub fn schemes() -> Vec<CursorScheme> {
    let mut list = Vec::new();
    read_schemes(Hive::LocalMachine, SYSTEM_SCHEMES, true, &mut list);
    read_schemes(Hive::CurrentUser, USER_SCHEMES, false, &mut list);
    list.sort_by(|a, b| (!a.is_system).cmp(&!b.is_system).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    list
}

/// Nombre del esquema activo ("" = ninguno).
pub fn current_scheme() -> String {
    registry::read_string(Hive::CurrentUser, USER_CURSORS, "").unwrap_or_default()
}

pub fn current_files() -> Vec<String> {
    ROLES.iter().map(|(k, _)| registry::read_string(Hive::CurrentUser, USER_CURSORS, k).unwrap_or_default()).collect()
}

/// Copia las rutas a HKCU\Control Panel\Cursors y recarga.
pub fn apply_scheme(s: &CursorScheme) {
    for (i, (k, _)) in ROLES.iter().enumerate() {
        registry::write_expand_string(Hive::CurrentUser, USER_CURSORS, k, s.files.get(i).map(|x| x.as_str()).unwrap_or(""));
    }
    registry::write_string(Hive::CurrentUser, USER_CURSORS, "", &s.name);
    // 1 = esquema del sistema, 2 = del usuario (lo lee main.cpl).
    registry::write_dword(Hive::CurrentUser, USER_CURSORS, "Scheme Source", if s.is_system { 1 } else { 2 });
    reload();
}

pub fn save_user_scheme(name: &str, files: &[String]) -> CursorScheme {
    registry::write_expand_string(Hive::CurrentUser, USER_SCHEMES, name, &files.join(","));
    let s = CursorScheme { name: name.to_string(), files: files.to_vec(), is_system: false };
    apply_scheme(&s);
    s
}

pub fn delete_user_scheme(name: &str) {
    registry::delete_value(Hive::CurrentUser, USER_SCHEMES, name);
}

/// Vuelve a los punteros de Windows (Aero), como "Usar predeterminado".
pub fn reset_scheme() {
    let all = schemes();
    if let Some(s) = all
        .iter()
        .find(|s| s.is_system && s.name.to_lowercase().starts_with("windows default"))
        .or_else(|| all.iter().find(|s| s.is_system))
    {
        apply_scheme(s);
    }
}

fn reload() {
    unsafe {
        let _ = SystemParametersInfoW(SPI_SETCURSORS, 0, None, PERSIST);
    }
}

/// Expande %SystemRoot% y otras variables.
pub fn expand(path: &str) -> String {
    use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
    let w = crate::util::wide(path);
    let mut buf = vec![0u16; 1024];
    let n = unsafe { ExpandEnvironmentStringsW(windows::core::PCWSTR(w.as_ptr()), Some(&mut buf)) };
    if n == 0 {
        return path.to_string();
    }
    crate::util::from_wide(&buf)
}

/// Esquema actual guardado como texto (nombre + archivos) para volver despues.
pub fn current_as_text() -> String {
    format!("{}\n{}", current_scheme(), current_files().join(","))
}

pub fn restore_from_text(text: &str) {
    let (name, files) = text.split_once('\n').unwrap_or((text, ""));
    let mut f: Vec<String> = files.split(',').map(|s| s.to_string()).collect();
    f.resize(ROLES.len(), String::new());
    let is_system = schemes().iter().any(|s| s.is_system && s.name == name);
    apply_scheme(&CursorScheme { name: name.to_string(), files: f, is_system });
}
