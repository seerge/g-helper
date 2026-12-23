//! `AppConfig.LoadBios`、OLED 注册表、`Audio`、`DeviceHelper`、`DynamicLightingHelper`、
//! `TouchscreenHelper`、`AmbientLight.IsSupported`、`PowerNative.GetCPUBoost` 和
//! `Settings.WndProc` 中的常量与决策。系统调用（WMI、注册表、Core Audio、CfgMgr32、
//! PowerShell、Sensor API、窗口消息）由调用方完成，这里只处理输入输出。
pub const OLED_CARE_KEY: &str = r"SOFTWARE\ASUS\OLEDCare";
pub const OLED_PIXEL_REFRESH_VALUE: &str = "EnablePixelRefresh";

/// `AppConfig._oledFromRegistry`：HKLM 子键缺失为 false；值缺失按 0 处理；非 0 为 true。
pub fn oled_from_registry(key_exists: bool, pixel_refresh: Option<i32>) -> bool {
    key_exists && pixel_refresh.unwrap_or(0) != 0
}

pub const DN_HAS_PROBLEM: u32 = 0x0000_0400;

/// `DeviceHelper.ProblemText`。
pub fn gpu_problem_text(problem: u32) -> &'static str {
    match problem {
        1 => "Device is not configured",
        10 => "Device cannot start",
        12 => "Not enough free resources",
        14 => "Restart required",
        18 => "Drivers need to be reinstalled",
        21 => "Device is being removed",
        22 => "Device is disabled",
        28 => "Drivers are not installed",
        31 | 39 => "Driver failed to load",
        32 => "Driver service is disabled",
        37 => "Driver initialization failed",
        38 => "Previous driver still loaded, restart required",
        43 => "Device stopped because it reported problems",
        44 => "Device stopped by an application or service",
        48 => "Driver is blocked from loading",
        52 => "Driver signature cannot be verified",
        54 => "Device is being reset",
        _ => "Unknown problem",
    }
}

/// 只检查 NVIDIA（`PCI\VEN_10DE`）和 AMD（`PCI\VEN_1002`），前缀不区分大小写。
pub fn is_discrete_gpu_instance(id: &str) -> bool {
    ["PCI\\VEN_10DE", "PCI\\VEN_1002"].iter().any(|prefix| {
        id.get(..prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
    })
}

/// `CM_Get_Device_ID_ListW` 返回的多字符串按 `\0` 拆分并去掉空项。
pub fn split_device_id_list(buffer: &str) -> impl Iterator<Item = &str> {
    buffer.split('\0').filter(|id| !id.is_empty())
}

/// `GetGpuError` 枚举到的一个显示设备。`status` 为 `None` 表示定位或读状态失败。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DisplayDevice<'a> {
    pub instance_id: &'a str,
    pub status: Option<(u32, u32)>,
    pub description: Option<&'a str>,
}

/// `GetGpuError`：后面的问题设备覆盖前面的结果；没有描述时用实例 ID。
pub fn gpu_error(devices: &[DisplayDevice<'_>]) -> Option<String> {
    let mut error = None;
    for device in devices {
        if !is_discrete_gpu_instance(device.instance_id) {
            continue;
        }
        let Some((status, problem)) = device.status else {
            continue;
        };
        if status & DN_HAS_PROBLEM == 0 {
            continue;
        }
        let name = device
            .description
            .map(|text| text.trim_end_matches('\0'))
            .unwrap_or(device.instance_id);
        error = Some(format!(
            "{name}\nError {problem}: {}",
            gpu_problem_text(problem)
        ));
    }
    error
}

pub const DYNAMIC_LIGHTING_DEVICES_KEY: &str = r"Software\Microsoft\Lighting\Devices";
pub const DYNAMIC_LIGHTING_VALUE: &str = "AmbientLightingEnabled";
pub const DYNAMIC_LIGHTING_SETTINGS_URI: &str = "ms-settings:personalization-lighting";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DynamicLightingEffect {
    Solid = 0,
    Breathing = 1,
    Rainbow = 2,
    Wave = 4,
}

/// `DynamicLightingHelper.IsEnabled`：Windows 版本号低于 22000 或以 SYSTEM 运行时为 false。
pub fn dynamic_lighting_enabled(build: u32, running_as_system: bool, value: Option<i32>) -> bool {
    build >= 22_000 && !running_as_system && value.unwrap_or(0) > 0
}

/// `ToDlColorDword`：注册表颜色为 AABBGGRR。
pub fn dynamic_lighting_color(a: u8, r: u8, g: u8, b: u8) -> u32 {
    u32::from(a) << 24 | u32::from(b) << 16 | u32::from(g) << 8 | u32::from(r)
}

/// `SetEffect` 依次写入的 DWORD（全局键和每个设备子键都写）。颜色为 (A, R, G, B)。
pub fn dynamic_lighting_effect_values(
    effect: DynamicLightingEffect,
    color: Option<(u8, u8, u8, u8)>,
    color2: Option<(u8, u8, u8, u8)>,
    brightness: Option<i32>,
    speed: Option<i32>,
) -> Vec<(&'static str, u32)> {
    let mut values = vec![
        ("ControlledByForegroundApp", 0),
        ("AmbientLightingEnabled", 1),
        ("EffectType", effect as u32),
        ("EffectMode", 0),
    ];
    if let Some(brightness) = brightness {
        values.push(("Brightness", brightness.clamp(0, 100) as u32));
    }
    if let Some(speed) = speed {
        values.push(("Speed", speed.clamp(0, 10) as u32));
    }
    let dword = |(a, r, g, b)| dynamic_lighting_color(a, r, g, b);
    values.extend(color.map(|c| ("Color", dword(c))));
    values.extend(color2.map(|c| ("Color2", dword(c))));
    values
}

/// `SetDynamicLightingOnAllDevices`：只改已经有 `AmbientLightingEnabled` 值的设备子键。
pub fn dynamic_lighting_status_devices<'a>(devices: &[(&'a str, bool)]) -> Vec<&'a str> {
    devices
        .iter()
        .filter(|(_, has_value)| *has_value)
        .map(|(name, _)| *name)
        .collect()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DynamicLightingInitStep {
    /// `SetRegStatus(status)`：写全局值后再写设备子键。
    SetStatus(u32),
    SleepMs(u32),
}

/// `DynamicLightingHelper.Init`：开关打开、版本号至少 22000 且当前未启用时，
/// 先启用 1 秒再关闭，让 Windows 释放设备。
pub fn dynamic_lighting_init(
    init_enabled: bool,
    build: u32,
    enabled: bool,
) -> Vec<DynamicLightingInitStep> {
    if !init_enabled || build < 22_000 || enabled {
        return Vec::new();
    }
    vec![
        DynamicLightingInitStep::SetStatus(1),
        DynamicLightingInitStep::SleepMs(1_000),
        DynamicLightingInitStep::SetStatus(0),
    ]
}

/// `TouchscreenHelper.GetStatus` 运行的 PowerShell 命令（先 `RunAsAdmin()`）。
pub const TOUCHSCREEN_STATUS_COMMAND: &str =
    "(Get-PnpDevice -FriendlyName '*touch*screen*').Status";

/// 输出包含 `OK` 即视为已启用；命令失败为 `None`。
pub fn touchscreen_status(output: Option<&str>) -> Option<bool> {
    output.map(|text| text.contains("OK"))
}

/// `TouchscreenHelper.ToggleTouchscreen` 的 PowerShell 命令。
pub fn touchscreen_toggle_command(enable: bool) -> String {
    format!(
        "{} -InstanceId (Get-PnpDevice -FriendlyName '*touch*screen*').InstanceId -Confirm:$false",
        if enable {
            "Enable-PnpDevice"
        } else {
            "Disable-PnpDevice"
        }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oled_is_read_from_the_registry_value() {
        assert!(!oled_from_registry(false, Some(1)));
        assert!(!oled_from_registry(true, None));
        assert!(!oled_from_registry(true, Some(0)));
        assert!(oled_from_registry(true, Some(2)));
    }

    #[test]
    fn gpu_error_filters_vendor_and_problem_flag_and_keeps_last() {
        assert!(is_discrete_gpu_instance("pci\\ven_10de&DEV_2520"));
        assert!(is_discrete_gpu_instance("PCI\\VEN_1002&DEV_1638"));
        assert!(!is_discrete_gpu_instance("PCI\\VEN_8086&DEV_9A49"));
        assert!(!is_discrete_gpu_instance("PCI"));
        assert_eq!(
            split_device_id_list("A\0\0B\0").collect::<Vec<_>>(),
            ["A", "B"]
        );
        let devices = [
            DisplayDevice {
                instance_id: "PCI\\VEN_10DE&DEV_1",
                status: Some((DN_HAS_PROBLEM, 43)),
                description: Some("NVIDIA GeForce RTX 3060\0\0"),
            },
            DisplayDevice {
                instance_id: "PCI\\VEN_1002&DEV_2",
                status: Some((0, 22)),
                description: None,
            },
            DisplayDevice {
                instance_id: "PCI\\VEN_8086&DEV_3",
                status: Some((DN_HAS_PROBLEM, 10)),
                description: None,
            },
        ];
        assert_eq!(
            gpu_error(&devices).as_deref(),
            Some("NVIDIA GeForce RTX 3060\nError 43: Device stopped because it reported problems")
        );
        let later = [
            devices[0],
            DisplayDevice {
                instance_id: "PCI\\VEN_1002&DEV_2",
                status: Some((DN_HAS_PROBLEM | 1, 39)),
                description: None,
            },
        ];
        assert_eq!(
            gpu_error(&later).as_deref(),
            Some("PCI\\VEN_1002&DEV_2\nError 39: Driver failed to load")
        );
        assert_eq!(gpu_problem_text(31), gpu_problem_text(39));
        assert_eq!(gpu_problem_text(99), "Unknown problem");
        assert_eq!(gpu_error(&[]), None);
    }

    #[test]
    fn dynamic_lighting_rules() {
        assert!(!dynamic_lighting_enabled(21_999, false, Some(1)));
        assert!(!dynamic_lighting_enabled(22_000, true, Some(1)));
        assert!(!dynamic_lighting_enabled(22_000, false, None));
        assert!(dynamic_lighting_enabled(26_300, false, Some(1)));
        assert_eq!(dynamic_lighting_color(0xFF, 0x11, 0x22, 0x33), 0xFF33_2211);
        assert_eq!(
            dynamic_lighting_effect_values(
                DynamicLightingEffect::Wave,
                Some((0xFF, 1, 2, 3)),
                None,
                Some(150),
                Some(-1)
            ),
            vec![
                ("ControlledByForegroundApp", 0),
                ("AmbientLightingEnabled", 1),
                ("EffectType", 4),
                ("EffectMode", 0),
                ("Brightness", 100),
                ("Speed", 0),
                ("Color", 0xFF03_0201),
            ]
        );
        assert_eq!(
            dynamic_lighting_effect_values(
                DynamicLightingEffect::Solid,
                None,
                Some((0, 9, 0, 0)),
                None,
                None
            )[4..],
            [("Color2", 9)]
        );
        assert_eq!(
            dynamic_lighting_status_devices(&[("a", true), ("b", false), ("c", true)]),
            ["a", "c"]
        );
        assert!(dynamic_lighting_init(false, 26_300, false).is_empty());
        assert!(dynamic_lighting_init(true, 19_045, false).is_empty());
        assert!(dynamic_lighting_init(true, 26_300, true).is_empty());
        assert_eq!(
            dynamic_lighting_init(true, 26_300, false),
            [
                DynamicLightingInitStep::SetStatus(1),
                DynamicLightingInitStep::SleepMs(1_000),
                DynamicLightingInitStep::SetStatus(0),
            ]
        );
    }

    #[test]
    fn touchscreen_status_and_command() {
        assert_eq!(touchscreen_status(Some("OK\r\nOK")), Some(true));
        assert_eq!(touchscreen_status(Some("Error")), Some(false));
        assert_eq!(touchscreen_status(None), None);
        assert!(touchscreen_toggle_command(false).starts_with("Disable-PnpDevice -InstanceId"));
        assert!(touchscreen_toggle_command(true).ends_with("-Confirm:$false"));
    }
}
