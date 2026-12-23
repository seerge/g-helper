//! 对应固定上游 `app/Display/ScreenControl.cs` 的 AutoScreen、SetScreen、
//! ToggleScreenRate、InitScreen、MiniLED、Overdrive、HDR、FHD、OptimalBrightness
//! 与 ELMB 初始化。子模块覆盖显示路径、亮度和 VisualControl 的纯参数逻辑。
//! 输入是调用方提供的观察值，结果仅描述参数与顺序。配置持久化、日志、
//! UI、硬件读写、系统调用、注册表访问和重启执行均不在范围内。

use asus_acpi::{
    AcpiWriteRequest, DeviceId, devs_scalar_request, hdr_control_request, miniled_request,
    optimal_brightness_request,
};
use asus_model::ModelIdentity;

pub mod brightness;
pub mod color_profile;
pub mod elmb;
pub mod native;
pub mod visual;

pub const DEFAULT_MIN_RATE: i32 = 60;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PowerLine {
    Online,
    Offline,
    Unknown,
}

/// GetMaxRefreshRate over the modes Windows lists: the highest one, or the one
/// remembered from before when it lists none (-1 without either). The second
/// value is what the caller has to remember.
pub fn max_refresh_rate(modes: &[i32], remembered: Option<i32>) -> (i32, Option<i32>) {
    match modes.iter().copied().max().filter(|&rate| rate > 0) {
        Some(rate) => (rate, Some(rate)),
        None => (remembered.unwrap_or(-1), None),
    }
}

pub const ASUS_REFRESH_KEY: &str = r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\{8714A8D1-0F08-4681-9DF6-A8C4607A58B4}";
pub const ASUS_REFRESH_VALUE: &str = "RefreshFlag";

pub fn set_asus_refresh_flag(
    value: i32,
    administrator: bool,
    uninstall_key_exists: bool,
) -> Option<i32> {
    (administrator && uninstall_key_exists).then_some(value)
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ScreenStep {
    SaveConfig { key: &'static str, value: i32 },
    Acpi(AcpiWriteRequest),
    WaitMs(u32),
    Elmb(i32),
}

fn save(key: &'static str, value: i32) -> ScreenStep {
    ScreenStep::SaveConfig { key, value }
}

pub fn set_miniled(value: Option<i32>, primary_supported: bool) -> Vec<ScreenStep> {
    let Some(request) = miniled_request(primary_supported, value.unwrap_or(-1)) else {
        return Vec::new();
    };
    let mut steps = vec![ScreenStep::Acpi(request)];
    if !primary_supported {
        steps.push(ScreenStep::WaitMs(100));
    }
    steps
}

pub fn force_miniled(model: &ModelIdentity, setting: Option<i32>) -> bool {
    setting == Some(1)
        || ["G834JYR", "G834JZR", "G634JZR", "G634JYR", "G835L", "G635L"]
            .iter()
            .any(|name| model.contains_model(name))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MiniLedInit {
    pub forced: bool,
    pub hdr_for_miniled: bool,
    pub hdr_for_elmb: bool,
    pub hdr_control: Option<i32>,
    pub miniled: Option<i32>,
    pub primary_supported: bool,
    pub elmb_supported: bool,
    pub elmb: Option<i32>,
}

pub fn init_miniled(input: MiniLedInit) -> Vec<ScreenStep> {
    let mut steps = if !input.forced {
        Vec::new()
    } else if input.hdr_for_miniled {
        set_hdr_control(input.hdr_control)
    } else {
        set_miniled(input.miniled, input.primary_supported)
    };
    steps.extend(init_elmb(
        input.elmb_supported,
        input.elmb,
        input.hdr_for_elmb,
    ));
    steps
}

pub fn init_elmb(supported: bool, value: Option<i32>, hdr: bool) -> Option<ScreenStep> {
    value
        .filter(|&value| supported && !hdr && value >= 0)
        .map(ScreenStep::Elmb)
}

pub fn set_hdr_control(value: Option<i32>) -> Vec<ScreenStep> {
    let value = value.unwrap_or(-1);
    match hdr_control_request(value) {
        Some(request) => vec![save("hdr_control", value), ScreenStep::Acpi(request)],
        None => Vec::new(),
    }
}

pub fn set_optimal_brightness(status: i32, power: PowerLine) -> [ScreenStep; 2] {
    // Only Offline maps to 1. Direct calls also forward negative values.
    let request = optimal_brightness_request(status, power != PowerLine::Offline)
        .unwrap_or_else(|| devs_scalar_request(DeviceId::SCREEN_OPTIMAL_BRIGHTNESS, status));
    [
        save("optimal_brightness", status),
        ScreenStep::Acpi(request),
    ]
}

pub fn init_optimal_brightness(status: Option<i32>, power: PowerLine) -> Option<[ScreenStep; 2]> {
    status
        .filter(|&status| status >= 0)
        .map(|status| set_optimal_brightness(status, power))
}

#[cfg(test)]
mod tests;
