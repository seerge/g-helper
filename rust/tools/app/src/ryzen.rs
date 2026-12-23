//! `ModeControl` 中经 SMU 写入的部分：没有 A0 的 AMD 机型的功耗上限（`SetRyzenPower`）、
//! 降压和温度上限（`SetRyzen`、`ResetRyzen`、`AutoRyzen`），以及定时重新套用。
//! 写入的次序和取舍来自 `asus_planner`；这里执行并记住被接受的值。

use crate::control::Control;
use crate::journal;
use crate::machine::default_power;
use crate::prefs::ModeSettings;
use crate::smu::Smu;
use crate::tuning::Past;
use asus_acpi::Firmware;
use asus_acpi::write::Extra;
use asus_planner::ppt::{CpuPowerConfig, ppt_limits, pushed_fast, smu_power_limits};
use asus_planner::ryzen_tuning::{
    Done, RyzenConfig, RyzenState, RyzenStep, RyzenSupport, cpu_temp_step, limits_text,
    plan_reset_ryzen, plan_set_ryzen, reapplies, retunes_after_power, tuning_text,
};
use asus_planner::silicon::pawn::CpuTuningLimits;
use std::time::Duration;

/// `AutoPower` 末尾的 `Task.Delay(5000)`。
const RETUNE_DELAY: Duration = Duration::from_secs(5);

fn first_error(done: Done) -> Result<(), String> {
    done.into_iter().try_for_each(|(_, result)| result)
}

impl Control {
    /// `CpuInfo` 的范围，可以用 G-Helper 的隐藏设置改。
    pub fn tuning_limits(&self) -> CpuTuningLimits {
        let mut values = [
            "min_uv",
            "max_uv",
            "min_igpu_uv",
            "max_igpu_uv",
            "min_temp",
            "max_temp",
        ]
        .map(|key| self.option(key));
        values[5] = values[5].or(Some(self.cpu.default_temperature()));
        CpuTuningLimits::from_overrides(values)
    }

    /// `cpu_uv_cores`：当前模式的每核降压，例如 `10-10-5-5`。没有界面，只能写在配置里。
    pub fn core_undervolts(&self) -> Option<String> {
        self.text(&format!("cpu_uv_cores_{}", self.mode()))
            .filter(|cores| !cores.is_empty())
    }

    /// 把某个模式的每核降压清掉；空文字盖过 G-Helper 配置中的值。
    pub fn clear_core_undervolts(&self, mode: i32) {
        let key = format!("cpu_uv_cores_{mode}");
        if self.text(&key).is_some_and(|cores| !cores.is_empty()) {
            self.set_text(&key, "");
        }
    }

    fn tuning_support(&self) -> RyzenSupport {
        RyzenSupport {
            cpu_uv: self.cpu.undervolts(),
            igpu_uv: self.cpu.undervolts_igpu(),
        }
    }

    fn ryzen_state(&self) -> RyzenState {
        let known = self.known();
        RyzenState {
            cpu_uv: known.undervolt,
            igpu_uv: known.igpu_undervolt,
            cpu_temp: known.temperature_limit,
        }
    }

    /// 选好的降压和温度上限都已经生效。
    pub fn tuning_applied(&self, settings: &ModeSettings) -> bool {
        let known = *self.known();
        let cpu = if self.core_undervolts().is_some() {
            known.cores_applied
        } else {
            !known.cores_applied && known.undervolt == settings.undervolt
        };
        let limit = settings
            .temperature_limit
            .unwrap_or(self.tuning_limits().default_temp);
        (!self.cpu.undervolts() || cpu)
            && (!self.cpu.undervolts_igpu() || known.igpu_undervolt == settings.igpu_undervolt)
            && known.temperature_limit == limit
    }

    fn open_smu(&self) -> Result<Smu, String> {
        let smu = Smu::open()?;
        self.known().family = Some(smu.family());
        Ok(smu)
    }

    /// 固件没有 A0 的 AMD 机型：功耗上限经 SMU 写入。
    pub fn smu_power(&self) -> bool {
        self.cpu.amd && self.firmware().is_some_and(|found| !found.apu_power)
    }

    /// `SetRyzenPower` 要写的 STAPM、fast 和 slow。没有打开套用、没有设过或超出范围时为 None。
    fn smu_limits(&self, settings: &ModeSettings) -> Option<[i32; 3]> {
        let (total, second) = settings.power.filter(|_| settings.apply_power)?;
        let firmware = self.firmware().filter(|_| self.smu_power())?;
        let limits = ppt_limits(&self.model);
        let (cpu, slow) = if firmware.cpu_power {
            (second, total)
        } else {
            (limits.default_cpu, second)
        };
        // 有 C1 时界面上的 fPPT 不低于另外两个值，这里写同一个数。
        let fast =
            settings.extras[Extra::FastPower as usize].map_or(-1, |fast| fast.max(total).max(slow));
        let config = CpuPowerConfig {
            limit_total: total,
            limit_cpu: cpu,
            limit_slow: slow,
            limit_fast: fast,
        };
        smu_power_limits(config, firmware.cpu_power, limits)
    }

    /// `SetPower(launchAsAdmin)`：功耗上限要经 SMU 写入，又不是管理员。
    pub(crate) fn ask_for_smu(&self) {
        if !self.administrator && self.has_smu_limits(&self.settings()) {
            crate::elevate::ask(crate::elevate::CPU);
        }
    }

    pub(crate) fn has_smu_limits(&self, settings: &ModeSettings) -> bool {
        self.smu_limits(settings).is_some()
    }

    /// `TrackTotal_Scroll` 和 `TrackSlow_Scroll`：保存功耗时一起记下被推高的 fPPT，
    /// 另外两个值以后调低，它也不跟着降。
    pub(crate) fn push_fast(&self, settings: &mut ModeSettings, total: i32, slow: i32) {
        let writes = |found: &Firmware| found.fast_power || self.smu_power();
        let Some(firmware) = self
            .firmware()
            .filter(|found| !found.cpu_power && writes(found))
        else {
            return;
        };
        let previous = settings
            .power
            .unwrap_or_else(|| default_power(&self.model, &firmware));
        let fast = &mut settings.extras[Extra::FastPower as usize];
        *fast = Some(pushed_fast(*fast, previous.0, total, slow));
    }

    /// `SetRyzenPower(true)`。外层错误表示打不开 SMU，内层是 CPU 拒绝。
    pub(crate) fn write_smu_power(&self) -> Result<Result<(), String>, String> {
        if !self.has_smu_limits(&self.settings()) {
            return Ok(Ok(()));
        }
        // 与 `Control::write` 一样，轮到自己以后才读要写的值。
        let smu = self.open_smu()?;
        let Some(limits) = self.smu_limits(&self.settings()) else {
            return Ok(Ok(()));
        };
        self.known().ryzen_power = true;
        Ok(smu.set_power_limits(limits))
    }

    /// `AutoRyzen`：打开了自动套用就写入，否则把改过的恢复默认。
    pub fn auto_tuning(&self) -> Result<(), String> {
        if !self.cpu.amd {
            return Ok(());
        }
        let mode = self.mode();
        let settings = self.settings_of(mode);
        if !settings.apply_tuning {
            return self.reset_tuning();
        }
        let undervolted = settings.undervolt != 0
            || settings.igpu_undervolt != 0
            || self.core_undervolts().is_some();
        if undervolted && self.undervolt_past() == Some(Past::Stopped) {
            self.edit_mode(mode, |settings| {
                (settings.undervolt, settings.igpu_undervolt) = (0, 0);
            });
            self.clear_core_undervolts(mode);
            return Err(crate::t!(
                "The CPU undervolt was skipped, because the laptop stopped unexpectedly after it was last applied. Set it again to use it.",
                "已略過 CPU 降壓，因為上次套用後筆電曾意外停止。要使用請重新設定。",
                "已跳过 CPU 降压，因为上次套用后笔记本曾意外停止。要使用请重新设置。"
            ));
        }
        first_error(self.write_tuning()?)
    }

    /// `ButtonApplyAdvanced_Click`：结果放进红框。
    pub fn apply_tuning(&self) -> Result<(), String> {
        let done = self.write_tuning()?;
        let cores = self.core_undervolts().filter(|_| self.cpu.undervolts());
        let text = tuning_text(&done, cores.as_deref());
        if !text.is_empty() {
            self.results().tuning = text;
        }
        first_error(done)
    }

    /// `SetRyzen`：CPU 降压（全部核心或逐核）、核显降压，再温度上限。
    fn write_tuning(&self) -> Result<Done, String> {
        let settings = self.settings();
        let limits = self.tuning_limits();
        let config = RyzenConfig {
            cpu_uv: settings.undervolt,
            igpu_uv: settings.igpu_undervolt,
            cpu_temp: settings.temperature_limit.unwrap_or(limits.default_temp),
            cpu_uv_cores: self.core_undervolts(),
        };
        let smu = self.open_smu()?;
        let steps = plan_set_ryzen(
            &config,
            self.tuning_support(),
            limits,
            self.ryzen_state(),
            true,
            false,
            true,
            settings.apply_tuning,
        );
        Ok(self.run_tuning(&smu, steps))
    }

    /// `ResetRyzen`：只恢复本程序改过的。
    pub fn reset_tuning(&self) -> Result<(), String> {
        self.known().reapply = false;
        let steps = plan_reset_ryzen(
            self.tuning_support(),
            self.tuning_limits(),
            self.ryzen_state(),
        );
        if matches!(steps[..], [RyzenStep::SetReapplyEnabled(_)]) {
            return Ok(());
        }
        first_error(self.run_tuning(&self.open_smu()?, steps))
    }

    /// 与源码一样，一项被拒绝后仍写其余各项。
    fn run_tuning(&self, smu: &Smu, steps: Vec<RyzenStep>) -> Done {
        let run = |step| {
            let result = match step {
                RyzenStep::CoPer { core, value } => {
                    self.write_undervolt(step, value, || smu.set_core_undervolt(core as i32, value))
                }
                RyzenStep::CoAll(value) => {
                    self.write_undervolt(step, value, || smu.set_undervolt(value))
                }
                RyzenStep::CoGfx(value) => {
                    self.write_undervolt(step, value, || smu.set_igpu_undervolt(value))
                }
                RyzenStep::CpuTemp(limit) => self.write_temperature(smu, limit),
                RyzenStep::SetReapplyEnabled(on) => {
                    let on = on && reapplies(smu.family(), self.option("reapply_time"));
                    self.known().reapply = on;
                    Ok(())
                }
                RyzenStep::RunAsAdmin(_) => Ok(()),
            };
            (step, result)
        };
        steps.into_iter().map(run).collect()
    }

    /// 写入前先记到磁盘，死机后才查得到。
    fn write_undervolt(
        &self,
        step: RyzenStep,
        value: i32,
        write: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        let mut state = self.ryzen_state();
        state.record(step, true);
        let record = || {
            journal::set_undervolt_record(state.cpu_uv, state.igpu_uv)
                .map_err(|error| error.to_string())
        };
        if value != 0 {
            record()?;
        }
        write()?;
        if value == 0 {
            record()?;
        }
        let mut known = self.known();
        (known.undervolt, known.igpu_undervolt) = (state.cpu_uv, state.igpu_uv);
        match step {
            RyzenStep::CoPer { .. } => known.cores_applied = true,
            RyzenStep::CoAll(_) => known.cores_applied = false,
            _ => {}
        }
        Ok(())
    }

    fn write_temperature(&self, smu: &Smu, limit: i32) -> Result<(), String> {
        smu.set_temperature_limit(limit)?;
        // 只有实测过的功耗表才拿来核对；其他 CPU 同源码一样看 SMU 是否接受。
        let found = smu.temperature_limit()?.unwrap_or(limit);
        if found != limit {
            return Err(crate::t!(
                "The CPU reports {found} °C instead of {limit} °C.",
                "CPU 回報的是 {found} °C，不是 {limit} °C。",
                "CPU 报告的是 {found} °C，不是 {limit} °C。"
            ));
        }
        self.known().temperature_limit = limit;
        Ok(())
    }

    /// 自动套用时要保持的温度上限。
    fn kept_temperature(&self) -> Option<i32> {
        let settings = self.settings();
        let limit = settings
            .temperature_limit
            .filter(|_| settings.apply_tuning)?;
        cpu_temp_step(limit, self.ryzen_state(), self.tuning_limits()).map(|_| limit)
    }

    fn keep_temperature(&self, smu: &Smu, limit: i32) -> Result<(), String> {
        if smu.temperature_limit()? != Some(limit) {
            self.write_temperature(smu, limit)?;
        }
        Ok(())
    }

    /// `AutoCPUTemp`。
    pub fn repeat_temperature_limit(&self) -> Result<(), String> {
        let Some(limit) = self.kept_temperature() else {
            return Ok(());
        };
        self.gate()?;
        self.keep_temperature(&self.open_smu()?, limit)
    }

    /// `ReapplyTimer_Elapsed`：有的 CPU 在负载下会重设温度上限。功耗上限只在本程序写过之后
    /// 才一起重写。
    pub fn reapply_tuning(&self) -> Result<(), String> {
        let limit = self.kept_temperature();
        let power = self
            .smu_limits(&self.settings())
            .filter(|_| self.known().ryzen_power);
        if limit.is_none() && power.is_none() {
            return Ok(());
        }
        self.gate()?;
        let smu = self.open_smu()?;
        let kept = limit.map_or(Ok(()), |limit| self.keep_temperature(&smu, limit));
        kept.and(power.map_or(Ok(()), |power| smu.set_power_limits(power)))
    }

    /// Raphael 系列写完功耗 5 秒后再写一次调参，并把功耗表记进日志。
    pub fn late_tuning(&self, ticket: u64) -> Result<(), String> {
        if !self.known().family.is_some_and(retunes_after_power) {
            return Ok(());
        }
        if !self.wait(ticket, RETUNE_DELAY) {
            return Ok(());
        }
        self.gate()?;
        self.auto_tuning()?;
        self.read_limits().map(drop)
    }

    /// `ReadRyzenLimits`。
    pub fn read_limits(&self) -> Result<String, String> {
        let line = limits_text(&self.open_smu()?.power_limits()?);
        journal::write(&format!("Ryzen Limits: {line}"));
        Ok(line)
    }
}
