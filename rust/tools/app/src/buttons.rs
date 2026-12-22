//! 功能键对应的固件动作：硬件 FN-Lock、飞行模式、摄像头、静音指示灯和帐篷模式
//! （`InputDispatcher.cs`），以及经 WMI 收到的按键事件。
//!
//! TUF、Vivobook 和 Zenbook 的大部分功能键不经键盘的 HID 报告，而是固件发出的
//! `AsusAtkWmiEvent`；这里只订阅，不经 WMI 写入。

use crate::app::OPTIMIZATION;
use crate::control::Control;
use crate::keyboard_light::set_feature;
use crate::{journal, keys, services, visual};
use asus_acpi::write::Button;
use asus_acpi::{DeviceId, WindowsWmi};
use asus_planner::input::dispatcher::{CameraAction, fn_lock_value, tent_state, toggle_camera};
use asus_planner::input::hid::INPUT_ID;
use std::sync::Arc;
use std::time::Duration;

const RETRY: Duration = Duration::from_secs(30);

/// `InputDispatcher` 的构造：先初始化固件，再 `SubscribeToEvents`。没有 ASUS 的 WMI 对象时
/// 不再尝试。
pub fn listen(control: Arc<Control>, notify: impl Fn(i32) + Send + 'static) {
    std::thread::spawn(move || {
        if let Err(error) = control.init_firmware() {
            journal::write(&format!("firmware init: {error}"));
        }
        if control.model.no_wmi() {
            return;
        }
        drop(control);
        let mut received = false;
        loop {
            let wmi = match WindowsWmi::connect() {
                Ok(wmi) => wmi,
                Err(error) => return journal::write(&format!("key events: {error}")),
            };
            let result = wmi.subscribe_to_events().and_then(|mut events| {
                loop {
                    let event = events.poll_infinite()?;
                    received = true;
                    if let Some(event) = event.id() {
                        // 其他机型的问题要靠这个编号判断。
                        journal::write(&format!("key event {event}"));
                        notify(event);
                    }
                }
            });
            let result: Result<(), _> = result;
            if let Err(error) = result {
                journal::write(&format!("key events: {error}"));
            }
            // 从未收到过事件就是没有 ASUS 的 WMI 对象。
            if !received {
                return;
            }
            std::thread::sleep(RETRY);
        }
    });
}

impl Control {
    /// `DeviceInit`。
    fn init_firmware(&self) -> Result<(), String> {
        self.gate()?;
        let response = Self::coordinator(self.accepted_authority()?)?
            .init_device()
            .map_err(|error| self.write_error(&error))?;
        journal::write(&format!("firmware init: {response:02X?}"));
        Ok(())
    }

    /// `InitInput`：让键盘开始上报按键。ASUS Optimization 运行时由它处理键盘。
    pub fn init_keys(&self) -> Result<(), String> {
        const MESSAGE: &[u8] = b"\x5AASUS Tech.Inc.";
        self.gate()?;
        if services::process_running(OPTIMIZATION) {
            return Ok(());
        }
        set_feature(INPUT_ID, MESSAGE)
    }

    /// `InputDispatcher.Init`：启动、唤醒、换电源和开关 ASUS 服务之后。
    pub fn init_input(&self) -> Result<(), String> {
        let firmware = self.init_firmware();
        let keys = self.init_keys();
        // `MuteLEDInit`。
        if self.model.is_vivo_zenbook()
            && let Ok(muted) = keys::microphone_muted()
        {
            self.show_microphone(muted)?;
        }
        firmware.and(keys)
    }

    /// `IsHardwareFnLock`：由固件切换 F1 至 F12，不用注册热键。
    pub fn hardware_fn_lock(&self) -> bool {
        *self.fn_lock.get_or_init(|| {
            self.model.is_hardware_fn_lock()
                || self
                    .read_scalar(DeviceId::FN_LOCK)
                    .is_some_and(|value| value >= 0)
        })
    }

    /// `HardwareFnLock`：依次写 ACPI 和键盘，有一种收下就算成功。
    pub fn write_fn_lock(&self, enabled: bool) -> Result<(), String> {
        self.gate()?;
        let (value, message) = fn_lock_value(enabled, self.model.is_inverted_fn_lock());
        let firmware = self.press_button(Button::FnLock(value));
        set_feature(INPUT_ID, &message).or(firmware)
    }

    pub fn airplane(&self) -> Result<(), String> {
        self.gate()?;
        self.press_button(Button::Airplane)
    }

    /// `ToggleCamera`：返回摄像头现在是否关着；不知道时为 None。
    pub fn toggle_camera(&self, saved: Option<i32>) -> Result<(Option<bool>, Option<i32>), String> {
        self.gate()?;
        let shutter = self.read_scalar(DeviceId::CAMERA_SHUTTER).unwrap_or(-1);
        let off = shutter & 1 == 0;
        match toggle_camera(shutter, saved) {
            CameraAction::Acpi(value) => {
                self.press_button(Button::Camera(value))?;
                // 0x100000 的机型由固件自己切换，状态的含义相反。
                Ok((Some(off == (shutter & !1 == 0)), None))
            }
            CameraAction::StatusOnly => Ok((Some(off), None)),
            CameraAction::VendorCameraStatus(status) => {
                set_vendor_camera(status)?;
                let off = match status {
                    0 | 1 => Some(status == 1),
                    _ => match self.read_scalar(DeviceId::CAMERA_LED) {
                        Some(led @ (0 | 1)) => Some(led == 1),
                        _ => None,
                    },
                };
                Ok((off, Some(status)))
            }
        }
    }

    /// `MicMuteLED`：麦克风静音键上的灯。
    pub fn show_microphone(&self, muted: bool) -> Result<(), String> {
        let (vivo, duo) = (self.model.is_vivo_zenbook(), self.model.is_duo());
        if !vivo && !duo {
            return Ok(());
        }
        self.gate()?;
        if vivo && self.has(DeviceId::MIC_MUTE_LED) {
            self.press_button(Button::MicMuteLed(muted))?;
        }
        if duo {
            set_feature(INPUT_ID, &[INPUT_ID, 0xd0, 0x7c, u8::from(muted)])?;
        }
        Ok(())
    }

    pub fn show_sound(&self, muted: bool) -> Result<(), String> {
        self.gate()?;
        self.press_button(Button::SoundMuteLed(muted))
    }

    pub fn has_sound_light(&self) -> bool {
        self.model.is_vivo_zenbook() && self.has(DeviceId::SOUND_MUTE_LED)
    }

    /// `GetTentState`：没有这项功能时为 None。
    pub fn tent(&self) -> Option<bool> {
        let tent = self
            .read_scalar(DeviceId::TENT_STATE)
            .filter(|value| *value >= 0)?;
        let tablet = self.read_scalar(DeviceId::TABLET_STATE).unwrap_or(-1);
        Some(tent_state(tent, tablet) > 0)
    }

    fn has(&self, device: DeviceId) -> bool {
        self.read_scalar(device).is_some_and(|value| value >= 0)
    }

    /// ROG Ally 的 AutoTDP。
    pub fn write_auto_tdp(&self, watts: i32) -> Result<(), String> {
        self.gate()?;
        Self::coordinator(self.accepted_authority()?)?
            .write_auto_tdp(watts)
            .map_err(|error| self.write_error(&error))
    }

    pub(crate) fn press_button(&self, button: Button) -> Result<(), String> {
        Self::coordinator(self.accepted_authority()?)?
            .press_button(button)
            .map_err(|error| self.write_error(&error))
    }
}

/// `SetCamera`：这些机型由 ASUS 自己的程序开关摄像头。
pub fn set_vendor_camera(status: i32) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let folder = visual::asus_folder().ok_or("AsusHotkey.exe not found")?;
    std::process::Command::new(folder.join("AsusHotkey.exe"))
        .args(["-MFCameraCommand", &status.to_string(), "1", "0"])
        .current_dir(&folder)
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map(drop)
        .map_err(|error| format!("AsusHotkey.exe: {error}"))
}

/// `MuteLEDInit`：指示灯跟随 Windows 的静音状态。
pub fn start_mute_lights(control: Arc<Control>) {
    if !control.model.is_vivo_zenbook() || services::process_running(OPTIMIZATION) {
        return;
    }
    std::thread::spawn(move || {
        let log = |what: &str, result: Result<(), String>| {
            if let Err(error) = result {
                journal::write(&format!("{what}: {error}"));
            }
        };
        if control.has_sound_light() {
            keys::watch_mute(move |muted| log("mute light", control.show_sound(muted)));
        }
    });
}
