//! `control.exe --probar <parte>`: diagnostico por consola de cada parte, sin interfaz.
//! Sirve para probar contra el hardware real desde una terminal (o la tarea elevada).

use std::io::Write;

fn out(line: String) {
    println!("{line}");
    let _ = std::io::stdout().flush();
    if let Ok(path) = std::env::var("CONTROL_PROBE_LOG") {
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(f, "{line}");
        }
    }
}

macro_rules! p {
    ($($t:tt)*) => { out(format!($($t)*)) };
}

pub fn run(args: &[String]) -> i32 {
    crate::attach_console();
    let what = args.first().map(|s| s.as_str()).unwrap_or("todo");
    let rest = &args[args.len().min(1)..];
    p!("Control {} · elevado: {}", env!("CARGO_PKG_VERSION"), crate::util::is_elevated());
    match what {
        "gpu" => gpu(rest),
        "mouse" => mouse(rest),
        "ram" => ram(rest),
        "luzgpu" => gpu_light(rest),
        "cpu" => cpu(rest),
        "fps" => fps(rest),
        "audifonos" => headset(rest),
        "overlay" => {
            let out = rest.first().cloned().unwrap_or_else(|| "overlay.png".into());
            let mut prof = crate::settings::MetricsProfile::default();
            prof.shown = crate::metrics::CATALOG.iter().map(|i| i.key.to_string()).filter(|k| k != "cpu_cores").collect();
            for (i, layout) in ["grupos", "lista", "linea"].iter().enumerate() {
                prof.layout = layout.to_string();
                match crate::render::overlay(&crate::render::sample(), &prof, 1.25) {
                    Some(pm) => {
                        let f = out.replace(".png", &format!("-{i}.png"));
                        p!("{layout}: {}x{} -> {:?}", pm.width(), pm.height(), pm.save_png(&f).is_ok());
                    }
                    None => p!("{layout}: sin imagen"),
                }
            }
            if let Some(pm) = crate::render::dpi_toast(1600, 3, 5, 1.25) {
                let _ = pm.save_png(out.replace(".png", "-dpi.png"));
            }
        }
        _ => {
            gpu(&[]);
            mouse(&[]);
            cpu(&[]);
            headset(&[]);
        }
    }
    0
}

fn gpu(args: &[String]) {
    let Some(g) = crate::adlx::AmdGpu::open() else {
        p!("ADLX: no se abrió (sin driver de AMD o sin gráfica compatible)");
        return;
    };
    p!("ADLX: {} · VRAM {:?} MB", g.name, g.vram_total_mb);
    let c = g.read_curve();
    p!("Curva actual: {:?}", c.current);
    p!("Curva de fábrica: {:?}", c.default);
    p!("Rangos: velocidad {:?} temperatura {:?} · cero RPM {} (actual {}, fábrica {})", c.speed, c.temp, c.zero_rpm_supported, c.zero_rpm, c.default_zero_rpm);
    let t = g.read_tuning();
    p!("Tuning: {:?}", t);
    if g.manual_supported() {
        p!("Manual: {:#?}", g.read_manual());
    } else {
        p!("Manual: no admitido");
    }
    p!("Métricas: {:?}", g.read_metrics());
    match args.first().map(|s| s.as_str()) {
        Some("perfil") => {
            let t = match args.get(1).map(|s| s.as_str()) {
                Some("silencioso") => crate::settings::GpuTuning::Quiet,
                Some("equilibrado") => crate::settings::GpuTuning::Balanced,
                Some("rage") => crate::settings::GpuTuning::Rage,
                Some("auto-oc") => crate::settings::GpuTuning::AutoOverclock,
                Some("auto-uv") => crate::settings::GpuTuning::AutoUndervolt,
                _ => crate::settings::GpuTuning::Balanced,
            };
            let (e, reset) = g.set_tuning(t);
            p!("set_tuning({t:?}) -> {:?} reset={reset}", e);
            p!("Tuning ahora: {:?}", g.read_tuning());
            p!("Manual ahora: {:?}", g.manual_supported().then(|| g.read_manual()));
        }
        Some("manual") => {
            // manual clave=valor ... (max, min, volt, vram, power, tdc, timing)
            let mut m = crate::settings::GpuManual::default();
            for kv in &args[1..] {
                let Some((k, v)) = kv.split_once('=') else { continue };
                let v: i32 = v.parse().unwrap_or(0);
                match k {
                    "max" => m.max_frequency = Some(v),
                    "min" => m.min_frequency = Some(v),
                    "volt" => m.voltage = Some(v),
                    "vram" => m.vram_max = Some(v),
                    "power" => m.power_limit = Some(v),
                    "tdc" => m.tdc_limit = Some(v),
                    "timing" => m.memory_timing = Some(v),
                    _ => {}
                }
            }
            let errs = g.set_manual(&m);
            p!("set_manual({m:?}) -> {:?}", errs);
            p!("Manual ahora: {:#?}", g.read_manual());
            p!("Tuning ahora: {:?}", g.read_tuning());
        }
        Some("fabrica") => {
            p!("reset_to_factory -> {}", g.reset_to_factory());
            p!("Tuning ahora: {:?}", g.read_tuning());
            p!("Manual ahora: {:?}", g.manual_supported().then(|| g.read_manual()));
            p!("Curva ahora: {:?}", g.read_curve().current);
        }
        Some("curva") => {
            // curva t:s t:s t:s t:s t:s [cero]
            let pts: Vec<crate::settings::FanPoint> = args[1..]
                .iter()
                .filter_map(|x| x.split_once(':'))
                .map(|(t, s)| crate::settings::FanPoint { temperature: t.parse().unwrap_or(0), speed: s.parse().unwrap_or(0) })
                .collect();
            let zero = args.iter().any(|a| a == "cero");
            p!("set_curve -> {:?}", g.set_curve(&pts, zero));
            p!("Curva ahora: {:?} cero={}", g.read_curve().current, g.read_curve().zero_rpm);
        }
        Some("vigilar") => {
            for _ in 0..args.get(1).and_then(|s| s.parse().ok()).unwrap_or(10) {
                let m = g.read_metrics();
                p!(
                    "uso {:?}% reloj {:?} MHz vram {:?} MHz temp {:?} hot {:?} pot {:?}/{:?} W volt {:?} mV rpm {:?} fps {:?}",
                    m.usage, m.clock, m.vram_clock, m.temperature, m.hotspot, m.power, m.board_power, m.voltage, m.fan_rpm, m.fps
                );
                crate::util::sleep_ms(1000);
            }
        }
        _ => {}
    }
}

fn mouse(args: &[String]) {
    let Some(m) = crate::razer::Cobra::connect() else {
        p!("Razer Cobra: no encontrado");
        return;
    };
    p!("Razer Cobra: firmware {} serie {}", m.firmware, m.serial);
    p!("Modo: {:?} · sondeo {:?} Hz · DPI {:?}", m.device_mode().ok().flatten(), m.polling().ok().flatten(), m.dpi().ok().flatten());
    p!("Etapas: {:?}", m.dpi_stages().ok().flatten());
    p!("Botones: {:?}", m.button_ids().ok());
    p!("Despegue (activo, distancia): {:?}", m.lift_off().ok().flatten());
    match args.first().map(|s| s.as_str()) {
        Some("dpi") => {
            let d: i32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(800);
            p!("set_dpi({d}) -> {:?} · ahora {:?}", m.set_dpi(d).ok(), m.dpi().ok().flatten());
        }
        Some("sondeo") => {
            let hz: i32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(1000);
            p!("set_polling({hz}) -> {:?} · ahora {:?}", m.set_polling(hz).ok(), m.polling().ok().flatten());
        }
        Some("crudo") => {
            // crudo <clase> <id> <tamano> [bytes...] en hex
            let h = |i: usize| args.get(i).and_then(|s| u8::from_str_radix(s, 16).ok()).unwrap_or(0);
            let bytes: Vec<u8> = (4..args.len()).map(h).collect();
            match m.raw(h(1), h(2), h(3), &bytes) {
                Ok(r) => p!("{:02X}:{:02X} -> {:?} {:02X?}", h(1), h(2), r.status, r.args),
                Err(_) => p!("error de E/S"),
            }
        }
        Some("despegue") => {
            let d: u8 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(3);
            p!("antes: {:?}", m.lift_off().ok().flatten());
            p!("set_lift_off({d}) -> {:?}", m.set_lift_off(d).ok());
            p!("ahora: {:?}", m.lift_off().ok().flatten());
        }
        Some("luz") => {
            let c = crate::util::Rgb::parse(args.get(1).map(|s| s.as_str()).unwrap_or("#FF000F"));
            p!("set_effect(estático) -> {:?}", m.set_effect(crate::settings::LightingEffect::Static, c, c, 2).ok());
            p!("set_brightness(100) -> {:?}", m.set_brightness(100).ok());
        }
        _ => {}
    }
}

fn ram(args: &[String]) {
    let bus = match crate::pawnio::Smbus::open() {
        Ok(b) => b,
        Err(e) => {
            p!("SMBus: {e:?}");
            return;
        }
    };
    let Some(mut f) = crate::ram::Fury::detect(&bus) else {
        p!("RAM: sin módulos Kingston FURY");
        return;
    };
    p!("RAM: {} módulos", f.modules());
    if let Some(color) = args.first() {
        let c = crate::util::Rgb::parse(color);
        let mut sp = crate::core::SyncPoint::new(None);
        let effect = match args.get(1).map(|s| s.as_str()) {
            Some("ecg") => crate::settings::RamEffect::Ecg,
            Some("corriente") => crate::settings::RamEffect::ElectricCurrent,
            Some("cuenta") => crate::settings::RamEffect::CountDown,
            Some("fury") => crate::settings::RamEffect::Fury,
            Some("recorrido") => crate::settings::RamEffect::Running,
            Some("deslizar") => crate::settings::RamEffect::Slide,
            Some("cruz") => crate::settings::RamEffect::Cross,
            Some("serpiente") => crate::settings::RamEffect::Snake,
            Some("lluvia") => crate::settings::RamEffect::Rain,
            Some("fuegos") => crate::settings::RamEffect::Firework,
            Some("onda") => crate::settings::RamEffect::Wave,
            _ => crate::settings::RamEffect::Static,
        };
        f.apply(&bus, effect, c, crate::util::Rgb::new(0, 80, 255), 100, 3, false, None, None, crate::util::Rgb::new(16, 16, 16), &mut sp);
        // Relee el modo de cada modulo (registro 0x09) para confirmar que el controlador lo tomo.
        for a in 0x58u8..=0x5F {
            if let Some(w) = bus.read_word(a, 0x09) {
                p!("0x{a:02X}: modo 0x{:02X} · velocidad 0x{:02X}", (w >> 8) as u8, bus.read_word(a, 0x0E).map(|v| (v >> 8) as u8).unwrap_or(0));
            }
        }
        p!("RAM: {effect:?} {} aplicado · perdido={}", c.hex(), f.lost);
    }
}

fn gpu_light(args: &[String]) {
    let Some(adapter) = crate::gpulight::Fusion::find() else {
        p!("Luz de la gráfica: no se encontró el controlador de Gigabyte");
        return;
    };
    p!("Luz de la gráfica: adaptador {adapter}");
    let _ = args;
}

fn cpu(args: &[String]) {
    p!("CPU: {} (familia {:X}h)", crate::cpu::brand(), crate::cpu::family());
    let mut m = crate::cpu::CpuMonitor::open(crate::util::is_elevated());
    p!("Temperatura y MSR por PawnIO: {}", m.has_temperature());
    let n: usize = args.first().and_then(|s| s.parse().ok()).unwrap_or(3);
    for _ in 0..n {
        crate::util::sleep_ms(1000);
        let r = m.read();
        let (used, total) = crate::cpu::memory();
        p!(
            "uso {:.1} % · reloj {:.0} MHz ({}) · Tctl {:?} · CCD {:?} · paquete {:?} W · RAM {:.0}/{:.0} MB",
            r.total.usage, r.total.mhz, r.clock_source, r.tctl, r.ccds, r.power, used, total
        );
        p!("  núcleos: {}", r.cores.iter().map(|c| format!("{:.0}%/{:.0}", c.usage, c.mhz)).collect::<Vec<_>>().join(" "));
    }
}

fn fps(args: &[String]) {
    let Some(f) = crate::frametimes::FrameTimes::start() else {
        p!("ETW: no se pudo abrir la sesión (hace falta administrador)");
        return;
    };
    let secs: u64 = args.first().and_then(|s| s.parse().ok()).unwrap_or(10);
    for _ in 0..secs {
        crate::util::sleep_ms(1000);
        let pid = args.get(1).and_then(|s| s.parse().ok()).unwrap_or_else(crate::metrics::foreground_pid);
        f.track(pid);
        p!("proceso {pid} · {:?} · {}", f.read(1000.0).map(|s| (s.fps.round(), s.low1.round(), s.average.round(), (s.frame_time_ms * 100.0).round() / 100.0)), f.counts());
    }
}

fn headset(args: &[String]) {
    match crate::headset::G432::open() {
        None => p!("G432: no encontrado"),
        Some(h) => {
            p!("G432: perfil activo {:?}", h.active_profile().ok());
            p!("Bandas guardadas por G HUB: {:?}", h.saved_bands().ok());
            if args.first().map(|s| s.as_str()) == Some("eq") {
                let gains: Vec<f64> = args[1..].iter().filter_map(|s| s.parse().ok()).collect();
                let mut g = [0.0; 5];
                for (i, v) in gains.iter().take(5).enumerate() {
                    g[i] = *v;
                }
                let bands = crate::headset::default_bands(Some(g));
                p!("set_equalizer({g:?}) -> {:?}", h.set_equalizer(&bands, true).is_ok());
            }
        }
    }
    for (name, cap) in [("salida", false), ("micrófono", true)] {
        match crate::headset::find_volume("G432", cap) {
            Some(v) => p!("Volumen {name}: {} % ({:.1} dB de {:.1} a {:.1}) mute {:?}", v.percent(), v.db(), v.min_db, v.max_db, v.muted()),
            None => p!("Volumen {name}: no encontrado"),
        }
    }
}
