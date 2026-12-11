//! HID minimo sobre SetupAPI y hid.dll: enumerar, abrir, reportes feature, entrada y salida.

use windows::core::{GUID, PCWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW,
    SetupDiGetDeviceInterfaceDetailW, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, SP_DEVICE_INTERFACE_DATA,
    SP_DEVICE_INTERFACE_DETAIL_DATA_W,
};
use windows::Win32::Devices::HumanInterfaceDevice::{
    HidD_FreePreparsedData, HidD_GetFeature, HidD_GetHidGuid, HidD_GetPreparsedData, HidD_SetFeature,
    HidD_SetOutputReport, HidP_GetCaps, HIDP_CAPS, PHIDP_PREPARSED_DATA,
};
use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_FLAGS_AND_ATTRIBUTES, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResultEx, OVERLAPPED};
use windows::Win32::System::Threading::CreateEventW;

/// Rutas de todas las interfaces HID presentes.
pub fn enumerate() -> Vec<String> {
    let mut paths = Vec::new();
    unsafe {
        let guid: GUID = HidD_GetHidGuid();
        let Ok(set) = SetupDiGetClassDevsW(Some(&guid), PCWSTR::null(), None, DIGCF_PRESENT | DIGCF_DEVICEINTERFACE)
        else {
            return paths;
        };
        let mut i = 0;
        loop {
            let mut data = SP_DEVICE_INTERFACE_DATA { cbSize: std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32, ..Default::default() };
            if SetupDiEnumDeviceInterfaces(set, None, &guid, i, &mut data).is_err() {
                break;
            }
            i += 1;
            let mut size = 0u32;
            let _ = SetupDiGetDeviceInterfaceDetailW(set, &data, None, 0, Some(&mut size), None);
            if size == 0 {
                continue;
            }
            let mut buf = vec![0u8; size as usize + 8];
            let detail = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
            (*detail).cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            if SetupDiGetDeviceInterfaceDetailW(set, &data, Some(detail), size, None, None).is_ok() {
                let p = (*detail).DevicePath.as_ptr();
                let mut len = 0;
                while *p.add(len) != 0 {
                    len += 1;
                }
                paths.push(String::from_utf16_lossy(std::slice::from_raw_parts(p, len)));
            }
        }
        let _ = SetupDiDestroyDeviceInfoList(set);
    }
    paths
}

/// Un dispositivo HID abierto. Se cierra al soltarlo.
pub struct HidDevice {
    pub handle: HANDLE,
    pub path: String,
    overlapped: bool,
}

unsafe impl Send for HidDevice {}
unsafe impl Sync for HidDevice {}

#[derive(Clone, Copy, Debug, Default)]
pub struct Caps {
    pub usage: u16,
    pub usage_page: u16,
    pub input_len: u16,
    pub output_len: u16,
    pub feature_len: u16,
}

impl HidDevice {
    /// Abre la ruta. `access`: 0 (solo feature), lectura, o lectura y escritura.
    pub fn open(path: &str, read: bool, write: bool, overlapped: bool) -> Option<HidDevice> {
        let w = crate::util::wide(path);
        let mut access = 0u32;
        if read {
            access |= GENERIC_READ.0;
        }
        if write {
            access |= GENERIC_WRITE.0;
        }
        let flags = if overlapped { FILE_FLAG_OVERLAPPED } else { FILE_FLAGS_AND_ATTRIBUTES(0) };
        unsafe {
            CreateFileW(PCWSTR(w.as_ptr()), access, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, flags, None)
                .ok()
                .map(|handle| HidDevice { handle, path: path.to_string(), overlapped })
        }
    }

    pub fn caps(&self) -> Option<Caps> {
        unsafe {
            let mut pre = PHIDP_PREPARSED_DATA::default();
            if HidD_GetPreparsedData(self.handle, &mut pre) == 0 {
                return None;
            }
            let mut c = HIDP_CAPS::default();
            let ok = HidP_GetCaps(pre, &mut c).is_ok();
            let _ = HidD_FreePreparsedData(pre);
            ok.then_some(Caps {
                usage: c.Usage,
                usage_page: c.UsagePage,
                input_len: c.InputReportByteLength,
                output_len: c.OutputReportByteLength,
                feature_len: c.FeatureReportByteLength,
            })
        }
    }

    pub fn set_feature(&self, buf: &[u8]) -> bool {
        unsafe { HidD_SetFeature(self.handle, buf.as_ptr() as *const _, buf.len() as u32) != 0 }
    }

    pub fn get_feature(&self, buf: &mut [u8]) -> bool {
        unsafe { HidD_GetFeature(self.handle, buf.as_mut_ptr() as *mut _, buf.len() as u32) != 0 }
    }

    pub fn set_output(&self, buf: &[u8]) -> bool {
        unsafe { HidD_SetOutputReport(self.handle, buf.as_ptr() as *const _, buf.len() as u32) != 0 }
    }

    /// Lectura bloqueante (dispositivo abierto sin overlapped). None si se desconecto.
    pub fn read_blocking(&self, buf: &mut [u8]) -> Option<usize> {
        let mut n = 0u32;
        unsafe { ReadFile(self.handle, Some(buf), Some(&mut n), None).ok().map(|_| n as usize) }
    }

    /// Cancela una lectura bloqueante de otro hilo (el hilo sale y suelta el dispositivo).
    pub fn cancel(&self) {
        unsafe {
            let _ = CancelIoEx(self.handle, None);
        }
    }

    /// Escritura con tiempo maximo (dispositivo overlapped).
    pub fn write_timeout(&self, buf: &[u8], ms: u32) -> bool {
        if !self.overlapped {
            let mut n = 0u32;
            return unsafe { WriteFile(self.handle, Some(buf), Some(&mut n), None).is_ok() };
        }
        unsafe {
            let Ok(ev) = CreateEventW(None, true, false, PCWSTR::null()) else { return false };
            let mut ov = OVERLAPPED { hEvent: ev, ..Default::default() };
            let _ = WriteFile(self.handle, Some(buf), None, Some(&mut ov));
            let mut n = 0u32;
            let ok = GetOverlappedResultEx(self.handle, &ov, &mut n, ms, false).is_ok();
            if !ok {
                let _ = CancelIoEx(self.handle, Some(&ov));
                let _ = GetOverlappedResultEx(self.handle, &ov, &mut n, 100, false);
            }
            let _ = CloseHandle(ev);
            ok
        }
    }

    /// Lectura con tiempo maximo (dispositivo overlapped). None si no llego nada.
    pub fn read_timeout(&self, buf: &mut [u8], ms: u32) -> Option<usize> {
        unsafe {
            let Ok(ev) = CreateEventW(None, true, false, PCWSTR::null()) else { return None };
            let mut ov = OVERLAPPED { hEvent: ev, ..Default::default() };
            let _ = ReadFile(self.handle, Some(buf), None, Some(&mut ov));
            let mut n = 0u32;
            let ok = GetOverlappedResultEx(self.handle, &ov, &mut n, ms, false).is_ok();
            if !ok {
                let _ = CancelIoEx(self.handle, Some(&ov));
                let _ = GetOverlappedResultEx(self.handle, &ov, &mut n, 100, false);
            }
            let _ = CloseHandle(ev);
            ok.then_some(n as usize)
        }
    }
}

impl Drop for HidDevice {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.handle);
        }
    }
}

/// Rutas de un VID/PID que contienen todos los fragmentos dados (en minusculas).
pub fn find(vid: u16, pid: u16, parts: &[&str]) -> Vec<String> {
    let needle = format!("vid_{vid:04x}&pid_{pid:04x}");
    enumerate()
        .into_iter()
        .filter(|p| {
            let l = p.to_lowercase();
            l.contains(&needle) && parts.iter().all(|x| l.contains(x))
        })
        .collect()
}
