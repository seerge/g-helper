//! `OnScreenKeyboard.Show`：打开 Windows 的触控键盘，已经开着时不动。

use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::core::{GUID, HRESULT, IUnknown, IUnknown_Vtbl, interface};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, FindWindowW, GWL_STYLE, GetDesktopWindow, GetWindowLongW, WS_DISABLED,
    WS_VISIBLE,
};

use crate::snapshot::wide;
use std::ptr::null_mut;
use std::time::Duration;

const TAB_TIP: &str = r"C:\Program Files\Common Files\Microsoft Shared\ink\TabTip.exe";
const UI_HOST: GUID = GUID::from_u128(0x4ce576fa_83dc_4f88_951c_9d0782b4e376);
const WAIT: Duration = Duration::from_millis(100);
/// 源码会一直等；这里最多等五秒。
const TRIES: u32 = 50;

#[interface("37c994e7-432b-4834-a2f7-dce1f13b834b")]
unsafe trait ITipInvocation: IUnknown {
    unsafe fn toggle(&self, window: *mut std::ffi::c_void) -> HRESULT;
}

pub fn show() {
    std::thread::spawn(|| {
        let class = wide("IPTIP_Main_Window");
        let running = || unsafe { !FindWindowW(class.as_ptr(), wide("").as_ptr()).is_null() };
        if !running() {
            crate::app::open_path(TAB_TIP);
            for _ in 0..TRIES {
                if running() {
                    break;
                }
                std::thread::sleep(WAIT);
            }
            std::thread::sleep(WAIT);
        }
        if !is_open() {
            toggle();
        }
    });
}

fn toggle() {
    unsafe {
        if CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_err() {
            return;
        }
        if let Ok(host) = CoCreateInstance::<_, ITipInvocation>(&UI_HOST, None, CLSCTX_ALL) {
            let _ = host.toggle(GetDesktopWindow());
        }
        CoUninitialize();
    }
}

fn is_open() -> bool {
    modern().unwrap_or_else(legacy)
}

/// 键盘关着时是顶层窗口，开着时在 `ApplicationFrameWindow` 里面。
fn modern() -> Option<bool> {
    let core = wide("Windows.UI.Core.CoreWindow");
    let caption = wide("Microsoft Text Input Application");
    let frame = wide("ApplicationFrameWindow");
    unsafe {
        let inside =
            |parent| !FindWindowExW(parent, null_mut(), core.as_ptr(), caption.as_ptr()).is_null();
        if inside(null_mut()) {
            return Some(false);
        }
        let mut parent = null_mut();
        loop {
            parent = FindWindowExW(null_mut(), parent, frame.as_ptr(), std::ptr::null());
            if parent.is_null() {
                return None;
            }
            if inside(parent) {
                return Some(true);
            }
        }
    }
}

fn legacy() -> bool {
    let class = wide("IPTip_Main_Window");
    unsafe {
        let window = FindWindowExW(null_mut(), null_mut(), class.as_ptr(), std::ptr::null());
        let style = GetWindowLongW(window, GWL_STYLE) as u32;
        !window.is_null() && style & WS_VISIBLE != 0 && style & WS_DISABLED == 0
    }
}
