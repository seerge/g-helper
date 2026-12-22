//! `app/Input/InputDispatcher.cs` 的 ParseHexValues、HandleEvent、
//! HandleOptimizationEvent、GetBacklight、SetBacklight 和硬件状态判断。
//! UI、键盘 hook、WMI、进程和设备操作在本模块范围外。

use super::mkey::Binding;

pub fn parse_hex_values(input: &str) -> Vec<u8> {
    let input = input.strip_suffix('\n').unwrap_or(input);
    if input.trim() != input {
        return Vec::new();
    }
    input
        .split_whitespace()
        .map(|piece| {
            let digits = piece.strip_prefix("0x").unwrap_or(piece);
            if (1..=2).contains(&digits.len()) && digits.bytes().all(|c| c.is_ascii_hexdigit()) {
                u8::from_str_radix(digits, 16).ok()
            } else {
                None
            }
        })
        .collect::<Option<Vec<_>>>()
        .unwrap_or_default()
}

pub const MODIFIER_WIN: u8 = 1;
pub const MODIFIER_SHIFT: u8 = 2;
pub const MODIFIER_CONTROL: u8 = 4;
pub const MODIFIER_ALT: u8 = 8;

/// Parse `InputDispatcher.GetModifierKeys` without depending on Windows key APIs.
pub fn parse_modifier_keys(input: &str, default: u8) -> u8 {
    if input.trim().is_empty() {
        return default;
    }
    input.split('-').fold(0, |mut modifiers, key| {
        match key.to_ascii_lowercase().as_str() {
            "win" => modifiers |= MODIFIER_WIN,
            "shift" => modifiers |= MODIFIER_SHIFT,
            "control" => modifiers |= MODIFIER_CONTROL,
            "alt" => modifiers |= MODIFIER_ALT,
            _ => {}
        }
        modifiers
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
    Slot(&'static str),
    Paddle,
    PaddleRelease,
    OnScreenKeyboard,
    CycleMode(bool),
    CycleAura(i32),
    Backlight(i32),
    AutoKeyboard,
    Dimming(i32),
    DisplayBrightness(bool),
    Screenpad(i32),
    ToggleScreenpad,
    CycleMatrix(i32),
    Camera,
    Touchpad,
    Sleep,
    RecordSleepTime,
    ScreenOff,
    Emoji,
    FnLock,
    WinLock,
    ArrowLock,
    Airplane,
    MuteLed,
    Tent,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct EventContext {
    pub ally: bool,
    pub shift_only: bool,
    pub control_only: bool,
    pub oled: bool,
    pub optimization_running: bool,
    pub duo: bool,
    pub matrix: bool,
    pub hardware_hotkeys: bool,
    /// `SwappedBrightness`：固件把亮度的加和减弄反了，两个键送来的事件也是反的。
    pub swapped_brightness: bool,
}

pub fn event_actions(event: i32, context: EventContext, m5: Binding) -> Vec<Action> {
    use Action::*;
    if super::mkey::carrier_slot(event, m5).is_some() {
        return vec![Slot("m5")];
    }
    let primary = if context.ally {
        match event {
            165 => return vec![Paddle, Slot("paddle")],
            0 => Some(PaddleRelease),
            166 => Some(Slot("cc")),
            56 | 147 => Some(Slot("m4")),
            162 => Some(OnScreenKeyboard),
            124 => Some(Slot("m3")),
            _ => None,
        }
    } else {
        match event {
            95 | 134 | 139 | 56 => Some(Slot("m4")),
            124 => Some(Slot("m3")),
            55 => Some(Slot("m6")),
            181 => Some(Slot("fne")),
            93 | 153 | 174 => Some(CycleMode(context.shift_only)),
            178 => Some(CycleAura(-1)),
            179 => Some(Slot("fnf4")),
            138 => Some(Slot("fnv")),
            158 => Some(Slot("fnc")),
            189 => Some(AutoKeyboard),
            197 => Some(Backlight(-1)),
            196 => Some(Backlight(1)),
            199 => Some(Backlight(4)),
            46 | 47 if context.control_only && context.oled => {
                Some(Dimming(if event == 46 { -10 } else { 10 }))
            }
            _ => None,
        }
    };
    primary
        .or_else(|| {
            if context.optimization_running {
                return None;
            }
            Some(match event {
                16 | 32 => {
                    let direction = if event == 16 { -1 } else { 1 };
                    if context.shift_only {
                        if context.duo {
                            Screenpad(direction * 10)
                        } else if context.matrix {
                            CycleMatrix(direction)
                        } else {
                            Backlight(direction)
                        }
                    } else if context.control_only && context.oled {
                        Dimming(direction * 10)
                    } else {
                        DisplayBrightness((direction > 0) != context.swapped_brightness)
                    }
                }
                133 => Camera,
                107 => Touchpad,
                108 if context.hardware_hotkeys => RecordSleepTime,
                108 => Sleep,
                106 if context.shift_only => ToggleScreenpad,
                106 => Screenpad(100),
                51 | 53 => ScreenOff,
                126 => Emoji,
                78 => FnLock,
                79 => WinLock,
                75 => ArrowLock,
                136 if !context.hardware_hotkeys => Airplane,
                50 => MuteLed,
                157 => CycleMode(context.shift_only),
                250 => Tent,
                _ => return None,
            })
        })
        .into_iter()
        .collect()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KeyCommandPlan {
    Noop,
    VolumeMute,
    VolumeDown,
    VolumeUp,
    BacklightDown,
    BacklightUp,
    PlayPause,
    Screenshot,
    LockScreen,
    ScreenOff,
    ToggleMiniled,
    CycleAura(i32),
    CycleVisual(i32),
    CyclePerformance(bool),
    ToggleApp,
    FnLock,
    ToggleOverlay,
    MicMute,
    BrightnessUp,
    BrightnessDown,
    ScreenpadUp,
    ScreenpadDown,
    Custom,
    Calculator,
    Controller,
    Touchscreen,
    Touchpad,
}

fn default_key_command(name: &str, optimization_running: bool) -> &'static str {
    match name {
        "m4" => "ghelper",
        "m5" => "performance",
        "fnf4" => "aura",
        "fnf5" => "performance",
        "m3" if !optimization_running => "micmute",
        "fnc" => "fnlock",
        "fnv" => "visual",
        "fne" => "calculator",
        _ => "",
    }
}

/// Preserve `InputDispatcher.KeyProcess`'s saved-action fallback and command
/// mapping. The returned command is a data-only action request.
pub fn key_command_plan(
    name: &str,
    saved_action: Option<&str>,
    optimization_running: bool,
    shift: bool,
) -> KeyCommandPlan {
    let action = saved_action
        .filter(|action| action.len() > 1)
        .unwrap_or_else(|| default_key_command(name, optimization_running));
    match action {
        "mute" => KeyCommandPlan::VolumeMute,
        "volume_down" => KeyCommandPlan::VolumeDown,
        "volume_up" => KeyCommandPlan::VolumeUp,
        "backlight_down" => KeyCommandPlan::BacklightDown,
        "backlight_up" => KeyCommandPlan::BacklightUp,
        "play" => KeyCommandPlan::PlayPause,
        "screenshot" => KeyCommandPlan::Screenshot,
        "lock" => KeyCommandPlan::LockScreen,
        "screen" => KeyCommandPlan::ScreenOff,
        "miniled" => KeyCommandPlan::ToggleMiniled,
        "aura" => KeyCommandPlan::CycleAura(if shift { -1 } else { 1 }),
        "visual" => KeyCommandPlan::CycleVisual(if shift { -1 } else { 1 }),
        "performance" => KeyCommandPlan::CyclePerformance(shift),
        "ghelper" => KeyCommandPlan::ToggleApp,
        "fnlock" => KeyCommandPlan::FnLock,
        "overlay" => KeyCommandPlan::ToggleOverlay,
        "micmute" => KeyCommandPlan::MicMute,
        "brightness_up" => KeyCommandPlan::BrightnessUp,
        "brightness_down" => KeyCommandPlan::BrightnessDown,
        "screenpad_up" => KeyCommandPlan::ScreenpadUp,
        "screenpad_down" => KeyCommandPlan::ScreenpadDown,
        "custom" => KeyCommandPlan::Custom,
        "calculator" => KeyCommandPlan::Calculator,
        "controller" => KeyCommandPlan::Controller,
        "touchscreen" => KeyCommandPlan::Touchscreen,
        "touchpad" => KeyCommandPlan::Touchpad,
        _ => KeyCommandPlan::Noop,
    }
}

pub fn next_backlight(current: i32, delta: i32, maximum: i32) -> Option<i32> {
    if delta > maximum {
        current.wrapping_add(1).checked_rem(maximum.wrapping_add(1))
    } else {
        Some(current.wrapping_add(delta).min(maximum).max(0))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BacklightPlan {
    pub config_key: &'static str,
    pub level: i32,
    pub apply_aura: bool,
}

/// Describe `SetBacklight`'s configuration and Aura branches without touching either API.
pub fn set_backlight_plan(
    power: Option<i32>,
    battery: Option<i32>,
    online: bool,
    delta: i32,
    maximum: i32,
    force: bool,
    optimization_running: bool,
) -> Option<BacklightPlan> {
    if maximum < 0 {
        return None;
    }
    let current = if online { power } else { battery }.unwrap_or(1);
    Some(BacklightPlan {
        config_key: if online {
            "keyboard_brightness"
        } else {
            "keyboard_brightness_ac"
        },
        level: next_backlight(current, delta, maximum)?,
        apply_aura: force || !optimization_running,
    })
}

pub fn fn_lock_value(enabled: bool, inverted: bool) -> (i32, [u8; 4]) {
    (
        i32::from(enabled ^ inverted),
        [0x5a, 0xd0, 0x4e, u8::from(!enabled)],
    )
}

pub fn tent_state(tent: i32, tablet: i32) -> i32 {
    if tent > 0 && tablet == 0 { 0 } else { tent }
}

pub fn screenpad_brightness(percent: i32) -> u8 {
    [0, 4, 9, 14, 21, 32, 48, 73, 111, 169, 255][(percent / 10).clamp(0, 10) as usize]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_values_require_entire_lowercase_prefix_command() {
        assert_eq!(parse_hex_values("0x0A ff 1"), [10, 255, 1]);
        assert_eq!(
            parse_hex_values("aa bb cc dd ee"),
            [170, 187, 204, 221, 238]
        );
        assert!(parse_hex_values("aa nope").is_empty());
        assert!(parse_hex_values("0X10").is_empty());
        assert!(parse_hex_values(" aa").is_empty());
        assert_eq!(parse_hex_values("aa\n"), [170]);
    }

    #[test]
    fn modifier_parser_keeps_default_only_for_empty_input() {
        let default = MODIFIER_SHIFT | MODIFIER_CONTROL;
        assert_eq!(parse_modifier_keys("", default), default);
        assert_eq!(
            parse_modifier_keys("Win-control-unknown", default),
            MODIFIER_WIN | MODIFIER_CONTROL
        );
        assert_eq!(
            parse_modifier_keys("ALT-shift", default),
            MODIFIER_ALT | MODIFIER_SHIFT
        );
    }

    #[test]
    fn carrier_and_ally_dispatch_precede_service_fallback() {
        let mut ctx = EventContext {
            ally: true,
            optimization_running: true,
            ..Default::default()
        };
        assert_eq!(
            event_actions(165, ctx, Binding::None),
            [Action::Paddle, Action::Slot("paddle")]
        );
        assert_eq!(
            event_actions(181, ctx, Binding::Carrier),
            [Action::Slot("m5")]
        );
        assert_eq!(event_actions(16, ctx, Binding::None), []);
        ctx.optimization_running = false;
        ctx.duo = true;
        ctx.matrix = true;
        ctx.shift_only = true;
        assert_eq!(
            event_actions(16, ctx, Binding::None),
            [Action::Screenpad(-10)]
        );
        ctx.duo = false;
        assert_eq!(
            event_actions(32, ctx, Binding::None),
            [Action::CycleMatrix(1)]
        );
    }

    #[test]
    fn swapped_brightness_keys_still_do_what_is_printed_on_them() {
        for swapped_brightness in [false, true] {
            let context = EventContext {
                swapped_brightness,
                ..Default::default()
            };
            // 正常机型：16 变暗，32 变亮。
            for (event, up) in [(16, swapped_brightness), (32, !swapped_brightness)] {
                assert_eq!(
                    event_actions(event, context, Binding::None),
                    [Action::DisplayBrightness(up)]
                );
            }
        }
    }

    #[test]
    fn key_command_plan_preserves_saved_action_defaults_and_shift_direction() {
        assert_eq!(
            key_command_plan("m4", None, false, false),
            KeyCommandPlan::ToggleApp
        );
        assert_eq!(
            key_command_plan("m3", Some(""), false, false),
            KeyCommandPlan::MicMute
        );
        assert_eq!(
            key_command_plan("m3", Some(""), true, false),
            KeyCommandPlan::Noop
        );
        assert_eq!(
            key_command_plan("fnf4", Some("aura"), false, true),
            KeyCommandPlan::CycleAura(-1)
        );
        assert_eq!(
            key_command_plan("x", Some("volume_up"), false, false),
            KeyCommandPlan::VolumeUp
        );
        assert_eq!(
            key_command_plan("x", Some("unknown"), false, false),
            KeyCommandPlan::Noop
        );
    }

    #[test]
    fn brightness_limits_wrap_and_tent_notebook_override() {
        assert_eq!(next_backlight(3, 4, 3), Some(0));
        assert_eq!(next_backlight(3, 4, 8), Some(7));
        assert_eq!(next_backlight(3, 4, -1), None);
        assert_eq!(fn_lock_value(true, true), (0, [0x5a, 0xd0, 0x4e, 0]));
        assert_eq!(screenpad_brightness(99), 169);
        assert_eq!(screenpad_brightness(-10), 0);
        assert_eq!(tent_state(2, 0), 0);
        assert_eq!(tent_state(2, -1), 2);
        assert_eq!(
            set_backlight_plan(Some(3), Some(1), true, 1, 3, false, true),
            Some(BacklightPlan {
                config_key: "keyboard_brightness",
                level: 3,
                apply_aura: false
            })
        );
        assert_eq!(
            set_backlight_plan(None, Some(1), false, -1, 3, true, true),
            Some(BacklightPlan {
                config_key: "keyboard_brightness_ac",
                level: 0,
                apply_aura: true
            })
        );
        assert_eq!(
            set_backlight_plan(Some(1), None, true, 1, -1, false, false),
            None
        );
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BacklightIdle {
    Unchanged,
    TurnOff,
    RestoreAutomatic,
}

pub fn backlight_idle(level: i32, timeout: i32, idle_seconds: f64, active: bool) -> BacklightIdle {
    if level == 0 || timeout == 0 {
        return BacklightIdle::Unchanged;
    }
    if active && idle_seconds > f64::from(timeout) {
        BacklightIdle::TurnOff
    } else if !active && idle_seconds < f64::from(timeout) {
        BacklightIdle::RestoreAutomatic
    } else {
        BacklightIdle::Unchanged
    }
}

/// `app/Input/AmbientLight.cs` 的 Reset、Init 和 Timer_Elapsed 去抖。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AmbientBacklight {
    pub last_level: Option<i32>,
    pub pending_level: Option<i32>,
}

impl AmbientBacklight {
    pub fn observe(
        &mut self,
        lux: Option<f32>,
        threshold: Option<i32>,
        maximum: i32,
        blocked: bool,
    ) -> Option<i32> {
        let lux = lux?;
        if blocked || lux < 0. {
            return None;
        }
        let threshold = threshold.unwrap_or(10).clamp(1, 400) as f32;
        let level = if lux < threshold * 15. / 400. {
            3
        } else if lux < threshold / 4. {
            2
        } else if lux < threshold {
            1
        } else {
            0
        };
        if self.last_level == Some(level) {
            self.pending_level = None;
            return None;
        }
        if self.pending_level != Some(level) {
            self.pending_level = Some(level);
            return None;
        }
        self.last_level = Some(level);
        self.pending_level = None;
        Some(level.min(maximum))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScreenpadStep {
    Toggle(bool),
    Brightness(u8),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScreenpadPlan {
    pub percent: i32,
    pub delay_ms: Option<u32>,
    pub steps: [ScreenpadStep; 2],
}

pub fn screenpad_action(
    percent: i32,
    instant: bool,
    configured_delay: Option<i32>,
) -> ScreenpadPlan {
    use ScreenpadStep::{Brightness, Toggle};
    let delay = configured_delay.unwrap_or(1500);
    let brightness = Brightness(screenpad_brightness(percent));
    ScreenpadPlan {
        percent,
        delay_ms: (!instant && delay > 0).then_some(delay as u32),
        steps: if percent >= 0 {
            [Toggle(true), brightness]
        } else {
            [brightness, Toggle(false)]
        },
    }
}

pub fn set_screenpad(
    saved: Option<i32>,
    delta: i32,
    configured_delay: Option<i32>,
) -> ScreenpadPlan {
    let saved = saved.unwrap_or(100);
    if delta == 100 {
        let next = if saved < 0 {
            100
        } else if saved >= 100 {
            0
        } else {
            -10
        };
        screenpad_action(next, false, configured_delay)
    } else {
        screenpad_action(
            saved.wrapping_add(delta).clamp(0, 100),
            true,
            configured_delay,
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CameraAction {
    Acpi(i32),
    StatusOnly,
    VendorCameraStatus(i32),
}

pub fn toggle_camera(shutter: i32, saved: Option<i32>) -> CameraAction {
    let state = shutter & 1;
    match shutter & !1 {
        0 => CameraAction::Acpi(state ^ 1),
        0x40000 => CameraAction::StatusOnly,
        0xc0000 => CameraAction::VendorCameraStatus(state ^ 1),
        0x100000 => CameraAction::Acpi(4 | state),
        _ => CameraAction::VendorCameraStatus(match saved {
            Some(0) => 1,
            Some(value) if value > 0 => 0,
            _ => 2,
        }),
    }
}

#[cfg(test)]
mod policy_tests {
    use super::*;

    #[test]
    fn ambient_two_observations_and_idle_strict_thresholds() {
        let mut ambient = AmbientBacklight::default();
        assert_eq!(ambient.observe(Some(0.), None, 2, false), None);
        assert_eq!(ambient.observe(None, None, 2, false), None);
        assert_eq!(ambient.observe(Some(0.), None, 2, true), None);
        assert_eq!(ambient.observe(Some(0.), None, 2, false), Some(2));
        assert_eq!(ambient.observe(Some(2.5), None, 3, false), None);
        assert_eq!(ambient.observe(Some(2.5), None, 3, false), Some(1));
        assert_eq!(backlight_idle(3, 60, 60., true), BacklightIdle::Unchanged);
        assert_eq!(backlight_idle(3, 60, 61., true), BacklightIdle::TurnOff);
        assert_eq!(
            backlight_idle(3, 60, 59., false),
            BacklightIdle::RestoreAutomatic
        );
    }

    #[test]
    fn screenpad_cycle_delays_and_orders_on_off_differently() {
        use ScreenpadStep::{Brightness, Toggle};
        assert_eq!(
            set_screenpad(Some(60), 100, None),
            ScreenpadPlan {
                percent: -10,
                delay_ms: Some(1500),
                steps: [Brightness(0), Toggle(false)]
            }
        );
        assert_eq!(
            set_screenpad(Some(-10), 100, Some(0)),
            ScreenpadPlan {
                percent: 100,
                delay_ms: None,
                steps: [Toggle(true), Brightness(255)]
            }
        );
        assert_eq!(
            set_screenpad(Some(30), 10, Some(900)),
            ScreenpadPlan {
                percent: 40,
                delay_ms: None,
                steps: [Toggle(true), Brightness(21)]
            }
        );
    }

    #[test]
    fn camera_feature_mask_and_unknown_saved_state() {
        assert_eq!(toggle_camera(0, None), CameraAction::Acpi(1));
        assert_eq!(toggle_camera(0x40001, None), CameraAction::StatusOnly);
        assert_eq!(
            toggle_camera(0xc0001, Some(0)),
            CameraAction::VendorCameraStatus(0)
        );
        assert_eq!(toggle_camera(0x100001, None), CameraAction::Acpi(5));
        assert_eq!(toggle_camera(-1, None), CameraAction::VendorCameraStatus(2));
        assert_eq!(
            toggle_camera(-1, Some(1)),
            CameraAction::VendorCameraStatus(0)
        );
        assert_eq!(
            toggle_camera(-1, Some(0)),
            CameraAction::VendorCameraStatus(1)
        );
    }
}
