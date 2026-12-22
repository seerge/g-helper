//! `ReadDesignCapacity`、`RefreshBatteryHealth`、`GetCPUTemp` 节流与
//! `GetCPUTempWMI` 的 WMI 查询字符串、取值规则和缓存条件。

use crate::telemetry::battery_health_percent;

/// 两个 WMI 查询共用的命名空间。
pub const WMI_NAMESPACE: &str = r"root\WMI";
pub const DESIGN_CAPACITY_QUERY: &str = "SELECT DesignedCapacity FROM BatteryStaticData";
pub const DESIGN_CAPACITY_PROPERTY: &str = "DesignedCapacity";

/// `designCapacity > 0` 时跳过查询；null 与 0 都会重新查询。
pub fn design_capacity_read_due(current: Option<u32>) -> bool {
    !current.is_some_and(|value| value > 0)
}

/// 复现 `ReadDesignCapacity` 的赋值规则。
///
/// `rows` 为 `None` 表示查询抛异常（被吞掉，值不变）。每行的 `None` 表示属性
/// 为 null：`Convert.ToDecimal(null)` 返回 0。多行时最后一行生效，没有行时保持原值。
pub fn apply_design_capacity_rows(
    current: Option<u32>,
    rows: Option<&[Option<u32>]>,
) -> Option<u32> {
    if !design_capacity_read_due(current) {
        return current;
    }
    let Some(rows) = rows else {
        return current;
    };
    rows.iter()
        .fold(current, |_, value| Some(value.unwrap_or(0)))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BatteryHealthRead {
    ReadDesignCapacity,
    ReadBatteryState,
}

/// `RefreshBatteryHealth` 的前置读取：设计容量为 null 才读；满充容量为 null 或 0 才读。
pub fn battery_health_refresh_reads(
    design_capacity: Option<u32>,
    full_capacity: Option<u32>,
) -> Vec<BatteryHealthRead> {
    let mut reads = Vec::new();
    if design_capacity.is_none() {
        reads.push(BatteryHealthRead::ReadDesignCapacity);
    }
    if full_capacity.is_none_or(|value| value == 0) {
        reads.push(BatteryHealthRead::ReadBatteryState);
    }
    reads
}

/// 无法计算时 `batteryHealth` 的哨兵值。
pub const BATTERY_HEALTH_UNKNOWN: f64 = -1.0;

/// 读取完成后的健康度：任一容量为 null 或 0 时为 -1，否则为 full / design * 100。
pub fn battery_health_value(design_capacity: Option<u32>, full_capacity: Option<u32>) -> f64 {
    match (design_capacity, full_capacity) {
        (Some(design), Some(full)) => {
            battery_health_percent(design, full).unwrap_or(BATTERY_HEALTH_UNKNOWN)
        }
        _ => BATTERY_HEALTH_UNKNOWN,
    }
}

/// `GetCPUTemp` 两次实际读取之间的最短秒数。
pub const CPU_TEMP_THROTTLE_SECONDS: u64 = 2;

/// `GetCPUTemp` 的 `lastUpdate`（Unix 秒，初值 0）。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CpuTempThrottle {
    last_update_s: i64,
}

impl CpuTempThrottle {
    pub const fn new() -> Self {
        Self { last_update_s: 0 }
    }

    /// `|now - lastUpdate| < 2` 时返回 `false`，调用方应直接返回缓存的 `cpuTemp`；
    /// 否则记录本次时间并返回 `true`。
    pub fn should_read(&mut self, now_s: i64) -> bool {
        if now_s.abs_diff(self.last_update_s) < CPU_TEMP_THROTTLE_SECONDS {
            return false;
        }
        self.last_update_s = now_s;
        true
    }
}

/// ACPI 温度无效时回退的性能计数器（类别、计数器、实例、只读）。
pub const THERMAL_ZONE_CATEGORY: &str = "Thermal Zone Information";
pub const THERMAL_ZONE_COUNTER: &str = "Temperature";
pub const THERMAL_ZONE_INSTANCE: &str = r"\_TZ.THRM";

/// PZ13（高通）CPU 温度查询。C# 用的是逐字字符串，所以 WQL 里保留双反斜杠转义。
pub const PZ13_THERMAL_QUERY: &str = r"SELECT CurrentTemperature FROM MSAcpi_ThermalZoneTemperature WHERE InstanceName = 'ACPI\\QCOM0C5A\\1_0'";
pub const PZ13_THERMAL_PROPERTY: &str = "CurrentTemperature";
/// `GetCPUTempWMI` 失败或无结果时的返回值。
pub const PZ13_TEMPERATURE_UNAVAILABLE: f64 = -1.0;

/// 复现 `GetCPUTempWMI`：只取第一行；`None` 表示无结果或异常。
/// 行内 `None` 表示属性为 null，`Convert.ToDouble(null)` 为 0。
/// 单位是十分之一开尔文，换算为 `t / 10 - 273.15`。
pub fn pz13_cpu_temperature(first_row: Option<Option<f64>>) -> f64 {
    match first_row {
        Some(value) => value.unwrap_or(0.0) / 10.0 - 273.15,
        None => PZ13_TEMPERATURE_UNAVAILABLE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn design_capacity_query_strings_match_source() {
        assert_eq!(WMI_NAMESPACE, "root\\WMI");
        assert_eq!(
            DESIGN_CAPACITY_QUERY,
            "SELECT DesignedCapacity FROM BatteryStaticData"
        );
        assert_eq!(DESIGN_CAPACITY_PROPERTY, "DesignedCapacity");
    }

    #[test]
    fn design_capacity_skips_when_cached_and_last_row_wins() {
        assert!(design_capacity_read_due(None));
        assert!(design_capacity_read_due(Some(0)));
        assert!(!design_capacity_read_due(Some(1)));

        let rows = [Some(50_000), Some(60_000)];
        assert_eq!(apply_design_capacity_rows(None, Some(&rows)), Some(60_000));
        assert_eq!(
            apply_design_capacity_rows(Some(70_000), Some(&rows)),
            Some(70_000)
        );
        assert_eq!(
            apply_design_capacity_rows(Some(0), Some(&rows)),
            Some(60_000)
        );
        // null 属性转为 0；无结果或异常保持原值。
        assert_eq!(
            apply_design_capacity_rows(None, Some(&[Some(1), None])),
            Some(0)
        );
        assert_eq!(apply_design_capacity_rows(None, Some(&[])), None);
        assert_eq!(apply_design_capacity_rows(Some(0), None), Some(0));
    }

    #[test]
    fn battery_health_refresh_reads_and_sentinel_match_source() {
        assert_eq!(
            battery_health_refresh_reads(None, None),
            [
                BatteryHealthRead::ReadDesignCapacity,
                BatteryHealthRead::ReadBatteryState
            ]
        );
        assert_eq!(
            battery_health_refresh_reads(Some(0), Some(0)),
            [BatteryHealthRead::ReadBatteryState]
        );
        assert!(battery_health_refresh_reads(Some(0), Some(1)).is_empty());

        assert_eq!(battery_health_value(None, Some(1)), -1.0);
        assert_eq!(battery_health_value(Some(1), None), -1.0);
        assert_eq!(battery_health_value(Some(0), Some(1)), -1.0);
        assert_eq!(battery_health_value(Some(1), Some(0)), -1.0);
        assert_eq!(battery_health_value(Some(80_000), Some(60_000)), 75.0);
    }

    #[test]
    fn cpu_temp_throttle_returns_cached_value_within_two_seconds() {
        let mut throttle = CpuTempThrottle::new();
        assert!(!throttle.should_read(1));
        assert!(throttle.should_read(1_000));
        assert!(!throttle.should_read(1_001));
        assert!(!throttle.should_read(999));
        assert!(throttle.should_read(1_002));
        // 时钟回拨同样按绝对差判断。
        assert!(throttle.should_read(1_000));
    }

    #[test]
    fn pz13_wmi_query_and_conversion_match_source() {
        assert_eq!(
            PZ13_THERMAL_QUERY,
            "SELECT CurrentTemperature FROM MSAcpi_ThermalZoneTemperature WHERE InstanceName = 'ACPI\\\\QCOM0C5A\\\\1_0'"
        );
        assert_eq!(PZ13_THERMAL_PROPERTY, "CurrentTemperature");
        assert_eq!(THERMAL_ZONE_INSTANCE, "\\_TZ.THRM");
        assert!((pz13_cpu_temperature(Some(Some(3_231.5))) - 50.0).abs() < 1e-9);
        assert!((pz13_cpu_temperature(Some(None)) + 273.15).abs() < 1e-9);
        assert_eq!(pz13_cpu_temperature(None), -1.0);
    }
}
