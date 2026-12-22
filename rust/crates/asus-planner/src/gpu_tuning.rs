//! `Fans.InitGPU`、`InitGPUPower`、`SavePower`，以及 `ModeControl.SetGPUClocks`
//! 和 `ResetPerformanceMode` 的决策。只计算数值和步骤，不读写设备。

use crate::ppt::PptLimits;
use crate::silicon::nvidia::{ClockBounds, MAX_CLOCK_MHZ};
use asus_acpi::DeviceId;

/// `Fans.isGPUPower`：`GPU_BASE` 读数大于 0 才显示 GPU 功耗滑块。
pub fn is_gpu_power(gpu_power_base: i32) -> bool {
    gpu_power_base > 0
}

/// `Fans.InitGPUPower` 的前半段：`nvidia-smi` 最大功耗大于 0 时，
/// `MaxGPUPower = smiMax - gpuPowerBase - MaxGPUBoost`。不满足 `isGPUPower` 时不变。
pub fn gpu_power_limits(limits: PptLimits, gpu_power_base: i32, smi_max: i32) -> PptLimits {
    let mut limits = limits;
    if is_gpu_power(gpu_power_base) && smi_max > 0 {
        limits.max_gpu_power = smi_max - gpu_power_base - limits.max_gpu_boost;
    }
    limits
}

/// `Fans.InitGPUPower` 的后半段：配置缺失（小于 0）时用 200 ms 后读到的
/// `GPU_POWER`，读数也小于 0 时用 `MaxGPUPower`，最后夹到滑块范围。
pub fn initial_gpu_power(saved: i32, gpu_power_var: i32, limits: PptLimits) -> i32 {
    let value = if saved < 0 {
        if gpu_power_var >= 0 {
            gpu_power_var
        } else {
            limits.max_gpu_power
        }
    } else {
        saved
    };
    value.min(limits.max_gpu_power).max(limits.min_gpu_power)
}

/// `AppConfig.GetMode` 读到的 GPU 配置，缺失时为 -1。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GpuModeConfig {
    pub gpu_boost: i32,
    pub gpu_temp: i32,
    pub gpu_core: i32,
    pub gpu_memory: i32,
    pub gpu_clock_limit: i32,
}

/// `Fans.InitGPU` 运行时从 NVIDIA 控制器读到的值。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NvidiaReadings {
    /// `GetClocks` 成功时的 (core, memory)。
    pub clocks: Option<(i32, i32)>,
    /// `GetMaxGPUCLock()`：0 表示未限制，负数表示读取失败。
    pub max_clock: i32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GpuPanel {
    pub clock_limit: i32,
    pub core: i32,
    pub memory: i32,
    pub boost: i32,
    pub temp: i32,
    pub boost_visible: bool,
    pub temp_visible: bool,
}

/// `Fans.InitGPU`。GPU Eco 开启或控制器不是 NVIDIA 时隐藏 GPU 面板，返回 `None`。
/// `nvidia` 为 `None` 表示没有 NVIDIA 控制器。
pub fn init_gpu_panel(
    gpu_eco: i32,
    nvidia: Option<NvidiaReadings>,
    config: GpuModeConfig,
    limits: PptLimits,
    bounds: ClockBounds,
    supported: impl Fn(DeviceId) -> bool,
) -> Option<GpuPanel> {
    if gpu_eco == 1 {
        return None;
    }
    let readings = nvidia?;
    let boost = if config.gpu_boost < 0 {
        limits.max_gpu_boost
    } else {
        config.gpu_boost
    };
    let temp = if config.gpu_temp < 0 {
        limits.max_gpu_temp
    } else {
        config.gpu_temp
    };
    let mut core = if config.gpu_core == -1 {
        0
    } else {
        config.gpu_core
    };
    let mut memory = if config.gpu_memory == -1 {
        0
    } else {
        config.gpu_memory
    };
    let mut clock_limit = if config.gpu_clock_limit == -1 {
        MAX_CLOCK_MHZ
    } else {
        config.gpu_clock_limit
    };
    if let Some((current_core, current_memory)) = readings.clocks {
        core = current_core;
        memory = current_memory;
    }
    if readings.max_clock == 0 {
        clock_limit = MAX_CLOCK_MHZ;
    } else if readings.max_clock > 0 {
        clock_limit = readings.max_clock;
    }
    Some(GpuPanel {
        clock_limit: clock_limit.min(MAX_CLOCK_MHZ).max(bounds.min_clock),
        core: core.min(bounds.max_core).max(bounds.min_core),
        memory: memory.min(bounds.max_memory).max(bounds.min_memory),
        boost: boost.min(limits.max_gpu_boost).max(limits.min_gpu_boost),
        temp: temp.min(limits.max_gpu_temp).max(limits.min_gpu_temp),
        boost_visible: supported(DeviceId::PPT_GPU_BOOST),
        temp_visible: supported(DeviceId::PPT_GPU_TEMP),
    })
}

/// `ModeControl.SetGPUClocks` 的入口判断。返回要写入的 (core, memory, clock_limit)，
/// 或 `None` 表示提前返回。`reset` 把三个值都改成 0。
pub fn gpu_clock_targets(
    reset: bool,
    core: i32,
    memory: i32,
    clock_limit: i32,
    gpu_eco: i32,
    has_gpu_control: bool,
    is_nvidia: bool,
) -> Option<(i32, i32, i32)> {
    let (core, memory, clock_limit) = if reset {
        (0, 0, 0)
    } else {
        (core, memory, clock_limit)
    };
    if core == -1 && memory == -1 && clock_limit == -1 {
        return None;
    }
    if gpu_eco == 1 || !has_gpu_control || !is_nvidia {
        return None;
    }
    Some((core, memory, clock_limit))
}

/// `SetGPUClocks` 写完后：任一状态非 0 且允许提权时运行 `RunAsAdmin("gpu")`。
pub fn gpu_clocks_need_elevation(
    status_clocks: i32,
    status_limit: i32,
    launch_as_admin: bool,
) -> bool {
    (status_limit != 0 || status_clocks != 0) && launch_as_admin
}

/// `Fans.SavePower` 写入的配置键。前四项总是写入，交叉功耗、GPU 到 CPU
/// 和 CPU 温度只在对应端点支持时写入。
pub fn save_power_keys(
    values: crate::fan::PowerLimits,
    supported: impl Fn(DeviceId) -> bool,
) -> Vec<(&'static str, i32)> {
    let mut keys = vec![
        ("limit_total", values.total),
        ("limit_slow", values.slow),
        ("limit_cpu", values.cpu),
        ("limit_fast", values.fast),
    ];
    if supported(DeviceId::PPT_CROSS) || supported(DeviceId::PPT_TOTAL) {
        keys.push(("limit_crossload", values.cross));
    }
    if supported(DeviceId::PPT_GPU_CPU) {
        keys.push(("limit_gpucpu", values.gpu_cpu));
    }
    if supported(DeviceId::PPT_TEMP) {
        keys.push(("limit_cputemp", values.cpu_temp));
    }
    keys
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResetModeStep {
    /// `ResetRyzen()`，具体步骤见 `ryzen_tuning::plan_reset_ryzen`。
    ResetRyzen,
    /// `acpi.SetPerformanceMode(base)`。
    SetPerformanceMode(i32),
    /// `AppConfig.RemoveMode("powermode")`。
    RemoveModeConfig(&'static str),
    /// `PowerNative.SetPowerMode(base)`，方案由 `power::default_mode(base)` 决定。
    SetPowerMode(&'static str),
}

/// `ModeControl.ResetPerformanceMode` 的顺序。
pub fn reset_performance_mode(base: i32) -> [ResetModeStep; 4] {
    [
        ResetModeStep::ResetRyzen,
        ResetModeStep::SetPerformanceMode(base),
        ResetModeStep::RemoveModeConfig("powermode"),
        ResetModeStep::SetPowerMode(crate::power::default_mode(base)),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fan::PowerLimits;
    use crate::ppt::DEFAULT_PPT_LIMITS;
    use crate::silicon::nvidia::OffsetConfig;

    fn bounds() -> ClockBounds {
        ClockBounds::from_config(OffsetConfig {
            min_core: None,
            max_core: None,
            min_memory: None,
            max_memory: None,
            min_clock: None,
        })
    }

    #[test]
    fn gpu_power_limit_uses_smi_max_only_with_base() {
        assert!(!is_gpu_power(0));
        assert_eq!(
            gpu_power_limits(DEFAULT_PPT_LIMITS, 0, 140).max_gpu_power,
            75
        );
        assert_eq!(
            gpu_power_limits(DEFAULT_PPT_LIMITS, 60, 0).max_gpu_power,
            75
        );
        // 140 - 60 - 25 = 55
        assert_eq!(
            gpu_power_limits(DEFAULT_PPT_LIMITS, 60, 140).max_gpu_power,
            55
        );
    }

    #[test]
    fn initial_gpu_power_falls_back_then_clamps() {
        let limits = DEFAULT_PPT_LIMITS;
        assert_eq!(initial_gpu_power(30, 50, limits), 30);
        assert_eq!(initial_gpu_power(-1, 50, limits), 50);
        assert_eq!(initial_gpu_power(-1, -1, limits), 75);
        assert_eq!(initial_gpu_power(90, -1, limits), 75);
        let small = gpu_power_limits(limits, 60, 100); // max = 15
        assert_eq!(initial_gpu_power(-1, 40, small), 15);
    }

    const MISSING: GpuModeConfig = GpuModeConfig {
        gpu_boost: -1,
        gpu_temp: -1,
        gpu_core: -1,
        gpu_memory: -1,
        gpu_clock_limit: -1,
    };

    #[test]
    fn init_gpu_hides_panel_for_eco_or_non_nvidia() {
        let readings = NvidiaReadings {
            clocks: None,
            max_clock: -1,
        };
        assert_eq!(
            init_gpu_panel(
                1,
                Some(readings),
                MISSING,
                DEFAULT_PPT_LIMITS,
                bounds(),
                |_| true
            ),
            None
        );
        assert_eq!(
            init_gpu_panel(0, None, MISSING, DEFAULT_PPT_LIMITS, bounds(), |_| true),
            None
        );
    }

    #[test]
    fn init_gpu_defaults_overrides_and_clamps() {
        let defaults = init_gpu_panel(
            0,
            Some(NvidiaReadings {
                clocks: None,
                max_clock: -1,
            }),
            MISSING,
            DEFAULT_PPT_LIMITS,
            bounds(),
            |device| device == DeviceId::PPT_GPU_BOOST,
        )
        .unwrap();
        assert_eq!(
            defaults,
            GpuPanel {
                clock_limit: 3000,
                core: 0,
                memory: 0,
                boost: 25,
                temp: 87,
                boost_visible: true,
                temp_visible: false,
            }
        );
        let read = init_gpu_panel(
            0,
            Some(NvidiaReadings {
                clocks: Some((300, -600)),
                max_clock: 1800,
            }),
            GpuModeConfig {
                gpu_boost: 3,
                gpu_temp: 99,
                gpu_core: 10,
                gpu_memory: 20,
                gpu_clock_limit: 100,
            },
            DEFAULT_PPT_LIMITS,
            bounds(),
            |_| false,
        )
        .unwrap();
        assert_eq!(
            (
                read.clock_limit,
                read.core,
                read.memory,
                read.boost,
                read.temp
            ),
            (1800, 250, -500, 5, 87)
        );
        // GetMaxGPUCLock 为 0 时恢复最大值；配置的 100 MHz 夹到最小 400。
        let unlimited = init_gpu_panel(
            0,
            Some(NvidiaReadings {
                clocks: None,
                max_clock: 0,
            }),
            GpuModeConfig {
                gpu_clock_limit: 100,
                ..MISSING
            },
            DEFAULT_PPT_LIMITS,
            bounds(),
            |_| false,
        )
        .unwrap();
        assert_eq!(unlimited.clock_limit, 3000);
        let low = init_gpu_panel(
            0,
            Some(NvidiaReadings {
                clocks: None,
                max_clock: -1,
            }),
            GpuModeConfig {
                gpu_clock_limit: 100,
                ..MISSING
            },
            DEFAULT_PPT_LIMITS,
            bounds(),
            |_| false,
        )
        .unwrap();
        assert_eq!(low.clock_limit, 400);
    }

    #[test]
    fn gpu_clock_targets_follow_reset_and_skip_rules() {
        assert_eq!(gpu_clock_targets(false, -1, -1, -1, 0, true, true), None);
        assert_eq!(
            gpu_clock_targets(true, -1, -1, -1, 0, true, true),
            Some((0, 0, 0))
        );
        assert_eq!(
            gpu_clock_targets(false, 100, -1, -1, 0, true, true),
            Some((100, -1, -1))
        );
        assert_eq!(gpu_clock_targets(false, 100, 0, 0, 1, true, true), None);
        assert_eq!(gpu_clock_targets(false, 100, 0, 0, 0, false, true), None);
        assert_eq!(gpu_clock_targets(false, 100, 0, 0, 0, true, false), None);
        assert!(gpu_clocks_need_elevation(0, 1, true));
        assert!(gpu_clocks_need_elevation(-3, 0, true));
        assert!(!gpu_clocks_need_elevation(1, 1, false));
        assert!(!gpu_clocks_need_elevation(0, 0, true));
    }

    #[test]
    fn save_power_keys_are_gated_by_endpoint_support() {
        let values = PowerLimits {
            total: 60,
            slow: 70,
            cpu: 40,
            fast: 80,
            cross: 30,
            gpu_cpu: 10,
            cpu_temp: 90,
        };
        assert_eq!(
            save_power_keys(values, |_| false),
            vec![
                ("limit_total", 60),
                ("limit_slow", 70),
                ("limit_cpu", 40),
                ("limit_fast", 80),
            ]
        );
        let all = save_power_keys(values, |device| {
            device == DeviceId::PPT_TOTAL
                || device == DeviceId::PPT_GPU_CPU
                || device == DeviceId::PPT_TEMP
        });
        assert_eq!(
            &all[4..],
            &[
                ("limit_crossload", 30),
                ("limit_gpucpu", 10),
                ("limit_cputemp", 90)
            ]
        );
    }

    #[test]
    fn reset_performance_mode_orders_ryzen_firmware_config_and_scheme() {
        assert_eq!(
            reset_performance_mode(1),
            [
                ResetModeStep::ResetRyzen,
                ResetModeStep::SetPerformanceMode(1),
                ResetModeStep::RemoveModeConfig("powermode"),
                ResetModeStep::SetPowerMode(crate::power::default_mode(1)),
            ]
        );
    }
}
