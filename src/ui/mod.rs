//! Interfaz de Control (egui). La ventana se esconde en la bandeja al cerrarla; mientras esta
//! oculta egui no dibuja nada.

mod devices;
mod games;
mod gpu;
mod headset;
mod lighting;
mod mouse;
mod settings;
pub mod widgets;

use std::sync::{Arc, Mutex};

use egui::{Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Frame, Margin, RichText, Stroke, Vec2};

use crate::app::App;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Lighting,
    MousePerformance,
    MouseButtons,
    Macros,
    Pointer,
    GpuFans,
    GpuTuning,
    Metrics,
    Ram,
    Headset,
    Games,
    Settings,
}

/// Paleta (la de GenI/Colmillo).
#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Color32,
    pub panel: Color32,
    pub panel2: Color32,
    pub ink: Color32,
    pub ink_soft: Color32,
    pub ink_faint: Color32,
    pub accent: Color32,
    pub accent_strong: Color32,
    pub on_accent: Color32,
    pub line: Color32,
    pub field: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub danger: Color32,
    pub dark: bool,
}

pub const DARK: Palette = Palette {
    bg: Color32::from_rgb(0x1B, 0x1C, 0x21),
    panel: Color32::from_rgb(0x22, 0x23, 0x29),
    panel2: Color32::from_rgb(0x13, 0x14, 0x18),
    ink: Color32::from_rgb(0xE6, 0xE8, 0xEC),
    ink_soft: Color32::from_rgb(0xA8, 0xAA, 0xB0),
    ink_faint: Color32::from_rgb(0x75, 0x77, 0x7D),
    accent: Color32::from_rgb(0xD6, 0xCC, 0xAE),
    accent_strong: Color32::from_rgb(0xE8, 0xDF, 0xC4),
    on_accent: Color32::from_rgb(0x1A, 0x1B, 0x20),
    line: Color32::from_rgb(0x3A, 0x3B, 0x41),
    field: Color32::from_rgb(0x2A, 0x2B, 0x31),
    ok: Color32::from_rgb(0x5C, 0xC4, 0x8F),
    warn: Color32::from_rgb(0xE8, 0xC2, 0x7A),
    danger: Color32::from_rgb(0xE7, 0x76, 0x6A),
    dark: true,
};

pub const LIGHT: Palette = Palette {
    bg: Color32::from_rgb(0xFB, 0xFA, 0xF5),
    panel: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    panel2: Color32::from_rgb(0xF7, 0xF3, 0xE8),
    ink: Color32::from_rgb(0x3A, 0x2A, 0x2B),
    ink_soft: Color32::from_rgb(0x6E, 0x5E, 0x5E),
    ink_faint: Color32::from_rgb(0xA0, 0x92, 0x92),
    accent: Color32::from_rgb(0xAE, 0x1E, 0x3C),
    accent_strong: Color32::from_rgb(0x93, 0x13, 0x2F),
    on_accent: Color32::WHITE,
    line: Color32::from_rgb(0xDD, 0xD2, 0xD1),
    field: Color32::from_rgb(0xF3, 0xEE, 0xE6),
    ok: Color32::from_rgb(0x3F, 0xAE, 0x7E),
    warn: Color32::from_rgb(0xB8, 0x86, 0x2E),
    danger: Color32::from_rgb(0xC9, 0x50, 0x2B),
    dark: false,
};

/// Mensaje corto abajo (resultado de una accion).
#[derive(Clone, Default)]
pub struct Notice {
    pub text: String,
    pub error: bool,
    pub at: Option<std::time::Instant>,
}

pub type NoticeRef = Arc<Mutex<Notice>>;

pub fn notify(n: &NoticeRef, text: impl Into<String>, error: bool) {
    *n.lock().unwrap() = Notice { text: text.into(), error, at: Some(std::time::Instant::now()) };
    if let Some(a) = crate::app::get() {
        a.shared.notify.changed();
    }
}

pub struct ControlApp {
    pub app: &'static Arc<App>,
    pub page: Page,
    pub pal: Palette,
    pub notice: NoticeRef,
    theme_applied: Option<bool>,
    pub lighting: lighting::State,
    pub mouse: mouse::State,
    pub gpu: gpu::State,
    pub headset: headset::State,
    pub games: games::State,
    pub settings: settings::State,
    monitoring: Option<Page>,
    hidden_once: bool,
    recenter: bool,
}

fn load_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let dir = std::path::PathBuf::from(std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into())).join("Fonts");
    let mut add = |name: &str, file: &str| -> bool {
        match std::fs::read(dir.join(file)) {
            Ok(data) => {
                fonts.font_data.insert(name.into(), Arc::new(FontData::from_owned(data)));
                true
            }
            Err(_) => false,
        }
    };
    let regular = add("segoe", "segoeui.ttf");
    let semibold = add("segoe-sb", "seguisb.ttf");
    let symbols = add("simbolos", "seguisym.ttf");
    if regular {
        fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "segoe".into());
    }
    if symbols {
        fonts.families.entry(FontFamily::Proportional).or_default().push("simbolos".into());
    }
    let mut strong = vec![if semibold { "segoe-sb".to_string() } else { "segoe".to_string() }];
    if symbols {
        strong.push("simbolos".into());
    }
    strong.extend(fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default());
    fonts.families.insert(FontFamily::Name("fuerte".into()), strong);
    ctx.set_fonts(fonts);
}

impl ControlApp {
    pub fn new(cc: &eframe::CreationContext<'_>, app: &'static Arc<App>) -> Self {
        load_fonts(&cc.egui_ctx);
        app.shared.notify.set(cc.egui_ctx.clone());
        let mut me = ControlApp {
            app,
            page: Page::Lighting,
            pal: DARK,
            notice: Arc::new(Mutex::new(Notice::default())),
            theme_applied: None,
            lighting: Default::default(),
            mouse: Default::default(),
            gpu: Default::default(),
            headset: Default::default(),
            games: Default::default(),
            settings: Default::default(),
            monitoring: None,
            hidden_once: false,
            recenter: false,
        };
        me.apply_theme(&cc.egui_ctx);
        // --pagina <nombre>: abre directo en esa pagina (pruebas y accesos directos).
        let args: Vec<String> = std::env::args().collect();
        if let Some(i) = args.iter().position(|a| a == "--pagina") {
            me.page = match args.get(i + 1).map(|s| s.as_str()).unwrap_or("") {
                "rendimiento" => Page::MousePerformance,
                "botones" => Page::MouseButtons,
                "macros" => Page::Macros,
                "puntero" => Page::Pointer,
                "ventiladores" => Page::GpuFans,
                "overclock" => Page::GpuTuning,
                "metricas" => Page::Metrics,
                "ram" => Page::Ram,
                "audifonos" => Page::Headset,
                "juegos" => Page::Games,
                "ajustes" => Page::Settings,
                _ => Page::Lighting,
            };
        }
        me
    }

    fn wants_dark(&self) -> bool {
        match self.app.shared.settings().theme.as_str() {
            "oscuro" => true,
            "claro" => false,
            _ => !crate::system::system_light_theme(),
        }
    }

    fn apply_theme(&mut self, ctx: &egui::Context) {
        let dark = self.wants_dark();
        if self.theme_applied == Some(dark) {
            return;
        }
        self.theme_applied = Some(dark);
        self.pal = if dark { DARK } else { LIGHT };
        let p = self.pal;
        let mut v = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
        v.panel_fill = p.bg;
        v.window_fill = p.panel;
        v.extreme_bg_color = p.field;
        v.faint_bg_color = p.panel2;
        v.override_text_color = Some(p.ink);
        v.selection.bg_fill = p.accent.gamma_multiply(0.45);
        v.selection.stroke = Stroke::new(1.0, p.accent);
        v.hyperlink_color = p.accent;
        v.window_corner_radius = CornerRadius::same(14);
        v.menu_corner_radius = CornerRadius::same(10);
        for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            w.corner_radius = CornerRadius::same(8);
        }
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.line);
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.ink);
        v.widgets.inactive.bg_fill = p.field;
        v.widgets.inactive.weak_bg_fill = p.field;
        v.widgets.inactive.fg_stroke = Stroke::new(1.0, p.ink);
        v.widgets.hovered.bg_fill = p.field.gamma_multiply(1.2);
        v.widgets.hovered.weak_bg_fill = p.line;
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, p.accent.gamma_multiply(0.6));
        v.widgets.active.bg_fill = p.accent;
        v.widgets.active.weak_bg_fill = p.accent.gamma_multiply(0.5);
        v.slider_trailing_fill = true;
        ctx.set_visuals(v);
        ctx.global_style_mut(|s| {
            s.spacing.item_spacing = Vec2::new(10.0, 9.0);
            s.spacing.button_padding = Vec2::new(12.0, 6.0);
            s.spacing.slider_width = 260.0;
            s.spacing.interact_size.y = 28.0;
            s.text_styles.insert(egui::TextStyle::Body, egui::FontId::proportional(14.5));
            s.text_styles.insert(egui::TextStyle::Button, egui::FontId::proportional(14.0));
            s.text_styles.insert(egui::TextStyle::Small, egui::FontId::proportional(12.0));
            s.text_styles.insert(egui::TextStyle::Heading, egui::FontId::new(24.0, FontFamily::Name("fuerte".into())));
        });
    }

    /// Paginas que necesitan ADLX abierto o metricas en vivo.
    fn sync_monitoring(&mut self) {
        let wants = matches!(self.page, Page::GpuFans | Page::GpuTuning | Page::Metrics);
        let current = self.monitoring;
        if wants && current.is_none() {
            self.app.gpu.begin_monitor();
            self.app.gpu.ensure_connected();
            if self.page == Page::Metrics || self.page == Page::GpuFans {
                self.app.metrics.start();
            }
            self.monitoring = Some(self.page);
        } else if !wants && current.is_some() {
            self.app.gpu.end_monitor();
            if matches!(current, Some(Page::Metrics) | Some(Page::GpuFans)) {
                self.app.metrics.stop();
            }
            self.monitoring = None;
        } else if wants && current != Some(self.page) {
            // Cambio entre paginas de la grafica: las metricas segun la nueva.
            let had = matches!(current, Some(Page::Metrics) | Some(Page::GpuFans));
            let has = matches!(self.page, Page::Metrics | Page::GpuFans);
            if has && !had {
                self.app.metrics.start();
            } else if had && !has {
                self.app.metrics.stop();
            }
            self.monitoring = Some(self.page);
        }
    }

    fn nav(&mut self, ui: &mut egui::Ui) {
        let p = self.pal;
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            ui.label(RichText::new("Control").family(FontFamily::Name("fuerte".into())).size(22.0).color(p.ink));
        });
        ui.add_space(14.0);
        let app = self.app;
        let item = |ui: &mut egui::Ui, page: &mut Page, target: Page, label: &str, status: Option<(String, Color32)>| {
            let selected = *page == target;
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), if status.is_some() { 44.0 } else { 32.0 }), egui::Sense::click());
            let fill = if selected {
                p.accent.gamma_multiply(if p.dark { 0.16 } else { 0.12 })
            } else if resp.hovered() {
                p.line.gamma_multiply(0.5)
            } else {
                Color32::TRANSPARENT
            };
            ui.painter().rect_filled(rect, CornerRadius::same(10), fill);
            let text_color = if selected { p.ink } else { p.ink_soft };
            let font = if selected { egui::FontId::new(14.5, FontFamily::Name("fuerte".into())) } else { egui::FontId::proportional(14.5) };
            let y = if status.is_some() { rect.top() + 14.0 } else { rect.center().y };
            ui.painter().text(egui::pos2(rect.left() + 12.0, y), egui::Align2::LEFT_CENTER, label, font, text_color);
            if let Some((s, c)) = status {
                ui.painter().circle_filled(egui::pos2(rect.left() + 15.0, rect.top() + 31.0), 3.5, c);
                ui.painter().text(egui::pos2(rect.left() + 25.0, rect.top() + 31.0), egui::Align2::LEFT_CENTER, s, egui::FontId::proportional(11.5), p.ink_faint);
            }
            if resp.clicked() {
                *page = target;
            }
        };
        let st = |ok: bool, s: String| Some((s, if ok { p.ok } else { p.ink_faint }));
        let mut page = self.page;
        item(ui, &mut page, Page::Lighting, "Iluminación", None);
        ui.add_space(6.0);
        widgets::nav_header(ui, &p, "Mouse");
        let ms = app.mouse.state();
        item(ui, &mut page, Page::MousePerformance, "Razer Cobra", st(ms.connected, if ms.connected { "Conectado".into() } else { "Desconectado".into() }));
        if matches!(page, Page::MousePerformance | Page::MouseButtons | Page::Macros | Page::Pointer) {
            ui.indent("sub-mouse", |ui| {
                item(ui, &mut page, Page::MousePerformance, "Rendimiento", None);
                item(ui, &mut page, Page::MouseButtons, "Botones", None);
                item(ui, &mut page, Page::Macros, "Macros", None);
                item(ui, &mut page, Page::Pointer, "Puntero de Windows", None);
            });
        }
        widgets::nav_header(ui, &p, "Gráfica");
        let gs = app.gpu.state();
        let gname = if gs.available { gs.name.replace("AMD Radeon ", "") } else { app.gpu.status() };
        item(ui, &mut page, Page::GpuFans, "Radeon", st(gs.available, gname));
        if matches!(page, Page::GpuFans | Page::GpuTuning | Page::Metrics) {
            ui.indent("sub-gpu", |ui| {
                item(ui, &mut page, Page::GpuFans, "Ventiladores", None);
                item(ui, &mut page, Page::GpuTuning, "Overclock", None);
                item(ui, &mut page, Page::Metrics, "Métricas", None);
            });
        }
        widgets::nav_header(ui, &p, "Memoria");
        item(ui, &mut page, Page::Ram, "Kingston FURY", st(app.ram.available(), app.ram.status()));
        widgets::nav_header(ui, &p, "Audio");
        item(ui, &mut page, Page::Headset, "Logitech G432", st(app.headset.available(), app.headset.status()));
        ui.add_space(6.0);
        item(ui, &mut page, Page::Games, "Juegos", app.games.active().map(|g| (format!("Jugando {}", g.name), p.ok)));
        item(ui, &mut page, Page::Settings, "Ajustes", None);
        self.page = page;
    }
}

impl eframe::App for ControlApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if ctx.input(|i| i.viewport().close_requested()) && !self.app.quitting() {
            let to_tray = self.app.shared.settings().close_to_tray;
            if to_tray {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.app.hide_window();
                self.page_closed();
            } else {
                self.app.quit();
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if !self.app.window_visible() && !self.hidden_once {
            // Arranco en la bandeja: eframe la acaba de mostrar fuera de la pantalla.
            self.hidden_once = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            self.recenter = true;
            return;
        }
        self.hidden_once = true;
        if self.recenter && self.app.window_visible() {
            self.recenter = false;
            let (w, h) = unsafe {
                use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
                (GetSystemMetrics(SM_CXSCREEN) as f32, GetSystemMetrics(SM_CYSCREEN) as f32)
            };
            let ppp = ctx.pixels_per_point();
            let (ww, wh) = (1120.0, 780.0);
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(((w / ppp - ww) / 2.0).max(0.0), ((h / ppp - wh) / 2.0).max(0.0))));
        }
        self.apply_theme(&ctx);
        self.sync_monitoring();
        let p = self.pal;
        egui::Panel::left("nav")
            .exact_size(226.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().fill(p.panel2).inner_margin(Margin::symmetric(12, 0)))
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| self.nav(ui));
            });
        egui::CentralPanel::default().frame(Frame::new().fill(p.bg).inner_margin(Margin { left: 28, right: 20, top: 22, bottom: 10 })).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.set_max_width(860.0);
                match self.page {
                    Page::Lighting => lighting::show(self, ui),
                    Page::MousePerformance => mouse::performance(self, ui),
                    Page::MouseButtons => mouse::buttons(self, ui),
                    Page::Macros => mouse::macros(self, ui),
                    Page::Pointer => mouse::pointer(self, ui),
                    Page::GpuFans => gpu::fans(self, ui),
                    Page::GpuTuning => gpu::tuning(self, ui),
                    Page::Metrics => gpu::metrics(self, ui),
                    Page::Ram => devices::ram(self, ui),
                    Page::Headset => headset::show(self, ui),
                    Page::Games => games::show(self, ui),
                    Page::Settings => settings::show(self, ui),
                }
                ui.add_space(30.0);
            });
        });
        // Aviso de la ultima accion, abajo.
        let n = self.notice.lock().unwrap().clone();
        if let Some(at) = n.at {
            if at.elapsed().as_secs_f32() < 6.0 {
                egui::Area::new(egui::Id::new("aviso")).anchor(egui::Align2::CENTER_BOTTOM, Vec2::new(113.0, -18.0)).show(&ctx, |ui| {
                    Frame::new()
                        .fill(if n.error { p.danger } else { p.panel })
                        .stroke(Stroke::new(1.0, p.line))
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(Margin::symmetric(16, 10))
                        .show(ui, |ui| {
                            ui.label(RichText::new(&n.text).color(if n.error { Color32::WHITE } else { p.ink }));
                        });
                });
                ctx.request_repaint_after(std::time::Duration::from_millis(500));
            }
        }
        // Con metricas en vivo, redibuja cada segundo.
        if self.monitoring.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(1000));
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.app.shared.save_now();
    }
}

impl ControlApp {
    fn page_closed(&mut self) {
        if self.monitoring.is_some() {
            self.app.gpu.end_monitor();
            if matches!(self.monitoring, Some(Page::Metrics) | Some(Page::GpuFans)) {
                self.app.metrics.stop();
            }
            self.monitoring = None;
        }
    }
}

/// Icono de la ventana (el de la marca).
pub fn icon() -> Option<egui::IconData> {
    let bytes = include_bytes!("../../Assets/isotipo.png");
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    Some(egui::IconData { width: img.width(), height: img.height(), rgba: img.into_raw() })
}
