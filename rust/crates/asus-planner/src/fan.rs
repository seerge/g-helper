//! Mode/ModeControl.AutoFans, AppConfig.GetDefaultCurve and Fan/FanSensorControl.
//! Firmware and HID results are snapshots supplied to a pure plan. No polling.

use crate::xgm;
use asus_acpi::{
    AcpiWriteRequest, DeviceId, FanDevice, devs_scalar_request, fan_curve_request_signed,
    fan_hysteresis_request, fan_range_request,
};
use asus_model::ModelIdentity;

const FANS: [FanDevice; 3] = [FanDevice::Cpu, FanDevice::Gpu, FanDevice::Mid];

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

#[derive(Clone, Copy, Debug)]
pub struct FanOptions<'a> {
    pub apply: bool,
    pub force: bool,
    pub apply_power: bool,
    pub base: i32,
    pub curves: [&'a [u8]; 3],
    pub scale: i32,
    pub mid: bool,
    /// None disables xgm_fan. The HID and ACPI connection tests differ.
    pub xgm_curve: Option<&'a [u8]>,
    pub xgm_hid: Option<xgm::Device>,
    pub xg_connected: bool,
    pub hysteresis_supported: bool,
    pub hysteresis: (i32, i32),
}

/// The two results from the CPU and GPU requests. Invalid local curves
/// override any supplied success. Mid and XGM never decide the fallback.
#[derive(Debug, Clone, Copy, Default, Eq, PartialEq)]
pub struct Feedback {
    pub curve: [Option<i32>; 2],
    pub range: [Option<i32>; 2],
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum Outcome {
    Disabled,
    AwaitCurves,
    AwaitRanges,
    CustomCurves,
    RangeOnly,
    Reset,
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Plan {
    pub xgm: Option<xgm::Feature>,
    pub acpi: Vec<AcpiWriteRequest>,
    pub outcome: Outcome,
    /// Separate one-second task, independent of the main mode apply task.
    pub after_one_second: Vec<AcpiWriteRequest>,
}

fn result(
    requests: &mut Vec<AcpiWriteRequest>,
    request: Result<AcpiWriteRequest, asus_acpi::FanCurveError>,
    observed: Option<i32>,
) -> Option<i32> {
    match request {
        Ok(r) => {
            requests.push(r);
            observed
        }
        Err(_) => Some(-1),
    }
}

pub fn auto(model: &ModelIdentity, options: FanOptions<'_>, feedback: Feedback) -> Plan {
    let mut plan = Plan {
        xgm: None,
        acpi: Vec::new(),
        outcome: Outcome::Disabled,
        after_one_second: Vec::new(),
    };
    if !options.apply && !options.force {
        plan.xgm = options.xgm_hid.map(xgm::Device::reset);
        return plan;
    }
    plan.xgm = options
        .xgm_hid
        .zip(options.xgm_curve)
        .and_then(|(d, c)| d.fan(c));
    let curves: [Option<i32>; 2] = std::array::from_fn(|i| {
        result(
            &mut plan.acpi,
            fan_curve_request_signed(FANS[i], options.curves[i], options.scale),
            feedback.curve[i],
        )
    });
    if options.mid {
        plan.acpi.extend(fan_curve_request_signed(
            FanDevice::Mid,
            options.curves[2],
            options.scale,
        ));
    }
    if curves.contains(&None) {
        plan.outcome = Outcome::AwaitCurves;
        return plan;
    }
    if curves == [Some(1); 2] {
        plan.outcome = Outcome::CustomCurves;
    } else {
        // AppConfig.GetFanConfig is called again, so use unscaled curves.
        let ranges: [Option<i32>; 2] = std::array::from_fn(|i| {
            result(
                &mut plan.acpi,
                fan_range_request(FANS[i], options.curves[i]),
                feedback.range[i],
            )
        });
        if ranges.contains(&None) {
            plan.outcome = Outcome::AwaitRanges;
            return plan;
        }
        if ranges == [Some(1); 2] {
            plan.outcome = Outcome::RangeOnly;
        } else {
            plan.acpi.push(devs_scalar_request(
                DeviceId::PERFORMANCE_MODE,
                options.base,
            ));
            plan.outcome = Outcome::Reset;
        }
    }
    let (up, down) = options.hysteresis;
    if up > 0 && down > 0 && options.hysteresis_supported {
        plan.acpi
            .push(fan_hysteresis_request(up as u8, down as u8, options.mid));
    }
    if (model.needs_power_for_fans() || (options.xgm_curve.is_some() && options.xg_connected))
        && !options.apply_power
    {
        plan.after_one_second.extend(
            [DeviceId::PPT_APU_SLOW, DeviceId::PPT_APU_SUSTAINED]
                .map(|id| devs_scalar_request(id, 80)),
        );
    }
    plan
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Range {
    pub min: i32,
    pub max: i32,
    /// A bad stored maximum is replaced with 58, not the model-specific default.
    pub corrected: bool,
}

pub const XGM_RANGE: Range = Range {
    min: 18,
    max: 72,
    corrected: false,
};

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

/// `HardwareControl.ReadSensorsOverlay`：`GetFan(...) * 100`，不过滤负值，
/// 因此不支持的风扇读数 -1 会变成 -100。
pub fn overlay_fan_rpm(raw: i32) -> i32 {
    raw.saturating_mul(100)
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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PowerLimitBounds {
    pub total_min: i32,
    pub total_max: i32,
    pub cpu_min: i32,
    pub cpu_max: i32,
    pub cross_min: i32,
    pub cross_max: i32,
    pub gpu_cpu_min: i32,
    pub gpu_cpu_max: i32,
    pub cpu_temp_min: i32,
    pub cpu_temp_max: i32,
    pub gpu_cpu_step: i32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PowerLimits {
    pub total: i32,
    pub slow: i32,
    pub cpu: i32,
    pub fast: i32,
    pub cross: i32,
    pub gpu_cpu: i32,
    pub cpu_temp: i32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PowerLimitField {
    Total,
    Slow,
    Fast,
    Cpu,
    Cross,
    GpuCpu,
    CpuTemp,
}

fn clamp_to(value: i32, min: i32, max: i32) -> i32 {
    value.clamp(min, max)
}

/// Clamp the seven power controls exactly as `Fans.InitPower` does before the
/// form writes its initial configuration.
pub fn clamp_power_limits(values: PowerLimits, bounds: PowerLimitBounds) -> PowerLimits {
    PowerLimits {
        total: clamp_to(values.total, bounds.total_min, bounds.total_max),
        slow: clamp_to(values.slow, bounds.total_min, bounds.total_max),
        cpu: clamp_to(values.cpu, bounds.cpu_min, bounds.cpu_max),
        fast: clamp_to(values.fast, bounds.total_min, bounds.total_max),
        cross: clamp_to(values.cross, bounds.cross_min, bounds.cross_max),
        gpu_cpu: clamp_to(values.gpu_cpu, bounds.gpu_cpu_min, bounds.gpu_cpu_max),
        cpu_temp: clamp_to(values.cpu_temp, bounds.cpu_temp_min, bounds.cpu_temp_max),
    }
}

/// Apply one slider's source constraints. The coupled total/slow/fast/CPU
/// adjustments preserve the four `Track*_Scroll` handlers' order.
pub fn adjust_power_limit(
    mut values: PowerLimits,
    field: PowerLimitField,
    value: i32,
    bounds: PowerLimitBounds,
) -> PowerLimits {
    match field {
        PowerLimitField::Total => {
            values.total = clamp_to(value, bounds.total_min, bounds.total_max);
            if values.total > values.slow {
                values.slow = values.total;
            }
            if values.total > values.fast {
                values.fast = values.total;
            }
            if values.total < values.cpu {
                values.cpu = values.total;
            }
        }
        PowerLimitField::Slow => {
            values.slow = clamp_to(value, bounds.total_min, bounds.total_max);
            if values.slow < values.total {
                values.total = values.slow;
            }
            if values.slow > values.fast {
                values.fast = values.slow;
            }
        }
        PowerLimitField::Fast => {
            values.fast = clamp_to(value, bounds.total_min, bounds.total_max);
            if values.fast < values.slow {
                values.slow = values.fast;
            }
            if values.fast < values.total {
                values.total = values.fast;
            }
        }
        PowerLimitField::Cpu => {
            values.cpu = clamp_to(value, bounds.cpu_min, bounds.cpu_max);
            if values.cpu > values.total {
                values.total = values.cpu;
            }
        }
        PowerLimitField::Cross => {
            values.cross = clamp_to(value, bounds.cross_min, bounds.cross_max);
        }
        PowerLimitField::GpuCpu => {
            values.gpu_cpu = clamp_to(value, bounds.gpu_cpu_min, bounds.gpu_cpu_max);
        }
        PowerLimitField::CpuTemp => {
            values.cpu_temp = clamp_to(value, bounds.cpu_temp_min, bounds.cpu_temp_max);
        }
    }
    values
}

pub fn snap_gpu_cpu_limit(value: i32, step: i32) -> i32 {
    if step <= 0 {
        return value;
    }
    value - value.rem_euclid(step)
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PowerVisibility {
    pub total: bool,
    pub cpu: bool,
    pub slow: bool,
    pub fast: bool,
    pub cross: bool,
    pub gpu_cpu: bool,
    pub cpu_temp: bool,
    pub apply_power: bool,
    pub total_label: &'static str,
    pub slow_label: &'static str,
    pub fast_label: &'static str,
    pub cpu_label: &'static str,
}

/// Preserve `Fans.InitPower`'s endpoint and CPU-vendor visibility rules.
pub fn power_visibility(
    is_amd: bool,
    all_amd_ppt: bool,
    ppt_apu_supported: bool,
    ppt_apu_fast_supported: bool,
    cross_supported: bool,
    gpu_cpu_supported: bool,
    cpu_temp_supported: bool,
) -> PowerVisibility {
    let mode_a = ppt_apu_supported || is_amd;
    let mode_b0 = all_amd_ppt;
    let mode_c1 = ppt_apu_fast_supported;
    if mode_b0 {
        PowerVisibility {
            total: mode_a,
            cpu: true,
            slow: false,
            fast: false,
            cross: cross_supported,
            gpu_cpu: gpu_cpu_supported,
            cpu_temp: cpu_temp_supported,
            apply_power: mode_a || mode_b0 || mode_c1,
            total_label: "Platform (CPU + GPU)",
            slow_label: "sPPT (CPU long boost)",
            fast_label: "fPPT (CPU short boost)",
            cpu_label: "CPU",
        }
    } else if is_amd {
        PowerVisibility {
            total: mode_a,
            cpu: false,
            slow: mode_a,
            fast: mode_c1,
            cross: cross_supported,
            gpu_cpu: gpu_cpu_supported,
            cpu_temp: cpu_temp_supported,
            apply_power: mode_a || mode_b0 || mode_c1,
            total_label: "SPL (CPU sustained)",
            slow_label: "sPPT (CPU long boost)",
            fast_label: "fPPT (CPU short boost)",
            cpu_label: "CPU",
        }
    } else {
        PowerVisibility {
            total: mode_a,
            cpu: false,
            slow: mode_a,
            fast: false,
            cross: cross_supported,
            gpu_cpu: gpu_cpu_supported,
            cpu_temp: cpu_temp_supported,
            apply_power: mode_a || mode_b0 || mode_c1,
            total_label: "PL1 (CPU sustained)",
            slow_label: "PL2 (CPU long boost)",
            fast_label: "PL2 (CPU long boost)",
            cpu_label: "CPU",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FanPresence {
    pub mid: bool,
    pub xgm: bool,
    pub chart_count: usize,
}

/// Preserve `Fans.InitFans`'s optional middle-fan and XG Mobile chart gates.
/// The caller supplies the read-only ACPI and HID observations.
pub fn fan_presence_plan(
    mid_curve: &[u8],
    mid_supported: bool,
    xg_acpi_connected: bool,
    xg_hid_connected: bool,
) -> FanPresence {
    let mid = !asus_acpi::is_empty_fan_curve(mid_curve) || mid_supported;
    let xgm = xg_acpi_connected || xg_hid_connected;
    FanPresence {
        mid,
        xgm,
        chart_count: 2 + usize::from(mid) + usize::from(xgm),
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HysteresisSettings {
    pub up: i32,
    pub down: i32,
}

/// Port `Fans.InitHysteresis`'s read/default/clamp sequence. A negative ACPI
/// default hides the setting entirely, while an absent or non-positive stored
/// value falls back to the firmware value or level 3.
pub fn hysteresis_settings(
    default_up: i32,
    default_down: i32,
    saved_up: i32,
    saved_down: i32,
    minimum: i32,
    maximum: i32,
) -> Option<HysteresisSettings> {
    if default_up < 0 || default_down < 0 {
        return None;
    }
    let up = if saved_up < 0 {
        if default_up > 0 { default_up } else { 3 }
    } else {
        saved_up
    };
    let down = if saved_down < 0 {
        if default_down > 0 { default_down } else { 3 }
    } else {
        saved_down
    };
    Some(HysteresisSettings {
        up: up.clamp(minimum, maximum),
        down: down.clamp(minimum, maximum),
    })
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Calibration {
    pub peaks: [i32; 3],
    pub unchanged: u8,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CalibrationStart {
    pub remove_max_keys: [&'static str; 3],
    pub requests: Vec<AcpiWriteRequest>,
    pub state: Calibration,
}

pub fn calibration_start(scale: i32) -> CalibrationStart {
    let mut requests = vec![devs_scalar_request(DeviceId::PERFORMANCE_MODE, 1)];
    let curve = [
        20, 30, 40, 50, 60, 70, 80, 90, 100, 100, 100, 100, 100, 100, 100, 100,
    ];
    for fan in FANS {
        requests
            .push(fan_curve_request_signed(fan, &curve, scale).expect("valid calibration curve"));
    }
    CalibrationStart {
        remove_max_keys: ["fan_max_0", "fan_max_1", "fan_max_2"],
        requests,
        state: Calibration {
            peaks: [0; 3],
            unchanged: 0,
        },
    }
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub enum CalibrationStep {
    SampleAgainInOneSecond(Calibration),
    /// Stop sampling, remember only these maxima and reapply the current mode.
    FinishAndReapply([Option<i32>; 3]),
}

impl Calibration {
    pub fn observe(mut self, sample: [i32; 3]) -> CalibrationStep {
        let previous = self.peaks;
        self.peaks = std::array::from_fn(|i| previous[i].max(sample[i]));
        self.unchanged = if previous == self.peaks {
            self.unchanged.saturating_add(1)
        } else {
            0
        };
        if self.unchanged >= 15 {
            CalibrationStep::FinishAndReapply(self.peaks.map(|v| (v > 30 && v < 104).then_some(v)))
        } else {
            CalibrationStep::SampleAgainInOneSecond(self)
        }
    }
}

#[cfg(test)]
mod tests;
