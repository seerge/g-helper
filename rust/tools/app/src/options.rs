//! 没有单独界面字段的设置（键名与 G-Helper 的 config.json 相同），以及第二屏、触控屏、
//! 平板模式、OLED 调光和 M 键改写（`InputDispatcher.cs`、`MKeyControl.cs`）。

use crate::control::{Control, ghelper_int, ghelper_text};
use crate::hotkeys;
use crate::keyboard_light::{MKeyDevice, set_feature};
use crate::prefs::Memory;
use crate::registry::{self, HKEY_LOCAL_MACHINE};
use crate::windows_settings::on_ac_power;
use crate::{journal, keys, services};
use asus_acpi::write::Button;
use asus_acpi::{AcpiWriteRequest, DeviceId};
use asus_planner::display::PowerLine;
use asus_planner::display::brightness::{OledBrightness, is_oled};
use asus_planner::input::dispatcher::{
    ScreenpadPlan, ScreenpadStep, screenpad_action, set_screenpad,
};
use asus_planner::input::hid::INPUT_ID;
use asus_planner::input::mkey::{self, Binding, Slot};
use asus_planner::orchestration::system_helpers::{
    OLED_CARE_KEY, OLED_PIXEL_REFRESH_VALUE, TOUCHSCREEN_STATUS_COMMAND, oled_from_registry,
    touchscreen_status, touchscreen_toggle_command,
};
use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

/// 改写到键盘里的 M 键。
#[derive(Default)]
pub struct MKeys {
    /// None 为还没探测，空的为不支持。
    defaults: Option<Vec<u8>>,
    bound: Vec<(Slot, Binding)>,
    /// 用户选过的按键动作。
    actions: BTreeMap<String, String>,
}

pub fn power_line() -> PowerLine {
    match on_ac_power() {
        Some(true) => PowerLine::Online,
        Some(false) => PowerLine::Offline,
        None => PowerLine::Unknown,
    }
}

fn slot_name(slot: Slot) -> &'static str {
    match slot {
        Slot::M1 => "m1",
        Slot::M2 => "m2",
        Slot::M3 => "m3",
        Slot::M4 => "m4",
        Slot::M5 => "m5",
    }
}

impl Control {
    fn remembered<T>(&self, read: impl FnOnce(&Memory) -> Option<T>) -> Option<T> {
        read(&self.memory.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// `AppConfig.Get`：先看本程序记住的，再看 G-Helper 的配置。
    pub fn option(&self, key: &str) -> Option<i32> {
        self.remembered(|memory| memory.options.get(key).copied())
            .or_else(|| ghelper_int(key))
    }

    /// `AppConfig.Is`。
    pub fn is(&self, key: &str) -> bool {
        self.option(key) == Some(1)
    }

    /// `AppConfig.GetString`。
    pub fn text(&self, key: &str) -> Option<String> {
        self.remembered(|memory| memory.texts.get(key).cloned())
            .or_else(|| ghelper_text(key))
    }

    pub fn set_option(&self, key: &str, value: i32) {
        self.remember(|memory| memory.options.insert(key.to_owned(), value));
    }

    pub fn set_text(&self, key: &str, value: &str) {
        self.remember(|memory| memory.texts.insert(key.to_owned(), value.to_owned()));
    }

    /// 单一数值的 ACPI 设置。
    pub fn write_setting(&self, device: DeviceId, value: i32) -> Result<(), String> {
        self.gate()?;
        self.press_button(Button::Setting(device, value))
    }

    /// 计划层给出的单值写入，仍经过写入层的端点和取值检查。
    pub fn write_request(&self, request: &AcpiWriteRequest) -> Result<(), String> {
        let word = |at: usize| request.args.get(at..at + 4)?.try_into().ok();
        let (Some(device), Some(value)) = (word(0), word(4)) else {
            return Err(String::from("malformed ACPI request"));
        };
        let device = DeviceId::new(u32::from_le_bytes(device));
        self.write_setting(device, i32::from_le_bytes(value))
    }

    /// `IsOLED`。
    pub fn is_oled(&self) -> bool {
        static OLED: OnceLock<bool> = OnceLock::new();
        *OLED.get_or_init(|| {
            let registry = oled_from_registry(
                registry::exists(HKEY_LOCAL_MACHINE, OLED_CARE_KEY),
                registry::dword(HKEY_LOCAL_MACHINE, OLED_CARE_KEY, OLED_PIXEL_REFRESH_VALUE)
                    .map(|value| value as i32),
            );
            is_oled(&self.model, registry)
        })
    }

    pub fn dimming(&self) -> OledBrightness {
        OledBrightness {
            oled: self.is_oled(),
            save_dimming: self.is("save_dimming"),
            power: power_line(),
            brightness: self.option("brightness"),
            brightness_battery: self.option("brightness_battery"),
        }
    }

    fn screenpad(&self, plan: &ScreenpadPlan) -> Result<(), String> {
        for step in plan.steps {
            match step {
                ScreenpadStep::Toggle(on) => {
                    self.write_setting(DeviceId::SCREENPAD_TOGGLE, i32::from(on))?;
                }
                ScreenpadStep::Brightness(value) => {
                    self.write_setting(DeviceId::SCREENPAD_BRIGHTNESS, i32::from(value))?;
                }
            }
        }
        Ok(())
    }

    /// `ApplyScreenpadAction`，立刻执行。负数为关闭。
    pub fn write_screenpad(&self, percent: i32) -> Result<(), String> {
        self.screenpad(&screenpad_action(percent, true, None))
    }

    /// `SetScreenpad`：记下新的亮度，返回它和要等的毫秒数。
    pub fn step_screenpad(&self, delta: i32) -> (i32, Option<u32>) {
        let delay = self.option("screenpad_delay");
        let plan = set_screenpad(self.option("screenpad"), delta, delay);
        self.set_option("screenpad", plan.percent);
        (plan.percent, plan.delay_ms)
    }

    /// `ToggleScreenpad`：返回现在是否开着，以及要写的亮度。
    pub fn flip_screenpad(&self) -> (bool, i32) {
        let on = !self.is("screenpad_toggle");
        self.set_option("screenpad_toggle", i32::from(on));
        let percent = if on {
            self.option("screenpad").unwrap_or(100)
        } else {
            -10
        };
        (on, percent)
    }

    /// `InitScreenpad`。
    pub fn init_screenpad(&self) -> Result<(), String> {
        match self.option("screenpad") {
            Some(percent) if self.model.is_duo() && percent != -1 => self.write_screenpad(percent),
            _ => Ok(()),
        }
    }

    /// `ToggleTouchscreen` 之前的查询：要改成的状态；查不到时为 None。
    pub fn next_touchscreen(&self) -> Option<bool> {
        let output = services::powershell_output(TOUCHSCREEN_STATUS_COMMAND).ok();
        touchscreen_status(output.as_deref()).map(|on| !on)
    }

    pub fn write_touchscreen(&self, on: bool) -> Result<(), String> {
        services::powershell(&touchscreen_toggle_command(on))
    }

    /// `ToggleTouchpad`：ROG 由键盘切换，其他机型用 Windows 的快捷键。
    pub fn switch_touchpad(&self) {
        if self.model.contains_model("ROG") {
            if let Some(Err(error)) = set_feature(INPUT_ID, &[INPUT_ID, 0xf4, 0x6b]) {
                journal::write(&format!("touchpad: {error}"));
            }
        } else {
            hotkeys::toggle_touchpad();
        }
    }

    /// `TabletMode`：翻成平板时关触控板，翻回来打开。
    pub fn tablet_mode(&self) -> Result<(), String> {
        const KEY: &str = r"System\CurrentControlSet\Control\PriorityControl";
        if !self.model.has_tablet_mode() || self.is("disable_tablet") {
            return Ok(());
        }
        self.gate()?;
        let touchpad = keys::touchpad_enabled();
        let tablet = self
            .read_scalar(DeviceId::TABLET_STATE)
            .is_some_and(|state| state > 0);
        if let Some(slate) = self
            .read_scalar(DeviceId::SLATE_MODE)
            .filter(|slate| *slate >= 0)
            && let Err(error) = registry::set_dword(
                HKEY_LOCAL_MACHINE,
                KEY,
                "ConvertibleSlateMode",
                slate as u32,
            )
        {
            journal::write(&format!("tablet mode: {error}"));
        }
        if tablet == touchpad {
            self.switch_touchpad();
        }
        Ok(())
    }

    fn mkeys(&self) -> MutexGuard<'_, MKeys> {
        self.mkeys.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// 界面上改了按键动作。
    pub fn set_key_actions(&self, actions: &BTreeMap<String, String>) {
        self.mkeys().actions.clone_from(actions);
    }

    /// 这个 M 键现在由键盘自己处理（`IsFirmware`），不用登记热键。
    pub fn firmware_key(&self, name: &str) -> bool {
        self.key_binding(name) != Binding::None
    }

    pub fn key_binding(&self, name: &str) -> Binding {
        let keys = self.mkeys();
        let bound = keys.bound.iter().find(|(slot, _)| slot_name(*slot) == name);
        bound.map_or(Binding::None, |(_, binding)| *binding)
    }

    fn skips_mkeys(&self) -> bool {
        let model = &self.model;
        mkey::skip(
            model.is_z13(),
            model.is_ally(),
            model.is_vivo_zen_pro(),
            model.no_m_keys(),
            model.is_arcnm(),
        )
    }

    /// `MKeyControl.ApplyAll`：把选好的动作写进键盘；`reset` 时写回出厂动作。
    pub fn apply_mkeys(&self, reset: bool) -> Result<(), String> {
        if self.skips_mkeys() {
            return Ok(());
        }
        self.gate()?;
        // 写键盘时不占着 `mkeys`：界面线程处理按键时也要读它。
        static WRITING: Mutex<()> = Mutex::new(());
        let _writing = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        let known = self.mkeys().defaults.clone();
        if known.as_ref().is_some_and(Vec::is_empty) {
            return Ok(());
        }
        let device = MKeyDevice::open()?;
        let defaults = known.unwrap_or_else(|| {
            let defaults = device.defaults();
            journal::write(&format!("M key remap: {defaults:02X?}"));
            self.mkeys().defaults = Some(defaults.clone());
            defaults
        });
        if reset {
            for report in mkey::reset(&defaults) {
                device.send(&report)?;
            }
            self.mkeys().bound.clear();
            return Ok(());
        }
        let actions = self.mkeys().actions.clone();
        let action = |name: &str| {
            let action = actions.get(name).cloned();
            action.or_else(|| ghelper_text(name))
        };
        let (m3, m4) = (action("m3"), action("m4"));
        let bound = mkey::slots(defaults.len() as u8)
            .into_iter()
            .map(|(slot, _)| {
                let chosen = action(slot_name(slot));
                let attempts = mkey::apply(
                    slot,
                    chosen.as_deref(),
                    &defaults,
                    m3.as_deref(),
                    m4.as_deref(),
                );
                let sent = attempts
                    .iter()
                    .find(|attempt| device.send(&attempt.report).is_ok());
                (slot, sent.map_or(Binding::None, |sent| sent.on_success))
            })
            .collect();
        self.mkeys().bound = bound;
        Ok(())
    }
}
