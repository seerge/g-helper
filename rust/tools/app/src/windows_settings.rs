//! Windows 电源模式（overlay）、CPU 睿频和内屏刷新率的读取与写入。
//!
//! 对应 `app/Mode/PowerNative.cs` 的 GetPowerMode / SetPowerMode、
//! GetCPUBoost / SetCPUBoost，以及
//! `app/Display/ScreenNative.cs` 的 FindLaptopScreen、GetRefreshRate、
//! GetMaxRefreshRate、SetRefreshRate。不切换电源计划，也不改 HDR、overdrive。
#![allow(unsafe_op_in_unsafe_fn)]

use crate::control::Control;
use crate::setting_write::{SettingError, apply};
use asus_planner::display::max_refresh_rate;
use asus_planner::display::native::{
    AdvancedColor, ColorPath, ColorStatus, DisplayPath, Target, find_laptop_screen, get_hdr_status,
    is_external_display_connected,
};
use std::mem::size_of;
use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::Duration;
use windows_sys::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO, DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
    DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME, DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO,
    DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SOURCE_DEVICE_NAME,
    DISPLAYCONFIG_TARGET_DEVICE_NAME, DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes,
    QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
};
use windows_sys::Win32::Foundation::{LocalFree, POINT};
use windows_sys::Win32::Graphics::Gdi::{
    CDS_TEST, CDS_UPDATEREGISTRY, ChangeDisplaySettingsExW, DEVMODEW, DISP_CHANGE_SUCCESSFUL,
    ENUM_CURRENT_SETTINGS, EnumDisplaySettingsExW, GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY,
    MONITORINFOEXW, MonitorFromPoint,
};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::Power::{
    GetSystemPowerStatus, PowerGetActiveScheme, PowerReadACValueIndex, PowerReadDCValueIndex,
    PowerSetActiveScheme, PowerWriteACValueIndex, PowerWriteDCValueIndex, SYSTEM_POWER_STATUS,
};
use windows_sys::core::GUID;

type GetOverlayFn = unsafe extern "system" fn(*mut GUID) -> u32;
/// C 声明按值传 GUID，由 `extern "system"` 处理 x64 的传参方式。
type SetOverlayFn = unsafe extern "system" fn(GUID) -> u32;

/// Windows 电源模式：`PowerNative.overlays` 中的三个值。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PowerMode {
    Efficiency,
    Balanced,
    Performance,
    /// `PLAN_HIGH_PERFORMANCE`：换整个电源计划。
    HighPerformancePlan,
    Other,
}

const PLAN_BALANCED: u128 = 0x381b4222_f694_41f0_9685_ff5bb260df2e;
const PLAN_HIGH_PERFORMANCE: u128 = 0x8c5e7fda_e8bf_4a96_9a85_a6e23a8c635c;

impl PowerMode {
    fn guid(self) -> Option<u128> {
        let text = match self {
            Self::Efficiency => "961cc777-2547-4f9d-8174-7d86181b8a7a",
            Self::Balanced => "00000000-0000-0000-0000-000000000000",
            Self::Performance => "ded574b5-45a0-4f42-8737-46345c09c238",
            Self::HighPerformancePlan => return Some(PLAN_HIGH_PERFORMANCE),
            Self::Other => return None,
        };
        u128::from_str_radix(&text.replace('-', ""), 16).ok()
    }

    /// 界面列表和设置文件中的编号。
    const LIST: [Self; 4] = [
        Self::Balanced,
        Self::Performance,
        Self::Efficiency,
        Self::HighPerformancePlan,
    ];

    pub fn index(self) -> i32 {
        let found = Self::LIST.iter().position(|mode| *mode == self);
        found.map_or(-1, |index| index as i32)
    }

    pub fn from_index(index: i32) -> Self {
        let mode = usize::try_from(index)
            .ok()
            .and_then(|index| Self::LIST.get(index));
        mode.copied().unwrap_or(Self::Balanced)
    }

    pub fn parse(text: &str) -> Option<Self> {
        let value = u128::from_str_radix(&text.replace('-', ""), 16).ok()?;
        Self::LIST
            .into_iter()
            .find(|mode| mode.guid() == Some(value))
    }

    /// `GetDefaultPowerMode`。
    pub fn default_for(mode: i32) -> Self {
        match mode {
            1 => Self::Performance,
            2 => Self::Efficiency,
            3 => Self::HighPerformancePlan,
            _ => Self::Balanced,
        }
    }

    fn from_guid(guid: &GUID) -> Self {
        let value = guid_value(guid);
        [Self::Efficiency, Self::Balanced, Self::Performance]
            .into_iter()
            .find(|mode| mode.guid() == Some(value))
            .unwrap_or(Self::Other)
    }
}

fn guid_value(guid: &GUID) -> u128 {
    u128::from(guid.data1) << 96
        | u128::from(guid.data2) << 80
        | u128::from(guid.data3) << 64
        | u128::from(u64::from_be_bytes(guid.data4))
}

/// overlay 函数没有公开头文件，按名称从 powrprof.dll 取。
fn overlay_functions() -> Option<(GetOverlayFn, SetOverlayFn)> {
    let name: Vec<u16> = "powrprof.dll\0".encode_utf16().collect();
    unsafe {
        let module = LoadLibraryW(name.as_ptr());
        if module.is_null() {
            return None;
        }
        let get = GetProcAddress(module, c"PowerGetEffectiveOverlayScheme".as_ptr().cast())?;
        let set = GetProcAddress(module, c"PowerSetActiveOverlayScheme".as_ptr().cast())?;
        Some((
            std::mem::transmute::<unsafe extern "system" fn() -> isize, GetOverlayFn>(get),
            std::mem::transmute::<unsafe extern "system" fn() -> isize, SetOverlayFn>(set),
        ))
    }
}

pub fn read_power_mode() -> Result<PowerMode, String> {
    if guid_value(&active_scheme()?) == PLAN_HIGH_PERFORMANCE {
        return Ok(PowerMode::HighPerformancePlan);
    }
    let (get, _) = overlay_functions().ok_or("the power mode API is unavailable")?;
    let mut guid = GUID::from_u128(0);
    match unsafe { get(&mut guid) } {
        0 => Ok(PowerMode::from_guid(&guid)),
        status => Err(format!("PowerGetEffectiveOverlayScheme returned {status}")),
    }
}

fn write_power_mode(mode: PowerMode) -> Result<(), String> {
    let guid = mode.guid().ok_or("this power mode cannot be written")?;
    let (_, set) = overlay_functions().ok_or("the power mode API is unavailable")?;
    match unsafe { set(GUID::from_u128(guid)) } {
        0 => Ok(()),
        status => Err(format!("PowerSetActiveOverlayScheme returned {status}")),
    }
}

/// `GetBatterySaverStatus`：省电模式打开时源码不写。
fn battery_saver_on() -> bool {
    if let Some(on) = crate::care::energy_saver_state() {
        return on;
    }
    let mut status = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut status) != 0 && status.SystemStatusFlag == 1 }
}

fn pause() {
    std::thread::sleep(Duration::from_millis(200));
}

/// `scheme` 里的电源计划，写成 GUID。
pub fn plan_id(text: &str) -> Option<u128> {
    let digits: String = text
        .chars()
        .filter(|sign| !matches!(sign, '{' | '}' | '-' | ' '))
        .collect();
    (digits.len() == 32)
        .then(|| u128::from_str_radix(&digits, 16).ok())
        .flatten()
}

/// 电源模式和计划的写入依次进行。换模式时也写它们，所以拿到以后才读设置，见 `Control::write`。
pub fn power_turn() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    TURN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `SetPowerMode`：回到平衡计划（或用户指定的 `plan`）再换电源模式；省电模式打开时不换。
pub fn switch_power_mode(requested: PowerMode, plan: Option<u128>) -> Result<(), String> {
    let plan = if requested == PowerMode::HighPerformancePlan {
        PLAN_HIGH_PERFORMANCE
    } else {
        plan.unwrap_or(PLAN_BALANCED)
    };
    // `SetPowerPlan`：电源模式的 GUID 不是计划，跳过。
    let overlay = plan != PLAN_HIGH_PERFORMANCE
        && PowerMode::LIST.iter().any(|mode| mode.guid() == Some(plan));
    let active = active_scheme().map(|scheme| guid_value(&scheme));
    let switched = if overlay || active == Ok(plan) {
        Ok(())
    } else {
        let scheme = GUID::from_u128(plan);
        power_status("PowerSetActiveScheme", unsafe {
            PowerSetActiveScheme(null_mut(), &scheme)
        })
    };
    if requested == PowerMode::HighPerformancePlan {
        return switched;
    }
    // 换不了计划时源码只记日志，接着换电源模式。
    if let Err(error) = switched {
        crate::journal::write(&error);
    }
    if battery_saver_on() || read_power_mode() == Ok(requested) {
        return Ok(());
    }
    write_power_mode(requested)
}

/// `PowerNative.GUID_CPU`、`GUID_BOOST`。
const CPU_SUBGROUP: GUID = GUID::from_u128(0x54533251_82be_4824_96c1_47b60b740d00);
const CPU_BOOST: GUID = GUID::from_u128(0xbe337238_0d82_4146_a960_4f3749d470c7);

fn power_status(name: &str, status: u32) -> Result<(), String> {
    match status {
        0 => Ok(()),
        status => Err(format!("{name} returned {status}")),
    }
}

fn active_scheme() -> Result<GUID, String> {
    let mut scheme = null_mut();
    unsafe {
        power_status(
            "PowerGetActiveScheme",
            PowerGetActiveScheme(null_mut(), &mut scheme),
        )?;
        let value = *scheme;
        LocalFree(scheme.cast());
        Ok(value)
    }
}

/// 当前是不是 Windows 自带的平衡计划；源码只在它上面改 PCIe 省电。
pub fn balanced_plan() -> bool {
    active_scheme().is_ok_and(|scheme| guid_value(&scheme) == PLAN_BALANCED)
}

/// 电源计划中的数值设置。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PlanSetting {
    /// `SetCPUBoost`：交流电和电池写同一个值。
    Boost,
    /// `SetASPM`：只改交流电。
    PcieLinkState,
    /// `SetConnectivityInStandby`：两种电源都改。
    StandbyNetwork,
    /// `SetHibernateAfter`：只改电池，单位秒。
    HibernateAfter,
    /// `SetLidAction(acOnly: true)`：只改交流电。
    LidAction,
}

impl PlanSetting {
    fn guids(self) -> (GUID, GUID) {
        match self {
            Self::Boost => (CPU_SUBGROUP, CPU_BOOST),
            Self::PcieLinkState => (
                GUID::from_u128(0x501a4d13_42af_4429_9fd1_a8218c268e20),
                GUID::from_u128(0xee12f906_d277_404b_b6da_e5fa1a576df5),
            ),
            Self::StandbyNetwork => (
                GUID::from_u128(0xfea3413e_7e05_4911_9a71_700331f1c294),
                GUID::from_u128(0xf15576e8_98b7_4186_b944_eafa664402d9),
            ),
            Self::LidAction => (
                GUID::from_u128(0x4f971e89_eebd_4455_a8de_9e59040e7347),
                GUID::from_u128(0x5ca83367_6e45_459f_a27b_476b1d01c936),
            ),
            Self::HibernateAfter => (
                GUID::from_u128(0x238c9fa8_0aad_41ed_83f4_97be242c8f20),
                GUID::from_u128(0x9d7815a6_7ee4_497e_8888_515a05f02364),
            ),
        }
    }

    /// 只改源码会改的那一侧，另一侧保持原值。
    pub fn target(self, value: u32, previous: (u32, u32)) -> (u32, u32) {
        match self {
            // `SetCPUBoost` 只比较接电源的值，相同就不写。
            Self::Boost if previous.0 == value => previous,
            Self::Boost | Self::StandbyNetwork => (value, value),
            Self::PcieLinkState | Self::LidAction => (value, previous.1),
            Self::HibernateAfter => (previous.0, value),
        }
    }
}

fn read_plan(scheme: &GUID, setting: PlanSetting) -> Result<(u32, u32), String> {
    let (group, id) = setting.guids();
    let (mut ac, mut dc) = (0, 0);
    unsafe {
        power_status(
            "PowerReadACValueIndex",
            PowerReadACValueIndex(null_mut(), scheme, &group, &id, &mut ac),
        )?;
        power_status(
            "PowerReadDCValueIndex",
            PowerReadDCValueIndex(null_mut(), scheme, &group, &id, &mut dc),
        )?;
    }
    Ok((ac, dc))
}

/// 当前电源计划的值（交流电, 电池）。
pub fn read_plan_setting(setting: PlanSetting) -> Result<(u32, u32), String> {
    read_plan(&active_scheme()?, setting)
}

/// 写入后重新激活计划使其生效。原值按两种电源分别恢复。源码不检查状态码，这里检查。
pub fn set_plan_setting(
    setting: PlanSetting,
    requested: (u32, u32),
) -> Result<(u32, u32), SettingError> {
    let scheme = active_scheme().map_err(SettingError::Failed)?;
    let (group, id) = setting.guids();
    apply(
        &requested,
        &mut || read_plan(&scheme, setting),
        &mut |(ac, dc)| unsafe {
            power_status(
                "PowerWriteACValueIndex",
                PowerWriteACValueIndex(null_mut(), &scheme, &group, &id, *ac),
            )?;
            power_status(
                "PowerWriteDCValueIndex",
                PowerWriteDCValueIndex(null_mut(), &scheme, &group, &id, *dc),
            )?;
            power_status(
                "PowerSetActiveScheme",
                PowerSetActiveScheme(null_mut(), &scheme),
            )
        },
        &mut pause,
    )
}

/// 是否接着交流电；读不到时为 None。
pub fn on_ac_power() -> Option<bool> {
    let mut status = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut status) } == 0 {
        return None;
    }
    match status.ACLineStatus {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

/// 剩余电量百分比。
pub fn battery_percent() -> Option<u8> {
    let mut status = SYSTEM_POWER_STATUS::default();
    let read = unsafe { GetSystemPowerStatus(&mut status) } != 0;
    (read && status.BatteryLifePercent <= 100).then_some(status.BatteryLifePercent)
}

fn utf16_text(buffer: &[u16]) -> String {
    let end = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end])
}

/// 内屏的名称和最高刷新率要留到下次启动，记在设置里。
static SETTINGS: OnceLock<Weak<Control>> = OnceLock::new();
const INTERNAL_DISPLAY: &str = "internal_display";
const SCREEN_MAX: &str = "screen_max";

pub fn attach_settings(control: &Arc<Control>) {
    let _ = SETTINGS.set(Arc::downgrade(control));
}

fn settings() -> Option<Arc<Control>> {
    SETTINGS.get()?.upgrade()
}

/// 有的机型把内屏报告成别的接口，靠上次记下的名称认出它。
fn internal_name() -> Option<String> {
    settings()?.text(INTERNAL_DISPLAY)
}

/// `ScreenNative.IsExternalDisplayConnected`：有任何非内置的活动输出。
pub fn external_display() -> bool {
    let outputs = active_outputs();
    let targets: Vec<_> = outputs.iter().map(|(name, _)| target(name)).collect();
    is_external_display_connected(&targets, internal_name().as_deref())
}

/// `ScreenCCD.GetHDRStatus`：内屏是否开着 HDR 或自动色彩管理。查不到时都算没有。
pub fn color_status() -> ColorStatus {
    let paths = active_paths();
    let names: Vec<_> = paths.iter().map(output_name).collect();
    let paths: Vec<ColorPath> = paths
        .iter()
        .zip(&names)
        .map(|(path, name)| unsafe {
            let mut color = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO::default();
            color.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO;
            color.header.size = size_of::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>() as u32;
            color.header.adapterId = path.targetInfo.adapterId;
            color.header.id = path.targetInfo.id;
            ColorPath {
                target: target(name),
                color: (DisplayConfigGetDeviceInfo(&mut color.header) == 0).then_some(
                    AdvancedColor {
                        flags: color.Anonymous.value,
                        bits_per_channel: color.bitsPerColorChannel as i32,
                    },
                ),
            }
        })
        .collect();
    get_hdr_status(&paths, internal_name().as_deref()).unwrap_or_default()
}

/// 输出的接口类型和显示器名称；读不到时为 None。
type OutputName = Option<(i32, String)>;

/// 名称总是 `Some`，这样没有记过内屏名称（None）时不会和任何输出相等。
fn target(name: &OutputName) -> Option<Target<'_>> {
    name.as_ref().map(|(technology, name)| Target {
        technology: *technology,
        friendly_name: Some(name),
    })
}

fn output_name(path: &DISPLAYCONFIG_PATH_INFO) -> OutputName {
    let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
    target.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
    target.header.size = size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32;
    target.header.adapterId = path.targetInfo.adapterId;
    target.header.id = path.targetInfo.id;
    let read = unsafe { DisplayConfigGetDeviceInfo(&mut target.header) } == 0;
    read.then(|| {
        let name = utf16_text(&target.monitorFriendlyDeviceName);
        (target.outputTechnology, name)
    })
}

fn active_paths() -> Vec<DISPLAYCONFIG_PATH_INFO> {
    let (mut path_count, mut mode_count) = (0u32, 0u32);
    let mut paths;
    unsafe {
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count) != 0
        {
            return Vec::new();
        }
        paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
        if QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut path_count,
            paths.as_mut_ptr(),
            &mut mode_count,
            modes.as_mut_ptr(),
            null_mut(),
        ) != 0
        {
            return Vec::new();
        }
    }
    paths.truncate(path_count as usize);
    paths
}

/// 每个活动输出的名称和 GDI 设备名。
fn active_outputs() -> Vec<(OutputName, Option<String>)> {
    active_paths()
        .iter()
        .map(|path| unsafe {
            let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            source.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
            source.header.size = size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
            source.header.adapterId = path.sourceInfo.adapterId;
            source.header.id = path.sourceInfo.id;
            let name = (DisplayConfigGetDeviceInfo(&mut source.header) == 0)
                .then(|| utf16_text(&source.viewGdiDeviceName));
            (output_name(path), name)
        })
        .collect()
}

/// `Screen.PrimaryScreen.DeviceName`。
fn primary_screen() -> Option<String> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    let read = unsafe {
        let monitor = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        GetMonitorInfoW(monitor, (&raw mut info).cast())
    };
    (read != 0).then(|| utf16_text(&info.szDevice))
}

/// `ScreenNative.FindLaptopScreen`：内屏的 GDI 设备名；找到时记下它的显示器名称。
pub fn laptop_screen() -> Option<String> {
    let outputs = active_outputs();
    let paths: Vec<DisplayPath> = outputs
        .iter()
        .map(|(name, source)| DisplayPath {
            target: target(name),
            source_name: source.as_deref(),
        })
        .collect();
    let saved = internal_name();
    let primary = primary_screen();
    let found = find_laptop_screen(&paths, saved.as_deref(), primary.as_deref())?;
    if let Some(name) = found.save_internal_name
        && saved.as_deref() != Some(name)
        && let Some(control) = settings()
    {
        control.set_text(INTERNAL_DISPLAY, name);
    }
    found.device_name.map(str::to_owned)
}

fn display_mode(screen: &str, index: u32) -> Option<DEVMODEW> {
    let name: Vec<u16> = screen.encode_utf16().chain([0]).collect();
    let mut mode = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..DEVMODEW::default()
    };
    (unsafe { EnumDisplaySettingsExW(name.as_ptr(), index, &mut mode, 0) } != 0).then_some(mode)
}

/// 内屏当前刷新率和 `GetMaxRefreshRate`：所有分辨率中最高的刷新率。列不出来时用上次记下的。
pub fn read_refresh_rates() -> Option<(u32, u32)> {
    let screen = laptop_screen()?;
    let current = display_mode(&screen, ENUM_CURRENT_SETTINGS)?.dmDisplayFrequency;
    let rates: Vec<i32> = (0..)
        .map_while(|index| display_mode(&screen, index))
        .map(|mode| mode.dmDisplayFrequency as i32)
        .collect();
    let control = settings();
    let saved = control.as_ref().and_then(|found| found.option(SCREEN_MAX));
    let (max, seen) = max_refresh_rate(&rates, saved);
    if let (Some(control), Some(rate)) = (control, seen)
        && saved != Some(rate)
    {
        control.set_option(SCREEN_MAX, rate);
    }
    let max = u32::try_from(max).ok().filter(|rate| *rate > 0);
    Some((current, max.unwrap_or(current)))
}

pub fn set_refresh_rate(requested: u32) -> Result<u32, SettingError> {
    let failed = |text: &str| SettingError::Failed(text.to_owned());
    let screen = laptop_screen().ok_or_else(|| failed("the built-in screen is off"))?;
    let read_mode = || {
        display_mode(&screen, ENUM_CURRENT_SETTINGS)
            .ok_or_else(|| String::from("the current display mode is unreadable"))
    };

    let name: Vec<u16> = screen.encode_utf16().chain([0]).collect();
    apply(
        &requested,
        &mut || read_mode().map(|mode| mode.dmDisplayFrequency),
        &mut |rate| {
            let mut mode = read_mode()?;
            mode.dmDisplayFrequency = *rate;
            // 源码直接写注册表；这里先用 CDS_TEST 让驱动检查一次。
            for flags in [CDS_TEST, CDS_UPDATEREGISTRY] {
                let status = unsafe {
                    ChangeDisplaySettingsExW(name.as_ptr(), &mode, null_mut(), flags, null())
                };
                if status != DISP_CHANGE_SUCCESSFUL {
                    return Err(format!("ChangeDisplaySettingsExW returned {status}"));
                }
            }
            Ok(())
        },
        &mut pause,
    )
}

#[cfg(test)]
mod plan_tests {
    use super::*;

    #[test]
    fn plans_are_written_as_guids() {
        let id = plan_id("381b4222-f694-41f0-9685-ff5bb260df2e");
        assert_eq!(id, Some(PLAN_BALANCED));
        assert_eq!(plan_id("{381b4222-f694-41f0-9685-ff5bb260df2e}"), id);
        assert_eq!(plan_id("balanced"), None);
    }
}
