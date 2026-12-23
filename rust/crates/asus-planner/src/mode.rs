//! Power-source and profile decisions from app/Program.cs, Mode/Modes.cs,
//! Mode/ModeControl.cs and AppConfig.cs. Delays are descriptions, never timers.
use std::collections::BTreeMap;

use asus_acpi::{AcpiWriteRequest, DeviceId, devs_scalar_request};
use asus_model::ModelIdentity;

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
