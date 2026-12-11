//! Pagina de la RAM (estado, luz y lo que la pisa).

use egui::Ui;

use super::widgets::{self, card, hint};
use super::ControlApp;

pub fn ram(c: &mut ControlApp, ui: &mut Ui) {
    let p = c.pal;
    let app = c.app;
    widgets::title(ui, &p, "Kingston FURY", "Luz de la RAM por SMBus con PawnIO, con la secuencia de MSI Center.");
    card(ui, &p, "Estado", |ui| {
        ui.label(app.ram.status());
        if !app.elevated {
            widgets::warn(ui, &p, "Control no corre como administrador: PawnIO no atiende y la RAM no se puede controlar.");
            if ui.button("Abrir como administrador").clicked() {
                if crate::system::relaunch_elevated() {
                    app.quit();
                }
            }
        }
        if crate::pawnio::find_library().is_none() {
            widgets::warn(ui, &p, "Falta PawnIO (driver firmado y de código abierto).");
            if ui.button("Instalar PawnIO (winget)").clicked() {
                crate::system::run(std::path::Path::new("winget.exe"), "install --id namazso.PawnIO -e --accept-package-agreements --accept-source-agreements");
            }
        }
        ui.horizontal(|ui| {
            if ui.button("Buscar de nuevo").clicked() {
                app.ram.recheck();
            }
            if ui.button("Volver a aplicar la luz").clicked() {
                app.ram.apply(None);
            }
        });
    });
    card(ui, &p, "Luz", |ui| {
        hint(ui, &p, "Los efectos de la RAM están en Iluminación (por separado tiene arcoíris, dinámico, cometa, llama, crepúsculo y paleta propia).");
        if ui.button("Ir a Iluminación").clicked() {
            c.page = super::Page::Lighting;
        }
    });
    card(ui, &p, "Programas que pisan la luz", |ui| {
        let mut stop = app.shared.settings().stop_lighting_conflicts;
        if ui.checkbox(&mut stop, "Detener al iniciar el servicio de Kingston FURY CTRL y Mystic Light (MSI Center)").changed() {
            app.shared.settings().stop_lighting_conflicts = stop;
            app.shared.save_soon();
        }
        let fury = crate::conflicts::fury_service_running();
        let mystic = crate::util::running("LEDKeeper2");
        ui.label(format!(
            "Servicio de Kingston: {} · Mystic Light: {}",
            if fury { "corriendo" } else { "detenido" },
            if mystic { "abierto" } else { "cerrado" }
        ));
        if (fury || mystic) && app.elevated && ui.button("Detenerlos ahora").clicked() {
            crate::util::spawn("conflictos", crate::conflicts::stop_ram_conflicts);
        }
        hint(ui, &p, "El servicio de Kingston reaplica su efecto y escribe el bus con su propio driver. Se detiene, no se deshabilita.");
    });
}
