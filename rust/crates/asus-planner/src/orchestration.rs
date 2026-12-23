//! `ClamshellModeControl`、`Keystone` 和 `InputDispatcher` 中可以脱离 WinForms、
//! 注册表和系统事件的决策部分。调用方负责实际读取电源状态、注册表和显示器。

pub mod system_helpers;

/// `ScheduleLidToggle` 的延迟：`clamshell_delay` 至少 2000 ms。
pub fn lid_settle_delay_ms(clamshell_delay: i32) -> i32 {
    clamshell_delay.max(2_000)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lid_settle_delay_has_a_minimum() {
        assert_eq!(lid_settle_delay_ms(500), 2_000);
        assert_eq!(lid_settle_delay_ms(3_500), 3_500);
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
}
