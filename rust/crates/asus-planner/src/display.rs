//! 对应固定上游 `app/Display/ScreenControl.cs` 的 AutoScreen、SetScreen、
//! ToggleScreenRate、InitScreen、MiniLED、Overdrive、HDR、FHD、OptimalBrightness
//! 与 ELMB 初始化。子模块覆盖显示路径、亮度和 VisualControl 的纯参数逻辑。
//! 输入是调用方提供的观察值，结果仅描述参数与顺序。配置持久化、日志、
//! UI、硬件读写、系统调用、注册表访问和重启执行均不在范围内。

use asus_acpi::{
    AcpiWriteRequest, DeviceId, devs_scalar_request, hdr_control_request, miniled_request,
    miniled_toggle_target, optimal_brightness_request, screen_overdrive_request,
    toggle_fhd_request,
};
use asus_model::ModelIdentity;

pub mod brightness;
pub mod color_profile;
pub mod elmb;
pub mod native;
pub mod visual;

use native::ColorStatus;

/// ScreenControl.MAX_REFRESH is a sentinel, not a physical refresh rate.
pub const MAX_REFRESH: i32 = 1000;
pub const DEFAULT_MIN_RATE: i32 = 60;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PowerLine {
    Online,
    Offline,
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RefreshRates {
    pub min_rate: Option<i32>,
    pub max_rate: Option<i32>,
    pub cached_screen_max: Option<i32>,
}

impl RefreshRates {
    pub fn minimum(self) -> i32 {
        self.min_rate.unwrap_or(DEFAULT_MIN_RATE)
    }

    /// Resolves GetMaxRate. A caller-supplied mode slice represents successful
    /// enumeration results up to the first failed EnumDisplaySettingsEx call.
    pub fn maximum(self, modes: Option<&[i32]>) -> MaxRate {
        if let Some(rate) = self.max_rate.filter(|&rate| rate > 0) {
            return MaxRate {
                rate,
                save_screen_max: None,
            };
        }
        let Some(modes) = modes else {
            return MaxRate {
                rate: -1,
                save_screen_max: None,
            };
        };
        match modes.iter().copied().max().filter(|&rate| rate > 0) {
            Some(rate) => MaxRate {
                rate,
                save_screen_max: Some(rate),
            },
            None => MaxRate {
                rate: self.cached_screen_max.unwrap_or(-1),
                save_screen_max: None,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MaxRate {
    pub rate: i32,
    pub save_screen_max: Option<i32>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ScreenSettings {
    pub frequency: Option<i32>,
    pub overdrive: Option<i32>,
    pub miniled: Option<i32>,
}

pub fn auto_screen(
    force: bool,
    screen_auto: Option<i32>,
    saved_overdrive: Option<i32>,
    rates: RefreshRates,
    power: PowerLine,
) -> ScreenSettings {
    if force || screen_auto == Some(1) {
        let (frequency, overdrive) = if power == PowerLine::Online {
            (MAX_REFRESH, 1)
        } else {
            (rates.minimum(), 0)
        };
        ScreenSettings {
            frequency: Some(frequency),
            overdrive: Some(overdrive),
            miniled: None,
        }
    } else {
        ScreenSettings {
            overdrive: saved_overdrive,
            ..ScreenSettings::default()
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AutoRefresh {
    pub save_screen_auto: i32,
    pub asus_refresh_flag: Option<i32>,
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

pub fn set_auto_refresh(auto: i32, administrator: bool, uninstall_key_exists: bool) -> AutoRefresh {
    AutoRefresh {
        save_screen_auto: auto,
        asus_refresh_flag: if auto == 0 {
            set_asus_refresh_flag(0, administrator, uninstall_key_exists)
        } else {
            None
        },
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ScreenStep {
    SaveConfig {
        key: &'static str,
        value: i32,
    },
    /// Requested rate; SetRefreshRate independently checks a fresh DEVMODE.
    RefreshRate(i32),
    Acpi(AcpiWriteRequest),
    WaitMs(u32),
    InitScreen,
    Elmb(i32),
    RebootAfterSeconds(u32),
}

fn save(key: &'static str, value: i32) -> ScreenStep {
    ScreenStep::SaveConfig { key, value }
}

fn append_maximum(steps: &mut Vec<ScreenStep>, max: MaxRate) -> i32 {
    if let Some(rate) = max.save_screen_max {
        steps.push(save("screen_max", rate));
    }
    max.rate
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ScreenObservation<'a> {
    pub current_rate: Option<i32>,
    pub enumerated_rates: Option<&'a [i32]>,
    pub overdrive_supported: bool,
    pub no_overdrive: bool,
    pub current_overdrive: Option<i32>,
    /// Result of upstream IsSupported, which may be cached independently.
    pub miniled_primary_supported: bool,
}

pub fn set_screen(
    settings: ScreenSettings,
    observed: ScreenObservation<'_>,
    rates: RefreshRates,
) -> Vec<ScreenStep> {
    let Some(current) = observed.current_rate.filter(|&rate| rate >= 0) else {
        return Vec::new();
    };
    let mut steps = Vec::new();
    let mut frequency = settings.frequency.unwrap_or(-1);
    if frequency >= MAX_REFRESH {
        frequency = append_maximum(&mut steps, rates.maximum(observed.enumerated_rates));
    }
    if frequency > 0 && frequency != current {
        steps.push(ScreenStep::RefreshRate(frequency));
    }
    if let Some(request) = screen_overdrive_request(
        observed.overdrive_supported,
        observed.current_overdrive.unwrap_or(-1),
        settings.overdrive.unwrap_or(-1),
        observed.no_overdrive,
    ) {
        steps.push(ScreenStep::Acpi(request));
    }
    steps.extend(set_miniled(
        settings.miniled,
        observed.miniled_primary_supported,
    ));
    steps.push(ScreenStep::InitScreen);
    steps
}

pub fn toggle_screen_rate(
    current: Option<i32>,
    rates: RefreshRates,
    modes: Option<&[i32]>,
) -> Vec<ScreenStep> {
    let Some(current) = current.filter(|&rate| rate >= 0) else {
        return Vec::new();
    };
    let mut steps = Vec::new();
    let target = if current > rates.minimum() {
        rates.minimum()
    } else {
        append_maximum(&mut steps, rates.maximum(modes))
    };
    steps.push(ScreenStep::RefreshRate(target));
    steps.push(ScreenStep::InitScreen);
    steps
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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MiniLedLabel {
    OneZone,
    Multizone,
    MultizoneStrong,
}

pub fn toggle_miniled(
    primary: Option<i32>,
    secondary: Option<i32>,
    observed: ScreenObservation<'_>,
    rates: RefreshRates,
) -> (MiniLedLabel, Vec<ScreenStep>) {
    let primary = primary.unwrap_or(-1);
    let secondary = secondary.unwrap_or(-1);
    let target = miniled_toggle_target(primary, secondary)
        .expect("upstream MiniLED cycle always has a default target");
    let label = match (primary >= 0, target) {
        (true, 0) | (false, 2) => MiniLedLabel::OneZone,
        (false, 1) => MiniLedLabel::MultizoneStrong,
        _ => MiniLedLabel::Multizone,
    };
    let mut steps = vec![save("miniled", target)];
    steps.extend(set_screen(
        ScreenSettings {
            miniled: Some(target),
            ..ScreenSettings::default()
        },
        observed,
        rates,
    ));
    (label, steps)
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

pub fn toggle_hdr_control(current: Option<i32>) -> Vec<ScreenStep> {
    // The source sends 1 again when the read returns 1.
    let mut steps = set_hdr_control(Some(i32::from(current == Some(1))));
    steps.extend([ScreenStep::WaitMs(200), ScreenStep::InitScreen]);
    steps
}

pub fn toggle_fhd(current: Option<i32>, confirmed: bool) -> Vec<ScreenStep> {
    if !confirmed {
        return Vec::new();
    }
    vec![
        ScreenStep::Acpi(toggle_fhd_request(current.unwrap_or(-1))),
        ScreenStep::RebootAfterSeconds(1),
    ]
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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ScreenInit<'a> {
    pub current_rate: Option<i32>,
    pub enumerated_rates: Option<&'a [i32]>,
    pub cached_max_frequency: Option<i32>,
    pub screen_auto: Option<i32>,
    pub overdrive_supported: bool,
    pub no_overdrive: bool,
    pub overdrive: Option<i32>,
    pub miniled1: Option<i32>,
    pub miniled2: Option<i32>,
    pub color: Option<ColorStatus>,
    pub fhd: Option<i32>,
    pub hdr_control: Option<i32>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ScreenStatus {
    pub enabled: bool,
    pub auto: bool,
    pub frequency: i32,
    pub max_frequency: i32,
    pub overdrive_setting: bool,
    pub overdrive: i32,
    pub miniled1: i32,
    pub miniled2: i32,
    pub color: ColorStatus,
    pub fhd: i32,
    pub hdr_control: i32,
}

pub fn init_screen(
    input: ScreenInit<'_>,
    rates: RefreshRates,
    model: &ModelIdentity,
) -> (ScreenStatus, Vec<ScreenStep>) {
    let mut steps = Vec::new();
    let mut max_frequency = append_maximum(&mut steps, rates.maximum(input.enumerated_rates));
    if max_frequency > 0 {
        steps.push(save("max_frequency", max_frequency));
    } else {
        max_frequency = input.cached_max_frequency.unwrap_or(-1);
    }
    let overdrive_setting = input.overdrive_supported && !input.no_overdrive;
    let overdrive = if overdrive_setting {
        input.overdrive.unwrap_or(-1)
    } else {
        0
    };
    let miniled1 = input.miniled1.unwrap_or(-1);
    let miniled2 = input.miniled2.unwrap_or(-1);
    let miniled = if miniled1 >= 0 { miniled1 } else { miniled2 };
    if miniled >= 0 {
        steps.push(save("miniled", miniled));
    }
    let frequency = input.current_rate.unwrap_or(-1);
    steps.extend([save("frequency", frequency), save("overdrive", overdrive)]);
    (
        ScreenStatus {
            enabled: frequency >= 0,
            auto: input.screen_auto == Some(1),
            frequency,
            max_frequency,
            overdrive_setting,
            overdrive,
            miniled1,
            miniled2,
            color: input.color.unwrap_or_default(),
            fhd: if model.is_duo() {
                input.fhd.unwrap_or(-1)
            } else {
                -1
            },
            hdr_control: input.hdr_control.unwrap_or(-1),
        },
        steps,
    )
}

#[cfg(test)]
mod tests;
