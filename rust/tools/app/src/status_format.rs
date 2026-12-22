#![cfg_attr(not(windows), allow(dead_code))]

use std::sync::atomic::{AtomicBool, Ordering};

pub fn percent(value: Option<i16>) -> String {
    value.map_or_else(|| String::from("—"), |value| format!("{}%", value / 100))
}

pub fn degrees(value: Option<i32>) -> String {
    let Some(value) = value else {
        return String::from("—");
    };
    if fahrenheit() {
        format!("{} °F", to_fahrenheit(value))
    } else {
        format!("{value} °C")
    }
}

/// `TempHelper.IsFahrenheit`：启动时读一次。
static FAHRENHEIT: AtomicBool = AtomicBool::new(false);

pub fn set_fahrenheit(on: bool) {
    FAHRENHEIT.store(on, Ordering::Relaxed);
}

pub fn fahrenheit() -> bool {
    FAHRENHEIT.load(Ordering::Relaxed)
}

fn to_fahrenheit(celsius: i32) -> i32 {
    (f64::from(celsius) * 9.0 / 5.0 + 32.0).round_ties_even() as i32
}

/// `FanSensorControl.FormatFan` in RPM mode: firmware reports hundreds of
/// RPM, and a negative value (unsupported or invalid) shows nothing.
pub fn rpm(value: Option<i32>) -> String {
    match value {
        Some(value) if value >= 0 => format!("{} RPM", value * 100),
        _ => String::from("—"),
    }
}

/// 没有 MUX 的机型读到负值，模式只取决于 Eco。
pub fn gpu_mode(eco: Option<i32>, mux: Option<i32>) -> &'static str {
    match (mux, eco) {
        (Some(0), _) => "Ultimate",
        (_, Some(0)) => "Standard",
        (_, Some(1)) => "Eco",
        _ => "—",
    }
}

#[cfg(test)]
mod tests {
    use super::{degrees, gpu_mode, percent, rpm};

    #[test]
    fn formats_missing_values_without_fake_zeroes() {
        assert_eq!(percent(None), "—");
        assert_eq!(degrees(None), "—");
        assert_eq!(rpm(None), "—");
    }

    #[test]
    fn formats_read_only_metrics_with_source_units() {
        assert_eq!(percent(Some(8_750)), "87%");
        assert_eq!(degrees(Some(67)), "67 °C");
        assert_eq!(rpm(Some(32)), "3200 RPM");
        assert_eq!(rpm(Some(0)), "0 RPM");
        assert_eq!(rpm(Some(-1)), "—");
    }

    #[test]
    fn derives_gpu_mode_from_read_only_eco_and_mux_values() {
        assert_eq!(gpu_mode(Some(0), Some(1)), "Standard");
        assert_eq!(gpu_mode(Some(1), Some(1)), "Eco");
        assert_eq!(gpu_mode(Some(1), Some(0)), "Ultimate");
        assert_eq!(gpu_mode(Some(0), Some(-65536)), "Standard");
        assert_eq!(gpu_mode(None, Some(1)), "—");
    }
}
