//! Aviso abajo a la derecha al apretar el boton de DPI del mouse.

pub fn dpi(dpi: i32) {
    let (stage, stages) = crate::app::get()
        .map(|a| {
            let s = a.shared.settings();
            let st = &s.device.dpi_stages;
            (st.iter().position(|d| *d == dpi).map(|i| i + 1).unwrap_or(0), st.len())
        })
        .unwrap_or((0, 0));
    crate::layered::toast(dpi, stage, stages);
}
