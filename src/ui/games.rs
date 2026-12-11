//! Juegos: biblioteca detectada y un perfil por juego (luz, mouse, grafica, overlay, EQ).

use std::collections::HashMap;

use egui::{RichText, Ui};

use super::widgets::{self, card, hint, row, segmented};
use super::ControlApp;
use crate::games::Game;
use crate::settings::{CustomGame, GameProfile, GpuTuning};

#[derive(Default)]
pub struct State {
    library: Option<Vec<Game>>,
    selected: Option<String>,
    filter: String,
    covers: HashMap<String, Option<egui::TextureHandle>>,
    scanning: bool,
}

fn cover(c: &mut ControlApp, ui: &Ui, g: &Game) -> Option<egui::TextureHandle> {
    let path = g.image.clone()?;
    if let Some(t) = c.games.covers.get(&g.id) {
        return t.clone();
    }
    let tex = std::fs::read(&path).ok().and_then(|b| image::load_from_memory(&b).ok()).map(|img| {
        let img = img.thumbnail(150, 225).to_rgba8();
        let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], &img);
        ui.ctx().load_texture(format!("tapa-{}", g.id), ci, egui::TextureOptions::LINEAR)
    });
    c.games.covers.insert(g.id.clone(), tex.clone());
    tex
}

pub fn show(c: &mut ControlApp, ui: &mut Ui) {
    let p = c.pal;
    let app = c.app;
    if c.games.selected.is_some() {
        return profile(c, ui);
    }
    widgets::title(ui, &p, "Juegos", "Cada juego puede tener su luz, mouse, gráfica, overlay y ecualizador: se ponen al abrirlo y vuelven solos al cerrarlo.");
    if c.games.library.is_none() {
        let lib = app.games.library();
        c.games.library = Some(if lib.is_empty() { app.games.refresh() } else { lib });
    }
    let mut on = app.shared.settings().game_profiles_on;
    ui.horizontal(|ui| {
        if ui.checkbox(&mut on, "Usar los perfiles de juego").changed() {
            app.shared.settings().game_profiles_on = on;
            app.shared.save_soon();
            app.games.reapply();
        }
        if ui.button("Volver a buscar").clicked() {
            c.games.library = Some(app.games.refresh());
        }
        if ui.button("+ Agregar un .exe").clicked() {
            if let Some(exe) = crate::system::pick_file("Juegos\0*.exe\0") {
                let name = std::path::Path::new(&exe).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                app.shared.settings().custom_games.push(CustomGame { name, exe });
                app.shared.save_soon();
                c.games.library = Some(app.games.refresh());
            }
        }
        ui.add(egui::TextEdit::singleline(&mut c.games.filter).hint_text("Buscar").desired_width(160.0));
    });
    if let Some(g) = app.games.active() {
        widgets::badge(ui, &format!("Jugando: {} ({})", g.name, g.source), p.ok);
    }
    ui.add_space(8.0);
    let lib = c.games.library.clone().unwrap_or_default();
    let profiles = app.shared.settings().game_profiles.clone();
    let filter = c.games.filter.to_lowercase();
    let _ = c.games.scanning;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::Vec2::new(12.0, 12.0);
        for g in lib.iter().filter(|g| filter.is_empty() || g.name.to_lowercase().contains(&filter)) {
            let has = profiles.iter().any(|x| x.game_id == g.id && x.enabled);
            let tex = cover(c, ui, g);
            let resp = egui::Frame::new()
                .fill(p.panel)
                .stroke(egui::Stroke::new(if has { 2.0 } else { 1.0 }, if has { p.accent } else { p.line }))
                .corner_radius(egui::CornerRadius::same(12))
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    ui.set_width(150.0);
                    ui.vertical(|ui| {
                        match &tex {
                            Some(t) => {
                                ui.add(egui::Image::new((t.id(), egui::Vec2::new(150.0, 225.0 * 150.0 / t.size_vec2().x.max(1.0) * t.size_vec2().y / 225.0))).max_width(150.0).corner_radius(8));
                            }
                            None => {
                                let (r, _) = ui.allocate_exact_size(egui::Vec2::new(150.0, 90.0), egui::Sense::hover());
                                ui.painter().rect_filled(r, egui::CornerRadius::same(8), p.field);
                                ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, g.source.clone(), egui::FontId::proportional(13.0), p.ink_faint);
                            }
                        }
                        ui.add(egui::Label::new(RichText::new(&g.name).family(widgets::strong())).truncate());
                        ui.label(RichText::new(if has { format!("{} · con perfil", g.source) } else { g.source.clone() }).size(12.0).color(p.ink_faint));
                    });
                })
                .response
                .interact(egui::Sense::click());
            if resp.clicked() {
                app.games.get_or_create_profile(g);
                c.games.selected = Some(g.id.clone());
            }
        }
    });
    if lib.is_empty() {
        hint(ui, &p, "No se encontraron juegos instalados (Steam, Epic, GOG, Riot, Ubisoft, EA). Se pueden agregar a mano.");
    }
}

fn profile(c: &mut ControlApp, ui: &mut Ui) {
    let p = c.pal;
    let app = c.app;
    let id = c.games.selected.clone().unwrap();
    let Some(mut prof) = app.shared.settings().game_profiles.iter().find(|x| x.game_id == id).cloned() else {
        c.games.selected = None;
        return;
    };
    let before = prof.clone();
    if ui.button("← Juegos").clicked() {
        c.games.selected = None;
    }
    widgets::title(ui, &p, &prof.name, "Lo que no se marca queda como está.");
    ui.checkbox(&mut prof.enabled, "Perfil activado");
    ui.horizontal(|ui| {
        if ui.button("Copiar lo que está puesto ahora").clicked() {
            app.games.capture(&mut prof);
        }
        if ui.button(RichText::new("Borrar el perfil").color(p.danger)).clicked() {
            app.shared.settings().game_profiles.retain(|x| x.game_id != id);
            app.shared.save_soon();
            c.games.selected = None;
            app.games.reapply();
        }
    });
    if c.games.selected.is_none() {
        return;
    }
    card(ui, &p, "Iluminación", |ui| {
        ui.checkbox(&mut prof.use_lighting, "Cambiar la luz");
        if prof.use_lighting {
            let l = &mut prof.lighting;
            ui.checkbox(&mut l.together, "Todos juntos (el mouse manda)");
            row(ui, "Mouse", |ui| {
                egui::ComboBox::from_id_salt("pj-mouse").selected_text(format!("{:?}", l.effect)).show_ui(ui, |ui| {
                    for e in [crate::settings::LightingEffect::Off, crate::settings::LightingEffect::Static, crate::settings::LightingEffect::Breathing, crate::settings::LightingEffect::BreathingDual, crate::settings::LightingEffect::Spectrum, crate::settings::LightingEffect::Reactive] {
                        ui.selectable_value(&mut l.effect, e, format!("{e:?}"));
                    }
                });
                widgets::color(ui, &mut l.color1);
                widgets::color(ui, &mut l.color2);
            });
            row(ui, "Brillo", |ui| ui.add(egui::Slider::new(&mut l.brightness, 0..=100).suffix(" %")));
            if !l.together {
                row(ui, "RAM", |ui| {
                    egui::ComboBox::from_id_salt("pj-ram").selected_text(super::lighting::RAM_EFFECTS.iter().find(|x| x.0 == l.ram.effect).map(|x| x.1).unwrap_or("")).show_ui(ui, |ui| {
                        for (e, n) in super::lighting::RAM_EFFECTS {
                            ui.selectable_value(&mut l.ram.effect, e, n);
                        }
                    });
                    widgets::color(ui, &mut l.ram.color1);
                });
                row(ui, "Gráfica", |ui| {
                    egui::ComboBox::from_id_salt("pj-gpu").selected_text(super::lighting::GPU_EFFECTS.iter().find(|x| x.0 == l.gpu.effect).map(|x| x.1).unwrap_or("")).show_ui(ui, |ui| {
                        for (e, n) in super::lighting::GPU_EFFECTS {
                            ui.selectable_value(&mut l.gpu.effect, e, n);
                        }
                    });
                    widgets::color(ui, &mut l.gpu.color);
                });
            }
        }
    });
    card(ui, &p, "Mouse", |ui| {
        ui.checkbox(&mut prof.use_mouse, "Cambiar DPI y sondeo");
        if prof.use_mouse {
            for (i, d) in prof.dpi_stages.iter_mut().enumerate() {
                row(ui, &format!("Etapa {}", i + 1), |ui| ui.add(egui::Slider::new(d, 200..=8500).step_by(100.0).suffix(" DPI")));
            }
            row(ui, "Etapa activa", |ui| ui.add(egui::Slider::new(&mut prof.active_stage, 1..=prof.dpi_stages.len().max(1) as i32)));
            segmented(ui, &p, &mut prof.polling_rate, &[(125, "125 Hz"), (500, "500 Hz"), (1000, "1000 Hz")]);
        }
    });
    card(ui, &p, "Gráfica", |ui| {
        ui.checkbox(&mut prof.use_gpu_tuning, "Cambiar el perfil de la gráfica");
        if prof.use_gpu_tuning {
            segmented(
                ui,
                &p,
                &mut prof.gpu_tuning,
                &[(GpuTuning::Quiet, "Silencioso"), (GpuTuning::Balanced, "Equilibrado"), (GpuTuning::Rage, "Rage"), (GpuTuning::AutoOverclock, "OC automático"), (GpuTuning::Manual, "Mi ajuste manual")],
            );
        }
        ui.checkbox(&mut prof.use_fans, "Cambiar la curva del ventilador");
        if prof.use_fans {
            let st = app.gpu.state();
            ui.checkbox(&mut prof.fans.custom, "Curva propia");
            if prof.fans.custom {
                let mut pts = prof.fans.points.clone().or_else(|| st.curve.as_ref().map(|c| c.current.clone())).unwrap_or_default();
                if let Some(cv) = &st.curve {
                    widgets::fan_curve(ui, &p, &mut pts, (cv.temp.min, cv.temp.max), (cv.speed.min, cv.speed.max), None);
                }
                prof.fans.points = Some(pts);
            }
        }
    });
    card(ui, &p, "Métricas", |ui| {
        ui.checkbox(&mut prof.use_metrics, "Usar otro overlay en este juego");
        if prof.use_metrics {
            ui.checkbox(&mut prof.metrics.overlay, "Mostrar el overlay");
            ui.horizontal_wrapped(|ui| {
                for item in crate::metrics::CATALOG {
                    let mut on = prof.metrics.shown.iter().any(|k| k == item.key);
                    if ui.checkbox(&mut on, format!("{} {}", item.group, item.label)).changed() {
                        if on {
                            prof.metrics.shown.push(item.key.into());
                        } else {
                            prof.metrics.shown.retain(|k| k != item.key);
                        }
                    }
                }
            });
            hint(ui, &p, "El estilo es el de la página Métricas al crear el perfil.");
        }
    });
    card(ui, &p, "Audífonos", |ui| {
        ui.checkbox(&mut prof.use_headset, "Cambiar el ecualizador");
        if prof.use_headset {
            ui.horizontal_wrapped(|ui| {
                for (key, name, gains) in crate::headset::PRESETS {
                    if ui.selectable_label(prof.headset.preset == key, name).clicked() {
                        prof.headset.bands = Some(crate::headset::default_bands(Some(gains)));
                        prof.headset.preset = key.into();
                    }
                }
            });
        }
    });
    if format!("{prof:?}") != format!("{before:?}") {
        save_profile(c, prof);
    }
}

fn save_profile(c: &mut ControlApp, prof: GameProfile) {
    let app = c.app;
    {
        let mut s = app.shared.settings();
        if let Some(x) = s.game_profiles.iter_mut().find(|x| x.game_id == prof.game_id) {
            *x = prof.clone();
        }
    }
    app.shared.save_soon();
    if app.games.active().map(|g| g.id == prof.game_id).unwrap_or(false) {
        app.games.reapply();
    }
}
