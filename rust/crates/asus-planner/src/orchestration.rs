//! `ClamshellModeControl`、`Keystone` 和 `InputDispatcher` 中可以脱离 WinForms、
//! 注册表和系统事件的决策部分。调用方负责实际读取电源状态、注册表和显示器。

pub mod system_helpers;

use crate::power::{self, IndexStep};

/// `ClamshellModeControl.IsClamshellReady`：有外接显示器，且接着充电器或允许电池模式。
pub fn is_clamshell_ready(
    external_display: bool,
    charger_online: bool,
    clamshell_battery: bool,
) -> bool {
    external_display && (charger_online || clamshell_battery)
}

/// `GetDefaultLidAction`：配置缺失时为 1（睡眠），超出 0..=3 也回到 1。
pub fn default_lid_action(configured: Option<i32>) -> i32 {
    match configured.unwrap_or(1) {
        value @ 0..=3 => value,
        _ => 1,
    }
}

/// `CheckAndSaveLidAction` 的结果。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LidActionCheck {
    pub value: i32,
    /// 需要写入 `clamshell_default_lid_action` 的值。
    pub save: Option<i32>,
}

/// `CheckAndSaveLidAction`：已保存过就原样返回；否则只在当前交流电盖子动作是
/// 休眠（2）或关机（3）时保存，读取失败或其他值都返回 1 且不保存。
/// `saved` 为配置值（缺失为 -1），`current_ac` 为 `GetLidAction(true)` 的结果。
pub fn check_and_save_lid_action(saved: i32, current_ac: Option<i32>) -> LidActionCheck {
    if saved != -1 {
        return LidActionCheck {
            value: saved,
            save: None,
        };
    }
    match current_ac {
        Some(value @ (2 | 3)) => LidActionCheck {
            value,
            save: Some(value),
        },
        _ => LidActionCheck {
            value: 1,
            save: None,
        },
    }
}

/// `ScheduleLidToggle` 的延迟：`clamshell_delay` 至少 2000 ms。
pub fn lid_settle_delay_ms(clamshell_delay: i32) -> i32 {
    clamshell_delay.max(2_000)
}

/// `ToggleLidAction`，以及它调用的 `EnableClamshellMode` / `DisableClamshellMode`。
/// 返回交流电盖子动作的写入步骤；功能关闭或当前值已经是目标值时为空。
pub fn toggle_lid_action(
    enabled: bool,
    ready: bool,
    current_ac: i32,
    default_action: i32,
) -> Vec<IndexStep> {
    if !enabled {
        return Vec::new();
    }
    let target = if ready { 0 } else { default_action };
    if current_ac == target {
        return Vec::new();
    }
    power::lid_action(target, true)
}

/// `Keystone` 使用的 HKCU 子键和声音文件。
pub const KEYSTONE_REGISTRY_PATH: &str =
    r"AppEvents\Schemes\Apps\.Default\ProximityConnection\.Current";
pub const KEYSTONE_SOUND_FILE: &str = r"C:\WINDOWS\media\Windows Proximity Connection.wav";

/// `Keystone.IsEnabled`：子键缺失或默认值为空都视为关闭。
pub fn keystone_enabled(default_value: Option<&str>) -> bool {
    default_value.is_some_and(|value| !value.is_empty())
}

/// `Keystone.SetEnabled`：子键缺失时不写；否则把默认值写成声音文件或空串（REG_SZ）。
pub fn keystone_value(key_exists: bool, enabled: bool) -> Option<&'static str> {
    if !key_exists {
        return None;
    }
    Some(if enabled { KEYSTONE_SOUND_FILE } else { "" })
}

/// `InputDispatcher.InitBacklightTimer`：电池模式看 `keyboard_timeout`，
/// 接电时看 `keyboard_ac_timeout`。
pub fn backlight_timer_enabled(
    keyboard_timeout: i32,
    keyboard_ac_timeout: i32,
    online: bool,
) -> bool {
    (keyboard_timeout > 0 && !online) || (keyboard_ac_timeout > 0 && online)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BacklightAutoStep {
    /// `Aura.ApplyBrightness(GetBacklight(), "Auto")`。
    ApplyBrightness,
    /// `backlightActivity = true`。
    MarkActivity,
    /// `AmbientLight.Reset()`。
    ResetAmbient,
}

/// `InputDispatcher.SetBacklightAuto`：合盖或帐篷模式时什么都不做。
pub fn backlight_auto_steps(lid_closed: bool, tent_mode: bool) -> Vec<BacklightAutoStep> {
    if lid_closed || tent_mode {
        return Vec::new();
    }
    vec![
        BacklightAutoStep::ApplyBrightness,
        BacklightAutoStep::MarkActivity,
        BacklightAutoStep::ResetAmbient,
    ]
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DispatcherInitStep {
    DisposeListener,
    /// `acpi.DeviceInit()`。
    DeviceInit,
    /// `MKeyControl.ApplyAll()`。
    ApplyMKeys,
    /// `acpi.DeviceGet(CameraShutter)`。
    ReadCameraShutter,
    StartKeyboardListener,
    InitCamera,
    InitBacklightTimer,
    InitAmbientLight,
    InitMuteLed,
}

/// `InputDispatcher.Init` 的顺序。ASUS Optimization 服务运行时不读相机快门、
/// 不启动键盘监听，也不初始化相机。
pub fn dispatcher_init_steps(
    has_listener: bool,
    optimization_running: bool,
) -> Vec<DispatcherInitStep> {
    use DispatcherInitStep::*;
    let mut steps = Vec::new();
    if has_listener {
        steps.push(DisposeListener);
    }
    steps.extend([DeviceInit, ApplyMKeys]);
    if !optimization_running {
        steps.extend([ReadCameraShutter, StartKeyboardListener, InitCamera]);
    }
    steps.extend([InitBacklightTimer, InitAmbientLight, InitMuteLed]);
    steps
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamshell_readiness_and_default_action() {
        assert!(is_clamshell_ready(true, true, false));
        assert!(is_clamshell_ready(true, false, true));
        assert!(!is_clamshell_ready(true, false, false));
        assert!(!is_clamshell_ready(false, true, true));
        assert_eq!(default_lid_action(None), 1);
        assert_eq!(default_lid_action(Some(3)), 3);
        assert_eq!(default_lid_action(Some(0)), 0);
        assert_eq!(default_lid_action(Some(4)), 1);
        assert_eq!(default_lid_action(Some(-1)), 1);
        assert_eq!(lid_settle_delay_ms(500), 2_000);
        assert_eq!(lid_settle_delay_ms(3_500), 3_500);
    }

    #[test]
    fn lid_action_save_only_keeps_hibernate_or_shutdown() {
        assert_eq!(
            check_and_save_lid_action(2, Some(3)),
            LidActionCheck {
                value: 2,
                save: None
            }
        );
        assert_eq!(
            check_and_save_lid_action(-1, Some(3)),
            LidActionCheck {
                value: 3,
                save: Some(3)
            }
        );
        for current in [Some(0), Some(1), None] {
            assert_eq!(
                check_and_save_lid_action(-1, current),
                LidActionCheck {
                    value: 1,
                    save: None
                }
            );
        }
    }

    #[test]
    fn toggle_lid_action_enables_or_restores_and_skips_noop() {
        assert!(toggle_lid_action(false, true, 1, 1).is_empty());
        assert_eq!(
            toggle_lid_action(true, true, 1, 1),
            power::lid_action(0, true)
        );
        assert!(toggle_lid_action(true, true, 0, 1).is_empty());
        assert_eq!(
            toggle_lid_action(true, false, 0, 2),
            power::lid_action(2, true)
        );
        assert!(toggle_lid_action(true, false, 2, 2).is_empty());
    }

    #[test]
    fn keystone_registry_value_rules() {
        assert!(!keystone_enabled(None));
        assert!(!keystone_enabled(Some("")));
        assert!(keystone_enabled(Some(KEYSTONE_SOUND_FILE)));
        assert_eq!(keystone_value(false, true), None);
        assert_eq!(keystone_value(true, true), Some(KEYSTONE_SOUND_FILE));
        assert_eq!(keystone_value(true, false), Some(""));
    }

    #[test]
    fn backlight_timer_and_auto_steps() {
        assert!(backlight_timer_enabled(60, 0, false));
        assert!(!backlight_timer_enabled(60, 0, true));
        assert!(backlight_timer_enabled(0, 30, true));
        assert!(!backlight_timer_enabled(0, 30, false));
        assert!(!backlight_timer_enabled(0, 0, true));
        assert!(backlight_auto_steps(true, false).is_empty());
        assert!(backlight_auto_steps(false, true).is_empty());
        assert_eq!(
            backlight_auto_steps(false, false),
            vec![
                BacklightAutoStep::ApplyBrightness,
                BacklightAutoStep::MarkActivity,
                BacklightAutoStep::ResetAmbient,
            ]
        );
    }

    #[test]
    fn dispatcher_init_skips_listener_when_optimization_runs() {
        use DispatcherInitStep::*;
        assert_eq!(
            dispatcher_init_steps(true, false),
            vec![
                DisposeListener,
                DeviceInit,
                ApplyMKeys,
                ReadCameraShutter,
                StartKeyboardListener,
                InitCamera,
                InitBacklightTimer,
                InitAmbientLight,
                InitMuteLed,
            ]
        );
        assert_eq!(
            dispatcher_init_steps(false, true),
            vec![
                DeviceInit,
                ApplyMKeys,
                InitBacklightTimer,
                InitAmbientLight,
                InitMuteLed
            ]
        );
    }
}
