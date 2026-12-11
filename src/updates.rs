//! Actualizaciones de Control (releases de GitHub) y drivers de AMD (amd.com): grafica
//! Radeon y chipset Ryzen. Se baja, se comprueba la firma o el hash y se instala.

use std::path::PathBuf;

use regex::Regex;

pub const REPO: &str = "MesshM/Control";
const ASSET: &str = "Control.exe";

#[derive(Clone, Debug)]
pub struct Update {
    pub version: String,
    pub notes: String,
    pub url: String,
    pub hash_url: Option<String>,
    pub page: String,
}

fn parse_version(v: &str) -> Vec<u32> {
    v.trim_start_matches(['v', 'V']).split('.').map(|x| x.parse().unwrap_or(0)).collect()
}

pub fn newer(a: &str, b: &str) -> bool {
    let (x, y) = (parse_version(a), parse_version(b));
    for i in 0..x.len().max(y.len()) {
        let (p, q) = (*x.get(i).unwrap_or(&0), *y.get(i).unwrap_or(&0));
        if p != q {
            return p > q;
        }
    }
    false
}

/// Busca una version nueva en GitHub. None si no hay.
pub fn check() -> Result<Option<Update>, String> {
    let text = crate::net::get_text(&format!("https://api.github.com/repos/{REPO}/releases/latest"), &[("Accept", "application/vnd.github+json")])?;
    let v: serde_json::Value = serde_json::from_str(&text).map_err(|_| "Respuesta de GitHub no válida.".to_string())?;
    let tag = v["tag_name"].as_str().unwrap_or("").to_string();
    if !newer(&tag, env!("CARGO_PKG_VERSION")) {
        return Ok(None);
    }
    let mut url = None;
    let mut hash = None;
    for a in v["assets"].as_array().cloned().unwrap_or_default() {
        let name = a["name"].as_str().unwrap_or("");
        let link = a["browser_download_url"].as_str().map(|s| s.to_string());
        if name == ASSET {
            url = link;
        } else if name == format!("{ASSET}.sha256") {
            hash = link;
        }
    }
    let Some(url) = url else { return Ok(None) };
    Ok(Some(Update {
        version: tag.trim_start_matches('v').to_string(),
        notes: v["body"].as_str().unwrap_or("").to_string(),
        url,
        hash_url: hash,
        page: v["html_url"].as_str().unwrap_or("").to_string(),
    }))
}

/// Baja la version nueva, comprueba el SHA-256 publicado y devuelve la ruta.
pub fn download(u: &Update, progress: impl FnMut(f64)) -> Result<PathBuf, String> {
    let dir = std::env::temp_dir().join("Control-actualizacion");
    let file = dir.join(ASSET);
    crate::net::download(&u.url, &[], &file, progress, || false)?;
    if let Some(h) = &u.hash_url {
        let expected = crate::net::get_text(h, &[])?.split_whitespace().next().unwrap_or("").to_uppercase();
        let actual = crate::net::sha256_file(&file).unwrap_or_default();
        if expected != actual {
            let _ = std::fs::remove_file(&file);
            return Err("El archivo descargado no coincide con el publicado. No se instaló nada.".into());
        }
    }
    Ok(file)
}

/// Pone la version nueva en la carpeta instalada y reabre Control.
pub fn install(file: &std::path::Path, version: &str) -> Result<(), String> {
    let target = crate::system::installed_exe();
    let old = target.with_extension("exe.viejo");
    let _ = std::fs::remove_file(&old);
    if target.exists() {
        std::fs::rename(&target, &old).map_err(|e| format!("No se pudo reemplazar: {e}"))?;
    }
    std::fs::copy(file, &target).map_err(|e| format!("No se pudo copiar: {e}"))?;
    crate::system::register_uninstall(version);
    Ok(())
}

// ---------- Drivers de AMD ----------

#[derive(Clone, Debug)]
pub struct Driver {
    /// "Gráfica" o "Chipset".
    pub kind: String,
    pub device: String,
    pub installed: Option<String>,
    pub latest: Option<String>,
    pub url: Option<String>,
    pub size: Option<String>,
    pub detail: String,
}

impl Driver {
    pub fn update_available(&self) -> bool {
        match (&self.url, &self.latest) {
            (Some(_), Some(l)) => self.installed.as_ref().map(|i| newer(l, i)).unwrap_or(true),
            _ => false,
        }
    }
}

const FALLBACK_GPU_PAGE: &str =
    "https://www.amd.com/en/support/downloads/drivers.html/graphics/radeon-rx/radeon-rx-9000-series/amd-radeon-rx-9060-xt.html";
const CHIPSET_PAGE: &str = "https://www.amd.com/en/support/downloads/drivers.html/chipsets/am4/b550.html";
/// drivers.amd.com exige este Referer (sin el, redirige a "Download-Incomplete").
const REFERER: (&str, &str) = ("Referer", "https://www.amd.com/");
const BROWSER: (&str, &str) = ("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0 Safari/537.36");

pub fn folder() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("Control").join("Drivers")
}

/// Graficas AMD instaladas y la version de Adrenalin (clave de clase de pantalla).
fn installed_gpus() -> Vec<(String, Option<String>)> {
    use crate::registry::{read_string, subkeys, Hive};
    let class = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
    let mut out = Vec::new();
    for k in subkeys(Hive::LocalMachine, class) {
        let path = format!(r"{class}\{k}");
        let Some(id) = read_string(Hive::LocalMachine, &path, "MatchingDeviceId") else { continue };
        if !id.to_uppercase().contains("VEN_1002") {
            continue;
        }
        let name = read_string(Hive::LocalMachine, &path, "DriverDesc").unwrap_or_else(|| "Radeon".into());
        let ver = read_string(Hive::LocalMachine, &path, "RadeonSoftwareVersion");
        if !out.iter().any(|(n, _): &(String, Option<String>)| *n == name) {
            out.push((name, ver));
        }
    }
    out
}

/// Version instalada de un programa (Desinstalar).
fn installed_program(name: &str) -> Option<String> {
    use crate::registry::{read_string, subkeys, Hive};
    for root in [r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall", r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall"] {
        for k in subkeys(Hive::LocalMachine, root) {
            let p = format!(r"{root}\{k}");
            if read_string(Hive::LocalMachine, &p, "DisplayName").map(|d| d.starts_with(name)).unwrap_or(false) {
                return read_string(Hive::LocalMachine, &p, "DisplayVersion");
            }
        }
    }
    None
}

fn gpu_page(name: &str) -> Option<String> {
    let re = Regex::new(r"(?i)\bRX\s*(\d{4}\s*(?:XTX|XT|GRE)?)").ok()?;
    let m = re.captures(name)?;
    let model = m.get(1)?.as_str().trim().to_lowercase();
    let series = format!("radeon-rx-{}000-series", &model[..1]);
    let slug = format!("amd-radeon-rx-{}", model.split_whitespace().collect::<Vec<_>>().join("-"));
    Some(format!("https://www.amd.com/en/support/downloads/drivers.html/graphics/radeon-rx/{series}/{slug}.html"))
}

fn plain(html: &str) -> String {
    let tags = Regex::new(r"<[^>]+>").unwrap();
    let t = tags.replace_all(html, " ");
    let t = t.replace("&nbsp;", " ").replace("&amp;", "&");
    let ws = Regex::new(r"\s+").unwrap();
    ws.replace_all(&t, " ").into_owned()
}

fn page(url: &str) -> Option<String> {
    crate::net::get_text(url, &[REFERER, BROWSER]).ok()
}

fn gpu(name: &str, installed: Option<String>, optional: bool) -> Driver {
    let mut html = None;
    for url in [gpu_page(name), Some(FALLBACK_GPU_PAGE.into())].into_iter().flatten() {
        if let Some(h) = page(&url) {
            if h.to_lowercase().contains("drivers.amd.com") {
                html = Some(h);
                break;
            }
        }
    }
    let base = Driver { kind: "Gráfica".into(), device: name.into(), installed: installed.clone(), latest: None, url: None, size: None, detail: String::new() };
    let Some(html) = html else { return Driver { detail: "No se pudo leer amd.com.".into(), ..base } };
    let text = plain(&html);
    let rev = Regex::new(r"(?i)Revision Number Adrenalin (\d+\.\d+\.\d+)\s*\w*\s*\(([^)]+)\) File Size (\S+ \S+)").unwrap();
    let link = Regex::new(r"(?i)https://drivers\.amd\.com/drivers/whql-amd-software-adrenalin-edition-[\d.]+-win11-[a-z]\.exe").unwrap();
    let links: Vec<String> = link.find_iter(&html).map(|m| m.as_str().to_string()).collect();
    let mut pick: Option<(String, String, String)> = None;
    for c in rev.captures_iter(&text) {
        let (v, ch, sz) = (c[1].to_string(), c[2].to_string(), c[3].to_string());
        if !optional && !ch.to_lowercase().contains("recommended") {
            continue;
        }
        if pick.as_ref().map(|p| newer(&v, &p.0)).unwrap_or(true) {
            pick = Some((v, ch, sz));
        }
    }
    let Some((v, ch, sz)) = pick else { return Driver { detail: "amd.com no mostró un driver para esta gráfica.".into(), ..base } };
    let url = links.into_iter().find(|l| l.to_lowercase().contains(&format!("-{v}-")));
    let channel = if ch.to_lowercase().contains("recommended") { "recomendado" } else { "opcional" };
    Driver { latest: Some(v.clone()), url, size: Some(sz), detail: format!("AMD Software: Adrenalin Edition {v} ({channel})"), ..base }
}

fn chipset() -> Driver {
    let installed = installed_program("AMD Chipset Software");
    let base = Driver { kind: "Chipset".into(), device: "AMD Ryzen".into(), installed, latest: None, url: None, size: None, detail: String::new() };
    let Some(html) = page(CHIPSET_PAGE) else { return Driver { detail: "No se pudo leer amd.com.".into(), ..base } };
    let re = Regex::new(r"(?i)https://drivers\.amd\.com/drivers/amd_chipset_software_([\d.]+)\.exe").unwrap();
    match re.captures(&html) {
        Some(c) => Driver { latest: Some(c[1].to_string()), url: Some(c[0].to_string()), detail: format!("AMD Chipset Software {}", &c[1]), ..base },
        None => Driver { detail: "No se pudo leer amd.com.".into(), ..base },
    }
}

/// Drivers de la grafica (Radeon) y del chipset (Ryzen).
pub fn check_drivers(optional: bool) -> Vec<Driver> {
    let mut list: Vec<Driver> = installed_gpus().into_iter().map(|(n, v)| gpu(&n, v, optional)).collect();
    if crate::cpu::brand().to_uppercase().contains("AMD") {
        list.push(chipset());
    }
    list
}

/// Baja el instalador y comprueba la firma de AMD. Devuelve la ruta o el motivo.
pub fn download_driver(d: &Driver, progress: impl FnMut(f64), cancel: impl Fn() -> bool) -> Result<PathBuf, String> {
    let url = d.url.clone().ok_or("No hay enlace de descarga.")?;
    let name = url.rsplit('/').next().unwrap_or("driver.exe").to_string();
    let file = folder().join(&name);
    crate::net::download(&url, &[REFERER, BROWSER], &file, progress, cancel)?;
    let (valid, subject) = crate::net::signature(&file);
    if !valid {
        let _ = std::fs::remove_file(&file);
        return Err("La firma digital del archivo no es válida.".into());
    }
    if !subject.contains("Advanced Micro Devices") {
        let _ = std::fs::remove_file(&file);
        return Err(format!("El archivo está firmado por otro ({subject})."));
    }
    Ok(file)
}

/// Abre el instalador (o lo corre sin preguntas).
pub fn install_driver(d: &Driver, file: &std::path::Path, silent: bool) -> bool {
    let args = if !silent {
        ""
    } else if d.kind == "Gráfica" {
        "-INSTALL"
    } else {
        "/S"
    };
    crate::system::run(file, args)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_and_pages() {
        assert!(newer("26.11.2", "26.10.1"));
        assert!(!newer("1.0.0", "1.0"));
        assert!(newer("v2.0.0", "1.9.9"));
        assert_eq!(
            gpu_page("AMD Radeon RX 9060 XT").unwrap(),
            "https://www.amd.com/en/support/downloads/drivers.html/graphics/radeon-rx/radeon-rx-9000-series/amd-radeon-rx-9060-xt.html"
        );
    }
}
