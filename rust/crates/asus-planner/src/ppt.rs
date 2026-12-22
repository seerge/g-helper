//! `AsusACPI` 构造器中的功耗范围表，以及 `ModeControl.SetPower`、
//! `SetRyzenPower`、`SetCrossPower`、`SetGPUPower` 和 `AutoPower` 的写入顺序。
//!
//! 这里只生成规划。调用方提供配置值和端点支持结果，规划器不读取设备、
//! 不写入设备，也不授予任何硬件写入权限。

use asus_acpi::{AcpiWriteRequest, DeviceId, devs_scalar_request};
use asus_model::ModelIdentity;

/// `AsusACPI` 的功耗常量。`max_gpu_power` 在源码中是可变静态字段，
/// `Fans.InitGPUPower` 运行时会改写它，因此调用方可以覆盖。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PptLimits {
    pub min_total: i32,
    pub max_total: i32,
    pub default_total: i32,
    pub min_cpu: i32,
    pub max_cpu: i32,
    pub default_cpu: i32,
    pub min_gpu_boost: i32,
    pub max_gpu_boost: i32,
    pub min_gpu_power: i32,
    pub max_gpu_power: i32,
    pub min_gpu_temp: i32,
    pub max_gpu_temp: i32,
    pub min_gpu_to_cpu: i32,
    pub step_gpu_to_cpu: i32,
    pub max_gpu_to_cpu: i32,
    pub min_cross_load: i32,
    pub max_cross_load: i32,
    pub min_cpu_temp: i32,
    pub max_cpu_temp: i32,
}

pub const DEFAULT_PPT_LIMITS: PptLimits = PptLimits {
    min_total: 5,
    max_total: 150,
    default_total: 80,
    min_cpu: 5,
    max_cpu: 100,
    default_cpu: 80,
    min_gpu_boost: 5,
    max_gpu_boost: 25,
    min_gpu_power: 0,
    max_gpu_power: 75,
    min_gpu_temp: 75,
    max_gpu_temp: 87,
    min_gpu_to_cpu: 0,
    step_gpu_to_cpu: 5,
    max_gpu_to_cpu: 10,
    min_cross_load: 0,
    max_cross_load: 40,
    min_cpu_temp: 75,
    max_cpu_temp: 97,
};

/// `AppConfig.GetModelShort`：去掉最后一个 `_` 之后的部分。
fn model_short(model: &ModelIdentity) -> &str {
    match model.model.rfind('_') {
        Some(trim) if trim > 0 => &model.model[..trim],
        _ => &model.model,
    }
}

fn contains_any(model: &ModelIdentity, needles: &[&str]) -> bool {
    needles.iter().any(|needle| model.contains_model(needle))
}

/// `AppConfig.IsCPULight`。其中 `FA507X` 按源码对短型号做区分大小写匹配。
pub fn is_cpu_light(model: &ModelIdentity) -> bool {
    contains_any(
        model,
        &[
            "GA402X", "GA605", "GA403", "FA507N", "FA707N", "FA707X", "GZ302", "GU405", "GX651",
        ],
    ) || model_short(model).contains("FA507X")
}

pub fn is_intel_hx(model: &ModelIdentity) -> bool {
    contains_any(
        model,
        &[
            "G814", "G614", "G834", "G634", "G835", "G635", "G815", "G615",
        ],
    )
}

pub fn dynamic_boost_5(model: &ModelIdentity) -> bool {
    model.contains_model("GZ301ZE")
}

pub fn dynamic_boost_15(model: &ModelIdentity) -> bool {
    contains_any(
        model,
        &[
            "FX507ZC4", "GA403UM", "GA403UH", "GU605CP", "FX608J", "FX608L", "FA608U", "FA608P",
            "FA401K", "FA401UM", "FA401UH", "GA403GM", "GU405AM", "GU405AP", "GU606AM", "GU606AP",
        ],
    )
}

pub fn dynamic_boost_20(model: &ModelIdentity) -> bool {
    contains_any(model, &["GU605", "GA605", "GU405"])
}

/// 按 `AsusACPI` 构造器的分支顺序计算范围；后面的分支覆盖前面的结果。
pub fn ppt_limits(model: &ModelIdentity) -> PptLimits {
    let mut limits = DEFAULT_PPT_LIMITS;
    if model.contains_model("13QY") {
        limits.max_total = 250;
    }
    if model.is_g14_amd() {
        limits.default_total = 125;
    }
    if model.contains_model("X13") {
        limits.max_total = 75;
        limits.default_total = 50;
    }
    if model.is_ally() {
        limits.max_total = 50;
        limits.default_total = 30;
    }
    if is_intel_hx(model) {
        limits.max_total = 175;
        limits.max_cross_load = 125;
        limits.max_cpu_temp = 103;
    }
    if model.contains_model("GU606") {
        limits.max_cross_load = 50;
    }
    if dynamic_boost_5(model) {
        limits.max_gpu_boost = 5;
    }
    if dynamic_boost_20(model) {
        limits.max_gpu_boost = 20;
    }
    if dynamic_boost_15(model) {
        limits.max_gpu_boost = 15;
    }
    if is_cpu_light(model) {
        limits.max_total = 90;
    }
    if model.contains_model("GZ302E") {
        limits.max_total = 93;
    }
    if model.is_only_ai_max() {
        limits.max_total = 115;
        limits.max_cpu = 115;
    }
    if model.contains_model("H7607") {
        limits.max_total = 95;
    }
    limits
}

fn in_range(value: i32, min: i32, max: i32) -> bool {
    value >= min && value <= max
}

/// 一步计划。`Set` 对应一次 `DeviceSet`；其余项是源码中改走 SMU、提权进程、
/// 等待或其他控制器的分支。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PptStep {
    Set {
        device: DeviceId,
        value: i32,
    },
    /// `SetGPUPower` 的回退：前一次 C0 写入返回 0 时，再写一次同一个值。
    RetryGpuBoostIfZero {
        value: i32,
    },
    /// `SetRyzenPower(true)` 调用 `smu.SetAllLimits(total, fast, slow)`。
    RyzenAllLimits {
        total: i32,
        fast: i32,
        slow: i32,
    },
    /// `ProcessHelper.RunAsAdmin(argument)`，之后当前方法立即返回。
    RunAsAdmin(&'static str),
    /// `AutoPower` 中的 `Thread.Sleep(milliseconds)`。
    Wait(u32),
    /// `AutoPower` 在只套用功耗、不套用风扇但型号要求风扇时先调用 `AutoFans(true)`。
    AutoFans,
    /// `AutoPower` 末尾的 `AutoRyzen`。
    AutoRyzen,
    /// 需要时在指定毫秒后再次 `AutoRyzen` 并 `ReadRyzenLimits`。
    ReapplyRyzenAfter(u32),
}

impl PptStep {
    /// `Set` 步骤对应的 `DEVS` 请求；其他步骤没有 ACPI 请求。
    pub fn request(self) -> Option<AcpiWriteRequest> {
        match self {
            Self::Set { device, value } => Some(devs_scalar_request(device, value)),
            Self::RetryGpuBoostIfZero { value } => {
                Some(devs_scalar_request(DeviceId::PPT_GPU_BOOST, value))
            }
            _ => None,
        }
    }
}

/// `AppConfig.GetMode` 读到的 CPU 功耗配置。缺失键在源码中读作 -1，
/// 因此这里也用 -1 表示缺失。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CpuPowerConfig {
    pub limit_total: i32,
    pub limit_cpu: i32,
    pub limit_slow: i32,
    pub limit_fast: i32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CpuPowerContext {
    /// `AsusACPI.IsAllAmdPPT()`。
    pub all_amd: bool,
    /// `CpuInfo.IsAMD`。
    pub is_amd: bool,
    /// `ProcessHelper.IsUserAdministrator()`。
    pub is_admin: bool,
    pub launch_as_admin: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CpuPowerPlan {
    pub steps: Vec<PptStep>,
    /// 计划执行后 `customPower` 的值；0 表示没有自定义功耗标签。
    pub custom_power: i32,
}

/// `ModeControl.SetRyzenPower(init: true)` 的参数推导。`limit_slow` 缺失时默认等于
/// total，`limit_fast` 缺失时默认等于 slow；只检查 total 范围。
pub fn ryzen_power_step(
    limit_total: i32,
    limit_slow: Option<i32>,
    limit_fast: Option<i32>,
    limits: PptLimits,
) -> Option<PptStep> {
    let slow = limit_slow.unwrap_or(limit_total);
    let fast = limit_fast.unwrap_or(slow);
    if !in_range(limit_total, limits.min_total, limits.max_total) {
        return None;
    }
    Some(PptStep::RyzenAllLimits {
        total: limit_total,
        fast,
        slow,
    })
}

/// `ModeControl.SetPower`。`ryzen` 是 `SetRyzenPower(true)` 在当前配置下的结果，
/// 由调用方用 `ryzen_power_step` 计算，因为它读取的是带默认值的配置键。
pub fn plan_set_power(
    config: CpuPowerConfig,
    context: CpuPowerContext,
    limits: PptLimits,
    ryzen: Option<PptStep>,
    supported: impl Fn(DeviceId) -> bool,
) -> CpuPowerPlan {
    let CpuPowerConfig {
        limit_total,
        limit_cpu,
        mut limit_slow,
        limit_fast,
    } = config;
    let mut plan = CpuPowerPlan {
        steps: Vec::new(),
        custom_power: 0,
    };
    if limit_slow < 0 || context.all_amd {
        limit_slow = limit_total;
    }
    let (min_total, max_total) = (limits.min_total, limits.max_total);
    if !in_range(limit_total, min_total, max_total)
        || !in_range(limit_cpu, limits.min_cpu, limits.max_cpu)
        || !in_range(limit_fast, min_total, max_total)
        || !in_range(limit_slow, min_total, max_total)
    {
        return plan;
    }

    if supported(DeviceId::PPT_APU_SLOW) {
        plan.steps.push(PptStep::Set {
            device: DeviceId::PPT_APU_SUSTAINED,
            value: limit_total,
        });
        plan.steps.push(PptStep::Set {
            device: DeviceId::PPT_APU_SLOW,
            value: limit_slow,
        });
        plan.custom_power = limit_total;
    } else if context.is_amd {
        if context.is_admin {
            plan.steps.extend(ryzen);
        } else if context.launch_as_admin {
            plan.steps.push(PptStep::RunAsAdmin("cpu"));
            return plan;
        }
    }

    if context.all_amd {
        plan.steps.push(PptStep::Set {
            device: DeviceId::PPT_CPU,
            value: limit_cpu,
        });
        plan.custom_power = limit_cpu;
    } else if context.is_amd && supported(DeviceId::PPT_APU_FAST) {
        plan.steps.push(PptStep::Set {
            device: DeviceId::PPT_APU_FAST,
            value: limit_fast,
        });
    }
    plan
}

/// 没有 A0 的 AMD 机型经 SMU 写的上限，次序为 STAPM、fast、slow（瓦）。
/// 任何一个值超出范围都不写。
pub fn smu_power_limits(
    config: CpuPowerConfig,
    all_amd: bool,
    limits: PptLimits,
) -> Option<[i32; 3]> {
    let set = |value: i32| (value >= 0).then_some(value);
    let slow = set(config.limit_slow).unwrap_or(config.limit_total);
    let config = CpuPowerConfig {
        limit_fast: set(config.limit_fast).unwrap_or(slow),
        ..config
    };
    let context = CpuPowerContext {
        all_amd,
        is_amd: true,
        is_admin: true,
        launch_as_admin: false,
    };
    let ryzen = ryzen_power_step(
        config.limit_total,
        Some(slow),
        set(config.limit_fast),
        limits,
    );
    let steps = plan_set_power(config, context, limits, ryzen, |_| false).steps;
    steps.into_iter().find_map(|step| match step {
        PptStep::RyzenAllLimits { total, fast, slow } => Some([total, fast, slow]),
        _ => None,
    })
}

/// 固件没有 C1 时 `trackFast` 不显示，但仍被另外两个滑杆往上推，并一起保存。
/// 没有保存过时从原来的 SPL 开始。
pub fn pushed_fast(saved: Option<i32>, previous_total: i32, total: i32, slow: i32) -> i32 {
    saved.unwrap_or(previous_total).max(total).max(slow)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CrossPowerConfig {
    pub limit_gpucpu: i32,
    pub limit_crossload: i32,
    pub limit_cputemp: i32,
}

/// `ModeControl.SetCrossPower`：9C、9F、9A、9E 依次检查范围和端点支持。
pub fn plan_cross_power(
    config: CrossPowerConfig,
    limits: PptLimits,
    supported: impl Fn(DeviceId) -> bool,
) -> Vec<PptStep> {
    let cross_ok = in_range(
        config.limit_crossload,
        limits.min_cross_load,
        limits.max_cross_load,
    );
    let candidates = [
        (
            DeviceId::PPT_GPU_CPU,
            config.limit_gpucpu,
            in_range(
                config.limit_gpucpu,
                limits.min_gpu_to_cpu,
                limits.max_gpu_to_cpu,
            ),
        ),
        (DeviceId::PPT_CROSS, config.limit_crossload, cross_ok),
        (DeviceId::PPT_TOTAL, config.limit_crossload, cross_ok),
        (
            DeviceId::PPT_TEMP,
            config.limit_cputemp,
            in_range(
                config.limit_cputemp,
                limits.min_cpu_temp,
                limits.max_cpu_temp,
            ),
        ),
    ];
    candidates
        .into_iter()
        .filter(|(device, _, ok)| *ok && supported(*device))
        .map(|(device, value, _)| PptStep::Set { device, value })
        .collect()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GpuPowerConfig {
    pub gpu_boost: i32,
    pub gpu_temp: i32,
    pub gpu_power: i32,
}

/// `ModeControl.SetGPUPower`。`boostResult` 初值是 -1，所以 C0 的回退只在
/// 本次计划实际写过 C0 时才可能发生。
pub fn plan_gpu_power(
    config: GpuPowerConfig,
    limits: PptLimits,
    supported: impl Fn(DeviceId) -> bool,
) -> Vec<PptStep> {
    let mut steps = Vec::new();
    if in_range(config.gpu_power, limits.min_gpu_power, limits.max_gpu_power)
        && supported(DeviceId::GPU_POWER)
    {
        steps.push(PptStep::Set {
            device: DeviceId::GPU_POWER,
            value: config.gpu_power,
        });
    }
    let boost = in_range(config.gpu_boost, limits.min_gpu_boost, limits.max_gpu_boost)
        && supported(DeviceId::PPT_GPU_BOOST);
    if boost {
        steps.push(PptStep::Set {
            device: DeviceId::PPT_GPU_BOOST,
            value: config.gpu_boost,
        });
    }
    if in_range(config.gpu_temp, limits.min_gpu_temp, limits.max_gpu_temp)
        && supported(DeviceId::PPT_GPU_TEMP)
    {
        steps.push(PptStep::Set {
            device: DeviceId::PPT_GPU_TEMP,
            value: config.gpu_temp,
        });
    }
    if boost {
        steps.push(PptStep::RetryGpuBoostIfZero {
            value: config.gpu_boost,
        });
    }
    steps
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AutoPowerOptions {
    /// `AppConfig.IsApplyPower()`。
    pub apply_power: bool,
    /// `AppConfig.IsApplyFans()`。
    pub apply_fans: bool,
    /// `AppConfig.IsFanRequired()`。
    pub fan_required: bool,
    /// `IsReapplyRyzenRequired()`。
    pub reapply_ryzen: bool,
}

/// `ModeControl.AutoPower` 的阶段顺序。`set_power`、`gpu_power` 和 `cross_power`
/// 是对应规划函数的结果。`SetPower` 走提权分支时会提前返回，但 `AutoPower`
/// 之后仍继续 GPU 和交叉功耗步骤，这里保留该行为。
pub fn plan_auto_power(
    options: AutoPowerOptions,
    set_power: CpuPowerPlan,
    gpu_power: Vec<PptStep>,
    cross_power: Vec<PptStep>,
) -> CpuPowerPlan {
    let mut steps = Vec::new();
    let mut custom_power = 0;
    if options.apply_power && !options.apply_fans && options.fan_required {
        steps.push(PptStep::AutoFans);
        steps.push(PptStep::Wait(500));
    }
    if options.apply_power {
        custom_power = set_power.custom_power;
        steps.extend(set_power.steps);
    }
    steps.push(PptStep::Wait(500));
    steps.extend(gpu_power);
    if options.apply_power {
        steps.extend(cross_power);
    }
    steps.push(PptStep::AutoRyzen);
    if options.reapply_ryzen {
        steps.push(PptStep::ReapplyRyzenAfter(5_000));
    }
    CpuPowerPlan {
        steps,
        custom_power,
    }
}

#[cfg(test)]
mod tests;
