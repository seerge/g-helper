//! M 键、ROG 键和 Fn 组合键（`KeyboardListener`、`InputDispatcher.KeyProcess`）。
//!
//! 读取键盘 0x5A 集合的输入报告。G-Helper 运行时由它处理按键，本应用忽略。

use crate::registry;
use asus_model::ModelIdentity;
use asus_planner::input::hid::{INPUT_ID, LISTEN_ERROR_DELAY_MS, keyboard_event, listen_delay_ms};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, PoisonError};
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

/// 可以改绑的按键和默认动作。`cc`、`paddle` 只有 ROG Ally 有，`m5` 只有 Strix 有，
/// `fne` 是 TUF 的 Fn + 数字键盘。
pub const SLOTS: [&str; 11] = [
    "m1", "m2", "m3", "m4", "fnf4", "fnc", "fnv", "cc", "paddle", "m5", "fne",
];
const DEFAULTS: [&str; 11] = [
    "volume_down",
    "volume_up",
    "micmute",
    "ghelper",
    "aura",
    "fnlock",
    "visual",
    "none",
    "none",
    "performance",
    "calculator",
];
/// 各机型都有的动作，次序与界面上的列表相同。
const ACTIONS: [&str; 22] = [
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
    "miniled",
    "touchscreen",
];

/// 动作列表末尾因机型而异的部分，编号与界面上的 `Words.key-actions` 相同。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Extras {
    None = 0,
    Ally = 1,
    Duo = 2,
    Numpad = 3,
}

impl Extras {
    pub fn of(model: &ModelIdentity) -> Self {
        if model.is_ally() {
            Self::Ally
        } else if model.is_duo() {
            Self::Duo
        } else if model.is_fn_numpad() {
            Self::Numpad
        } else {
            Self::None
        }
    }

    fn actions(self) -> impl Iterator<Item = &'static str> {
        let own: &[&str] = match self {
            Self::None => &[],
            Self::Ally => &["controller", "none"],
            Self::Duo => &["screenpad_down", "screenpad_up"],
            Self::Numpad => &["calculator"],
        };
        ACTIONS.iter().chain(own).copied()
    }

    /// 按键当前动作在列表中的序号。
    pub fn index(self, slot: usize, saved: Option<&str>) -> usize {
        let find = |action: &str| self.actions().position(|item| item == action);
        saved
            .and_then(find)
            .or_else(|| find(DEFAULTS[slot]))
            .unwrap_or_default()
    }

    /// 要保存的动作；选回默认动作时不保存。
    pub fn chosen(self, slot: usize, index: usize) -> Option<&'static str> {
        self.actions()
            .nth(index)
            .filter(|action| *action != DEFAULTS[slot])
    }
}

/// `Extra` 窗口按机型显示的按键。
pub fn rows(model: &ModelIdentity) -> Vec<(&'static str, &'static str)> {
    if model.is_ally() {
        return vec![
            ("cc", "Cmd Center"),
            ("m4", "ROG"),
            ("paddle", "Back Paddles"),
        ];
    }
    let vivo = model.is_vivo_zen_pro();
    let mut rows = Vec::new();
    if !model.is_arcnm() && !vivo {
        let keys = if model.no_m_keys() {
            ["FN+F2", "FN+F3"]
        } else {
            ["M1", "M2"]
        };
        rows.extend([("m1", keys[0]), ("m2", keys[1])]);
    }
    if !vivo {
        let label = if model.no_m_keys() {
            "FN+F4"
        } else if model.is_arcnm() {
            "FN+F6"
        } else {
            "M3"
        };
        rows.push(("m3", label));
    }
    if model.is_strix() {
        rows.push(("m5", "M4"));
    }
    if vivo {
        rows.push(("m4", "FN+F12"));
    } else if !model.is_arcnm() && (!model.no_m_keys() || model.is_m4_button()) {
        rows.push(("m4", if model.is_strix() { "M5/ROG" } else { "M4/ROG" }));
    }
    if !model.is_arcnm() && !model.no_m_keys() && !vivo && !model.media_keys() {
        rows.push(("fnf4", "FN+F4"));
    }
    if !model.is_proart() {
        rows.push(("fnc", "FN+C"));
    }
    if !model.is_no_fnv() {
        rows.push(("fnv", if model.is_proart() { "FN+C" } else { "FN+V" }));
    }
    if model.is_fn_numpad() {
        rows.push(("fne", "FN+NmEnt"));
    }
    rows
}

/// 每加一，监听就重新找一次键盘。
static REOPENED: AtomicU32 = AtomicU32::new(0);

/// 可拆的键盘拆下时，监听打开的可能是主机上的另一个设备；它不会断开，要主动换。
pub fn reopen() {
    REOPENED.fetch_add(1, Ordering::Release);
}

/// 持续读取按键事件；键盘断开后重新打开。每次打开后先调用 `opened`。
pub fn listen(
    model: ModelIdentity,
    opened: impl Fn() + Send + 'static,
    notify: impl Fn(u8) + Send + 'static,
) {
    // 每等这么久才看一次 `REOPENED`；其他机型不会换键盘，不必常醒。
    let wait_ms = if model.is_detachable_keyboard() {
        1_000
    } else {
        60_000
    };
    std::thread::spawn(move || {
        let mut failed = 0;
        loop {
            let current = REOPENED.load(Ordering::Acquire);
            if let Some(device) = crate::keyboard_light::open_keys(&model, wait_ms) {
                failed = 0;
                opened();
                let mut buffer = [0; 64];
                while REOPENED.load(Ordering::Acquire) == current {
                    let Ok(length) = device.read_report(&mut buffer, INPUT_ID) else {
                        std::thread::sleep(Duration::from_millis(LISTEN_ERROR_DELAY_MS.into()));
                        break;
                    };
                    if let Some(event) = keyboard_event(&buffer[..length], model.is_ally()) {
                        notify(event);
                    }
                }
                continue;
            }
            std::thread::sleep(Duration::from_millis(listen_delay_ms(failed).into()));
            failed += 1;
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

/// 只按着 Ctrl。
pub fn control_only() -> bool {
    let down = |key: u16| unsafe { GetAsyncKeyState(i32::from(key)) } < 0;
    down(VK_CONTROL) && !down(VK_SHIFT) && !down(VK_MENU)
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
    let key = r"Software\Microsoft\Windows\CurrentVersion\PrecisionTouchPad\Status";
    registry::dword(registry::HKEY_CURRENT_USER, key, "Enabled") == Some(1)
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

/// `Audio.IsMuted`。
pub fn speaker_muted() -> Result<bool, String> {
    unsafe {
        let com = CoInitializeEx(None, COINIT_MULTITHREADED);
        let result = endpoint(eRender, eMultimedia)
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

/// `Audio.SubscribeMute`：先报告一次喇叭是否静音，之后每次改变再报告。
/// 再次调用时改为订阅现在的默认喇叭，先前的订阅随之结束。
pub fn watch_mute(changed: impl Fn(bool) + Send + Sync + 'static) {
    static CURRENT: Mutex<Option<Sender<()>>> = Mutex::new(None);
    let (sender, replaced) = channel();
    *CURRENT.lock().unwrap_or_else(PoisonError::into_inner) = Some(sender);
    std::thread::spawn(move || {
        let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let subscribed = unsafe {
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
            Ok((volume, watcher)) => {
                let _ = replaced.recv();
                let _ = unsafe { volume.UnregisterControlChangeNotify(&watcher) };
            }
            Err(error) => crate::journal::write(&format!("mute light: {error}")),
        }
        // 每次唤醒都会换一个线程，用完要还给 COM。
        if com.is_ok() {
            unsafe { CoUninitialize() };
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(name: &str) -> ModelIdentity {
        ModelIdentity::new(name, "")
    }

    #[test]
    fn defaults_are_shown_but_not_saved() {
        for (name, kind) in [
            ("GA401QM", Extras::None),
            ("G614JV", Extras::None),
            ("ASUS TUF Gaming F15 FX507ZV", Extras::Numpad),
            ("RC71L", Extras::Ally),
        ] {
            let model = model(name);
            assert_eq!(Extras::of(&model), kind, "{name}");
            for (key, _) in rows(&model) {
                let slot = SLOTS.iter().position(|slot| *slot == key).unwrap();
                let default = kind.index(slot, None);
                assert_eq!(
                    kind.actions().nth(default),
                    Some(DEFAULTS[slot]),
                    "{name} {key}"
                );
                assert_eq!(kind.chosen(slot, default), None);
            }
        }
        let kind = Extras::None;
        assert_eq!(kind.chosen(3, 8), Some("performance"));
        assert_eq!(kind.index(3, Some("performance")), 8);
        assert_eq!(kind.chosen(3, 99), None);
        // 界面用这个序号判断是否显示命令栏。
        assert_eq!(kind.chosen(0, 18), Some("custom"));
    }

    #[test]
    fn rows_depend_on_the_model() {
        let labels = |name: &str| -> Vec<&str> {
            rows(&model(name))
                .into_iter()
                .map(|(_, label)| label)
                .collect()
        };
        assert_eq!(
            labels("GA401QM"),
            ["M1", "M2", "M3", "M4/ROG", "FN+F4", "FN+C", "FN+V"]
        );
        assert_eq!(labels("RC71L"), ["Cmd Center", "ROG", "Back Paddles"]);
        assert!(!labels("FX507ZV").contains(&"FN+V"));
        assert!(labels("ProArt P16").contains(&"FN+F12"));
        assert!(!labels("ProArt P16").contains(&"M1"));
    }
}
