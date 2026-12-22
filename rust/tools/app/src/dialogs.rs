//! Windows 的打开和保存文件对话框。会一直等到用户选完，不要在界面线程上调用。

use crate::snapshot::wide;
use std::mem::size_of;
use std::path::PathBuf;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, GetSaveFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_HIDEREADONLY,
    OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT, OPENFILENAMEW,
};

/// 选一个文件。`filter` 是名称和通配符，`owner` 是对话框要盖住的窗口句柄。
pub fn choose(owner: isize, save: bool, filter: (&str, &str)) -> Option<PathBuf> {
    let filters: Vec<u16> = [filter.0, filter.1, ""]
        .into_iter()
        .flat_map(wide)
        .collect();
    let extension = wide(filter.1.trim_start_matches("*."));
    let mut name = [0u16; 1024];
    let mut request = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner as HWND,
        lpstrFilter: filters.as_ptr(),
        lpstrFile: name.as_mut_ptr(),
        nMaxFile: name.len() as u32,
        lpstrInitialDir: null_mut(),
        Flags: OFN_EXPLORER | OFN_HIDEREADONLY | OFN_NOCHANGEDIR,
        ..OPENFILENAMEW::default()
    };
    let chosen = unsafe {
        if save {
            request.lpstrDefExt = extension.as_ptr();
            request.Flags |= OFN_OVERWRITEPROMPT;
            GetSaveFileNameW(&mut request)
        } else {
            request.Flags |= OFN_FILEMUSTEXIST;
            GetOpenFileNameW(&mut request)
        }
    };
    let length = name.iter().position(|unit| *unit == 0)?;
    (chosen != 0).then(|| PathBuf::from(String::from_utf16_lossy(&name[..length])))
}
