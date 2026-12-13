//! Paginas de la grafica: ventiladores (curva de 5 puntos), overclock (perfiles del driver,
//! automatico y ajuste manual como Adrenalin) y metricas con el overlay.

use std::sync::{Arc, Mutex};

use egui::{RichText, Ui};

use super::widgets::{self, card, hint, row, segmented};
use super::{notify, ControlApp};
use crate::adlx::Knob;
use crate::settings::{FanPoint, GpuManual, GpuTuning, MetricsProfile};

#[derive(Default)]
pub struct State {
    busy: Arc<Mutex<Option<String>>>,
    manual: Option<GpuManual>,
    fonts: Option<Vec<String>>,
    preview: Option<(MetricsProfile, egui::TextureHandle)>,
    drag_order: Option<usize>,
    /// Nombre escrito para guardar el ajuste manual como perfil.
    new_profile: String,
}

const PRESETS: [(&str, [(i32, i32); 5]); 3] = [
    ("Silencioso", [(30, 20), (55, 30), (65, 45), (75, 65), (85, 100)]),
    ("Equilibrado", [(30, 25), (50, 40), (60, 55), (70, 75), (80, 100)]),
    ("Agresivo", [(30, 35), (45, 50), (55, 65), (65, 85), (75, 100)]),
];

fn run_busy(c: &ControlApp, label: &str, f: impl FnOnce() -> Option<String> + Send + 'static) {
    let busy = c.gpu.busy.clone();
    let notice = c.notice.clone();
    *busy.lock().unwrap() = Some(label.to_string());
    let label = label.to_string();
    crate::util::spawn("grafica-ui", move || {
        let e = f();
        *busy.lock().unwrap() = None;
        match e {
            Some(e) => notify(&notice, e, true),
            None => notify(&notice, format!("{label}: listo"), false),
        }
    });
}

fn header(c: &mut ControlApp, ui: &mut Ui, title: &str, sub: &str) -> bool {
    let p = c.pal;
    widgets::title(ui, &p, title, sub);
    let st = c.app.gpu.state();
    if !st.available {
        widgets::warn(ui, &p, &format!("{}. Hace falta el driver de AMD (Adrenalin).", c.app.gpu.status()));
        if ui.button("Buscar de nuevo").clicked() {
            c.app.gpu.connect_and_apply();
        }
        return false;
    }
    if crate::conflicts::afterburner_running() {
        widgets::warn(ui, &p, "MSI Afterburner está abierto: su curva y su overclock pisan los de Control.");
    }
    if let Some(b) = c.gpu.busy.lock().unwrap().clone() {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(format!("{b}…"));
        });
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(300));
    }
    true
}

pub fn fans(c: &mut ControlApp, ui: &mut Ui) {
    let p = c.pal;
    if !header(c, ui, "Ventiladores", "Curva de la gráfica por ADLX, la API del driver de AMD (lo que usa Adrenalin).") {
        return;
    }
    let app = c.app;
    let st = app.gpu.state();
    let Some(curve) = st.curve.clone() else {
        ui.spinner();
        return;
    };
    let mut f = app.shared.settings().gpu_fans.clone();
    let mut apply = false;
    card(ui, &p, "Modo", |ui| {
        let mut custom = f.custom;
        if segmented(ui, &p, &mut custom, &[(false, "Automático (de fábrica)"), (true, "Curva propia")]) {
            f.custom = custom;
            apply = true;
        }
    });
    let live = app.metrics.last().and_then(|m| m.gpu).map(|g| (g.temperature.unwrap_or(0.0), g.fan_rpm.unwrap_or(0)));
    card(ui, &p, if f.custom { "Curva" } else { "Curva de fábrica" }, |ui| {
        let mut pts = if f.custom { f.points.clone().unwrap_or(curve.current.clone()) } else { curve.default.clone() };
        if f.custom {
            ui.horizontal(|ui| {
                for (name, preset) in PRESETS {
                    if ui.button(name).clicked() && pts.len() == 5 {
                        pts = preset.iter().map(|(t, s)| FanPoint { temperature: *t, speed: (*s).max(curve.speed.min) }).collect();
                        apply = true;
                    }
                }
                if ui.button("Copiar la de fábrica").clicked() {
                    pts = curve.default.clone();
                    apply = true;
                }
            });
        }
        let released = widgets::fan_curve(ui, &p, &mut pts, (curve.temp.min, curve.temp.max), (curve.speed.min, curve.speed.max), live);
        if f.custom {
            if released {
                apply = true;
            }
            f.points = Some(pts);
        }
        if let Some((t, rpm)) = live {
            ui.label(RichText::new(format!("Ahora: {t:.0} °C · {rpm} RPM")).color(p.ink_soft));
        }
        hint(ui, &p, &format!(
            "Velocidad {}–{} %, temperatura {}–{} °C. El driver rechaza una curva cuya temperatura baja de un punto al siguiente.",
            curve.speed.min, curve.speed.max, curve.temp.min, curve.temp.max
        ));
    });
    if curve.zero_rpm_supported {
        card(ui, &p, "Cero RPM", |ui| {
            if f.custom {
                apply |= ui.checkbox(&mut f.zero_rpm, "Detener el ventilador con la gráfica fría").changed();
            } else {
                ui.label(if curve.default_zero_rpm { "De fábrica: activado" } else { "De fábrica: desactivado" });
            }
            hint(ui, &p, "Lo decide el firmware: el ventilador para por debajo de ~50 °C y arranca al calentarse.");
        });
    }
    card(ui, &p, "", |ui| {
        hint(ui, &p, "En el driver de AMD la curva propia solo existe junto al ajuste manual. Si elegís un perfil u overclock automático, Control copia sus valores y los repone después de poner la curva, así se mantienen los dos.");
    });
    app.shared.settings().gpu_fans = f;
    if apply {
        app.shared.save_soon();
        let gpu = app.gpu.clone();
        run_busy(c, "Aplicando la curva", move || gpu.apply_fans());
    }
}

fn knob(ui: &mut Ui, label: &str, k: &Knob, value: &mut Option<i32>, suffix: &str) -> bool {
    let mut v = value.unwrap_or(k.value);
    let mut changed = false;
    row(ui, label, |ui| {
        let r = ui.add(egui::Slider::new(&mut v, k.range.min..=k.range.max).step_by(k.range.step.max(1) as f64).suffix(suffix));
        if r.changed() {
            *value = Some(v);
            changed = true;
        }
        if let Some(d) = k.default {
            if v != d && ui.small_button("↺").on_hover_text(format!("De fábrica: {d}{suffix}")).clicked() {
                *value = Some(d);
                changed = true;
            }
        }
    });
    changed
}

pub fn tuning(c: &mut ControlApp, ui: &mut Ui) {
    let p = c.pal;
    if !header(c, ui, "Overclock", "Perfiles del driver, overclock automático y ajuste manual, como Adrenalin.") {
        return;
    }
    let app = c.app;
    let st = app.gpu.state();
    let Some(t) = st.tuning.clone() else {
        ui.spinner();
        return;
    };
    let (wanted, origin) = {
        let s = app.shared.settings();
        (s.gpu_tuning, s.gpu_tuning_origin)
    };
    let busy = c.gpu.busy.lock().unwrap().is_some();
    oc_profiles(c, ui, busy);
    card(ui, &p, "Perfil", |ui| {
        let current = match t.current {
            GpuTuning::Unknown if t.at_factory => "De fábrica".to_string(),
            GpuTuning::Unknown => "Ajuste manual".to_string(),
            x => format!("{x:?}"),
        };
        let origin_text = if wanted == GpuTuning::Manual && origin != GpuTuning::Unknown { format!(" (valores de {})", name(origin)) } else { String::new() };
        ui.label(format!("En la gráfica: {current}{origin_text}"));
        ui.add_enabled_ui(!busy, |ui| {
            ui.horizontal_wrapped(|ui| {
                let mut pick = |ui: &mut Ui, t: GpuTuning, ok: bool, label: &str| {
                    if ok && ui.selectable_label(wanted == t, label).clicked() {
                        app.shared.settings().gpu_oc_active = None;
                        let gpu = app.gpu.clone();
                        let lbl = if matches!(t, GpuTuning::AutoOverclock | GpuTuning::AutoUndervolt) { "El driver calcula el ajuste (hasta 2 min)" } else { "Aplicando el perfil" };
                        run_busy(c, lbl, move || gpu.set_tuning(t));
                        c.gpu.manual = None;
                    }
                };
                pick(ui, GpuTuning::Quiet, t.quiet, "Silencioso");
                pick(ui, GpuTuning::Balanced, t.balanced, "Equilibrado");
                pick(ui, GpuTuning::Rage, t.rage, "Rage");
                pick(ui, GpuTuning::AutoOverclock, t.auto_overclock, "Overclock automático");
                pick(ui, GpuTuning::AutoUndervolt, t.auto_undervolt, "Undervolt automático");
            });
            if ui.button("Volver todo a fábrica").clicked() {
                let gpu = app.gpu.clone();
                run_busy(c, "Volviendo a fábrica", move || gpu.apply_oc_profile(None));
                c.gpu.manual = None;
            }
        });
        hint(ui, &p, "Son los modos que ofrecen Gigabyte Control Center y Adrenalin para esta tarjeta. Se reaplican al iniciar.");
    });
    let Some(info) = st.manual.clone() else {
        card(ui, &p, "Ajuste manual", |ui| hint(ui, &p, "Esta gráfica no admite ajuste manual por ADLX."));
        return;
    };
    if c.gpu.manual.is_none() {
        c.gpu.manual = Some(info.values());
    }
    let mut m = c.gpu.manual.clone().unwrap();
    let mut changed = false;
    card(ui, &p, "Ajuste manual", |ui| {
        hint(ui, &p, "Mismos controles que Adrenalin > Rendimiento > Ajuste. En RDNA 4 la frecuencia es un desplazamiento sobre la de fábrica.");
        if let Some(k) = &info.max_frequency {
            changed |= knob(ui, if k.range.min < 0 { "Frecuencia máx. (desplaz.)" } else { "Frecuencia máxima" }, k, &mut m.max_frequency, " MHz");
        }
        if let Some(k) = &info.min_frequency {
            changed |= knob(ui, "Frecuencia mínima", k, &mut m.min_frequency, " MHz");
        }
        if let Some(k) = &info.voltage {
            changed |= knob(ui, if k.range.min < 0 { "Voltaje (desplaz.)" } else { "Voltaje" }, k, &mut m.voltage, " mV");
        }
        if let Some(k) = &info.vram_max {
            changed |= knob(ui, "VRAM máxima", k, &mut m.vram_max, " MHz");
        }
        if !info.memory_timings.is_empty() {
            row(ui, "Tiempos de memoria", |ui| {
                let mut v = m.memory_timing.unwrap_or(0);
                for (val, label) in [(0, "Normal"), (1, "Rápidos"), (2, "Rápidos nivel 2"), (3, "Automático")] {
                    if info.memory_timings.contains(&val) && ui.selectable_label(v == val, label).clicked() {
                        v = val;
                        m.memory_timing = Some(v);
                        changed = true;
                    }
                }
            });
        }
        if let Some(k) = &info.power_limit {
            changed |= knob(ui, "Límite de potencia", k, &mut m.power_limit, " %");
        }
        if let Some(k) = &info.tdc_limit {
            changed |= knob(ui, "Límite de corriente", k, &mut m.tdc_limit, " %");
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add_enabled_ui(!busy, |ui| {
                if widgets::cta(ui, &p, "Aplicar ajuste manual").clicked() {
                    {
                        let mut s = app.shared.settings();
                        s.gpu_manual = m.clone();
                        s.gpu_tuning_origin = GpuTuning::Unknown;
                        // Sigue puesto el perfil solo si los valores son los suyos.
                        let same = s.gpu_oc_active.as_ref().is_some_and(|n| s.gpu_oc_profiles.iter().any(|p| &p.name == n && p.manual == m));
                        if !same {
                            s.gpu_oc_active = None;
                        }
                    }
                    let gpu = app.gpu.clone();
                    run_busy(c, "Aplicando el ajuste manual", move || gpu.set_tuning(GpuTuning::Manual));
                }
                if ui.button("Descartar cambios").clicked() {
                    c.gpu.manual = Some(info.values());
                }
            });
        });
        widgets::warn(ui, &p, "Un overclock o undervolt inestable puede colgar juegos o el driver. Si pasa, Windows reinicia el driver y la gráfica vuelve a fábrica: bajá los valores o usá \"Volver todo a fábrica\".");
    });
    if changed {
        c.gpu.manual = Some(m);
    }
}

/// Perfiles de overclock: ponerlos con un clic, guardar el ajuste manual como uno nuevo,
/// actualizar o borrar. "Sin overclock" deja la grafica de fabrica.
fn oc_profiles(c: &mut ControlApp, ui: &mut Ui, busy: bool) {
    let p = c.pal;
    let app = c.app;
    let (profiles, active) = {
        let s = app.shared.settings();
        (s.gpu_oc_profiles.clone(), s.gpu_oc_active.clone())
    };
    let editing = c.gpu.manual.clone();
    let mut apply: Option<Option<String>> = None;
    let mut delete: Option<String> = None;
    let mut update: Option<String> = None;
    let mut save_new: Option<String> = None;
    card(ui, &p, "Perfiles de overclock", |ui| {
        ui.add_enabled_ui(!busy, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.selectable_label(active.is_none(), "Sin overclock").on_hover_text("La gráfica de fábrica (y así arranca)").clicked() && active.is_some() {
                    apply = Some(None);
                }
                for pr in &profiles {
                    let on = active.as_deref() == Some(pr.name.as_str());
                    let r = ui.selectable_label(on, &pr.name).on_hover_text(describe(&pr.manual));
                    if r.clicked() && !on {
                        apply = Some(Some(pr.name.clone()));
                    }
                    r.context_menu(|ui| {
                        if editing.is_some() && ui.button("Guardar aquí los valores del ajuste manual").clicked() {
                            update = Some(pr.name.clone());
                            ui.close();
                        }
                        if ui.button("Borrar perfil").clicked() {
                            delete = Some(pr.name.clone());
                            ui.close();
                        }
                    });
                }
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut c.gpu.new_profile).hint_text("Nombre del perfil").desired_width(180.0));
                let name = c.gpu.new_profile.trim().to_string();
                let ok = !name.is_empty() && editing.is_some();
                if ui.add_enabled(ok, egui::Button::new("Guardar el ajuste manual como perfil")).clicked() {
                    save_new = Some(name);
                }
            });
        });
        hint(ui, &p, "El perfil puesto se reaplica al iniciar Control; con \"Sin overclock\" la gráfica arranca de fábrica. También se cambian desde el icono de la bandeja. Clic derecho en un perfil para actualizarlo o borrarlo.");
    });

    if let Some(name) = save_new.or(update) {
        if let Some(m) = editing {
            let mut s = app.shared.settings();
            match s.gpu_oc_profiles.iter_mut().find(|p| p.name == name) {
                Some(pr) => pr.manual = m,
                None => s.gpu_oc_profiles.push(crate::settings::GpuOcProfile { name: name.clone(), manual: m }),
            }
            drop(s);
            app.shared.save_soon();
            c.gpu.new_profile.clear();
            notify(&c.notice, format!("Perfil \"{name}\" guardado. Ponelo con un clic para aplicarlo."), false);
        }
    }
    if let Some(name) = delete {
        let mut s = app.shared.settings();
        s.gpu_oc_profiles.retain(|p| p.name != name);
        // Borrar el perfil puesto no cambia la grafica: queda como ajuste manual suelto.
        if s.gpu_oc_active.as_deref() == Some(name.as_str()) {
            s.gpu_oc_active = None;
        }
        drop(s);
        app.shared.save_soon();
    }
    if let Some(target) = apply {
        let gpu = app.gpu.clone();
        let label = match &target {
            Some(n) => format!("Poniendo el perfil {n}"),
            None => "Quitando el overclock".to_string(),
        };
        run_busy(c, &label, move || gpu.apply_oc_profile(target.as_deref()));
        c.gpu.manual = None;
    }
}

/// Resumen de un perfil para el texto emergente.
fn describe(m: &GpuManual) -> String {
    let mut parts = Vec::new();
    if let Some(v) = m.max_frequency {
        parts.push(format!("Frecuencia {v:+} MHz"));
    }
    if let Some(v) = m.voltage {
        parts.push(format!("Voltaje {v:+} mV"));
    }
    if let Some(v) = m.vram_max {
        parts.push(format!("VRAM {v} MHz"));
    }
    if let Some(v) = m.memory_timing {
        parts.push(format!("Tiempos {}", if v == 0 { "normales" } else { "rápidos" }));
    }
    if let Some(v) = m.power_limit {
        parts.push(format!("Potencia {v:+} %"));
    }
    if parts.is_empty() {
        "Valores de fábrica".into()
    } else {
        parts.join(" · ")
    }
}

fn name(t: GpuTuning) -> &'static str {
    match t {
        GpuTuning::Quiet => "Silencioso",
        GpuTuning::Balanced => "Equilibrado",
        GpuTuning::Rage => "Rage",
        GpuTuning::AutoOverclock => "overclock automático",
        GpuTuning::AutoUndervolt => "undervolt automático",
        GpuTuning::Manual => "ajuste manual",
        GpuTuning::Unknown => "fábrica",
    }
}

pub fn metrics(c: &mut ControlApp, ui: &mut Ui) {
    let p = c.pal;
    let app = c.app;
    widgets::title(ui, &p, "Métricas", "FPS, gráfica, CPU y RAM, encima de los juegos (Ctrl+Shift+O). Medidos como MSI Afterburner y RivaTuner.");
    let snap = app.metrics.last();
    card(ui, &p, "En vivo", |ui| match &snap {
        None => {
            ui.spinner();
        }
        Some(s) => {
            egui::Grid::new("vivo").num_columns(4).spacing([24.0, 6.0]).show(ui, |ui| {
                for (i, item) in crate::metrics::CATALOG.iter().filter(|m| m.key != "frame_graph" && m.key != "cpu_cores").enumerate() {
                    ui.label(RichText::new(format!("{} {}", item.group, item.label)).color(p.ink_soft));
                    ui.label(crate::metrics::value(s, item.key, true).unwrap_or("—".into()));
                    if i % 2 == 1 {
                        ui.end_row();
                    }
                }
            });
            if !app.metrics.frame_times.load(std::sync::atomic::Ordering::Relaxed) {
                hint(ui, &p, "Sin administrador no hay tiempos de cuadro por ETW: FPS del driver, sin 1 % bajo.");
            }
            if !app.metrics.cpu_temperature.load(std::sync::atomic::Ordering::Relaxed) {
                hint(ui, &p, "Temperatura, reloj y consumo del Ryzen: hacen falta PawnIO y administrador.");
            }
        }
    });

    let in_game_profile = app.games.active_profile().filter(|g| g.use_metrics).map(|g| g.name);
    if let Some(n) = &in_game_profile {
        widgets::warn(ui, &p, &format!("Ahora manda el perfil de {n}: estos son los ajustes generales."));
    }
    let mut m = app.shared.settings().metrics.clone();
    let before = m.clone();
    card(ui, &p, "Overlay", |ui| {
        ui.checkbox(&mut m.overlay, "Mostrar las métricas en pantalla (Ctrl+Shift+O)");
        ui.checkbox(&mut m.only_in_games, "Solo cuando hay un juego abierto");
        row(ui, "Posición", |ui| {
            egui::ComboBox::from_id_salt("esquina").selected_text(m.corner.clone()).show_ui(ui, |ui| {
                for k in ["arriba-izq", "arriba-centro", "arriba-der", "abajo-izq", "abajo-centro", "abajo-der"] {
                    ui.selectable_value(&mut m.corner, k.to_string(), k);
                }
            });
            let mons = crate::layered::monitors().len().max(1);
            egui::ComboBox::from_id_salt("monitor").selected_text(format!("Monitor {}", m.monitor + 1)).show_ui(ui, |ui| {
                for i in 0..mons as i32 {
                    ui.selectable_value(&mut m.monitor, i, format!("Monitor {}{}", i + 1, if i == 0 { " (principal)" } else { "" }));
                }
            });
        });
        row(ui, "Distancia al borde", |ui| {
            ui.add(egui::DragValue::new(&mut m.offset_x).range(0..=2000).prefix("x "));
            ui.add(egui::DragValue::new(&mut m.offset_y).range(0..=2000).prefix("y "));
        });
        row(ui, "Disposición", |ui| {
            for (k, l) in [("grupos", "Por grupos"), ("lista", "Una por línea"), ("linea", "Todo en una línea")] {
                if ui.selectable_label(m.layout == k, l).clicked() {
                    m.layout = k.into();
                }
            }
        });
    });
    card(ui, &p, "Qué se muestra", |ui| {
        hint(ui, &p, "Marcá las métricas; con ▲ ▼ cambiás el orden.");
        let ordered: Vec<&'static crate::metrics::Item> = crate::metrics::ordered(&m);
        let mut order: Vec<String> = ordered.iter().map(|i| i.key.to_string()).collect();
        let mut moved = None;
        for (i, item) in ordered.iter().enumerate() {
            ui.horizontal(|ui| {
                let mut on = m.shown.iter().any(|k| k == item.key);
                if ui.checkbox(&mut on, format!("{} · {}", item.group, item.label)).changed() {
                    if on {
                        m.shown.push(item.key.into());
                    } else {
                        m.shown.retain(|k| k != item.key);
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if i + 1 < ordered.len() && ui.small_button("▼").clicked() {
                        moved = Some((i, i + 1));
                    }
                    if i > 0 && ui.small_button("▲").clicked() {
                        moved = Some((i, i - 1));
                    }
                });
            });
        }
        if let Some((a, b)) = moved {
            order.swap(a, b);
            m.order = order;
        }
    });
    card(ui, &p, "Estilo", |ui| {
        if c.gpu.fonts.is_none() {
            c.gpu.fonts = Some(crate::fonts::families());
        }
        row(ui, "Fuente", |ui| {
            egui::ComboBox::from_id_salt("fuente").selected_text(m.font_family.clone()).width(260.0).height(400.0).show_ui(ui, |ui| {
                for f in c.gpu.fonts.as_ref().unwrap() {
                    ui.selectable_value(&mut m.font_family, f.clone(), f);
                }
            });
            ui.checkbox(&mut m.bold, "Negrita");
        });
        row(ui, "Tamaño", |ui| ui.add(egui::Slider::new(&mut m.font_size, 8..=40)));
        row(ui, "Colores", |ui| {
            let mut lc = crate::util::Rgb::parse(if m.label_color.is_empty() { "#D6CCAE" } else { &m.label_color });
            ui.label("Etiquetas");
            if widgets::color(ui, &mut lc) {
                m.label_color = lc.hex();
            }
            let mut vc = crate::util::Rgb::parse(&m.value_color);
            ui.label("Valores");
            if widgets::color(ui, &mut vc) {
                m.value_color = vc.hex();
            }
            let mut bc = crate::util::Rgb::parse(&m.background_color);
            ui.label("Fondo");
            if widgets::color(ui, &mut bc) {
                m.background_color = bc.hex();
            }
        });
        row(ui, "Opacidad del fondo", |ui| ui.add(egui::Slider::new(&mut m.background_opacity, 0..=100).suffix(" %")));
        row(ui, "Esquinas", |ui| ui.add(egui::Slider::new(&mut m.corner_radius, 0..=24)));
        ui.horizontal(|ui| {
            ui.checkbox(&mut m.shadow, "Sombra");
            ui.checkbox(&mut m.show_labels, "Etiquetas");
            ui.checkbox(&mut m.show_units, "Unidades");
        });
        ui.horizontal(|ui| {
            ui.checkbox(&mut m.fps_colors, "FPS con color: amarillo bajo");
            ui.add(egui::DragValue::new(&mut m.fps_warn).range(1..=500));
            ui.label("y rojo bajo");
            ui.add(egui::DragValue::new(&mut m.fps_bad).range(1..=500));
        });
        row(ui, "Gráfico de cuadros", |ui| {
            ui.add(egui::DragValue::new(&mut m.graph_width).range(60..=600).suffix(" px de ancho"));
            ui.add(egui::DragValue::new(&mut m.graph_height).range(16..=200).suffix(" px de alto"));
            let mut gc = crate::util::Rgb::parse(if m.graph_color.is_empty() { &m.value_color } else { &m.graph_color });
            if widgets::color(ui, &mut gc) {
                m.graph_color = gc.hex();
            }
        });
        let mut avg = app.shared.settings().fps_averaging_ms;
        row(ui, "Promedio de FPS", |ui| {
            if ui.add(egui::Slider::new(&mut avg, 100..=2000).step_by(100.0).suffix(" ms")).changed() {
                app.shared.settings().fps_averaging_ms = avg;
                app.shared.save_soon();
            }
        });
        hint(ui, &p, "Como el \"Framerate averaging interval\" de RivaTuner (1000 ms de fábrica).");
    });
    card(ui, &p, "Vista previa", |ui| {
        let stale = c.gpu.preview.as_ref().map(|(pm, _)| *pm != m).unwrap_or(true);
        if stale {
            if let Some(pm) = crate::render::overlay(&snap.clone().unwrap_or_else(crate::render::sample), &m, 1.0) {
                let img = egui::ColorImage::from_rgba_premultiplied([pm.width() as usize, pm.height() as usize], pm.data());
                let tex = ui.ctx().load_texture("vista-previa", img, egui::TextureOptions::LINEAR);
                c.gpu.preview = Some((m.clone(), tex));
            }
        }
        egui::Frame::new().fill(egui::Color32::from_rgb(0x30, 0x46, 0x5C)).corner_radius(egui::CornerRadius::same(10)).inner_margin(egui::Margin::same(16)).show(ui, |ui| {
            if let Some((_, tex)) = &c.gpu.preview {
                ui.image((tex.id(), tex.size_vec2()));
            }
        });
    });
    let _ = c.gpu.drag_order;
    if m != before {
        app.shared.settings().metrics = m;
        app.shared.save_soon();
        crate::overlay::rebuild();
    }
}
