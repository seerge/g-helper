//! 查询 ASUS 的 BIOS 与驱动列表并和本机比较。只读：不下载，也不安装。
//! 只在用户打开更新窗口或按刷新时联网，发送的只有型号。

use crate::snapshot::{registry_string, wide};
use asus_planner::updates::{
    LocalDriver, Update, extension_driver, inf_version, newest, parse_updates, parse_version,
    resolve_bios, resolve_drivers, smbios_serial, updates_path,
};
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    CM_GETIDLIST_FILTER_PRESENT, CM_Get_DevNode_PropertyW, CM_Get_Device_ID_List_SizeW,
    CM_Get_Device_ID_ListW, CM_Locate_DevNodeW, CR_SUCCESS,
};
use windows_sys::Win32::Devices::Properties::{
    DEVPKEY_Device_DeviceDesc, DEVPKEY_Device_DriverProvider, DEVPKEY_Device_DriverVersion,
    DEVPKEY_Device_ExtendedConfigurationIds, DEVPKEY_Device_HardwareIds,
};
use windows_sys::Win32::Foundation::DEVPROPKEY;
use windows_sys::Win32::Networking::WinHttp::*;
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, RegCloseKey, RegEnumKeyExW,
    RegOpenKeyExW,
};
use windows_sys::Win32::System::SystemInformation::GetSystemFirmwareTable;

const HOST: &str = "rog.asus.com";
/// 列表约 100 KB，本程序约 19 MB；超过这个大小就当成异常。
const MAX_RESPONSE: usize = 64 << 20;
const MAX_INF: u64 = 2 << 20;

pub fn bios(model: &str, bios: &str, rog: bool) -> Result<Vec<Update>, String> {
    let mut updates = fetch("GetPDBIOS", model, rog)?;
    resolve_bios(&mut updates, bios, mcu_version, firmware_version);
    Ok(updates)
}

pub fn drivers(model: &str, rog: bool) -> Result<Vec<Update>, String> {
    let mut updates = fetch("GetPDDrivers", model, rog)?;
    resolve_drivers(&mut updates, &inventory(), staged_versions, || {
        let packages = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages";
        subkeys(HKEY_CURRENT_USER, packages)
    });
    Ok(updates)
}

pub fn serial_number() -> Option<String> {
    let provider = u32::from_be_bytes(*b"RSMB");
    let size = unsafe { GetSystemFirmwareTable(provider, 0, null_mut(), 0) };
    let mut table = vec![0u8; size as usize];
    let read = unsafe { GetSystemFirmwareTable(provider, 0, table.as_mut_ptr(), size) };
    smbios_serial(table.get(..read as usize)?)
}

fn fetch(kind: &str, model: &str, rog: bool) -> Result<Vec<Update>, String> {
    let path = updates_path(kind, model, rog);
    if let Some(updates) = parse_updates(&get(&path)?)? {
        return Ok(updates);
    }
    // 接口偶尔返回空列表，源码换一个无意义的参数再试一次。
    let retry = parse_updates(&get(&format!("{path}&tag=42"))?)?;
    Ok(retry.unwrap_or_default())
}

struct Internet(*mut c_void);
impl Drop for Internet {
    fn drop(&mut self) {
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn opened(handle: *mut c_void) -> Result<Internet, String> {
    if handle.is_null() {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(Internet(handle))
}

fn done(result: i32) -> Result<(), String> {
    if result == 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(())
}

fn get(path: &str) -> Result<String, String> {
    String::from_utf8(download(HOST, path)?).map_err(|error| error.to_string())
}

/// 用 HTTPS 取回一个文件。
pub fn download(server: &str, path: &str) -> Result<Vec<u8>, String> {
    let agent = wide("asus-laptop-control");
    let (host, path, verb) = (wide(server), wide(path), wide("GET"));
    unsafe {
        let proxy = WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY;
        let session = opened(WinHttpOpen(agent.as_ptr(), proxy, null(), null(), 0))?;
        done(WinHttpSetTimeouts(
            session.0, 10_000, 10_000, 10_000, 20_000,
        ))?;
        let connection = opened(WinHttpConnect(session.0, host.as_ptr(), 443, 0))?;
        let request = opened(WinHttpOpenRequest(
            connection.0,
            verb.as_ptr(),
            path.as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        let decompress = WINHTTP_DECOMPRESSION_FLAG_GZIP | WINHTTP_DECOMPRESSION_FLAG_DEFLATE;
        WinHttpSetOption(
            request.0,
            WINHTTP_OPTION_DECOMPRESSION,
            (&raw const decompress).cast(),
            size_of_val(&decompress) as u32,
        );
        done(WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0))?;
        done(WinHttpReceiveResponse(request.0, null_mut()))?;
        let (mut status, mut size) = (0u32, size_of::<u32>() as u32);
        done(WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&raw mut status).cast(),
            &mut size,
            null_mut(),
        ))?;
        if status != 200 {
            return Err(format!("{server}: HTTP {status}"));
        }
        let mut body = Vec::new();
        loop {
            let (mut chunk, mut read) = ([0u8; 16384], 0);
            let length = chunk.len() as u32;
            done(WinHttpReadData(
                request.0,
                chunk.as_mut_ptr().cast(),
                length,
                &mut read,
            ))?;
            if read == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..read as usize]);
            if body.len() > MAX_RESPONSE {
                return Err(format!("{server}: response too large"));
            }
        }
        Ok(body)
    }
}

fn split_list(units: &[u16]) -> Vec<String> {
    units
        .split(|unit| *unit == 0)
        .filter(|part| !part.is_empty())
        .map(String::from_utf16_lossy)
        .collect()
}

fn present_devices() -> Vec<String> {
    let (mut length, flags) = (0, CM_GETIDLIST_FILTER_PRESENT);
    unsafe {
        if CM_Get_Device_ID_List_SizeW(&mut length, null(), flags) != CR_SUCCESS {
            return Vec::new();
        }
        let mut buffer = vec![0u16; length as usize];
        if CM_Get_Device_ID_ListW(null(), buffer.as_mut_ptr(), length, flags) != CR_SUCCESS {
            return Vec::new();
        }
        split_list(&buffer)
    }
}

fn locate(device: &str) -> Option<u32> {
    let (mut node, device) = (0, wide(device));
    let result = unsafe { CM_Locate_DevNodeW(&mut node, device.as_ptr(), 0) };
    (result == CR_SUCCESS).then_some(node)
}

fn property(node: u32, key: &DEVPROPKEY) -> Vec<String> {
    let (mut kind, mut size) = (0, 0u32);
    unsafe {
        CM_Get_DevNode_PropertyW(node, key, &mut kind, null_mut(), &mut size, 0);
        let mut buffer = vec![0u16; (size as usize).div_ceil(2)];
        let bytes = buffer.as_mut_ptr().cast();
        if CM_Get_DevNode_PropertyW(node, key, &mut kind, bytes, &mut size, 0) != CR_SUCCESS {
            return Vec::new();
        }
        split_list(&buffer)
    }
}

fn inventory() -> Vec<LocalDriver> {
    let mut list = Vec::new();
    for node in present_devices().iter().filter_map(|device| locate(device)) {
        let first = |key| property(node, key).into_iter().next();
        if let Some(version) = first(&DEVPKEY_Device_DriverVersion) {
            let entry = first(&DEVPKEY_Device_DeviceDesc).unwrap_or_default();
            for match_id in property(node, &DEVPKEY_Device_HardwareIds) {
                list.push(LocalDriver {
                    match_id,
                    version: version.clone(),
                    extension: false,
                    entry: entry.clone(),
                });
            }
        }
        let extended = property(node, &DEVPKEY_Device_ExtendedConfigurationIds);
        list.extend(extended.iter().filter_map(|entry| extension_driver(entry)));
    }
    for name in subkeys(HKEY_LOCAL_MACHINE, r"SOFTWARE\ASUS") {
        let version = registry_string(&format!(r"SOFTWARE\ASUS\{name}"), "DisplayVersion");
        if let Some(version) = version.filter(|version| parse_version(version).is_some()) {
            list.push(LocalDriver {
                match_id: String::new(),
                version,
                extension: true,
                entry: name,
            });
        }
    }
    list
}

fn mcu_version() -> Option<String> {
    let key = r"SOFTWARE\ASUS\FWVersion\ROGMCUFW";
    let raw =
        registry_string(key, "Main FW version").or_else(|| registry_string(key, "FW version"));
    raw?.rsplit('.').next().map(str::to_owned)
}

fn firmware_version(title: &str) -> Option<String> {
    let key = title.split(['_', ' ']).next()?.to_lowercase();
    if key.len() < 2 {
        return None;
    }
    present_devices()
        .iter()
        .filter(|device| device.to_uppercase().starts_with(r"UEFI\RES"))
        .filter_map(|device| locate(device))
        .find_map(|node| {
            let first = |key| property(node, key).into_iter().next();
            let name = first(&DEVPKEY_Device_DeviceDesc)?;
            let provider = first(&DEVPKEY_Device_DriverProvider);
            if !name.to_lowercase().contains(&key) || provider.as_deref() == Some("Microsoft") {
                return None;
            }
            let version = first(&DEVPKEY_Device_DriverVersion)?;
            version.rsplit('.').next().map(str::to_owned)
        })
}

/// 驱动存储里已有、但没有用在当前设备上的版本。键是小写硬件编号。
fn staged_versions(hardware: &HashSet<String>) -> HashMap<String, String> {
    let mut map: HashMap<String, String> = HashMap::new();
    let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let files = std::fs::read_dir(std::path::Path::new(&windows).join("INF"));
    for file in files.into_iter().flatten().flatten() {
        let name = file.file_name().to_string_lossy().to_lowercase();
        let small = file.metadata().is_ok_and(|data| data.len() <= MAX_INF);
        if !(name.starts_with("oem") && name.ends_with(".inf") && small) {
            continue;
        }
        let Ok(bytes) = std::fs::read(file.path()) else {
            continue;
        };
        let text = inf_text(&bytes);
        let lower = text.to_lowercase();
        let Some(version) = inf_version(&text) else {
            continue;
        };
        for id in hardware.iter().filter(|id| lower.contains(id.as_str())) {
            let known = map.get(id).map(String::as_str);
            let best = newest(known.into_iter().chain([version])).map(str::to_owned);
            map.extend(best.map(|best| (id.clone(), best)));
        }
    }
    map
}

/// INF 是 UTF-16 LE（带 BOM）或单字节文本。
fn inf_text(bytes: &[u8]) -> String {
    match bytes.strip_prefix(&[0xff, 0xfe]) {
        Some(bytes) => {
            let units = bytes.as_chunks().0.iter();
            let units = units.map(|pair| u16::from_le_bytes(*pair));
            String::from_utf16_lossy(&units.collect::<Vec<_>>())
        }
        None => String::from_utf8_lossy(bytes).into_owned(),
    }
}

fn subkeys(root: HKEY, path: &str) -> Vec<String> {
    let (mut key, path) = (null_mut(), wide(path));
    let mut names = Vec::new();
    unsafe {
        if RegOpenKeyExW(root, path.as_ptr(), 0, KEY_READ, &mut key) != 0 {
            return names;
        }
        for index in 0.. {
            let (mut buffer, mut length) = ([0u16; 256], 256);
            let name = buffer.as_mut_ptr();
            let none = (null_mut(), null_mut(), null_mut(), null_mut());
            if RegEnumKeyExW(
                key,
                index,
                name,
                &mut length,
                none.0,
                none.1,
                none.2,
                none.3,
            ) != 0
            {
                break;
            }
            names.push(String::from_utf16_lossy(&buffer[..length as usize]));
        }
        RegCloseKey(key);
    }
    names
}
