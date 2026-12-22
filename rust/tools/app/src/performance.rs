//! 性能模式和每个模式自己的设置：`ModeControl.cs`、`Modes.cs` 以及 `AppConfig` 中
//! 带模式号的键。与源码一样，选择先记下来，再在后台依次写入，新的一次取消旧的。

use crate::control::{Control, ghelper_fan_curves, ghelper_int, ghelper_text};
use crate::curve_edit::{self, Curves};
use crate::journal;
use crate::prefs::{CustomMode, Memory, ModeSettings};
use crate::smu::Smu;
use crate::tuning::{Past, TEMPERATURE_MIN, UNDERVOLT_MIN};
use crate::windows_settings::{
    PlanSetting, PowerMode, on_ac_power, read_plan_setting, set_plan_setting, switch_power_mode,
};
use asus_acpi::write::{
    BATTERY_LIMIT_MAX, BATTERY_LIMIT_MIN, Extra, Extras, MODE_FULL_SPEED, MODE_MANUAL,
    SavedSettings,
};
use asus_acpi::{DeviceId, Firmware, gpu_eco_device};
use asus_planner::fan::default_curve;
use asus_planner::mode::Profiles;
use std::collections::BTreeMap;
use std::sync::PoisonError;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// `SetPerformanceMode` 和 `AutoPower` 中的等待。
const BEFORE_FANS: Duration = Duration::from_millis(100);
const BEFORE_POWER: Duration = Duration::from_millis(1000);
const BEFORE_TUNING: Duration = Duration::from_millis(500);
/// 部分机型写完曲线后要等一下再写功耗，或换一次模式让固件清除旧的功耗。
const AFTER_FANS: Duration = Duration::from_millis(500);
const AFTER_RESET: Duration = Duration::from_millis(1500);
/// `PowerLimit Fix`（瓦）。
const POWER_FIX: (i32, i32) = (80, 80);
/// 固件在切换模式约 1.5 秒后会重设温度上限（GA401QM 实测），过后再核对一次。
const TUNING_CHECK: Duration = Duration::from_millis(1500);
const CANCEL_POLL: Duration = Duration::from_millis(20);
/// `Modes.maxModes`：自定义模式的编号从 3 开始，小于这个数。
const MAX_MODES: i32 = 20;

/// `PerformanceKey`：0 电池，1 接电源。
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

    /// `Modes.Add`：复制当前模式的设置，温度上限和降压除外。编号用完时返回 None。
    pub fn add_mode(&self) -> Option<i32> {
        let settings = ModeSettings {
            undervolt: 0,
            temperature_limit: None,
            apply_tuning: false,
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

    /// `Modes.SetCurrent`：同时记作当前电源的模式。已经删除的模式换成 Balanced。
    pub fn select_mode(&self, mode: i32) {
        let mode = if self.has_mode(mode) { mode } else { 0 };
        self.remember(|memory| {
            memory.mode = Some(mode);
            memory.performance[power_source()] = Some(mode);
        });
    }

    /// `AutoPerformance`：当前电源上次用的模式；没有就保持现在的，并记作这个电源的模式。
    pub fn select_mode_for_source(&self) {
        let key = format!("performance_{}", power_source());
        let mode = self.memory().performance[power_source()]
            .or_else(|| ghelper_int(&key))
            .filter(|mode| *mode >= 0);
        self.select_mode(mode.unwrap_or_else(|| self.mode()));
    }

    pub fn settings(&self) -> ModeSettings {
        self.settings_of(self.mode())
    }

    fn settings_of(&self, mode: i32) -> ModeSettings {
        let own = match self.memory().modes.get(mode as usize) {
            Some(settings) => *settings,
            None => self.customs().get(&mode).and_then(|mode| mode.settings),
        };
        own.unwrap_or_else(|| self.imported(mode))
    }

    fn imported(&self, mode: i32) -> ModeSettings {
        let firmware = self.firmware().unwrap_or_default();
        imported(mode, &firmware, self.cpu.default_temperature())
    }

    /// `AppConfig.SetMode`：改当前模式的设置。
    pub fn edit_mode(&self, change: impl FnOnce(&mut ModeSettings)) {
        let mode = self.mode();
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

    pub fn charge_limit(&self) -> i32 {
        self.memory()
            .charge_limit
            .or_else(|| ghelper_int("charge_limit"))
            .filter(|limit| (BATTERY_LIMIT_MIN..=BATTERY_LIMIT_MAX).contains(limit))
            .unwrap_or(BATTERY_LIMIT_MAX)
    }

    /// 把给定的设置换成写入层的格式。
    pub fn firmware_settings(&self, settings: &ModeSettings) -> SavedSettings {
        let firmware = self.firmware().unwrap_or_default();
        // 与源码一样，超出机型范围的功耗不写。
        let power = settings
            .power
            .filter(|power| settings.apply_power && accepts(&firmware, *power));
        let manual = self.model.needs_manual_mode() || ghelper_int("manual_mode") == Some(1);
        SavedSettings {
            charge_limit: self.charge_limit(),
            mode: if manual && power.is_some() {
                MODE_MANUAL
            } else {
                self.base()
            },
            curves: settings.fans.filter(|_| settings.apply_fans),
            power_limit: power,
            mid_curve: settings.mid_fan.filter(|_| settings.apply_fans),
            extras: Extras(settings.extras),
        }
    }

    /// `AutoFans` 和 `AutoPower` 的机型特例：有的机型写功耗之前必须先写曲线，有的写了
    /// 曲线就要补写功耗。
    fn complete(&self, wanted: SavedSettings) -> SavedSettings {
        let mut complete = wanted;
        if wanted.power_limit.is_some() && self.model.needs_fans_for_power() {
            complete.curves = wanted.curves.or(self.settings().fans).or_else(|| {
                let base = self.base();
                Some([default_curve(base, false), default_curve(base, true)])
            });
            complete.mid_curve = wanted.mid_curve.or(self.settings().mid_fan);
        }
        if wanted.curves.is_some()
            && !self.settings().apply_power
            && (self.model.needs_power_for_fans() || self.xgm_fan_active())
            && self.firmware().is_some_and(|found| found.apu_power)
        {
            complete.power_limit = Some(POWER_FIX);
        }
        complete
    }

    /// `AutoBattery`：一次充满期间保持 100%，否则写用户的上限。
    pub fn write_charge(&self) -> Result<(), String> {
        self.gate()?;
        let mut settings = self.firmware_settings(&ModeSettings::default());
        if self.memory().charge_full {
            settings.charge_limit = BATTERY_LIMIT_MAX;
        }
        let result = Self::coordinator(self.accepted_authority()?)?
            .write_charge_limit(&settings)
            .map_err(|error| self.write_error(&error));
        self.known().charge = result.is_ok();
        result
    }

    /// 开始一次新的模式写入；之前还没做完的会停下。
    pub fn begin_mode(&self) -> u64 {
        self.known().mode = false;
        self.ticket.fetch_add(1, Ordering::AcqRel) + 1
    }

    fn superseded(&self, ticket: u64) -> bool {
        self.ticket.load(Ordering::Acquire) != ticket
    }

    /// 等待期间有新的写入就返回 false。
    fn wait(&self, ticket: u64, time: Duration) -> bool {
        let end = Instant::now() + time;
        while Instant::now() < end {
            if self.superseded(ticket) {
                return false;
            }
            std::thread::sleep(CANCEL_POLL);
        }
        !self.superseded(ticket)
    }

    /// `WaitForApply`：切换独显之前等模式写完。
    pub fn wait_for_mode(&self) {
        drop(self.applying.lock().unwrap_or_else(PoisonError::into_inner));
    }

    /// `SetPerformanceMode` 的后台部分。`accepted` 在固件接受模式和曲线后调用一次。
    /// 返回 false 表示被更新的一次取消。
    pub fn apply_mode(&self, ticket: u64, accepted: impl FnOnce()) -> Result<bool, String> {
        let _turn = self.applying.lock().unwrap_or_else(PoisonError::into_inner);
        if self.superseded(ticket) {
            return Ok(false);
        }
        self.gate()?;
        let (base, settings) = (self.base(), self.settings());
        let mut wanted = self.firmware_settings(&settings);
        let bare = SavedSettings {
            curves: None,
            power_limit: None,
            ..wanted
        };
        let open = || Self::coordinator(self.accepted_authority()?);
        let checked = |result: Result<(), _>| result.map_err(|error| self.write_error(&error));
        let known = *self.known();
        if self.model.needs_mode_reset()
            && known.custom_power
            && known.written_mode == Some(base)
            && !settings.apply_power
        {
            let other = SavedSettings {
                mode: i32::from(base != 1),
                ..bare
            };
            checked(open()?.write_mode(&other))?;
            if !self.wait(ticket, AFTER_RESET) {
                return Ok(false);
            }
        }
        checked(open()?.write_mode(&bare))?;
        {
            let mut known = self.known();
            (known.written_mode, known.custom_power) = (Some(base), false);
        }
        apply_windows(base, &settings);
        if settings.clocks.is_some() || settings.clock_limit.is_some() {
            log("GPU clocks", self.write_clocks(&settings));
        }
        if !self.wait(ticket, BEFORE_FANS) {
            return Ok(false);
        }
        // 与源码一样，曲线被拒绝后仍然接着写功耗。
        let mut refused = None;
        log("XG Mobile fan", self.write_xgm_fan());
        if wanted.curves.is_some() {
            let curves = SavedSettings {
                power_limit: None,
                ..wanted
            };
            if let Err(error) = checked(open()?.write_custom(&curves)) {
                if self.locked() {
                    return Err(error);
                }
                refused = Some(error);
                wanted.curves = None;
            }
        }
        if self.superseded(ticket) {
            return Ok(false);
        }
        self.known().mode = true;
        if refused.is_none() {
            accepted();
        }
        if !self.wait(ticket, BEFORE_POWER) {
            return Ok(false);
        }
        let complete = self.complete(wanted);
        if complete.power_limit.is_some() {
            if complete.curves.is_some() && wanted.curves.is_none() {
                checked(open()?.write_custom(&SavedSettings {
                    power_limit: None,
                    ..complete
                }))?;
                if !self.wait(ticket, AFTER_FANS) {
                    return Ok(false);
                }
            }
            // 功耗上限被拒绝时会退回模式默认值，所以曲线要一起重写。
            checked(open()?.write_custom(&complete))?;
            self.known().custom_power = wanted.power_limit.is_some();
        }
        if !self.wait(ticket, BEFORE_TUNING) {
            return Ok(false);
        }
        log("GPU power", self.write_extras(&Extra::GPU));
        if settings.apply_power {
            log("cross power", self.write_extras(&Extra::CROSS));
        }
        log("CPU tuning", self.auto_tuning());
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
        self.write_custom(|wanted| wanted.power_limit = None)
    }

    /// `SetPower`：只写功耗上限。
    pub fn write_power(&self) -> Result<(), String> {
        self.write_custom(|wanted| wanted.curves = None)
    }

    /// `SetGPUPower` 和 `SetCrossPower`：没有设过的不写。
    pub fn write_extras(&self, group: &[Extra]) -> Result<(), String> {
        let extras = Extras(self.settings().extras);
        if group
            .iter()
            .all(|extra| extras.0[*extra as usize].is_none())
        {
            return Ok(());
        }
        self.gate()?;
        Self::coordinator(self.accepted_authority()?)?
            .write_extras(&extras, group)
            .map_err(|error| self.write_error(&error))
    }

    /// `SetFanHysteresis`。
    pub fn write_hysteresis(&self) -> Result<(), String> {
        self.gate()?;
        Self::coordinator(self.accepted_authority()?)?
            .write_hysteresis(&Extras(self.settings().extras))
            .map_err(|error| self.write_error(&error))
    }

    fn write_custom(&self, keep: impl FnOnce(&mut SavedSettings)) -> Result<(), String> {
        self.gate()?;
        let mut wanted = self.firmware_settings(&self.settings());
        keep(&mut wanted);
        if wanted.curves.is_none() && wanted.power_limit.is_none() {
            return Ok(());
        }
        let complete = self.complete(wanted);
        let write = |settings: &SavedSettings| {
            Self::coordinator(self.accepted_authority()?)?
                .write_custom(settings)
                .map_err(|error| self.write_error(&error))
        };
        if complete != wanted {
            // 机型特例：先写曲线，隔一会儿再写功耗。
            write(&SavedSettings {
                power_limit: None,
                ..complete
            })?;
            std::thread::sleep(if wanted.power_limit.is_some() {
                AFTER_FANS
            } else {
                BEFORE_POWER
            });
        }
        write(&complete)?;
        if wanted.power_limit.is_some() {
            self.known().custom_power = true;
        }
        Ok(())
    }

    /// `SetGPUClocks`：节能模式下没有独显，跳过。
    pub fn write_clocks(&self, settings: &ModeSettings) -> Result<(), String> {
        if self.read_scalar(gpu_eco_device(self.model.is_vivo_zen_pro())) == Some(1) {
            return Ok(());
        }
        let clocks = self.nvidia_clocks()?;
        clocks.wake();
        if let Some(offsets) = settings.clocks {
            clocks.set_offsets(offsets)?;
        }
        if let Some(limit) = settings.clock_limit {
            clocks.set_limit(limit)?;
        }
        Ok(())
    }

    /// `AutoRyzen`：打开了自动套用就写入，否则把改过的恢复默认。
    pub fn auto_tuning(&self) -> Result<(), String> {
        if !self.cpu.amd {
            return Ok(());
        }
        if !self.settings().apply_tuning {
            return self.reset_tuning();
        }
        if self.undervolt_past() == Some(Past::Stopped) && self.settings().undervolt != 0 {
            self.edit_mode(|settings| settings.undervolt = 0);
            return Err(crate::t!(
                "The CPU undervolt was skipped, because the laptop stopped unexpectedly after it was last applied. Set it again to use it.",
                "已略過 CPU 降壓，因為上次套用後筆電曾意外停止。要使用請重新設定。",
                "已跳过 CPU 降压，因为上次套用后笔记本曾意外停止。要使用请重新设置。"
            ));
        }
        self.write_tuning()
    }

    /// `SetRyzen`：先降压，再温度上限。
    pub fn write_tuning(&self) -> Result<(), String> {
        let settings = self.settings();
        let smu = Smu::open()?;
        if self.cpu.undervolts() {
            self.write_undervolt(&smu, settings.undervolt.clamp(UNDERVOLT_MIN, 0))?;
        }
        self.write_temperature(&smu, settings.temperature_limit)
    }

    /// `ResetRyzen`：只恢复本程序改过的。
    pub fn reset_tuning(&self) -> Result<(), String> {
        let known = *self.known();
        if known.undervolt == 0 && known.temperature_limit == self.cpu.default_temperature() {
            return Ok(());
        }
        let smu = Smu::open()?;
        if known.undervolt != 0 {
            self.write_undervolt(&smu, 0)?;
        }
        self.write_temperature(&smu, None)
    }

    fn write_undervolt(&self, smu: &Smu, steps: i32) -> Result<(), String> {
        let failed = |error: std::io::Error| error.to_string();
        if steps != 0 {
            journal::set_undervolt_record(steps).map_err(failed)?;
        }
        smu.set_undervolt(steps)?;
        if steps == 0 {
            journal::set_undervolt_record(0).map_err(failed)?;
        }
        self.known().undervolt = steps;
        Ok(())
    }

    /// `SetCPUTemp`：默认值只在改过之后才需要写。
    fn write_temperature(&self, smu: &Smu, limit: Option<i32>) -> Result<(), String> {
        let default = self.cpu.default_temperature();
        let limit = limit
            .filter(|limit| (TEMPERATURE_MIN..=default).contains(limit))
            .unwrap_or(default);
        if limit == default && self.known().temperature_limit == default {
            return Ok(());
        }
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

    /// `reapplyTimer`、`AutoCPUTemp`：Cezanne 固件在负载下会重设温度上限。
    pub fn repeat_temperature_limit(&self) -> Result<(), String> {
        let settings = self.settings();
        let Some(limit) = settings.temperature_limit.filter(|_| settings.apply_tuning) else {
            return Ok(());
        };
        self.gate()?;
        let smu = Smu::open()?;
        if smu.temperature_limit()? != Some(limit) {
            self.write_temperature(&smu, Some(limit))?;
        }
        Ok(())
    }

    /// `ButtonReset_Click`：当前模式恢复出厂设置。CPU 睿频保持不变，与源码相同。
    pub fn factory_defaults(&self, firmware: Option<Curves>) -> Result<(), String> {
        let clocks = {
            let settings = self.settings();
            settings.clocks.is_some() || settings.clock_limit.is_some()
        };
        // 取消还没写完的模式，免得它在后面又写回旧曲线。
        self.begin_mode();
        let _turn = self.applying.lock().unwrap_or_else(PoisonError::into_inner);
        self.edit_mode(|settings| {
            *settings = ModeSettings {
                fans: firmware.map(|curves| curves.main),
                mid_fan: firmware.and_then(|curves| curves.mid),
                xgm_fan: settings.xgm_fan.and(firmware.map(|curves| curves.main[0])),
                boost: settings.boost,
                power: settings.power,
                ..ModeSettings::default()
            };
        });
        log("CPU tuning", self.reset_tuning());
        log("XG Mobile", self.reset_xgm());
        let bare = self.firmware_settings(&ModeSettings::default());
        Self::coordinator(self.accepted_authority()?)?
            .write_mode(&bare)
            .map_err(|error| self.write_error(&error))?;
        self.known().mode = true;
        log(
            "power mode",
            switch_power_mode(PowerMode::default_for(self.base())),
        );
        if clocks {
            let reset = ModeSettings {
                clocks: Some((0, 0)),
                clock_limit: Some(0),
                ..ModeSettings::default()
            };
            log("GPU clocks", self.write_clocks(&reset));
        }
        Ok(())
    }
}

fn log(what: &str, result: Result<(), String>) {
    if let Err(error) = result {
        journal::write(&format!("{what}: {error}"));
    }
}

/// 模式带来的 Windows 设置：电源模式、PCIe 省电、待机联网和睿频。
fn apply_windows(base: i32, settings: &ModeSettings) {
    let power = settings
        .power_mode
        .map_or(PowerMode::default_for(base), PowerMode::from_index);
    log("power mode", switch_power_mode(power));
    let not_false = |key| ghelper_int(key) != Some(0);
    let plans = [
        (PlanSetting::PcieLinkState, not_false("aspm").then_some(0)),
        (
            PlanSetting::StandbyNetwork,
            not_false("standby_networking").then_some(0),
        ),
        (PlanSetting::Boost, settings.boost),
    ];
    for (plan, value) in plans {
        let Some(value) = value else { continue };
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

/// 两个值都在机型范围内，而且固件有功耗端点。
fn accepts(firmware: &Firmware, (total, second): (i32, i32)) -> bool {
    let within = |(low, high): (i32, i32), watts| (low..=high).contains(&watts);
    firmware.has_power()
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
fn imported(mode: i32, firmware: &Firmware, default_temperature: i32) -> ModeSettings {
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
        .filter(|power| accepts(firmware, *power));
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
        undervolt: int("cpu_uv").unwrap_or(0).clamp(UNDERVOLT_MIN, 0),
        temperature_limit: int("cpu_temp")
            .filter(|limit| (TEMPERATURE_MIN..default_temperature).contains(limit)),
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
            let (low, high) = firmware.extra(extra)?;
            int(extra_key(extra)).filter(|value| (low..=high).contains(value))
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_modes_keep_their_own_settings() {
        let memory = Memory {
            custom: Some(BTreeMap::new()),
            mode: Some(2),
            ..Memory::default()
        };
        let model = asus_model::ModelIdentity::new("TEST", "");
        let control = Control::new(model, memory);
        control.edit_mode(|settings| {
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
        control.edit_mode(|settings| settings.power = Some((60, 60)));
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
}
