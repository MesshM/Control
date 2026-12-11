//! Ventanas transparentes encima de todo, sin foco y que no reciben el mouse: el overlay de
//! metricas (como RivaTuner, pero sin inyectar nada en el juego: seguro con antitrampas) y el
//! aviso de DPI. Viven en su propio hilo con bucle de mensajes y se pintan con
//! UpdateLayeredWindow a partir de un mapa de bits de tiny-skia.

use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
use std::sync::Mutex;

use tiny_skia::Pixmap;
use windows::core::PCWSTR;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::*;

const MSG_OVERLAY: u32 = WM_APP + 10;
const MSG_TOAST: u32 = WM_APP + 11;
const TIMER_TOAST: usize = 1;
const TIMER_TOPMOST: usize = 2;

static THREAD: AtomicU32 = AtomicU32::new(0);
static OVERLAY: AtomicIsize = AtomicIsize::new(0);
static TOAST: AtomicIsize = AtomicIsize::new(0);
static TOAST_DATA: Mutex<(i32, usize, usize)> = Mutex::new((0, 0, 0));

unsafe extern "system" fn wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_TIMER if w.0 == TIMER_TOAST => {
            let _ = KillTimer(Some(h), TIMER_TOAST);
            let _ = ShowWindow(h, SW_HIDE);
            LRESULT(0)
        }
        WM_TIMER if w.0 == TIMER_TOPMOST => {
            // Un juego en pantalla completa sin bordes puede quedar encima: se reafirma.
            if IsWindowVisible(h).as_bool() {
                let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(h, m, w, l),
    }
}

fn hwnd(a: &AtomicIsize) -> HWND {
    HWND(a.load(Ordering::SeqCst) as *mut _)
}

/// Arranca el hilo de las ventanas transparentes.
pub fn start() {
    if THREAD.load(Ordering::SeqCst) != 0 {
        return;
    }
    crate::util::spawn("capas", || unsafe {
        THREAD.store(GetCurrentThreadId(), Ordering::SeqCst);
        let inst = GetModuleHandleW(None).unwrap_or_default();
        let class = crate::util::wide("Control.Capa");
        let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: inst.into(), lpszClassName: PCWSTR(class.as_ptr()), ..Default::default() };
        RegisterClassW(&wc);
        let ex = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        for (slot, title) in [(&OVERLAY, "Control · métricas"), (&TOAST, "Control · DPI")] {
            let t = crate::util::wide(title);
            if let Ok(h) = CreateWindowExW(ex, PCWSTR(class.as_ptr()), PCWSTR(t.as_ptr()), WS_POPUP, 0, 0, 1, 1, None, None, Some(inst.into()), None) {
                slot.store(h.0 as isize, Ordering::SeqCst);
            }
        }
        let _ = SetTimer(Some(hwnd(&OVERLAY)), TIMER_TOPMOST, 2000, None);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            match msg.message {
                MSG_OVERLAY => paint_overlay(),
                MSG_TOAST => paint_toast(),
                _ => {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }
    });
    for _ in 0..100 {
        if OVERLAY.load(Ordering::SeqCst) != 0 {
            break;
        }
        crate::util::sleep_ms(5);
    }
}

fn post(msg: u32) {
    let t = THREAD.load(Ordering::SeqCst);
    if t != 0 {
        unsafe {
            let _ = PostThreadMessageW(t, msg, WPARAM(0), LPARAM(0));
        }
    }
}

/// Vuelve a dibujar el overlay con la ultima lectura.
pub fn refresh_overlay() {
    post(MSG_OVERLAY);
}

/// Muestra el aviso de DPI 1,5 s abajo a la derecha.
pub fn toast(dpi: i32, stage: usize, stages: usize) {
    *TOAST_DATA.lock().unwrap() = (dpi, stage, stages);
    post(MSG_TOAST);
}

/// Monitores en orden (el principal primero).
pub fn monitors() -> Vec<(HMONITOR, RECT, bool)> {
    unsafe extern "system" fn cb(m: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> windows::core::BOOL {
        let v = &mut *(data.0 as *mut Vec<(HMONITOR, RECT, bool)>);
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(m, &mut info).as_bool() {
            v.push((m, info.rcMonitor, info.dwFlags & MONITORINFOF_PRIMARY != 0));
        }
        windows::core::BOOL(1)
    }
    let mut v: Vec<(HMONITOR, RECT, bool)> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(cb), LPARAM(&mut v as *mut _ as isize));
    }
    v.sort_by_key(|(_, r, p)| (!*p, r.left, r.top));
    v
}

fn scale_of(m: HMONITOR) -> f32 {
    let (mut x, mut y) = (96u32, 96u32);
    unsafe {
        let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y);
    }
    x as f32 / 96.0
}

/// Pone el mapa de bits en la ventana (premultiplicado, BGRA).
unsafe fn present(h: HWND, pm: &Pixmap, x: i32, y: i32) {
    let (w, ht) = (pm.width() as i32, pm.height() as i32);
    let screen = GetDC(None);
    let mem = CreateCompatibleDC(Some(screen));
    let bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -ht,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
    if let Ok(dib) = CreateDIBSection(Some(mem), &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
        let dst = std::slice::from_raw_parts_mut(bits as *mut u8, (w * ht * 4) as usize);
        for (d, s) in dst.chunks_exact_mut(4).zip(pm.data().chunks_exact(4)) {
            d[0] = s[2];
            d[1] = s[1];
            d[2] = s[0];
            d[3] = s[3];
        }
        let old = SelectObject(mem, dib.into());
        let pos = POINT { x, y };
        let size = SIZE { cx: w, cy: ht };
        let src = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
        let _ = UpdateLayeredWindow(h, Some(screen), Some(&pos), Some(&size), Some(mem), Some(&src), COLORREF(0), Some(&blend), ULW_ALPHA);
        SelectObject(mem, old);
        let _ = DeleteObject(dib.into());
    }
    let _ = DeleteDC(mem);
    ReleaseDC(None, screen);
}

fn paint_overlay() {
    let h = hwnd(&OVERLAY);
    if h.0.is_null() {
        return;
    }
    let Some(app) = crate::app::get() else { return };
    let p = app.overlay_profile();
    let snapshot = app.metrics.last();
    let in_game = app.games.active().is_some() || snapshot.as_ref().and_then(|s| s.frames.as_ref()).is_some();
    let visible = p.overlay && (!p.only_in_games || in_game);
    unsafe {
        if !visible || snapshot.is_none() {
            let _ = ShowWindow(h, SW_HIDE);
            return;
        }
        let mons = monitors();
        let Some((m, r, _)) = mons.get(p.monitor.max(0) as usize).or_else(|| mons.first()).copied() else { return };
        let scale = scale_of(m);
        let Some(pm) = crate::render::overlay(snapshot.as_ref().unwrap(), &p, scale) else {
            let _ = ShowWindow(h, SW_HIDE);
            return;
        };
        let (w, ht) = (pm.width() as i32, pm.height() as i32);
        let ox = (p.offset_x as f32 * scale) as i32;
        let oy = (p.offset_y as f32 * scale) as i32;
        let x = match p.corner.as_str() {
            c if c.ends_with("der") => r.right - w - ox,
            c if c.ends_with("centro") => (r.left + r.right - w) / 2,
            _ => r.left + ox,
        };
        let y = if p.corner.starts_with("abajo") { r.bottom - ht - oy } else { r.top + oy };
        present(h, &pm, x, y);
        if !IsWindowVisible(h).as_bool() {
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        }
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
}

fn paint_toast() {
    let h = hwnd(&TOAST);
    if h.0.is_null() {
        return;
    }
    let (dpi, stage, stages) = *TOAST_DATA.lock().unwrap();
    unsafe {
        // Abajo a la derecha del monitor donde esta el puntero, sobre la barra de tareas.
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let m = MonitorFromPoint(pt, MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(m, &mut info);
        let scale = scale_of(m);
        let Some(pm) = crate::render::dpi_toast(dpi, stage, stages, scale) else { return };
        let r = info.rcWork;
        let margin = (20.0 * scale) as i32;
        present(h, &pm, r.right - pm.width() as i32 - margin, r.bottom - pm.height() as i32 - margin);
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        let _ = SetTimer(Some(h), TIMER_TOAST, 1500, None);
    }
}
