//! Teclado y mouse: tabla VK <-> HID, SendInput, macros (reproducir y grabar), las acciones
//! por software de los botones del Cobra (el boton manda F13-F24 y un hook la cambia por el
//! macro o el programa) y el atajo global Ctrl+Shift+O del overlay.
//! Todo corre en un hilo "entrada" con su bucle de mensajes: los hooks de bajo nivel reciben
//! los eventos por el bucle del hilo que los instalo.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::settings::{ActionKind, ButtonAction, Macro, MacroStep, PlaybackMode, StepKind};

/// Marca de las entradas que manda Control (los hooks las ignoran).
const SIGNATURE: usize = 0x0C0B7A;
const MSG_REFRESH: u32 = WM_APP + 1;
const HOTKEY_OVERLAY: i32 = 1;

// ---------- Teclas ----------

fn vk_hid_table() -> Vec<(u16, u8)> {
    let mut m = Vec::new();
    for i in 0..26u16 {
        m.push((0x41 + i, 0x04 + i as u8));
    }
    for i in 1..=9u16 {
        m.push((0x30 + i, 0x1D + i as u8));
    }
    m.push((0x30, 0x27));
    for i in 0..12u16 {
        m.push((0x70 + i, 0x3A + i as u8));
        m.push((0x7C + i, 0x68 + i as u8));
    }
    for i in 1..=9u16 {
        m.push((0x60 + i, 0x58 + i as u8));
    }
    let vk: [u16; 39] = [
        0x0D, 0x1B, 0x08, 0x09, 0x20, 0xBD, 0xBB, 0xDB, 0xDD, 0xDC, 0xBA, 0xDE, 0xC0, 0xBC, 0xBE, 0xBF, 0x14, 0x2C, 0x91,
        0x13, 0x2D, 0x24, 0x21, 0x2E, 0x23, 0x22, 0x27, 0x25, 0x28, 0x26, 0x90, 0x6F, 0x6A, 0x6D, 0x6B, 0x60, 0x6E, 0xE2,
        0x5D,
    ];
    let hid: [u8; 39] = [
        0x28, 0x29, 0x2A, 0x2B, 0x2C, 0x2D, 0x2E, 0x2F, 0x30, 0x31, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x46, 0x47,
        0x48, 0x49, 0x4A, 0x4B, 0x4C, 0x4D, 0x4E, 0x4F, 0x50, 0x51, 0x52, 0x53, 0x54, 0x55, 0x56, 0x57, 0x62, 0x63, 0x64,
        0x65,
    ];
    for i in 0..vk.len() {
        m.push((vk[i], hid[i]));
    }
    m
}

pub fn vk_to_hid(vk: u16) -> Option<u8> {
    vk_hid_table().into_iter().find(|(v, _)| *v == vk).map(|(_, h)| h)
}

pub fn hid_to_vk(hid: u8) -> u16 {
    vk_hid_table().into_iter().find(|(_, h)| *h == hid).map(|(v, _)| v).unwrap_or(0)
}

/// Bit de modificador USB si la tecla es Ctrl/Shift/Alt/Win.
pub fn modifier_bit(vk: u16) -> u8 {
    match vk {
        0x11 | 0xA2 => 0x01,
        0xA3 => 0x10,
        0x10 | 0xA0 => 0x02,
        0xA1 => 0x20,
        0x12 | 0xA4 => 0x04,
        0xA5 => 0x40,
        0x5B => 0x08,
        0x5C => 0x80,
        _ => 0,
    }
}

pub fn key_name(vk: u16) -> String {
    match vk {
        0x41..=0x5A | 0x30..=0x39 => ((vk as u8) as char).to_string(),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        0x60..=0x69 => format!("Num {}", vk - 0x60),
        0x0D => "Enter".into(),
        0x1B => "Esc".into(),
        0x08 => "Retroceso".into(),
        0x09 => "Tab".into(),
        0x20 => "Espacio".into(),
        0x14 => "Bloq Mayús".into(),
        0x2C => "Impr Pant".into(),
        0x91 => "Bloq Despl".into(),
        0x13 => "Pausa".into(),
        0x2D => "Insert".into(),
        0x2E => "Supr".into(),
        0x24 => "Inicio".into(),
        0x23 => "Fin".into(),
        0x21 => "Re Pág".into(),
        0x22 => "Av Pág".into(),
        0x25 => "←".into(),
        0x26 => "↑".into(),
        0x27 => "→".into(),
        0x28 => "↓".into(),
        0x10 | 0xA0 => "Shift".into(),
        0xA1 => "Shift der".into(),
        0x11 | 0xA2 => "Ctrl".into(),
        0xA3 => "Ctrl der".into(),
        0x12 | 0xA4 => "Alt".into(),
        0xA5 => "AltGr".into(),
        0x5B | 0x5C => "Win".into(),
        0x5D => "Menú".into(),
        0x90 => "Bloq Num".into(),
        0x6A => "Num *".into(),
        0x6B => "Num +".into(),
        0x6D => "Num -".into(),
        0x6E => "Num .".into(),
        0x6F => "Num /".into(),
        0xBA => ";".into(),
        0xBB => "+".into(),
        0xBC => ",".into(),
        0xBD => "-".into(),
        0xBE => ".".into(),
        0xBF => "/".into(),
        0xC0 => "`".into(),
        0xDB => "[".into(),
        0xDC => "\\".into(),
        0xDD => "]".into(),
        0xDE => "'".into(),
        0xE2 => "<".into(),
        0xAD => "Silenciar".into(),
        0xAE => "Vol -".into(),
        0xAF => "Vol +".into(),
        0xB0 => "Siguiente".into(),
        0xB1 => "Anterior".into(),
        0xB3 => "Reproducir".into(),
        _ => format!("Tecla 0x{vk:02X}"),
    }
}

pub fn combo(modifiers: u8, hid: u8) -> String {
    let mut parts = Vec::new();
    if modifiers & 0x11 != 0 {
        parts.push("Ctrl".to_string());
    }
    if modifiers & 0x22 != 0 {
        parts.push("Shift".to_string());
    }
    if modifiers & 0x44 != 0 {
        parts.push("Alt".to_string());
    }
    if modifiers & 0x88 != 0 {
        parts.push("Win".to_string());
    }
    if hid != 0 {
        parts.push(key_name(hid_to_vk(hid)));
    }
    if parts.is_empty() {
        "Sin tecla".into()
    } else {
        parts.join(" + ")
    }
}

// ---------- SendInput ----------

fn is_extended(vk: u16) -> bool {
    matches!(vk, 0x21..=0x28 | 0x2D | 0x2E | 0x5B | 0x5C | 0x5D | 0x6F | 0x90 | 0xA3 | 0xA5 | 0x2C)
}

fn key_input(vk: u16, up: bool) -> INPUT {
    let mut flags = if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) };
    if is_extended(vk) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) } as u16;
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: SIGNATURE },
        },
    }
}

fn unicode_input(c: u16, up: bool) -> INPUT {
    let flags = KEYEVENTF_UNICODE | if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) };
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(0), wScan: c, dwFlags: flags, time: 0, dwExtraInfo: SIGNATURE } },
    }
}

fn mouse_input(button: i32, up: bool) -> INPUT {
    let (flags, data) = match button {
        1 => (if up { MOUSEEVENTF_LEFTUP } else { MOUSEEVENTF_LEFTDOWN }, 0),
        2 => (if up { MOUSEEVENTF_RIGHTUP } else { MOUSEEVENTF_RIGHTDOWN }, 0),
        3 => (if up { MOUSEEVENTF_MIDDLEUP } else { MOUSEEVENTF_MIDDLEDOWN }, 0),
        4 => (if up { MOUSEEVENTF_XUP } else { MOUSEEVENTF_XDOWN }, 1),
        _ => (if up { MOUSEEVENTF_XUP } else { MOUSEEVENTF_XDOWN }, 2),
    };
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: data, dwFlags: flags, time: 0, dwExtraInfo: SIGNATURE },
        },
    }
}

fn wheel_input(notches: i32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: (notches * 120) as u32, dwFlags: MOUSEEVENTF_WHEEL, time: 0, dwExtraInfo: SIGNATURE },
        },
    }
}

fn send(inputs: &[INPUT]) {
    unsafe {
        SendInput(inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

// ---------- Reproductor de macros ----------

/// Reproduce un macro con SendInput en un hilo propio. Se puede cancelar.
pub struct Player {
    stop: Mutex<bool>,
    cv: Condvar,
    running: AtomicBool,
}

impl Player {
    pub fn start(m: Macro, looped: bool) -> Arc<Player> {
        let p = Arc::new(Player { stop: Mutex::new(false), cv: Condvar::new(), running: AtomicBool::new(true) });
        let me = p.clone();
        crate::util::spawn("macro", move || me.run(&m, looped));
        p
    }

    pub fn running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    pub fn stop(&self) {
        *self.stop.lock().unwrap() = true;
        self.cv.notify_all();
    }

    fn stopped(&self) -> bool {
        *self.stop.lock().unwrap()
    }

    /// Espera `ms` o hasta que lo detengan.
    fn wait(&self, ms: u64) {
        let g = self.stop.lock().unwrap();
        let _ = self.cv.wait_timeout_while(g, std::time::Duration::from_millis(ms), |s| !*s);
    }

    fn run(&self, m: &Macro, looped: bool) {
        let mut keys: HashSet<u16> = HashSet::new();
        let mut buttons: HashSet<i32> = HashSet::new();
        let times = if m.mode == PlaybackMode::Repeat { m.repeat_count.max(1) } else { 1 };
        loop {
            for _ in 0..times {
                for step in &m.steps {
                    if self.stopped() {
                        break;
                    }
                    self.play(step, &mut keys, &mut buttons);
                }
                if self.stopped() {
                    break;
                }
            }
            if !looped || self.stopped() {
                break;
            }
            // Un macro sin demoras en bucle saturaria la cola de entrada.
            self.wait(15);
        }
        // Nunca dejar una tecla o un boton "pegado" si el macro se corto a mitad.
        for vk in keys {
            send(&[key_input(vk, true)]);
        }
        for b in buttons {
            send(&[mouse_input(b, true)]);
        }
        self.running.store(false, Ordering::SeqCst);
    }

    fn play(&self, s: &MacroStep, keys: &mut HashSet<u16>, buttons: &mut HashSet<i32>) {
        match s.kind {
            StepKind::KeyDown => {
                send(&[key_input(s.vk, false)]);
                keys.insert(s.vk);
            }
            StepKind::KeyUp => {
                send(&[key_input(s.vk, true)]);
                keys.remove(&s.vk);
            }
            StepKind::MouseDown => {
                send(&[mouse_input(s.button, false)]);
                buttons.insert(s.button);
            }
            StepKind::MouseUp => {
                send(&[mouse_input(s.button, true)]);
                buttons.remove(&s.button);
            }
            StepKind::Wheel => send(&[wheel_input(s.button)]),
            StepKind::Delay => self.wait(s.delay_ms.max(0) as u64),
            StepKind::Text => {
                for c in s.text.as_deref().unwrap_or("").encode_utf16() {
                    send(&[unicode_input(c, false), unicode_input(c, true)]);
                }
            }
        }
    }
}

// ---------- Estado de los hooks ----------

#[derive(Default)]
struct Recording {
    steps: Vec<MacroStep>,
    delays: bool,
    mouse: bool,
    down: HashSet<u32>,
    last: Option<Instant>,
    start: Option<Instant>,
}

#[derive(Default)]
struct State {
    /// VK (F13-F24) -> accion.
    bindings: HashMap<u32, ButtonAction>,
    macros: Vec<Macro>,
    held: HashSet<u32>,
    running: HashMap<u32, Arc<Player>>,
    recording: Option<Recording>,
    kb_hook: Option<HHOOK>,
    ms_hook: Option<HHOOK>,
}

unsafe impl Send for State {}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static THREAD: AtomicU32 = AtomicU32::new(0);
static OVERLAY_TOGGLE: Mutex<Option<Box<dyn Fn() + Send>>> = Mutex::new(None);
static RECORD_CHANGED: Mutex<Option<Box<dyn Fn() + Send>>> = Mutex::new(None);

fn with_state<T>(f: impl FnOnce(&mut State) -> T) -> T {
    let mut g = STATE.lock().unwrap();
    f(g.get_or_insert_with(State::default))
}

/// Arranca el hilo de entrada (una vez) con el atajo del overlay.
pub fn start(overlay_toggle: Box<dyn Fn() + Send>) {
    *OVERLAY_TOGGLE.lock().unwrap() = Some(overlay_toggle);
    if THREAD.load(Ordering::SeqCst) != 0 {
        return;
    }
    crate::util::spawn("entrada", || unsafe {
        THREAD.store(GetCurrentThreadId(), Ordering::SeqCst);
        // Ctrl+Shift+O muestra u oculta el overlay.
        let _ = RegisterHotKey(None, HOTKEY_OVERLAY, MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT, 'O' as u32);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.message == WM_HOTKEY && msg.wParam.0 as i32 == HOTKEY_OVERLAY {
                if let Some(f) = OVERLAY_TOGGLE.lock().unwrap().as_ref() {
                    f();
                }
            } else if msg.message == MSG_REFRESH {
                refresh_hooks();
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    });
    // Espera a que el hilo exista para que los PostThreadMessage lleguen.
    for _ in 0..100 {
        if THREAD.load(Ordering::SeqCst) != 0 {
            break;
        }
        crate::util::sleep_ms(5);
    }
}

fn post_refresh() {
    let t = THREAD.load(Ordering::SeqCst);
    if t != 0 {
        unsafe {
            let _ = PostThreadMessageW(t, MSG_REFRESH, WPARAM(0), LPARAM(0));
        }
    }
}

/// Instala o quita los hooks segun haga falta. Corre en el hilo de entrada.
fn refresh_hooks() {
    with_state(|s| unsafe {
        let module = GetModuleHandleW(None).ok();
        let need_kb = !s.bindings.is_empty() || s.recording.is_some();
        let need_ms = s.recording.as_ref().map(|r| r.mouse).unwrap_or(false);
        if need_kb && s.kb_hook.is_none() {
            s.kb_hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(kb_proc), module.map(|m| m.into()), 0).ok();
        } else if !need_kb {
            if let Some(h) = s.kb_hook.take() {
                let _ = UnhookWindowsHookEx(h);
            }
        }
        if need_ms && s.ms_hook.is_none() {
            s.ms_hook = SetWindowsHookExW(WH_MOUSE_LL, Some(ms_proc), module.map(|m| m.into()), 0).ok();
        } else if !need_ms {
            if let Some(h) = s.ms_hook.take() {
                let _ = UnhookWindowsHookEx(h);
            }
        }
    });
}

/// Actualiza las acciones por software. `bindings`: uso HID (0x68-0x73) -> accion.
pub fn set_bindings(bindings: Vec<(u8, ButtonAction)>, macros: Vec<Macro>) {
    with_state(|s| {
        for p in s.running.values() {
            p.stop();
        }
        s.running.clear();
        s.held.clear();
        s.macros = macros;
        // Uso HID F13 (0x68) -> VK_F13 (0x7C): los dos rangos son contiguos.
        s.bindings = bindings.into_iter().map(|(u, a)| (0x7C + (u - crate::razer::FIRST_SOFTWARE_KEY) as u32, a)).collect();
    });
    post_refresh();
}

fn launch(path: Option<String>) {
    let Some(path) = path.filter(|p| !p.trim().is_empty()) else { return };
    // Fuera del hilo del hook: si tarda, Windows desinstala los hooks lentos.
    crate::util::spawn("abrir", move || crate::system::open(&path));
}

fn pressed(s: &mut State, vk: u32, action: &ButtonAction) {
    if action.kind == ActionKind::Launch {
        launch(action.launch_path.clone());
        return;
    }
    let Some(m) = action.macro_id.as_ref().and_then(|id| s.macros.iter().find(|m| &m.id == id)).cloned() else { return };
    if let Some(cur) = s.running.remove(&vk) {
        if cur.running() {
            cur.stop();
            // En Toggle, la segunda pulsacion solo detiene.
            if m.mode == PlaybackMode::Toggle {
                return;
            }
        }
    }
    let looped = matches!(m.mode, PlaybackMode::WhileHeld | PlaybackMode::Toggle);
    s.running.insert(vk, Player::start(m, looped));
}

fn released(s: &mut State, vk: u32, action: &ButtonAction) {
    let Some(m) = action.macro_id.as_ref().and_then(|id| s.macros.iter().find(|m| &m.id == id)) else { return };
    if m.mode == PlaybackMode::WhileHeld {
        if let Some(p) = s.running.remove(&vk) {
            p.stop();
        }
    }
}

fn record(r: &mut Recording, step: MacroStep) {
    let now = Instant::now();
    if r.delays && !r.steps.is_empty() {
        if let Some(last) = r.last {
            let ms = now.duration_since(last).as_millis() as i32;
            if ms > 0 {
                r.steps.push(MacroStep { kind: StepKind::Delay, delay_ms: ms, ..Default::default() });
            }
        }
    }
    r.last = Some(now);
    r.steps.push(step);
}

fn notify_recording() {
    if let Some(f) = RECORD_CHANGED.lock().unwrap().as_ref() {
        f();
    }
}

unsafe extern "system" fn kb_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let info = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
        let msg = wparam.0 as u32;
        let down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
        let up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
        let mut swallow = false;
        let mut changed = false;
        if let Ok(mut g) = STATE.try_lock() {
            if let Some(s) = g.as_mut() {
                if info.dwExtraInfo != SIGNATURE {
                    if let Some(action) = s.bindings.get(&info.vkCode).cloned() {
                        if down && s.held.insert(info.vkCode) {
                            pressed(s, info.vkCode, &action);
                        } else if up {
                            s.held.remove(&info.vkCode);
                            released(s, info.vkCode, &action);
                        }
                        // Tragada: la F13+ nunca llega a las aplicaciones.
                        swallow = true;
                    }
                }
                if !swallow && info.flags.0 & LLKHF_INJECTED.0 == 0 {
                    if let Some(r) = s.recording.as_mut() {
                        if down && r.down.insert(info.vkCode) {
                            record(r, MacroStep { kind: StepKind::KeyDown, vk: info.vkCode as u16, ..Default::default() });
                            changed = true;
                        } else if up && r.down.remove(&info.vkCode) {
                            record(r, MacroStep { kind: StepKind::KeyUp, vk: info.vkCode as u16, ..Default::default() });
                            changed = true;
                        }
                    }
                }
            }
        }
        if changed {
            notify_recording();
        }
        if swallow {
            return LRESULT(1);
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}

unsafe extern "system" fn ms_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let info = &*(lparam.0 as *const MSLLHOOKSTRUCT);
        if info.flags & LLMHF_INJECTED == 0 {
            let x = if (info.mouseData >> 16) == 1 { 4 } else { 5 };
            let step = match wparam.0 as u32 {
                WM_LBUTTONDOWN => Some((StepKind::MouseDown, 1)),
                WM_LBUTTONUP => Some((StepKind::MouseUp, 1)),
                WM_RBUTTONDOWN => Some((StepKind::MouseDown, 2)),
                WM_RBUTTONUP => Some((StepKind::MouseUp, 2)),
                WM_MBUTTONDOWN => Some((StepKind::MouseDown, 3)),
                WM_MBUTTONUP => Some((StepKind::MouseUp, 3)),
                WM_XBUTTONDOWN => Some((StepKind::MouseDown, x)),
                WM_XBUTTONUP => Some((StepKind::MouseUp, x)),
                WM_MOUSEWHEEL => Some((StepKind::Wheel, ((info.mouseData >> 16) as i16) as i32 / 120)),
                _ => None,
            };
            if let Some((kind, button)) = step {
                let mut changed = false;
                if let Ok(mut g) = STATE.try_lock() {
                    if let Some(r) = g.as_mut().and_then(|s| s.recording.as_mut()) {
                        record(r, MacroStep { kind, button, ..Default::default() });
                        changed = true;
                    }
                }
                if changed {
                    notify_recording();
                }
            }
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}

/// Empieza a grabar teclado (y botones del mouse si `mouse`).
pub fn start_recording(delays: bool, mouse: bool, on_change: Box<dyn Fn() + Send>) {
    *RECORD_CHANGED.lock().unwrap() = Some(on_change);
    with_state(|s| s.recording = Some(Recording { delays, mouse, start: Some(Instant::now()), ..Default::default() }));
    post_refresh();
}

/// Pasos grabados hasta ahora.
pub fn recorded() -> Vec<MacroStep> {
    with_state(|s| s.recording.as_ref().map(|r| r.steps.clone()).unwrap_or_default())
}

pub fn is_recording() -> bool {
    with_state(|s| s.recording.is_some())
}

/// Detiene la grabacion. `trim_stop_click`: quitar el ultimo clic (el de "Detener").
pub fn stop_recording(trim_stop_click: bool) -> Vec<MacroStep> {
    let r = with_state(|s| s.recording.take());
    post_refresh();
    *RECORD_CHANGED.lock().unwrap() = None;
    let Some(r) = r else { return vec![] };
    let mut steps = r.steps;
    if trim_stop_click && r.mouse {
        if let Some(i) = steps.iter().rposition(|s| s.kind == StepKind::MouseDown && s.button == 1) {
            steps.truncate(i);
        }
        while steps.last().map(|s| s.kind == StepKind::Delay).unwrap_or(false) {
            steps.pop();
        }
    }
    steps
}

/// Prueba un macro desde la interfaz (sin boton).
pub fn play_once(m: &Macro) -> Arc<Player> {
    Player::start(m.clone(), false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_tables() {
        assert_eq!(vk_to_hid(0x41), Some(0x04));
        assert_eq!(hid_to_vk(0x68), 0x7C);
        assert_eq!(combo(0x01 | 0x02, 0x04), "Ctrl + Shift + A");
    }
}
