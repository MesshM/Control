//! Dibujo del overlay de metricas (y del aviso de DPI) en un mapa de bits con tiny-skia y
//! ab_glyph. El mismo dibujo va a la ventana transparente encima de los juegos y a la vista
//! previa de la pagina de Metricas.

use ab_glyph::{Font, FontVec, PxScale, ScaleFont};
use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Rect, Stroke, Transform};

use crate::metrics::{lines, OverlayLine, Snapshot, Tone};
use crate::settings::MetricsProfile;
use crate::util::Rgb;

pub const GOOD: Rgb = Rgb::new(0x4C, 0xD9, 0x64);
pub const WARN: Rgb = Rgb::new(0xFF, 0xC8, 0x3D);
pub const BAD: Rgb = Rgb::new(0xFF, 0x4D, 0x4D);
/// Acento del tema oscuro de Control (el overlay va sobre juegos, casi siempre oscuros).
pub const ACCENT: Rgb = Rgb::new(0xD6, 0xCC, 0xAE);

fn color(c: Rgb, a: f32) -> Color {
    Color::from_rgba8(c.r, c.g, c.b, (a.clamp(0.0, 1.0) * 255.0) as u8)
}

fn parse(hex: &str, fallback: Rgb) -> Rgb {
    if hex.trim_start_matches('#').len() == 6 {
        Rgb::parse(hex)
    } else {
        fallback
    }
}

/// Ancho de un texto en pixeles.
pub fn measure(font: &FontVec, px: f32, text: &str) -> f32 {
    let f = font.as_scaled(PxScale::from(px));
    let mut w = 0.0;
    let mut prev = None;
    for c in text.chars() {
        let g = f.glyph_id(c);
        if let Some(p) = prev {
            w += f.kern(p, g);
        }
        w += f.h_advance(g);
        prev = Some(g);
    }
    w
}

/// Escribe un texto con la linea base en `y`.
pub fn draw_text(pm: &mut Pixmap, font: &FontVec, px: f32, x: f32, y: f32, text: &str, c: Rgb, alpha: f32) {
    let f = font.as_scaled(PxScale::from(px));
    let (w, h) = (pm.width() as i32, pm.height() as i32);
    let data = pm.data_mut();
    let mut pen = x;
    let mut prev = None;
    for ch in text.chars() {
        let id = f.glyph_id(ch);
        if let Some(p) = prev {
            pen += f.kern(p, id);
        }
        let glyph = id.with_scale_and_position(PxScale::from(px), ab_glyph::point(pen, y));
        pen += f.h_advance(id);
        prev = Some(id);
        let Some(outline) = font.outline_glyph(glyph) else { continue };
        let b = outline.px_bounds();
        outline.draw(|gx, gy, cov| {
            let px_ = b.min.x as i32 + gx as i32;
            let py = b.min.y as i32 + gy as i32;
            if px_ < 0 || py < 0 || px_ >= w || py >= h {
                return;
            }
            let a = (cov * alpha).clamp(0.0, 1.0);
            if a <= 0.0 {
                return;
            }
            let i = ((py * w + px_) * 4) as usize;
            // Fuente sobre destino, premultiplicado.
            let inv = 1.0 - a;
            data[i] = (c.r as f32 * a + data[i] as f32 * inv) as u8;
            data[i + 1] = (c.g as f32 * a + data[i + 1] as f32 * inv) as u8;
            data[i + 2] = (c.b as f32 * a + data[i + 2] as f32 * inv) as u8;
            data[i + 3] = (255.0 * a + data[i + 3] as f32 * inv) as u8;
        });
    }
}

fn rounded(pb: &mut PathBuilder, x: f32, y: f32, w: f32, h: f32, r: f32) {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    if r <= 0.0 {
        if let Some(rect) = Rect::from_xywh(x, y, w, h) {
            pb.push_rect(rect);
        }
        return;
    }
    let k = 0.5523 * r;
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
}

/// Rectangulo redondeado relleno.
pub fn fill_rounded(pm: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32, c: Color) {
    let mut pb = PathBuilder::new();
    rounded(&mut pb, x, y, w, h, r);
    if let Some(path) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color(c);
        paint.anti_alias = true;
        pm.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
    }
}

/// Dibuja el overlay. `scale`: escala de la pantalla (DPI / 96). None si no hay nada que mostrar.
pub fn overlay(s: &Snapshot, p: &MetricsProfile, scale: f32) -> Option<Pixmap> {
    let lines: Vec<OverlayLine> = lines(s, p);
    if lines.is_empty() {
        return None;
    }
    let font_v = crate::fonts::load(&p.font_family, p.bold)?;
    let font_l = crate::fonts::load(&p.font_family, true).unwrap_or_else(|| font_v.clone());
    let px = p.font_size.clamp(8, 48) as f32 * scale;
    let line_h = (px * 1.32).ceil();
    let label_c = parse(&p.label_color, ACCENT);
    let value_c = parse(&p.value_color, Rgb::new(255, 255, 255));
    let graph_c = parse(&p.graph_color, value_c);
    let labels = p.show_labels && p.layout != "linea";
    let gap = "   ";
    let gap_w = measure(&font_v, px, gap);
    let label_w = if labels {
        lines.iter().filter(|l| !l.graph).map(|l| measure(&font_l, px, &l.label)).fold(0.0, f32::max)
    } else {
        0.0
    };
    let label_gap = if labels && label_w > 0.0 { 12.0 * scale } else { 0.0 };
    let gw = (p.graph_width.max(60) as f32) * scale;
    let gh = (p.graph_height.max(16) as f32) * scale;
    let mut content_w: f32 = 0.0;
    let mut content_h: f32 = 0.0;
    for l in &lines {
        if l.graph {
            content_w = content_w.max(gw);
            content_h += gh + 6.0 * scale;
        } else {
            let w: f32 = l.values.iter().map(|v| measure(&font_v, px, &v.text)).sum::<f32>()
                + gap_w * l.values.len().saturating_sub(1) as f32;
            let lw = if labels && !l.label.is_empty() { label_w + label_gap } else { 0.0 };
            content_w = content_w.max(lw + w);
            content_h += line_h;
        }
    }
    let has_bg = p.background_opacity > 0;
    let (pl, pt, pr, pb_) = if has_bg { (10.0, 6.0, 12.0, 6.0) } else { (2.0, 2.0, 2.0, 2.0) };
    let w = (content_w + (pl + pr) * scale).ceil() as u32 + 2;
    let h = (content_h + (pt + pb_) * scale).ceil() as u32 + 2;
    let mut pm = Pixmap::new(w.max(4), h.max(4))?;
    if has_bg {
        let bg = parse(&p.background_color, Rgb::new(0x10, 0x10, 0x14));
        fill_rounded(&mut pm, 0.0, 0.0, w as f32, h as f32, p.corner_radius.max(0) as f32 * scale, color(bg, p.background_opacity as f32 / 100.0));
    }
    let mut y = pt * scale;
    let ascent = font_v.as_scaled(PxScale::from(px)).ascent();
    for l in &lines {
        let x0 = pl * scale;
        if l.graph {
            if let Some(f) = &s.frames {
                graph(&mut pm, &f.recent, x0, y + 3.0 * scale, gw, gh, graph_c, scale);
            }
            y += gh + 6.0 * scale;
            continue;
        }
        let base = y + (line_h - px) / 2.0 + ascent;
        let mut x = x0;
        if labels && !l.label.is_empty() {
            if p.shadow {
                draw_text(&mut pm, &font_l, px, x, base + scale, &l.label, Rgb::new(0, 0, 0), 0.75);
            }
            draw_text(&mut pm, &font_l, px, x, base, &l.label, label_c, 1.0);
            x += label_w + label_gap;
        }
        for (i, v) in l.values.iter().enumerate() {
            if i > 0 {
                x += gap_w;
            }
            let c = match v.tone {
                Tone::Good => GOOD,
                Tone::Warn => WARN,
                Tone::Bad => BAD,
                Tone::Normal => value_c,
            };
            if p.shadow {
                draw_text(&mut pm, &font_v, px, x, base + scale, &v.text, Rgb::new(0, 0, 0), 0.75);
            }
            draw_text(&mut pm, &font_v, px, x, base, &v.text, c, 1.0);
            x += measure(&font_v, px, &v.text);
        }
        y += line_h;
    }
    Some(pm)
}

/// Grafico de tiempos de cuadro: de 0 al doble de la mediana (un tiron se ve aunque el
/// resto este plano).
fn graph(pm: &mut Pixmap, ms: &[f32], x: f32, y: f32, w: f32, h: f32, c: Rgb, scale: f32) {
    if ms.len() < 2 {
        return;
    }
    let mut sorted = ms.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let top = (sorted[sorted.len() / 2] * 2.0).max(4.0);
    if let Some(r) = Rect::from_xywh(x, y + h / 2.0, w, scale.max(1.0)) {
        let mut paint = Paint::default();
        paint.set_color(Color::from_rgba8(255, 255, 255, 50));
        pm.fill_rect(r, &paint, Transform::identity(), None);
    }
    let mut pb = PathBuilder::new();
    for (i, v) in ms.iter().enumerate() {
        let px = x + i as f32 * (w - 1.0) / (ms.len() - 1) as f32;
        let py = y + h - 1.0 - (v / top).min(1.0) * (h - 2.0);
        if i == 0 {
            pb.move_to(px, py);
        } else {
            pb.line_to(px, py);
        }
    }
    if let Some(path) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color(color(c, 1.0));
        paint.anti_alias = true;
        let stroke = Stroke { width: 1.4 * scale, line_join: tiny_skia::LineJoin::Round, ..Default::default() };
        pm.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

/// Datos de ejemplo para la vista previa (como en Colmillo).
pub fn sample() -> Snapshot {
    let mut seed = 7u32;
    let mut rnd = || {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        (seed >> 16) as f32 / 65535.0
    };
    let recent: Vec<f32> = (0..160).map(|i| 6.9 + rnd() * 0.8 + if i % 53 == 0 { 9.0 } else { 0.0 }).collect();
    Snapshot {
        gpu: Some(crate::adlx::GpuMetrics {
            usage: Some(97.0),
            clock: Some(3120),
            vram_clock: Some(2518),
            vram_mb: Some(9830),
            power: Some(160.0),
            board_power: Some(168.0),
            voltage: Some(1050),
            temperature: Some(64.0),
            hotspot: Some(78.0),
            fan_rpm: Some(1620),
            fps: Some(144),
            cpu_usage: Some(38.0),
            system_ram_mb: Some(15400),
        }),
        cpu_total: crate::cpu::CoreReading { index: usize::MAX, usage: 38.0, mhz: 4650.0 },
        cores: vec![
            crate::cpu::CoreReading { index: 0, usage: 52.0, mhz: 4700.0 },
            crate::cpu::CoreReading { index: 1, usage: 31.0, mhz: 4650.0 },
        ],
        cpu_tctl: Some(71.0),
        cpu_ccds: vec![69.0],
        cpu_power: Some(76.0),
        ram_used_mb: 15400.0,
        ram_total_mb: 32768.0,
        frames: Some(crate::frametimes::FrameStats {
            pid: 0,
            fps: 144.0,
            average: 141.0,
            low1: 112.0,
            low01: 96.0,
            min: 128.0,
            max: 151.0,
            frame_time_ms: 6.9,
            recent,
        }),
    }
}

/// El aviso de DPI: "1600 DPI" y las etapas como puntos.
pub fn dpi_toast(dpi: i32, stage: usize, stages: usize, scale: f32) -> Option<Pixmap> {
    let font = crate::fonts::load("Segoe UI Variable Display", true)?;
    let px = 22.0 * scale;
    let text = format!("{dpi} DPI");
    let tw = measure(&font, px, &text);
    let w = (tw + 48.0 * scale).max(150.0 * scale).ceil() as u32;
    let h = (74.0 * scale).ceil() as u32;
    let mut pm = Pixmap::new(w, h)?;
    fill_rounded(&mut pm, 0.0, 0.0, w as f32, h as f32, 14.0 * scale, Color::from_rgba8(0x1B, 0x1C, 0x21, 235));
    let ascent = font.as_scaled(PxScale::from(px)).ascent();
    draw_text(&mut pm, &font, px, (w as f32 - tw) / 2.0, 14.0 * scale + ascent, &text, Rgb::new(0xF4, 0xF5, 0xF8), 1.0);
    let n = stages.max(1);
    let dot = 7.0 * scale;
    let gap = 7.0 * scale;
    let total = n as f32 * dot + (n - 1) as f32 * gap;
    let mut x = (w as f32 - total) / 2.0;
    let y = h as f32 - 20.0 * scale;
    for i in 0..n {
        let c = if i + 1 == stage { Color::from_rgba8(0xD6, 0xCC, 0xAE, 255) } else { Color::from_rgba8(0x5A, 0x5C, 0x61, 255) };
        fill_rounded(&mut pm, x, y, dot, dot, dot / 2.0, c);
        x += dot + gap;
    }
    Some(pm)
}
