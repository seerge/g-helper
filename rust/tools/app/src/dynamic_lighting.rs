//! Windows 动态光效（`DynamicLightingHelper.cs`）：部分机型的灯只能经它控制，
//! 其他机型上它会抢走键盘灯。
#![allow(unsafe_op_in_unsafe_fn)]

use crate::control::Control;
use crate::keyboard_light::Look;
use crate::registry::{self, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
use asus_planner::input::aura::{DynamicEffect, dynamic_effect};
use asus_planner::orchestration::system_helpers::{
    DYNAMIC_LIGHTING_DEVICES_KEY as DEVICES, DYNAMIC_LIGHTING_SETTINGS_URI,
    DYNAMIC_LIGHTING_VALUE as ENABLED, DynamicLightingEffect, DynamicLightingInitStep,
    dynamic_lighting_effect_values, dynamic_lighting_enabled, dynamic_lighting_init,
    dynamic_lighting_status_devices,
};
use std::ptr::null_mut;
use std::sync::OnceLock;
use std::time::Duration;
use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::Security::{
    GetTokenInformation, IsWellKnownSid, TOKEN_QUERY, TOKEN_USER, TokenUser, WinLocalSystemSid,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

const LIGHTING: &str = r"Software\Microsoft\Lighting";

pub fn windows_build() -> u32 {
    static BUILD: OnceLock<u32> = OnceLock::new();
    *BUILD.get_or_init(|| {
        let key = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
        registry::text(HKEY_LOCAL_MACHINE, key, "CurrentBuildNumber")
            .and_then(|build| build.trim().parse().ok())
            .unwrap_or(0)
    })
}

/// `IsRunningAsSystem`。
fn running_as_system() -> bool {
    static SYSTEM: OnceLock<bool> = OnceLock::new();
    *SYSTEM.get_or_init(|| unsafe {
        let mut token = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        // TOKEN_USER 后面跟着 SID；用 u64 保证对齐。
        let mut buffer = [0u64; 32];
        let mut size = size_of_val(&buffer) as u32;
        let read = GetTokenInformation(
            token,
            TokenUser,
            buffer.as_mut_ptr().cast(),
            size,
            &mut size,
        );
        CloseHandle(token);
        let user = &*buffer.as_ptr().cast::<TOKEN_USER>();
        read != 0 && IsWellKnownSid(user.User.Sid, WinLocalSystemSid) != 0
    })
}

/// `IsEnabled`。
fn enabled() -> bool {
    let value = registry::dword(HKEY_CURRENT_USER, LIGHTING, ENABLED);
    dynamic_lighting_enabled(
        windows_build(),
        running_as_system(),
        value.map(|value| value as i32),
    )
}

fn device_key(device: &str) -> String {
    format!(r"{DEVICES}\{device}")
}

/// `SetRegStatus`。
fn set_status(status: u32) -> Result<(), String> {
    registry::set_dword(HKEY_CURRENT_USER, LIGHTING, ENABLED, status)?;
    let devices = registry::subkeys(HKEY_CURRENT_USER, DEVICES);
    let known = |device: &String| {
        registry::dword(HKEY_CURRENT_USER, &device_key(device), ENABLED).is_some()
    };
    let devices: Vec<_> = devices
        .iter()
        .map(|device| (device.as_str(), known(device)))
        .collect();
    for device in dynamic_lighting_status_devices(&devices) {
        registry::set_dword(HKEY_CURRENT_USER, &device_key(device), ENABLED, status)?;
    }
    Ok(())
}

/// `SetEffect`：全局键和每个设备都写。
fn set_effect(values: &[(&str, u32)]) -> Result<(), String> {
    let devices = registry::subkeys(HKEY_CURRENT_USER, DEVICES);
    for (name, value) in values {
        registry::set_dword(HKEY_CURRENT_USER, LIGHTING, name, *value)?;
        for device in &devices {
            registry::set_dword(HKEY_CURRENT_USER, &device_key(device), name, *value)?;
        }
    }
    Ok(())
}

/// `ApplyAura` 中 `IsDynamicLightingOnly` 的部分。
pub fn apply(look: Look) -> Result<(), String> {
    let (effect, used, speed) = dynamic_effect(look.mode, look.speed);
    let effect = match effect {
        DynamicEffect::Solid => DynamicLightingEffect::Solid,
        DynamicEffect::Wave => DynamicLightingEffect::Wave,
        DynamicEffect::Rainbow => DynamicLightingEffect::Rainbow,
        DynamicEffect::Breathing => DynamicLightingEffect::Breathing,
    };
    let color = |slot: usize| {
        used[slot].then(|| {
            let [_, r, g, b] = look.colors[slot].to_be_bytes();
            (0xff, r, g, b)
        })
    };
    set_effect(&dynamic_lighting_effect_values(
        effect,
        color(0),
        color(1),
        None,
        speed,
    ))
}

/// `OpenSettings`。
pub fn open_settings() {
    crate::app::open_path(DYNAMIC_LIGHTING_SETTINGS_URI);
}

impl Control {
    /// `DynamicLightingHelper.Init`。中途失败也要走完，免得停在打开的状态。
    pub fn init_dynamic_lighting(&self) -> Result<(), String> {
        let needed = self.model.is_dynamic_lighting_init() || self.is("lighting_init");
        if !needed {
            return Ok(());
        }
        let mut result = Ok(());
        for step in dynamic_lighting_init(needed, windows_build(), enabled()) {
            match step {
                DynamicLightingInitStep::SetStatus(status) => {
                    result = result.and(set_status(status));
                }
                DynamicLightingInitStep::SleepMs(wait) => {
                    std::thread::sleep(Duration::from_millis(wait.into()));
                }
            }
        }
        result
    }

    /// 要不要提示停用 Windows 动态光效。
    pub fn dynamic_lighting_conflict(&self) -> bool {
        self.model.is_dynamic_lighting() && !self.model.dynamic_lighting_only() && enabled()
    }
}
