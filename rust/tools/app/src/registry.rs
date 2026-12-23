//! 注册表中数值和文字的读写。
#![allow(unsafe_op_in_unsafe_fn)]

use crate::snapshot::wide;
use std::ffi::c_void;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows_sys::Win32::System::Registry::{
    HKEY, KEY_READ, REG_DWORD, REG_SZ, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegCloseKey,
    RegDeleteKeyValueW, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, RegSetKeyValueW,
};
pub use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

/// 名称为空字符串时是默认值。
pub fn dword(root: HKEY, key: &str, name: &str) -> Option<u32> {
    let (mut value, mut size) = (0u32, 4u32);
    let status = unsafe {
        RegGetValueW(
            root,
            wide(key).as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            (&raw mut value).cast(),
            &mut size,
        )
    };
    (status == 0).then_some(value)
}

pub fn text(root: HKEY, key: &str, name: &str) -> Option<String> {
    let mut buffer = [0u16; 512];
    let mut size = size_of_val(&buffer) as u32;
    let status = unsafe {
        RegGetValueW(
            root,
            wide(key).as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut size,
        )
    };
    let end = buffer.iter().position(|unit| *unit == 0)?;
    (status == 0).then(|| String::from_utf16_lossy(&buffer[..end]))
}

fn open(root: HKEY, key: &str) -> Option<HKEY> {
    let mut opened = null_mut();
    let status = unsafe { RegOpenKeyExW(root, wide(key).as_ptr(), 0, KEY_READ, &mut opened) };
    (status == 0).then_some(opened)
}

pub fn exists(root: HKEY, key: &str) -> bool {
    open(root, key).is_some_and(|key| {
        unsafe { RegCloseKey(key) };
        true
    })
}

pub fn subkeys(root: HKEY, key: &str) -> Vec<String> {
    let Some(key) = open(root, key) else {
        return Vec::new();
    };
    let mut names = Vec::new();
    for index in 0.. {
        let mut name = [0u16; 256];
        let mut length = name.len() as u32;
        let status = unsafe {
            RegEnumKeyExW(
                key,
                index,
                name.as_mut_ptr(),
                &mut length,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
            )
        };
        if status != 0 {
            break;
        }
        names.push(String::from_utf16_lossy(&name[..length as usize]));
    }
    unsafe { RegCloseKey(key) };
    names
}

fn set(
    root: HKEY,
    key: &str,
    name: &str,
    kind: u32,
    data: *const c_void,
    size: usize,
) -> Result<(), String> {
    let status = unsafe {
        RegSetKeyValueW(
            root,
            wide(key).as_ptr(),
            wide(name).as_ptr(),
            kind,
            data,
            size as u32,
        )
    };
    match status {
        0 => Ok(()),
        status => Err(format!("registry {key}\\{name}: error {status}")),
    }
}

/// 没有这个键时会建立。
pub fn set_dword(root: HKEY, key: &str, name: &str, value: u32) -> Result<(), String> {
    set(root, key, name, REG_DWORD, (&raw const value).cast(), 4)
}

pub fn set_text(root: HKEY, key: &str, name: &str, value: &str) -> Result<(), String> {
    let value = wide(value);
    let size = size_of_val(value.as_slice());
    set(root, key, name, REG_SZ, value.as_ptr().cast(), size)
}

/// 本来就没有这个值也算成功。
pub fn delete(root: HKEY, key: &str, name: &str) -> Result<(), String> {
    match unsafe { RegDeleteKeyValueW(root, wide(key).as_ptr(), wide(name).as_ptr()) } {
        0 | ERROR_FILE_NOT_FOUND => Ok(()),
        status => Err(format!("registry {key}\\{name}: error {status}")),
    }
}
