//! 机型差异：`AppConfig` 的机型判断加上固件支持情况，得出这台电脑能写什么。
//! 只含计算，固件探测由调用方提供。
#![cfg_attr(not(windows), allow(dead_code))]

use asus_acpi::write::Extra;
use asus_acpi::{DeviceId, Firmware, is_all_amd_ppt};
use asus_model::ModelIdentity;
use asus_planner::battery::uses_6080;
use asus_planner::ppt::ppt_limits;
use asus_planner::silicon::pawn::{CpuTuningLimits, supports_cpu_uv, supports_igpu_uv};

/// 独显的总功耗不会超过它（`GetMaxGPUPower` 接受的最大值，瓦）。
pub const GPU_TOTAL: i32 = 175;

/// `read` 是端点的读数；不小于 0 就是源码的 `IsSupported`。`mid_curve` 表示固件给出了
/// 中间风扇的默认曲线。
pub fn firmware(
    model: &ModelIdentity,
    amd: bool,
    mid_curve: bool,
    read: impl Fn(DeviceId) -> Option<i32>,
) -> Firmware {
    let supports = |device| read(device).is_some_and(|value| value >= 0);
    let limits = ppt_limits(model);
    let cpu_power = is_all_amd_ppt(
        supports(DeviceId::PPT_CPU),
        supports(DeviceId::PPT_GPU_BOOST),
        model.is_amd_igpu(),
    );
    let cross_load = (supports(DeviceId::PPT_CROSS), supports(DeviceId::PPT_TOTAL));
    let fast_power = amd && supports(DeviceId::PPT_APU_FAST);
    let gpu_base = read(DeviceId::GPU_BASE).unwrap_or(-1);
    let gpu_room = GPU_TOTAL - gpu_base - limits.max_gpu_boost;
    let hysteresis = supports(DeviceId::FAN_HYSTERESIS);
    let extras = Extra::ALL.map(|extra| {
        let (present, range) = match extra {
            Extra::GpuPower => (
                gpu_base > 0 && gpu_room > 0 && supports(DeviceId::GPU_POWER),
                (limits.min_gpu_power, gpu_room),
            ),
            Extra::GpuBoost => (
                supports(DeviceId::PPT_GPU_BOOST),
                (limits.min_gpu_boost, limits.max_gpu_boost),
            ),
            Extra::GpuTemperature => (
                supports(DeviceId::PPT_GPU_TEMP),
                (limits.min_gpu_temp, limits.max_gpu_temp),
            ),
            Extra::CrossLoad => (
                cross_load.0 || cross_load.1,
                (limits.min_cross_load, limits.max_cross_load),
            ),
            Extra::GpuToCpu => (
                supports(DeviceId::PPT_GPU_CPU),
                (limits.min_gpu_to_cpu, limits.max_gpu_to_cpu),
            ),
            Extra::CpuTemperature => (
                supports(DeviceId::PPT_TEMP),
                (limits.min_cpu_temp, limits.max_cpu_temp),
            ),
            Extra::FastPower => (
                fast_power && !cpu_power,
                (limits.min_total, limits.max_total),
            ),
            Extra::HysteresisUp | Extra::HysteresisDown => (hysteresis, (1, 5)),
        };
        present.then_some(range)
    });
    Firmware {
        fan_curve: supports(DeviceId::CPU_FAN_CURVE),
        mid_fan: mid_curve || supports(DeviceId::MID_FAN),
        extras,
        cross_load,
        performance: supports(DeviceId::PERFORMANCE_MODE),
        vivo: supports(DeviceId::VIVOBOOK_MODE),
        charge_6080: uses_6080(model),
        apu_power: supports(DeviceId::PPT_APU_SLOW),
        cpu_power,
        fast_power,
        total_range: (limits.min_total, limits.max_total),
        cpu_range: (limits.min_cpu, limits.max_cpu),
    }
}

/// `InitPower`：没有保存过时，两个功耗滑杆的位置。
pub fn default_power(model: &ModelIdentity, firmware: &Firmware) -> (i32, i32) {
    let limits = ppt_limits(model);
    let second = if firmware.cpu_power {
        limits.default_cpu
    } else {
        limits.default_total
    };
    let within = |watts: i32, (low, high): (i32, i32)| watts.min(high).max(low);
    (
        within(limits.default_total, firmware.total_range),
        within(second, firmware.second_range()),
    )
}

/// `CpuInfo`：处理器名称和是否为 AMD。
#[derive(Clone, Debug, Default)]
pub struct Cpu {
    pub name: String,
    pub amd: bool,
}

impl Cpu {
    /// `IsSupportedUV`。
    pub fn undervolts(&self) -> bool {
        self.amd && supports_cpu_uv(&self.name)
    }

    /// `IsSupportedUViGPU`。
    pub fn undervolts_igpu(&self) -> bool {
        self.amd && supports_igpu_uv(&self.name)
    }

    /// 温度上限的默认值，也是最高值。源码对全部 CPU 假定 96；5900HS 由功耗表读出是 93。
    pub fn default_temperature(&self) -> i32 {
        if self.name.contains("5900HS") {
            93
        } else {
            CpuTuningLimits::from_overrides([None; 6]).default_temp
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn detect(model: &str, amd: bool, supported: &[DeviceId]) -> Firmware {
        let model = ModelIdentity::new(model, "1");
        firmware(&model, amd, false, |device| {
            supported.contains(&device).then_some(1)
        })
    }

    #[test]
    fn every_model_gets_what_its_firmware_reports() {
        use DeviceId as Id;
        let ga401 = detect(
            "ROG Zephyrus G14 GA401QM_GA401QM",
            true,
            &[Id::PERFORMANCE_MODE, Id::PPT_APU_SLOW, Id::CPU_FAN_CURVE],
        );
        assert!(ga401.fan_curve);
        assert!(ga401.performance && ga401.apu_power && ga401.has_power());
        assert!(!ga401.vivo && !ga401.charge_6080 && !ga401.cpu_power && !ga401.fast_power);
        assert_eq!(
            (ga401.total_range, ga401.second_range()),
            ((5, 150), (5, 150))
        );
        // 全 AMD：第二个值是 CPU，范围也换成 CPU 的。
        let all_amd = detect(
            "ROG Zephyrus G14 GA402RK",
            true,
            &[
                Id::PERFORMANCE_MODE,
                Id::PPT_APU_SLOW,
                Id::PPT_CPU,
                Id::PPT_APU_FAST,
            ],
        );
        assert!(all_amd.cpu_power && all_amd.fast_power);
        assert_eq!(all_amd.second_range(), (5, 100));
        let model = ModelIdentity::new("ROG Zephyrus G14 GA402RK", "1");
        assert_eq!(default_power(&model, &all_amd), (125, 80));
        // Intel 有 C1 也不写；充电只有三档的 TUF。
        let intel = detect(
            "ASUS TUF Gaming F15 FX507VV",
            false,
            &[Id::PERFORMANCE_MODE, Id::PPT_APU_SLOW, Id::PPT_APU_FAST],
        );
        assert!(!intel.fast_power && intel.charge_6080);
        let vivobook = detect("Vivobook_ASUSLaptop X1505", true, &[Id::VIVOBOOK_MODE]);
        assert!(vivobook.vivo && !vivobook.performance && !vivobook.has_power());
    }

    #[test]
    fn extra_limits_follow_the_endpoints_and_the_model() {
        use DeviceId as Id;
        let model = ModelIdentity::new("ROG Zephyrus G16 GU605MY", "1");
        let found = firmware(&model, false, true, |device| match device {
            Id::GPU_BASE => Some(80),
            Id::GPU_POWER | Id::PPT_GPU_BOOST | Id::PPT_GPU_TEMP | Id::PPT_TOTAL => Some(0),
            Id::PPT_CROSS | Id::PPT_APU_FAST => Some(-1),
            _ => None,
        });
        assert!(found.mid_fan && !found.cpu_power);
        let (_, boost) = found.extra(Extra::GpuBoost).unwrap();
        assert_eq!(found.extra(Extra::GpuPower), Some((0, 95 - boost)));
        assert_eq!(found.extra(Extra::GpuTemperature), Some((75, 87)));
        assert_eq!(
            (found.extra(Extra::CrossLoad), found.cross_load),
            (Some((0, 40)), (false, true))
        );
        for absent in [Extra::FastPower, Extra::GpuToCpu, Extra::HysteresisUp] {
            assert_eq!(found.extra(absent), None);
        }
        // 没有基础功耗就没有显卡功耗这一项；GA401 没有任何附加项。
        let bare = detect("GA401QM", true, &[Id::PERFORMANCE_MODE, Id::PPT_APU_SLOW]);
        assert_eq!(bare.extras, [None; Extra::COUNT]);
        assert!(!bare.mid_fan && !bare.fan_curve);
    }

    #[test]
    fn tuning_follows_the_cpu() {
        let cpu = |name: &str, amd| Cpu {
            name: name.to_owned(),
            amd,
        };
        let tested = cpu("AMD Ryzen 9 5900HS with Radeon Graphics", true);
        assert_eq!(
            (tested.undervolts(), tested.default_temperature()),
            (true, 93)
        );
        let other = cpu("AMD Ryzen 7 7840HS w/ Radeon 780M Graphics", true);
        assert_eq!(
            (other.undervolts(), other.default_temperature()),
            (false, 96)
        );
        assert!(!cpu("13th Gen Intel(R) Core(TM) i9-13980HX", false).undervolts());
        assert!(cpu("AMD Ryzen 9 6900HX with Radeon Graphics", true).undervolts_igpu());
        assert!(!tested.undervolts_igpu());
    }

    #[test]
    fn default_power_stays_within_the_model_range() {
        use DeviceId as Id;
        let model = ModelIdentity::new("ROG Zephyrus G14 GA402XV", "1");
        let mut found = firmware(&model, true, false, |device| {
            [Id::PPT_APU_SLOW].contains(&device).then_some(1)
        });
        assert_eq!(default_power(&model, &found), (80, 80));
        // `InitPower`：默认值高于上限时用上限。
        found.total_range = (5, 60);
        assert_eq!(default_power(&model, &found), (60, 60));
    }
}
