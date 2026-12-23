//! app/Battery/BatteryControl.cs, Program.Charge and HardwareControl.FormatBatteryCharge.
//! Registry access is best-effort and precedes ACPI only for explicit limits.
//! No config, registry, WMI, HID or firmware access takes place here.

use asus_model::ModelIdentity;

/// AppConfig.IsChargeLimit6080. A matching model never grants write permission.
pub fn uses_6080(model: &ModelIdentity) -> bool {
    let matches = |names: &[&str]| names.iter().any(|name| model.contains_model(name));
    matches(&[
        "GU405", "GU606", "H760", "GA403", "GU605", "GA605", "GA503R",
    ]) || (model.is_tuf() && !matches(&["FX507Z", "FA617", "FA607", "FX607"]))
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
