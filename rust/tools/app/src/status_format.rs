#![cfg_attr(not(windows), allow(dead_code))]

use crate::t;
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

/// `RefreshSensors` 的 `trayTip`：温度不带空格，读不到的部分留空。
/// `cpu`、`gpu` 是温度（不大于 0 为未知）和已经格式化的风扇读数。
pub fn tray_tip(cpu: (i32, &str), gpu: (i32, &str), rate_mw: i32) -> String {
    let part = |name: &str, (celsius, fan): (i32, &str)| {
        let temp = if celsius <= 0 {
            String::new()
        } else if fahrenheit() {
            format!(": {}°F", to_fahrenheit(celsius))
        } else {
            format!(": {celsius}°C")
        };
        let fan = if fan.is_empty() {
            String::new()
        } else {
            t!("Fan: {fan}", "風扇: {fan}", "风扇: {fan}")
        };
        format!("{name}{temp} {fan}")
    };
    let mut tip = part("CPU", cpu);
    if gpu.0 > 0 {
        tip = format!("{tip}\n{}", part("GPU", gpu));
    }
    if rate_mw != 0 {
        let watts = watts(rate_mw.unsigned_abs());
        let battery = if rate_mw < 0 {
            t!(
                "Discharging: {watts}W",
                "使用電池中: {watts}W",
                "正在放电: {watts}W"
            )
        } else {
            t!("Charging: {watts}W", "充電中: {watts}W", "充电中: {watts}W")
        };
        tip = format!("{tip}\n{battery}");
    }
    tip
}

/// `Math.Round((decimal)mW / 1000, 1).ToString()`：取偶舍入，整数瓦不带小数。
fn watts(mw: u32) -> String {
    if mw.is_multiple_of(1000) {
        return (mw / 1000).to_string();
    }
    let tenths = mw / 100 + u32::from(mw % 100 > 50 || mw % 100 == 50 && mw / 100 % 2 == 1);
    format!("{}.{}", tenths / 10, tenths % 10)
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
    use super::{degrees, gpu_mode, percent, rpm, tray_tip, watts};

    #[test]
    fn formats_missing_values_without_fake_zeroes() {
        assert_eq!(percent(None), "—");
        assert_eq!(degrees(None), "—");
        assert_eq!(rpm(None), "—");
    }

    #[test]
    fn the_tray_tip_has_the_source_lines() {
        assert_eq!(
            tray_tip((45, "3200RPM"), (50, "0RPM"), -12_340),
            "CPU: 45°C Fan: 3200RPM\nGPU: 50°C Fan: 0RPM\nDischarging: 12.3W"
        );
        assert_eq!(tray_tip((45, "56%"), (-1, "0%"), 0), "CPU: 45°C Fan: 56%");
        assert_eq!(tray_tip((-1, ""), (0, ""), 65_000), "CPU \nCharging: 65W");
    }

    #[test]
    fn watts_round_like_decimal() {
        for (mw, text) in [
            (40, "0.0"),
            (12_000, "12"),
            (12_040, "12.0"),
            (12_050, "12.0"),
            (12_150, "12.2"),
            (12_951, "13.0"),
        ] {
            assert_eq!(watts(mw), text);
        }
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
