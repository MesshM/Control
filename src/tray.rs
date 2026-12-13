//! Icono de la bandeja (Shell_NotifyIcon directo) y la ventana oculta que recibe los avisos
//! de Windows: cambios de dispositivos USB, vuelta de la suspension, y los mensajes
//! registrados "Control.Mostrar" / "Control.Cerrar" (se aceptan desde procesos sin elevar con
//! ChangeWindowMessageFilterEx: el instalador y una segunda copia corren sin elevar).

use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};

use windows::core::PCWSTR;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const MSG_TRAY: u32 = WM_APP + 20;
const TIMER_DEVICES: usize = 10;
const MENU_SHOW: usize = 1;
const MENU_OVERLAY: usize = 2;
const MENU_QUIT: usize = 3;
/// "Sin overclock"; los perfiles de overclock van a partir de MENU_OC + 1.
const MENU_OC: usize = 100;

static HWND_TRAY: AtomicIsize = AtomicIsize::new(0);
static MSG_SHOW: AtomicU32 = AtomicU32::new(0);
static MSG_CLOSE: AtomicU32 = AtomicU32::new(0);
static MSG_TEST: AtomicU32 = AtomicU32::new(0);
static MSG_TASKBAR: AtomicU32 = AtomicU32::new(0);

fn register(name: &str) -> u32 {
    let w = crate::util::wide(name);
    unsafe { RegisterWindowMessageW(PCWSTR(w.as_ptr())) }
}

/// Manda un mensaje registrado a todas las ventanas de primer nivel.
pub fn broadcast(name: &str) {
    let m = register(name);
    unsafe {
        let mut r = 0usize;
        let _ = SendMessageTimeoutW(HWND_BROADCAST, m, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 2000, Some(&mut r));
    }
}

fn icon() -> HICON {
    unsafe {
        let inst = GetModuleHandleW(None).unwrap_or_default();
        LoadIconW(Some(inst.into()), PCWSTR(1 as *const u16)).unwrap_or_else(|_| LoadIconW(None, IDI_APPLICATION).unwrap_or_default())
    }
}

fn notify_data(h: HWND) -> NOTIFYICONDATAW {
    let mut nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: h,
        uID: 1,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: MSG_TRAY,
        hIcon: icon(),
        ..Default::default()
    };
    let tip = crate::util::wide("Control");
    nid.szTip[..tip.len()].copy_from_slice(&tip);
    nid
}

fn add_icon(h: HWND) {
    unsafe {
        let nid = notify_data(h);
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);
    }
}

/// Cambia el texto del icono (estado de los dispositivos).
pub fn set_tip(text: &str) {
    let h = HWND(HWND_TRAY.load(Ordering::SeqCst) as *mut _);
    if h.0.is_null() {
        return;
    }
    let mut nid = notify_data(h);
    nid.uFlags = NIF_TIP;
    let t = crate::util::wide(&text.chars().take(120).collect::<String>());
    nid.szTip = [0; 128];
    nid.szTip[..t.len().min(127)].copy_from_slice(&t[..t.len().min(127)]);
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

/// Globo del icono de la bandeja (notificacion de Windows).
pub fn balloon(title: &str, text: &str) {
    let h = HWND(HWND_TRAY.load(Ordering::SeqCst) as *mut _);
    if h.0.is_null() {
        return;
    }
    let mut nid = notify_data(h);
    nid.uFlags = NIF_INFO;
    nid.dwInfoFlags = NIIF_INFO;
    let t = crate::util::wide(&title.chars().take(60).collect::<String>());
    nid.szInfoTitle[..t.len().min(63)].copy_from_slice(&t[..t.len().min(63)]);
    let b = crate::util::wide(&text.chars().take(250).collect::<String>());
    nid.szInfo[..b.len().min(255)].copy_from_slice(&b[..b.len().min(255)]);
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

pub fn remove() {
    let h = HWND(HWND_TRAY.load(Ordering::SeqCst) as *mut _);
    if h.0.is_null() {
        return;
    }
    unsafe {
        let nid = notify_data(h);
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

fn menu(h: HWND) {
    let Some(app) = crate::app::get() else { return };
    unsafe {
        let Ok(m) = CreatePopupMenu() else { return };
        let show = crate::util::wide("Abrir Control");
        let overlay = crate::util::wide(if app.overlay_profile().overlay { "Ocultar métricas (Ctrl+Shift+O)" } else { "Mostrar métricas (Ctrl+Shift+O)" });
        let quit = crate::util::wide("Salir");
        let _ = AppendMenuW(m, MF_STRING, MENU_SHOW, PCWSTR(show.as_ptr()));
        let _ = AppendMenuW(m, MF_STRING, MENU_OVERLAY, PCWSTR(overlay.as_ptr()));
        // Perfiles de overclock de la grafica, con una marca en el puesto.
        let (profiles, active) = {
            let s = app.shared.settings();
            (s.gpu_oc_profiles.iter().map(|p| p.name.clone()).collect::<Vec<_>>(), s.gpu_oc_active.clone())
        };
        let mut texts: Vec<Vec<u16>> = Vec::new();
        if let Ok(sub) = CreatePopupMenu() {
            let checked = |on: bool| if on { MF_STRING | MF_CHECKED } else { MF_STRING };
            texts.push(crate::util::wide("Sin overclock"));
            let _ = AppendMenuW(sub, checked(active.is_none()), MENU_OC, PCWSTR(texts.last().unwrap().as_ptr()));
            for (i, name) in profiles.iter().enumerate() {
                texts.push(crate::util::wide(name));
                let _ = AppendMenuW(sub, checked(active.as_deref() == Some(name.as_str())), MENU_OC + 1 + i, PCWSTR(texts.last().unwrap().as_ptr()));
            }
            texts.push(crate::util::wide("Overclock de la gráfica"));
            let _ = AppendMenuW(m, MF_POPUP, sub.0 as usize, PCWSTR(texts.last().unwrap().as_ptr()));
        }
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(m, MF_STRING, MENU_QUIT, PCWSTR(quit.as_ptr()));
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        // Sin esto el menu no se cierra al hacer clic afuera.
        let _ = SetForegroundWindow(h);
        let cmd = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, Some(0), h, None);
        let _ = DestroyMenu(m);
        match cmd.0 as usize {
            MENU_SHOW => app.show_window(),
            MENU_OVERLAY => crate::overlay::toggle(),
            MENU_QUIT => app.quit(),
            n if (MENU_OC..=MENU_OC + profiles.len()).contains(&n) => {
                let target = (n > MENU_OC).then(|| profiles[n - MENU_OC - 1].clone());
                let gpu = app.gpu.clone();
                crate::util::spawn("grafica-bandeja", move || {
                    let what = target.clone().unwrap_or_else(|| "Sin overclock".into());
                    match gpu.apply_oc_profile(target.as_deref()) {
                        Some(e) => balloon("Control", &format!("{what}: {e}")),
                        None => balloon("Control", &format!("Gráfica: {what}")),
                    }
                });
            }
            _ => {}
        }
    }
}

unsafe extern "system" fn wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if m != 0 && m == MSG_SHOW.load(Ordering::Relaxed) {
        if let Some(app) = crate::app::get() {
            app.show_window();
        }
        return LRESULT(0);
    }
    if m != 0 && m == MSG_CLOSE.load(Ordering::Relaxed) {
        if let Some(app) = crate::app::get() {
            app.quit();
        }
        return LRESULT(0);
    }
    if m != 0 && m == MSG_TEST.load(Ordering::Relaxed) {
        crate::util::spawn("prueba", crate::app::run_requested_test);
        return LRESULT(0);
    }
    if m != 0 && m == MSG_TASKBAR.load(Ordering::Relaxed) {
        // El Explorador se reinicio: el icono se vuelve a poner.
        add_icon(h);
        return LRESULT(0);
    }
    match m {
        MSG_TRAY => {
            match (l.0 as u32) & 0xFFFF {
                WM_LBUTTONUP => {
                    if let Some(app) = crate::app::get() {
                        app.show_window();
                    }
                }
                WM_RBUTTONUP => menu(h),
                _ => {}
            }
            LRESULT(0)
        }
        WM_DEVICECHANGE => {
            // Al enchufar algo llegan varios avisos seguidos: se espera a que se calme.
            let _ = SetTimer(Some(h), TIMER_DEVICES, 900, None);
            LRESULT(1)
        }
        WM_TIMER if w.0 == TIMER_DEVICES => {
            let _ = KillTimer(Some(h), TIMER_DEVICES);
            if let Some(app) = crate::app::get() {
                app.devices_changed();
            }
            LRESULT(0)
        }
        WM_POWERBROADCAST => {
            if w.0 as u32 == PBT_APMRESUMEAUTOMATIC {
                if let Some(app) = crate::app::get() {
                    app.resumed();
                }
            }
            LRESULT(1)
        }
        _ => DefWindowProcW(h, m, w, l),
    }
}

/// Crea el icono y la ventana de avisos en su propio hilo.
pub fn start() {
    MSG_SHOW.store(register("Control.Mostrar"), Ordering::SeqCst);
    MSG_CLOSE.store(register("Control.Cerrar"), Ordering::SeqCst);
    MSG_TEST.store(register("Control.Probar"), Ordering::SeqCst);
    MSG_TASKBAR.store(register("TaskbarCreated"), Ordering::SeqCst);
    crate::util::spawn("bandeja", || unsafe {
        let inst = GetModuleHandleW(None).unwrap_or_default();
        let class = crate::util::wide("Control.Bandeja");
        let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: inst.into(), lpszClassName: PCWSTR(class.as_ptr()), ..Default::default() };
        RegisterClassW(&wc);
        // Ventana de primer nivel oculta (no "message-only": esas no reciben difusiones).
        let Ok(h) = CreateWindowExW(WINDOW_EX_STYLE(0), PCWSTR(class.as_ptr()), PCWSTR(class.as_ptr()), WS_OVERLAPPED, 0, 0, 0, 0, None, None, Some(inst.into()), None) else {
            return;
        };
        HWND_TRAY.store(h.0 as isize, Ordering::SeqCst);
        for m in [MSG_SHOW.load(Ordering::SeqCst), MSG_CLOSE.load(Ordering::SeqCst), MSG_TEST.load(Ordering::SeqCst), MSG_TASKBAR.load(Ordering::SeqCst)] {
            let _ = ChangeWindowMessageFilterEx(h, m, MSGFLT_ALLOW, None);
        }
        add_icon(h);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    });
}
