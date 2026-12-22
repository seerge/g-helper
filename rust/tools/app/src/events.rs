//! Windows 的电源、屏幕、上盖和登录事件：`Program.cs` 的 `SystemEvents` 处理和
//! `Settings.WndProc`。用一个不显示的窗口接收，另外记录本程序何时失去焦点。

use crate::snapshot::wide;
use std::cell::RefCell;
use std::mem::size_of;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::Power::{
    POWERBROADCAST_SETTING, RegisterPowerSettingNotification, RegisterSuspendResumeNotification,
};
use windows_sys::Win32::System::RemoteDesktop::{
    NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification,
};
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DBT_DEVICEARRIVAL, DBT_DEVICEREMOVECOMPLETE, DBT_DEVTYP_DEVICEINTERFACE,
    DEV_BROADCAST_DEVICEINTERFACE_W, DEVICE_NOTIFY_WINDOW_HANDLE, DefWindowProcW, DispatchMessageW,
    EVENT_SYSTEM_FOREGROUND, GetForegroundWindow, GetMessageW, GetWindowThreadProcessId, MSG,
    PBT_APMPOWERSTATUSCHANGE, PBT_APMRESUMEAUTOMATIC, PBT_APMSUSPEND, PBT_POWERSETTINGCHANGE,
    RegisterClassW, RegisterDeviceNotificationW, WINEVENT_OUTOFCONTEXT, WM_DEVICECHANGE,
    WM_DISPLAYCHANGE, WM_ENDSESSION, WM_POWERBROADCAST, WM_SETTINGCHANGE, WM_WTSSESSION_CHANGE,
    WNDCLASSW, WTS_CONSOLE_CONNECT, WTS_SESSION_LOCK, WTS_SESSION_LOGON, WTS_SESSION_UNLOCK,
};
use windows_sys::core::GUID;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    DisplayOff,
    DisplayOn,
    LidClosed,
    LidOpened,
    Locked,
    Unlocked,
    Resumed,
    /// 电源状态有变化，不一定是换了电源。
    PowerStatus,
    /// 接上或拔掉了 HID 设备。
    HidChanged,
    /// Windows 的省电模式打开或关闭。
    EnergySaver(bool),
    /// 屏幕的数量、分辨率或刷新率变了。
    DisplayChanged,
    /// 前台换成了这个进程的窗口；只在 `WATCH_FOREGROUND` 打开时通知。
    Foreground(u32),
    /// Windows 的设置变了，包括浅色和深色。
    SettingsChanged,
    /// 即将睡眠；处理完才返回。
    Suspending,
    /// 正在关机或注销；处理完才返回。
    Ending,
}

const CONSOLE_DISPLAY_STATE: GUID = GUID::from_u128(0x6fe69556_704a_47a0_8f24_c28d936fda47);
/// `EnergySaverStatus`。
const ENERGY_SAVER: GUID = GUID::from_u128(0x550e8400_e29b_41d4_a716_446655440000);
const HID_INTERFACE: GUID = GUID::from_u128(0x4d1e55b2_f16f_11cf_88cb_001111000030);
const LID_SWITCH: GUID = GUID::from_u128(0xba3e0f4d_b817_4094_a2d1_d56379e6a0f3);
/// `HasAnyFocus(trayClick)`：点托盘会先抢走焦点，刚失去的仍算有。
const JUST_LOST: u64 = 300;

type Handler = Box<dyn Fn(Event)>;
thread_local! {
    static HANDLER: RefCell<Option<Handler>> = const { RefCell::new(None) };
}
/// 本程序最近一次失去焦点的时间；`u64::MAX` 表示正持有焦点。
static FOCUS_LOST: AtomicU64 = AtomicU64::new(0);
/// 浮层只在游戏中显示时才需要知道前台程序。
pub static WATCH_FOREGROUND: AtomicBool = AtomicBool::new(false);

pub fn listen(handler: impl Fn(Event) + Send + 'static) {
    std::thread::spawn(move || {
        HANDLER.set(Some(Box::new(handler)));
        let class = wide("AsusLaptopControlEvents");
        let description = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            lpszClassName: class.as_ptr(),
            ..WNDCLASSW::default()
        };
        unsafe {
            RegisterClassW(&description);
            // 只收消息的窗口收不到关机通知，所以建普通窗口但不显示。
            let window = CreateWindowExW(
                0,
                class.as_ptr(),
                null(),
                0,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                null_mut(),
                null(),
            );
            if window.is_null() {
                crate::journal::write("Windows events are unavailable");
                return;
            }
            for setting in [CONSOLE_DISPLAY_STATE, LID_SWITCH, ENERGY_SAVER] {
                RegisterPowerSettingNotification(window, &setting, DEVICE_NOTIFY_WINDOW_HANDLE);
            }
            let interface = DEV_BROADCAST_DEVICEINTERFACE_W {
                dbcc_size: size_of::<DEV_BROADCAST_DEVICEINTERFACE_W>() as u32,
                dbcc_devicetype: DBT_DEVTYP_DEVICEINTERFACE,
                dbcc_classguid: HID_INTERFACE,
                ..DEV_BROADCAST_DEVICEINTERFACE_W::default()
            };
            RegisterDeviceNotificationW(
                window,
                (&raw const interface).cast(),
                DEVICE_NOTIFY_WINDOW_HANDLE,
            );
            RegisterSuspendResumeNotification(window, DEVICE_NOTIFY_WINDOW_HANDLE);
            WTSRegisterSessionNotification(window, NOTIFY_FOR_THIS_SESSION);
            SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                null_mut(),
                Some(foreground_changed),
                0,
                0,
                WINEVENT_OUTOFCONTEXT,
            );
            let mut message = MSG::default();
            while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
                DispatchMessageW(&message);
            }
        }
    });
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let event = match (message, wparam as u32) {
        (WM_DEVICECHANGE, DBT_DEVICEARRIVAL | DBT_DEVICEREMOVECOMPLETE) => Some(Event::HidChanged),
        (WM_DISPLAYCHANGE, _) => Some(Event::DisplayChanged),
        (WM_SETTINGCHANGE, _) => Some(Event::SettingsChanged),
        (WM_ENDSESSION, 1..) => Some(Event::Ending),
        (WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK) => Some(Event::Locked),
        (WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK | WTS_SESSION_LOGON | WTS_CONSOLE_CONNECT) => {
            Some(Event::Unlocked)
        }
        (WM_POWERBROADCAST, PBT_APMSUSPEND) => Some(Event::Suspending),
        (WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC) => Some(Event::Resumed),
        (WM_POWERBROADCAST, PBT_APMPOWERSTATUSCHANGE) => Some(Event::PowerStatus),
        (WM_POWERBROADCAST, PBT_POWERSETTINGCHANGE) => {
            let setting = unsafe { &*(lparam as *const POWERBROADCAST_SETTING) };
            let lid = setting.PowerSetting.data1 == LID_SWITCH.data1;
            let saver = setting.PowerSetting.data1 == ENERGY_SAVER.data1;
            match (lid, setting.Data[0]) {
                (_, state) if saver => Some(Event::EnergySaver(state != 0)),
                (true, 0) => Some(Event::LidClosed),
                (true, 1) => Some(Event::LidOpened),
                (false, 0) => Some(Event::DisplayOff),
                (false, 1) => Some(Event::DisplayOn),
                _ => None,
            }
        }
        _ => None,
    };
    if let Some(event) = event {
        HANDLER.with_borrow(|handler| {
            if let Some(handler) = handler {
                handler(event);
            }
        });
    }
    if message == WM_POWERBROADCAST {
        return 1;
    }
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

unsafe extern "system" fn foreground_changed(
    _: HWINEVENTHOOK,
    _: u32,
    window: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    if ours(window) {
        FOCUS_LOST.store(u64::MAX, Ordering::Release);
    } else if FOCUS_LOST.load(Ordering::Acquire) == u64::MAX {
        FOCUS_LOST.store(unsafe { GetTickCount64() }, Ordering::Release);
    }
    if WATCH_FOREGROUND.load(Ordering::Acquire) {
        let mut process = 0;
        // 与源码一样看现在的前台窗口，通知到的时候可能又换了。
        unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut process) };
        HANDLER.with_borrow(|handler| {
            if let Some(handler) = handler {
                handler(Event::Foreground(process));
            }
        });
    }
}

fn ours(window: HWND) -> bool {
    let mut process = 0;
    unsafe {
        GetWindowThreadProcessId(window, &mut process);
        process == GetCurrentProcessId()
    }
}

/// 本程序的窗口有焦点，或者刚刚才失去。
pub fn focused() -> bool {
    let lost = FOCUS_LOST.load(Ordering::Acquire);
    unsafe { ours(GetForegroundWindow()) || GetTickCount64().saturating_sub(lost) < JUST_LOST }
}
