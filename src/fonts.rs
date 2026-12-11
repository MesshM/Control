//! Fuentes del sistema para el overlay: familias de C:\Windows\Fonts (y las del usuario),
//! leidas con ttf-parser, y carga de una familia en negrita o normal.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use ab_glyph::{FontVec, VariableFont};

#[derive(Clone, Debug)]
struct Face {
    path: PathBuf,
    index: u32,
    bold: bool,
    italic: bool,
    variable: bool,
}

static FAMILIES: OnceLock<BTreeMap<String, Vec<Face>>> = OnceLock::new();
static CACHE: Mutex<Option<(String, bool, std::sync::Arc<FontVec>)>> = Mutex::new(None);

fn dirs() -> Vec<PathBuf> {
    let mut v = vec![PathBuf::from(std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into())).join("Fonts")];
    if let Some(l) = std::env::var_os("LOCALAPPDATA") {
        v.push(PathBuf::from(l).join(r"Microsoft\Windows\Fonts"));
    }
    v
}

fn scan() -> BTreeMap<String, Vec<Face>> {
    let mut map: BTreeMap<String, Vec<Face>> = BTreeMap::new();
    for d in dirs() {
        let Ok(rd) = std::fs::read_dir(d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            let ext = p.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
            if ext != "ttf" && ext != "otf" && ext != "ttc" {
                continue;
            }
            let Ok(data) = std::fs::read(&p) else { continue };
            let n = ttf_parser::fonts_in_collection(&data).unwrap_or(1);
            for i in 0..n {
                let Ok(face) = ttf_parser::Face::parse(&data, i) else { continue };
                let mut family = None;
                for name in face.names() {
                    // 16: familia tipografica; 1: familia. En ingles primero.
                    if (name.name_id == 16 || name.name_id == 1) && name.is_unicode() {
                        if let Some(s) = name.to_string() {
                            if family.is_none() || name.name_id == 16 {
                                family = Some(s);
                            }
                        }
                    }
                }
                let Some(family) = family else { continue };
                let variable = face.is_variable();
                map.entry(family).or_default().push(Face {
                    path: p.clone(),
                    index: i,
                    bold: face.is_bold() || face.weight().to_number() >= 600,
                    italic: face.is_italic(),
                    variable,
                });
            }
        }
    }
    map
}

fn families_map() -> &'static BTreeMap<String, Vec<Face>> {
    FAMILIES.get_or_init(scan)
}

/// Lee las fuentes en segundo plano (tarda un poco la primera vez).
pub fn preload() {
    crate::util::spawn("fuentes", || {
        families_map();
    });
}

/// Nombres de las familias instaladas.
pub fn families() -> Vec<String> {
    families_map().keys().cloned().collect()
}

/// Fuente de una familia (o Segoe UI si no esta), en negrita o normal.
pub fn load(family: &str, bold: bool) -> Option<std::sync::Arc<FontVec>> {
    {
        let c = CACHE.lock().unwrap();
        if let Some((f, b, font)) = c.as_ref() {
            if f == family && *b == bold {
                return Some(font.clone());
            }
        }
    }
    let map = families_map();
    let faces = map
        .get(family)
        .or_else(|| map.iter().find(|(k, _)| k.eq_ignore_ascii_case(family)).map(|(_, v)| v))
        .or_else(|| map.get("Segoe UI Variable"))
        .or_else(|| map.get("Segoe UI"))?;
    let upright: Vec<&Face> = faces.iter().filter(|f| !f.italic).collect();
    let pick = upright
        .iter()
        .find(|f| f.variable)
        .or_else(|| upright.iter().find(|f| f.bold == bold))
        .or_else(|| upright.first())
        .copied()
        .or_else(|| faces.first())?;
    let data = std::fs::read(&pick.path).ok()?;
    let mut font = FontVec::try_from_vec_and_index(data, pick.index).ok()?;
    if pick.variable {
        font.set_variation(b"wght", if bold { 650.0 } else { 400.0 });
        // Segoe UI Variable: el eje "opsz" elige Text / Display.
        font.set_variation(b"opsz", if family.contains("Display") { 36.0 } else { 10.5 });
    }
    let font = std::sync::Arc::new(font);
    *CACHE.lock().unwrap() = Some((family.to_string(), bold, font.clone()));
    Some(font)
}
