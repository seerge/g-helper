//! Mode/ModeControl.AutoFans, AppConfig.GetDefaultCurve and Fan/FanSensorControl.
//! Firmware and HID results are snapshots supplied to a pure plan. No polling.

use asus_model::ModelIdentity;

/// Formats one Y-axis label from `Fans.ChartYLabel` without chart or sensor I/O.
pub fn chart_y_label(percentage: i32, min: i32, max: i32, fan_rpm: bool, unit: &str) -> String {
    if percentage == 0 {
        return "OFF".to_owned();
    }
    if fan_rpm {
        let raw = min * 100 + (max - min) * percentage;
        let rounded = ((raw as f64 / 200.0).floor() as i32) * 200;
        format!("{rounded}{unit}")
    } else {
        format!("{percentage}%")
    }
}

pub fn default_curve(base: i32, gpu: bool) -> [u8; 16] {
    match (base, gpu) {
        (1, true) => [
            30, 63, 68, 72, 76, 80, 84, 98, 22, 31, 38, 45, 57, 71, 85, 95,
        ],
        (1, false) => [
            30, 63, 68, 72, 76, 80, 84, 98, 17, 26, 34, 41, 52, 67, 81, 90,
        ],
        (2, true) => [30, 49, 59, 66, 71, 80, 90, 100, 0, 0, 4, 17, 27, 35, 40, 45],
        (2, false) => [30, 49, 59, 66, 71, 80, 90, 100, 0, 0, 3, 12, 20, 28, 34, 41],
        (_, true) => [
            58, 61, 64, 68, 72, 77, 81, 98, 12, 22, 29, 31, 38, 45, 52, 74,
        ],
        (_, false) => [
            58, 61, 64, 68, 72, 77, 81, 98, 8, 17, 22, 26, 34, 41, 48, 69,
        ],
    }
}

pub fn select_profile_curve(
    saved: &[u8],
    firmware: Option<&[u8]>,
    fallback: [u8; 16],
    reset: bool,
    clamp_fan_dots: bool,
) -> [u8; 16] {
    let needs_reload = reset || asus_acpi::is_invalid_fan_curve(saved);
    let source = if needs_reload {
        firmware
            .filter(|curve| !asus_acpi::is_invalid_fan_curve(curve))
            .unwrap_or(&fallback)
    } else {
        saved
    };
    let mut curve = [0; 16];
    curve.copy_from_slice(source);
    if needs_reload {
        asus_acpi::fix_fan_curve(&mut curve, clamp_fan_dots)
            .expect("selected fan curve always has sixteen bytes");
    }
    // `LoadProfile`: two points of a stock profile may share a temperature.
    let mut old = 0;
    for temp in &mut curve[..8] {
        if *temp == old {
            *temp += 1;
        }
        old = *temp;
    }
    curve
}

pub fn adjust_all(curve: &mut [u8; 16], delta_x: i32, delta_y: i32) {
    for index in 0..8 {
        curve[index] = (i32::from(curve[index]) + delta_x).clamp(20, 110) as u8;
        curve[index + 8] = (i32::from(curve[index + 8]) + delta_y).clamp(0, 100) as u8;
    }
}

/// Shift drag in `Fans.ChartCPU_MouseMove`: the point under the mouse moves
/// sideways, every point moves up or down with it.
pub fn adjust_all_from_point(
    curve: &mut [u8; 16],
    index: usize,
    x: i32,
    y: i32,
    clamp_fan_dots: bool,
) {
    if index >= 8 {
        return;
    }
    let mut x = x.clamp(20, 110);
    let floor = ((x - 70) as f32 * 1.2).round() as i32;
    let y = y.clamp(0, 100).max(floor);
    if clamp_fan_dots {
        let min_x = 30 + index as i32 * 10;
        x = x.clamp(min_x, min_x + 9);
    }
    let delta_y = y - i32::from(curve[index + 8]);
    curve[index] = x as u8;
    adjust_all(curve, 0, delta_y);
}

pub fn adjust_curve_point(
    curve: &mut [u8; 16],
    index: usize,
    delta_x: i32,
    delta_y: i32,
    clamp_fan_dots: bool,
) -> bool {
    if index >= 8 {
        return false;
    }
    let mut x = i32::from(curve[index]) + delta_x;
    if clamp_fan_dots {
        let min_x = 30 + index as i32 * 10;
        x = x.clamp(min_x, min_x + 9);
    } else {
        x = x.clamp(20, 110);
    }
    let mut y = (i32::from(curve[index + 8]) + delta_y).clamp(0, 100);
    y = y.max(((x - 70) as f32 * 1.2).round() as i32);
    curve[index] = x as u8;
    curve[index + 8] = y as u8;
    enforce_monotonic_levels(curve, index);
    true
}

pub fn enforce_monotonic_levels(curve: &mut [u8; 16], index: usize) {
    if index >= 8 {
        return;
    }
    let x = curve[index];
    let y = curve[index + 8];
    for next in curve[index + 9..16].iter_mut() {
        if y > *next {
            *next = y;
        } else {
            break;
        }
    }
    for previous in curve[8..8 + index].iter_mut().rev() {
        if y <= *previous {
            *previous = y;
        } else {
            break;
        }
    }
    for next in curve[index + 1..8].iter_mut() {
        if x > *next {
            *next = x;
        } else {
            break;
        }
    }
    for previous in curve[..index].iter_mut().rev() {
        if x < *previous {
            *previous = x;
        } else {
            break;
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Range {
    pub min: i32,
    pub max: i32,
    /// A bad stored maximum is replaced with 58, not the model-specific default.
    pub corrected: bool,
}

pub fn ranges(model: &ModelIdentity, saved: [Option<i32>; 3]) -> [Range; 3] {
    let defaults = [
        ("GA401I", [78, 76, 58]),
        ("GA401", [71, 73, 58]),
        ("GA402", [55, 56, 58]),
        ("G513R", [58, 60, 58]),
        ("G513Q", [69, 69, 58]),
        ("GA503", [64, 64, 58]),
        ("GU603", [62, 64, 58]),
        ("FA507R", [63, 57, 58]),
        ("FA507X", [63, 68, 58]),
        ("FX607J", [74, 72, 58]),
        ("GX650", [62, 62, 58]),
        ("G732", [61, 60, 58]),
        ("G713", [56, 60, 58]),
        ("Z301", [72, 64, 58]),
        ("GV601", [78, 59, 85]),
        ("GA403", [68, 68, 80]),
        ("GU605", [62, 62, 92]),
    ]
    .into_iter()
    .find(|(name, _)| model.contains_model(name))
    .map_or([58; 3], |p| p.1);
    let min = if ["GA403", "GU605", "HN7306"]
        .iter()
        .any(|s| model.contains_model(s))
    {
        22
    } else {
        18
    };
    std::array::from_fn(|i| {
        let max = saved[i].unwrap_or(defaults[i]);
        let corrected = !(0..=104).contains(&max);
        Range {
            min,
            max: if corrected { 58 } else { max },
            corrected,
        }
    })
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Reading {
    pub text: String,
    pub new_max: Option<i32>,
}

pub fn format_fan(value: i32, maximum: i32, rpm: bool) -> Option<Reading> {
    if value < 0 {
        return None;
    }
    let new_max = (value > maximum && value <= 104).then_some(value);
    let max = new_max.unwrap_or(maximum);
    let text = if rpm {
        format!("{}RPM", value.wrapping_mul(100))
    } else {
        let pct = (value as f32 / max as f32 * 100.0).round_ties_even();
        // C# Math.Min(NaN, 100) propagates NaN.
        if pct.is_nan() {
            "NaN%".to_owned()
        } else {
            format!("{}%", pct.min(100.0))
        }
    };
    Some(Reading { text, new_max })
}

#[cfg(test)]
mod tests;
