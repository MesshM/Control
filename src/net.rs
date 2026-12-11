//! HTTP minimo con WinHTTP (TLS y proxy del sistema, sin dependencias). Control solo se
//! conecta a internet al buscar actualizaciones (GitHub) o drivers (amd.com), y solo cuando se
//! aprieta el boton.

use std::io::Write;
use std::path::Path;

use windows::core::PCWSTR;
use windows::Win32::Networking::WinHttp::*;

pub struct Response {
    pub status: u32,
    pub body: Vec<u8>,
}

struct H(*mut core::ffi::c_void);
impl Drop for H {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

fn agent() -> String {
    format!("Control/{}", env!("CARGO_PKG_VERSION"))
}

/// GET. `sink` recibe cada pedazo; `progress` (leido, total).
fn request(
    url: &str,
    headers: &[(&str, &str)],
    mut sink: impl FnMut(&[u8]) -> bool,
    mut progress: impl FnMut(u64, u64),
) -> Result<u32, String> {
    unsafe {
        let a = crate::util::wide(&agent());
        let session = H(WinHttpOpen(PCWSTR(a.as_ptr()), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0));
        if session.0.is_null() {
            return Err("No se pudo iniciar WinHTTP.".into());
        }
        let _ = WinHttpSetTimeouts(session.0, 15000, 15000, 30000, 60000);
        let w = crate::util::wide(url);
        let mut host = vec![0u16; 256];
        let mut path = vec![0u16; 4096];
        let mut uc = URL_COMPONENTS {
            dwStructSize: std::mem::size_of::<URL_COMPONENTS>() as u32,
            lpszHostName: windows::core::PWSTR(host.as_mut_ptr()),
            dwHostNameLength: host.len() as u32,
            lpszUrlPath: windows::core::PWSTR(path.as_mut_ptr()),
            dwUrlPathLength: path.len() as u32,
            ..Default::default()
        };
        if WinHttpCrackUrl(&w[..w.len() - 1], 0, &mut uc).is_err() {
            return Err("Dirección no válida.".into());
        }
        let secure = uc.nScheme == WINHTTP_INTERNET_SCHEME_HTTPS;
        let conn = H(WinHttpConnect(session.0, PCWSTR(host.as_ptr()), uc.nPort, 0));
        if conn.0.is_null() {
            return Err("No se pudo conectar.".into());
        }
        let verb = crate::util::wide("GET");
        let req = H(WinHttpOpenRequest(
            conn.0,
            PCWSTR(verb.as_ptr()),
            PCWSTR(path.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            if secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) },
        ));
        if req.0.is_null() {
            return Err("No se pudo preparar el pedido.".into());
        }
        for (k, v) in headers {
            let hd = crate::util::wide(&format!("{k}: {v}"));
            let _ = WinHttpAddRequestHeaders(req.0, &hd[..hd.len() - 1], WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE);
        }
        if WinHttpSendRequest(req.0, None, None, 0, 0, 0).is_err() || WinHttpReceiveResponse(req.0, std::ptr::null_mut()).is_err() {
            return Err("Sin respuesta del servidor (¿hay internet?).".into());
        }
        let query = |flag: u32| -> u64 {
            let mut v: u32 = 0;
            let mut len = 4u32;
            let _ = WinHttpQueryHeaders(req.0, flag | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some(&mut v as *mut _ as *mut _), &mut len, std::ptr::null_mut());
            v as u64
        };
        let status = query(WINHTTP_QUERY_STATUS_CODE) as u32;
        let total = query(WINHTTP_QUERY_CONTENT_LENGTH);
        let mut read_total = 0u64;
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let mut n = 0u32;
            if WinHttpReadData(req.0, buf.as_mut_ptr() as *mut _, buf.len() as u32, &mut n).is_err() {
                return Err("Se cortó la descarga.".into());
            }
            if n == 0 {
                break;
            }
            if !sink(&buf[..n as usize]) {
                return Err("Descarga cancelada.".into());
            }
            read_total += n as u64;
            progress(read_total, total);
        }
        Ok(status)
    }
}

pub fn get(url: &str, headers: &[(&str, &str)]) -> Result<Response, String> {
    let mut body = Vec::new();
    let status = request(url, headers, |c| {
        body.extend_from_slice(c);
        true
    }, |_, _| {})?;
    Ok(Response { status, body })
}

pub fn get_text(url: &str, headers: &[(&str, &str)]) -> Result<String, String> {
    let r = get(url, headers)?;
    if r.status >= 400 {
        return Err(format!("El servidor respondió {}.", r.status));
    }
    Ok(String::from_utf8_lossy(&r.body).into_owned())
}

/// Baja a un archivo. `progress` recibe 0..1. `cancel` devuelve true para cortar.
pub fn download(
    url: &str,
    headers: &[(&str, &str)],
    to: &Path,
    mut progress: impl FnMut(f64),
    cancel: impl Fn() -> bool,
) -> Result<(), String> {
    if let Some(d) = to.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let mut f = std::fs::File::create(to).map_err(|e| format!("No se pudo crear el archivo: {e}"))?;
    let status = request(url, headers, |c| !cancel() && f.write_all(c).is_ok(), |r, t| {
        if t > 0 {
            progress(r as f64 / t as f64)
        }
    });
    match status {
        Ok(s) if s < 400 => Ok(()),
        Ok(s) => {
            let _ = std::fs::remove_file(to);
            Err(format!("El servidor respondió {s}."))
        }
        Err(e) => {
            let _ = std::fs::remove_file(to);
            Err(e)
        }
    }
}

/// SHA-256 de un archivo en hexadecimal.
pub fn sha256_file(path: &Path) -> Option<String> {
    use sha2::{Digest, Sha256};
    let data = std::fs::read(path).ok()?;
    let h = Sha256::digest(&data);
    Some(h.iter().map(|b| format!("{b:02X}")).collect())
}

/// Firma Authenticode: (valida, sujeto del firmante).
pub fn signature(path: &Path) -> (bool, String) {
    use std::os::windows::process::CommandExt;
    let script = format!(
        "$s=Get-AuthenticodeSignature -LiteralPath '{}';Write-Output $s.Status;Write-Output $s.SignerCertificate.Subject",
        path.display().to_string().replace('\'', "''")
    );
    let out = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .creation_flags(0x0800_0000)
        .output();
    match out {
        Ok(o) => {
            let text = String::from_utf8_lossy(&o.stdout).to_string();
            let mut lines = text.lines();
            let status = lines.next().unwrap_or("").trim().to_string();
            let subject = lines.next().unwrap_or("").trim().to_string();
            (status == "Valid", subject)
        }
        Err(_) => (false, String::new()),
    }
}
