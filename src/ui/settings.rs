//! Ajustes: tema, inicio con Windows, actualizaciones, drivers de AMD y el registro.

use std::sync::{Arc, Mutex};

use egui::{RichText, Ui};

use super::widgets::{self, card, hint, row, segmented};
use super::{notify, ControlApp};
use crate::updates::{Driver, Update};

#[derive(Default)]
pub struct State {
    update: Arc<Mutex<UpdateState>>,
    drivers: Arc<Mutex<DriverState>>,
    log: Option<(std::time::Instant, Vec<String>)>,
}

#[derive(Default)]
struct UpdateState {
    checking: bool,
    found: Option<Update>,
    checked: bool,
    progress: Option<f64>,
    error: Option<String>,
}

#[derive(Default)]
struct DriverState {
    checking: bool,
    list: Option<Vec<Driver>>,
    progress: Option<(String, f64)>,
}

pub fn show(c: &mut ControlApp, ui: &mut Ui) {
    let p = c.pal;
    let app = c.app;
    widgets::title(ui, &p, "Ajustes", &format!("Control {} · {}", env!("CARGO_PKG_VERSION"), if app.elevated { "administrador" } else { "sin administrador" }));
    let mut s = app.shared.settings().clone();
    let before = s.clone();
    card(ui, &p, "Apariencia", |ui| {
        let mut theme = s.theme.clone();
        segmented(ui, &p, &mut theme, &[("sistema".to_string(), "Como Windows"), ("claro".to_string(), "Claro"), ("oscuro".to_string(), "Oscuro")]);
        s.theme = theme;
    });
    card(ui, &p, "Inicio", |ui| {
        if ui.checkbox(&mut s.start_with_windows, "Iniciar con Windows (en la bandeja)").changed() {
            let on = s.start_with_windows;
            crate::util::spawn("inicio", move || crate::system::set_start_with_windows(on));
        }
        ui.checkbox(&mut s.close_to_tray, "Al cerrar la ventana, seguir en la bandeja");
        if !app.elevated {
            widgets::warn(ui, &p, "Sin administrador no hay luz de la RAM, temperatura del CPU ni tiempos de cuadro.");
            if ui.button("Abrir como administrador").clicked() && crate::system::relaunch_elevated() {
                app.quit();
            }
        } else {
            hint(ui, &p, "Control corre como administrador por una tarea programada (sin preguntar cada vez).");
        }
    });
    card(ui, &p, "Iluminación en grupo", |ui| {
        row(ui, "Ritmo de la respiración de la RAM", |ui| {
            if ui.add(egui::Slider::new(&mut s.sync_breath_step, 1..=9)).drag_stopped() {
                app.shared.settings().sync_breath_step = s.sync_breath_step;
                app.apply_lighting_together();
            }
        });
        hint(ui, &p, "En \"todos juntos\" la respiración del mouse la fija su firmware; este valor hace que la RAM la siga (1 rápido, 9 lento).");
    });

    // Actualizaciones
    card(ui, &p, "Actualizaciones", |ui| {
        let u = c.settings.update.clone();
        let st = u.lock().unwrap();
        hint(ui, &p, "Es el único momento en que Control se conecta a internet, y solo a GitHub.");
        if st.checking {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Buscando…");
            });
        } else if let Some(f) = &st.found {
            ui.label(RichText::new(format!("Hay una versión nueva: {}", f.version)).family(widgets::strong()));
            if !f.notes.is_empty() {
                ui.label(RichText::new(&f.notes).color(p.ink_soft));
            }
            if let Some(pr) = st.progress {
                ui.add(egui::ProgressBar::new(pr as f32).show_percentage());
            } else {
                let f2 = f.clone();
                drop(st);
                if widgets::cta(ui, &p, "Bajar e instalar").clicked() {
                    let u2 = u.clone();
                    u2.lock().unwrap().progress = Some(0.0);
                    let notice = c.notice.clone();
                    crate::util::spawn("actualizar", move || {
                        let res = crate::updates::download(&f2, |x| u2.lock().unwrap().progress = Some(x));
                        match res.and_then(|file| crate::updates::install(&file, &f2.version)) {
                            Ok(()) => {
                                notify(&notice, "Actualizado: Control se vuelve a abrir.", false);
                                crate::system::run(&crate::system::installed_exe(), "--relanzado");
                                if let Some(a) = crate::app::get() {
                                    a.quit();
                                }
                            }
                            Err(e) => {
                                let mut g = u2.lock().unwrap();
                                g.progress = None;
                                g.error = Some(e);
                            }
                        }
                    });
                }
                return;
            }
        } else {
            if st.checked {
                ui.label("Tenés la última versión.");
            }
            if let Some(e) = &st.error {
                ui.label(RichText::new(e).color(p.danger));
            }
            drop(st);
            if ui.button("Buscar actualizaciones").clicked() {
                let u2 = u.clone();
                u2.lock().unwrap().checking = true;
                crate::util::spawn("buscar-actualizacion", move || {
                    let r = crate::updates::check();
                    let mut g = u2.lock().unwrap();
                    g.checking = false;
                    g.checked = true;
                    match r {
                        Ok(f) => g.found = f,
                        Err(e) => g.error = Some(e),
                    }
                });
            }
        }
    });

    // Drivers de AMD
    card(ui, &p, "Drivers de AMD", |ui| {
        hint(ui, &p, "Busca en amd.com el driver de la gráfica Radeon y del chipset Ryzen, lo baja, comprueba la firma de AMD y abre su instalador.");
        row(ui, "Instalación", |ui| {
            let mut v = s.driver_install.clone();
            segmented(ui, &p, &mut v, &[("abrir".to_string(), "Abrir el instalador"), ("silenciosa".to_string(), "Sin preguntas")]);
            s.driver_install = v;
        });
        let d = c.settings.drivers.clone();
        let st = d.lock().unwrap();
        if st.checking {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Leyendo amd.com…");
            });
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(300));
            return;
        }
        if let Some((what, pr)) = &st.progress {
            ui.label(format!("Bajando {what}"));
            ui.add(egui::ProgressBar::new(*pr as f32).show_percentage());
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(300));
            return;
        }
        let list = st.list.clone();
        drop(st);
        if let Some(list) = list {
            for drv in list {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{} · {}", drv.kind, drv.device)).family(widgets::strong()));
                    ui.label(format!("instalado {}", drv.installed.clone().unwrap_or("—".into())));
                    ui.label(format!("· amd.com {}", drv.latest.clone().unwrap_or("—".into())));
                    if drv.update_available() {
                        if widgets::cta(ui, &p, &format!("Instalar {}", drv.size.clone().unwrap_or_default())).clicked() {
                            let drv = drv.clone();
                            let d2 = d.clone();
                            let notice = c.notice.clone();
                            let silent = s.driver_install == "silenciosa";
                            d2.lock().unwrap().progress = Some((drv.detail.clone(), 0.0));
                            crate::util::spawn("driver", move || {
                                let r = crate::updates::download_driver(&drv, |x| {
                                    if let Some(pp) = d2.lock().unwrap().progress.as_mut() {
                                        pp.1 = x;
                                    }
                                }, || false);
                                d2.lock().unwrap().progress = None;
                                match r {
                                    Ok(file) => {
                                        crate::updates::install_driver(&drv, &file, silent);
                                        notify(&notice, format!("{}: instalador abierto.", drv.detail), false);
                                    }
                                    Err(e) => notify(&notice, e, true),
                                }
                            });
                        }
                    } else if drv.latest.is_some() {
                        widgets::badge(ui, "al día", p.ok);
                    }
                });
                if !drv.detail.is_empty() {
                    hint(ui, &p, &drv.detail);
                }
            }
        }
        if ui.button("Buscar drivers").clicked() {
            let d2 = d.clone();
            d2.lock().unwrap().checking = true;
            crate::util::spawn("buscar-drivers", move || {
                let l = crate::updates::check_drivers(false);
                let mut g = d2.lock().unwrap();
                g.checking = false;
                g.list = Some(l);
            });
        }
    });

    card(ui, &p, "Registro de dispositivos", |ui| {
        let stale = c.settings.log.as_ref().map(|(t, _)| t.elapsed().as_secs() > 3).unwrap_or(true);
        if stale {
            c.settings.log = Some((std::time::Instant::now(), crate::log::tail(14)));
        }
        egui::ScrollArea::vertical().max_height(220.0).id_salt("registro").show(ui, |ui| {
            for l in &c.settings.log.as_ref().unwrap().1 {
                ui.label(RichText::new(l).monospace().size(11.5).color(p.ink_soft));
            }
        });
        ui.horizontal(|ui| {
            if ui.button("Abrir la carpeta").clicked() {
                crate::system::open(&crate::util::data_dir().to_string_lossy());
            }
            ui.label(RichText::new(format!("Memoria de Control: {:.0} MB", crate::system::private_mb())).color(p.ink_faint));
        });
    });
    card(ui, &p, "", |ui| {
        ui.horizontal(|ui| {
            if ui.button(RichText::new("Salir de Control").color(p.danger)).clicked() {
                app.quit();
            }
        });
    });

    if s.theme != before.theme || s.close_to_tray != before.close_to_tray || s.start_with_windows != before.start_with_windows || s.driver_install != before.driver_install || s.sync_breath_step != before.sync_breath_step {
        let mut g = app.shared.settings();
        g.theme = s.theme;
        g.close_to_tray = s.close_to_tray;
        g.start_with_windows = s.start_with_windows;
        g.driver_install = s.driver_install;
        g.sync_breath_step = s.sync_breath_step;
        drop(g);
        app.shared.save_soon();
    }
    if c.settings.update.lock().unwrap().checking || c.settings.update.lock().unwrap().progress.is_some() {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(300));
    }
}
