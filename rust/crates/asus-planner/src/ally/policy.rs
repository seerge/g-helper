//! AllyControl.cs: GetMaxTDP, GetTDP, SetTDP, Timer_Elapsed, ToggleAutoTDP,
//! ToggleFPSLimit, SetMode, ToggleMode, ToggleModeHotkey and ToggleBacklight.
//! Thermal requests use the existing AsusACPI DEVS serialization. ADL
//! observations and all side effects are supplied or handled by the caller.

use super::ControllerMode;
use asus_acpi::{AcpiWriteRequest, DeviceId, devs_scalar_request};

pub const MIN_STABLE_TDP_WATTS: i32 = 6;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TdpLimits {
    /// Resolved AppConfig.GetMode("limit_total") for the selected mode.
    pub configured_watts: Option<i32>,
    pub current_base_mode: i32,
}

impl TdpLimits {
    pub fn max_watts(self) -> i32 {
        if let Some(watts) = self.configured_watts.filter(|watts| *watts > 0) {
            return watts;
        }
        match self.current_base_mode {
            1 => 25,
            2 => 10,
            _ => 15,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TdpDirection {
    Increase,
    Decrease,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TdpChange {
    pub watts: i32,
    pub direction: TdpDirection,
    /// Slow PPT, sustained PPT, fast PPT, in the upstream submission order.
    pub requests: [AcpiWriteRequest; 3],
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Telemetry {
    pub fps: Option<f32>,
    pub igpu_power_watts: Option<i32>,
    pub igpu_usage_percent: Option<i32>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TickPlan {
    /// This change precedes the controller mode request in Timer_Elapsed.
    pub tdp_change: Option<TdpChange>,
    /// ApplyMode request. The effective mode changes only after discovery.
    pub apply_mode: Option<ControllerMode>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AutoTdpToggle {
    pub enabled: bool,
    pub restore_performance_mode: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FpsLimitRequest {
    pub ac_fps: i32,
    pub dc_fps: i32,
    pub global_settings: i32,
}

pub const fn fps_limit_active(limit: i32) -> bool {
    limit > 0 && limit <= 120
}

pub const fn next_fps_limit(current: i32) -> i32 {
    match current {
        30 => 40,
        40 => 45,
        45 => 50,
        50 => 60,
        60 => 75,
        75 => 90,
        90 => 120,
        120 => 240,
        _ => 30,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SetModeStep {
    PersistControllerMode(i32),
    StopFps,
    ApplyMode {
        requested: ControllerMode,
        init: bool,
    },
    StartFps,
    StartTimer,
}

pub const fn next_controller_mode(requested: ControllerMode) -> Option<ControllerMode> {
    match requested {
        ControllerMode::AUTO => Some(ControllerMode::GAMEPAD),
        ControllerMode::GAMEPAD => Some(ControllerMode::MOUSE),
        ControllerMode::MOUSE => Some(ControllerMode::SKIP),
        ControllerMode::SKIP => Some(ControllerMode::AUTO),
        _ => None,
    }
}

pub fn hotkey_controller_mode(applied: ControllerMode) -> ControllerMode {
    if applied == ControllerMode::GAMEPAD {
        ControllerMode::MOUSE
    } else {
        ControllerMode::GAMEPAD
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BacklightAdjustment {
    pub delta: i32,
    pub force: bool,
}

/// Arguments for the shared InputDispatcher.SetBacklight path.
pub const fn toggle_backlight() -> BacklightAdjustment {
    BacklightAdjustment {
        delta: 4,
        force: true,
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AllyState {
    requested_mode: ControllerMode,
    applied_mode: ControllerMode,
    auto_count: i32,
    up_count: i32,
    down_count: i32,
    tdp_current: Option<i32>,
    auto_tdp: bool,
    fps_limit: i32,
}

impl Default for AllyState {
    fn default() -> Self {
        Self {
            requested_mode: ControllerMode::AUTO,
            applied_mode: ControllerMode::MOUSE,
            auto_count: 0,
            up_count: 0,
            down_count: 0,
            tdp_current: None,
            auto_tdp: false,
            fps_limit: -1,
        }
    }
}

impl AllyState {
    pub fn requested_mode(&self) -> ControllerMode {
        self.requested_mode
    }

    pub fn applied_mode(&self) -> ControllerMode {
        self.applied_mode
    }

    /// Acknowledge ApplyMode's state transition after successful discovery,
    /// even if a later binding stops the sequence.
    pub fn record_applied_mode(&mut self, applied: ControllerMode) {
        self.applied_mode = applied;
    }

    pub fn set_mode(&mut self, requested: ControllerMode, init: bool) -> [SetModeStep; 5] {
        self.requested_mode = requested;
        [
            SetModeStep::PersistControllerMode(requested.raw()),
            SetModeStep::StopFps,
            SetModeStep::ApplyMode { requested, init },
            SetModeStep::StartFps,
            SetModeStep::StartTimer,
        ]
    }

    pub fn toggle_mode(&mut self) -> Option<[SetModeStep; 5]> {
        next_controller_mode(self.requested_mode).map(|mode| self.set_mode(mode, false))
    }

    pub fn toggle_mode_hotkey(&mut self) -> [SetModeStep; 5] {
        self.set_mode(hotkey_controller_mode(self.applied_mode), false)
    }

    pub fn cached_tdp(&self) -> Option<i32> {
        self.tdp_current
    }

    pub fn toggle_auto_tdp(&mut self) -> AutoTdpToggle {
        self.auto_tdp = !self.auto_tdp;
        self.tdp_current = None;
        AutoTdpToggle {
            enabled: self.auto_tdp,
            restore_performance_mode: !self.auto_tdp,
        }
    }

    pub fn fps_limit(&self) -> i32 {
        self.fps_limit
    }

    pub fn observe_fps_limit(&mut self, ac_fps_limit: Option<i32>) {
        self.fps_limit = ac_fps_limit.unwrap_or(-1);
    }

    pub fn toggle_fps_limit(&mut self) -> FpsLimitRequest {
        self.fps_limit = next_fps_limit(self.fps_limit);
        FpsLimitRequest {
            ac_fps: self.fps_limit,
            dc_fps: self.fps_limit,
            global_settings: 1,
        }
    }

    pub fn poll_fps(&self) -> bool {
        self.auto_tdp || self.requested_mode == ControllerMode::AUTO
    }

    pub fn poll_igpu_power(&self) -> bool {
        self.auto_tdp && fps_limit_active(self.fps_limit)
    }

    pub fn poll_igpu_usage(&self, fps: f32) -> bool {
        self.requested_mode == ControllerMode::AUTO && fps > 0.0
    }

    pub fn tick(&mut self, telemetry: Telemetry, limits: TdpLimits) -> TickPlan {
        if !self.poll_fps() {
            return TickPlan::default();
        }
        let fps = telemetry.fps.unwrap_or(0.0);
        let tdp_change = self
            .poll_igpu_power()
            .then(|| self.tick_tdp(fps, telemetry.igpu_power_watts.unwrap_or(0), limits))
            .flatten();
        let apply_mode = if self.requested_mode == ControllerMode::AUTO {
            self.tick_controller(fps, telemetry.igpu_usage_percent)
        } else {
            None
        };
        TickPlan {
            tdp_change,
            apply_mode,
        }
    }

    fn tick_tdp(&mut self, fps: f32, power: i32, limits: TdpLimits) -> Option<TdpChange> {
        let limit = f64::from(self.fps_limit);
        let fps = f64::from(fps);
        self.up_count = if fps <= (limit * 0.9).min(limit - 4.0) {
            self.up_count.wrapping_add(1)
        } else {
            0
        };
        self.down_count = if fps >= (limit * 0.95).min(limit - 2.0) {
            self.down_count.wrapping_add(1)
        } else {
            0
        };

        let max = limits.max_watts();
        let tdp = *self.tdp_current.get_or_insert(max);
        if self.up_count >= 1 {
            self.down_count = 0;
            self.up_count = 0;
            return self.set_tdp(tdp.wrapping_add(1), TdpDirection::Increase, max);
        }
        if self.down_count >= 8 && power < tdp {
            self.up_count = 0;
            self.down_count -= 1;
            return self.set_tdp(tdp.wrapping_sub(1), TdpDirection::Decrease, max);
        }
        None
    }

    fn set_tdp(&mut self, watts: i32, direction: TdpDirection, max: i32) -> Option<TdpChange> {
        let watts = watts.max(MIN_STABLE_TDP_WATTS).min(max);
        if self.tdp_current == Some(watts) || !self.auto_tdp {
            return None;
        }
        self.tdp_current = Some(watts);
        Some(TdpChange {
            watts,
            direction,
            requests: [
                DeviceId::PPT_APU_SLOW,
                DeviceId::PPT_APU_SUSTAINED,
                DeviceId::PPT_APU_FAST,
            ]
            .map(|device| devs_scalar_request(device, watts)),
        })
    }

    fn tick_controller(&mut self, fps: f32, usage: Option<i32>) -> Option<ControllerMode> {
        let new_mode = if self.poll_igpu_usage(fps) && usage.is_some_and(|value| value > 15) {
            ControllerMode::GAMEPAD
        } else {
            ControllerMode::MOUSE
        };
        if self.applied_mode == new_mode {
            self.auto_count = 0;
        } else {
            self.auto_count = self.auto_count.wrapping_add(1);
        }
        (self.auto_count == 3).then(|| {
            self.auto_count = 0;
            new_mode
        })
    }
}
