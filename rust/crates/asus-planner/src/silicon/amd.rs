//! `app/Gpu/AMD/AmdGpuControl.cs` covers adapter selection, PMLog and legacy
//! monitoring, VRAM, VariBright, SCE and FPS arguments. Layouts are from
//! `app/Gpu/AMD/AmdAdl2.cs`. Native ADL loading, calls and process handling
//! are outside this module.

pub const CACHE_MS: i64 = 500;
const MIB: i64 = 1024 * 1024;
pub const PM_LOG_BYTES: usize = 4 + 256 * 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdapterType {
    Discrete = 1,
    Integrated = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Adapter {
    pub index: i32,
    pub exist: i32,
    pub present: i32,
    pub vendor_id: i32,
    pub asic_flags_and_valids: Option<(i32, i32)>,
}

pub fn should_load_adl(no_gpu: bool, amd_igpu: bool) -> bool {
    !no_gpu || amd_igpu
}

pub fn find_adapter(count: i32, adapters: Option<&[Adapter]>, kind: AdapterType) -> Option<i32> {
    if count <= 0 {
        return None;
    }
    adapters?
        .iter()
        .take(40)
        .find(|adapter| {
            adapter.exist != 0
                && adapter.present != 0
                && adapter.vendor_id == 1002
                && adapter
                    .asic_flags_and_valids
                    .is_some_and(|(flags, valids)| flags & valids & kind as i32 != 0)
        })
        .map(|adapter| adapter.index)
}

pub fn should_refresh_log(now: i64, last_tick: i64) -> bool {
    now.wrapping_sub(last_tick) >= CACHE_MS
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Sensor {
    GraphicsClock = 1,
    EdgeTemp = 8,
    Activity = 19,
    AsicPower = 23,
    GraphicsTemp = 28,
    SocTemp = 29,
    GraphicsPower = 30,
    CpuPower = 33,
    BoardPower = 73,
}

#[derive(Clone, Copy, Debug)]
pub struct PmLog<'a>(&'a [u8; PM_LOG_BYTES]);

impl<'a> PmLog<'a> {
    pub fn decode(bytes: &'a [u8]) -> Option<Self> {
        Some(Self(bytes.get(..PM_LOG_BYTES)?.try_into().ok()?))
    }

    pub fn sensor(self, sensor: Sensor) -> Option<i32> {
        let offset = 4 + sensor as usize * 8;
        let field =
            |start| i32::from_le_bytes(self.0[start..start + 4].try_into().expect("sensor field"));
        (field(offset) != 0).then(|| field(offset + 4))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LegacySensors {
    pub temperature_c: Option<i32>,
    pub utilization_percent: Option<i32>,
    pub power_w: Option<f32>,
}

pub const LEGACY_TEMPERATURE_TYPE: i32 = 1;
pub const LEGACY_POWER_TYPE: i32 = 0;

pub fn legacy_supported(overdrive_version: Option<i32>) -> bool {
    overdrive_version.is_some_and(|version| version < 8)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LegacyRead {
    CheckOverdrive,
    Missing,
    UseCache,
    Query,
}

pub fn legacy_read(support: Option<bool>, last_tick: i64, now: i64) -> LegacyRead {
    match support {
        None => LegacyRead::CheckOverdrive,
        Some(false) => LegacyRead::Missing,
        Some(true) if !should_refresh_log(now, last_tick) => LegacyRead::UseCache,
        Some(true) => LegacyRead::Query,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LegacyMetric {
    Temperature { sensor_type: i32 },
    Activity,
    Power { power_type: i32 },
}

/// A missing entry point stops later queries and disables future legacy reads.
/// Successful values earlier in this sequence are retained for this sample.
pub const LEGACY_READ_ORDER: [LegacyMetric; 3] = [
    LegacyMetric::Temperature {
        sensor_type: LEGACY_TEMPERATURE_TYPE,
    },
    LegacyMetric::Activity,
    LegacyMetric::Power {
        power_type: LEGACY_POWER_TYPE,
    },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LegacyResult {
    Value(i32),
    Failed,
    MissingEntryPoint,
}

pub fn decode_legacy_readings(results: [LegacyResult; 3]) -> (LegacySensors, bool) {
    let mut values = [None; 3];
    for (slot, observation) in values.iter_mut().zip(results) {
        match observation {
            LegacyResult::Value(value) => *slot = Some(value),
            LegacyResult::Failed => {}
            LegacyResult::MissingEntryPoint => {
                return (legacy_sensors(values[0], values[1], values[2]), false);
            }
        }
    }
    (legacy_sensors(values[0], values[1], values[2]), true)
}

pub fn legacy_activity_from_status(bytes: &[u8]) -> Option<i32> {
    Some(i32::from_le_bytes(bytes.get(24..28)?.try_into().ok()?))
}

pub fn legacy_sensors(
    temp: Option<i32>,
    activity: Option<i32>,
    power: Option<i32>,
) -> LegacySensors {
    LegacySensors {
        temperature_c: temp
            .map(|t| if t > 1000 { t / 1000 } else { t })
            .filter(|t| (1..125).contains(t)),
        utilization_percent: activity.filter(|value| (0..=100).contains(value)),
        power_w: power
            .map(|value| value as f32 / 256.0)
            .filter(|&watts| watts > 0.0 && watts < 1000.0),
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DiscreteSensors {
    pub temperature_c: Option<i32>,
    pub utilization_percent: Option<i32>,
    pub clock_mhz: Option<i32>,
    pub power_w: Option<f32>,
}

impl DiscreteSensors {
    /// Reports which legacy fields are needed when PMLog lacks a usable value.
    pub fn legacy_needed(self) -> bool {
        self.temperature_c.is_none() || self.utilization_percent.is_none() || self.power_w.is_none()
    }
}

pub fn discrete_sensors(
    valid: bool,
    log: Option<PmLog<'_>>,
    legacy: LegacySensors,
) -> DiscreteSensors {
    if !valid {
        return DiscreteSensors::default();
    }
    let get = |sensor| log.and_then(|log| log.sensor(sensor));
    DiscreteSensors {
        temperature_c: get(Sensor::EdgeTemp).or(legacy.temperature_c),
        utilization_percent: get(Sensor::Activity).or(legacy.utilization_percent),
        clock_mhz: get(Sensor::GraphicsClock),
        power_w: [Sensor::AsicPower, Sensor::GraphicsPower, Sensor::BoardPower]
            .into_iter()
            .find_map(|sensor| get(sensor).filter(|&power| power > 0))
            .map(|power| power as f32)
            .or(legacy.power_w),
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IntegratedSensors {
    pub temperature_c: Option<i32>,
    pub utilization_percent: Option<i32>,
    pub clock_mhz: Option<i32>,
    pub graphics_power_w: Option<i32>,
    pub cpu_power_w: Option<i32>,
    pub asic_power_w: Option<i32>,
}

pub fn integrated_sensors(log: Option<PmLog<'_>>) -> IntegratedSensors {
    let get = |sensor| log.and_then(|log| log.sensor(sensor));
    IntegratedSensors {
        temperature_c: get(Sensor::EdgeTemp)
            .or_else(|| get(Sensor::GraphicsTemp))
            .or_else(|| get(Sensor::SocTemp)),
        utilization_percent: get(Sensor::Activity),
        clock_mhz: get(Sensor::GraphicsClock),
        graphics_power_w: get(Sensor::GraphicsPower),
        cpu_power_w: get(Sensor::CpuPower),
        asic_power_w: get(Sensor::AsicPower),
    }
}

pub fn integrated_power(log: Option<PmLog<'_>>) -> i32 {
    log.and_then(|log| log.sensor(Sensor::AsicPower))
        .unwrap_or(0)
}

/// ADLMemoryInfo2 begins with a signed 64-bit byte count.
pub fn decode_total_vram_bytes(bytes: &[u8]) -> Option<i64> {
    Some(i64::from_le_bytes(bytes.get(..8)?.try_into().ok()?))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemClocks {
    pub size: i32,
    pub mode: i32,
    pub level_count: i32,
    pub first_clock_raw: i32,
    pub first_voltage_raw: i32,
    pub first_enabled: i32,
}

/// ADLODNPerformanceLevels contains three header words and one declared level.
/// The caller supplies any record returned by GetGPUClocks, which ignores ADL status.
pub fn decode_system_clocks(bytes: &[u8]) -> Option<SystemClocks> {
    let field = |offset: usize| {
        Some(i32::from_le_bytes(
            bytes.get(offset..offset + 4)?.try_into().ok()?,
        ))
    };
    Some(SystemClocks {
        size: field(0)?,
        mode: field(4)?,
        level_count: field(8)?,
        first_clock_raw: field(12)?,
        first_voltage_raw: field(16)?,
        first_enabled: field(20)?,
    })
}

pub fn vram_adapter(discrete: Option<i32>, integrated: Option<i32>) -> Option<i32> {
    discrete.or(integrated)
}

/// Return the new total cache and the reading. A successful total is cached
/// even when the subsequent dedicated-usage query fails.
pub fn vram_info(
    adapter: Option<i32>,
    cached_total_mib: i64,
    total_bytes: Option<i64>,
    used_mib: Option<i32>,
) -> (i64, Option<(i64, i64)>) {
    if adapter.is_none() {
        return (cached_total_mib, None);
    }
    let total_mib = if cached_total_mib > 0 {
        cached_total_mib
    } else {
        let Some(bytes) = total_bytes else {
            return (cached_total_mib, None);
        };
        bytes / MIB
    };
    (
        total_mib,
        used_mib
            .filter(|_| total_mib > 0)
            .map(|used| (i64::from(used), total_mib)),
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SceDisplay {
    Unknown,
    Unsupported,
    Index(i32),
}

pub fn sce_display(displays: Option<&[(i32, i32, bool)]>) -> SceDisplay {
    let Some(displays) = displays else {
        return SceDisplay::Unknown;
    };
    displays
        .iter()
        .find(|&&(_, flags, state_ok)| flags & 1 != 0 && state_ok)
        .map_or(SceDisplay::Unsupported, |&(index, _, _)| {
            if index == -1 {
                SceDisplay::Unsupported
            } else {
                SceDisplay::Index(index)
            }
        })
}

pub fn oled_optimization_enabled(state: Option<i32>) -> bool {
    state.is_some_and(|state| state > 1)
}

pub fn disable_oled_optimization(display: SceDisplay, adapter: i32) -> Option<(i32, i32, i32)> {
    match display {
        SceDisplay::Index(index) if index != -1 => Some((adapter, index, 1)),
        _ => None,
    }
}

pub fn vari_bright_args(
    context_valid: bool,
    integrated: Option<i32>,
    enabled: i32,
) -> Option<(i32, i32)> {
    (context_valid.then_some(integrated).flatten()).map(|index| (index, enabled))
}

pub fn vari_bright_status(caps: Option<(i32, i32)>) -> (bool, i32, i32) {
    caps.map_or((false, -1, -1), |(supported, enabled)| {
        (true, supported, enabled)
    })
}

pub const FPS_FRAME_METRICS_TYPE: i32 = 0;

/// ADLFPSSettingsInput, with default zero Size and all six reserved words zero.
pub fn fps_settings(limit: i32) -> [u8; 40] {
    let mut bytes = [0; 40];
    bytes[4..8].copy_from_slice(&1_i32.to_le_bytes());
    bytes[8..12].copy_from_slice(&limit.to_le_bytes());
    bytes[12..16].copy_from_slice(&limit.to_le_bytes());
    bytes
}

pub fn fps_limit(bytes: Option<&[u8]>) -> i32 {
    bytes
        .and_then(|bytes| bytes.get(12..16))
        .map_or(-1, |field| {
            i32::from_le_bytes(field.try_into().expect("AC FPS field"))
        })
}

pub fn fps_set_result(status: Option<i32>) -> i32 {
    status.map_or(-1, |status| i32::from(status == 0))
}

pub fn fps_value(value: Option<f32>) -> f32 {
    value.unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adapter_flags_vendor_and_sce_first_match() {
        let base = Adapter {
            index: 5,
            exist: 1,
            present: 1,
            vendor_id: 1002,
            asic_flags_and_valids: Some((3, 3)),
        };
        let adapters = [
            Adapter {
                index: 1,
                vendor_id: 0x1002,
                ..base
            },
            Adapter {
                index: 2,
                asic_flags_and_valids: Some((3, 2)),
                ..base
            },
            Adapter {
                index: 3,
                present: 0,
                ..base
            },
            base,
        ];
        assert_eq!(
            find_adapter(4, Some(&adapters), AdapterType::Discrete),
            Some(5)
        );
        assert_eq!(
            find_adapter(4, Some(&adapters), AdapterType::Integrated),
            Some(2)
        );
        assert_eq!(
            find_adapter(0, Some(&adapters), AdapterType::Integrated),
            None
        );
        assert!(!should_load_adl(true, false));
        assert!(should_load_adl(true, true));
        assert_eq!(sce_display(None), SceDisplay::Unknown);
        assert_eq!(
            sce_display(Some(&[(4, 2, true), (6, 1, false)])),
            SceDisplay::Unsupported
        );
        assert_eq!(
            sce_display(Some(&[
                (4, 2, true),
                (6, 1, false),
                (7, 3, true),
                (8, 1, true)
            ])),
            SceDisplay::Index(7)
        );
        assert_eq!(
            disable_oled_optimization(SceDisplay::Index(7), 3),
            Some((3, 7, 1))
        );
        assert!(!oled_optimization_enabled(Some(1)));
        assert!(oled_optimization_enabled(Some(2)));
        assert_eq!(vari_bright_args(true, Some(8), 4), Some((8, 4)));
        assert_eq!(vari_bright_status(None), (false, -1, -1));
    }

    #[test]
    fn pm_log_signed_fields_priority_and_legacy_bounds() {
        let mut bytes = [0; 2052];
        bytes[12..20].copy_from_slice(&[1, 0, 0, 0, 0x70, 0x08, 0, 0]);
        bytes[68..76].copy_from_slice(&[0, 0, 0, 0, 99, 0, 0, 0]);
        bytes[156..164].copy_from_slice(&[1, 0, 0, 0, 0, 0, 0, 0]);
        bytes[188..196].copy_from_slice(&[1, 0, 0, 0, 0xff, 0xff, 0xff, 0xff]);
        bytes[228..236].copy_from_slice(&[1, 0, 0, 0, 54, 0, 0, 0]);
        bytes[236..244].copy_from_slice(&[1, 0, 0, 0, 60, 0, 0, 0]);
        bytes[244..252].copy_from_slice(&[1, 0, 0, 0, 38, 0, 0, 0]);
        bytes[588..596].copy_from_slice(&[1, 0, 0, 0, 63, 0, 0, 0]);
        let log = PmLog::decode(&bytes);
        let legacy = legacy_sensors(Some(71099), Some(100), Some(6400));
        assert_eq!(
            legacy,
            LegacySensors {
                temperature_c: Some(71),
                utilization_percent: Some(100),
                power_w: Some(25.0)
            }
        );
        assert_eq!(
            discrete_sensors(true, log, legacy),
            DiscreteSensors {
                temperature_c: Some(71),
                utilization_percent: Some(0),
                clock_mhz: Some(2160),
                power_w: Some(38.0),
            }
        );
        assert_eq!(
            integrated_sensors(log),
            IntegratedSensors {
                temperature_c: Some(54),
                utilization_percent: Some(0),
                clock_mhz: Some(2160),
                graphics_power_w: Some(38),
                cpu_power_w: None,
                asic_power_w: Some(-1),
            }
        );
        assert_eq!(integrated_power(None), 0);
        assert_eq!(
            legacy_sensors(Some(125000), Some(101), Some(256000)),
            LegacySensors::default()
        );
        assert_eq!(
            legacy_sensors(Some(1000), Some(0), Some(1)),
            LegacySensors {
                temperature_c: None,
                utilization_percent: Some(0),
                power_w: Some(0.00390625),
            }
        );
        assert!(legacy_supported(Some(7)));
        assert!(!legacy_supported(Some(8)));
        assert!(!should_refresh_log(499, 0));
        assert!(should_refresh_log(500, 0));
        assert!(PmLog::decode(&bytes[..2051]).is_none());
        assert!(discrete_sensors(true, None, LegacySensors::default()).legacy_needed());
    }

    #[test]
    fn partial_legacy_read_and_system_clocks_layout() {
        assert_eq!(legacy_read(None, 0, 0), LegacyRead::CheckOverdrive);
        assert_eq!(legacy_read(Some(false), 0, 999), LegacyRead::Missing);
        assert_eq!(legacy_read(Some(true), 4, 503), LegacyRead::UseCache);
        assert_eq!(legacy_read(Some(true), 4, 504), LegacyRead::Query);
        assert_eq!(
            decode_legacy_readings([
                LegacyResult::Value(42000),
                LegacyResult::MissingEntryPoint,
                LegacyResult::Value(256),
            ]),
            (
                LegacySensors {
                    temperature_c: Some(42),
                    utilization_percent: None,
                    power_w: None
                },
                false
            )
        );
        assert_eq!(
            decode_legacy_readings([
                LegacyResult::Failed,
                LegacyResult::Value(22),
                LegacyResult::Value(512),
            ]),
            (
                LegacySensors {
                    temperature_c: None,
                    utilization_percent: Some(22),
                    power_w: Some(2.0)
                },
                true
            )
        );
        assert_eq!(
            decode_total_vram_bytes(&[0, 0, 0x80, 0, 0, 0, 0, 0]),
            Some(8388608)
        );
        assert_eq!(
            decode_system_clocks(&[
                24, 0, 0, 0, 2, 0, 0, 0, 1, 0, 0, 0, 0xd0, 0xfb, 1, 0, 0x84, 3, 0, 0, 1, 0, 0, 0,
            ]),
            Some(SystemClocks {
                size: 24,
                mode: 2,
                level_count: 1,
                first_clock_raw: 130000,
                first_voltage_raw: 900,
                first_enabled: 1
            })
        );
    }

    #[test]
    fn vram_cache_and_fps_layout() {
        assert_eq!(vram_adapter(None, Some(3)), Some(3));
        assert_eq!(vram_info(Some(3), 0, Some(8_389_631), None), (8, None));
        assert_eq!(vram_info(Some(5), 8, Some(1), Some(2)), (8, Some((2, 8))));
        assert_eq!(vram_info(Some(5), 0, Some(1048575), Some(2)), (0, None));
        assert_eq!(
            fps_settings(300),
            [
                0, 0, 0, 0, 1, 0, 0, 0, 44, 1, 0, 0, 44, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            ]
        );
        assert_eq!(
            fps_limit(Some(&[36, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 90, 0, 0, 0])),
            90
        );
        assert_eq!(fps_limit(None), -1);
        assert_eq!(fps_set_result(None), -1);
        assert_eq!(fps_set_result(Some(9)), 0);
        assert_eq!(fps_set_result(Some(0)), 1);
    }
}
