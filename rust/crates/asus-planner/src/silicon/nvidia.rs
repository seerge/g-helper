//! `app/Gpu/NVidia/NvidiaGpuControl.cs` covers GetGpuState, ShouldRefresh,
//! monitoring and clock planning. `NvmlHelper.cs` supplies units and limits,
//! and `NvidiaSmi.cs` supplies maximum power parsing and model defaults.
//! The NVAPI wrapper owns the native layout of its clock structures. Only
//! arguments visible in the fixed source are represented here.

pub const STATE_CACHE_MS: i64 = 500;
pub const TEMPERATURE_WAIT_MS: u64 = 500;
pub const NVML_GPU_INDEX: u32 = 0;
pub const NVML_GPU_TEMPERATURE_SENSOR: u32 = 0;
pub const MAX_CLOCK_MHZ: i32 = 3000;

pub fn first_laptop_gpu(system_is_laptop: Option<&[bool]>) -> Option<usize> {
    system_is_laptop?.iter().position(|&laptop| laptop)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GpuState {
    Active,
    Asleep,
    Off,
}

pub fn classify_gpu_state(observation: Result<(), &str>) -> GpuState {
    match observation {
        Ok(()) => GpuState::Active,
        Err("NVAPI_GPU_NOT_POWERED") => GpuState::Asleep,
        Err(_) => GpuState::Off,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StateRead {
    Use(GpuState),
    Query,
}

pub fn gpu_state_read(valid: bool, cached: GpuState, last_tick: i64, now: i64) -> StateRead {
    if !valid {
        StateRead::Use(GpuState::Off)
    } else if now.wrapping_sub(last_tick) < STATE_CACHE_MS {
        StateRead::Use(cached)
    } else {
        StateRead::Query
    }
}

pub fn read_gpu_temperature(sensors: Option<&[(bool, i32)]>) -> Option<i32> {
    sensors?
        .iter()
        .find(|&&(is_gpu, _)| is_gpu)
        .map(|&(_, temp)| temp)
}

pub fn asleep_refresh_due(last_temp: Option<i32>, last_tick: i32, now: i32, cpu_temp: f32) -> bool {
    let Some(last_temp) = last_temp else {
        return true;
    };
    let delta = last_temp as f32 - cpu_temp;
    if delta < 5.0 {
        return false;
    }
    let position = ((delta - 5.0) / 15.0).clamp(0.0, 1.0);
    let interval = (120_000.0 - position * 115_000.0) as i32;
    now > last_tick.wrapping_add(interval)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TemperaturePlan {
    pub begin_read: bool,
    pub wait_ms: Option<u64>,
    pub cached_celsius: Option<i32>,
}

pub fn temperature_plan(
    valid: bool,
    state: GpuState,
    task_completed: Option<bool>,
    last_temp: Option<i32>,
    last_tick: i32,
    now: i32,
    cpu_temp: f32,
) -> TemperaturePlan {
    if !valid || state == GpuState::Off {
        return TemperaturePlan {
            begin_read: false,
            wait_ms: None,
            cached_celsius: None,
        };
    }
    let begin_read = task_completed.unwrap_or(true)
        && (state == GpuState::Active || asleep_refresh_due(last_temp, last_tick, now, cpu_temp));
    TemperaturePlan {
        begin_read,
        wait_ms: (begin_read || task_completed.is_some()).then_some(TEMPERATURE_WAIT_MS),
        cached_celsius: last_temp,
    }
}

pub fn retain_temperature(
    cached: (Option<i32>, i32),
    observed: Option<i32>,
    tick: i32,
) -> (Option<i32>, i32) {
    observed.map_or(cached, |temp| (Some(temp), tick))
}

pub fn gpu_use(valid: bool, state: GpuState, percent: Option<u32>) -> Option<i32> {
    percent
        .filter(|_| valid && state == GpuState::Active)
        .map(|value| value as i32)
}

pub fn gpu_clock_mhz(valid: bool, state: GpuState, graphics_khz: Option<u32>) -> Option<i32> {
    graphics_khz
        .filter(|_| valid && state == GpuState::Active)
        .map(|khz| (khz / 1000) as i32)
}

pub fn nvml_interval_ms(seconds: i32) -> i64 {
    i64::from(seconds.wrapping_mul(1000))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PowerRead {
    Missing,
    ShutdownNvml,
    Value(Option<f32>),
    ReadNvmlThenShutdown,
}

pub fn gpu_power_read(
    valid: bool,
    state: GpuState,
    cached: Option<f32>,
    last_tick: i64,
    now: i64,
    interval: i64,
) -> PowerRead {
    if !valid {
        return PowerRead::Missing;
    }
    match state {
        GpuState::Off => PowerRead::ShutdownNvml,
        GpuState::Asleep => PowerRead::Value(Some(0.0)),
        GpuState::Active if now.wrapping_sub(last_tick) < interval => PowerRead::Value(cached),
        GpuState::Active => PowerRead::ReadNvmlThenShutdown,
    }
}

pub fn nvml_temperature(raw: Option<u32>) -> Option<i32> {
    raw.map(|value| value as i32)
}

pub fn nvml_power_w(raw_mw: Option<u32>) -> Option<f32> {
    raw_mw
        .filter(|&mw| mw <= 200_000)
        .map(|mw| mw as f32 / 1000.0)
}

pub fn gpu_power_value(raw_mw: Option<u32>) -> f32 {
    nvml_power_w(raw_mw).unwrap_or(0.0)
}

pub type VramMiB = (i64, i64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryRead {
    Value(Option<VramMiB>),
    ReadNvmlThenShutdown,
}

pub fn vram_read(
    valid: bool,
    state: GpuState,
    cached: Option<VramMiB>,
    last_tick: i64,
    now: i64,
    interval: i64,
) -> MemoryRead {
    if !valid || state != GpuState::Active {
        MemoryRead::Value(None)
    } else if now.wrapping_sub(last_tick) < interval {
        MemoryRead::Value(cached)
    } else {
        MemoryRead::ReadNvmlThenShutdown
    }
}

/// nvmlMemory_t contains total, free, and used bytes in that order.
pub fn decode_nvml_memory(bytes: &[u8]) -> Option<VramMiB> {
    let total = u64::from_le_bytes(bytes.get(0..8)?.try_into().ok()?);
    let used = u64::from_le_bytes(bytes.get(16..24)?.try_into().ok()?);
    (total != 0).then_some(((used / 1_048_576) as i64, (total / 1_048_576) as i64))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OffsetConfig {
    pub min_core: Option<i32>,
    pub max_core: Option<i32>,
    pub min_memory: Option<i32>,
    pub max_memory: Option<i32>,
    pub min_clock: Option<i32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClockBounds {
    pub min_core: i32,
    pub max_core: i32,
    pub min_memory: i32,
    pub max_memory: i32,
    pub min_clock: i32,
}

impl ClockBounds {
    pub fn from_config(config: OffsetConfig) -> Self {
        Self {
            min_core: config.min_core.unwrap_or(-250),
            max_core: config.max_core.unwrap_or(250),
            min_memory: config.min_memory.unwrap_or(-500),
            max_memory: config.max_memory.unwrap_or(500),
            min_clock: config.min_clock.unwrap_or(400),
        }
    }

    /// The upstream maxima are static. Pass existing bounds to preserve them
    /// across initializations, including initializations for unmatched names.
    pub fn for_gpu(mut self, name: Option<&str>, config: OffsetConfig) -> Self {
        if let Some(name) = name {
            if ["5080", "5090"].iter().any(|model| name.contains(model)) {
                self.max_core = config.max_core.unwrap_or(400);
                self.max_memory = config.max_memory.unwrap_or(1000);
            }
            if ["5070 Ti", "4080", "4090"]
                .iter()
                .any(|model| name.contains(model))
            {
                self.max_core = config.max_core.unwrap_or(300);
            }
        }
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClockReading {
    pub offsets_mhz: (i32, i32),
    pub offset_supported: bool,
    pub successful: bool,
}

/// The core and memory fields come from P0 array positions 0 and 1.
/// A later voltage-read failure clears offsets but preserves the range update.
pub fn decode_clock_offsets(
    previous_support: bool,
    delta_khz: Option<(i32, i32)>,
    core_range_khz: Option<(i32, i32)>,
    voltage_read_ok: bool,
) -> ClockReading {
    let range = delta_khz.and(core_range_khz);
    let offset_supported = range.map_or(previous_support, |(min, max)| max > min);
    let offsets = delta_khz.filter(|_| range.is_some() && voltage_read_ok);
    ClockReading {
        offsets_mhz: offsets.map_or((0, 0), |(core, mem)| (core / 1000, mem / 1000)),
        offset_supported,
        successful: offsets.is_some(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClockDomain {
    Graphics,
    Memory,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClockOffset {
    pub domain: ClockDomain,
    pub delta_khz: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct P0OffsetRequest {
    pub clocks: [ClockOffset; 2],
    pub voltage_count: u32,
}

/// SetClocks only reads back offsets after the input range check.
pub fn offsets_in_bounds(bounds: ClockBounds, core: i32, memory: i32) -> bool {
    (bounds.min_core..=bounds.max_core).contains(&core)
        && (bounds.min_memory..=bounds.max_memory).contains(&memory)
}

pub fn plan_clock_offsets(
    bounds: ClockBounds,
    core_mhz: i32,
    memory_mhz: i32,
    current_mhz: Option<(i32, i32)>,
) -> Option<P0OffsetRequest> {
    if !offsets_in_bounds(bounds, core_mhz, memory_mhz) {
        return None;
    }
    let (core, memory) = current_mhz.unwrap_or((0, 0));
    if core_mhz.abs_diff(core) < 5 && memory_mhz.abs_diff(memory) < 5 {
        return None;
    }
    Some(P0OffsetRequest {
        clocks: [
            ClockOffset {
                domain: ClockDomain::Graphics,
                delta_khz: core_mhz.wrapping_mul(1000),
            },
            ClockOffset {
                domain: ClockDomain::Memory,
                delta_khz: memory_mhz.wrapping_mul(1000),
            },
        ],
        voltage_count: 0,
    })
}

pub fn decode_clock_limit(first_lock_microvolts: Option<u32>) -> i32 {
    first_lock_microvolts.map_or(-1, |raw| raw as i32 / 1000)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClockLimitChange {
    Unchanged,
    Lock { min_mhz: i32, max_mhz: i32 },
    Reset,
}

pub fn plan_clock_limit(
    bounds: ClockBounds,
    requested_mhz: i32,
    current_mhz: i32,
) -> ClockLimitChange {
    let clock = if (bounds.min_clock..MAX_CLOCK_MHZ).contains(&requested_mhz) {
        requested_mhz
    } else {
        0
    };
    if current_mhz == clock {
        ClockLimitChange::Unchanged
    } else if clock > 0 {
        ClockLimitChange::Lock {
            min_mhz: 0,
            max_mhz: clock,
        }
    } else {
        ClockLimitChange::Reset
    }
}

pub fn default_max_gpu_power(model: &str) -> i32 {
    let model = model.to_ascii_uppercase();
    if model.contains("GU605") || model.contains("GA605") {
        125
    } else if model.contains("GA403") {
        90
    } else if model.contains("FA607") {
        140
    } else {
        175
    }
}

/// The decimal and thousands separators come from the caller's number culture.
/// The literal replacements happen before parsing regardless of that culture.
pub fn max_gpu_power(model: &str, output: &str, decimal: char, thousands: Option<char>) -> i32 {
    let normalized = output.trim().replace(".00", "").replace(",00", "");
    let mut number = String::new();
    let mut integer = true;
    let mut has_digit = false;
    for (index, ch) in normalized.chars().enumerate() {
        if ch == decimal && integer {
            integer = false;
            number.push('.');
        } else if integer && has_digit && Some(ch) == thousands {
            continue;
        } else {
            if ch.is_ascii_digit() {
                has_digit = true;
            }
            if matches!(ch, 'e' | 'E') {
                integer = false;
            }
            if !ch.is_ascii_digit() && !matches!(ch, '+' | '-' | 'e' | 'E') {
                return default_max_gpu_power(model);
            }
            if index == 0 && !ch.is_ascii_digit() && !matches!(ch, '+' | '-') {
                return default_max_gpu_power(model);
            }
            number.push(ch);
        }
    }
    number
        .parse::<f32>()
        .ok()
        .map(|value| value as i32)
        .filter(|value| (50..=175).contains(value))
        .unwrap_or_else(|| default_max_gpu_power(model))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONFIG: OffsetConfig = OffsetConfig {
        min_core: None,
        max_core: None,
        min_memory: None,
        max_memory: None,
        min_clock: None,
    };

    #[test]
    fn temperature_sleep_strict_boundaries_and_task_state() {
        assert_eq!(first_laptop_gpu(Some(&[false, true, true])), Some(1));
        assert_eq!(
            classify_gpu_state(Err("NVAPI_GPU_NOT_POWERED")),
            GpuState::Asleep
        );
        assert_eq!(
            classify_gpu_state(Err("NVAPI_GPU_NOT_POWERED ")),
            GpuState::Off
        );
        assert_eq!(
            gpu_state_read(true, GpuState::Asleep, 0, 499),
            StateRead::Use(GpuState::Asleep)
        );
        assert_eq!(
            gpu_state_read(true, GpuState::Asleep, 0, 500),
            StateRead::Query
        );
        assert_eq!(
            read_gpu_temperature(Some(&[(false, 80), (true, 42), (true, 43)])),
            Some(42)
        );
        assert!(!asleep_refresh_due(Some(60), 1000, 999999, 55.1));
        assert!(!asleep_refresh_due(Some(60), 1000, 121000, 55.0));
        assert!(asleep_refresh_due(Some(60), 1000, 121001, 55.0));
        assert!(!asleep_refresh_due(Some(60), 1000, 82666, 50.0));
        assert!(asleep_refresh_due(Some(60), 1000, 82667, 50.0));
        assert!(!asleep_refresh_due(Some(60), 1000, 6000, 39.0));
        assert!(asleep_refresh_due(Some(60), 1000, 6001, 39.0));
        assert_eq!(
            temperature_plan(true, GpuState::Asleep, None, None, 0, 0, 90.),
            TemperaturePlan {
                begin_read: true,
                wait_ms: Some(500),
                cached_celsius: None,
            }
        );
        assert_eq!(
            temperature_plan(true, GpuState::Active, Some(false), Some(55), 0, 0, 90.),
            TemperaturePlan {
                begin_read: false,
                wait_ms: Some(500),
                cached_celsius: Some(55),
            }
        );
        assert_eq!(retain_temperature((Some(55), 11), None, 21), (Some(55), 11));
    }

    #[test]
    fn nvml_layout_power_cutoff_and_cache_fallbacks() {
        assert_eq!(gpu_use(true, GpuState::Asleep, Some(10)), None);
        assert_eq!(
            gpu_clock_mhz(true, GpuState::Active, Some(1_249_999)),
            Some(1249)
        );
        assert_eq!(nvml_interval_ms(2), 2000);
        assert_eq!(nvml_power_w(Some(200000)), Some(200.));
        assert_eq!(nvml_power_w(Some(200001)), None);
        assert_eq!(gpu_power_value(None), 0.);
        assert_eq!(
            gpu_power_read(true, GpuState::Off, Some(12.), 0, 0, 2),
            PowerRead::ShutdownNvml
        );
        assert_eq!(
            gpu_power_read(true, GpuState::Asleep, Some(12.), 0, 0, 2),
            PowerRead::Value(Some(0.))
        );
        assert_eq!(
            gpu_power_read(true, GpuState::Active, None, 10, 11, 2),
            PowerRead::Value(None)
        );
        assert_eq!(
            gpu_power_read(true, GpuState::Active, None, 10, 12, 2),
            PowerRead::ReadNvmlThenShutdown
        );
        assert_eq!(
            vram_read(true, GpuState::Asleep, Some((1, 4)), 0, 0, 2),
            MemoryRead::Value(None)
        );
        assert_eq!(
            vram_read(true, GpuState::Active, Some((1, 4)), 0, 2, 2),
            MemoryRead::ReadNvmlThenShutdown
        );
        let bytes = [
            1, 0, 0x80, 0, 0, 0, 0, 0, 0, 0, 0x60, 0, 0, 0, 0, 0, 0xff, 0xff, 0x2f, 0, 0, 0, 0, 0,
        ];
        assert_eq!(decode_nvml_memory(&bytes), Some((2, 8)));
        assert_eq!(decode_nvml_memory(&bytes[..23]), None);
        assert_eq!(decode_nvml_memory(&[0; 24]), None);
    }

    #[test]
    fn clock_threshold_models_and_offset_encoding() {
        let defaults = ClockBounds::from_config(CONFIG);
        assert_eq!(
            defaults,
            ClockBounds {
                min_core: -250,
                max_core: 250,
                min_memory: -500,
                max_memory: 500,
                min_clock: 400
            }
        );
        let high = defaults.for_gpu(Some("RTX 5090 / RTX 4090"), CONFIG);
        assert_eq!((high.max_core, high.max_memory), (300, 1000));
        let overridden = OffsetConfig {
            max_core: Some(225),
            ..CONFIG
        };
        assert_eq!(defaults.for_gpu(Some("RTX 5080"), overridden).max_core, 225);
        assert_eq!(
            decode_clock_offsets(true, Some((-1999, 2999)), Some((0, 0)), true),
            ClockReading {
                offsets_mhz: (-1, 2),
                offset_supported: false,
                successful: true,
            }
        );
        assert_eq!(
            decode_clock_offsets(false, Some((1000, 2000)), Some((-1, 3)), false),
            ClockReading {
                offsets_mhz: (0, 0),
                offset_supported: true,
                successful: false,
            }
        );
        assert_eq!(plan_clock_offsets(defaults, -4, 4, None), None);
        assert_eq!(plan_clock_offsets(defaults, 250, 501, None), None);
        assert_eq!(
            plan_clock_offsets(defaults, -5, 4, None),
            Some(P0OffsetRequest {
                clocks: [
                    ClockOffset {
                        domain: ClockDomain::Graphics,
                        delta_khz: -5000
                    },
                    ClockOffset {
                        domain: ClockDomain::Memory,
                        delta_khz: 4000
                    }
                ],
                voltage_count: 0,
            })
        );
        assert_eq!(decode_clock_limit(Some(2_999_999)), 2999);
        assert_eq!(decode_clock_limit(None), -1);
        assert_eq!(plan_clock_limit(defaults, 399, -1), ClockLimitChange::Reset);
        assert_eq!(
            plan_clock_limit(defaults, 400, 0),
            ClockLimitChange::Lock {
                min_mhz: 0,
                max_mhz: 400
            }
        );
        assert_eq!(
            plan_clock_limit(defaults, 2999, 2999),
            ClockLimitChange::Unchanged
        );
        assert_eq!(
            plan_clock_limit(defaults, 3000, 0),
            ClockLimitChange::Unchanged
        );
    }

    #[test]
    fn smi_parsing_and_default_models() {
        assert_eq!(max_gpu_power("ga403", " 175.99\r\n", '.', Some(',')), 175);
        assert_eq!(max_gpu_power("FA607", "125,00", ',', Some('.')), 125);
        assert_eq!(max_gpu_power("unknown", "50.99", '.', Some(',')), 50);
        assert_eq!(max_gpu_power("ga403", "49.99", '.', Some(',')), 90);
        assert_eq!(max_gpu_power("GA403", "176", '.', Some(',')), 90);
        assert_eq!(max_gpu_power("ga605", "150\n125", '.', Some(',')), 125);
        assert_eq!(max_gpu_power("FA607", "N/A", '.', None), 140);
        assert_eq!(max_gpu_power("other", "", '.', None), 175);
        assert_eq!(default_max_gpu_power("ga403 GU605"), 125);
    }
}
