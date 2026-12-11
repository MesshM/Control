//! Biblioteca de juegos (lo que dejan las tiendas en disco y en el registro: Steam, Epic, GOG,
//! Riot, Ubisoft y EA, sin abrir ninguna ni usar la red) y perfiles por juego: al abrir uno se
//! pone su perfil y al cerrarlo vuelve lo de antes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::core::{Shared, SharedRef};
use crate::registry::{self, Hive};
use crate::settings::{AppSettings, CustomGame, GameProfile, GpuTuning, LightingSnapshot};

#[derive(Clone, Debug)]
pub struct Game {
    pub id: String,
    pub name: String,
    pub source: String,
    pub install_dir: String,
    pub exe: Option<String>,
    pub image: Option<String>,
}

/// Herramientas de Steam que no son juegos (Wallpaper Engine corre todo el tiempo).
const STEAM_TOOLS: [&str; 8] = ["228980", "1070560", "1391110", "1628350", "1493710", "250820", "1826330", "431960"];

fn field(text: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let lower = text.to_lowercase();
    let mut from = 0;
    while let Some(pos) = lower[from..].find(&needle.to_lowercase()) {
        let after = &text[from + pos + needle.len()..];
        let t = after.trim_start();
        if let Some(rest) = t.strip_prefix('"') {
            if let Some(end) = rest.find('"') {
                return Some(rest[..end].to_string());
            }
        }
        from += pos + needle.len();
    }
    None
}

fn all_fields(text: &str, key: &str) -> Vec<String> {
    let needle = format!("\"{key}\"");
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(pos) = text[from..].find(&needle) {
        let after = &text[from + pos + needle.len()..];
        let t = after.trim_start();
        if let Some(rest) = t.strip_prefix('"') {
            if let Some(end) = rest.find('"') {
                out.push(rest[..end].to_string());
            }
        }
        from += pos + needle.len();
    }
    out
}

fn steam(games: &mut Vec<Game>) {
    let Some(path) = registry::read_string(Hive::CurrentUser, r"Software\Valve\Steam", "SteamPath") else { return };
    let steam = path.replace('/', "\\");
    let mut libraries = vec![steam.clone()];
    if let Ok(vdf) = std::fs::read_to_string(Path::new(&steam).join("steamapps").join("libraryfolders.vdf")) {
        for p in all_fields(&vdf, "path") {
            libraries.push(p.replace("\\\\", "\\"));
        }
    }
    libraries.sort_by_key(|l| l.to_lowercase());
    libraries.dedup_by_key(|l| l.to_lowercase());
    for lib in libraries {
        let apps = Path::new(&lib).join("steamapps");
        let Ok(rd) = std::fs::read_dir(&apps) else { continue };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if !name.starts_with("appmanifest_") || !name.ends_with(".acf") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(e.path()) else { continue };
            let (Some(id), Some(title), Some(dir)) = (field(&text, "appid"), field(&text, "name"), field(&text, "installdir")) else {
                continue;
            };
            if STEAM_TOOLS.contains(&id.as_str()) || title.starts_with("Proton") || title.starts_with("Steam Linux Runtime") {
                continue;
            }
            let cache = Path::new(&steam).join("appcache").join("librarycache");
            let image = [
                cache.join(&id).join("library_600x900.jpg"),
                cache.join(format!("{id}_library_600x900.jpg")),
                cache.join(&id).join("header.jpg"),
                cache.join(format!("{id}_header.jpg")),
            ]
            .into_iter()
            .find(|p| p.exists())
            .map(|p| p.to_string_lossy().into_owned());
            games.push(Game {
                id: format!("steam:{id}"),
                name: title,
                source: "Steam".into(),
                install_dir: apps.join("common").join(dir).to_string_lossy().into_owned(),
                exe: None,
                image,
            });
        }
    }
}

fn program_data() -> PathBuf {
    std::env::var_os("ProgramData").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"))
}

fn epic(games: &mut Vec<Game>) {
    let dir = program_data().join(r"Epic\EpicGamesLauncher\Data\Manifests");
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        if e.path().extension().map(|x| x != "item").unwrap_or(true) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(e.path()) else { continue };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { continue };
        if v["bIsIncompleteInstall"].as_bool() == Some(true) {
            continue;
        }
        // El Unreal Engine y los complementos tambien tienen manifiesto: solo "games".
        if let Some(cats) = v["AppCategories"].as_array() {
            if !cats.iter().any(|c| c.as_str() == Some("games")) {
                continue;
            }
        }
        let (Some(name), Some(loc), Some(app)) = (v["DisplayName"].as_str(), v["InstallLocation"].as_str(), v["AppName"].as_str()) else {
            continue;
        };
        let exe = v["LaunchExecutable"].as_str().filter(|e| !e.is_empty()).map(|e| Path::new(loc).join(e).to_string_lossy().into_owned());
        games.push(Game { id: format!("epic:{app}"), name: name.into(), source: "Epic Games".into(), install_dir: loc.into(), exe, image: None });
    }
}

fn gog(games: &mut Vec<Game>) {
    let root = r"SOFTWARE\WOW6432Node\GOG.com\Games";
    for id in registry::subkeys(Hive::LocalMachine, root) {
        let k = format!(r"{root}\{id}");
        let (Some(name), Some(path)) = (registry::read_string(Hive::LocalMachine, &k, "gameName"), registry::read_string(Hive::LocalMachine, &k, "path")) else {
            continue;
        };
        games.push(Game { id: format!("gog:{id}"), name, source: "GOG".into(), install_dir: path, exe: registry::read_string(Hive::LocalMachine, &k, "exe"), image: None });
    }
}

fn riot(games: &mut Vec<Game>) {
    let meta = program_data().join(r"Riot Games\Metadata");
    let Ok(rd) = std::fs::read_dir(meta) else { return };
    for dir in rd.flatten() {
        let Ok(files) = std::fs::read_dir(dir.path()) else { continue };
        for f in files.flatten() {
            let fname = f.file_name().to_string_lossy().to_string();
            if !fname.ends_with(".product_settings.yaml") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(f.path()) else { continue };
            let Some(pos) = text.find("product_install_full_path:") else { continue };
            let rest = &text[pos + 26..];
            let Some(start) = rest.find('"') else { continue };
            let Some(end) = rest[start + 1..].find('"') else { continue };
            let path = rest[start + 1..start + 1 + end].replace('/', "\\");
            let product = fname.split('.').next().unwrap_or("");
            let pbe = fname.to_lowercase().contains(".pbe.");
            let name = match product {
                "valorant" => "VALORANT",
                "league_of_legends" => "League of Legends",
                "teamfighttactics" => "Teamfight Tactics",
                "bacon" => "Legends of Runeterra",
                "lion" => "2XKO",
                p => p,
            };
            games.push(Game {
                id: format!("riot:{}", dir.file_name().to_string_lossy()),
                name: format!("{name}{}", if pbe { " (PBE)" } else { "" }),
                source: "Riot".into(),
                install_dir: path,
                exe: None,
                image: None,
            });
        }
    }
}

fn ubisoft(games: &mut Vec<Game>) {
    let root = r"SOFTWARE\WOW6432Node\Ubisoft\Launcher\Installs";
    for id in registry::subkeys(Hive::LocalMachine, root) {
        let Some(dir) = registry::read_string(Hive::LocalMachine, &format!(r"{root}\{id}"), "InstallDir") else { continue };
        let dir = dir.replace('/', "\\").trim_end_matches('\\').to_string();
        let name = Path::new(&dir).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        games.push(Game { id: format!("ubisoft:{id}"), name, source: "Ubisoft".into(), install_dir: dir, exe: None, image: None });
    }
}

fn ea(games: &mut Vec<Game>) {
    let root = r"SOFTWARE\WOW6432Node\EA Games";
    for name in registry::subkeys(Hive::LocalMachine, root) {
        let Some(dir) = registry::read_string(Hive::LocalMachine, &format!(r"{root}\{name}"), "Install Dir") else { continue };
        games.push(Game { id: format!("ea:{name}"), name: name.clone(), source: "EA".into(), install_dir: dir.trim_end_matches('\\').into(), exe: None, image: None });
    }
}

pub fn scan(custom: &[CustomGame]) -> Vec<Game> {
    let mut games = Vec::new();
    steam(&mut games);
    epic(&mut games);
    gog(&mut games);
    riot(&mut games);
    ubisoft(&mut games);
    ea(&mut games);
    for c in custom {
        if Path::new(&c.exe).exists() {
            games.push(Game {
                id: format!("exe:{}", c.exe.to_lowercase()),
                name: c.name.clone(),
                source: "Agregado".into(),
                install_dir: Path::new(&c.exe).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
                exe: Some(c.exe.clone()),
                image: None,
            });
        }
    }
    games.retain(|g| Path::new(&g.install_dir).is_dir());
    games.sort_by_key(|g| g.id.clone());
    games.dedup_by_key(|g| g.id.clone());
    games.sort_by_key(|g| g.name.to_lowercase());
    games
}

/// Ejecutables de la carpeta que no son el juego.
const NOT_THE_GAME: [&str; 20] = [
    "crash", "report", "launcher", "setup", "unins", "redist", "helper", "anticheat", "easyanticheat", "battleye",
    "beservice", "update", "vc_redist", "dxsetup", "cefsharp", "qtwebengine", "client", "overlay", "webhelper", "install",
];

fn norm(path: &str) -> String {
    let p = path.trim_end_matches('\\').to_lowercase();
    if Path::new(&p).extension().is_some() {
        p
    } else {
        format!("{p}\\")
    }
}

struct Applied {
    baseline: AppSettings,
    profile: GameProfile,
}

pub struct GameService {
    shared: SharedRef,
    library: Mutex<Vec<Game>>,
    scanned: Mutex<Option<Instant>>,
    active: Mutex<Option<(Game, u32)>>,
    applied: Mutex<Option<Applied>>,
    paths: Mutex<HashMap<u32, Option<String>>>,
}

pub type GamesRef = Arc<GameService>;

static INSTANCE: Mutex<Option<std::sync::Weak<GameService>>> = Mutex::new(None);

impl GameService {
    pub fn new(shared: SharedRef) -> GamesRef {
        let g = Arc::new(GameService {
            shared,
            library: Mutex::new(vec![]),
            scanned: Mutex::new(None),
            active: Mutex::new(None),
            applied: Mutex::new(None),
            paths: Mutex::new(HashMap::new()),
        });
        *INSTANCE.lock().unwrap() = Some(Arc::downgrade(&g));
        g
    }

    pub fn library(&self) -> Vec<Game> {
        self.library.lock().unwrap().clone()
    }

    pub fn active(&self) -> Option<Game> {
        self.active.lock().unwrap().as_ref().map(|(g, _)| g.clone())
    }

    pub fn active_profile(&self) -> Option<GameProfile> {
        self.applied.lock().unwrap().as_ref().map(|a| a.profile.clone())
    }

    pub fn refresh(&self) -> Vec<Game> {
        let custom = self.shared.settings().custom_games.clone();
        let lib = scan(&custom);
        *self.library.lock().unwrap() = lib.clone();
        *self.scanned.lock().unwrap() = Some(Instant::now());
        lib
    }

    pub fn start(self: &Arc<Self>) {
        let me = self.clone();
        crate::util::spawn("juegos", move || loop {
            me.tick();
            std::thread::sleep(Duration::from_secs(3));
        });
    }

    fn tick(&self) {
        let stale = self.scanned.lock().unwrap().map(|t| t.elapsed() > Duration::from_secs(600)).unwrap_or(true);
        if stale {
            self.refresh();
        }
        let found = self.find_running();
        let same = self.active.lock().unwrap().as_ref().map(|(g, _)| g.id.clone()) == found.as_ref().map(|(g, _)| g.id.clone());
        if same {
            return;
        }
        crate::log::device(match &found {
            None => "Juegos: se cerró el juego".to_string(),
            Some((g, _)) => format!("Juegos: abierto {} ({})", g.name, g.source),
        });
        *self.active.lock().unwrap() = found.clone();
        let profile = {
            let s = self.shared.settings();
            found.as_ref().and_then(|(g, _)| {
                if s.game_profiles_on {
                    s.game_profiles.iter().find(|p| p.game_id == g.id && p.enabled).cloned()
                } else {
                    None
                }
            })
        };
        self.apply(profile);
        self.shared.notify.changed();
    }

    fn find_running(&self) -> Option<(Game, u32)> {
        let lib = self.library();
        if lib.is_empty() {
            return None;
        }
        let dirs: Vec<(Game, String, Option<String>)> =
            lib.into_iter().map(|g| (g.clone(), norm(&g.install_dir), g.exe.as_deref().map(norm))).collect();
        let procs = crate::util::processes();
        let mut paths = self.paths.lock().unwrap();
        let alive: std::collections::HashSet<u32> = procs.iter().map(|p| p.pid).collect();
        paths.retain(|k, _| alive.contains(k));
        for p in &procs {
            if p.pid <= 4 {
                continue;
            }
            let path = paths.entry(p.pid).or_insert_with(|| crate::util::process_path(p.pid).map(|s| s.to_lowercase())).clone();
            let Some(path) = path else { continue };
            let file = Path::new(&path).file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
            for (g, dir, exe) in &dirs {
                let hit = match exe {
                    Some(e) => &path == e,
                    None => path.starts_with(dir.as_str()) && !NOT_THE_GAME.iter().any(|n| file.contains(n)),
                };
                if hit {
                    return Some((g.clone(), p.pid));
                }
            }
        }
        None
    }

    /// Crea el perfil del juego con lo que esta puesto ahora.
    pub fn get_or_create_profile(&self, game: &Game) -> GameProfile {
        if let Some(p) = self.shared.settings().game_profiles.iter().find(|p| p.game_id == game.id) {
            return p.clone();
        }
        let mut p = GameProfile { game_id: game.id.clone(), name: game.name.clone(), enabled: true, ..Default::default() };
        self.capture(&mut p);
        self.shared.settings().game_profiles.push(p.clone());
        self.shared.save_soon();
        p
    }

    /// Copia en el perfil lo que esta puesto (sin el perfil de juego activo).
    pub fn capture(&self, p: &mut GameProfile) {
        let s = self.applied.lock().unwrap().as_ref().map(|a| a.baseline.clone()).unwrap_or_else(|| self.shared.snapshot());
        p.lighting = LightingSnapshot {
            effect: s.device.effect,
            color1: s.device.color1,
            color2: s.device.color2,
            brightness: s.device.brightness,
            reactive_speed: s.device.reactive_speed,
            ram: s.ram.clone(),
            gpu: s.gpu.clone(),
            together: s.lighting_together,
        };
        p.dpi_stages = s.device.dpi_stages.clone();
        p.active_stage = s.device.active_stage;
        p.polling_rate = s.device.polling_rate;
        p.gpu_tuning = if s.gpu_tuning == GpuTuning::Unknown { GpuTuning::Balanced } else { s.gpu_tuning };
        p.fans = s.gpu_fans.clone();
        p.metrics = s.metrics.clone();
        p.metrics.overlay = true;
        p.headset = s.headset.clone();
    }

    fn apply(&self, profile: Option<GameProfile>) {
        let restored = self.restore(true);
        let Some(p) = profile else {
            if restored {
                crate::overlay::rebuild();
            }
            return;
        };
        let baseline = self.shared.snapshot();
        {
            let mut s = self.shared.settings();
            if p.use_lighting {
                let l = &p.lighting;
                s.device.effect = l.effect;
                s.device.color1 = l.color1;
                s.device.color2 = l.color2;
                s.device.brightness = l.brightness;
                s.device.reactive_speed = l.reactive_speed;
                s.ram = l.ram.clone();
                s.gpu = l.gpu.clone();
                s.lighting_together = l.together;
                if l.together {
                    s.sync_to_mouse();
                }
            }
            if p.use_mouse {
                s.device.dpi_stages = p.dpi_stages.clone();
                s.device.active_stage = p.active_stage;
                s.device.polling_rate = p.polling_rate;
            }
            if p.use_gpu_tuning {
                s.gpu_tuning = p.gpu_tuning;
            }
            if p.use_fans {
                s.gpu_fans = p.fans.clone();
            }
            if p.use_headset {
                s.headset = p.headset.clone();
            }
        }
        crate::log::device(format!("Juegos: perfil de {} puesto", p.name));
        *self.applied.lock().unwrap() = Some(Applied { baseline: baseline.clone(), profile: p.clone() });
        send(&p, Some(&baseline));
        crate::overlay::rebuild();
    }

    /// Vuelve lo de antes del perfil. Devuelve si habia uno puesto.
    fn restore(&self, send_now: bool) -> bool {
        let Some(a) = self.applied.lock().unwrap().take() else { return false };
        let (b, p) = (&a.baseline, &a.profile);
        {
            let mut s = self.shared.settings();
            restore_parts(&mut s, b, p);
        }
        crate::log::device(format!("Juegos: vuelve lo de antes de {}", p.name));
        if send_now {
            send(p, None);
        }
        true
    }

    /// Vuelve a evaluar (cambio en un perfil o en "perfiles activos").
    pub fn reapply(&self) {
        let active = self.active();
        let Some(g) = active else { return };
        let profile = {
            let s = self.shared.settings();
            if s.game_profiles_on { s.game_profiles.iter().find(|p| p.game_id == g.id && p.enabled).cloned() } else { None }
        };
        self.apply(profile);
        self.shared.notify.changed();
    }

    /// Al cerrar Control: deja los ajustes como antes del juego (sin mandar nada).
    pub fn shutdown(&self) {
        self.restore(false);
    }
}

fn restore_parts(s: &mut AppSettings, b: &AppSettings, p: &GameProfile) {
    if p.use_lighting {
        s.device.effect = b.device.effect;
        s.device.color1 = b.device.color1;
        s.device.color2 = b.device.color2;
        s.device.brightness = b.device.brightness;
        s.device.reactive_speed = b.device.reactive_speed;
        s.ram = b.ram.clone();
        s.gpu = b.gpu.clone();
        s.lighting_together = b.lighting_together;
    }
    if p.use_mouse {
        s.device.dpi_stages = b.device.dpi_stages.clone();
        s.device.active_stage = b.device.active_stage;
        s.device.polling_rate = b.device.polling_rate;
    }
    if p.use_gpu_tuning {
        s.gpu_tuning = b.gpu_tuning;
        s.gpu_manual = b.gpu_manual.clone();
        s.gpu_tuning_origin = b.gpu_tuning_origin;
    }
    if p.use_fans {
        s.gpu_fans = b.gpu_fans.clone();
    }
    if p.use_headset {
        s.headset = b.headset.clone();
    }
}

/// Manda a los dispositivos lo que cambio el perfil (o lo que se restauro).
fn send(p: &GameProfile, before: Option<&AppSettings>) {
    let Some(app) = crate::app::get() else { return };
    if p.use_lighting {
        app.apply_lighting_together();
    }
    if p.use_mouse {
        app.mouse.apply_performance();
    }
    if p.use_headset {
        app.headset.apply();
    }
    let gpu = app.gpu.clone();
    let shared = app.shared.clone();
    let use_fans = p.use_fans;
    let use_tuning = p.use_gpu_tuning;
    let before_tuning = before.map(|b| b.gpu_tuning);
    crate::util::spawn("juego-grafica", move || {
        if use_fans {
            gpu.apply_fans();
        }
        let t = shared.settings().gpu_tuning;
        if use_tuning && t != GpuTuning::Unknown && Some(t) != before_tuning {
            gpu.set_tuning(t);
        }
    });
}

/// Lo que se guarda en disco: con un perfil de juego puesto, los ajustes de antes del juego
/// en las partes que el perfil cambio.
pub fn save_view(s: &Shared) -> AppSettings {
    let mut save = s.snapshot();
    let inst = INSTANCE.lock().unwrap().as_ref().and_then(|w| w.upgrade());
    if let Some(g) = inst {
        if let Some(a) = g.applied.lock().unwrap().as_ref() {
            restore_parts(&mut save, &a.baseline, &a.profile);
        }
    }
    save
}
