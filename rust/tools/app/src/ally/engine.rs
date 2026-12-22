//! 手柄线程的逻辑，不直接碰硬件。

use super::page::{BUTTONS, TURBO, binding_code, page, sliders};
use crate::peripherals::Page;
use crate::peripherals::store::Store;
use asus_model::ModelIdentity;
use asus_planner::ally::{
    AllyState, ApplyStep, ControllerConfig, ControllerMode, FpsLimitRequest, HID_MAX_RETRIES,
    HID_RETRY_DELAY_MS, SetModeStep, TdpLimits, Telemetry, controller_disabled_report,
    deadzone_reports, discover_controller, fps_limit_active, initial_mode, is_xbox_ally,
    plan_apply_mode, vibration_mode_report,
};
use std::collections::BTreeMap;

/// 引擎要用到的外部功能。
pub trait Host {
    /// 找得到手柄的 HID 接口。
    fn found(&mut self) -> bool;
    fn report(&mut self, report: &[u8]);
    /// `AsusHid.InitInput`。
    fn init_input(&mut self);
    /// `SetBacklightAuto`。
    fn backlight(&mut self);
    fn sleep(&mut self, ms: u16);
    fn start_fps(&mut self);
    fn stop_fps(&mut self);
    fn fps(&mut self) -> f32;
    fn power(&mut self) -> i32;
    fn usage(&mut self) -> Option<i32>;
    fn fps_limit(&mut self) -> Option<i32>;
    fn set_fps_limit(&mut self, request: FpsLimitRequest);
    fn limits(&mut self) -> TdpLimits;
    fn write_tdp(&mut self, watts: i32);
    /// 关掉 AutoTDP 后重新套用性能模式。
    fn restore_mode(&mut self);
}

/// 主窗口上显示的内容。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct State {
    /// `ControllerMode` 的数值。
    pub mode: i32,
    /// 0 为没有限制。
    pub fps_limit: i32,
    pub auto_tdp: bool,
}

pub struct Engine<H> {
    pub host: H,
    pub store: Store,
    model: ModelIdentity,
    state: AllyState,
    auto_tdp: bool,
    selected: Option<usize>,
}

impl<H: Host> Engine<H> {
    pub fn new(host: H, store: Store, model: ModelIdentity) -> Self {
        Self {
            host,
            store,
            model,
            state: AllyState::default(),
            auto_tdp: false,
            selected: None,
        }
    }

    pub fn state(&self) -> State {
        let limit = self.state.fps_limit();
        State {
            mode: self.state.requested_mode().raw(),
            fps_limit: if fps_limit_active(limit) { limit } else { 0 },
            auto_tdp: self.auto_tdp,
        }
    }

    pub fn page(&self) -> Page {
        page(&self.store, self.xbox(), self.selected)
    }

    fn xbox(&self) -> bool {
        is_xbox_ally(&self.model)
    }

    /// `timer`：Auto 或 AutoTDP 时每 300 毫秒看一次。
    pub fn ticking(&self) -> bool {
        self.state.poll_fps()
    }

    /// 手柄设置的现值交给 `run`。
    fn with_config<R>(&self, run: impl FnOnce(&ControllerConfig<'_>) -> R) -> R {
        let names = BUTTONS.iter().map(|(button, ..)| *button).chain(["ls"]);
        let mut texts = BTreeMap::new();
        let mut integers = BTreeMap::new();
        for button in names {
            for slot in ["bind", "bind2"] {
                let key = format!("{slot}_{button}");
                if let Some(text) = self.store.text(&key) {
                    texts.insert(key, text);
                }
            }
            for slot in ["turbo", "turbo2"] {
                let key = format!("{slot}_{button}");
                if let Some(value) = self.store.int(&key) {
                    integers.insert(key, value);
                }
            }
        }
        for key in sliders().chain(["controller_mode", "controller_disabled", "vibra_enhanced"]) {
            if let Some(value) = self.store.int(key) {
                integers.insert(key.to_owned(), value);
            }
        }
        let bindings = texts.iter();
        let integers = integers.iter();
        run(&ControllerConfig {
            bindings: bindings
                .map(|(key, text)| (key.as_str(), Some(text.as_str())))
                .collect(),
            integers: integers
                .map(|(key, value)| (key.as_str(), *value))
                .collect(),
        })
    }

    /// `Init`：每次 `SetAutoModes`。
    pub fn init(&mut self) {
        let mode = self.with_config(|config| initial_mode(&self.model, config));
        let steps = self
            .state
            .set_mode(mode.unwrap_or(ControllerMode::AUTO), true);
        self.run(steps);
        let limit = self.host.fps_limit();
        self.state.observe_fps_limit(limit);
    }

    /// 开关 ASUS 服务之后。
    pub fn services_changed(&mut self) {
        let mode = self.store.int("controller_mode").unwrap_or(0);
        self.apply(ControllerMode::from_raw(mode), true);
    }

    pub fn toggle_mode(&mut self) {
        if let Some(steps) = self.state.toggle_mode() {
            self.run(steps);
        }
    }

    /// 返回切到了哪一种。
    pub fn toggle_mode_hotkey(&mut self) -> &'static str {
        let steps = self.state.toggle_mode_hotkey();
        self.run(steps);
        if self.state.requested_mode() == ControllerMode::MOUSE {
            "Mouse"
        } else {
            "Gamepad"
        }
    }

    fn run(&mut self, steps: [SetModeStep; 5]) {
        for step in steps {
            match step {
                SetModeStep::PersistControllerMode(mode) => {
                    self.store.set_int("controller_mode", mode);
                }
                SetModeStep::StopFps => self.host.stop_fps(),
                SetModeStep::ApplyMode { requested, init } => self.apply(requested, init),
                SetModeStep::StartFps => self.host.start_fps(),
                SetModeStep::StartTimer => {}
            }
        }
    }

    fn apply(&mut self, requested: ControllerMode, init: bool) {
        if requested == ControllerMode::SKIP {
            return;
        }
        // 第一次立刻找，之后每找一次等半秒，找到的那一次也等。
        let mut seen = vec![self.host.found()];
        while seen.last() == Some(&false) && seen.len() <= HID_MAX_RETRIES {
            seen.push(self.host.found());
            self.host.sleep(HID_RETRY_DELAY_MS);
        }
        let discovery = discover_controller(requested, &seen);
        let applied = self.state.applied_mode();
        let plan = self.with_config(|config| {
            plan_apply_mode(applied, requested, init, discovery, &self.model, config)
        });
        let Some(plan) = plan else { return };
        self.state.record_applied_mode(plan.applied_mode);
        for step in plan.steps {
            match step {
                ApplyStep::InitializeInput => self.host.init_input(),
                ApplyStep::Report(report) => self.host.report(&report),
                ApplyStep::ApplyAutomaticBacklight => self.host.backlight(),
                ApplyStep::DelayMs(ms) => self.host.sleep(ms),
            }
        }
    }

    pub fn toggle_auto_tdp(&mut self) {
        let toggle = self.state.toggle_auto_tdp();
        self.auto_tdp = toggle.enabled;
        if toggle.restore_performance_mode {
            self.host.restore_mode();
        }
    }

    pub fn toggle_fps_limit(&mut self) {
        let request = self.state.toggle_fps_limit();
        self.host.set_fps_limit(request);
    }

    /// `Timer_Elapsed`。
    pub fn tick(&mut self) {
        if !self.ticking() {
            return;
        }
        let fps = self.host.fps();
        let telemetry = Telemetry {
            fps: Some(fps),
            igpu_power_watts: self.state.poll_igpu_power().then(|| self.host.power()),
            igpu_usage_percent: if self.state.poll_igpu_usage(fps) {
                self.host.usage()
            } else {
                None
            },
        };
        let limits = self.host.limits();
        let plan = self.state.tick(telemetry, limits);
        if let Some(change) = plan.tdp_change {
            self.host.write_tdp(change.watts);
        }
        if let Some(mode) = plan.apply_mode {
            self.apply(mode, false);
        }
    }

    fn send_deadzones(&mut self) {
        let xbox = self.xbox();
        for report in self.with_config(|config| deadzone_reports(config, xbox)) {
            self.host.report(&report);
        }
    }

    /// 设置窗口里的一次改动。
    pub fn set(&mut self, id: &str, value: i32) {
        let index = usize::try_from(value).unwrap_or(0);
        match id {
            "key" => self.selected = Some(index).filter(|index| *index < BUTTONS.len()),
            "bind" | "bind2" | "turbo" | "turbo2" => {
                let Some((button, ..)) = self.selected.and_then(|index| BUTTONS.get(index)) else {
                    return;
                };
                let key = format!("{id}_{button}");
                if id.starts_with("bind") {
                    match binding_code(index) {
                        Some("") | None => self.store.remove(&key),
                        Some(code) => self.store.set_text(&key, code),
                    }
                } else {
                    match TURBO.get(index) {
                        Some(0) | None => self.store.remove(&key),
                        Some(ms) => self.store.set_int(&key, *ms),
                    }
                }
                self.apply(ControllerMode::AUTO, false);
            }
            "controller_disabled" => {
                self.store.set_int(id, value);
                self.host.report(&controller_disabled_report(value == 1));
            }
            "vibra_enhanced" => {
                self.store.set_int(id, value);
                self.host.report(&vibration_mode_report(value == 1));
            }
            "reset" => {
                for key in sliders() {
                    self.store.remove(key);
                }
                self.send_deadzones();
                if self.xbox() && self.store.is("vibra_enhanced") {
                    self.host.report(&vibration_mode_report(false));
                }
                self.store.remove("vibra_enhanced");
            }
            _ if sliders().any(|key| key == id) => {
                self.store.set_int(id, value);
                self.send_deadzones();
            }
            _ => {}
        }
    }
}
