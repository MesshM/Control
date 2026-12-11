//! Programas que tambien controlan la luz y pisan la de Control.
//!
//! - `FURYController_Service` (Kingston FURY CTRL / MSI Center) reaplica su efecto y escribe el
//!   SMBus con su propio driver. Se detiene, no se deshabilita.
//! - `LEDKeeper2` (Mystic Light de MSI Center) reescribe la RAM al abrirse.
//! - Gigabyte Control Center (GCC) con su RGB Fusion pisa la luz de la grafica.
//! - Razer Synapse vuelve el mouse a modo driver e impone su luz.
//! - MSI Afterburner con su curva pisa la de los ventiladores.

use crate::util::{kill_by_name, running, services};

pub const FURY_SERVICE: &str = "FURYController_Service";

const LIGHTING_APPS: [(&str, &str); 3] =
    [("FURYCTRL", "Kingston FURY CTRL"), ("LEDKeeper2", "Mystic Light de MSI Center"), ("GCC", "Gigabyte Control Center")];

pub fn fury_service_running() -> bool {
    services::state(FURY_SERVICE) == services::RUNNING
}

/// Detiene el servicio de Kingston y cierra LEDKeeper2. Solo con administrador.
pub fn stop_ram_conflicts() {
    if fury_service_running() {
        crate::log::device(if services::stop(FURY_SERVICE) {
            "RAM: servicio de Kingston FURY detenido"
        } else {
            "RAM: no se pudo detener el servicio de Kingston FURY"
        });
    }
    if running("LEDKeeper2") {
        crate::log::device(if kill_by_name("LEDKeeper2", 3000) > 0 {
            "RAM: LEDKeeper2 de Mystic Light cerrado"
        } else {
            "RAM: no se pudo cerrar LEDKeeper2"
        });
    }
}

/// Nombres de los programas abiertos que pueden pisar la luz.
pub fn lighting_apps() -> Vec<String> {
    let mut found: Vec<String> =
        LIGHTING_APPS.iter().filter(|(p, _)| running(p)).map(|(_, n)| n.to_string()).collect();
    if fury_service_running() {
        found.push("servicio de Kingston FURY".into());
    }
    found
}

pub fn synapse_running() -> bool {
    running("RazerAppEngine")
}

pub fn close_synapse() {
    kill_by_name("RazerAppEngine", 2000);
}

pub fn afterburner_running() -> bool {
    running("MSIAfterburner")
}

pub fn ghub_running() -> bool {
    running("lghub") || running("lghub_agent") || running("lghub_system_tray")
}

pub fn close_ghub() {
    for p in ["lghub", "lghub_agent", "lghub_system_tray", "lghub_updater"] {
        kill_by_name(p, 2000);
    }
}
