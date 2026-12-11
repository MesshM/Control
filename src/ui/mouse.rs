//! Paginas del mouse: rendimiento (DPI y sondeo), botones, macros y puntero de Windows.

use egui::{RichText, Ui};

use super::widgets::{self, card, hint, row, segmented};
use super::{notify, ControlApp};
use crate::input;
use crate::settings::{ActionKind, ButtonAction, DeviceProfile, Macro, MacroStep, PlaybackMode, StepKind};
use crate::winmouse as wm;

#[derive(Default)]
pub struct State {
    hypershift: bool,
    editing: Option<u8>,
    capturing: bool,
    macro_sel: Option<String>,
    rec_delays: bool,
    rec_mouse: bool,
    pointer: Option<PointerState>,
    new_scheme_name: String,
}

#[derive(Clone)]
struct PointerState {
    speed: i32,
    precision: bool,
    scroll: i32,
    scroll_chars: i32,
    double: i32,
    swap: bool,
    sonar: bool,
    vanish: bool,
    snap: bool,
    trails: i32,
    size: i32,
    scheme: String,
    schemes: Vec<wm::CursorScheme>,
}

impl PointerState {
    fn read() -> Self {
        PointerState {
            speed: wm::pointer_speed(),
            precision: wm::enhance_precision(),
            scroll: wm::scroll_lines(),
            scroll_chars: wm::scroll_chars(),
            double: wm::double_click_time(),
            swap: wm::swap_buttons(),
            sonar: wm::sonar(),
            vanish: wm::hide_while_typing(),
            snap: wm::snap_to_default(),
            trails: wm::trails(),
            size: wm::cursor_size(),
            scheme: wm::current_scheme(),
            schemes: wm::schemes(),
        }
    }
}

pub fn performance(c: &mut ControlApp, ui: &mut Ui) {
    let p = c.pal;
    let app = c.app;
    let ms = app.mouse.state();
    widgets::title(ui, &p, "Razer Cobra", if ms.connected { "Rendimiento: sensibilidad y frecuencia de sondeo." } else { "" });
    if !ms.connected {
        widgets::warn(ui, &p, ms.last_error.as_deref().unwrap_or("No se encontró el Razer Cobra. Revisa que esté conectado por USB."));
        if ui.button("Buscar de nuevo").clicked() {
            app.mouse.connect_and_apply();
        }
        return;
    }
    if crate::conflicts::synapse_running() {
        widgets::warn(ui, &p, "Razer Synapse está abierto: vuelve el mouse a su modo y pisa la luz.");
        if ui.button("Cerrar Synapse").clicked() {
            crate::conflicts::close_synapse();
            app.mouse.connect_and_apply();
        }
    }
    let mut d: DeviceProfile = app.shared.settings().device.clone();
    let mut changed = false;
    let mut released = false;
    card(ui, &p, "Sensibilidad (DPI)", |ui| {
        hint(ui, &p, "Hasta 5 etapas entre 200 y 8500, de 100 en 100. El botón de DPI del mouse las recorre.");
        let mut remove = None;
        for i in 0..d.dpi_stages.len() {
            ui.horizontal(|ui| {
                let active = d.active_stage == i as i32 + 1;
                if ui.radio(active, format!("Etapa {}", i + 1)).clicked() && !active {
                    d.active_stage = i as i32 + 1;
                    changed = true;
                    released = true;
                }
                let r = ui.add(egui::Slider::new(&mut d.dpi_stages[i], crate::razer::MIN_DPI..=crate::razer::MAX_DPI).step_by(100.0).suffix(" DPI"));
                changed |= r.changed();
                released |= r.drag_stopped() || r.lost_focus();
                if d.dpi_stages.len() > 1 && ui.small_button("Quitar").clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            d.dpi_stages.remove(i);
            d.active_stage = d.active_stage.clamp(1, d.dpi_stages.len() as i32);
            changed = true;
            released = true;
        }
        if d.dpi_stages.len() < crate::razer::MAX_STAGES && ui.button("+ Etapa").clicked() {
            let last = *d.dpi_stages.last().unwrap_or(&800);
            d.dpi_stages.push((last * 2).min(crate::razer::MAX_DPI));
            changed = true;
            released = true;
        }
    });
    card(ui, &p, "Frecuencia de sondeo", |ui| {
        if segmented(ui, &p, &mut d.polling_rate, &[(125, "125 Hz"), (500, "500 Hz"), (1000, "1000 Hz")]) {
            changed = true;
            released = true;
        }
        hint(ui, &p, "1000 Hz responde antes; 125 Hz gasta menos CPU.");
    });
    card(ui, &p, "Distancia de despegue", |ui| {
        if segmented(ui, &p, &mut d.lift_off, &[(None, "No tocar"), (Some(1), "1 (baja)"), (Some(2), "2"), (Some(3), "3 (Synapse)")]) {
            changed = true;
            released = true;
        }
        hint(ui, &p, "A qué altura deja de leer el sensor al levantar el mouse, como la Calibración de Synapse. Más baja: el cursor no se mueve al reacomodar el mouse. Una vez puesta, el mouse la conserva hasta desconectarlo.");
    });
    card(ui, &p, "Mouse", |ui| {
        ui.label(format!("Firmware {}", ms.firmware));
        hint(ui, &p, "DPI, luz y botones quedan en la memoria del mouse: funcionan aunque Control no corra.");
    });
    if changed {
        for v in d.dpi_stages.iter_mut() {
            *v = crate::razer::clamp_dpi(*v);
        }
        app.shared.settings().device = d;
        app.shared.save_soon();
    }
    if released {
        app.mouse.apply_performance();
    }
}

const KINDS: [(ActionKind, &str); 11] = [
    (ActionKind::Default, "Predeterminado"),
    (ActionKind::Disabled, "Desactivado"),
    (ActionKind::MouseButton, "Botón del mouse"),
    (ActionKind::Key, "Tecla o atajo"),
    (ActionKind::Media, "Multimedia"),
    (ActionKind::Dpi, "Sensibilidad (DPI)"),
    (ActionKind::DoubleClick, "Doble clic"),
    (ActionKind::Turbo, "Turbo (clic repetido)"),
    (ActionKind::Hypershift, "Hypershift"),
    (ActionKind::Macro, "Macro"),
    (ActionKind::Launch, "Abrir programa"),
];

const MOUSE_BUTTONS: [(u8, &str); 9] = [
    (1, "Clic izquierdo"),
    (2, "Clic derecho"),
    (3, "Clic de rueda"),
    (4, "Atrás"),
    (5, "Adelante"),
    (9, "Rueda arriba"),
    (10, "Rueda abajo"),
    (104, "Rueda a la izquierda"),
    (105, "Rueda a la derecha"),
];

const MEDIA: [(u16, &str); 11] = [
    (0xCD, "Reproducir / pausa"),
    (0xB5, "Siguiente pista"),
    (0xB6, "Pista anterior"),
    (0xB7, "Detener"),
    (0xE9, "Subir volumen"),
    (0xEA, "Bajar volumen"),
    (0xE2, "Silenciar"),
    (0x192, "Calculadora"),
    (0x223, "Navegador"),
    (0x18A, "Correo"),
    (0x194, "Explorador de archivos"),
];

const DPI_OPS: [(u8, &str); 4] = [(6, "Siguiente etapa (ciclo)"), (7, "Etapa anterior (ciclo)"), (1, "Subir DPI"), (2, "Bajar DPI")];

fn label<T: PartialEq + Copy>(list: &[(T, &str)], v: T) -> String {
    list.iter().find(|(x, _)| *x == v).map(|(_, l)| l.to_string()).unwrap_or_else(|| "?".into())
}

pub fn describe(a: &ButtonAction, macros: &[Macro]) -> String {
    match a.kind {
        ActionKind::Default => "Predeterminado".into(),
        ActionKind::Disabled => "Desactivado".into(),
        ActionKind::MouseButton => label(&MOUSE_BUTTONS, a.button),
        ActionKind::Key => input::combo(a.modifiers, a.key_usage),
        ActionKind::Media => label(&MEDIA, a.media_usage),
        ActionKind::Dpi => label(&DPI_OPS, a.dpi_op),
        ActionKind::DoubleClick => "Doble clic".into(),
        ActionKind::Turbo => format!("Turbo: {} ({}/s)", label(&MOUSE_BUTTONS, a.button), a.turbo_rate),
        ActionKind::Hypershift => "Hypershift (mantener)".into(),
        ActionKind::Macro => format!(
            "Macro: {}",
            a.macro_id.as_ref().map(|id| macros.iter().find(|m| &m.id == id).map(|m| m.name.clone()).unwrap_or("borrado".into())).unwrap_or("sin elegir".into())
        ),
        ActionKind::Launch => format!(
            "Abrir: {}",
            a.launch_path
                .as_deref()
                .filter(|s| !s.is_empty())
                .map(|s| std::path::Path::new(s).file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default())
                .unwrap_or("sin elegir".into())
        ),
    }
}

/// Tecla de egui a tecla virtual de Windows.
pub fn egui_to_vk(k: egui::Key) -> Option<u16> {
    use egui::Key::*;
    let name = k.name();
    if name.len() == 1 {
        let ch = name.chars().next().unwrap().to_ascii_uppercase();
        if ch.is_ascii_alphanumeric() {
            return Some(ch as u16);
        }
    }
    Some(match k {
        Enter => 0x0D,
        Escape => 0x1B,
        Backspace => 0x08,
        Tab => 0x09,
        Space => 0x20,
        Insert => 0x2D,
        Delete => 0x2E,
        Home => 0x24,
        End => 0x23,
        PageUp => 0x21,
        PageDown => 0x22,
        ArrowLeft => 0x25,
        ArrowUp => 0x26,
        ArrowRight => 0x27,
        ArrowDown => 0x28,
        Minus => 0xBD,
        Plus | Equals => 0xBB,
        Comma => 0xBC,
        Period => 0xBE,
        Slash => 0xBF,
        Semicolon => 0xBA,
        OpenBracket => 0xDB,
        CloseBracket => 0xDD,
        Backslash => 0xDC,
        Quote => 0xDE,
        Backtick => 0xC0,
        F1 => 0x70,
        F2 => 0x71,
        F3 => 0x72,
        F4 => 0x73,
        F5 => 0x74,
        F6 => 0x75,
        F7 => 0x76,
        F8 => 0x77,
        F9 => 0x78,
        F10 => 0x79,
        F11 => 0x7A,
        F12 => 0x7B,
        _ => return None,
    })
}

fn action_editor(c: &mut ControlApp, ui: &mut Ui, a: &mut ButtonAction, macros: &[Macro]) -> bool {
    let p = c.pal;
    let mut changed = false;
    egui::ComboBox::from_id_salt("tipo-accion").selected_text(label(&KINDS, a.kind)).width(220.0).show_ui(ui, |ui| {
        for (k, l) in KINDS {
            if ui.selectable_value(&mut a.kind, k, l).changed() {
                changed = true;
            }
        }
    });
    match a.kind {
        ActionKind::MouseButton | ActionKind::Turbo => {
            if a.button == 0 {
                a.button = 1;
            }
            egui::ComboBox::from_id_salt("boton-accion").selected_text(label(&MOUSE_BUTTONS, a.button)).show_ui(ui, |ui| {
                for (b, l) in MOUSE_BUTTONS {
                    changed |= ui.selectable_value(&mut a.button, b, l).changed();
                }
            });
            if a.kind == ActionKind::Turbo {
                row(ui, "Pulsaciones por segundo", |ui| changed |= ui.add(egui::Slider::new(&mut a.turbo_rate, 1..=30)).drag_stopped());
            }
        }
        ActionKind::Key => {
            ui.horizontal(|ui| {
                ui.label(RichText::new(input::combo(a.modifiers, a.key_usage)).strong());
                let text = if c.mouse.capturing { "Apretá la tecla…" } else { "Cambiar tecla" };
                if ui.button(text).clicked() {
                    c.mouse.capturing = !c.mouse.capturing;
                }
            });
            if c.mouse.capturing {
                let events = ui.ctx().input(|i| i.events.clone());
                for e in events {
                    if let egui::Event::Key { key, pressed: true, modifiers, .. } = e {
                        if let Some(vk) = egui_to_vk(key) {
                            if let Some(hid) = input::vk_to_hid(vk) {
                                let mut m = 0u8;
                                if modifiers.ctrl {
                                    m |= 0x01;
                                }
                                if modifiers.shift {
                                    m |= 0x02;
                                }
                                if modifiers.alt {
                                    m |= 0x04;
                                }
                                a.modifiers = m;
                                a.key_usage = hid;
                                c.mouse.capturing = false;
                                changed = true;
                            }
                        }
                    }
                }
                hint(ui, &p, "Se toman Ctrl, Shift y Alt junto con la tecla.");
            }
        }
        ActionKind::Media => {
            if a.media_usage == 0 {
                a.media_usage = 0xCD;
            }
            egui::ComboBox::from_id_salt("media").selected_text(label(&MEDIA, a.media_usage)).show_ui(ui, |ui| {
                for (u, l) in MEDIA {
                    changed |= ui.selectable_value(&mut a.media_usage, u, l).changed();
                }
            });
        }
        ActionKind::Dpi => {
            if a.dpi_op == 0 {
                a.dpi_op = 6;
            }
            egui::ComboBox::from_id_salt("dpi-op").selected_text(label(&DPI_OPS, a.dpi_op)).show_ui(ui, |ui| {
                for (o, l) in DPI_OPS {
                    changed |= ui.selectable_value(&mut a.dpi_op, o, l).changed();
                }
            });
        }
        ActionKind::Macro => {
            let current = a.macro_id.as_ref().and_then(|id| macros.iter().find(|m| &m.id == id)).map(|m| m.name.clone()).unwrap_or("Elegir macro".into());
            egui::ComboBox::from_id_salt("macro").selected_text(current).show_ui(ui, |ui| {
                for m in macros {
                    if ui.selectable_label(a.macro_id.as_ref() == Some(&m.id), &m.name).clicked() {
                        a.macro_id = Some(m.id.clone());
                        changed = true;
                    }
                }
            });
            if macros.is_empty() {
                hint(ui, &p, "Todavía no hay macros: grabá uno en la página Macros.");
            }
            hint(ui, &p, "El Cobra no guarda macros: el botón manda una tecla F13-F24 y Control la cambia por el macro.");
        }
        ActionKind::Launch => {
            ui.horizontal(|ui| {
                let mut path = a.launch_path.clone().unwrap_or_default();
                if ui.add(egui::TextEdit::singleline(&mut path).desired_width(360.0)).changed() {
                    a.launch_path = Some(path);
                    changed = true;
                }
                if ui.button("Elegir…").clicked() {
                    if let Some(f) = crate::system::pick_file("Programas\0*.exe;*.lnk;*.bat;*.url\0Todos\0*.*\0") {
                        a.launch_path = Some(f);
                        changed = true;
                    }
                }
            });
        }
        _ => {}
    }
    changed
}

pub fn buttons(c: &mut ControlApp, ui: &mut Ui) {
    let p = c.pal;
    let app = c.app;
    widgets::title(ui, &p, "Botones", "Qué hace cada botón del Cobra. Hypershift es una segunda capa mientras mantenés el botón asignado.");
    if !app.mouse.connected() {
        widgets::warn(ui, &p, "El mouse no está conectado: los cambios se guardan y se aplican al conectarlo.");
    }
    let mut hs = c.mouse.hypershift;
    segmented(ui, &p, &mut hs, &[(false, "Normal"), (true, "Hypershift")]);
    c.mouse.hypershift = hs;
    ui.add_space(6.0);
    let mut d = app.shared.settings().device.clone();
    let macros = app.shared.settings().macros.clone();
    let mut changed = false;
    for info in crate::razer::BUTTONS.iter() {
        let action = d.resolve(info.id, hs);
        card(ui, &p, "", |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(info.name).family(widgets::strong()).size(15.0));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if info.remappable {
                        let editing = c.mouse.editing == Some(info.id);
                        if ui.button(if editing { "Listo" } else { "Cambiar" }).clicked() {
                            c.mouse.editing = if editing { None } else { Some(info.id) };
                            c.mouse.capturing = false;
                        }
                    }
                    ui.label(RichText::new(describe(&action, &macros)).color(p.ink_soft));
                });
            });
            if !info.remappable {
                hint(ui, &p, "El clic izquierdo no se puede cambiar (así no se pierde el control del mouse).");
            }
            if c.mouse.editing == Some(info.id) {
                let key = DeviceProfile::key(info.id, hs);
                let mut a = d.buttons.get(&key).cloned().unwrap_or_default();
                if action_editor(c, ui, &mut a, &macros) {
                    if a.kind == ActionKind::Default {
                        d.buttons.remove(&key);
                    } else {
                        d.buttons.insert(key, a);
                    }
                    changed = true;
                }
                if ui.button("Volver a la de fábrica").clicked() {
                    d.buttons.remove(&DeviceProfile::key(info.id, hs));
                    changed = true;
                }
            }
        });
    }
    if changed {
        app.shared.settings().device = d;
        app.shared.save_soon();
        app.mouse.apply_buttons();
    }
}

pub fn macros(c: &mut ControlApp, ui: &mut Ui) {
    let p = c.pal;
    let app = c.app;
    widgets::title(ui, &p, "Macros", "Grabá teclas (y clics) y asignalos a un botón del mouse.");
    let mut list = app.shared.settings().macros.clone();
    let mut changed = false;
    ui.horizontal(|ui| {
        if widgets::cta(ui, &p, "+ Macro nuevo").clicked() {
            let m = Macro::default();
            c.mouse.macro_sel = Some(m.id.clone());
            list.push(m);
            changed = true;
        }
    });
    ui.add_space(8.0);
    ui.horizontal_wrapped(|ui| {
        for m in &list {
            let sel = c.mouse.macro_sel.as_ref() == Some(&m.id);
            if ui.selectable_label(sel, &m.name).clicked() {
                c.mouse.macro_sel = Some(m.id.clone());
            }
        }
    });
    ui.add_space(8.0);
    let Some(idx) = c.mouse.macro_sel.as_ref().and_then(|id| list.iter().position(|m| &m.id == id)) else {
        if list.is_empty() {
            hint(ui, &p, "No hay macros.");
        }
        if changed {
            app.shared.settings().macros = list;
            app.shared.save_soon();
        }
        return;
    };
    let recording = input::is_recording();
    let mut delete = false;
    card(ui, &p, "", |ui| {
        let m = &mut list[idx];
        row(ui, "Nombre", |ui| changed |= ui.text_edit_singleline(&mut m.name).changed());
        row(ui, "Al apretar", |ui| {
            changed |= segmented(
                ui,
                &p,
                &mut m.mode,
                &[(PlaybackMode::Once, "Una vez"), (PlaybackMode::WhileHeld, "Mientras se mantiene"), (PlaybackMode::Toggle, "Encender / apagar"), (PlaybackMode::Repeat, "Repetir N")],
            );
        });
        if m.mode == PlaybackMode::Repeat {
            row(ui, "Veces", |ui| changed |= ui.add(egui::Slider::new(&mut m.repeat_count, 1..=100)).changed());
        }
        ui.separator();
        ui.horizontal(|ui| {
            if !recording {
                ui.checkbox(&mut c.mouse.rec_delays, "Grabar demoras");
                ui.checkbox(&mut c.mouse.rec_mouse, "Grabar clics");
                if widgets::cta(ui, &p, "● Grabar").clicked() {
                    let ctx = ui.ctx().clone();
                    input::start_recording(c.mouse.rec_delays, c.mouse.rec_mouse, Box::new(move || ctx.request_repaint()));
                }
            } else {
                ui.label(RichText::new("Grabando… (escribí en cualquier ventana)").color(p.danger));
                if widgets::cta(ui, &p, "■ Detener").clicked() {
                    m.steps = input::stop_recording(true);
                    changed = true;
                }
            }
            if !recording && ui.button("▶ Probar").clicked() {
                let mm = m.clone();
                crate::util::spawn("probar-macro", move || {
                    std::thread::sleep(std::time::Duration::from_millis(1500));
                    let pl = input::play_once(&mm);
                    while pl.running() {
                        std::thread::sleep(std::time::Duration::from_millis(50));
                    }
                });
                notify(&c.notice, "El macro corre en 1,5 s: poné el foco donde quieras probarlo.", false);
            }
        });
        let steps: Vec<MacroStep> = if recording { input::recorded() } else { m.steps.clone() };
        ui.add_space(6.0);
        ui.label(RichText::new(format!("{} pasos", steps.len())).color(p.ink_soft));
        let mut remove = None;
        let mut steps_mut = m.steps.clone();
        egui::ScrollArea::vertical().max_height(300.0).id_salt("pasos").show(ui, |ui| {
            for (i, s) in steps.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{:>3}", i + 1)).color(p.ink_faint).monospace());
                    let text = match s.kind {
                        StepKind::KeyDown => format!("↓ {}", input::key_name(s.vk)),
                        StepKind::KeyUp => format!("↑ {}", input::key_name(s.vk)),
                        StepKind::MouseDown => format!("↓ clic {}", label(&MOUSE_BUTTONS, s.button as u8)),
                        StepKind::MouseUp => format!("↑ clic {}", label(&MOUSE_BUTTONS, s.button as u8)),
                        StepKind::Wheel => format!("rueda {:+}", s.button),
                        StepKind::Delay => String::new(),
                        StepKind::Text => format!("texto \"{}\"", s.text.clone().unwrap_or_default()),
                    };
                    if s.kind == StepKind::Delay && !recording {
                        if let Some(st) = steps_mut.get_mut(i) {
                            ui.label("Esperar");
                            if ui.add(egui::DragValue::new(&mut st.delay_ms).range(0..=60000).suffix(" ms")).changed() {
                                changed = true;
                            }
                        }
                    } else if s.kind == StepKind::Delay {
                        ui.label(format!("esperar {} ms", s.delay_ms));
                    } else {
                        ui.label(text);
                    }
                    if !recording && ui.small_button("×").clicked() {
                        remove = Some(i);
                    }
                });
            }
        });
        if !recording {
            m.steps = steps_mut;
            if let Some(i) = remove {
                m.steps.remove(i);
                changed = true;
            }
            ui.horizontal(|ui| {
                if ui.button("+ Demora").clicked() {
                    m.steps.push(MacroStep { kind: StepKind::Delay, delay_ms: 50, ..Default::default() });
                    changed = true;
                }
                if ui.button("+ Texto").clicked() {
                    m.steps.push(MacroStep { kind: StepKind::Text, text: Some("hola".into()), ..Default::default() });
                    changed = true;
                }
            });
            if let Some(t) = m.steps.iter_mut().rev().find(|s| s.kind == StepKind::Text) {
                let mut txt = t.text.clone().unwrap_or_default();
                if row(ui, "Último texto", |ui| ui.text_edit_singleline(&mut txt).changed()) {
                    t.text = Some(txt);
                    changed = true;
                }
            }
            ui.add_space(8.0);
            if ui.button(RichText::new("Borrar macro").color(p.danger)).clicked() {
                delete = true;
            }
        }
    });
    if delete {
        list.remove(idx);
        c.mouse.macro_sel = None;
        changed = true;
    }
    if recording {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
    }
    if changed {
        app.shared.settings().macros = list;
        app.shared.save_soon();
        app.mouse.rebind_software();
    }
}

pub fn pointer(c: &mut ControlApp, ui: &mut Ui) {
    let p = c.pal;
    let app = c.app;
    widgets::title(ui, &p, "Puntero de Windows", "Los mismos ajustes del Panel de control, en un solo lugar.");
    if c.mouse.pointer.is_none() {
        c.mouse.pointer = Some(PointerState::read());
    }
    let mut st = c.mouse.pointer.clone().unwrap();
    card(ui, &p, "Movimiento", |ui| {
        row(ui, "Velocidad", |ui| {
            if ui.add(egui::Slider::new(&mut st.speed, 1..=20)).changed() {
                wm::set_pointer_speed(st.speed);
            }
        });
        if ui.checkbox(&mut st.precision, "Mejorar la precisión del puntero (aceleración)").changed() {
            wm::set_enhance_precision(st.precision);
        }
        hint(ui, &p, "Para juegos conviene apagada: el mismo movimiento de la mano da siempre la misma distancia.");
    });
    card(ui, &p, "Rueda y clics", |ui| {
        row(ui, "Líneas por muesca", |ui| {
            if ui.add(egui::Slider::new(&mut st.scroll, 1..=100)).changed() {
                wm::set_scroll_lines(st.scroll);
            }
        });
        row(ui, "Caracteres (horizontal)", |ui| {
            if ui.add(egui::Slider::new(&mut st.scroll_chars, 1..=100)).changed() {
                wm::set_scroll_chars(st.scroll_chars);
            }
        });
        row(ui, "Doble clic", |ui| {
            if ui.add(egui::Slider::new(&mut st.double, 200..=900).suffix(" ms")).drag_stopped() {
                wm::set_double_click_time(st.double);
            }
        });
        if ui.checkbox(&mut st.swap, "Intercambiar botones (zurdos)").changed() {
            wm::set_swap_buttons(st.swap);
        }
    });
    card(ui, &p, "Visibilidad", |ui| {
        row(ui, "Tamaño", |ui| {
            if ui.add(egui::Slider::new(&mut st.size, 1..=15)).drag_stopped() {
                wm::set_cursor_size(st.size);
            }
        });
        row(ui, "Estela", |ui| {
            if ui.add(egui::Slider::new(&mut st.trails, 0..=7)).changed() {
                wm::set_trails(st.trails);
            }
        });
        if ui.checkbox(&mut st.sonar, "Mostrar la ubicación al apretar Ctrl").changed() {
            wm::set_sonar(st.sonar);
        }
        if ui.checkbox(&mut st.vanish, "Ocultar mientras se escribe").changed() {
            wm::set_hide_while_typing(st.vanish);
        }
        if ui.checkbox(&mut st.snap, "Saltar al botón predeterminado").changed() {
            wm::set_snap_to_default(st.snap);
        }
    });
    card(ui, &p, "Esquema de punteros", |ui| {
        let current = if st.scheme.is_empty() { "(ninguno)".to_string() } else { st.scheme.clone() };
        egui::ComboBox::from_id_salt("esquema").selected_text(current).width(300.0).show_ui(ui, |ui| {
            for s in st.schemes.clone() {
                if ui.selectable_label(s.name == st.scheme, format!("{}{}", s.name, if s.is_system { "" } else { " (propio)" })).clicked() {
                    // La primera vez se guarda el de antes, para poder volver.
                    if app.shared.settings().original_cursor_scheme.is_none() {
                        app.shared.settings().original_cursor_scheme = Some(wm::current_as_text());
                        app.shared.save_soon();
                    }
                    wm::apply_scheme(&s);
                    st.scheme = s.name.clone();
                }
            }
        });
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut c.mouse.new_scheme_name).hint_text("Nombre").desired_width(180.0));
            if ui.button("Guardar los actuales como esquema").clicked() && !c.mouse.new_scheme_name.trim().is_empty() {
                let name = c.mouse.new_scheme_name.trim().to_string();
                wm::save_user_scheme(&name, &wm::current_files());
                st.schemes = wm::schemes();
                st.scheme = name;
            }
        });
        ui.horizontal(|ui| {
            if ui.button("Punteros de Windows").clicked() {
                wm::reset_scheme();
                st.scheme = wm::current_scheme();
            }
            let original = app.shared.settings().original_cursor_scheme.clone();
            if let Some(o) = original {
                if ui.button("Volver al de antes").clicked() {
                    wm::restore_from_text(&o);
                    st.scheme = wm::current_scheme();
                }
            }
        });
    });
    if ui.button("Releer de Windows").clicked() {
        st = PointerState::read();
    }
    c.mouse.pointer = Some(st);
}
