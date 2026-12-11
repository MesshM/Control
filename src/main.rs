#![cfg_attr(not(test), windows_subsystem = "windows")]

//! Control: una sola app liviana para el mouse Razer Cobra, la RAM Kingston FURY, la grafica
//! Gigabyte RX 9060 XT (luz, ventiladores, overclock y metricas) y los audifonos Logitech G432.
//! Reemplaza a Razer Synapse, Kingston FURY CTRL, MSI Center, MSI Afterburner + RivaTuner,
//! Gigabyte Control Center, el ajuste de AMD Adrenalin y Logitech G HUB.

mod adlx;
mod app;
mod conflicts;
mod core;
mod cpu;
mod fonts;
mod frametimes;
mod games;
mod gpu;
mod gpulight;
mod headset;
mod hid;
mod input;
mod layered;
mod log;
mod metrics;
mod mouse;
mod net;
mod overlay;
mod pawnio;
mod probe;
mod ram;
mod razer;
mod registry;
mod render;
mod settings;
mod system;
mod toast;
mod tray;
mod ui;
mod updates;
mod util;
mod winmouse;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Threading::CreateMutexW;

/// Engancha la consola de la terminal que lanzo el programa (es una app de ventana).
pub fn attach_console() {
    use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

fn has(args: &[String], flag: &str) -> bool {
    args.iter().any(|a| a == flag)
}

/// Mutex de instancia unica. None si ya hay otra corriendo.
fn single_instance() -> Option<windows::Win32::Foundation::HANDLE> {
    let name = util::wide(r"Local\Control");
    unsafe {
        let h = CreateMutexW(None, true, PCWSTR(name.as_ptr())).ok()?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = windows::Win32::Foundation::CloseHandle(h);
            None
        } else {
            Some(h)
        }
    }
}

/// Instala esta copia (o la deja instalada) y quita Colmillo. Devuelve si se copio.
fn install_and_migrate() -> bool {
    let installed = system::install_self();
    log::device(format!(
        "Instalación: {}",
        match &installed {
            Some(p) => format!("copiada a {}", p.display()),
            None => "ya estaba en su lugar".into(),
        }
    ));
    if util::is_elevated() {
        system::retire_colmillo();
    }
    installed.is_some()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::panic::set_hook(Box::new(|info| {
        log::error(format!("Error inesperado: {info}"));
    }));
    if args.first().map(|s| s.as_str()) == Some("--probar") {
        std::process::exit(probe::run(&args[1..]));
    }
    if has(&args, "--desinstalar") {
        system::remove_startup();
        registry::delete_tree(registry::Hive::CurrentUser, r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Control");
        if let Some(a) = std::env::var_os("APPDATA") {
            let _ = std::fs::remove_file(std::path::PathBuf::from(a).join(r"Microsoft\Windows\Start Menu\Programs\Control.lnk"));
        }
        tray::broadcast("Control.Cerrar");
        return;
    }

    // Arrancado por la tarea vieja de Colmillo (o con --instalar): instalar y migrar.
    let me = system::exe_path().to_string_lossy().to_lowercase();
    let from_colmillo = me.contains(r"\colmillo\bin\") || me.ends_with(r"\colmillo.exe");
    if has(&args, "--instalar") || from_colmillo {
        let copied = install_and_migrate();
        let exe = system::installed_exe();
        if util::is_elevated() {
            // Las tareas apuntan a la copia instalada: se crean desde ella.
            let _ = std::process::Command::new(&exe).arg("--registrar-tareas").status();
            tray::broadcast("Control.Cerrar");
            util::sleep_ms(800);
            if !system::run_task(false) {
                system::run(&exe, "");
            }
            return;
        } else if copied {
            system::run(&exe, "");
            return;
        }
    }
    let settings = settings::AppSettings::load();
    if has(&args, "--registrar-tareas") {
        system::set_start_with_windows(settings.start_with_windows);
        log::device(format!(
            "Tareas: \"Control Abrir\"{} creadas",
            if settings.start_with_windows { " y \"Control\" (al iniciar sesión)" } else { "" }
        ));
        return;
    }

    let Some(mutex) = single_instance() else {
        // Ya hay una en la bandeja: que muestre su ventana. Una sin elevar no puede abrir objetos
        // de una elevada, pero si mandarle el mensaje registrado (lo acepta su ventana).
        if !has(&args, "--bandeja") {
            tray::broadcast("Control.Mostrar");
        }
        return;
    };

    // Sin elevar y con la tarea creada: se relanza por la tarea (elevada, sin UAC).
    if !util::is_elevated() && !has(&args, "--sin-elevar") && system::has_startup_task() {
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(mutex);
        }
        if system::run_task(has(&args, "--bandeja")) {
            return;
        }
    }

    let tray_only = has(&args, "--bandeja");
    let app = app::App::create(settings);
    tray::start();
    layered::start();
    input::start(Box::new(overlay::toggle));
    fonts::preload();
    app.start_services();
    if util::is_elevated() {
        // Mantiene las tareas al dia con esta copia (por si se movio).
        let start = app.shared.settings().start_with_windows;
        let cmd = system::task_command(system::OPEN_TASK).unwrap_or_default();
        if cmd.to_lowercase() != system::exe_path().to_string_lossy().to_lowercase() {
            util::spawn("tareas", move || system::set_start_with_windows(start));
        }
    }

    let viewport = egui::ViewportBuilder::default()
        .with_title("Control")
        .with_inner_size([1120.0, 780.0])
        .with_min_inner_size([880.0, 560.0])
        .with_visible(!tray_only)
        // En la bandeja nace fuera de la pantalla: eframe la muestra tras el primer cuadro.
        .with_position(if tray_only { [-32000.0, -32000.0] } else { [120.0, 60.0] })
        .with_icon(ui::icon().unwrap_or_default());
    let options = eframe::NativeOptions { viewport, centered: !tray_only, persist_window: false, ..Default::default() };
    if !tray_only {
        app.show_window();
    }
    let result = eframe::run_native("Control", options, Box::new(move |cc| Ok(Box::new(ui::ControlApp::new(cc, app)))));
    if let Err(e) = result {
        log::error(format!("No se pudo abrir la ventana: {e}"));
        // Sin ventana (sin OpenGL) Control sigue en la bandeja.
        loop {
            std::thread::sleep(std::time::Duration::from_secs(3600));
        }
    }
    app.quit();
}
