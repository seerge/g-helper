//! `Extra.cs` 中可以脱离 WinForms、配置存储和实际设备调用的纯选择逻辑。

use crate::power::{self, IndexStep};
use asus_acpi::{
    AcpiWriteRequest, DeviceId, apu_memory_request, boot_sound_request, cores_request,
    status_led_request, vram_memory_request,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct KeyAction {
    pub key: &'static str,
    pub label: &'static str,
}

const BASE_ACTIONS: [KeyAction; 23] = [
    KeyAction {
        key: "",
        label: "empty",
    },
    KeyAction {
        key: "volume_down",
        label: "volume_down",
    },
    KeyAction {
        key: "volume_up",
        label: "volume_up",
    },
    KeyAction {
        key: "backlight_down",
        label: "backlight_down",
    },
    KeyAction {
        key: "backlight_up",
        label: "backlight_up",
    },
    KeyAction {
        key: "mute",
        label: "volume_mute",
    },
    KeyAction {
        key: "screenshot",
        label: "print_screen",
    },
    KeyAction {
        key: "play",
        label: "play_pause",
    },
    KeyAction {
        key: "aura",
        label: "toggle_aura",
    },
    KeyAction {
        key: "performance",
        label: "performance_mode",
    },
    KeyAction {
        key: "screen",
        label: "toggle_screen",
    },
    KeyAction {
        key: "lock",
        label: "lock_screen",
    },
    KeyAction {
        key: "miniled",
        label: "toggle_miniled",
    },
    KeyAction {
        key: "fnlock",
        label: "toggle_fn_lock",
    },
    KeyAction {
        key: "brightness_down",
        label: "brightness_down",
    },
    KeyAction {
        key: "brightness_up",
        label: "brightness_up",
    },
    KeyAction {
        key: "visual",
        label: "visual_mode",
    },
    KeyAction {
        key: "touchpad",
        label: "toggle_touchpad",
    },
    KeyAction {
        key: "touchscreen",
        label: "toggle_touchscreen",
    },
    KeyAction {
        key: "micmute",
        label: "mute_mic",
    },
    KeyAction {
        key: "ghelper",
        label: "open_ghelper",
    },
    KeyAction {
        key: "overlay",
        label: "overlay",
    },
    KeyAction {
        key: "custom",
        label: "custom",
    },
];

/// Preserve `SetKeyCombo`'s insertion order and per-key default substitutions.
pub fn key_action_catalog(name: &str, duo: bool, ally: bool) -> Vec<KeyAction> {
    let mut actions = BASE_ACTIONS.to_vec();
    if duo {
        actions.push(KeyAction {
            key: "screenpad_down",
            label: "screenpad_down",
        });
        actions.push(KeyAction {
            key: "screenpad_up",
            label: "screenpad_up",
        });
    }
    if ally {
        actions.push(KeyAction {
            key: "controller",
            label: "controller_mode",
        });
    }

    let (default_label, removed) = match name {
        "m1" => (Some("volume_down"), &["volume_down", "volume_up"][..]),
        "m2" => (Some("volume_up"), &["volume_up", "volume_down"][..]),
        "m3" => (Some("mute_mic"), &["micmute"][..]),
        "m4" => (Some("open_ghelper"), &["ghelper"][..]),
        "m5" => (Some("performance_mode"), &["performance"][..]),
        "fnf4" => (Some("toggle_aura"), &["aura"][..]),
        "fnc" => (Some("toggle_fn_lock"), &["fnlock"][..]),
        "fnv" => (Some("visual_mode"), &["visual"][..]),
        "fne" => (Some("calculator"), &[][..]),
        "paddle" | "cc" => (Some("empty"), &[][..]),
        _ => (None, &[][..]),
    };
    if let Some(label) = default_label
        && let Some(empty) = actions.iter_mut().find(|action| action.key.is_empty())
    {
        empty.label = label;
    }
    actions.retain(|action| !removed.contains(&action.key));
    actions
}

pub fn normalize_action(saved: Option<&str>, actions: &[KeyAction]) -> &'static str {
    let Some(saved) = saved else { return "" };
    actions
        .iter()
        .find(|action| action.key == saved)
        .map_or("", |action| action.key)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ApuMemoryPlan {
    NeedsAdministrator,
    IntelIndex(i32),
    AcpiMemoryIndex(i32),
    AcpiVramValue(i32),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AcpiApplyStep {
    Request(AcpiWriteRequest),
    /// `AppConfig.Set(key, value)`：VRAM 路径在请求后保存所选值，
    /// 供 `InitVramMem` 在固件读回 0 时回退。
    SaveConfig {
        key: &'static str,
        value: i32,
    },
    RebootAfterSeconds(u8),
}

/// Preserve `ComboAPU_SelectedIndexChanged`'s administrator gate and route order.
pub fn apu_memory_plan(
    memory_index: usize,
    intel_supported: bool,
    administrator: bool,
    vram_options: &[i32],
) -> Option<ApuMemoryPlan> {
    let index = i32::try_from(memory_index).ok()?;
    if intel_supported {
        return Some(if administrator {
            ApuMemoryPlan::IntelIndex(index)
        } else {
            ApuMemoryPlan::NeedsAdministrator
        });
    }
    if vram_options.is_empty() {
        Some(ApuMemoryPlan::AcpiMemoryIndex(index))
    } else {
        Some(ApuMemoryPlan::AcpiVramValue(
            *vram_options.get(memory_index)?,
        ))
    }
}

pub fn acpi_apu_apply_plan(
    memory_index: usize,
    vram_options: &[i32],
) -> Option<Vec<AcpiApplyStep>> {
    if vram_options.is_empty() {
        return Some(vec![
            AcpiApplyStep::Request(apu_memory_request(memory_index)?),
            AcpiApplyStep::RebootAfterSeconds(1),
        ]);
    }
    let value = *vram_options.get(memory_index)?;
    Some(vec![
        AcpiApplyStep::Request(vram_memory_request(value)),
        AcpiApplyStep::SaveConfig {
            key: "vram_mem",
            value,
        },
        AcpiApplyStep::RebootAfterSeconds(1),
    ])
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VramMenu {
    pub labels: Vec<String>,
    pub selected_index: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum VramMenuSource {
    Acpi {
        options: Vec<i32>,
        unit_mb: i32,
        current: i32,
        saved: i32,
    },
    Intel {
        sizes_gb: Vec<i32>,
        selected_index: usize,
    },
    AllyApu {
        selected_index: i32,
    },
}

fn vram_gib_label(value_mb: i32) -> String {
    let value = f64::from(value_mb) / 1024.0;
    let mut label = format!("{value:.1}");
    if label.ends_with(".0") {
        label.truncate(label.len() - 2);
    }
    format!("{label}G")
}

/// Preserve `InitVramMem`'s source priority, labels and selection fallback.
/// The caller supplies the already-observed ACPI, Intel or Ally values.
pub fn vram_menu(source: VramMenuSource) -> Option<VramMenu> {
    match source {
        VramMenuSource::Acpi {
            options,
            unit_mb,
            current,
            saved,
        } if !options.is_empty() => {
            let current = if current != 0 { current } else { saved };
            let labels = options
                .iter()
                .map(|option| {
                    if *option == 0 {
                        String::from("Auto")
                    } else {
                        vram_gib_label(option.saturating_mul(unit_mb))
                    }
                })
                .collect();
            let selected_index = options
                .iter()
                .position(|option| *option == current)
                .unwrap_or(0);
            Some(VramMenu {
                labels,
                selected_index,
            })
        }
        VramMenuSource::Intel {
            sizes_gb,
            selected_index,
        } => {
            let mut labels = Vec::with_capacity(sizes_gb.len() + 1);
            labels.push(String::from("Auto"));
            labels.extend(sizes_gb.into_iter().map(|size| format!("{size}G")));
            Some(VramMenu {
                labels,
                selected_index,
            })
        }
        VramMenuSource::AllyApu { selected_index } if selected_index >= 0 => Some(VramMenu {
            labels: Vec::new(),
            selected_index: selected_index as usize,
        }),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CoreLimits {
    pub e_min: i32,
    pub p_min: i32,
    pub e_max: i32,
    pub p_max: i32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CoreObservation {
    pub current_e: i32,
    pub current_p: i32,
    pub max_e: i32,
    pub max_p: i32,
    pub observed_min_e: i32,
    pub observed_min_p: i32,
    pub default_min_e: i32,
    pub default_min_p: i32,
    pub force_eight_e_cores: bool,
}

/// Normalizes the ACPI core bounds used by `InitCores` before the UI builds
/// its two selection lists. The current core counts are returned separately
/// so the caller can clamp the selected indices to the normalized ranges.
pub fn normalize_core_limits(observation: CoreObservation) -> Option<(CoreLimits, (i32, i32))> {
    let CoreObservation {
        current_e,
        current_p,
        mut max_e,
        mut max_p,
        observed_min_e,
        observed_min_p,
        default_min_e,
        default_min_p,
        force_eight_e_cores,
    } = observation;
    if [current_e, current_p, max_e, max_p]
        .into_iter()
        .any(|value| value < 0)
    {
        return None;
    }
    if max_e == 0 {
        max_e = 8;
    }
    if max_p == 0 {
        max_p = 6;
    }
    if force_eight_e_cores {
        max_e = max_e.max(8);
    }
    max_e = max_e.max(4);
    let min_e = if observed_min_p >= 1 {
        observed_min_e.min(max_e)
    } else {
        default_min_e
    };
    let min_p = if observed_min_p >= 1 {
        observed_min_p.min(max_p)
    } else {
        default_min_p
    };
    Some((
        CoreLimits {
            e_min: min_e,
            p_min: min_p,
            e_max: max_e,
            p_max: max_p,
        },
        (current_e, current_p),
    ))
}

pub fn core_selection(limits: CoreLimits, e_index: usize, p_index: usize) -> Option<(i32, i32)> {
    let e_index = i32::try_from(e_index).ok()?;
    let p_index = i32::try_from(p_index).ok()?;
    let e_cores = limits.e_min.checked_add(e_index)?;
    let p_cores = limits.p_min.checked_add(p_index)?;
    (e_cores <= limits.e_max && p_cores <= limits.p_max).then_some((e_cores, p_cores))
}

pub fn core_apply_plan(
    limits: CoreLimits,
    e_index: usize,
    p_index: usize,
) -> Option<Vec<AcpiApplyStep>> {
    let (e_cores, p_cores) = core_selection(limits, e_index, p_index)?;
    Some(vec![
        AcpiApplyStep::Request(cores_request(e_cores, p_cores)?),
        AcpiApplyStep::RebootAfterSeconds(1),
    ])
}

/// Returns the read-only ACPI endpoints used by Extra.cs during startup.
pub const fn startup_status_read_devices() -> [DeviceId; 2] {
    [DeviceId::BOOT_SOUND, DeviceId::STATUS_LED]
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StartupSettingStep {
    Acpi(AcpiWriteRequest),
    SaveConfig { key: &'static str, value: i32 },
}

/// Preserve `CheckBootSound_CheckedChanged`: perform the ACPI write before
/// persisting the fallback value used on the next startup.
pub fn boot_sound_plan(enabled: bool) -> [StartupSettingStep; 2] {
    [
        StartupSettingStep::Acpi(boot_sound_request(enabled)),
        StartupSettingStep::SaveConfig {
            key: "boot_sound",
            value: i32::from(enabled),
        },
    ]
}

/// `Extra` 构造时的开机音效复选框：读数小于 0 时隐藏；读数小于 0 或超过
/// `u16::MAX` 时改用配置 `boot_sound`（缺失为 0）；值为 1 才勾选。
/// 返回 (visible, checked)。
pub fn boot_sound_checkbox(read: i32, saved: Option<i32>) -> (bool, bool) {
    let value = if read < 0 || read > i32::from(u16::MAX) {
        saved.unwrap_or(0)
    } else {
        read
    };
    (read >= 0, value == 1)
}

/// `Extra` 构造时的状态灯复选框：读数小于 0 时隐藏，大于 0 时勾选。
pub fn status_led_checkbox(read: i32) -> (bool, bool) {
    (read >= 0, read > 0)
}

pub fn status_led_plan(enabled: bool) -> StartupSettingStep {
    StartupSettingStep::Acpi(status_led_request(enabled))
}

/// Parses the debug ACPI form used by `ButtonACPISend_Click` and returns the
/// same scalar DEVS request without invoking a device.
pub fn acpi_test_request(command: &str, parameter: &str) -> Option<AcpiWriteRequest> {
    let device_id = u32::from_str_radix(command.trim(), 16).ok()?;
    let radix = if parameter.contains('x') { 16 } else { 10 };
    let parameter = parameter.trim();
    let digits = if radix == 16 {
        parameter.strip_prefix("0x").unwrap_or(parameter)
    } else {
        parameter
    };
    let status = i32::from_str_radix(digits, radix).ok()?;
    Some(asus_acpi::devs_scalar_request(
        DeviceId::new(device_id),
        status,
    ))
}

/// Preserves `InitHibernate`'s invalid and out-of-range fallback.
pub fn normalize_hibernate_after(value: i32, maximum: i32) -> i32 {
    if value < 0 || value > maximum {
        0
    } else {
        value
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WindowsPowerSettingStep {
    SaveConfig { key: &'static str, value: i32 },
    Apply(IndexStep),
}

/// Preserve `CheckAspm_CheckedChanged`: save the checkbox value first, then
/// ask `PowerNative` to change ASPM only on the balanced scheme when needed.
pub fn aspm_setting_plan(
    enabled: bool,
    active_scheme: &str,
    current_ac: i32,
) -> Vec<WindowsPowerSettingStep> {
    let mut steps = vec![WindowsPowerSettingStep::SaveConfig {
        key: "aspm",
        value: i32::from(enabled),
    }];
    steps.extend(
        power::aspm(active_scheme, true, current_ac, if enabled { 0 } else { 2 })
            .into_iter()
            .map(WindowsPowerSettingStep::Apply),
    );
    steps
}

/// Preserve `CheckStandbyNetworking_CheckedChanged`'s config-first order and
/// AC/DC values. `None` represents an unavailable registry read.
pub fn standby_networking_plan(
    enabled: bool,
    current: Option<(i32, i32)>,
) -> Vec<WindowsPowerSettingStep> {
    let (ac, dc) = if enabled { (0, 0) } else { (1, 2) };
    let mut steps = vec![WindowsPowerSettingStep::SaveConfig {
        key: "standby_networking",
        value: i32::from(enabled),
    }];
    steps.extend(
        power::standby(current, ac, dc)
            .into_iter()
            .map(WindowsPowerSettingStep::Apply),
    );
    steps
}

pub fn nv_platform_setting_plan(enabled: bool) -> WindowsPowerSettingStep {
    WindowsPowerSettingStep::SaveConfig {
        key: "nv_platform",
        value: i32::from(enabled),
    }
}

pub const fn keyboard_brightness_config_key(on_battery: bool) -> &'static str {
    if on_battery {
        "keyboard_brightness_ac"
    } else {
        "keyboard_brightness"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_catalog_keeps_default_slot_and_removes_duplicate_actions() {
        let actions = key_action_catalog("m1", false, false);
        assert_eq!(
            actions[0],
            KeyAction {
                key: "",
                label: "volume_down"
            }
        );
        assert!(!actions.iter().any(|action| action.key == "volume_down"));
        assert!(!actions.iter().any(|action| action.key == "volume_up"));

        let ally = key_action_catalog("cc", true, true);
        assert_eq!(ally.last().unwrap().key, "controller");
        assert!(ally.iter().any(|action| action.key == "screenpad_up"));
    }

    #[test]
    fn key_catalog_normalizes_unknown_saved_action_to_empty() {
        let actions = key_action_catalog("fnv", false, false);
        assert_eq!(normalize_action(Some("visual"), &actions), "");
        assert_eq!(normalize_action(Some("custom"), &actions), "custom");
        assert_eq!(normalize_action(None, &actions), "");
    }

    #[test]
    fn apu_memory_route_honors_admin_and_source_priority() {
        assert_eq!(
            apu_memory_plan(2, true, false, &[10, 20, 30]),
            Some(ApuMemoryPlan::NeedsAdministrator)
        );
        assert_eq!(
            apu_memory_plan(2, true, true, &[10, 20, 30]),
            Some(ApuMemoryPlan::IntelIndex(2))
        );
        assert_eq!(
            apu_memory_plan(2, false, true, &[]),
            Some(ApuMemoryPlan::AcpiMemoryIndex(2))
        );
        assert_eq!(
            apu_memory_plan(1, false, true, &[10, 20]),
            Some(ApuMemoryPlan::AcpiVramValue(20))
        );
        assert_eq!(apu_memory_plan(2, false, true, &[10, 20]), None);
    }

    #[test]
    fn acpi_apu_apply_plan_selects_index_or_vram_request_and_reboot_stage() {
        let index_plan = acpi_apu_apply_plan(2, &[]).unwrap();
        assert!(matches!(index_plan[0], AcpiApplyStep::Request(_)));
        assert_eq!(index_plan[1], AcpiApplyStep::RebootAfterSeconds(1));
        let AcpiApplyStep::Request(request) = &index_plan[0] else {
            panic!("expected ACPI request")
        };
        assert_eq!(request.args[0..4], [0xc1, 0x00, 0x06, 0x00]);
        assert_eq!(request.args[4..], [3, 1, 0, 0]);

        let vram_plan = acpi_apu_apply_plan(1, &[10, 20]).unwrap();
        let AcpiApplyStep::Request(request) = &vram_plan[0] else {
            panic!("expected VRAM request")
        };
        assert_eq!(request.args[0..4], [0xc4, 0x00, 0x06, 0x00]);
        assert_eq!(request.args[4..], [20, 0, 0, 0]);
        assert_eq!(
            vram_plan[1..],
            [
                AcpiApplyStep::SaveConfig {
                    key: "vram_mem",
                    value: 20
                },
                AcpiApplyStep::RebootAfterSeconds(1),
            ]
        );
        assert_eq!(index_plan.len(), 2);
        assert_eq!(acpi_apu_apply_plan(2, &[10, 20]), None);
    }

    #[test]
    fn vram_menu_keeps_source_priority_labels_and_selection_fallback() {
        let acpi = vram_menu(VramMenuSource::Acpi {
            options: vec![0, 8, 12],
            unit_mb: 256,
            current: 0,
            saved: 12,
        })
        .unwrap();
        assert_eq!(acpi.labels, ["Auto", "2G", "3G"]);
        assert_eq!(acpi.selected_index, 2);

        let missing = vram_menu(VramMenuSource::Acpi {
            options: vec![0, 8],
            unit_mb: 256,
            current: 16,
            saved: 0,
        })
        .unwrap();
        assert_eq!(missing.selected_index, 0);

        let intel = vram_menu(VramMenuSource::Intel {
            sizes_gb: vec![4, 8],
            selected_index: 1,
        })
        .unwrap();
        assert_eq!(intel.labels, ["Auto", "4G", "8G"]);
        assert_eq!(intel.selected_index, 1);
        assert_eq!(
            vram_menu(VramMenuSource::AllyApu { selected_index: -1 }),
            None
        );
    }

    #[test]
    fn core_selection_adds_offsets_and_rejects_over_maximum() {
        let limits = CoreLimits {
            e_min: 2,
            p_min: 4,
            e_max: 6,
            p_max: 8,
        };
        assert_eq!(core_selection(limits, 1, 2), Some((3, 6)));
        assert_eq!(core_selection(limits, 5, 2), None);
    }

    #[test]
    fn core_limit_normalization_keeps_defaults_and_eight_core_override() {
        let (limits, current) = normalize_core_limits(CoreObservation {
            current_e: 4,
            current_p: 6,
            max_e: 0,
            max_p: 0,
            observed_min_e: 1,
            observed_min_p: 0,
            default_min_e: 2,
            default_min_p: 4,
            force_eight_e_cores: true,
        })
        .unwrap();
        assert_eq!(
            limits,
            CoreLimits {
                e_min: 2,
                p_min: 4,
                e_max: 8,
                p_max: 6
            }
        );
        assert_eq!(current, (4, 6));
        let fallback = normalize_core_limits(CoreObservation {
            observed_min_e: -1,
            observed_min_p: -1,
            ..CoreObservation {
                current_e: 4,
                current_p: 6,
                max_e: 8,
                max_p: 6,
                observed_min_e: 1,
                observed_min_p: 1,
                default_min_e: 2,
                default_min_p: 4,
                force_eight_e_cores: false,
            }
        })
        .unwrap();
        assert_eq!(fallback.0.e_min, 2);
        assert_eq!(fallback.0.p_min, 4);
        assert!(
            normalize_core_limits(CoreObservation {
                current_e: -1,
                current_p: 6,
                max_e: 8,
                max_p: 6,
                observed_min_e: 1,
                observed_min_p: 1,
                default_min_e: 2,
                default_min_p: 4,
                force_eight_e_cores: false,
            })
            .is_none()
        );
    }

    #[test]
    fn core_apply_plan_encodes_request_before_reboot_stage() {
        let limits = CoreLimits {
            e_min: 2,
            p_min: 4,
            e_max: 6,
            p_max: 8,
        };
        let plan = core_apply_plan(limits, 1, 2).unwrap();
        let AcpiApplyStep::Request(request) = &plan[0] else {
            panic!("expected core request")
        };
        assert_eq!(request.args[0..4], [0xd2, 0x00, 0x12, 0x00]);
        assert_eq!(request.args[4..], [6, 3, 0, 0]);
        assert_eq!(plan[1], AcpiApplyStep::RebootAfterSeconds(1));
        assert!(core_apply_plan(limits, 5, 2).is_none());
    }

    #[test]
    fn startup_checkboxes_fall_back_to_saved_boot_sound() {
        assert_eq!(boot_sound_checkbox(1, Some(0)), (true, true));
        assert_eq!(boot_sound_checkbox(0, Some(1)), (true, false));
        assert_eq!(boot_sound_checkbox(-1, Some(1)), (false, true));
        assert_eq!(boot_sound_checkbox(-1, None), (false, false));
        assert_eq!(boot_sound_checkbox(65_536, Some(1)), (true, true));
        assert_eq!(boot_sound_checkbox(65_535, Some(1)), (true, false));
        assert_eq!(status_led_checkbox(-1), (false, false));
        assert_eq!(status_led_checkbox(0), (true, false));
        assert_eq!(status_led_checkbox(2), (true, true));
    }

    #[test]
    fn startup_status_reads_keep_boot_sound_then_status_led_order() {
        let devices = startup_status_read_devices();
        assert_eq!(devices.map(DeviceId::raw), [0x0013_0022, 0x0006_00c2]);
    }

    #[test]
    fn startup_toggles_keep_acpi_before_config_and_status_led_payloads() {
        assert_eq!(
            boot_sound_plan(false),
            [
                StartupSettingStep::Acpi(boot_sound_request(false)),
                StartupSettingStep::SaveConfig {
                    key: "boot_sound",
                    value: 0
                }
            ]
        );
        assert_eq!(
            status_led_plan(true),
            StartupSettingStep::Acpi(status_led_request(true))
        );
    }

    #[test]
    fn acpi_test_request_parses_command_and_source_parameter_radix() {
        let decimal = acpi_test_request("110034", "771").unwrap();
        assert_eq!(decimal.args[0..4], [0x34, 0x00, 0x11, 0x00]);
        assert_eq!(decimal.args[4..], [3, 3, 0, 0]);

        let hexadecimal = acpi_test_request("110034", "0x0303").unwrap();
        assert_eq!(hexadecimal.args[4..], [3, 3, 0, 0]);
        assert!(acpi_test_request("zz", "1").is_none());
        assert!(acpi_test_request("110034", "0X0303").is_none());
    }

    #[test]
    fn hibernate_after_keeps_invalid_value_fallback() {
        assert_eq!(normalize_hibernate_after(-1, 240), 0);
        assert_eq!(normalize_hibernate_after(241, 240), 0);
        assert_eq!(normalize_hibernate_after(120, 240), 120);
    }

    #[test]
    fn brightness_uses_the_source_config_keys() {
        assert_eq!(
            keyboard_brightness_config_key(true),
            "keyboard_brightness_ac"
        );
        assert_eq!(keyboard_brightness_config_key(false), "keyboard_brightness");
    }

    #[test]
    fn windows_power_toggles_save_before_applying_source_values() {
        use crate::power::{BALANCED_PLAN, HIGH_PERFORMANCE, IndexStep, Setting};

        assert_eq!(
            aspm_setting_plan(true, BALANCED_PLAN, 2),
            vec![
                WindowsPowerSettingStep::SaveConfig {
                    key: "aspm",
                    value: 1
                },
                WindowsPowerSettingStep::Apply(IndexStep::Ac(Setting::Aspm, 0)),
                WindowsPowerSettingStep::Apply(IndexStep::Reactivate)
            ]
        );
        assert_eq!(aspm_setting_plan(false, HIGH_PERFORMANCE, 0).len(), 1);
        assert_eq!(
            standby_networking_plan(false, Some((0, 0))),
            vec![
                WindowsPowerSettingStep::SaveConfig {
                    key: "standby_networking",
                    value: 0
                },
                WindowsPowerSettingStep::Apply(IndexStep::Ac(Setting::Standby, 1)),
                WindowsPowerSettingStep::Apply(crate::power::IndexStep::Dc(
                    crate::power::Setting::Standby,
                    2
                )),
                WindowsPowerSettingStep::Apply(IndexStep::Reactivate)
            ]
        );
        assert_eq!(
            nv_platform_setting_plan(true),
            WindowsPowerSettingStep::SaveConfig {
                key: "nv_platform",
                value: 1
            }
        );
    }
}
