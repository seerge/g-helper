//! M 键、ROG 键和 Fn 组合键（`KeyboardListener`、`InputDispatcher.KeyProcess`）。
//!
//! 读取键盘 0x5A 集合的输入报告。G-Helper 运行时由它处理按键，本应用忽略。

use asus_model::ModelIdentity;
use asus_planner::input::hid::{INPUT_ID, keyboard_event};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Media::Audio::{
    AUDIO_VOLUME_NOTIFICATION_DATA, EDataFlow, ERole, IMMDeviceEnumerator, MMDeviceEnumerator,
    eCapture, eCommunications, eConsole, eMultimedia, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::Shutdown::LockWorkStation;
use windows_sys::Win32::System::SystemInformation::GetTickCount;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetLastInputInfo, LASTINPUTINFO, VK_CONTROL, VK_MENU, VK_SHIFT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, SC_MONITORPOWER, WM_SYSCOMMAND};

const READ_TIMEOUT_MS: u32 = 60_000;
const RETRY: Duration = Duration::from_secs(5);

/// 可以改绑的按键。
/// 最后两个只有 ROG Ally 有。
pub const SLOTS: [&str; 9] = ["m1", "m2", "m3", "m4", "fnf4", "fnc", "fnv", "cc", "paddle"];
/// 各按键的默认动作，次序与 `SLOTS` 相同。
const DEFAULTS: [&str; 9] = [
    "volume_down",
    "volume_up",
    "micmute",
    "ghelper",
    "aura",
    "fnlock",
    "visual",
    "none",
    "none",
];
/// 可选动作，次序与界面上的列表相同。
/// 最后两个只有 ROG Ally 有。
pub const ACTIONS: [&str; 22] = [
    "volume_down",
    "volume_up",
    "backlight_down",
    "backlight_up",
    "mute",
    "screenshot",
    "play",
    "aura",
    "performance",
    "screen",
    "lock",
    "fnlock",
    "brightness_down",
    "brightness_up",
    "visual",
    "touchpad",
    "micmute",
    "ghelper",
    "custom",
    "overlay",
    "controller",
    "none",
];

/// 按键当前动作在 `ACTIONS` 中的序号。
pub fn action_index(slot: usize, saved: Option<&str>) -> usize {
    let action = saved.unwrap_or(DEFAULTS[slot]);
    ACTIONS
        .iter()
        .position(|item| *item == action)
        .unwrap_or_default()
}

/// 要保存的动作；选回默认动作时不保存。
pub fn chosen(slot: usize, index: usize) -> Option<&'static str> {
    ACTIONS
        .get(index)
        .copied()
        .filter(|action| *action != DEFAULTS[slot])
}

/// 持续读取按键事件；键盘断开后重新打开。每次打开后先调用 `opened`。
pub fn listen(
    model: ModelIdentity,
    opened: impl Fn() + Send + 'static,
    notify: impl Fn(u8) + Send + 'static,
) {
    std::thread::spawn(move || {
        loop {
            if let Some(device) = crate::keyboard_light::open_keys(&model, READ_TIMEOUT_MS) {
                opened();
                let mut buffer = [0; 64];
                while let Ok(length) = device.read_report(&mut buffer, INPUT_ID) {
                    if let Some(event) = keyboard_event(&buffer[..length], model.is_ally()) {
                        notify(event);
                    }
                }
            }
            std::thread::sleep(RETRY);
        }
    });
}

/// 源码的 MUX 恢复组合键：Ctrl、Shift 和 Alt 同时按着。
pub fn recovery_held() -> bool {
    [VK_CONTROL, VK_SHIFT, VK_MENU]
        .into_iter()
        .all(|key| unsafe { GetAsyncKeyState(i32::from(key)) } < 0)
}

/// 只按着 Shift。
pub fn shift_only() -> bool {
    let down = |key: u16| unsafe { GetAsyncKeyState(i32::from(key)) } < 0;
    down(VK_SHIFT) && !down(VK_CONTROL) && !down(VK_MENU)
}

pub fn lock_screen() {
    unsafe { LockWorkStation() };
}

pub fn screen_off() {
    const HWND_BROADCAST: HWND = 0xffff as HWND;
    unsafe { PostMessageW(HWND_BROADCAST, WM_SYSCOMMAND, SC_MONITORPOWER as usize, 2) };
}

/// Windows 记录的触控板状态。
pub fn touchpad_enabled() -> bool {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    let key = crate::snapshot::wide(
        r"Software\Microsoft\Windows\CurrentVersion\PrecisionTouchPad\Status",
    );
    let name = crate::snapshot::wide("Enabled");
    let (mut value, mut size) = (0u32, 4u32);
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut value).cast(),
            &mut size,
        ) == 0
            && value == 1
    }
}

/// 距离上次键盘或鼠标操作的秒数。
pub fn idle_seconds() -> f64 {
    let mut info = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    unsafe {
        if GetLastInputInfo(&mut info) == 0 {
            return 0.0;
        }
        f64::from(GetTickCount().wrapping_sub(info.dwTime)) / 1000.0
    }
}

/// `Audio.ToggleMicMute`：三种角色的默认麦克风一起切换，返回切换后是否静音。
pub fn toggle_microphone() -> Result<bool, String> {
    unsafe {
        let com = CoInitializeEx(None, COINIT_MULTITHREADED);
        let result = (|| {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let volume = |role| -> windows::core::Result<IAudioEndpointVolume> {
                devices
                    .GetDefaultAudioEndpoint(eCapture, role)?
                    .Activate(CLSCTX_ALL, None)
            };
            let first = volume(eCommunications)?;
            let muted = !first.GetMute()?.as_bool();
            first.SetMute(muted, std::ptr::null())?;
            for role in [eConsole, eMultimedia] {
                volume(role)?.SetMute(muted, std::ptr::null())?;
            }
            first.GetMute().map(|now| now.as_bool())
        })();
        if com.is_ok() {
            CoUninitialize();
        }
        result.map_err(|error: windows::core::Error| error.to_string())
    }
}

/// `Audio.IsMicMuted`。
pub fn microphone_muted() -> Result<bool, String> {
    unsafe {
        let com = CoInitializeEx(None, COINIT_MULTITHREADED);
        let result = endpoint(eCapture, eCommunications)
            .and_then(|volume| volume.GetMute())
            .map(|muted| muted.as_bool());
        if com.is_ok() {
            CoUninitialize();
        }
        result.map_err(|error| error.to_string())
    }
}

unsafe fn endpoint(flow: EDataFlow, role: ERole) -> windows::core::Result<IAudioEndpointVolume> {
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        devices
            .GetDefaultAudioEndpoint(flow, role)?
            .Activate(CLSCTX_ALL, None)
    }
}

#[windows::core::implement(IAudioEndpointVolumeCallback)]
struct MuteWatcher {
    last: AtomicBool,
    changed: Box<dyn Fn(bool) + Send + Sync>,
}

impl IAudioEndpointVolumeCallback_Impl for MuteWatcher_Impl {
    fn OnNotify(&self, data: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> windows::core::Result<()> {
        if let Some(data) = unsafe { data.as_ref() } {
            let muted = data.bMuted.as_bool();
            if self.last.swap(muted, Ordering::AcqRel) != muted {
                (self.changed)(muted);
            }
        }
        Ok(())
    }
}

/// `Audio.SubscribeMute`：先报告一次喇叭是否静音，之后每次改变再报告。不返回。
pub fn watch_mute(changed: impl Fn(bool) + Send + Sync + 'static) {
    let subscribed = unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        endpoint(eRender, eMultimedia).and_then(|volume| {
            let muted = volume.GetMute()?.as_bool();
            changed(muted);
            let watcher: IAudioEndpointVolumeCallback = MuteWatcher {
                last: AtomicBool::new(muted),
                changed: Box::new(changed),
            }
            .into();
            volume.RegisterControlChangeNotify(&watcher)?;
            Ok((volume, watcher))
        })
    };
    match subscribed {
        // 两个对象都要留着，通知才会继续来。
        Ok(_kept) => loop {
            std::thread::park();
        },
        Err(error) => crate::journal::write(&format!("mute light: {error}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_shown_but_not_saved() {
        for (slot, name) in SLOTS.iter().enumerate() {
            let default = action_index(slot, None);
            assert_eq!(ACTIONS[default], DEFAULTS[slot], "{name}");
            assert_eq!(chosen(slot, default), None);
        }
        assert_eq!(chosen(3, 8), Some("performance"));
        assert_eq!(action_index(3, Some("performance")), 8);
        assert_eq!(chosen(3, 99), None);
    }
}
