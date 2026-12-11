//! Overlay de metricas: decide si se muestra (activado, solo en juegos) y mantiene las
//! metricas corriendo mientras este activado.

use std::sync::atomic::{AtomicBool, Ordering};

static METRICS_ON: AtomicBool = AtomicBool::new(false);

/// Hay una lectura nueva: se redibuja.
pub fn refresh() {
    crate::layered::refresh_overlay();
}

/// Cambiaron los ajustes del overlay (o el perfil de juego): arranca o detiene las metricas.
pub fn rebuild() {
    let Some(app) = crate::app::get() else { return };
    let on = app.overlay_profile().overlay;
    let was = METRICS_ON.swap(on, Ordering::SeqCst);
    if on && !was {
        app.metrics.start();
    } else if !on && was {
        app.metrics.stop();
    }
    crate::layered::refresh_overlay();
}

/// Ctrl+Shift+O: muestra u oculta.
pub fn toggle() {
    let Some(app) = crate::app::get() else { return };
    app.toggle_overlay();
    rebuild();
}
