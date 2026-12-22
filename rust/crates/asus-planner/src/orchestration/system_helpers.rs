//! `AppConfig.LoadBios`、OLED 注册表、`Audio`、`DeviceHelper`、`DynamicLightingHelper`、
//! `TouchscreenHelper`、`AmbientLight.IsSupported`、`PowerNative.GetCPUBoost` 和
//! `Settings.WndProc` 中的常量与决策。系统调用（WMI、注册表、Core Audio、CfgMgr32、
//! PowerShell、Sensor API、窗口消息）由调用方完成，这里只处理输入输出。

use crate::power::Setting;

/// `AppConfig.LoadBios`：按 `.` 拆分 `SMBIOSBIOSVersion`，返回 (Bios, ModelShort)。
/// 只有一段时 Bios 为空、ModelShort 为原串。
pub fn split_bios_version(raw: &str) -> (&str, &str) {
    let mut parts = raw.split('.');
    let first = parts.next().unwrap_or("");
    match parts.next() {
        Some(second) => (second, first),
        None => ("", raw),
    }
}

pub const OLED_CARE_KEY: &str = r"SOFTWARE\ASUS\OLEDCare";
pub const OLED_PIXEL_REFRESH_VALUE: &str = "EnablePixelRefresh";

/// `AppConfig._oledFromRegistry`：HKLM 子键缺失为 false；值缺失按 0 处理；非 0 为 true。
pub fn oled_from_registry(key_exists: bool, pixel_refresh: Option<i32>) -> bool {
    key_exists && pixel_refresh.unwrap_or(0) != 0
}

/// Core Audio 的默认端点角色。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AudioRole {
    Console,
    Multimedia,
    Communications,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AudioFlow {
    Render,
    Capture,
}

/// `Audio.SubscribeMute` 和 `IsMuted` 读取的端点。
pub const SPEAKER_ENDPOINT: (AudioFlow, AudioRole) = (AudioFlow::Render, AudioRole::Multimedia);
/// `Audio.IsMicMuted` 读取的端点，也是 `ToggleMicMute` 决定新状态的依据。
pub const MIC_STATUS_ENDPOINT: (AudioFlow, AudioRole) =
    (AudioFlow::Capture, AudioRole::Communications);
/// `ToggleMicMute` 写入的三个采集端点，按源码顺序。
pub const MIC_TOGGLE_ENDPOINTS: [(AudioFlow, AudioRole); 3] = [
    (AudioFlow::Capture, AudioRole::Communications),
    (AudioFlow::Capture, AudioRole::Console),
    (AudioFlow::Capture, AudioRole::Multimedia),
];

/// `ToggleMicMute`：以通信端点当前状态取反，三个端点都写同一个值并返回它。
pub fn mic_toggle_target(communications_muted: bool) -> bool {
    !communications_muted
}

/// `IsMuted` / `IsMicMuted`：读取失败时视为未静音。
pub fn mute_or_unmuted(read: Option<bool>) -> bool {
    read.unwrap_or(false)
}

/// `SubscribeMute` 的回调去重：只有状态变化时才通知，返回新的记忆值和是否通知。
pub fn mute_notification(previous: bool, muted: bool) -> (bool, bool) {
    (muted, muted != previous)
}

pub const GUID_DEVCLASS_DISPLAY: &str = "{4D36E968-E325-11CE-BFC1-08002BE10318}";
pub const CM_GETIDLIST_FILTER_CLASS: u32 = 0x0000_0200;
pub const CM_GETIDLIST_FILTER_PRESENT: u32 = 0x0000_0100;
pub const DN_HAS_PROBLEM: u32 = 0x0000_0400;
pub const CM_DRP_DEVICEDESC: u32 = 0x0000_0001;
/// `GetGpuError` 的设备描述缓冲：256 个 UTF-16 字符，长度参数 512 字节。
pub const DEVICE_DESC_BYTES: u32 = 512;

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

pub const DYNAMIC_LIGHTING_KEY: &str = r"HKEY_CURRENT_USER\Software\Microsoft\Lighting";
pub const DYNAMIC_LIGHTING_DEVICES_KEY: &str = r"Software\Microsoft\Lighting\Devices";
pub const DYNAMIC_LIGHTING_VALUE: &str = "AmbientLightingEnabled";
pub const DYNAMIC_LIGHTING_SETTINGS_URI: &str = "ms-settings:personalization-lighting";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DynamicLightingEffect {
    Solid = 0,
    Breathing = 1,
    Rainbow = 2,
    Wave = 4,
    Wheel = 5,
    Gradient = 6,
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

/// `AmbientLight.IsSupported` 查询的传感器类型。
pub const AMBIENT_LIGHT_SENSOR_TYPE: &str = "97F115C8-599A-4153-8894-D2D12899918A";
/// 照度属性键：fmtid 与 pid。
pub const AMBIENT_LIGHT_LUX_KEY: (&str, u32) = ("E4C77CE2-DCB7-46E9-8439-4FEC548833A6", 2);

/// 传感器数量大于 0 才支持；COM 失败为 false。
pub fn ambient_light_supported(sensor_count: Option<u32>) -> bool {
    sensor_count.is_some_and(|count| count > 0)
}

/// `PowerNative.GetCPUBoost` 读取活动方案交流电下的这个设置，结果交给 `power::boost`。
pub const CPU_BOOST_SETTING: Setting = Setting::Boost;

pub const WM_POWERBROADCAST: u32 = 0x0218;
pub const PBT_APMSUSPEND: usize = 0x0004;
pub const PBT_APMRESUMEAUTOMATIC: usize = 0x0012;
pub const PBT_POWERSETTINGCHANGE: usize = 0x8013;
pub const GUID_CONSOLE_DISPLAY_STATE: &str = "6fe69556-704a-47a0-8f24-c28d936fda47";
pub const GUID_LIDSWITCH_STATE_CHANGE: &str = "ba3e0f4d-b817-4094-a2d1-d56379e6a0f3";
pub const GUID_ENERGY_SAVER_STATUS: &str = "550E8400-E29B-41D4-A716-446655440000";

/// `POWERBROADCAST_SETTING` 中识别出的设置。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PowerSettingKind {
    Lid,
    EnergySaver,
    /// 其余设置（实际只注册了 ConsoleDisplayState）都按显示器状态处理。
    Display,
}

pub fn power_setting_kind(guid: &str) -> PowerSettingKind {
    if guid.eq_ignore_ascii_case(GUID_LIDSWITCH_STATE_CHANGE) {
        PowerSettingKind::Lid
    } else if guid.eq_ignore_ascii_case(GUID_ENERGY_SAVER_STATUS) {
        PowerSettingKind::EnergySaver
    } else {
        PowerSettingKind::Display
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PowerEventStep {
    SetGpuSuspended(bool),
    SleepReset,
    AutoBattery,
    SetLidClosed(bool),
    /// `Aura.ApplyBrightness(0, "Lid")`。
    BacklightOff,
    /// `Aura.ApplyBrightness(GetBacklight(), "Lid")`。
    BacklightRestore,
    SetMatrixLidMode,
    InitFnLock,
    /// `buttonEnergySaver.Visible`。
    ShowEnergySaver(bool),
    SleepBrightness,
    XgmNotifyShutdown,
    OverlaySuspend,
    DelayMs(u32),
    /// `if (!Program.SetAutoModes(wakeup: true)) BatteryControl.AutoBattery()`。
    AutoModesOrBattery,
    /// `Task.Delay(2000)` 之后再 `InitFNLock`，不阻塞后续步骤。
    InitFnLockAfterMs(u32),
    RestoreKeyboardLighting,
    OverlayResume,
}

/// `Settings.WndProc` 的电源广播分派。返回步骤和是否把 `m.Result` 设为 1。
/// `setting` 只在 `PBT_POWERSETTINGCHANGE` 时使用：(GUID, Data)。
pub fn power_broadcast_steps(
    w_param: usize,
    setting: Option<(&str, u32)>,
) -> (Vec<PowerEventStep>, bool) {
    use PowerEventStep::*;
    match w_param {
        PBT_APMSUSPEND => (vec![SetGpuSuspended(true), SleepReset], true),
        PBT_APMRESUMEAUTOMATIC => (vec![SetGpuSuspended(false), AutoBattery], true),
        PBT_POWERSETTINGCHANGE => {
            let Some((guid, data)) = setting else {
                return (Vec::new(), true);
            };
            let steps = match (power_setting_kind(guid), data) {
                (PowerSettingKind::Lid, 0) => {
                    vec![
                        AutoBattery,
                        SetLidClosed(true),
                        BacklightOff,
                        SetMatrixLidMode,
                    ]
                }
                (PowerSettingKind::Lid, 1) => vec![
                    InitFnLock,
                    SetLidClosed(false),
                    BacklightRestore,
                    SetMatrixLidMode,
                ],
                (PowerSettingKind::Lid, _) => Vec::new(),
                (PowerSettingKind::EnergySaver, data) => vec![ShowEnergySaver(data != 0)],
                (PowerSettingKind::Display, 0) => {
                    vec![SleepBrightness, XgmNotifyShutdown, OverlaySuspend]
                }
                (PowerSettingKind::Display, 1) => vec![
                    SetGpuSuspended(false),
                    DelayMs(1_000),
                    AutoModesOrBattery,
                    InitFnLockAfterMs(2_000),
                    RestoreKeyboardLighting,
                    OverlayResume,
                ],
                (PowerSettingKind::Display, _) => Vec::new(),
            };
            (steps, true)
        }
        _ => (Vec::new(), false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bios_split_and_oled_registry() {
        assert_eq!(split_bios_version("GA401QM.410"), ("410", "GA401QM"));
        assert_eq!(split_bios_version("A.B.C"), ("B", "A"));
        assert_eq!(split_bios_version("GA401QM"), ("", "GA401QM"));
        assert_eq!(split_bios_version(""), ("", ""));
        assert!(!oled_from_registry(false, Some(1)));
        assert!(!oled_from_registry(true, None));
        assert!(!oled_from_registry(true, Some(0)));
        assert!(oled_from_registry(true, Some(2)));
    }

    #[test]
    fn audio_endpoints_toggle_and_notification() {
        assert_eq!(SPEAKER_ENDPOINT, (AudioFlow::Render, AudioRole::Multimedia));
        assert_eq!(MIC_STATUS_ENDPOINT, MIC_TOGGLE_ENDPOINTS[0]);
        assert_eq!(
            MIC_TOGGLE_ENDPOINTS.map(|(_, role)| role),
            [
                AudioRole::Communications,
                AudioRole::Console,
                AudioRole::Multimedia
            ]
        );
        assert!(mic_toggle_target(false));
        assert!(!mic_toggle_target(true));
        assert!(!mute_or_unmuted(None));
        assert!(mute_or_unmuted(Some(true)));
        assert_eq!(mute_notification(false, false), (false, false));
        assert_eq!(mute_notification(false, true), (true, true));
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
        assert_eq!(
            CM_GETIDLIST_FILTER_CLASS | CM_GETIDLIST_FILTER_PRESENT,
            0x300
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
                DynamicLightingEffect::Gradient,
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
    fn touchscreen_ambient_and_boost_constants() {
        assert_eq!(touchscreen_status(Some("OK\r\nOK")), Some(true));
        assert_eq!(touchscreen_status(Some("Error")), Some(false));
        assert_eq!(touchscreen_status(None), None);
        assert!(touchscreen_toggle_command(false).starts_with("Disable-PnpDevice -InstanceId"));
        assert!(touchscreen_toggle_command(true).ends_with("-Confirm:$false"));
        assert!(!ambient_light_supported(None));
        assert!(!ambient_light_supported(Some(0)));
        assert!(ambient_light_supported(Some(1)));
        assert_eq!(
            CPU_BOOST_SETTING.ids(),
            (
                "54533251-82be-4824-96c1-47b60b740d00",
                "be337238-0d82-4146-a960-4f3749d470c7"
            )
        );
        assert!(crate::power::boost(2, 2).is_empty());
    }

    #[test]
    fn power_broadcast_dispatch_matches_wndproc() {
        use PowerEventStep::*;
        assert_eq!(
            power_broadcast_steps(PBT_APMSUSPEND, None),
            (vec![SetGpuSuspended(true), SleepReset], true)
        );
        assert_eq!(
            power_broadcast_steps(PBT_APMRESUMEAUTOMATIC, None),
            (vec![SetGpuSuspended(false), AutoBattery], true)
        );
        let lid = GUID_LIDSWITCH_STATE_CHANGE.to_uppercase();
        assert_eq!(
            power_broadcast_steps(PBT_POWERSETTINGCHANGE, Some((&lid, 0))).0,
            [
                AutoBattery,
                SetLidClosed(true),
                BacklightOff,
                SetMatrixLidMode
            ]
        );
        assert_eq!(
            power_broadcast_steps(
                PBT_POWERSETTINGCHANGE,
                Some((GUID_LIDSWITCH_STATE_CHANGE, 1))
            )
            .0,
            [
                InitFnLock,
                SetLidClosed(false),
                BacklightRestore,
                SetMatrixLidMode
            ]
        );
        assert_eq!(
            power_broadcast_steps(PBT_POWERSETTINGCHANGE, Some((GUID_ENERGY_SAVER_STATUS, 0))).0,
            [ShowEnergySaver(false)]
        );
        assert_eq!(
            power_broadcast_steps(
                PBT_POWERSETTINGCHANGE,
                Some((GUID_CONSOLE_DISPLAY_STATE, 0))
            )
            .0,
            [SleepBrightness, XgmNotifyShutdown, OverlaySuspend]
        );
        assert_eq!(
            power_broadcast_steps(
                PBT_POWERSETTINGCHANGE,
                Some((GUID_CONSOLE_DISPLAY_STATE, 1))
            )
            .0,
            [
                SetGpuSuspended(false),
                DelayMs(1_000),
                AutoModesOrBattery,
                InitFnLockAfterMs(2_000),
                RestoreKeyboardLighting,
                OverlayResume,
            ]
        );
        assert_eq!(
            power_broadcast_steps(
                PBT_POWERSETTINGCHANGE,
                Some((GUID_CONSOLE_DISPLAY_STATE, 2))
            ),
            (Vec::new(), true)
        );
        assert_eq!(power_broadcast_steps(0x000A, None), (Vec::new(), false));
        assert_eq!(WM_POWERBROADCAST, 0x218);
    }
}
