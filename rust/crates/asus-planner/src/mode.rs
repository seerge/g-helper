//! Power-source and profile decisions from app/Program.cs, Mode/Modes.cs,
//! Mode/ModeControl.cs and AppConfig.cs. Delays are descriptions, never timers.
use std::collections::BTreeMap;

use asus_acpi::{
    AcpiWriteRequest, DeviceId, devs_buffer_request, devs_scalar_request, performance_mode_requests,
};
use asus_model::ModelIdentity;

pub const CHARGER_MODE: DeviceId = DeviceId::new(0x0012_006c);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Line {
    Offline,
    Online,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Battery,
    Barrel,
    UsbC,
}

/// Unavailable, nonpositive and mixed (barrel bit set) chargers use Barrel.
pub fn source(line: Line, charger: Option<i32>) -> Source {
    if line != Line::Online {
        Source::Battery
    } else if charger.is_some_and(|value| value > 0 && value & 1 == 0) {
        Source::UsbC
    } else {
        Source::Barrel
    }
}

pub fn performance_key(line: Line, charger: Option<i32>, usbc_profile: bool) -> &'static str {
    if !usbc_profile && line == Line::Unknown {
        return "performance_255";
    }
    match source(line, charger) {
        Source::Battery => "performance_0",
        Source::UsbC if usbc_profile => "performance_2",
        _ => "performance_1",
    }
}

/// Index of the saved mode: 0 battery, 1 barrel charger, 2 USB-C charger, which only counts with
/// `usbc_profile`. An unknown line shares slot 1, where the source uses a key of its own.
pub fn performance_slot(line: Line, charger: Option<i32>, usbc_profile: bool) -> usize {
    match performance_key(line, charger, usbc_profile) {
        "performance_0" => 0,
        "performance_2" => 2,
        _ => 1,
    }
}

/// Program.SchedulePowerCheck and SetAutoModes use different timers.
pub fn settle_ms(disabled: bool, charger_delay: i32) -> Option<u32> {
    (!disabled).then_some(charger_delay.max(2000) as u32)
}

pub fn auto_due(now_ms: i64, previous_ms: i64, wakeup: bool) -> bool {
    now_ms.abs_diff(previous_ms) >= if wakeup { 10_000 } else { 3000 }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Profiles {
    /// Configured mode_base_N entries. Negative bases are missing modes.
    pub custom: BTreeMap<i32, i32>,
}

impl Profiles {
    pub fn base(&self, mode: i32) -> i32 {
        if (0..=2).contains(&mode) {
            mode
        } else {
            self.custom.get(&mode).copied().unwrap_or(-1)
        }
    }

    pub fn slots(&self) -> Vec<i32> {
        [2, 0, 1]
            .into_iter()
            .chain((3..20).filter(|&n| self.base(n) >= 0))
            .collect()
    }

    pub fn next(&self, current: i32, back: bool) -> i32 {
        let slots = self.slots();
        let pos = slots.iter().position(|&n| n == current);
        let index = match (pos, back) {
            (None, false) => 0,
            (None | Some(0), true) => slots.len() - 1,
            (Some(i), true) => i - 1,
            (Some(i), false) => (i + 1) % slots.len(),
        };
        slots[index]
    }

    /// Modes.InitFullSpeed checks the capability bit before allocating a slot.
    pub fn full_speed_slot(&self, vivo_status: i32) -> Option<i32> {
        if vivo_status < 0 || vivo_status & 0x40000 == 0 || (3..20).any(|i| self.base(i) == 3) {
            return None;
        }
        (3..20).find(|&i| self.base(i) < 0)
    }

    /// The chosen id is saved both under performance_mode and the source key.
    pub fn auto(&self, current: i32, saved: i32, power_changed: bool) -> Selection {
        let requested = if saved < 0 { current } else { saved };
        let id = if self.base(requested) < 0 {
            0
        } else {
            requested
        };
        Selection {
            id,
            base: self.base(id),
            previous_base: self.base(current),
            notify: saved != -1 && power_changed,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Selection {
    pub id: i32,
    pub base: i32,
    pub previous_base: i32,
    pub notify: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ApplyOptions<'a> {
    pub previous_custom_watts: i32,
    pub apply_power: bool,
    pub manual_mode: bool,
    pub status_mode: bool,
    pub performance_supported: bool,
    pub vivo_supported: bool,
    pub skip_power_mode: bool,
    pub power_mode: Option<&'a str>,
    pub aspm: Option<i32>,
    pub standby_networking: Option<i32>,
    pub auto_boost: Option<i32>,
}

/// An alternative is considered only on an observed status other than 1.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FirmwareMode {
    pub first: AcpiWriteRequest,
    pub on_failure: Option<AcpiWriteRequest>,
}

impl FirmwareMode {
    pub fn new(mode: i32, performance: bool, vivo: bool) -> Self {
        let mut requests = performance_mode_requests(mode, performance, vivo).into_iter();
        Self {
            first: requests.next().expect("at least one mode candidate"),
            on_failure: requests.next(),
        }
    }

    pub fn fallback(&self, status: i32) -> Option<&AcpiWriteRequest> {
        (status != 1).then_some(self.on_failure.as_ref()).flatten()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Phase {
    Device(AcpiWriteRequest),
    WaitMs(u32),
    SetMode(FirmwareMode),
    GpuClocks,
    AutoFans,
    AutoPower,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Policy {
    PowerMode(String),
    BalancedAspm,
    StandbyNetworking,
    Boost(i32),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Apply {
    /// A new selection supersedes the previous mode task. Each delay is a
    /// cancellation boundary. No ordering is assumed between the two lanes.
    pub firmware: Vec<Phase>,
    pub windows: Vec<Policy>,
}

pub fn apply(model: &ModelIdentity, mode: Selection, options: ApplyOptions<'_>) -> Apply {
    let mut firmware = Vec::new();
    if model.needs_mode_reset()
        && mode.previous_base == mode.base
        && options.previous_custom_watts > 0
        && !options.apply_power
    {
        firmware.push(Phase::Device(devs_scalar_request(
            DeviceId::PERFORMANCE_MODE,
            i32::from(mode.previous_base != 1),
        )));
        firmware.push(Phase::WaitMs(1500));
    }
    if options.status_mode {
        firmware.push(Phase::Device(devs_buffer_request(
            DeviceId::STATUS_MODE,
            &[0, if mode.base == 2 { 2 } else { 3 }],
        )));
    }
    let manual = options.apply_power && (options.manual_mode || model.contains_model("G733"));
    firmware.extend([
        Phase::SetMode(FirmwareMode::new(
            if manual { 4 } else { mode.base },
            options.performance_supported,
            options.vivo_supported,
        )),
        Phase::GpuClocks,
        Phase::WaitMs(100),
        Phase::AutoFans,
        Phase::WaitMs(1000),
        Phase::AutoPower,
    ]);

    let mut windows = Vec::new();
    if !options.skip_power_mode {
        let scheme = options
            .power_mode
            .unwrap_or_else(|| super::power::default_mode(mode.base));
        windows.push(Policy::PowerMode(scheme.to_owned()));
        if options.aspm != Some(0) {
            windows.push(Policy::BalancedAspm);
        }
        if options.standby_networking != Some(0) {
            windows.push(Policy::StandbyNetworking);
        }
    }
    if let Some(boost) = options.auto_boost.filter(|&b| b != -1) {
        windows.push(Policy::Boost(boost));
    }
    Apply { firmware, windows }
}

/// Shutdown resets to Balanced, sleep restores the current base mode.
pub fn reset_request(
    model: &ModelIdentity,
    sleep: bool,
    explicitly_enabled: bool,
    current_base: i32,
) -> Option<AcpiWriteRequest> {
    let model_default = if sleep {
        ["GU605MI", "GU605MV", "GU605CR"]
            .iter()
            .any(|name| model.contains_model(name))
    } else {
        model.contains_model("FX507Z")
    };
    (model_default || explicitly_enabled).then(|| {
        devs_scalar_request(
            DeviceId::PERFORMANCE_MODE,
            if sleep { current_base } else { 0 },
        )
    })
}

#[cfg(test)]
mod tests;
