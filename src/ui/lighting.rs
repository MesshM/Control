//! Iluminacion de todos los dispositivos: juntos (mouse, RAM y grafica arrancan a la vez) o
//! cada uno por separado con sus efectos propios.

use egui::Ui;

use super::widgets::{self, card, color, hint, row, segmented};
use super::ControlApp;
use crate::settings::{GpuEffect, LightingEffect, RamEffect};

#[derive(Default)]
pub struct State {
    pub conflicts: Option<(std::time::Instant, Vec<String>)>,
    /// Cambios por mandar (mouse, RAM, grafica): se juntan 250 ms para no saturar el bus
    /// mientras se arrastra el selector de color.
    pending: (bool, bool, bool),
    since: Option<std::time::Instant>,
}

const MOUSE_EFFECTS: [(LightingEffect, &str); 7] = [
    (LightingEffect::Off, "Apagado"),
    (LightingEffect::Static, "Estático"),
    (LightingEffect::Breathing, "Respiración"),
    (LightingEffect::BreathingDual, "Respiración (2 colores)"),
    (LightingEffect::BreathingRandom, "Respiración aleatoria"),
    (LightingEffect::Spectrum, "Espectro"),
    (LightingEffect::Reactive, "Reactivo"),
];

const TOGETHER_EFFECTS: [(LightingEffect, &str); 5] = [
    (LightingEffect::Off, "Apagado"),
    (LightingEffect::Static, "Estático"),
    (LightingEffect::Breathing, "Respiración"),
    (LightingEffect::BreathingDual, "Respiración (2 colores)"),
    (LightingEffect::Spectrum, "Espectro"),
];

pub const RAM_EFFECTS: [(RamEffect, &str); 20] = [
    (RamEffect::Off, "Apagado"),
    (RamEffect::Static, "Estático"),
    (RamEffect::Breathing, "Respiración"),
    (RamEffect::Spectrum, "Espectro"),
    (RamEffect::Rainbow, "Arcoíris"),
    (RamEffect::Dynamic, "Dinámico"),
    (RamEffect::Comet, "Cometa"),
    (RamEffect::Flame, "Llama"),
    (RamEffect::Twilight, "Crepúsculo (cielo estrellado)"),
    (RamEffect::Wave, "Arcoíris en onda"),
    (RamEffect::Ecg, "Latido (ECG)"),
    (RamEffect::ElectricCurrent, "Corriente eléctrica"),
    (RamEffect::CountDown, "Cuenta regresiva"),
    (RamEffect::Fury, "Fury"),
    (RamEffect::Running, "Recorrido"),
    (RamEffect::Slide, "Deslizar"),
    (RamEffect::Cross, "Cruz"),
    (RamEffect::Snake, "Serpiente"),
    (RamEffect::Rain, "Lluvia"),
    (RamEffect::Firework, "Fuegos artificiales"),
];

pub const GPU_EFFECTS: [(GpuEffect, &str); 6] = [
    (GpuEffect::Off, "Apagado"),
    (GpuEffect::Static, "Estático"),
    (GpuEffect::Pulse, "Respiración"),
    (GpuEffect::Flash, "Destello"),
    (GpuEffect::DoubleFlash, "Doble destello"),
    (GpuEffect::Cycle, "Ciclo de colores"),
];

pub fn show(c: &mut ControlApp, ui: &mut Ui) {
    let p = c.pal;
    let app = c.app;
    widgets::title(ui, &p, "Iluminación", "Mouse, RAM y gráfica: todos juntos o cada uno con su efecto.");

    // Programas que pisan la luz (se mira cada 5 s).
    let stale = c.lighting.conflicts.as_ref().map(|(t, _)| t.elapsed().as_secs() > 5).unwrap_or(true);
    if stale {
        let mut list = crate::conflicts::lighting_apps();
        if crate::conflicts::synapse_running() {
            list.push("Razer Synapse".into());
        }
        c.lighting.conflicts = Some((std::time::Instant::now(), list));
    }
    if let Some((_, list)) = &c.lighting.conflicts {
        if !list.is_empty() {
            widgets::warn(ui, &p, &format!("Abierto: {}. Puede pisar la luz que pone Control.", list.join(", ")));
            ui.horizontal(|ui| {
                if crate::conflicts::synapse_running() && ui.button("Cerrar Synapse").clicked() {
                    crate::conflicts::close_synapse();
                    app.mouse.connect_and_apply();
                    c.lighting.conflicts = None;
                }
                if app.elevated && ui.button("Detener FURY CTRL y Mystic Light").clicked() {
                    crate::util::spawn("conflictos", || crate::conflicts::stop_ram_conflicts());
                    c.lighting.conflicts = None;
                }
                if crate::util::running("GCC") && ui.button("Cerrar Gigabyte Control Center").clicked() {
                    crate::util::kill_by_name("GCC", 2000);
                    c.lighting.conflicts = None;
                }
            });
            ui.add_space(6.0);
        }
    }

    let mut s = app.shared.settings().clone();
    let before = s.clone();
    let mut changed_mouse = false;
    let mut changed_ram = false;
    let mut changed_gpu = false;

    card(ui, &p, "Modo", |ui| {
        let mut together = s.lighting_together;
        if segmented(ui, &p, &mut together, &[(true, "Todos juntos"), (false, "Por separado")]) {
            s.lighting_together = together;
            changed_mouse = true;
            changed_ram = true;
            changed_gpu = true;
        }
        hint(ui, &p, if s.lighting_together {
            "El mouse manda: la RAM y la gráfica copian su efecto, colores y brillo, y arrancan a la vez."
        } else {
            "Cada dispositivo con su efecto. La RAM y la gráfica tienen efectos que el mouse no tiene."
        });
    });

    if s.lighting_together {
        card(ui, &p, "Todos", |ui| {
            let d = &mut s.device;
            if !TOGETHER_EFFECTS.iter().any(|(e, _)| *e == d.effect) {
                d.effect = LightingEffect::Static;
            }
            changed_mouse |= segmented(ui, &p, &mut d.effect, &TOGETHER_EFFECTS);
            if matches!(d.effect, LightingEffect::Static | LightingEffect::Breathing | LightingEffect::BreathingDual) {
                row(ui, "Color", |ui| {
                    changed_mouse |= color(ui, &mut d.color1);
                    if d.effect == LightingEffect::BreathingDual {
                        changed_mouse |= color(ui, &mut d.color2);
                    }
                });
            }
            row(ui, "Brillo", |ui| changed_mouse |= ui.add(egui::Slider::new(&mut d.brightness, 0..=100).suffix(" %")).drag_stopped());
        });
        if changed_mouse {
            s.sync_to_mouse();
            changed_ram = true;
            changed_gpu = true;
        }
    } else {
        card(ui, &p, "Mouse · Razer Cobra", |ui| {
            let d = &mut s.device;
            egui::ComboBox::from_id_salt("efecto-mouse")
                .selected_text(MOUSE_EFFECTS.iter().find(|(e, _)| *e == d.effect).map(|x| x.1).unwrap_or(""))
                .show_ui(ui, |ui| {
                    for (e, l) in MOUSE_EFFECTS {
                        changed_mouse |= ui.selectable_value(&mut d.effect, e, l).changed();
                    }
                });
            if matches!(d.effect, LightingEffect::Static | LightingEffect::Breathing | LightingEffect::BreathingDual | LightingEffect::Reactive) {
                row(ui, "Color", |ui| {
                    changed_mouse |= color(ui, &mut d.color1);
                    if d.effect == LightingEffect::BreathingDual {
                        changed_mouse |= color(ui, &mut d.color2);
                    }
                });
            }
            if d.effect == LightingEffect::Reactive {
                row(ui, "Duración", |ui| changed_mouse |= ui.add(egui::Slider::new(&mut d.reactive_speed, 1..=4)).drag_stopped());
            }
            row(ui, "Brillo", |ui| changed_mouse |= ui.add(egui::Slider::new(&mut d.brightness, 0..=100).suffix(" %")).drag_stopped());
            hint(ui, &p, "Se guarda en la memoria del mouse: sigue igual aunque Control no corra.");
        });
        card(ui, &p, "RAM · Kingston FURY", |ui| {
            if !app.ram.available() {
                hint(ui, &p, &app.ram.status());
            }
            let r = &mut s.ram;
            egui::ComboBox::from_id_salt("efecto-ram")
                .selected_text(RAM_EFFECTS.iter().find(|(e, _)| *e == r.effect).map(|x| x.1).unwrap_or(""))
                .show_ui(ui, |ui| {
                    for (e, l) in RAM_EFFECTS {
                        changed_ram |= ui.selectable_value(&mut r.effect, e, l).changed();
                    }
                });
            let uses_colors = !matches!(r.effect, RamEffect::Off | RamEffect::Spectrum | RamEffect::Rainbow | RamEffect::Wave | RamEffect::Flame | RamEffect::Twilight);
            if uses_colors {
                let palette_ok = !matches!(r.effect, RamEffect::Static);
                if palette_ok {
                    changed_ram |= ui.checkbox(&mut r.use_palette, "Usar paleta propia (hasta 10 colores)").changed();
                }
                if palette_ok && r.use_palette {
                    ui.horizontal_wrapped(|ui| {
                        let mut remove = None;
                        for (i, col) in r.palette.iter_mut().enumerate() {
                            changed_ram |= color(ui, col);
                            if ui.small_button("×").clicked() {
                                remove = Some(i);
                            }
                        }
                        if let Some(i) = remove {
                            if r.palette.len() > 1 {
                                r.palette.remove(i);
                                changed_ram = true;
                            }
                        }
                        if r.palette.len() < 10 && ui.button("+ color").clicked() {
                            r.palette.push(crate::util::Rgb::parse("#FFFFFF"));
                            changed_ram = true;
                        }
                    });
                } else {
                    row(ui, "Color", |ui| {
                        changed_ram |= color(ui, &mut r.color1);
                        if matches!(r.effect, RamEffect::Dynamic | RamEffect::Running | RamEffect::Slide | RamEffect::Cross | RamEffect::Snake | RamEffect::Rain | RamEffect::Firework) || r.effect == RamEffect::Breathing && r.two_colors {
                            changed_ram |= color(ui, &mut r.color2);
                        }
                    });
                    if r.effect == RamEffect::Breathing {
                        changed_ram |= ui.checkbox(&mut r.two_colors, "Alternar dos colores").changed();
                    }
                }
            }
            if matches!(r.effect, RamEffect::Ecg | RamEffect::ElectricCurrent | RamEffect::CountDown | RamEffect::Fury | RamEffect::Running | RamEffect::Slide | RamEffect::Cross | RamEffect::Snake) {
                row(ui, "Fondo", |ui| changed_ram |= color(ui, &mut r.background));
            }
            if !matches!(r.effect, RamEffect::Static | RamEffect::Off) {
                row(ui, "Velocidad", |ui| changed_ram |= ui.add(egui::Slider::new(&mut r.speed, 1..=5)).drag_stopped());
            }
            row(ui, "Brillo", |ui| changed_ram |= ui.add(egui::Slider::new(&mut r.brightness, 0..=100).suffix(" %")).drag_stopped());
        });
        card(ui, &p, "Gráfica · Gigabyte RGB Fusion", |ui| {
            if !app.gpu_light.available() {
                hint(ui, &p, &app.gpu_light.status());
            }
            let g = &mut s.gpu;
            egui::ComboBox::from_id_salt("efecto-gpu")
                .selected_text(GPU_EFFECTS.iter().find(|(e, _)| *e == g.effect).map(|x| x.1).unwrap_or(""))
                .show_ui(ui, |ui| {
                    for (e, l) in GPU_EFFECTS {
                        changed_gpu |= ui.selectable_value(&mut g.effect, e, l).changed();
                    }
                });
            if !matches!(g.effect, GpuEffect::Off | GpuEffect::Cycle) {
                row(ui, "Color", |ui| changed_gpu |= color(ui, &mut g.color));
            }
            if !matches!(g.effect, GpuEffect::Off | GpuEffect::Static) {
                row(ui, "Velocidad", |ui| changed_gpu |= ui.add(egui::Slider::new(&mut g.speed, 1..=5)).drag_stopped());
            }
            row(ui, "Brillo", |ui| changed_gpu |= ui.add(egui::Slider::new(&mut g.brightness, 0..=100).suffix(" %")).drag_stopped());
            hint(ui, &p, "Se guarda en la tarjeta 3 s después del último cambio. No hace falta Gigabyte Control Center.");
        });
    }

    // Los sliders cambian en vivo en la pantalla; al soltar se aplica.
    let dirty = s.device.brightness != before.device.brightness || s.ram.brightness != before.ram.brightness || s.gpu.brightness != before.gpu.brightness;
    *app.shared.settings() = s.clone();
    if changed_mouse || changed_ram || changed_gpu || dirty {
        app.shared.save_soon();
    }
    if changed_mouse || changed_ram || changed_gpu {
        let st = &mut c.lighting;
        st.pending = (st.pending.0 || changed_mouse, st.pending.1 || changed_ram, st.pending.2 || changed_gpu);
        st.since = Some(std::time::Instant::now());
    }
    let st = &mut c.lighting;
    if let Some(t) = st.since {
        if t.elapsed().as_millis() >= 250 {
            let (m, r, g) = st.pending;
            st.pending = (false, false, false);
            st.since = None;
            if s.lighting_together {
                app.apply_lighting_together();
            } else {
                if m {
                    app.mouse.apply_lighting(None);
                }
                if r {
                    app.ram.apply(None);
                }
                if g {
                    app.gpu_light.apply(None);
                }
            }
        } else {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(260));
        }
    }
}
