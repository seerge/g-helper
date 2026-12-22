//! app/Battery/BatteryControl.cs, Program.Charge and HardwareControl.FormatBatteryCharge.
//! Registry access is best-effort and precedes ACPI only for explicit limits.
//! No config, registry, WMI, HID or firmware access takes place here.

use asus_acpi::{
    AcpiWriteRequest, DeviceId, WmiDevsRequest, devs_scalar_request,
    normalize_battery_charge_limit, wmi_devs_scalar_request,
};
use asus_model::ModelIdentity;

pub const CHARGING_RATE_KEY: &str =
    r"SOFTWARE\ASUS\ASUS System Control Interface\AsusOptimization\ASUS Keyboard Hotkeys";

/// AppConfig.IsChargeLimit6080. A matching model never grants write permission.
pub fn uses_6080(model: &ModelIdentity) -> bool {
    let matches = |names: &[&str]| names.iter().any(|name| model.contains_model(name));
    matches(&[
        "GU405", "GU606", "H760", "GA403", "GU605", "GA605", "GA503R",
    ]) || (model.is_tuf() && !matches(&["FX507Z", "FA617", "FA607", "FX607"]))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BatteryState {
    pub configured_limit: i32,
    pub charge_full: bool,
    pub administrator: bool,
    pub firmware_6080: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Event {
    SetLimit(i32),
    ToggleFull,
    SetFull,
    UnsetFull,
    Auto { init: bool },
    Capacity { remaining: u32, full: u32 },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Step {
    /// Open an existing HKLM key. Missing key or failure does not abort later steps.
    TryHklmDword {
        key: &'static str,
        name: &'static str,
        value: u32,
    },
    Acpi(AcpiWriteRequest),
    RememberLimit(i32),
    RememberFull(bool),
}

/// A plain list preserves the upstream ordering of config and device requests.
pub fn plan(state: BatteryState, event: Event) -> Vec<Step> {
    let explicit = match event {
        Event::SetLimit(value) => value,
        Event::ToggleFull if state.charge_full => -1,
        Event::Auto { init } if init || !state.charge_full => -1,
        Event::ToggleFull | Event::SetFull | Event::Auto { .. } => {
            return vec![
                Step::RememberFull(true),
                Step::Acpi(devs_scalar_request(DeviceId::BATTERY_LIMIT, 100)),
            ];
        }
        Event::UnsetFull => return vec![Step::RememberFull(false)],
        Event::Capacity { remaining, full } => {
            // Compare the unrounded percentage strictly to 99, without overflow.
            return if state.charge_full
                && full > 0
                && u64::from(remaining) * 100 > u64::from(full) * 99
            {
                vec![Step::RememberFull(false)]
            } else {
                Vec::new()
            };
        }
    };

    let Some(limit) =
        normalize_battery_charge_limit(explicit, state.configured_limit, state.firmware_6080)
    else {
        return Vec::new();
    };
    let mut steps = Vec::new();
    if explicit > 0 && state.administrator {
        steps.push(Step::TryHklmDword {
            key: CHARGING_RATE_KEY,
            name: "ChargingRate",
            value: limit as u32,
        });
    }
    steps.extend([
        Step::Acpi(devs_scalar_request(DeviceId::BATTERY_LIMIT, limit)),
        Step::RememberLimit(limit),
        Step::RememberFull(false),
    ]);
    steps
}

/// Program.Charge uses its own (0, 100) guard and no 60/80 quantization.
/// WMI is selected on a disconnected handle, not on a failed ACPI status.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StartupStep {
    Hid(&'static [u8]),
    Limit(AcpiWriteRequest),
    WmiLimit(WmiDevsRequest),
    ReadEco(DeviceId),
}

pub fn startup(model: &ModelIdentity, configured_limit: i32, connected: bool) -> Vec<StartupStep> {
    let mut steps = Vec::new();
    if model.contains_model("Z13") {
        steps.push(StartupStep::Hid(b"]ASUS Tech.Inc."));
        steps.push(StartupStep::Hid(&[0x5d, 0xc0, 0x03, 0x01]));
    }
    if (1..100).contains(&configured_limit) {
        steps.push(if connected {
            StartupStep::Limit(devs_scalar_request(
                DeviceId::BATTERY_LIMIT,
                configured_limit,
            ))
        } else {
            StartupStep::WmiLimit(wmi_devs_scalar_request(
                DeviceId::BATTERY_LIMIT,
                configured_limit,
            ))
        });
    }
    if connected {
        steps.push(StartupStep::ReadEco(asus_acpi::gpu_eco_device(
            model.is_vivo_zen_pro(),
        )));
    }
    steps
}

/// `HardwareControl.ReadBatteryState` 只在 Ally 上读取 `GetBatteryDischarge`，
/// 单位是百分之一瓦；绝对值小于 1.5 W 时按 0 处理。
pub fn ally_battery_rate_centi(discharge_centi: i16) -> i16 {
    if discharge_centi.unsigned_abs() < 150 {
        0
    } else {
        discharge_centi
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATE: BatteryState = BatteryState {
        configured_limit: 73,
        charge_full: false,
        administrator: true,
        firmware_6080: true,
    };

    fn limit_step(value: u8) -> Step {
        Step::Acpi(AcpiWriteRequest {
            method_id: 0x5356_4544,
            args: vec![0x57, 0, 0x12, 0, value, 0, 0, 0],
        })
    }

    #[test]
    fn explicit_limit_attempts_registry_first_and_preserves_60_to_79() {
        for (input, expected) in [
            (40, 60),
            (59, 60),
            (60, 60),
            (79, 79),
            (80, 80),
            (85, 80),
            (86, 100),
            (100, 100),
        ] {
            let steps = plan(STATE, Event::SetLimit(input));
            assert_eq!(
                steps,
                [
                    Step::TryHklmDword {
                        key: r"SOFTWARE\ASUS\ASUS System Control Interface\AsusOptimization\ASUS Keyboard Hotkeys",
                        name: "ChargingRate",
                        value: expected as u32,
                    },
                    limit_step(expected),
                    Step::RememberLimit(expected.into()),
                    Step::RememberFull(false),
                ]
            );
        }
        for invalid in [0, 39, 101, i32::MAX] {
            assert!(plan(STATE, Event::SetLimit(invalid)).is_empty());
        }
        let standard = BatteryState {
            administrator: false,
            firmware_6080: false,
            ..STATE
        };
        assert_eq!(
            plan(standard, Event::SetLimit(45)),
            [
                limit_step(45),
                Step::RememberLimit(45),
                Step::RememberFull(false)
            ]
        );
    }

    #[test]
    fn full_charge_preserves_old_limit_until_toggle_or_initialization() {
        let full = BatteryState {
            charge_full: true,
            ..STATE
        };
        let temporarily_full = [Step::RememberFull(true), limit_step(100)];
        let restore = [
            limit_step(73),
            Step::RememberLimit(73),
            Step::RememberFull(false),
        ];
        assert_eq!(plan(STATE, Event::ToggleFull), temporarily_full);
        assert_eq!(plan(full, Event::Auto { init: false }), temporarily_full);
        for event in [
            Event::ToggleFull,
            Event::Auto { init: true },
            Event::SetLimit(-9),
        ] {
            assert_eq!(plan(full, event), restore);
        }
        assert_eq!(plan(STATE, Event::Auto { init: false }), restore);
        assert!(
            plan(
                BatteryState {
                    configured_limit: -1,
                    ..full
                },
                Event::ToggleFull
            )
            .is_empty()
        );
        assert_eq!(plan(STATE, Event::UnsetFull), [Step::RememberFull(false)]);
    }

    #[test]
    fn capacity_above_99_only_clears_the_flag() {
        let full = BatteryState {
            charge_full: true,
            ..STATE
        };
        for (remaining, capacity) in [(0, 0), (100, 0), (990, 1000), (98, 100)] {
            assert!(
                plan(
                    full,
                    Event::Capacity {
                        remaining,
                        full: capacity
                    }
                )
                .is_empty()
            );
        }
        for (remaining, capacity) in [(9901, 10000), (101, 100), (u32::MAX, u32::MAX)] {
            let event = Event::Capacity {
                remaining,
                full: capacity,
            };
            assert_eq!(plan(full, event), [Step::RememberFull(false)]);
            assert!(plan(STATE, event).is_empty());
        }
    }

    #[test]
    fn startup_uses_connection_and_raw_limit() {
        let model = ModelIdentity::new("GA403", "");
        for limit in [-1, 0, 100, 101] {
            assert!(startup(&model, limit, false).is_empty());
            assert_eq!(
                startup(&model, limit, true),
                [StartupStep::ReadEco(DeviceId::GPU_ECO_ROG)]
            );
        }
        assert_eq!(
            startup(&model, 1, false),
            [StartupStep::WmiLimit(WmiDevsRequest {
                device_id: DeviceId::BATTERY_LIMIT,
                status: 1
            })]
        );
        let z13 = startup(&ModelIdentity::new("ROG Flow Z13", ""), 99, true);
        assert_eq!(z13.len(), 4);
        assert_eq!(z13[0], StartupStep::Hid(b"]ASUS Tech.Inc."));
        assert_eq!(z13[1], StartupStep::Hid(&[93, 192, 3, 1]));
        let StartupStep::Limit(ref req) = z13[2] else {
            panic!("missing ACPI request")
        };
        assert_eq!(req.args, [0x57, 0, 0x12, 0, 99, 0, 0, 0]);
        assert_eq!(z13[3], StartupStep::ReadEco(DeviceId::GPU_ECO_ROG));
    }

    #[test]
    fn tuf_exclusions_do_not_cancel_an_explicit_model_match() {
        for name in [
            "gu405",
            "GA503R",
            "TX Gaming FA507",
            "TUF FX507Z GU605",
            "TX Air",
        ] {
            assert!(uses_6080(&ModelIdentity::new(name, "")), "{name}");
        }
        for name in [
            "GA401QM",
            "TUF fx507z",
            "TUF FA617",
            "TUF FA607",
            "TUF FX607",
            "unknown",
        ] {
            assert!(!uses_6080(&ModelIdentity::new(name, "")), "{name}");
        }
    }

    #[test]
    fn ally_battery_rate_applies_one_and_a_half_watt_deadband() {
        assert_eq!(ally_battery_rate_centi(0), 0);
        assert_eq!(ally_battery_rate_centi(149), 0);
        assert_eq!(ally_battery_rate_centi(-149), 0);
        assert_eq!(ally_battery_rate_centi(150), 150);
        assert_eq!(ally_battery_rate_centi(-1_250), -1_250);
        assert_eq!(ally_battery_rate_centi(i16::MIN), i16::MIN);
    }
}
