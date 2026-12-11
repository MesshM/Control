//! PawnIO: driver firmado y de codigo abierto que corre modulos chicos en el kernel. Control
//! trae dos modulos de PawnIO.Modules 0.2.11 (LGPL-2.1, Assets/PawnIO/COPYING):
//! SmbusPIIX4.bin (luz de la RAM) y AMDFamily17.bin (SMN y MSR del Ryzen: temperatura,
//! reloj y consumo, lo mismo que lee MSI Afterburner con su driver RTCore).
//! PawnIO solo atiende a procesos con privilegios de administrador.

use std::ffi::{c_char, c_void, CString};

use windows::core::{HRESULT, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HMODULE, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows::Win32::Foundation::FreeLibrary;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};

use crate::util::wide;

pub static SMBUS_MODULE: &[u8] = include_bytes!("../Assets/PawnIO/SmbusPIIX4.bin");
pub static AMD_MODULE: &[u8] = include_bytes!("../Assets/PawnIO/AMDFamily17.bin");

type OpenFn = unsafe extern "system" fn(*mut HANDLE) -> HRESULT;
type LoadFn = unsafe extern "system" fn(HANDLE, *const u8, usize) -> HRESULT;
type ExecFn =
    unsafe extern "system" fn(HANDLE, *const c_char, *const u64, usize, *mut u64, usize, *mut usize) -> HRESULT;
type CloseFn = unsafe extern "system" fn(HANDLE) -> HRESULT;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenError {
    /// PawnIO no esta instalado.
    NoDriver,
    /// El driver esta pero el proceso no es administrador.
    NeedsAdmin,
    /// El modulo no reconocio el hardware (SMBus no compatible, CPU que no es AMD...).
    Unsupported,
}

/// Una sesion de PawnIO con un modulo cargado.
pub struct Pawn {
    lib: HMODULE,
    handle: HANDLE,
    exec: ExecFn,
    close: CloseFn,
}

unsafe impl Send for Pawn {}
unsafe impl Sync for Pawn {}

/// Ruta de PawnIOLib.dll (registro de desinstalacion o Program Files).
pub fn find_library() -> Option<String> {
    let mut dirs = Vec::new();
    if let Some(d) = crate::registry::read_string(
        crate::registry::Hive::LocalMachine,
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\PawnIO",
        "InstallLocation",
    ) {
        dirs.push(d);
    }
    if let Some(pf) = std::env::var_os("ProgramFiles") {
        dirs.push(std::path::Path::new(&pf).join("PawnIO").to_string_lossy().into_owned());
    }
    dirs.into_iter()
        .map(|d| std::path::Path::new(&d).join("PawnIOLib.dll"))
        .find(|p| p.exists())
        .map(|p| p.to_string_lossy().into_owned())
}

impl Pawn {
    pub fn open(module: &[u8]) -> Result<Pawn, OpenError> {
        let path = find_library().ok_or(OpenError::NoDriver)?;
        unsafe {
            let w = wide(&path);
            let lib = LoadLibraryW(PCWSTR(w.as_ptr())).map_err(|_| OpenError::NoDriver)?;
            let get = |name: &[u8]| GetProcAddress(lib, windows::core::PCSTR(name.as_ptr()));
            let (Some(o), Some(l), Some(e), Some(c)) =
                (get(b"pawnio_open\0"), get(b"pawnio_load\0"), get(b"pawnio_execute\0"), get(b"pawnio_close\0"))
            else {
                let _ = FreeLibrary(lib);
                return Err(OpenError::NoDriver);
            };
            let open: OpenFn = std::mem::transmute(o);
            let load: LoadFn = std::mem::transmute(l);
            let exec: ExecFn = std::mem::transmute(e);
            let close: CloseFn = std::mem::transmute(c);
            let mut handle = HANDLE::default();
            let hr = open(&mut handle);
            if hr.is_err() {
                let _ = FreeLibrary(lib);
                // E_ACCESSDENIED: hace falta administrador.
                return Err(if hr.0 as u32 == 0x8007_0005 { OpenError::NeedsAdmin } else { OpenError::NoDriver });
            }
            if load(handle, module.as_ptr(), module.len()).is_err() {
                close(handle);
                let _ = FreeLibrary(lib);
                return Err(OpenError::Unsupported);
            }
            Ok(Pawn { lib, handle, exec, close })
        }
    }

    /// Llama a una funcion del modulo. None si fallo.
    pub fn call(&self, name: &str, input: &[u64], out_len: usize) -> Option<Vec<u64>> {
        let cname = CString::new(name).ok()?;
        let mut out = vec![0u64; out_len.max(1)];
        let mut returned = 0usize;
        let hr = unsafe {
            (self.exec)(
                self.handle,
                cname.as_ptr(),
                input.as_ptr(),
                input.len(),
                out.as_mut_ptr(),
                out_len,
                &mut returned,
            )
        };
        hr.is_ok().then_some(out)
    }
}

impl Drop for Pawn {
    fn drop(&mut self) {
        unsafe {
            (self.close)(self.handle);
            let _ = FreeLibrary(self.lib);
        }
    }
}

/// Mutex que comparten todos los programas que tocan el SMBus (OpenRGB, HWiNFO, iCUE, MSI).
const BUS_MUTEX: &str = r"Global\Access_SMBUS.HTP.Method";

struct BusMutex(HANDLE);
unsafe impl Send for BusMutex {}
unsafe impl Sync for BusMutex {}

/// SMBus de la placa (AMD, compatible PIIX4). ioctl_smbus_xfer con
/// `[direccion, lectura(1)/escritura(0), comando, protocolo, dato]`.
pub struct Smbus {
    pawn: Pawn,
    mutex: BusMutex,
}

/// Bus tomado: se suelta al salir del alcance. Reentrante (mutex de Windows).
pub struct BusLock<'a> {
    owner: Option<&'a BusMutex>,
}

impl Drop for BusLock<'_> {
    fn drop(&mut self) {
        if let Some(m) = self.owner {
            unsafe {
                let _ = ReleaseMutex(m.0);
            }
        }
    }
}

const PROTO_BYTE: u64 = 1;
const PROTO_BYTE_DATA: u64 = 2;
const PROTO_WORD_DATA: u64 = 3;

impl Smbus {
    pub fn open() -> Result<Smbus, OpenError> {
        let pawn = Pawn::open(SMBUS_MODULE)?;
        let name = wide(BUS_MUTEX);
        let h = unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) }.unwrap_or_default();
        Ok(Smbus { pawn, mutex: BusMutex(h) })
    }

    /// Toma el bus para una secuencia entera, como MSI Center. Pasados 2 s sigue igual.
    pub fn lock(&self) -> BusLock<'_> {
        if self.mutex.0.is_invalid() {
            return BusLock { owner: None };
        }
        let r = unsafe { WaitForSingleObject(self.mutex.0, 2000) };
        // WAIT_ABANDONED: el dueno anterior murio con el bus tomado; ya es nuestro.
        if r == WAIT_OBJECT_0 || r == WAIT_ABANDONED {
            BusLock { owner: Some(&self.mutex) }
        } else {
            BusLock { owner: None }
        }
    }

    fn xfer(&self, address: u8, read: bool, command: u8, proto: u64, data: u8) -> Option<u64> {
        let _l = self.lock();
        self.pawn
            .call("ioctl_smbus_xfer", &[address as u64, read as u64, command as u64, proto, data as u64], 1)
            .map(|v| v[0])
    }

    /// Escribe un byte. MSI Center reintenta hasta 30 veces cada escritura.
    pub fn write_byte(&self, address: u8, command: u8, value: u8) -> bool {
        for attempt in 1..=30 {
            if self.xfer(address, false, command, PROTO_BYTE_DATA, value).is_some() {
                return true;
            }
            crate::util::sleep_ms(if attempt < 5 { 2 } else { 10 });
        }
        false
    }

    /// Pagina del SPD de DDR4 (0 o 1) con un "send byte" a 0x36 / 0x37.
    pub fn spd_page(&self, page: u8) {
        let _ = self.xfer(if page == 0 { 0x36 } else { 0x37 }, false, 0, PROTO_BYTE, 0);
    }

    pub fn read_byte(&self, address: u8, command: u8) -> Option<u8> {
        self.xfer(address, true, command, PROTO_BYTE_DATA, 0).map(|v| v as u8)
    }

    pub fn read_word(&self, address: u8, command: u8) -> Option<u16> {
        for attempt in 1..=3u64 {
            if let Some(v) = self.xfer(address, true, command, PROTO_WORD_DATA, 0) {
                return Some(v as u16);
            }
            crate::util::sleep_ms(30 * attempt);
        }
        None
    }
}

impl Drop for Smbus {
    fn drop(&mut self) {
        if !self.mutex.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.mutex.0);
            }
        }
    }
}

/// CPU AMD familia 17h en adelante: SMN y MSR.
pub struct Amd {
    pawn: Pawn,
}

impl Amd {
    pub fn open() -> Result<Amd, OpenError> {
        Ok(Amd { pawn: Pawn::open(AMD_MODULE)? })
    }

    pub fn smn(&self, address: u32) -> Option<u32> {
        self.pawn.call("ioctl_read_smn", &[address as u64], 1).map(|v| v[0] as u32)
    }

    /// Lee un MSR en el nucleo donde corre el hilo (fijar la afinidad antes).
    pub fn msr(&self, index: u32) -> Option<u64> {
        self.pawn.call("ioctl_read_msr", &[index as u64], 1).map(|v| v[0])
    }
}

#[allow(dead_code)]
fn _assert_types() {
    let _: *const c_void = std::ptr::null();
}
