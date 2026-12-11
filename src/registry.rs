//! Lectura y escritura minima del registro.

use windows::core::PCWSTR;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::*;

use crate::util::{from_wide, wide};

#[derive(Clone, Copy)]
pub enum Hive {
    LocalMachine,
    CurrentUser,
}

impl Hive {
    fn key(self) -> HKEY {
        match self {
            Hive::LocalMachine => HKEY_LOCAL_MACHINE,
            Hive::CurrentUser => HKEY_CURRENT_USER,
        }
    }
}

struct Key(HKEY);
impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

fn open(hive: Hive, path: &str, access: REG_SAM_FLAGS) -> Option<Key> {
    let p = wide(path);
    let mut h = HKEY::default();
    let r = unsafe { RegOpenKeyExW(hive.key(), PCWSTR(p.as_ptr()), Some(0), access, &mut h) };
    (r == ERROR_SUCCESS).then_some(Key(h))
}

fn create(hive: Hive, path: &str) -> Option<Key> {
    let p = wide(path);
    let mut h = HKEY::default();
    let r = unsafe {
        RegCreateKeyExW(hive.key(), PCWSTR(p.as_ptr()), None, PCWSTR::null(), REG_OPTION_NON_VOLATILE, KEY_ALL_ACCESS, None, &mut h, None)
    };
    (r == ERROR_SUCCESS).then_some(Key(h))
}

fn query(hive: Hive, path: &str, name: &str) -> Option<(REG_VALUE_TYPE, Vec<u8>)> {
    let k = open(hive, path, KEY_READ | KEY_WOW64_64KEY)?;
    let n = wide(name);
    let mut ty = REG_VALUE_TYPE::default();
    let mut size = 0u32;
    unsafe {
        if RegQueryValueExW(k.0, PCWSTR(n.as_ptr()), None, Some(&mut ty), None, Some(&mut size)) != ERROR_SUCCESS {
            return None;
        }
        let mut buf = vec![0u8; size as usize + 2];
        if RegQueryValueExW(k.0, PCWSTR(n.as_ptr()), None, Some(&mut ty), Some(buf.as_mut_ptr()), Some(&mut size))
            != ERROR_SUCCESS
        {
            return None;
        }
        buf.truncate(size as usize);
        Some((ty, buf))
    }
}

pub fn read_string(hive: Hive, path: &str, name: &str) -> Option<String> {
    let (ty, buf) = query(hive, path, name)?;
    if ty != REG_SZ && ty != REG_EXPAND_SZ && ty != REG_MULTI_SZ {
        return None;
    }
    let words: Vec<u16> = buf.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    Some(from_wide(&words))
}

pub fn read_dword(hive: Hive, path: &str, name: &str) -> Option<u32> {
    let (ty, buf) = query(hive, path, name)?;
    if ty == REG_DWORD && buf.len() >= 4 {
        Some(u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]))
    } else if ty == REG_SZ {
        let words: Vec<u16> = buf.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        from_wide(&words).trim().parse().ok()
    } else {
        None
    }
}

pub fn write_string(hive: Hive, path: &str, name: &str, value: &str) -> bool {
    let Some(k) = create(hive, path) else { return false };
    let n = wide(name);
    let v = wide(value);
    let bytes = unsafe { std::slice::from_raw_parts(v.as_ptr() as *const u8, v.len() * 2) };
    unsafe { RegSetValueExW(k.0, PCWSTR(n.as_ptr()), None, REG_SZ, Some(bytes)) == ERROR_SUCCESS }
}

pub fn write_expand_string(hive: Hive, path: &str, name: &str, value: &str) -> bool {
    let Some(k) = create(hive, path) else { return false };
    let n = wide(name);
    let v = wide(value);
    let bytes = unsafe { std::slice::from_raw_parts(v.as_ptr() as *const u8, v.len() * 2) };
    unsafe { RegSetValueExW(k.0, PCWSTR(n.as_ptr()), None, REG_EXPAND_SZ, Some(bytes)) == ERROR_SUCCESS }
}

pub fn write_dword(hive: Hive, path: &str, name: &str, value: u32) -> bool {
    let Some(k) = create(hive, path) else { return false };
    let n = wide(name);
    unsafe { RegSetValueExW(k.0, PCWSTR(n.as_ptr()), None, REG_DWORD, Some(&value.to_le_bytes())) == ERROR_SUCCESS }
}

pub fn delete_value(hive: Hive, path: &str, name: &str) -> bool {
    let Some(k) = open(hive, path, KEY_SET_VALUE) else { return false };
    let n = wide(name);
    unsafe { RegDeleteValueW(k.0, PCWSTR(n.as_ptr())) == ERROR_SUCCESS }
}

pub fn delete_tree(hive: Hive, path: &str) -> bool {
    let p = wide(path);
    unsafe { RegDeleteTreeW(hive.key(), PCWSTR(p.as_ptr())) == ERROR_SUCCESS }
}

/// Nombres de las subclaves.
pub fn subkeys(hive: Hive, path: &str) -> Vec<String> {
    let mut out = Vec::new();
    let Some(k) = open(hive, path, KEY_READ | KEY_WOW64_64KEY) else { return out };
    let mut i = 0;
    loop {
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let r = unsafe {
            RegEnumKeyExW(k.0, i, Some(windows::core::PWSTR(buf.as_mut_ptr())), &mut len, None, None, None, None)
        };
        if r != ERROR_SUCCESS {
            break;
        }
        out.push(String::from_utf16_lossy(&buf[..len as usize]));
        i += 1;
    }
    out
}

/// Nombres de los valores de una clave.
pub fn value_names(hive: Hive, path: &str) -> Vec<String> {
    let mut out = Vec::new();
    let Some(k) = open(hive, path, KEY_READ) else { return out };
    let mut i = 0;
    loop {
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let r = unsafe {
            RegEnumValueW(k.0, i, Some(windows::core::PWSTR(buf.as_mut_ptr())), &mut len, None, None, None, None)
        };
        if r != ERROR_SUCCESS {
            break;
        }
        out.push(String::from_utf16_lossy(&buf[..len as usize]));
        i += 1;
    }
    out
}
