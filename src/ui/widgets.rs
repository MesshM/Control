//! Piezas de la interfaz: tarjetas, titulos, color, curva de ventilador y curva del EQ.

use egui::{Color32, CornerRadius, FontFamily, Frame, Margin, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};

use super::Palette;
use crate::settings::FanPoint;
use crate::util::Rgb;

pub fn strong() -> FontFamily {
    FontFamily::Name("fuerte".into())
}

pub fn nav_header(ui: &mut Ui, p: &Palette, text: &str) {
    ui.add_space(8.0);
    ui.label(RichText::new(text.to_uppercase()).size(11.0).color(p.ink_faint));
}

/// Titulo de pagina con subtitulo.
pub fn title(ui: &mut Ui, p: &Palette, title: &str, subtitle: &str) {
    ui.label(RichText::new(title).family(strong()).size(26.0).color(p.ink));
    if !subtitle.is_empty() {
        ui.label(RichText::new(subtitle).color(p.ink_soft));
    }
    ui.add_space(10.0);
}

/// Tarjeta con titulo.
pub fn card<R>(ui: &mut Ui, p: &Palette, heading: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    let r = Frame::new()
        .fill(p.panel)
        .stroke(Stroke::new(1.0, p.line.gamma_multiply(0.7)))
        .corner_radius(CornerRadius::same(16))
        .inner_margin(Margin::same(18))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if !heading.is_empty() {
                ui.label(RichText::new(heading).family(strong()).size(16.0).color(p.ink));
                ui.add_space(4.0);
            }
            add(ui)
        });
    ui.add_space(12.0);
    r.inner
}

pub fn hint(ui: &mut Ui, p: &Palette, text: &str) {
    ui.label(RichText::new(text).size(12.5).color(p.ink_faint));
}

pub fn warn(ui: &mut Ui, p: &Palette, text: &str) {
    Frame::new().fill(p.warn.gamma_multiply(0.15)).corner_radius(CornerRadius::same(10)).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(text).color(p.ink));
    });
    ui.add_space(8.0);
}

/// Boton principal (relleno con el acento).
pub fn cta(ui: &mut Ui, p: &Palette, text: &str) -> egui::Response {
    ui.add(egui::Button::new(RichText::new(text).color(p.on_accent).family(strong())).fill(p.accent).corner_radius(CornerRadius::same(10)))
}

/// Selector de color sobre un Rgb.
pub fn color(ui: &mut Ui, c: &mut Rgb) -> bool {
    let mut a = [c.r, c.g, c.b];
    let r = ui.color_edit_button_srgb(&mut a);
    if a != [c.r, c.g, c.b] {
        *c = Rgb::new(a[0], a[1], a[2]);
        return true;
    }
    r.changed()
}

/// Fila "etiqueta: control" con ancho fijo para la etiqueta.
pub fn row<R>(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        ui.add_sized(Vec2::new(170.0, 24.0), egui::Label::new(label).truncate());
        add(ui)
    })
    .inner
}

/// Selector tipo pildora entre opciones.
pub fn segmented<T: PartialEq + Clone>(ui: &mut Ui, p: &Palette, value: &mut T, options: &[(T, &str)]) -> bool {
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        for (v, label) in options {
            let selected = *value == *v;
            let b = egui::Button::new(RichText::new(*label).color(if selected { p.on_accent } else { p.ink }))
                .fill(if selected { p.accent } else { p.field })
                .corner_radius(CornerRadius::same(14));
            if ui.add(b).clicked() && !selected {
                *value = v.clone();
                changed = true;
            }
        }
    });
    changed
}

/// Curva de ventilador de 5 puntos, arrastrable (como MSI Afterburner). Devuelve true al
/// soltar un punto (para aplicar) y marca `dragging` mientras se mueve.
pub fn fan_curve(
    ui: &mut Ui,
    p: &Palette,
    points: &mut [FanPoint],
    temp_range: (i32, i32),
    speed_range: (i32, i32),
    live: Option<(f64, i32)>,
) -> bool {
    let size = Vec2::new(ui.available_width().min(760.0), 260.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter_at(rect);
    let area = Rect::from_min_max(rect.min + Vec2::new(40.0, 10.0), rect.max - Vec2::new(12.0, 28.0));
    painter.rect_filled(area, CornerRadius::same(8), p.field);
    let (t0, t1) = (temp_range.0.min(20) as f32, temp_range.1.max(100) as f32);
    let (s0, s1) = (0.0f32, 100.0f32);
    let to_screen = |t: f32, s: f32| Pos2::new(area.left() + (t - t0) / (t1 - t0) * area.width(), area.bottom() - (s - s0) / (s1 - s0) * area.height());
    for s in (0..=100).step_by(20) {
        let y = to_screen(t0, s as f32).y;
        painter.line_segment([Pos2::new(area.left(), y), Pos2::new(area.right(), y)], Stroke::new(1.0, p.line.gamma_multiply(0.5)));
        painter.text(Pos2::new(area.left() - 6.0, y), egui::Align2::RIGHT_CENTER, format!("{s}%"), egui::FontId::proportional(11.0), p.ink_faint);
    }
    for t in (20..=100).step_by(10) {
        let x = to_screen(t as f32, 0.0).x;
        painter.line_segment([Pos2::new(x, area.top()), Pos2::new(x, area.bottom())], Stroke::new(1.0, p.line.gamma_multiply(0.3)));
        painter.text(Pos2::new(x, area.bottom() + 12.0), egui::Align2::CENTER_CENTER, format!("{t}°"), egui::FontId::proportional(11.0), p.ink_faint);
    }
    // Zona prohibida debajo del minimo del driver.
    let min_y = to_screen(t0, speed_range.0 as f32).y;
    painter.rect_filled(Rect::from_min_max(Pos2::new(area.left(), min_y), area.max), CornerRadius::ZERO, p.danger.gamma_multiply(0.06));
    let pts: Vec<Pos2> = points.iter().map(|q| to_screen(q.temperature as f32, q.speed as f32)).collect();
    let mut line = vec![Pos2::new(area.left(), pts.first().map(|x| x.y).unwrap_or(area.bottom()))];
    line.extend(pts.iter().copied());
    line.push(Pos2::new(area.right(), pts.last().map(|x| x.y).unwrap_or(area.bottom())));
    painter.add(egui::Shape::line(line, Stroke::new(2.5, p.accent)));
    if let Some((t, rpm)) = live {
        let x = to_screen(t as f32, 0.0).x;
        if x >= area.left() && x <= area.right() {
            painter.line_segment([Pos2::new(x, area.top()), Pos2::new(x, area.bottom())], Stroke::new(1.5, p.ok));
            painter.text(Pos2::new(x + 4.0, area.top() + 10.0), egui::Align2::LEFT_CENTER, format!("{t:.0} °C · {rpm} RPM"), egui::FontId::proportional(11.5), p.ok);
        }
    }
    let mut released = false;
    let n = points.len();
    for i in 0..n {
        let id = ui.id().with(("punto", i));
        let r = Rect::from_center_size(pts[i], Vec2::splat(18.0));
        let resp = ui.interact(r, id, Sense::drag());
        if resp.dragged() {
            if let Some(pos) = resp.interact_pointer_pos() {
                let t = (t0 + (pos.x - area.left()) / area.width() * (t1 - t0)).round() as i32;
                let s = (s1 - (pos.y - area.top()) / area.height() * (s1 - s0)).round() as i32;
                // Sin pasar a los vecinos: el driver rechaza una curva que baja.
                let lo_t = if i > 0 { points[i - 1].temperature + 1 } else { temp_range.0 };
                let hi_t = if i + 1 < n { points[i + 1].temperature - 1 } else { temp_range.1 };
                let lo_s = if i > 0 { points[i - 1].speed } else { speed_range.0 };
                let hi_s = if i + 1 < n { points[i + 1].speed } else { speed_range.1 };
                points[i].temperature = t.clamp(lo_t.max(temp_range.0), hi_t.min(temp_range.1).max(lo_t));
                points[i].speed = s.clamp(lo_s.max(speed_range.0), hi_s.min(speed_range.1).max(lo_s));
            }
        }
        if resp.drag_stopped() {
            released = true;
        }
        let hot = resp.hovered() || resp.dragged();
        painter.circle(pts[i], if hot { 8.0 } else { 6.5 }, p.panel, Stroke::new(2.5, p.accent));
        if hot {
            painter.text(
                pts[i] + Vec2::new(0.0, -16.0),
                egui::Align2::CENTER_CENTER,
                format!("{}° · {}%", points[i].temperature, points[i].speed),
                egui::FontId::proportional(12.0),
                p.ink,
            );
        }
    }
    released
}

/// Curva de respuesta del ecualizador (20 Hz - 20 kHz, ±12 dB).
pub fn eq_curve(ui: &mut Ui, p: &Palette, bands: &[crate::settings::EqBand]) {
    let size = Vec2::new(ui.available_width().min(760.0), 170.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter_at(rect);
    let area = Rect::from_min_max(rect.min + Vec2::new(36.0, 8.0), rect.max - Vec2::new(8.0, 22.0));
    painter.rect_filled(area, CornerRadius::same(8), p.field);
    let fx = |f: f64| area.left() + ((f.log10() - 20f64.log10()) / (20000f64.log10() - 20f64.log10())) as f32 * area.width();
    let dy = |db: f64| area.center().y - (db / 12.0) as f32 * area.height() / 2.0;
    for db in [-12, -6, 0, 6, 12] {
        let y = dy(db as f64);
        painter.line_segment([Pos2::new(area.left(), y), Pos2::new(area.right(), y)], Stroke::new(1.0, p.line.gamma_multiply(if db == 0 { 1.0 } else { 0.4 })));
        painter.text(Pos2::new(area.left() - 4.0, y), egui::Align2::RIGHT_CENTER, format!("{db:+}"), egui::FontId::proportional(10.5), p.ink_faint);
    }
    for (f, l) in [(100.0, "100"), (1000.0, "1k"), (10000.0, "10k")] {
        let x = fx(f);
        painter.line_segment([Pos2::new(x, area.top()), Pos2::new(x, area.bottom())], Stroke::new(1.0, p.line.gamma_multiply(0.3)));
        painter.text(Pos2::new(x, area.bottom() + 10.0), egui::Align2::CENTER_CENTER, l, egui::FontId::proportional(10.5), p.ink_faint);
    }
    let pts: Vec<Pos2> = (0..=200)
        .map(|i| {
            let f = 20.0 * (1000f64).powf(i as f64 / 200.0);
            Pos2::new(fx(f), dy(crate::headset::response_db(bands, f).clamp(-14.0, 14.0)))
        })
        .collect();
    painter.add(egui::Shape::line(pts, Stroke::new(2.5, p.accent)));
    for b in bands {
        painter.circle_filled(Pos2::new(fx(b.frequency as f64), dy(b.gain)), 4.0, p.accent);
    }
}

/// Insignia de estado.
pub fn badge(ui: &mut Ui, text: &str, fg: Color32) {
    Frame::new().fill(fg.gamma_multiply(0.15)).corner_radius(CornerRadius::same(10)).inner_margin(Margin::symmetric(10, 3)).show(ui, |ui| {
        ui.label(RichText::new(text).size(12.5).color(fg));
    });
}
