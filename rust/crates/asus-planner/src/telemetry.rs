//! Pure telemetry decoding and calculations from G-Helper's
//! `app/HardwareControl.cs` at `ddece35f5cb3`.
//!
//! The caller supplies bytes or already-observed values. This module contains
//! no platform calls, device discovery, timers, caches, controller objects or
//! UI formatting.

#![forbid(unsafe_code)]

pub const SYSTEM_BATTERY_STATE_BYTES: usize = 32;
pub const BATTERY_STATUS_BYTES: usize = 16;
pub const SYSTEM_POWER_STATUS_BYTES: usize = 12;
pub const MIB: u64 = 1_048_576;
pub const BATTERY_READ_INTERVAL_MS: u64 = 5_000;
pub const CPU_POWER_NULL_TICKS_BEFORE_CLEAR: u32 = 5;
pub const CPU_POWER_MAX_READ_ERRORS: u8 = 3;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OverlayReadFlags {
    pub read_fans: bool,
    pub read_usage: bool,
    pub read_memory: bool,
    pub read_clocks: bool,
    pub read_power: bool,
    pub read_battery: bool,
    pub is_amd_igpu: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OverlaySensorStep {
    ReadFan(AsusFanSlot),
    ClearFanRpm,
    ReadCpuTemperature,
    ReadGpuTemperature,
    ReadCpuUsage,
    ReadGpuUsage,
    ReadAmdGpuUsageFallback,
    ClearUsage,
    ReadRam,
    ReadVram,
    ReadAmdVramFallback,
    ClearMemory,
    ReadCpuClock,
    ReadGpuClock,
    ReadAmdGpuClockFallback,
    ClearClocks,
    InitializeCpuPower,
    ReadCpuPower,
    ReadIntelMsrPower,
    ReadAmdApuPower,
    ReadApuPowerChannel,
    ReadCpuPowerChannel,
    ReadAmdGpuSensorPowerFallback,
    ReadGpuPower,
    ClearPower,
    ReadBattery,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AsusFanSlot {
    Cpu,
    Gpu,
}

/// Preserve `ReadSensorsOverlay`'s conditional blocks and source order while
/// leaving platform reads to the caller.
pub fn overlay_sensor_plan(
    acpi_available: bool,
    flags: OverlayReadFlags,
) -> Vec<OverlaySensorStep> {
    if !acpi_available {
        return Vec::new();
    }

    let mut steps = Vec::from([
        OverlaySensorStep::ReadCpuTemperature,
        OverlaySensorStep::ReadGpuTemperature,
    ]);
    if flags.read_fans {
        steps.splice(
            0..0,
            [
                OverlaySensorStep::ReadFan(AsusFanSlot::Cpu),
                OverlaySensorStep::ReadFan(AsusFanSlot::Gpu),
            ],
        );
    } else {
        steps.splice(0..0, [OverlaySensorStep::ClearFanRpm]);
    }

    if flags.read_usage {
        steps.extend([
            OverlaySensorStep::ReadCpuUsage,
            OverlaySensorStep::ReadGpuUsage,
        ]);
        if flags.is_amd_igpu {
            steps.push(OverlaySensorStep::ReadAmdGpuUsageFallback);
        }
    } else {
        steps.push(OverlaySensorStep::ClearUsage);
    }

    if flags.read_memory {
        steps.extend([OverlaySensorStep::ReadRam, OverlaySensorStep::ReadVram]);
        if flags.is_amd_igpu {
            steps.push(OverlaySensorStep::ReadAmdVramFallback);
        }
    } else {
        steps.push(OverlaySensorStep::ClearMemory);
    }

    if flags.read_clocks {
        steps.extend([
            OverlaySensorStep::ReadCpuClock,
            OverlaySensorStep::ReadGpuClock,
        ]);
        if flags.is_amd_igpu {
            steps.push(OverlaySensorStep::ReadAmdGpuClockFallback);
        }
    } else {
        steps.push(OverlaySensorStep::ClearClocks);
    }

    if flags.read_power {
        steps.extend([
            OverlaySensorStep::InitializeCpuPower,
            OverlaySensorStep::ReadCpuPower,
            OverlaySensorStep::ReadIntelMsrPower,
            OverlaySensorStep::ReadAmdApuPower,
        ]);
        if flags.is_amd_igpu {
            steps.extend([
                OverlaySensorStep::ReadApuPowerChannel,
                OverlaySensorStep::ReadCpuPowerChannel,
                OverlaySensorStep::ReadAmdGpuSensorPowerFallback,
            ]);
        }
        steps.push(OverlaySensorStep::ReadGpuPower);
    } else {
        steps.push(OverlaySensorStep::ClearPower);
    }

    if flags.read_battery {
        steps.push(OverlaySensorStep::ReadBattery);
    }
    steps
}

const UNKNOWN_BATTERY_PERCENT: u8 = 255;
pub const BATTERY_POWER_ON_LINE: u32 = 0x01;
pub const BATTERY_DISCHARGING: u32 = 0x02;
pub const BATTERY_CHARGING: u32 = 0x04;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BatteryChargeState {
    Unknown,
    Charging,
    Discharging,
    Idle,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NativeBatteryState {
    pub ac_online: bool,
    pub battery_present: bool,
    pub charging: bool,
    pub discharging: bool,
    pub max_capacity_mwh: u32,
    pub remaining_capacity_mwh: u32,
    pub rate_mw: i32,
    pub estimated_time_seconds: u32,
    pub default_alert1_mwh: u32,
    pub default_alert2_mwh: u32,
}

impl NativeBatteryState {
    /// Decode the sequential little-endian `SYSTEM_BATTERY_STATE` layout.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        Some(Self {
            ac_online: *bytes.first()? != 0,
            battery_present: *bytes.get(1)? != 0,
            charging: *bytes.get(2)? != 0,
            discharging: *bytes.get(3)? != 0,
            max_capacity_mwh: u32_at(bytes, 8)?,
            remaining_capacity_mwh: u32_at(bytes, 12)?,
            rate_mw: i32_at(bytes, 16)?,
            estimated_time_seconds: u32_at(bytes, 20)?,
            default_alert1_mwh: u32_at(bytes, 24)?,
            default_alert2_mwh: u32_at(bytes, 28)?,
        })
    }

    pub fn charge_state(self) -> BatteryChargeState {
        if !self.battery_present {
            BatteryChargeState::Unknown
        } else if self.charging {
            BatteryChargeState::Charging
        } else if self.discharging {
            BatteryChargeState::Discharging
        } else {
            BatteryChargeState::Idle
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BatteryStatus {
    pub power_state: u32,
    pub capacity_mwh: u32,
    pub voltage_mv: i32,
    pub rate_mw: i32,
}

impl BatteryStatus {
    /// Decode the sequential little-endian `BATTERY_STATUS` layout.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        Some(Self {
            power_state: u32_at(bytes, 0)?,
            capacity_mwh: u32_at(bytes, 4)?,
            voltage_mv: i32_at(bytes, 8)?,
            rate_mw: i32_at(bytes, 12)?,
        })
    }

    pub fn charge_state(self) -> BatteryChargeState {
        if self.power_state & BATTERY_CHARGING != 0 {
            BatteryChargeState::Charging
        } else if self.power_state & BATTERY_DISCHARGING != 0 {
            BatteryChargeState::Discharging
        } else if self.power_state & BATTERY_POWER_ON_LINE != 0 {
            BatteryChargeState::Idle
        } else {
            BatteryChargeState::Unknown
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SystemPowerStatus {
    pub ac_line_status: u8,
    pub battery_flag: u8,
    pub battery_life_percent: u8,
    pub system_status_flag: u8,
    pub battery_life_time_seconds: i32,
    pub battery_full_life_time_seconds: i32,
}

impl SystemPowerStatus {
    /// Decode the sequential little-endian `SYSTEM_POWER_STATUS` layout.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        Some(Self {
            ac_line_status: *bytes.first()?,
            battery_flag: *bytes.get(1)?,
            battery_life_percent: *bytes.get(2)?,
            system_status_flag: *bytes.get(3)?,
            battery_life_time_seconds: i32_at(bytes, 4)?,
            battery_full_life_time_seconds: i32_at(bytes, 8)?,
        })
    }

    /// `255` is the API's unknown percentage sentinel.
    pub fn battery_percent(self) -> Option<u8> {
        (self.battery_life_percent != UNKNOWN_BATTERY_PERCENT).then_some(self.battery_life_percent)
    }
}

pub fn battery_percentage(remaining_mwh: u32, full_mwh: u32) -> Option<f64> {
    (full_mwh > 0).then_some((f64::from(remaining_mwh) / f64::from(full_mwh) * 100.0).min(100.0))
}

pub fn battery_rate_watts(rate_mw: i32) -> Option<f64> {
    (rate_mw != 0).then_some(f64::from(rate_mw) / 1000.0)
}

pub const fn battery_read_due(force: bool, now_ms: u64, last_read_ms: u64) -> bool {
    force || now_ms.abs_diff(last_read_ms) >= BATTERY_READ_INTERVAL_MS
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BatteryReadStep {
    ReadAcpiDischarge,
    ReadNativeBatteryState,
    UseAcpiDischarge,
    SkipDueInterval,
    ResetRuntimeValues,
    QueryBatteryStatus {
        timeout_ms: u32,
    },
    ReadNativeStateForFullCapacity,
    /// Ally 分支复用同一次 `GetNativeBatteryState` 的 `MaxCapacity`，不再读第二次。
    UseNativeMaxCapacity,
    FormatCharge,
}

/// Preserve `ReadBatteryState`'s source order without starting tasks or
/// touching a battery device. The caller supplies the already-observed ACPI
/// discharge result and cached full capacity.
pub fn battery_read_plan(
    is_ally: bool,
    now_ms: u64,
    last_read_ms: u64,
    acpi_discharge_available: bool,
    full_capacity_mwh: Option<u32>,
) -> Vec<BatteryReadStep> {
    let mut steps = Vec::new();
    if is_ally {
        steps.push(BatteryReadStep::ReadAcpiDischarge);
        if acpi_discharge_available {
            steps.push(BatteryReadStep::ReadNativeBatteryState);
            if full_capacity_mwh.is_none_or(|capacity| capacity == 0) {
                steps.push(BatteryReadStep::UseNativeMaxCapacity);
            }
            steps.extend([
                BatteryReadStep::UseAcpiDischarge,
                BatteryReadStep::FormatCharge,
            ]);
            return steps;
        }
    }

    if !battery_read_due(false, now_ms, last_read_ms) {
        steps.push(BatteryReadStep::SkipDueInterval);
        steps.push(BatteryReadStep::FormatCharge);
        return steps;
    }

    steps.extend([
        BatteryReadStep::ResetRuntimeValues,
        BatteryReadStep::QueryBatteryStatus { timeout_ms: 1_000 },
    ]);
    if full_capacity_mwh.is_none_or(|capacity| capacity == 0) {
        steps.push(BatteryReadStep::ReadNativeStateForFullCapacity);
    }
    steps.push(BatteryReadStep::FormatCharge);
    steps
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BatteryChargeDisplay {
    WattHours(f64),
    Percent(f64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BatteryChargeFormat {
    pub capacity_percent: f64,
    pub display: BatteryChargeDisplay,
    pub unset_full_limit: bool,
}

/// Preserve `FormatBatteryCharge`'s positive-capacity gate, percent clamp and
/// one-decimal display values. The caller performs the requested limit change
/// when `unset_full_limit` is true.
pub fn format_battery_charge(
    charge_capacity_mwh: u32,
    full_capacity_mwh: u32,
    charge_watt: bool,
    charge_full: bool,
) -> Option<BatteryChargeFormat> {
    if full_capacity_mwh == 0 || charge_capacity_mwh == 0 {
        return None;
    }
    let capacity_percent =
        (f64::from(charge_capacity_mwh) / f64::from(full_capacity_mwh) * 100.0).min(100.0);
    let display = if charge_watt {
        BatteryChargeDisplay::WattHours(round_tenth(f64::from(charge_capacity_mwh) / 1000.0))
    } else {
        BatteryChargeDisplay::Percent(round_tenth(capacity_percent))
    };
    Some(BatteryChargeFormat {
        capacity_percent,
        display,
        unset_full_limit: capacity_percent > 99.0 && charge_full,
    })
}

pub fn battery_health_percent(design_capacity_mwh: u32, full_capacity_mwh: u32) -> Option<f64> {
    (design_capacity_mwh > 0 && full_capacity_mwh > 0)
        .then_some(f64::from(full_capacity_mwh) / f64::from(design_capacity_mwh) * 100.0)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GpuTemperatureCandidates {
    pub gpu_control_celsius: Option<f32>,
    pub acpi_celsius: Option<i32>,
    pub amd_igpu_celsius: Option<f32>,
}

/// Preserve `GetGPUTemp`'s source order and bounds.
pub fn select_gpu_temperature(candidates: GpuTemperatureCandidates) -> Option<f32> {
    if let Some(value) = candidates.gpu_control_celsius
        && (0.0..125.0).contains(&value)
    {
        return Some(value);
    }
    if let Some(value) = candidates.acpi_celsius
        && value > 0
        && value < 125
    {
        return Some(value as f32);
    }
    candidates.amd_igpu_celsius
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CpuTemperatureSource {
    QualcommWmi,
    Acpi,
    ThermalZone,
    Unavailable,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CpuTemperatureReading {
    pub source: CpuTemperatureSource,
    pub celsius: f32,
}

/// Preserve `GetCPUTemp`'s PZ13 branch and fallback order. The WMI input uses
/// the `CurrentTemperature` tenths-of-Kelvin unit from `MSAcpi_ThermalZoneTemperature`.
pub fn select_cpu_temperature(
    is_pz13: bool,
    wmi_tenths_kelvin: Option<f64>,
    acpi_celsius: Option<f32>,
    thermal_kelvin: Option<f32>,
) -> CpuTemperatureReading {
    if is_pz13 {
        return wmi_tenths_kelvin
            .map(|value| CpuTemperatureReading {
                source: CpuTemperatureSource::QualcommWmi,
                celsius: (value / 10.0 - 273.15) as f32,
            })
            .unwrap_or(CpuTemperatureReading {
                source: CpuTemperatureSource::Unavailable,
                celsius: -1.0,
            });
    }

    if let Some(value) = acpi_celsius.filter(|value| *value >= 0.0) {
        return CpuTemperatureReading {
            source: CpuTemperatureSource::Acpi,
            celsius: value,
        };
    }
    if let Some(value) = thermal_kelvin {
        return CpuTemperatureReading {
            source: CpuTemperatureSource::ThermalZone,
            celsius: value - 273.0,
        };
    }
    CpuTemperatureReading {
        source: CpuTemperatureSource::Unavailable,
        celsius: acpi_celsius.unwrap_or(-1.0),
    }
}

/// Preserve `IsUsedGPU`'s strict threshold and one-second second sample.
pub fn is_gpu_used(first_sample: Option<i32>, second_sample: Option<i32>, threshold: i32) -> bool {
    first_sample.is_some_and(|value| value > threshold)
        && second_sample.is_some_and(|value| value > threshold)
}

pub const POWER_COUNTER_INSTANCES: [&str; 5] = [
    "Apu Power",
    "RAPL_Package0_PKG",
    "CPU Power",
    "Socket Power",
    "Current Socket Power",
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PowerCounterSelection<'a> {
    Cached(&'a str),
    Enumerated(&'a str),
    Unavailable,
}

/// Choose the cached Energy Meter instance before enumerating the source's
/// preferred names. Matching the enumerated names is case-insensitive.
pub fn select_power_counter<'a>(
    cached: Option<&'a str>,
    instances: &'a [&str],
) -> PowerCounterSelection<'a> {
    if let Some(cached) = cached.filter(|value| !value.is_empty())
        && instances
            .iter()
            .any(|instance| instance.eq_ignore_ascii_case(cached))
    {
        return PowerCounterSelection::Cached(cached);
    }

    POWER_COUNTER_INSTANCES
        .iter()
        .find_map(|preferred| {
            instances
                .iter()
                .find(|instance| instance.eq_ignore_ascii_case(preferred))
                .copied()
        })
        .map_or(
            PowerCounterSelection::Unavailable,
            PowerCounterSelection::Enumerated,
        )
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AmdPowerSplitCandidates {
    pub initial_cpu_w: Option<f64>,
    pub apu_channel_w: Option<f64>,
    pub cpu_channel_w: Option<f64>,
    pub core_counter_w: Option<f64>,
    pub gfx_power_w: Option<f64>,
    pub core_power_w: Option<f64>,
    pub asic_power_w: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AmdPowerSplit {
    pub cpu_w: Option<f64>,
    pub igpu_w: Option<f64>,
}

/// Keep the AMD iGPU split used when no discrete GPU controller exists.
pub fn split_amd_power(candidates: AmdPowerSplitCandidates) -> AmdPowerSplit {
    let mut cpu_w = candidates.initial_cpu_w;
    let mut igpu_w = None;

    if let Some(value) = candidates.apu_channel_w.filter(|value| *value > 0.0) {
        cpu_w = Some(value);
    }

    let cores_w = candidates.cpu_channel_w.or(candidates.core_counter_w);
    if let (Some(total), Some(cores)) = (cpu_w, cores_w)
        && cores > 0.0
        && total > cores
    {
        igpu_w = Some(total - cores);
        cpu_w = Some(cores);
        return AmdPowerSplit { cpu_w, igpu_w };
    }

    if let Some(value) = candidates.gfx_power_w.filter(|value| *value > 0.0) {
        igpu_w = Some(value);
    }
    if let Some(value) = candidates.core_power_w.filter(|value| *value > 0.0) {
        cpu_w = Some(value);
    } else if let (Some(asic), Some(gfx)) = (candidates.asic_power_w, candidates.gfx_power_w)
        && asic > gfx
    {
        // A null operand makes the source comparison false.
        cpu_w = Some(asic - gfx);
    }

    AmdPowerSplit { cpu_w, igpu_w }
}

/// Apply the five-null-tick retention used by the overlay CPU power field.
pub fn retain_cpu_power(
    previous_w: Option<f64>,
    new_w: Option<f64>,
    null_ticks: u32,
) -> (Option<f64>, u32) {
    if let Some(value) = new_w.filter(|value| *value > 0.0) {
        return (Some(value), 0);
    }
    let ticks = null_ticks.saturating_add(1);
    if ticks >= CPU_POWER_NULL_TICKS_BEFORE_CLEAR {
        (None, ticks)
    } else {
        (previous_w, ticks)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CpuPowerFailureStep {
    DisposeCounter,
    RetryInitialization,
    DisableSource,
}

/// Preserve `GetCPUPower`'s bounded retry behavior after a counter exception.
pub fn cpu_power_failure_plan(previous_errors: u8) -> [CpuPowerFailureStep; 2] {
    let next_errors = previous_errors.saturating_add(1);
    [
        CpuPowerFailureStep::DisposeCounter,
        if next_errors >= CPU_POWER_MAX_READ_ERRORS {
            CpuPowerFailureStep::DisableSource
        } else {
            CpuPowerFailureStep::RetryInitialization
        },
    ]
}

pub fn milliwatt_hours_to_watt_hours(capacity_mwh: u32) -> f64 {
    f64::from(capacity_mwh) / 1000.0
}

/// Calculate a bounded, floor-rounded percentage such as VRAM usage.
pub fn usage_percent(used: u64, total: u64) -> Option<u8> {
    if total == 0 {
        return None;
    }
    let percent = (u128::from(used) * 100 / u128::from(total)).min(100);
    Some(percent as u8)
}

/// Match `GetCPUUsage`'s rounded active-time percentage.
///
/// `None` represents the first sample or a re-established baseline. A real
/// second sample with a non-positive total delta still returns `Some(0)`, as
/// the source does.
pub fn cpu_usage_percent(idle_delta: Option<i64>, total_delta: Option<i64>) -> Option<u8> {
    let (Some(idle_delta), Some(total_delta)) = (idle_delta, total_delta) else {
        return None;
    };
    if total_delta <= 0 {
        return Some(0);
    }

    let total = i128::from(total_delta);
    let mut active = total - i128::from(idle_delta);
    if active < 0 {
        active = 0;
    } else if active > total {
        active = total;
    }

    Some(
        round_ratio_ties_even(active as u128 * 100, total as u128)
            .min(100)
            .try_into()
            .expect("bounded CPU percentage"),
    )
}

pub fn milliwatts_to_watts(milliwatts: f64) -> f64 {
    milliwatts / 1000.0
}

/// Convert the Energy Meter raw delta used by `EnergyChannel.Sample`.
pub fn energy_sample_watts(raw_energy_delta: i64, time_delta: u32) -> Option<f64> {
    if time_delta == 0 {
        return None;
    }
    positive_finite(milliwatts_to_watts(
        raw_energy_delta as f64 / f64::from(time_delta),
    ))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EnergyChannelState {
    raw_energy: i64,
    raw_time: u32,
    watts: Option<f64>,
    stale: u32,
}

impl EnergyChannelState {
    pub const fn new(raw_energy: i64, raw_time: u32) -> Self {
        Self {
            raw_energy,
            raw_time,
            watts: None,
            stale: 0,
        }
    }

    /// Advance an Energy Meter sample. Equal timestamps retain the last
    /// positive value for four ticks and clear it on the fifth stale tick.
    pub fn sample(&mut self, raw_energy: i64, raw_time: u32) -> Option<f64> {
        if raw_time != self.raw_time {
            let time_delta = raw_time.wrapping_sub(self.raw_time);
            self.watts = energy_sample_watts(raw_energy - self.raw_energy, time_delta);
            self.raw_energy = raw_energy;
            self.raw_time = raw_time;
            self.stale = 0;
        } else {
            self.stale = self.stale.saturating_add(1);
            if self.stale >= CPU_POWER_NULL_TICKS_BEFORE_CLEAR {
                return None;
            }
        }
        self.watts
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CpuUsageSampler {
    idle: i64,
    kernel: i64,
    user: i64,
    tick_ms: u64,
    baseline: bool,
}

impl CpuUsageSampler {
    pub const fn new() -> Self {
        Self {
            idle: 0,
            kernel: 0,
            user: 0,
            tick_ms: 0,
            baseline: false,
        }
    }

    /// Feed the counters returned by `GetSystemTimes` and the monotonic tick.
    pub fn sample(&mut self, idle: i64, kernel: i64, user: i64, tick_ms: u64) -> Option<u8> {
        if !self.baseline || tick_ms.saturating_sub(self.tick_ms) > 2_000 {
            self.idle = idle;
            self.kernel = kernel;
            self.user = user;
            self.tick_ms = tick_ms;
            self.baseline = true;
            return None;
        }

        let idle_delta = idle - self.idle;
        let total_delta = (kernel - self.kernel) + (user - self.user);
        self.idle = idle;
        self.kernel = kernel;
        self.user = user;
        self.tick_ms = tick_ms;
        cpu_usage_percent(Some(idle_delta), Some(total_delta))
    }
}

pub fn cpu_clock_mhz(base_mhz: f64, performance_percent: f64) -> Option<u32> {
    let mhz = (base_mhz * performance_percent / 100.0).round();
    (mhz.is_finite() && mhz > 0.0 && mhz <= f64::from(u32::MAX)).then_some(mhz as u32)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CpuPowerSource {
    EnergyMeter,
    IntelMsr,
    AmdApu,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CpuPowerCandidates {
    /// Energy Meter and PerformanceCounter values are supplied in mW.
    pub energy_meter_mw: Option<f64>,
    /// Intel RAPL and AMD APU values are already in W at this seam.
    pub intel_msr_w: Option<f64>,
    pub amd_apu_w: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CpuPowerReading {
    pub source: CpuPowerSource,
    pub watts: f64,
}

/// Preserve `GetCPUPower() ?? GetIntelMsrPower() ?? GetAmdApuPower()` order.
pub fn select_cpu_power(candidates: CpuPowerCandidates) -> Option<CpuPowerReading> {
    [
        (
            CpuPowerSource::EnergyMeter,
            candidates.energy_meter_mw.map(milliwatts_to_watts),
        ),
        (CpuPowerSource::IntelMsr, candidates.intel_msr_w),
        (CpuPowerSource::AmdApu, candidates.amd_apu_w),
    ]
    .into_iter()
    .find_map(|(source, watts)| {
        watts
            .and_then(positive_finite)
            .map(|watts| CpuPowerReading { source, watts })
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RamObservation {
    pub memory_load_percent: u32,
    pub total_physical_bytes: u64,
    pub available_physical_bytes: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RamUsage {
    pub percent: u32,
    pub used_mib: u64,
}

pub fn ram_usage(observation: RamObservation) -> RamUsage {
    RamUsage {
        percent: observation.memory_load_percent,
        used_mib: observation
            .total_physical_bytes
            .saturating_sub(observation.available_physical_bytes)
            / MIB,
    }
}

fn u32_at(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

fn i32_at(bytes: &[u8], offset: usize) -> Option<i32> {
    Some(i32::from_le_bytes(
        bytes.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

fn positive_finite(value: f64) -> Option<f64> {
    (value.is_finite() && value > 0.0).then_some(value)
}

fn round_tenth(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

fn round_ratio_ties_even(numerator: u128, denominator: u128) -> u128 {
    let quotient = numerator / denominator;
    let remainder = numerator % denominator;
    match (remainder * 2).cmp(&denominator) {
        std::cmp::Ordering::Less => quotient,
        std::cmp::Ordering::Greater => quotient + 1,
        std::cmp::Ordering::Equal if quotient % 2 == 1 => quotient + 1,
        std::cmp::Ordering::Equal => quotient,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_sensor_plan_keeps_enabled_blocks_and_fallback_order() {
        let plan = overlay_sensor_plan(
            true,
            OverlayReadFlags {
                read_fans: true,
                read_usage: true,
                read_memory: true,
                read_clocks: true,
                read_power: true,
                read_battery: true,
                is_amd_igpu: true,
            },
        );
        assert_eq!(
            &plan[..6],
            &[
                OverlaySensorStep::ReadFan(AsusFanSlot::Cpu),
                OverlaySensorStep::ReadFan(AsusFanSlot::Gpu),
                OverlaySensorStep::ReadCpuTemperature,
                OverlaySensorStep::ReadGpuTemperature,
                OverlaySensorStep::ReadCpuUsage,
                OverlaySensorStep::ReadGpuUsage,
            ]
        );
        assert!(plan.windows(2).any(|pair| {
            pair == [
                OverlaySensorStep::ReadCpuPowerChannel,
                OverlaySensorStep::ReadAmdGpuSensorPowerFallback,
            ]
        }));
        assert_eq!(plan.last(), Some(&OverlaySensorStep::ReadBattery));
    }

    #[test]
    fn overlay_sensor_plan_clears_disabled_groups_and_stops_without_acpi() {
        let flags = OverlayReadFlags {
            read_fans: false,
            read_usage: false,
            read_memory: false,
            read_clocks: false,
            read_power: false,
            read_battery: false,
            is_amd_igpu: false,
        };
        assert_eq!(
            overlay_sensor_plan(true, flags),
            vec![
                OverlaySensorStep::ClearFanRpm,
                OverlaySensorStep::ReadCpuTemperature,
                OverlaySensorStep::ReadGpuTemperature,
                OverlaySensorStep::ClearUsage,
                OverlaySensorStep::ClearMemory,
                OverlaySensorStep::ClearClocks,
                OverlaySensorStep::ClearPower,
            ]
        );
        assert!(overlay_sensor_plan(false, flags).is_empty());
    }

    #[test]
    fn native_battery_state_decodes_little_endian_fields() {
        let mut bytes = [0; SYSTEM_BATTERY_STATE_BYTES];
        bytes[0..4].copy_from_slice(&[1, 1, 1, 0]);
        bytes[8..12].copy_from_slice(&12_345_u32.to_le_bytes());
        bytes[12..16].copy_from_slice(&6_789_u32.to_le_bytes());
        bytes[16..20].copy_from_slice(&(-2_500_i32).to_le_bytes());

        let state = NativeBatteryState::decode(&bytes).unwrap();
        assert_eq!(state.max_capacity_mwh, 12_345);
        assert_eq!(state.remaining_capacity_mwh, 6_789);
        assert_eq!(state.rate_mw, -2_500);
        assert_eq!(state.charge_state(), BatteryChargeState::Charging);
    }

    #[test]
    fn battery_decoders_reject_short_buffers_and_preserve_status_flags() {
        assert!(NativeBatteryState::decode(&[0; SYSTEM_BATTERY_STATE_BYTES - 1]).is_none());
        assert!(BatteryStatus::decode(&[0; BATTERY_STATUS_BYTES - 1]).is_none());
        assert!(SystemPowerStatus::decode(&[0; SYSTEM_POWER_STATUS_BYTES - 1]).is_none());

        let status = BatteryStatus {
            power_state: BATTERY_POWER_ON_LINE | BATTERY_CHARGING,
            capacity_mwh: 4_000,
            voltage_mv: 11_000,
            rate_mw: 1_500,
        };
        assert_eq!(status.charge_state(), BatteryChargeState::Charging);
        assert_eq!(
            BatteryStatus {
                power_state: BATTERY_DISCHARGING,
                ..status
            }
            .charge_state(),
            BatteryChargeState::Discharging
        );
        assert_eq!(
            BatteryStatus {
                power_state: BATTERY_POWER_ON_LINE,
                ..status
            }
            .charge_state(),
            BatteryChargeState::Idle
        );
    }

    #[test]
    fn system_power_status_uses_255_as_unknown_percentage() {
        let mut bytes = [0; SYSTEM_POWER_STATUS_BYTES];
        bytes[2] = 87;
        assert_eq!(
            SystemPowerStatus::decode(&bytes).unwrap().battery_percent(),
            Some(87)
        );
        bytes[2] = UNKNOWN_BATTERY_PERCENT;
        assert_eq!(
            SystemPowerStatus::decode(&bytes).unwrap().battery_percent(),
            None
        );
    }

    #[test]
    fn battery_capacity_and_rate_keep_units_and_bounds() {
        assert_eq!(battery_percentage(0, 10_000), Some(0.0));
        assert_eq!(battery_percentage(5_000, 10_000), Some(50.0));
        assert_eq!(battery_percentage(11_000, 10_000), Some(100.0));
        assert_eq!(battery_percentage(5, 0), None);
        assert_eq!(battery_rate_watts(-2_500), Some(-2.5));
        assert_eq!(battery_rate_watts(0), None);
        assert_eq!(milliwatt_hours_to_watt_hours(12_345), 12.345);
    }

    #[test]
    fn battery_refresh_and_display_preserve_source_gates() {
        assert!(!battery_read_due(false, 5_000, 1));
        assert!(battery_read_due(false, 5_001, 1));
        assert!(battery_read_due(true, 1, 1));
        assert_eq!(
            format_battery_charge(8_000, 10_000, false, false),
            Some(BatteryChargeFormat {
                capacity_percent: 80.0,
                display: BatteryChargeDisplay::Percent(80.0),
                unset_full_limit: false,
            })
        );
        assert_eq!(
            format_battery_charge(9_999, 10_000, true, true)
                .unwrap()
                .display,
            BatteryChargeDisplay::WattHours(10.0)
        );
        assert!(format_battery_charge(0, 10_000, false, true).is_none());
    }

    #[test]
    fn battery_read_plan_preserves_ally_fast_path_and_full_capacity_fallback() {
        assert_eq!(
            battery_read_plan(true, 20_000, 19_999, true, Some(40_000)),
            vec![
                BatteryReadStep::ReadAcpiDischarge,
                BatteryReadStep::ReadNativeBatteryState,
                BatteryReadStep::UseAcpiDischarge,
                BatteryReadStep::FormatCharge,
            ]
        );
        assert_eq!(
            battery_read_plan(true, 20_000, 19_999, true, Some(0)),
            vec![
                BatteryReadStep::ReadAcpiDischarge,
                BatteryReadStep::ReadNativeBatteryState,
                BatteryReadStep::UseNativeMaxCapacity,
                BatteryReadStep::UseAcpiDischarge,
                BatteryReadStep::FormatCharge,
            ]
        );
    }

    #[test]
    fn battery_read_plan_preserves_interval_skip_and_direct_query_timeout() {
        assert_eq!(
            battery_read_plan(false, 5_001, 1, false, Some(45_000)),
            vec![
                BatteryReadStep::ResetRuntimeValues,
                BatteryReadStep::QueryBatteryStatus { timeout_ms: 1_000 },
                BatteryReadStep::FormatCharge,
            ]
        );
        assert_eq!(
            battery_read_plan(false, 4_999, 1, false, Some(45_000)),
            vec![
                BatteryReadStep::SkipDueInterval,
                BatteryReadStep::FormatCharge
            ]
        );
        assert_eq!(
            battery_read_plan(true, 5_001, 1, false, None),
            vec![
                BatteryReadStep::ReadAcpiDischarge,
                BatteryReadStep::ResetRuntimeValues,
                BatteryReadStep::QueryBatteryStatus { timeout_ms: 1_000 },
                BatteryReadStep::ReadNativeStateForFullCapacity,
                BatteryReadStep::FormatCharge,
            ]
        );
    }

    #[test]
    fn battery_health_requires_both_capacities() {
        assert_eq!(battery_health_percent(50_000, 45_000), Some(90.0));
        assert_eq!(battery_health_percent(0, 45_000), None);
        assert_eq!(battery_health_percent(50_000, 0), None);
    }

    #[test]
    fn gpu_temperature_keeps_controller_acpi_and_amd_fallback_order() {
        assert_eq!(
            select_gpu_temperature(GpuTemperatureCandidates {
                gpu_control_celsius: Some(70.5),
                acpi_celsius: Some(80),
                amd_igpu_celsius: Some(90.0),
            }),
            Some(70.5)
        );
        assert_eq!(
            select_gpu_temperature(GpuTemperatureCandidates {
                gpu_control_celsius: Some(125.0),
                acpi_celsius: Some(80),
                amd_igpu_celsius: Some(90.0),
            }),
            Some(80.0)
        );
        assert_eq!(
            select_gpu_temperature(GpuTemperatureCandidates {
                gpu_control_celsius: None,
                acpi_celsius: Some(0),
                amd_igpu_celsius: Some(90.0),
            }),
            Some(90.0)
        );
    }

    #[test]
    fn cpu_temperature_keeps_pz13_wmi_and_acpi_fallback_rules() {
        assert_eq!(
            select_cpu_temperature(true, Some(3_000.0), Some(70.0), Some(330.0)),
            CpuTemperatureReading {
                source: CpuTemperatureSource::QualcommWmi,
                celsius: 26.85,
            }
        );
        assert_eq!(
            select_cpu_temperature(false, None, Some(70.0), Some(330.0)),
            CpuTemperatureReading {
                source: CpuTemperatureSource::Acpi,
                celsius: 70.0,
            }
        );
        assert_eq!(
            select_cpu_temperature(false, None, Some(-1.0), Some(330.0)),
            CpuTemperatureReading {
                source: CpuTemperatureSource::ThermalZone,
                celsius: 57.0,
            }
        );
        assert_eq!(
            select_cpu_temperature(true, None, None, None),
            CpuTemperatureReading {
                source: CpuTemperatureSource::Unavailable,
                celsius: -1.0,
            }
        );
    }

    #[test]
    fn gpu_usage_requires_two_samples_strictly_above_threshold() {
        assert!(is_gpu_used(Some(11), Some(12), 10));
        assert!(!is_gpu_used(Some(10), Some(12), 10));
        assert!(!is_gpu_used(Some(11), Some(10), 10));
        assert!(!is_gpu_used(None, Some(12), 10));
    }

    #[test]
    fn power_counter_selection_prefers_valid_cache_then_source_order() {
        let instances = ["CPU POWER", "RAPL_Package0_PKG"];
        assert_eq!(
            select_power_counter(Some("cpu power"), &instances),
            PowerCounterSelection::Cached("cpu power")
        );
        assert_eq!(
            select_power_counter(Some("stale"), &instances),
            PowerCounterSelection::Enumerated("RAPL_Package0_PKG")
        );
        assert_eq!(
            select_power_counter(None, &["Current Socket Power", "Apu Power"]),
            PowerCounterSelection::Enumerated("Apu Power")
        );
        assert_eq!(
            select_power_counter(Some(""), &[]),
            PowerCounterSelection::Unavailable
        );
    }

    #[test]
    fn amd_power_split_prefers_total_minus_cores() {
        assert_eq!(
            split_amd_power(AmdPowerSplitCandidates {
                initial_cpu_w: Some(20.0),
                apu_channel_w: Some(30.0),
                cpu_channel_w: Some(18.0),
                core_counter_w: Some(17.0),
                gfx_power_w: Some(4.0),
                core_power_w: None,
                asic_power_w: None,
            }),
            AmdPowerSplit {
                cpu_w: Some(18.0),
                igpu_w: Some(12.0),
            }
        );
    }

    #[test]
    fn amd_power_split_uses_sensor_fallback_when_core_split_is_unavailable() {
        assert_eq!(
            split_amd_power(AmdPowerSplitCandidates {
                initial_cpu_w: Some(10.0),
                apu_channel_w: None,
                cpu_channel_w: None,
                core_counter_w: None,
                gfx_power_w: Some(3.0),
                core_power_w: None,
                asic_power_w: Some(11.0),
            }),
            AmdPowerSplit {
                cpu_w: Some(8.0),
                igpu_w: Some(3.0),
            }
        );
    }

    #[test]
    fn cpu_power_retention_clears_after_five_empty_ticks() {
        let (value, ticks) = retain_cpu_power(Some(12.0), None, 3);
        assert_eq!((value, ticks), (Some(12.0), 4));
        let (value, ticks) = retain_cpu_power(value, None, ticks);
        assert_eq!((value, ticks), (None, 5));
        assert_eq!(retain_cpu_power(None, Some(8.0), 5), (Some(8.0), 0));
    }

    #[test]
    fn cpu_power_failure_plan_retries_twice_then_disables_source() {
        assert_eq!(
            cpu_power_failure_plan(0),
            [
                CpuPowerFailureStep::DisposeCounter,
                CpuPowerFailureStep::RetryInitialization,
            ]
        );
        assert_eq!(
            cpu_power_failure_plan(2),
            [
                CpuPowerFailureStep::DisposeCounter,
                CpuPowerFailureStep::DisableSource,
            ]
        );
        assert_eq!(
            cpu_power_failure_plan(u8::MAX),
            [
                CpuPowerFailureStep::DisposeCounter,
                CpuPowerFailureStep::DisableSource,
            ]
        );
    }

    #[test]
    fn usage_percent_is_floor_rounded_and_bounded() {
        assert_eq!(usage_percent(0, 1), Some(0));
        assert_eq!(usage_percent(1, 3), Some(33));
        assert_eq!(usage_percent(4, 3), Some(100));
        assert_eq!(usage_percent(u64::MAX, u64::MAX), Some(100));
        assert_eq!(usage_percent(1, 0), None);
    }

    #[test]
    fn cpu_usage_matches_rounded_active_time_and_clamps_invalid_deltas() {
        assert_eq!(cpu_usage_percent(Some(50), Some(100)), Some(50));
        assert_eq!(cpu_usage_percent(Some(1), Some(3)), Some(67));
        assert_eq!(cpu_usage_percent(Some(5), Some(8)), Some(38));
        assert_eq!(cpu_usage_percent(Some(0), Some(0)), Some(0));
        assert_eq!(cpu_usage_percent(Some(100), Some(50)), Some(0));
        assert_eq!(cpu_usage_percent(Some(-50), Some(50)), Some(100));
        assert_eq!(cpu_usage_percent(None, None), None);
        assert_eq!(cpu_usage_percent(Some(0), None), None);
    }

    #[test]
    fn power_conversion_rejects_nonpositive_energy_samples() {
        assert_eq!(milliwatts_to_watts(2_500.0), 2.5);
        assert_eq!(energy_sample_watts(5_000, 2), Some(2.5));
        assert_eq!(energy_sample_watts(0, 2), None);
        assert_eq!(energy_sample_watts(-1, 2), None);
        assert_eq!(energy_sample_watts(1, 0), None);
    }

    #[test]
    fn cpu_power_fallback_preserves_source_order_and_units() {
        let all = CpuPowerCandidates {
            energy_meter_mw: Some(12_500.0),
            intel_msr_w: Some(30.0),
            amd_apu_w: Some(40.0),
        };
        assert_eq!(
            select_cpu_power(all),
            Some(CpuPowerReading {
                source: CpuPowerSource::EnergyMeter,
                watts: 12.5,
            })
        );
        assert_eq!(
            select_cpu_power(CpuPowerCandidates {
                energy_meter_mw: Some(0.0),
                ..all
            })
            .unwrap()
            .source,
            CpuPowerSource::IntelMsr
        );
        assert_eq!(
            select_cpu_power(CpuPowerCandidates {
                energy_meter_mw: None,
                intel_msr_w: None,
                ..all
            })
            .unwrap()
            .source,
            CpuPowerSource::AmdApu
        );
        assert!(
            select_cpu_power(CpuPowerCandidates {
                energy_meter_mw: Some(f64::NAN),
                intel_msr_w: Some(-1.0),
                amd_apu_w: None,
            })
            .is_none()
        );
    }

    #[test]
    fn ram_usage_uses_binary_mib_and_saturates_bad_availability() {
        let usage = ram_usage(RamObservation {
            memory_load_percent: 73,
            total_physical_bytes: 8 * MIB,
            available_physical_bytes: 2 * MIB + 512,
        });
        assert_eq!(
            usage,
            RamUsage {
                percent: 73,
                used_mib: 5,
            }
        );
        assert_eq!(
            ram_usage(RamObservation {
                memory_load_percent: 0,
                total_physical_bytes: 1,
                available_physical_bytes: 2,
            })
            .used_mib,
            0
        );
    }

    #[test]
    fn energy_channel_retains_then_clears_stale_samples() {
        let mut channel = EnergyChannelState::new(100, 10);
        assert_eq!(channel.sample(110, 20), Some(0.001));
        assert_eq!(channel.sample(110, 20), Some(0.001));
        assert_eq!(channel.sample(110, 20), Some(0.001));
        assert_eq!(channel.sample(110, 20), Some(0.001));
        assert_eq!(channel.sample(110, 20), Some(0.001));
        assert_eq!(channel.sample(110, 20), None);
    }

    #[test]
    fn cpu_usage_sampler_rebaselines_after_pause_and_uses_counter_deltas() {
        let mut sampler = CpuUsageSampler::new();
        assert_eq!(sampler.sample(100, 200, 300, 1_000), None);
        assert_eq!(sampler.sample(110, 220, 320, 2_000), Some(75));
        assert_eq!(sampler.sample(120, 240, 340, 5_000), None);
        assert_eq!(sampler.sample(125, 250, 350, 6_000), Some(75));
        assert_eq!(cpu_clock_mhz(3_200.0, 87.5), Some(2_800));
        assert_eq!(cpu_clock_mhz(0.0, 100.0), None);
    }
}
