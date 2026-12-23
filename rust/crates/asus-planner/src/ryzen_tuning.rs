//! `ModeControl.SetRyzen`、`ResetRyzen`、`AutoRyzen` 和 `SetCPUTemp` 的 SMU 调参顺序。
//!
//! 只生成规划。SMU 写入结果由调用方回填到 `RyzenState`，规划器不访问 PawnIO 或 SMU。

use crate::silicon::pawn::CpuTuningLimits;
use crate::silicon::smu::{CpuFamily, PowerLimits};

/// `ModeControl` 记住的上一次成功值：`_cpuUV`、`_igpuUV`、`_cpuTemp`。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RyzenState {
    pub cpu_uv: i32,
    pub igpu_uv: i32,
    pub cpu_temp: i32,
}

impl RyzenState {
    /// 源码初值：两个降压为 0，温度为 `CpuInfo.DefaultTemp`。
    #[cfg(test)]
    fn initial(limits: CpuTuningLimits) -> Self {
        Self {
            cpu_uv: 0,
            igpu_uv: 0,
            cpu_temp: limits.default_temp,
        }
    }

    /// 按 SMU 返回结果更新状态。只有 `ok` 时才记录，`CoPer` 另外要求值非 0。
    pub fn record(&mut self, step: RyzenStep, ok: bool) {
        if !ok {
            return;
        }
        match step {
            RyzenStep::CoPer { value, .. } if value != 0 => self.cpu_uv = value,
            RyzenStep::CoAll(value) => self.cpu_uv = value,
            RyzenStep::CoGfx(value) => self.igpu_uv = value,
            RyzenStep::CpuTemp(value) => self.cpu_temp = value,
            _ => {}
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RyzenStep {
    /// `ProcessHelper.RunAsAdmin("uv")`。
    RunAsAdmin(&'static str),
    /// `smu.SetCoPer(core, value)`。
    CoPer { core: usize, value: i32 },
    /// `smu.SetCoAll(value)`。
    CoAll(i32),
    /// `smu.SetCoGfx(value)`。
    CoGfx(i32),
    /// `smu.SetThm(value)`。
    CpuTemp(i32),
    /// `SetReapplyEnabled(enabled)`：启用或停用定时重新套用。
    SetReapplyEnabled(bool),
}

/// `CpuInfo.IsSupportedUV()` 与 `IsSupportedUViGPU()` 的结果。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RyzenSupport {
    pub cpu_uv: bool,
    pub igpu_uv: bool,
}

/// `AppConfig.GetMode` 读到的调参配置。`cpu_uv`、`igpu_uv` 缺失时默认 0，
/// `cpu_temp` 缺失时为 -1，`cpu_uv_cores` 缺失时为 `None`。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RyzenConfig {
    pub cpu_uv: i32,
    pub igpu_uv: i32,
    pub cpu_temp: i32,
    pub cpu_uv_cores: Option<String>,
}

fn in_range(value: i32, min: i32, max: i32) -> bool {
    value >= min && value <= max
}

/// `ModeControl.SetCPUTemp` 的门槛：超出 `[MinTemp, DefaultTemp]` 不写；
/// 目标和当前状态都等于默认温度时也不写。
pub fn cpu_temp_step(
    cpu_temp: i32,
    state: RyzenState,
    limits: CpuTuningLimits,
) -> Option<RyzenStep> {
    if !in_range(cpu_temp, limits.min_temp, limits.default_temp) {
        return None;
    }
    if cpu_temp == limits.default_temp && state.cpu_temp == limits.default_temp {
        return None;
    }
    Some(RyzenStep::CpuTemp(cpu_temp))
}

/// `int.TryParse` 默认允许首尾空白和前导 `+`；`-` 已被 `Split('-')` 消耗。
fn parse_core_token(token: &str) -> Option<i32> {
    token.trim().parse::<i32>().ok()
}

/// 按 `cpu_uv_cores` 逐核计划 `SetCoPer(core, -uv)`。无法解析或超出范围的
/// 片段跳过，但核心序号照样递增。
pub fn per_core_steps(cores: &str, limits: CpuTuningLimits) -> Vec<RyzenStep> {
    cores
        .split('-')
        .filter(|token| !token.is_empty())
        .enumerate()
        .filter_map(|(core, token)| {
            let uv = parse_core_token(token)?;
            let value = uv.checked_neg()?;
            in_range(value, limits.min_cpu_uv, limits.max_cpu_uv)
                .then_some(RyzenStep::CoPer { core, value })
        })
        .collect()
}

/// `ModeControl.SetRyzen`。`smu_available` 是 `GetSmu()` 是否返回服务；
/// `apply_uv` 是末尾 `SetReapplyEnabled(AppConfig.IsApplyUV())` 的参数。
/// `cpu_temp` 的门槛读取调用时的状态，因此传入当前 `state`。
#[allow(clippy::too_many_arguments)]
pub fn plan_set_ryzen(
    config: &RyzenConfig,
    support: RyzenSupport,
    limits: CpuTuningLimits,
    state: RyzenState,
    is_admin: bool,
    launch_as_admin: bool,
    smu_available: bool,
    apply_uv: bool,
) -> Vec<RyzenStep> {
    if !is_admin {
        return if launch_as_admin {
            vec![RyzenStep::RunAsAdmin("uv")]
        } else {
            Vec::new()
        };
    }
    if !smu_available {
        return Vec::new();
    }
    let mut steps = Vec::new();
    match config.cpu_uv_cores.as_deref() {
        Some(cores) if support.cpu_uv => steps.extend(per_core_steps(cores, limits)),
        _ if support.cpu_uv && in_range(config.cpu_uv, limits.min_cpu_uv, limits.max_cpu_uv) => {
            steps.push(RyzenStep::CoAll(config.cpu_uv));
        }
        _ => {}
    }
    if support.igpu_uv && in_range(config.igpu_uv, limits.min_igpu_uv, limits.max_igpu_uv) {
        steps.push(RyzenStep::CoGfx(config.igpu_uv));
    }
    steps.extend(cpu_temp_step(config.cpu_temp, state, limits));
    steps.push(RyzenStep::SetReapplyEnabled(apply_uv));
    steps
}

/// `ModeControl.ResetRyzen`：只恢复改过的值，最后停用重新套用。
/// `SetUV(0)`、`SetUViGPU(0)` 各自还要求对应的支持判断和 0 落在范围内。
pub fn plan_reset_ryzen(
    support: RyzenSupport,
    limits: CpuTuningLimits,
    state: RyzenState,
) -> Vec<RyzenStep> {
    let mut steps = Vec::new();
    if state.cpu_uv != 0 && support.cpu_uv && in_range(0, limits.min_cpu_uv, limits.max_cpu_uv) {
        steps.push(RyzenStep::CoAll(0));
    }
    if state.igpu_uv != 0 && support.igpu_uv && in_range(0, limits.min_igpu_uv, limits.max_igpu_uv)
    {
        steps.push(RyzenStep::CoGfx(0));
    }
    if state.cpu_temp != limits.default_temp {
        steps.extend(cpu_temp_step(limits.default_temp, state, limits));
    }
    steps.push(RyzenStep::SetReapplyEnabled(false));
    steps
}

/// 定时重新套用是否打开：`reapply_time`（秒）没有设过时，只有会在负载下重设温度上限的
/// Renoir 和 Mobile 系列才用默认的 30 秒。
pub fn reapplies(family: CpuFamily, reapply_time: Option<i32>) -> bool {
    match reapply_time {
        Some(seconds) => seconds > 0,
        None => matches!(family, CpuFamily::Renoir | CpuFamily::Mobile),
    }
}

/// `IsReapplyRyzenRequired`：写完功耗 5 秒后要再写一次调参。
pub fn retunes_after_power(family: CpuFamily) -> bool {
    family == CpuFamily::Raphael
}

/// 执行过的步骤，各带 CPU 是否接受。
pub type Done = Vec<(RyzenStep, Result<(), String>)>;

/// `SetRyzen` 的返回值，每一项一行。`cores`：逐核降压时的 `cpu_uv_cores`。
pub fn tuning_text(done: &Done, cores: Option<&str>) -> String {
    let mut lines: Vec<_> = cores
        .map(|cores| format!("CPU UV cores {cores}"))
        .into_iter()
        .collect();
    for (step, result) in done {
        let name = match step {
            RyzenStep::CoAll(value) => format!("CPU UV {value}"),
            RyzenStep::CoGfx(value) => format!("iGPU UV {value}"),
            RyzenStep::CpuTemp(limit) => format!("CPU Temp {limit}°C"),
            _ => continue,
        };
        let status = result.as_ref().err().map_or("OK", String::as_str);
        lines.push(format!("{name}: {status}"));
    }
    lines.join("\n")
}

/// `ReadRyzenLimits` 显示的一行。
pub fn limits_text(limits: &PowerLimits) -> String {
    let mut line = format!(
        "SPL: {:.1}W | sPPT {:.1}W | fPPT {:.1}W",
        limits.stapm_w, limits.slow_w, limits.fast_w
    );
    if let Some(apu) = limits.apu_slow_w {
        line += &format!(" | APU {apu:.1}W");
    }
    line + &format!(", Temp: {:.0}°C", limits.tctl_c.round())
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMITS: CpuTuningLimits = CpuTuningLimits {
        min_cpu_uv: -40,
        max_cpu_uv: 0,
        min_igpu_uv: -30,
        max_igpu_uv: 0,
        min_temp: 75,
        default_temp: 96,
    };
    const BOTH: RyzenSupport = RyzenSupport {
        cpu_uv: true,
        igpu_uv: true,
    };

    #[test]
    fn the_result_has_one_line_for_each_kind_of_change() {
        let refused = || Err(String::from("no"));
        let done = vec![
            (RyzenStep::CoAll(-5), Ok(())),
            (RyzenStep::CoGfx(0), refused()),
            (RyzenStep::CpuTemp(90), Ok(())),
            (RyzenStep::SetReapplyEnabled(true), Ok(())),
        ];
        assert_eq!(
            tuning_text(&done, None),
            "CPU UV -5: OK\niGPU UV 0: no\nCPU Temp 90°C: OK"
        );
        // 逐核时源码只写出设置，各核的结果在日志里。
        let cores = vec![(
            RyzenStep::CoPer {
                core: 1,
                value: -10,
            },
            refused(),
        )];
        assert_eq!(tuning_text(&cores, Some("0-10")), "CPU UV cores 0-10");
        assert_eq!(tuning_text(&Vec::new(), None), "");
    }

    fn config(cores: Option<&str>) -> RyzenConfig {
        RyzenConfig {
            cpu_uv: -20,
            igpu_uv: -10,
            cpu_temp: 90,
            cpu_uv_cores: cores.map(str::to_owned),
        }
    }

    #[test]
    fn only_some_families_reapply_by_default() {
        use CpuFamily::*;
        for family in [Renoir, Mobile] {
            assert!(reapplies(family, None) && !reapplies(family, Some(0)));
        }
        for family in [Raphael, StrixPoint, Raven, Unknown] {
            assert!(!reapplies(family, None) && reapplies(family, Some(10)));
        }
        assert!(retunes_after_power(Raphael) && !retunes_after_power(Renoir));
    }

    #[test]
    fn limits_are_shown_like_the_source() {
        let mut limits = PowerLimits {
            stapm_w: 35.0,
            fast_w: 65.04,
            slow_w: 54.0,
            tctl_c: 94.6,
            apu_slow_w: None,
        };
        assert_eq!(
            limits_text(&limits),
            "SPL: 35.0W | sPPT 54.0W | fPPT 65.0W, Temp: 95°C"
        );
        limits.apu_slow_w = Some(45.0);
        assert_eq!(
            limits_text(&limits),
            "SPL: 35.0W | sPPT 54.0W | fPPT 65.0W | APU 45.0W, Temp: 95°C"
        );
    }

    #[test]
    fn set_ryzen_requires_admin_or_elevates() {
        let state = RyzenState::initial(LIMITS);
        assert_eq!(
            plan_set_ryzen(&config(None), BOTH, LIMITS, state, false, true, true, true),
            vec![RyzenStep::RunAsAdmin("uv")]
        );
        assert!(
            plan_set_ryzen(&config(None), BOTH, LIMITS, state, false, false, true, true).is_empty()
        );
        assert!(
            plan_set_ryzen(&config(None), BOTH, LIMITS, state, true, true, false, true).is_empty()
        );
    }

    #[test]
    fn set_ryzen_orders_all_core_igpu_temp_and_reapply() {
        let state = RyzenState::initial(LIMITS);
        assert_eq!(
            plan_set_ryzen(&config(None), BOTH, LIMITS, state, true, false, true, true),
            vec![
                RyzenStep::CoAll(-20),
                RyzenStep::CoGfx(-10),
                RyzenStep::CpuTemp(90),
                RyzenStep::SetReapplyEnabled(true),
            ]
        );
        let unsupported = RyzenSupport {
            cpu_uv: false,
            igpu_uv: false,
        };
        assert_eq!(
            plan_set_ryzen(
                &config(Some("5-5")),
                unsupported,
                LIMITS,
                state,
                true,
                false,
                true,
                false
            ),
            vec![RyzenStep::CpuTemp(90), RyzenStep::SetReapplyEnabled(false)]
        );
        let out = RyzenConfig {
            cpu_uv: -41,
            igpu_uv: 1,
            cpu_temp: -1,
            cpu_uv_cores: None,
        };
        assert_eq!(
            plan_set_ryzen(&out, BOTH, LIMITS, state, true, false, true, true),
            vec![RyzenStep::SetReapplyEnabled(true)]
        );
    }

    #[test]
    fn per_core_string_negates_skips_and_still_counts_cores() {
        assert_eq!(
            per_core_steps("10-x-0--45- 5 -+3", LIMITS),
            vec![
                RyzenStep::CoPer {
                    core: 0,
                    value: -10
                },
                RyzenStep::CoPer { core: 2, value: 0 },
                RyzenStep::CoPer { core: 4, value: -5 },
                RyzenStep::CoPer { core: 5, value: -3 },
            ]
        );
        // 有 cpu_uv_cores 时不再写 CoAll。
        let state = RyzenState::initial(LIMITS);
        let steps = plan_set_ryzen(
            &config(Some("15")),
            BOTH,
            LIMITS,
            state,
            true,
            false,
            true,
            true,
        );
        assert_eq!(
            steps[0],
            RyzenStep::CoPer {
                core: 0,
                value: -15
            }
        );
        assert!(!steps.contains(&RyzenStep::CoAll(-20)));
        assert!(per_core_steps("", LIMITS).is_empty());
    }

    #[test]
    fn cpu_temp_gate_skips_default_when_already_default() {
        let mut state = RyzenState::initial(LIMITS);
        assert_eq!(cpu_temp_step(96, state, LIMITS), None);
        assert_eq!(cpu_temp_step(74, state, LIMITS), None);
        assert_eq!(cpu_temp_step(97, state, LIMITS), None);
        assert_eq!(
            cpu_temp_step(75, state, LIMITS),
            Some(RyzenStep::CpuTemp(75))
        );
        state.cpu_temp = 85;
        assert_eq!(
            cpu_temp_step(96, state, LIMITS),
            Some(RyzenStep::CpuTemp(96))
        );
    }

    #[test]
    fn state_records_only_successful_nonzero_values() {
        let mut state = RyzenState::initial(LIMITS);
        state.record(RyzenStep::CoAll(-20), false);
        assert_eq!(state.cpu_uv, 0);
        state.record(
            RyzenStep::CoPer {
                core: 1,
                value: -12,
            },
            true,
        );
        assert_eq!(state.cpu_uv, -12);
        state.record(RyzenStep::CoPer { core: 2, value: 0 }, true);
        assert_eq!(state.cpu_uv, -12);
        state.record(RyzenStep::CoAll(0), true);
        assert_eq!(state.cpu_uv, 0);
        state.record(RyzenStep::CoGfx(-8), true);
        state.record(RyzenStep::CpuTemp(88), true);
        assert_eq!((state.igpu_uv, state.cpu_temp), (-8, 88));
    }

    #[test]
    fn reset_restores_only_changed_values() {
        let initial = RyzenState::initial(LIMITS);
        assert_eq!(
            plan_reset_ryzen(BOTH, LIMITS, initial),
            vec![RyzenStep::SetReapplyEnabled(false)]
        );
        let changed = RyzenState {
            cpu_uv: -20,
            igpu_uv: -10,
            cpu_temp: 88,
        };
        assert_eq!(
            plan_reset_ryzen(BOTH, LIMITS, changed),
            vec![
                RyzenStep::CoAll(0),
                RyzenStep::CoGfx(0),
                RyzenStep::CpuTemp(96),
                RyzenStep::SetReapplyEnabled(false),
            ]
        );
        let no_igpu = RyzenSupport {
            cpu_uv: true,
            igpu_uv: false,
        };
        assert_eq!(
            plan_reset_ryzen(no_igpu, LIMITS, changed)[1],
            RyzenStep::CpuTemp(96)
        );
    }
}
