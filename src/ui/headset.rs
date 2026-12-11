//! Audifonos Logitech G432: ecualizador en el audifono y volumen de salida y microfono.

use egui::Ui;

use super::widgets::{self, card, hint, row};
use super::ControlApp;
use crate::headset::{default_bands, HeadsetService, PRESETS};

#[derive(Default)]
pub struct State {
    volumes: Option<(Option<(i32, bool)>, Option<(i32, bool)>, std::time::Instant)>,
}

pub fn show(c: &mut ControlApp, ui: &mut Ui) {
    let p = c.pal;
    let app = c.app;
    widgets::title(ui, &p, "Logitech G432", "Ecualizador de 5 bandas en el propio audífono (reemplaza a G HUB) y volumen.");
    if !app.headset.available() {
        widgets::warn(ui, &p, &app.headset.last_error().unwrap_or_else(|| "No se encontró el G432.".into()));
        if ui.button("Buscar de nuevo").clicked() {
            app.headset.connect_and_apply();
        }
    }
    if crate::conflicts::ghub_running() {
        widgets::warn(ui, &p, "G HUB está abierto: al detectar el audífono vuelve a poner su ecualizador.");
        if ui.button("Cerrar G HUB").clicked() {
            crate::conflicts::close_ghub();
            app.headset.apply();
        }
    }
    let mut h = app.shared.settings().headset.clone();
    let mut apply = false;
    let mut save = false;
    card(ui, &p, "Ecualizador", |ui| {
        apply |= ui.checkbox(&mut h.equalizer, "Activado").changed();
        let mut bands = h.bands.clone().unwrap_or_else(|| default_bands(None));
        ui.horizontal_wrapped(|ui| {
            for (key, name, gains) in PRESETS {
                if ui.selectable_label(h.preset == key, name).clicked() {
                    bands = default_bands(Some(gains));
                    h.preset = key.into();
                    apply = true;
                }
            }
            if h.preset == "ghub" {
                ui.label("(el que dejó G HUB)");
            }
        });
        widgets::eq_curve(ui, &p, &bands);
        egui::Grid::new("bandas").num_columns(4).spacing([14.0, 6.0]).show(ui, |ui| {
            ui.label("");
            ui.label("Frecuencia");
            ui.label("Ancho (Q)");
            ui.label("Ganancia");
            ui.end_row();
            for (i, b) in bands.iter_mut().enumerate() {
                ui.label(format!("Banda {}", i + 1));
                let f = ui.add(egui::DragValue::new(&mut b.frequency).range(20..=20000).suffix(" Hz").speed(5.0));
                let q = ui.add(egui::DragValue::new(&mut b.q).range(0.1..=20.0).speed(0.02).fixed_decimals(2));
                let g = ui.add(egui::Slider::new(&mut b.gain, -12.0..=12.0).step_by(0.5).suffix(" dB"));
                if f.changed() || q.changed() || g.changed() {
                    h.preset = "propio".into();
                    save = true;
                }
                apply |= f.drag_stopped() || f.lost_focus() || q.drag_stopped() || q.lost_focus() || g.drag_stopped();
                ui.end_row();
            }
        });
        h.bands = Some(bands);
        hint(ui, &p, "Va en el chip del audífono: suena igual en cualquier programa, sin drivers. DTS Headphone:X y la reducción de ruido eran del driver de G HUB, no del audífono.");
    });
    // Volumenes (la topologia de audio se relee cada 2 s).
    let stale = c.headset.volumes.as_ref().map(|v| v.2.elapsed().as_secs() >= 2).unwrap_or(true);
    if stale {
        let o = HeadsetService::output().map(|v| (v.percent(), v.muted().unwrap_or(false)));
        let m = HeadsetService::microphone().map(|v| (v.percent(), v.muted().unwrap_or(false)));
        c.headset.volumes = Some((o, m, std::time::Instant::now()));
    }
    card(ui, &p, "Volumen", |ui| {
        let (o, m, _) = c.headset.volumes.clone().unwrap();
        for (label, val, capture) in [("Salida", o, false), ("Micrófono", m, true)] {
            match val {
                None => {
                    row(ui, label, |ui| ui.label("No disponible"));
                }
                Some((mut pct, mut muted)) => {
                    row(ui, label, |ui| {
                        if ui.add(egui::Slider::new(&mut pct, 0..=100).suffix(" %")).changed() {
                            if let Some(v) = crate::headset::find_volume("G432", capture) {
                                v.set_percent(pct);
                            }
                            c.headset.volumes = None;
                        }
                        if ui.checkbox(&mut muted, "Silenciar").changed() {
                            if let Some(v) = crate::headset::find_volume("G432", capture) {
                                v.set_muted(muted);
                            }
                            c.headset.volumes = None;
                        }
                    });
                }
            }
        }
        hint(ui, &p, "Son los controles del propio adaptador USB (los mismos de Windows > Sonido > Niveles). El G432 no tiene retorno del micrófono (sidetone).");
    });
    card(ui, &p, "", |ui| {
        save |= ui.checkbox(&mut h.close_g_hub, "Cerrar G HUB al iniciar Control").changed();
    });
    let changed = h != app.shared.settings().headset;
    if changed || save {
        app.shared.settings().headset = h;
        app.shared.save_soon();
    }
    if apply {
        app.headset.apply();
    }
}
