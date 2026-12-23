//! 性能模式和每个模式自己的设置：`ModeControl.cs`、`Modes.cs` 以及 `AppConfig` 中
//! 带模式号的键。与源码一样，选择先记下来，再在后台依次写入，新的一次取消旧的。

use crate::control::{Control, curves_unsupported, ghelper_fan_curves, ghelper_int, ghelper_text};
use crate::curve_edit::{self, Curves};
use crate::journal;
use crate::prefs::{CustomMode, Memory, ModeSettings};
use crate::services;
use crate::windows_settings::{
    PlanSetting, PowerMode, balanced_plan, on_ac_power, plan_id, power_turn, read_plan_setting,
    set_plan_setting, switch_power_mode,
};
use asus_acpi::write::{
    BATTERY_LIMIT_MAX, BATTERY_LIMIT_MIN, Extra, Extras, MODE_FULL_SPEED, MODE_MANUAL,
    SavedSettings, WriteError,
};
use asus_acpi::{DeviceId, Firmware, gpu_eco_device};
use asus_planner::fan::default_curve;
use asus_planner::mode::{Line, Profiles, performance_slot, reset_request};
use asus_planner::silicon::pawn::CpuTuningLimits;
use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, PoisonError};
use std::time::{Duration, Instant};

/// `SetPerformanceMode` 和 `AutoPower` 中的等待。
const BEFORE_FANS: Duration = Duration::from_millis(100);
const BEFORE_POWER: Duration = Duration::from_millis(1000);
const BEFORE_TUNING: Duration = Duration::from_millis(500);
/// 部分机型写完曲线后要等一下再写功耗，或换一次模式让固件清除旧的功耗。
const AFTER_FANS: Duration = Duration::from_millis(500);
const AFTER_RESET: Duration = Duration::from_millis(1500);
/// 固件在切换模式约 1.5 秒后会重设温度上限（GA401QM 实测），过后再核对一次。
const TUNING_CHECK: Duration = Duration::from_millis(1500);
/// `PerformanceSilent`。
const SILENT: i32 = 2;
const CANCEL_POLL: Duration = Duration::from_millis(20);
/// `Modes.maxModes`：自定义模式的编号从 3 开始，小于这个数。
const MAX_MODES: i32 = 20;

/// 0 电池，1 接电源。
pub fn power_source() -> usize {
    usize::from(on_ac_power() != Some(false))
}

impl Control {
    pub fn memory(&self) -> Memory {
        self.memory
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn remember<R>(&self, change: impl FnOnce(&mut Memory) -> R) -> R {
        change(&mut self.memory.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// `Modes.GetCurrent`：没有选过时沿用 G-Helper 的 `performance_mode`，再否则 Balanced。
    pub fn mode(&self) -> i32 {
        self.memory()
            .mode
            .or_else(|| ghelper_int("performance_mode"))
            .filter(|mode| self.has_mode(*mode))
            .unwrap_or(0)
    }

    fn customs(&self) -> BTreeMap<i32, CustomMode> {
        self.memory().custom.unwrap_or_else(imported_customs)
    }

    /// 先把 G-Helper 的自定义模式记成自己的，再改。
    fn edit_customs<R>(&self, change: impl FnOnce(&mut BTreeMap<i32, CustomMode>) -> R) -> R {
        self.remember(|memory| change(memory.custom.get_or_insert_with(imported_customs)))
    }

    fn profiles(&self) -> Profiles {
        let customs = self.customs();
        Profiles {
            custom: customs.iter().map(|(id, mode)| (*id, mode.base)).collect(),
        }
    }

    /// `Modes.GetList`：Silent、Balanced、Turbo，然后是自定义模式。
    pub fn mode_list(&self) -> Vec<i32> {
        self.profiles().slots()
    }

    /// `Modes.GetNext`。
    pub fn next_mode(&self, back: bool) -> i32 {
        self.profiles().next(self.mode(), back)
    }

    /// `Modes.Exists`。
    pub fn has_mode(&self, mode: i32) -> bool {
        self.profiles().base(mode) >= 0
    }

    /// `Modes.GetCurrentBase`：写给固件的模式。
    pub fn base(&self) -> i32 {
        self.profiles().base(self.mode())
    }

    /// `Modes.GetName`。
    pub fn mode_name(&self, mode: i32) -> String {
        match mode {
            0..=2 => crate::control::mode_name(mode),
            _ => self
                .customs()
                .remove(&mode)
                .map(|custom| custom.name)
                .unwrap_or_default(),
        }
    }

    /// `Modes.Add`：复制当前模式的设置，温度上限、降压和 XG Mobile 的曲线除外。编号用完时返回 None。
    pub fn add_mode(&self) -> Option<i32> {
        let settings = ModeSettings {
            undervolt: 0,
            igpu_undervolt: 0,
            temperature_limit: None,
            apply_tuning: false,
            xgm_fan: None,
            ..self.settings()
        };
        let base = self.base();
        self.insert_mode(|id| CustomMode {
            base,
            name: format!("Custom {}", id - 2),
            settings: Some(settings),
        })
    }

    fn insert_mode(&self, create: impl FnOnce(i32) -> CustomMode) -> Option<i32> {
        self.edit_customs(|customs| {
            let id = (3..MAX_MODES).find(|id| !customs.contains_key(id))?;
            customs.insert(id, create(id));
            Some(id)
        })
    }

    /// `Modes.Remove`。
    pub fn remove_mode(&self, mode: i32) {
        self.edit_customs(|customs| customs.remove(&mode));
        self.clear_core_undervolts(mode);
    }

    /// `ComboModes_TextChanged`：照输入的原样保存。
    pub fn rename_mode(&self, mode: i32, name: &str) {
        self.edit_customs(|customs| {
            if let Some(custom) = customs.get_mut(&mode) {
                name.clone_into(&mut custom.name);
            }
        });
    }

    /// `InitFullSpeed`：固件有全速模式而列表里没有时加上。
    pub fn add_full_speed(&self) {
        let status = self.read_scalar(DeviceId::VIVOBOOK_MODE).unwrap_or(-1);
        if self.profiles().full_speed_slot(status).is_some() {
            self.insert_mode(|_| CustomMode {
                base: MODE_FULL_SPEED,
                name: String::from("Full Speed"),
                settings: Some(ModeSettings::default()),
            });
        }
    }

    /// `PerformanceKey`：0 电池，1 接电源；打开了 `usbc_profile` 时 2 为 USB-C 充电器。
    fn mode_source(&self) -> usize {
        let line = match on_ac_power() {
            Some(true) => Line::Online,
            Some(false) => Line::Offline,
            None => Line::Unknown,
        };
        let usbc = self.is("usbc_profile");
        let charger = (usbc && line == Line::Online)
            .then(|| self.read_scalar(DeviceId::CHARGER_MODE))
            .flatten();
        performance_slot(line, charger, usbc)
    }

    /// `Modes.SetCurrent`：同时记作当前电源的模式。已经删除的模式换成 Balanced。
    pub fn select_mode(&self, mode: i32) {
        let mode = if self.has_mode(mode) { mode } else { 0 };
        let source = self.mode_source();
        self.remember(|memory| {
            memory.mode = Some(mode);
            match memory.performance.get_mut(source) {
                Some(saved) => *saved = Some(mode),
                None => {
                    memory.options.insert(source_key(source), mode);
                }
            }
        });
    }

    /// `AutoPerformance`：当前电源上次用的模式；没有就保持现在的，并记作这个电源的模式。
    /// 返回有没有上次用的模式。
    pub fn select_mode_for_source(&self) -> bool {
        let source = self.mode_source();
        let saved = self.memory().performance.get(source).copied().flatten();
        let mode = saved
            .or_else(|| self.option(&source_key(source)))
            .filter(|mode| *mode >= 0);
        self.select_mode(mode.unwrap_or_else(|| self.mode()));
        mode.is_some()
    }

    pub fn settings(&self) -> ModeSettings {
        self.settings_of(self.mode())
    }

    pub(crate) fn settings_of(&self, mode: i32) -> ModeSettings {
        let own = match self.memory().modes.get(mode as usize) {
            Some(settings) => *settings,
            None => self.customs().get(&mode).and_then(|mode| mode.settings),
        };
        own.unwrap_or_else(|| self.imported(mode))
    }

    fn imported(&self, mode: i32) -> ModeSettings {
        let firmware = self.firmware().unwrap_or_default();
        imported(mode, &firmware, self.cpu.amd, self.tuning_limits())
    }

    /// `AppConfig.SetMode`：改一个模式的设置。`mode` 是提出改动时的模式：轮到写的时候，
    /// 选中的可能已经是另一个了。
    pub fn edit_mode(&self, mode: i32, change: impl FnOnce(&mut ModeSettings)) {
        let mut settings = self.settings_of(mode);
        change(&mut settings);
        if mode <= 2 {
            self.remember(|memory| memory.modes[mode as usize] = Some(settings));
        } else {
            self.edit_customs(|customs| {
                if let Some(custom) = customs.get_mut(&mode) {
                    custom.settings = Some(settings);
                }
            });
        }
    }

    /// 没有设过时是 None，这时不写固件。
    pub fn saved_charge_limit(&self) -> Option<i32> {
        self.memory()
            .charge_limit
            .or_else(|| ghelper_int("charge_limit"))
            .filter(|limit| (BATTERY_LIMIT_MIN..=BATTERY_LIMIT_MAX).contains(limit))
    }

    pub fn charge_limit(&self) -> i32 {
        self.saved_charge_limit().unwrap_or(BATTERY_LIMIT_MAX)
    }

    /// 把给定的设置换成写入层的格式。
    pub fn firmware_settings(&self, settings: &ModeSettings) -> SavedSettings {
        let firmware = self.firmware().unwrap_or_default();
        // 与源码一样，超出机型范围的功耗不写。
        let power = settings.power.filter(|power| {
            settings.apply_power
                && (firmware.has_power() || firmware.fast_power)
                && accepts(&firmware, self.cpu.amd, *power)
        });
        // `IsManualModeRequired`。
        let manual = self.model.needs_manual_mode() || self.is("manual_mode");
        SavedSettings {
            charge_limit: self.charge_limit(),
            mode: if manual && settings.apply_power {
                MODE_MANUAL
            } else {
                self.base()
            },
            curves: settings.fans.filter(|_| settings.apply_fans),
            power_limit: power,
            mid_curve: settings.mid_fan.filter(|_| settings.apply_fans),
            extras: Extras(settings.extras),
            fan_scale: self.option("fan_scale").unwrap_or(100),
        }
    }

    /// `IsFanRequired`：有的机型写功耗之前必须先写曲线，没有打开“套用风扇曲线”也写。
    fn forces_fans(&self, settings: &ModeSettings) -> bool {
        !settings.apply_fans && self.model.needs_fans_for_power()
    }

    /// 写功耗时固件里该有的设置：`forces_fans` 时带上曲线。
    fn complete(&self, settings: &ModeSettings) -> SavedSettings {
        let wanted = self.firmware_settings(settings);
        if !self.forces_fans(settings) {
            return wanted;
        }
        // `LoadProfile`：没有存过时是固件的默认曲线，读不到才用源码写死的。
        let base = self.base();
        let firmware = self.firmware_fan_curves(base);
        let default = || [default_curve(base, false), default_curve(base, true)];
        SavedSettings {
            curves: settings
                .fans
                .or(firmware.map(|curves| curves.main))
                .or_else(|| Some(default())),
            mid_curve: settings.mid_fan.or(firmware.and_then(|curves| curves.mid)),
            ..wanted
        }
    }

    /// 源码不看固件的回答，被拒绝后接着做下一项；这里另外记下第一个错误，最后报告。
    /// 写不回先前的值时已经锁定，立刻停下。
    fn carry_on(
        &self,
        refused: &mut Option<String>,
        result: Result<(), String>,
    ) -> Result<bool, String> {
        match result {
            Ok(()) => Ok(true),
            Err(error) if self.locked() => Err(error),
            Err(error) => {
                refused.get_or_insert(error);
                Ok(false)
            }
        }
    }

    /// `PowerLimit Fix`：有的机型写了曲线、但没有套用功耗时，要隔一秒补写功耗。
    fn needs_power_fix(&self) -> bool {
        let settings = self.settings();
        self.firmware_settings(&settings).curves.is_some()
            && !settings.apply_power
            && (self.model.needs_power_for_fans() || self.xgm_fan_active())
    }

    fn write_power_fix(&self) -> Result<(), String> {
        self.write(|writer| writer.write_power_fix())
    }

    /// 有功耗上限要写，经固件或经 SMU。
    fn limits_power(&self, settings: &ModeSettings) -> bool {
        self.firmware_settings(settings).power_limit.is_some() || self.has_smu_limits(settings)
    }

    /// `AutoBattery`：一次充满期间保持 100%，否则写用户的上限；没有设过就不写。
    pub fn write_charge(&self) -> Result<(), String> {
        if !self.memory().charge_full && self.saved_charge_limit().is_none() {
            return Ok(());
        }
        self.gate()?;
        let result = self.write(|writer| {
            let mut settings = self.firmware_settings(&ModeSettings::default());
            if self.memory().charge_full {
                settings.charge_limit = BATTERY_LIMIT_MAX;
            }
            writer.write_charge_limit(&settings)
        });
        self.known().charge = result.is_ok();
        result
    }

    /// 开始一次新的模式写入；之前还没做完的会停下。
    pub fn begin_mode(&self) -> u64 {
        self.ticket.fetch_add(1, Ordering::AcqRel) + 1
    }

    /// 停下还没做完的模式写入。`seen` 之后又开始了新的一次时不动它。
    fn stop_mode(&self, seen: u64) {
        let order = (Ordering::AcqRel, Ordering::Acquire);
        let _ = self
            .ticket
            .compare_exchange(seen, seen + 1, order.0, order.1);
    }

    fn superseded(&self, ticket: u64) -> bool {
        self.ticket.load(Ordering::Acquire) != ticket
    }

    /// 等待期间有新的写入就返回 false。
    pub(crate) fn wait(&self, ticket: u64, time: Duration) -> bool {
        let end = Instant::now() + time;
        while Instant::now() < end {
            if self.superseded(ticket) {
                return false;
            }
            std::thread::sleep(CANCEL_POLL);
        }
        !self.superseded(ticket)
    }

    /// `WaitForApply`：切换独显之前等模式和显卡频率写完。
    pub fn wait_for_mode(&self) {
        for turn in [&self.applying, &self.clocking] {
            drop(turn.lock().unwrap_or_else(PoisonError::into_inner));
        }
    }

    /// `SetPerformanceMode` 的后台部分。`accepted` 在固件接受模式和曲线后调用一次。
    /// 返回 false 表示被更新的一次取消。从头到尾要一两秒，途中设置可能又改过，
    /// 所以每一项都到写的时候才读，与源码一样。
    /// `asked`：用户选的模式，显卡频率写不进去时可以要求管理员权限。
    pub fn apply_mode(
        self: &Arc<Self>,
        ticket: u64,
        asked: bool,
        accepted: impl FnOnce(),
    ) -> Result<bool, String> {
        let _turn = self.applying.lock().unwrap_or_else(PoisonError::into_inner);
        if self.superseded(ticket) {
            return Ok(false);
        }
        self.gate()?;
        let (mode, base) = (self.mode(), self.base());
        let known = *self.known();
        if self.model.needs_mode_reset()
            && known.custom_power
            && known.written_mode == Some(base)
            && !self.settings().apply_power
        {
            let reset = self.write(|writer| {
                writer.write_mode(&SavedSettings {
                    mode: i32::from(base != 1),
                    ..self.firmware_settings(&self.settings())
                })
            });
            if let Err(error) = reset {
                if self.locked() {
                    return Err(error);
                }
                log("mode reset", Err(error));
            }
            if !self.wait(ticket, AFTER_RESET) {
                return Ok(false);
            }
        }
        if self.is("status_mode") {
            log(
                "status mode",
                self.write(|writer| writer.write_status_mode(base == SILENT)),
            );
        }
        let mut refused = None;
        let written =
            self.write(|writer| writer.write_mode(&self.firmware_settings(&self.settings())));
        let accepts_mode = self.carry_on(&mut refused, written)?;
        {
            let mut known = self.known();
            if accepts_mode {
                known.written_mode = Some(base);
            }
            known.custom_power = false;
        }
        self.apply_windows(base);
        // 唤醒独显要等一会儿：曲线、功耗和下一次换模式都不等它。
        let control = Arc::clone(self);
        std::thread::spawn(move || log("GPU clocks", control.write_clocks(asked, false)));
        if !self.wait(ticket, BEFORE_FANS) {
            return Ok(false);
        }
        log("XG Mobile fan", self.write_xgm_fan());
        let power_fix = self.needs_power_fix();
        self.carry_on(&mut refused, self.write_curves(false))?;
        if self.superseded(ticket) {
            return Ok(false);
        }
        if refused.is_none() {
            accepted();
        }
        if !self.wait(ticket, BEFORE_POWER) {
            return Ok(false);
        }
        if power_fix {
            log("power limit fix", self.write_power_fix());
        }
        let settings = self.settings();
        if self.limits_power(&settings) {
            if self.forces_fans(&settings) {
                self.carry_on(&mut refused, self.write_curves(true))?;
                if !self.wait(ticket, AFTER_FANS) {
                    return Ok(false);
                }
            }
            match self.write_smu_power() {
                Ok(Ok(())) => {}
                Ok(Err(error)) => refused = refused.or(Some(error)),
                // 没有驱动或不是管理员：源码也不提示，只有用户自己改数值时才说明。
                Err(error) => log("CPU power limit", Err(error)),
            }
        }
        self.carry_on(&mut refused, self.write_limits())?;
        if !self.wait(ticket, BEFORE_TUNING) {
            return Ok(false);
        }
        log("GPU power", self.write_extras(&Extra::GPU));
        if self.settings().apply_power {
            log("cross power", self.write_extras(&Extra::CROSS));
        }
        log("CPU tuning", self.auto_tuning());
        if let Some(command) = self.text(&format!("mode_command_{mode}")) {
            journal::write(&format!("mode command: {command}"));
            if !services::run_in_shell(&command, self.administrator) {
                journal::write("mode command: could not be started");
            }
        }
        let settings = self.settings();
        if settings.apply_tuning && settings.temperature_limit.is_some() {
            if !self.wait(ticket, TUNING_CHECK) {
                return Ok(false);
            }
            log("CPU temperature limit", self.repeat_temperature_limit());
        }
        refused.map_or(Ok(true), Err)
    }

    /// `AutoFans`：只写曲线，不重写模式。
    pub fn write_fans(&self) -> Result<(), String> {
        log("XG Mobile fan", self.write_xgm_fan());
        self.gate()?;
        self.write_curves(false)
    }

    /// 只写曲线以后的 `PowerLimit Fix`。源码放在 `Task.Run` 里，后面的改动不等这一秒。
    pub fn late_power_fix(&self) -> Result<(), String> {
        if !self.needs_power_fix() {
            return Ok(());
        }
        std::thread::sleep(BEFORE_POWER);
        self.gate()?;
        self.write_power_fix()
    }

    /// `SetPower`：只写功耗上限。
    pub fn write_power(&self) -> Result<(), String> {
        self.gate()?;
        let settings = self.settings();
        if !self.limits_power(&settings) {
            return Ok(());
        }
        if self.forces_fans(&settings) {
            // 源码不看曲线有没有被接受，照样写功耗；不支持曲线时写在风扇窗口里。
            let result = self.write_curves(true);
            if self.locked() {
                return result;
            }
            log("fan curves", result);
            std::thread::sleep(AFTER_FANS);
        }
        let smu = self.write_smu_power().and_then(|written| written);
        self.write_limits()?;
        smu
    }

    /// 写现在这个模式的曲线；没有设过或没有打开套用时不写，`forced` 时照样写。
    fn write_curves(&self, forced: bool) -> Result<(), String> {
        let wanted = || {
            let settings = self.settings();
            if forced {
                self.complete(&settings)
            } else {
                self.firmware_settings(&settings)
            }
        };
        if wanted().curves.is_none() {
            return Ok(());
        }
        self.write(|writer| {
            let result = writer.write_curves(&wanted());
            match result {
                Ok(()) => self.results().fans.clear(),
                Err(WriteError::FanCurvesUnsupported) => {
                    self.results().fans = curves_unsupported();
                }
                Err(_) => {}
            }
            result
        })
    }

    /// 写现在这个模式的功耗上限；没有设过或没有打开套用时不写。
    fn write_limits(&self) -> Result<(), String> {
        let wanted = || self.complete(&self.settings());
        if wanted().power_limit.is_none() {
            return Ok(());
        }
        self.write(|writer| writer.write_power(&wanted()))?;
        self.known().custom_power = self.reports_custom_power();
        Ok(())
    }

    /// `customPower`：只有 A0 和 B0 算，经 SMU 写的不算。
    fn reports_custom_power(&self) -> bool {
        self.firmware().is_some_and(|found| found.has_power())
    }

    /// 标题上的瓦数（`SetModeLabel`）；没有写过时为 0。
    pub fn custom_watts(&self, settings: &ModeSettings) -> i32 {
        let firmware = self.firmware().unwrap_or_default();
        match settings.power.filter(|_| settings.apply_power) {
            Some((_, cpu)) if firmware.cpu_power => cpu,
            Some((total, _)) if firmware.apu_power => total,
            _ => 0,
        }
    }

    /// `ShutdownReset`、`SleepReset`：有的机型关机或睡眠前要写回模式。
    pub fn reset_mode(&self, sleep: bool) -> Result<(), String> {
        let key = if sleep {
            "sleep_reset"
        } else {
            "shutdown_reset"
        };
        if reset_request(&self.model, sleep, self.is(key), self.base()).is_none() {
            return Ok(());
        }
        self.gate()?;
        self.write(|writer| writer.write_mode_reset(if sleep { self.base() } else { 0 }))
    }

    /// `SetGPUPower` 和 `SetCrossPower`。
    pub fn write_extras(&self, group: &[Extra]) -> Result<(), String> {
        let firmware = self.firmware().unwrap_or_default();
        let wanted = || {
            let mut extras = Extras(self.settings().extras);
            for extra in Extra::CROSS {
                // `InitPower` 打开窗口时就存下滑杆的位置，所以没有动过的也写。
                extras.0[extra as usize].get_or_insert(self.extra_value(extra, None));
            }
            extras
        };
        let found = wanted();
        if group
            .iter()
            .all(|extra| found.within(&firmware, *extra).is_none())
        {
            return Ok(());
        }
        self.gate()?;
        self.write(|writer| writer.write_extras(&wanted(), group))
    }

    /// `SetFanHysteresis`。
    pub fn write_hysteresis(&self) -> Result<(), String> {
        self.gate()?;
        self.write(|writer| writer.write_hysteresis(&Extras(self.settings().extras)))
    }

    /// `SetGPUClocks`：当前模式的显卡频率，`reset` 时写默认值。没有设过，或者节能模式下没有独显时
    /// 跳过。`asked` 时写不进去就要求管理员权限。
    pub fn write_clocks(&self, asked: bool, reset: bool) -> Result<(), String> {
        // 轮到自己时才读设置：连着换模式时，最后写的一定是现在这个模式的。
        let _turn = self.clocking.lock().unwrap_or_else(PoisonError::into_inner);
        let settings = self.settings();
        let (offsets, limit) = if reset {
            (Some((0, 0)), Some(0))
        } else {
            (settings.clocks, settings.clock_limit)
        };
        if offsets.is_none() && limit.is_none()
            || self.read_scalar(gpu_eco_device(self.model.is_vivo_zen_pro())) == Some(1)
        {
            return Ok(());
        }
        self.gate()?;
        let clocks = self.nvidia_clocks()?;
        clocks.wake();
        // 各写各的，一个失败不影响另一个。只设过一个时，源码把另一个当作 -1 写：
        // 上一个模式留下的频率上限就此解除。
        let results = [
            clocks.set_offsets(offsets.unwrap_or((-1, -1))),
            clocks.set_limit(limit.unwrap_or(-1)),
        ];
        self.clock_writes.fetch_add(1, Ordering::AcqRel);
        let errors: Vec<_> = results.into_iter().filter_map(Result::err).collect();
        if errors.is_empty() {
            return Ok(());
        }
        // 驱动对非管理员返回 NVAPI_INVALID_USER_PRIVILEGE。
        if !self.administrator {
            if asked {
                crate::elevate::ask(crate::elevate::GPU);
            }
            return Err(crate::control::clocks_need_administrator());
        }
        Err(errors.join(" "))
    }

    /// `ButtonReset_Click`：`mode` 恢复出厂设置。CPU 睿频保持不变，与源码相同。
    /// `seen` 是按下时的编号。返回 false 表示途中换了模式，只改了存着的设置。
    pub fn factory_defaults(
        &self,
        mode: i32,
        seen: u64,
        firmware: Option<Curves>,
    ) -> Result<bool, String> {
        // `gpuVisible`：节能模式下，或者没有 NVIDIA 独显时，显卡的设置留着不动。
        let gpu = self.read_scalar(gpu_eco_device(self.model.is_vivo_zen_pro())) != Some(1)
            && self.nvidia_clocks().is_ok();
        let xgm = self.has_xgm_fan();
        // 取消还没写完的模式，免得它在后面又写回旧曲线。
        self.stop_mode(seen);
        let _turn = self.applying.lock().unwrap_or_else(PoisonError::into_inner);
        self.edit_mode(mode, |settings| {
            *settings = ModeSettings {
                fans: firmware.map(|curves| curves.main),
                mid_fan: firmware.and_then(|curves| curves.mid),
                xgm_fan: if xgm {
                    firmware.map(|curves| curves.main[0])
                } else {
                    settings.xgm_fan
                },
                boost: settings.boost,
                power: settings.power,
                extras: Extra::ALL.map(|extra| {
                    let kept = extra == Extra::FastPower || !gpu && Extra::GPU.contains(&extra);
                    settings.extras[extra as usize].filter(|_| kept)
                }),
                clocks: settings.clocks.filter(|_| !gpu),
                clock_limit: settings.clock_limit.filter(|_| !gpu),
                ..ModeSettings::default()
            };
        });
        if self.mode() != mode {
            // 固件里现在是另一个模式，由它自己的那一次写。显卡频率除外：没有设过频率的模式不写，
            // 原来那个模式的就一直留在驱动里。
            let now = self.settings();
            if gpu && now.clocks.is_none() && now.clock_limit.is_none() {
                log("GPU clocks", self.write_clocks(true, true));
            }
            return Ok(false);
        }
        log("CPU tuning", self.reset_tuning());
        log("XG Mobile", self.reset_xgm());
        self.write(|writer| writer.write_mode(&self.firmware_settings(&ModeSettings::default())))?;
        log(
            "power mode",
            switch_power_mode(PowerMode::default_for(self.base()), self.power_plan()),
        );
        if gpu {
            log("GPU clocks", self.write_clocks(true, true));
        }
        Ok(true)
    }

    /// `scheme_N`、`scheme_usbc_N`：这个模式用的电源计划。没有界面，只能写在配置里。
    pub(crate) fn power_plan(&self) -> Option<u128> {
        let mode = self.mode();
        let plan = |key| plan_id(&self.text(&format!("{key}_{mode}"))?);
        let usbc =
            plan("scheme_usbc").filter(|_| on_ac_power() == Some(true) && self.on_usbc_charger());
        usbc.or_else(|| plan("scheme"))
    }

    /// 模式带来的 Windows 设置：电源模式、PCIe 省电、待机联网和睿频。
    /// `skip_powermode` 只保留睿频。
    fn apply_windows(&self, base: i32) {
        let _turn = power_turn();
        let settings = self.settings();
        let managed = !self.is("skip_powermode");
        if managed {
            let power = settings
                .power_mode
                .map_or(PowerMode::default_for(base), PowerMode::from_index);
            log("power mode", switch_power_mode(power, self.power_plan()));
        }
        let wanted = |key| (managed && self.option(key) != Some(0)).then_some(0);
        let plans = [
            (PlanSetting::PcieLinkState, wanted("aspm")),
            (PlanSetting::StandbyNetwork, wanted("standby_networking")),
            (PlanSetting::Boost, settings.boost),
        ];
        for (plan, value) in plans {
            let Some(value) = value else { continue };
            // `SetBalancedASPM`。
            if plan == PlanSetting::PcieLinkState && !balanced_plan() {
                continue;
            }
            let result = read_plan_setting(plan).and_then(|now| {
                let target = plan.target(value, now);
                if now == target {
                    return Ok(());
                }
                set_plan_setting(plan, target)
                    .map(drop)
                    .map_err(|error| format!("{error:?}"))
            });
            log(&format!("{plan:?}"), result);
        }
    }
}

fn log(what: &str, result: Result<(), String>) {
    if let Err(error) = result {
        journal::write(&format!("{what}: {error}"));
    }
}

/// `performance_N`；0 和 1 另有字段，只有 2 存在其余设置里。
fn source_key(source: usize) -> String {
    format!("performance_{source}")
}

/// 两个值都在机型范围内，而且固件有功耗端点，或者能经 SMU 写。
fn accepts(firmware: &Firmware, amd: bool, (total, second): (i32, i32)) -> bool {
    let within = |(low, high): (i32, i32), watts| (low..=high).contains(&watts);
    (firmware.has_power() || amd)
        && within(firmware.total_range, total)
        && within(firmware.second_range(), second)
}

/// G-Helper 配置中的键。
fn extra_key(extra: Extra) -> &'static str {
    match extra {
        Extra::GpuPower => "gpu_power",
        Extra::GpuBoost => "gpu_boost",
        Extra::GpuTemperature => "gpu_temp",
        Extra::CrossLoad => "limit_crossload",
        Extra::GpuToCpu => "limit_gpucpu",
        Extra::CpuTemperature => "limit_cputemp",
        Extra::FastPower => "limit_fast",
        Extra::HysteresisUp => "hysteresis_up",
        Extra::HysteresisDown => "hysteresis_down",
    }
}

/// G-Helper 配置中的自定义模式。
fn imported_customs() -> BTreeMap<i32, CustomMode> {
    (3..MAX_MODES)
        .filter_map(|id| {
            let base = ghelper_int(&format!("mode_base_{id}"))
                .filter(|base| (0..=MODE_FULL_SPEED).contains(base))?;
            let custom = CustomMode {
                base,
                name: ghelper_text(&format!("mode_name_{id}")).unwrap_or_default(),
                settings: None,
            };
            Some((id, custom))
        })
        .collect()
}

/// G-Helper 配置中该模式的设置，用作第一次运行时的初值。
fn imported(mode: i32, firmware: &Firmware, amd: bool, limits: CpuTuningLimits) -> ModeSettings {
    let int = |key: &str| ghelper_int(&format!("{key}_{mode}"));
    let on = |key| int(key) == Some(1);
    let curves = ghelper_fan_curves(mode).filter(|curves| {
        curves
            .main
            .iter()
            .all(|curve| curve_edit::check(curve).is_ok())
    });
    let fans = curves.map(|curves| curves.main);
    let second = if firmware.cpu_power {
        "limit_cpu"
    } else {
        "limit_slow"
    };
    let power = int("limit_total")
        .map(|total| (total, int(second).unwrap_or(total)))
        .filter(|power| accepts(firmware, amd, *power));
    let step = |key, low: i32, high| int(key).unwrap_or(0).min(high).max(low);
    ModeSettings {
        fans,
        mid_fan: curves
            .and_then(|curves| curves.mid)
            .filter(|curve| curve_edit::check(curve).is_ok()),
        xgm_fan: curves
            .and_then(|curves| curves.xgm)
            .filter(|curve| curve_edit::check(curve).is_ok()),
        apply_fans: fans.is_some() && on("auto_apply"),
        power,
        apply_power: power.is_some() && on("auto_apply_power"),
        boost: int("auto_boost").and_then(|boost| u32::try_from(boost).ok()),
        power_mode: ghelper_text(&format!("powermode_{mode}"))
            .and_then(|guid| PowerMode::parse(&guid))
            .map(PowerMode::index),
        undervolt: step("cpu_uv", limits.min_cpu_uv, limits.max_cpu_uv),
        igpu_undervolt: step("igpu_uv", limits.min_igpu_uv, limits.max_igpu_uv),
        temperature_limit: int("cpu_temp")
            .filter(|limit| (limits.min_temp..limits.default_temp).contains(limit)),
        apply_tuning: on("auto_uv"),
        clocks: int("gpu_core").zip(int("gpu_memory")),
        clock_limit: int("gpu_clock_limit").map(|limit| {
            if limit >= asus_planner::silicon::nvidia::MAX_CLOCK_MHZ {
                0
            } else {
                limit
            }
        }),
        extras: Extra::ALL.map(|extra| {
            // 没有 C1 时 fPPT 仍经 SMU 写。
            let hidden = extra == Extra::FastPower && amd && !firmware.apu_power;
            let (low, high) = firmware
                .extra(extra)
                .or(hidden.then_some(firmware.total_range))?;
            int(extra_key(extra)).filter(|value| (low..=high).contains(value))
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control::tests::firmware;
    use std::cell::Cell;
    use std::rc::Rc;

    #[test]
    fn custom_modes_keep_their_own_settings() {
        let memory = Memory {
            custom: Some(BTreeMap::new()),
            mode: Some(2),
            ..Memory::default()
        };
        let model = asus_model::ModelIdentity::new("TEST", "");
        let control = Control::new(model, memory);
        control.edit_mode(2, |settings| {
            settings.power = Some((40, 45));
            settings.undervolt = -10;
            settings.apply_tuning = true;
        });
        // 复制当前模式，降压除外；底层模式不变。
        let id = control.add_mode().unwrap();
        control.select_mode(id);
        assert_eq!((id, control.mode(), control.base()), (3, 3, 2));
        assert_eq!(control.mode_name(3), "Custom 1");
        let copied = control.settings();
        assert_eq!((copied.power, copied.undervolt), (Some((40, 45)), 0));
        assert!(!copied.apply_tuning);
        control.edit_mode(3, |settings| settings.power = Some((60, 60)));
        control.rename_mode(3, "Night");
        assert_eq!(control.mode_name(3), "Night");
        assert_eq!(control.mode_list(), [2, 0, 1, 3]);
        assert_eq!((control.next_mode(false), control.next_mode(true)), (2, 1));
        // 删掉以后还记着它的地方换成 Balanced，原来的模式不受影响。
        control.remove_mode(3);
        assert_eq!(control.mode(), 0);
        control.select_mode_for_source();
        assert_eq!(control.mode(), 0);
        control.select_mode(2);
        assert_eq!(control.settings().power, Some((40, 45)));
        for id in 3..MAX_MODES {
            assert_eq!(control.add_mode(), Some(id));
        }
        assert_eq!(control.add_mode(), None);
    }

    /// 换模式要写一秒多，途中用户又改了设置，两边还会排队等着写。每一项写下的都要是
    /// 轮到它时存着的值，否则固件里最后留下的是旧的。这里每轮到一次就改一遍设置。
    #[test]
    fn every_write_takes_the_settings_stored_when_its_turn_comes() {
        let memory = Memory {
            custom: Some(BTreeMap::new()),
            ..Memory::default()
        };
        let model = asus_model::ModelIdentity::new("TEST", "1");
        let control = Arc::new(Control::new(model, memory));
        let mut found = Firmware {
            performance: true,
            apu_power: true,
            fan_curve: true,
            total_range: (5, 150),
            ..Firmware::default()
        };
        for extra in [Extra::GpuBoost, Extra::HysteresisUp, Extra::HysteresisDown] {
            found.extras[extra as usize] = Some((1, 100));
        }
        control.firmware.set(found).unwrap();
        // 不动这台电脑的 Windows 设置和 XG Mobile。
        control.set_option("skip_powermode", 1);
        control.set_option("xgm_fan", 0);

        let store = |control: &Control, value: u8| {
            let mut curve = [30, 40, 50, 60, 70, 80, 90, 100, 0, 0, 0, 0, 0, 0, 0, 0];
            curve[15] = value;
            let watts = i32::from(value);
            control.edit_mode(0, |settings| {
                *settings = ModeSettings {
                    fans: Some([curve; 2]),
                    apply_fans: true,
                    power: Some((watts, watts)),
                    apply_power: true,
                    extras: [Some(watts); Extra::COUNT],
                    ..ModeSettings::default()
                };
            });
            control.remember(|memory| memory.charge_limit = Some(watts));
        };
        let turn = Rc::new(Cell::new(40));
        store(&control, turn.get());
        let ticket = control.begin_mode();
        firmware::replace({
            let (control, turn) = (Arc::clone(&control), Rc::clone(&turn));
            move || {
                turn.set(turn.get() + 1);
                store(&control, turn.get());
                // 功耗写完就停下，后面几项会碰到真正的硬件。
                if turn.get() == 43 {
                    control.begin_mode();
                }
            }
        });
        let last = |device, byte: usize| firmware::written(device).last().unwrap()[byte];

        // 依次写模式、曲线和功耗。
        assert_eq!(control.apply_mode(ticket, false, || {}), Ok(false));
        assert_eq!(last(DeviceId::CPU_FAN_CURVE, 15), 42);
        assert_eq!(last(DeviceId::GPU_FAN_CURVE, 15), 42);
        assert_eq!(last(DeviceId::PPT_APU_SUSTAINED, 0), 43);
        // 用户自己的改动。
        control.write_fans().unwrap();
        assert_eq!(last(DeviceId::CPU_FAN_CURVE, 15), 44);
        control.write_power().unwrap();
        assert_eq!(last(DeviceId::PPT_APU_SUSTAINED, 0), 45);
        control.write_extras(&Extra::GPU).unwrap();
        assert_eq!(last(DeviceId::PPT_GPU_BOOST, 0), 46);
        control.write_hysteresis().unwrap();
        assert_eq!(last(DeviceId::FAN_HYSTERESIS, 0), 47);
        control.write_charge().unwrap();
        assert_eq!(last(DeviceId::BATTERY_LIMIT, 0), 48);
    }

    /// 读出厂曲线和显卡状态要一会儿，途中可能换了模式。
    #[test]
    fn factory_defaults_reset_the_mode_that_was_asked_for() {
        let model = asus_model::ModelIdentity::new("TEST", "");
        let memory = Memory {
            custom: Some(BTreeMap::new()),
            ..Memory::default()
        };
        let control = Control::new(model, memory);
        for mode in [SILENT, 1] {
            control.edit_mode(mode, |settings| {
                settings.clocks = Some((100, 200));
                settings.fans = Some([[50; 16]; 2]);
                settings.apply_fans = true;
            });
        }
        control.select_mode(SILENT);
        let asked = control.begin_mode();
        control.select_mode(1);
        let turbo = control.begin_mode();
        assert_eq!(control.factory_defaults(SILENT, asked, None), Ok(false));
        assert!(!control.settings_of(SILENT).apply_fans);
        assert_eq!(control.settings_of(SILENT).fans, None);
        assert!(control.settings().apply_fans);
        assert_eq!(control.settings().fans, Some([[50; 16]; 2]));
        // 新模式的写入没有被取消；没有换模式时，还没写完的会停下。
        assert!(!control.superseded(turbo));
        assert!(control.factory_defaults(1, turbo, None).is_err());
        assert!(control.superseded(turbo));
    }

    /// 0.295.2 存了 XG Mobile 的曲线，却没有记下 `xgm_fan`。
    #[test]
    fn an_xg_mobile_curve_counts_until_the_window_opened_without_one() {
        let memory = Memory {
            custom: Some(BTreeMap::new()),
            ..Memory::default()
        };
        let model = asus_model::ModelIdentity::new("TEST", "");
        let control = Control::new(model, memory);
        control.edit_mode(0, |settings| settings.xgm_fan = Some([50; 16]));
        assert!(control.has_xgm_fan());
        control.set_option("xgm_fan", 0);
        assert!(!control.has_xgm_fan());
        control.remember_xgm_fan(Some([50; 16]));
        assert!(control.has_xgm_fan());
    }
}
