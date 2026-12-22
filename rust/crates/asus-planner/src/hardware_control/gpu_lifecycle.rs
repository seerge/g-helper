//! `ReadSensorsOverlay` 的 AMD 功耗拆分门、`DisposeGpuControl`、`UnloadNvAPI`
//! 与 `KillGPUApps` 的进程选择规则。

use crate::gpu::GpuControllerKind;
use crate::telemetry::{OverlayReadFlags, OverlaySensorStep, overlay_sensor_plan};

/// 源码只在 `isAMDiGPU && GpuControl is null` 时做 APU/CPU 通道拆分。
pub const fn amd_power_split_applies(is_amd_igpu: bool, gpu_control_present: bool) -> bool {
    is_amd_igpu && !gpu_control_present
}

/// 在已移植的 `overlay_sensor_plan` 上补齐 dGPU 控制器门：
/// 存在 `GpuControl` 时去掉 APU/CPU 通道读取和 AMD 传感器功耗回退。
pub fn overlay_sensor_plan_with_gpu_control(
    acpi_available: bool,
    flags: OverlayReadFlags,
    gpu_control_present: bool,
) -> Vec<OverlaySensorStep> {
    let mut steps = overlay_sensor_plan(acpi_available, flags);
    if !amd_power_split_applies(flags.is_amd_igpu, gpu_control_present) {
        steps.retain(|step| {
            !matches!(
                step,
                OverlaySensorStep::ReadApuPowerChannel
                    | OverlaySensorStep::ReadCpuPowerChannel
                    | OverlaySensorStep::ReadAmdGpuSensorPowerFallback
            )
        });
    }
    steps
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GpuDisposeStep {
    DisposeController(GpuControllerKind),
    ClearController,
    /// `NvmlHelper.Shutdown()`。
    ShutdownNvml,
    /// `UnloadNvAPI()`。
    UnloadNvApi,
}

/// 复现 `DisposeGpuControl`：先记录是否为 Nvidia，释放并清空后再做 Nvidia 收尾。
pub fn dispose_gpu_control_plan(current: Option<GpuControllerKind>) -> Vec<GpuDisposeStep> {
    let mut steps = Vec::new();
    if let Some(kind) = current {
        steps.push(GpuDisposeStep::DisposeController(kind));
    }
    steps.push(GpuDisposeStep::ClearController);
    if current == Some(GpuControllerKind::Nvidia) {
        steps.extend([GpuDisposeStep::ShutdownNvml, GpuDisposeStep::UnloadNvApi]);
    }
    steps
}

/// `UnloadNvAPI` 最多调用 `GeneralApi.Unload` 的次数。
pub const NVAPI_UNLOAD_MAX_ATTEMPTS: u32 = 32;

/// 循环调用 `unload`，首次失败即停；返回成功次数。
pub fn unload_nvapi(mut unload: impl FnMut() -> bool) -> u32 {
    let mut count = 0;
    for _ in 0..NVAPI_UNLOAD_MAX_ATTEMPTS {
        if !unload() {
            break;
        }
        count += 1;
    }
    count
}

/// 成功次数大于 0 时写日志。
pub fn nvapi_unload_log(count: u32) -> Option<String> {
    (count > 0).then(|| format!("NvAPI Unload: {count}"))
}

/// 无论配置如何都会按名称结束的进程，顺序与源码一致。
pub const GPU_APP_KILL_NAMES: [&str; 3] =
    ["EADesktop", "epicgameslauncher", "ASUSSmartDisplayControl"];
pub const KILL_GPU_APPS_CONFIG_KEY: &str = "kill_gpu_apps";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KillGpuAppsStep {
    /// `ProcessHelper.KillByName`：单个进程失败只记日志。
    KillByName(&'static str),
    /// `GpuControl.KillGPUApps()`。
    ControllerKill(GpuControllerKind),
}

/// 复现 `HardwareControl.KillGPUApps`：先结束固定列表，再在配置开启且有控制器时
/// 调用控制器自己的实现。
pub fn kill_gpu_apps_plan(
    kill_gpu_apps: bool,
    controller: Option<GpuControllerKind>,
) -> Vec<KillGpuAppsStep> {
    let mut steps: Vec<_> = GPU_APP_KILL_NAMES
        .into_iter()
        .map(KillGpuAppsStep::KillByName)
        .collect();
    if kill_gpu_apps && let Some(kind) = controller {
        steps.push(KillGpuAppsStep::ControllerKill(kind));
    }
    steps
}

/// 选择逻辑所需的进程字段；`name` 与 .NET `Process.ProcessName` 一致（不含 `.exe`）。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProcessEntry<'a> {
    pub pid: u32,
    pub session_id: u32,
    pub name: &'a str,
}

/// `Process.GetProcessesByName` 在 Windows 上按名称不区分大小写匹配。
/// 这一点来自 .NET 运行库实现，不在固定的 G-Helper 源码树中。
pub fn processes_by_name<'a>(
    processes: &'a [ProcessEntry<'a>],
    name: &str,
) -> Vec<&'a ProcessEntry<'a>> {
    processes
        .iter()
        .filter(|process| process.name.eq_ignore_ascii_case(name))
        .collect()
}

/// `NvidiaGpuControl._systemProcessNames`（`OrdinalIgnoreCase`），顺序与源码一致。
pub const NVIDIA_SYSTEM_PROCESS_NAMES: [&str; 38] = [
    "dwm",
    "csrss",
    "winlogon",
    "services",
    "lsass",
    "smss",
    "wininit",
    "svchost",
    "fontdrvhost",
    "igfxem",
    "igfxhk",
    "igfxext",
    "nvcontainer",
    "nvdisplay.container",
    "nvsettings",
    "nvspcaps64",
    "nvsphelper64",
    "nvwmi64",
    "nvcplui",
    "atieclxx",
    "atiesrxx",
    "explorer",
    "taskhostw",
    "sihost",
    "runtimebroker",
    "shellexperiencehost",
    "searchhost",
    "startmenuexperiencehost",
    "textinputhost",
    "applicationframehost",
    "systemsettings",
    "dllhost",
    "conhost",
    "audiodg",
    "ctfloader",
    "spoolsv",
    "wlanext",
    "msdtc",
];

/// 复现 `NvidiaGpuControl.KillGPUApps` 的过滤：控制器无效时不处理；
/// 跳过自身 PID、Session 0 与系统进程名。`active` 为 `GetActiveApplications` 结果。
pub fn nvidia_kill_targets<'a>(
    controller_valid: bool,
    active: &'a [ProcessEntry<'a>],
    current_pid: u32,
) -> Vec<&'a ProcessEntry<'a>> {
    if !controller_valid {
        return Vec::new();
    }
    active
        .iter()
        .filter(|process| process.pid != current_pid)
        .filter(|process| process.session_id != 0)
        .filter(|process| {
            !NVIDIA_SYSTEM_PROCESS_NAMES
                .iter()
                .any(|name| name.eq_ignore_ascii_case(process.name))
        })
        .collect()
}

/// `AmdGpuControl.KillGPUApps` 不结束的进程名（比较前先转小写）。
pub const AMD_IMMUNE_PROCESS_NAMES: [&str; 7] = [
    "svchost", "system", "ntoskrnl", "csrss", "winlogon", "wininit", "smss",
];

/// `Path.GetFileNameWithoutExtension`：去掉目录（`\` 或 `/`）和最后一个扩展名。
fn file_stem(name: &str) -> &str {
    let file = name.rsplit(['\\', '/']).next().unwrap_or(name);
    match file.rfind('.') {
        Some(dot) => &file[..dot],
        None => file,
    }
}

/// `AmdGpuControl.KillGPUApps`：ADL `SwitchableGraphics_Applications_Get` 返回的
/// (strFileName, iGPUAffinity) 中，只结束亲和性为 1 的程序，按名称结束，跳过系统进程。
/// ADL 调用失败时调用方什么都不做。
pub fn amd_kill_targets<'a>(apps: &[(&'a str, u32)]) -> Vec<&'a str> {
    apps.iter()
        .filter(|(_, affinity)| *affinity == 1)
        .map(|(name, _)| file_stem(name))
        .filter(|name| !AMD_IMMUNE_PROCESS_NAMES.contains(&name.to_lowercase().as_str()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amd_kill_targets_keep_affinity_one_and_skip_immune_names() {
        assert_eq!(
            amd_kill_targets(&[
                ("C:\\Games\\game.exe", 1),
                ("browser.exe", 0),
                ("SvcHost.exe", 1),
                ("tool.v2.exe", 1),
                ("plain", 1),
            ]),
            ["game", "tool.v2", "plain"]
        );
        assert!(amd_kill_targets(&[]).is_empty());
    }

    fn flags(is_amd_igpu: bool) -> OverlayReadFlags {
        OverlayReadFlags {
            read_fans: false,
            read_usage: false,
            read_memory: false,
            read_clocks: false,
            read_power: true,
            read_battery: false,
            is_amd_igpu,
        }
    }

    #[test]
    fn overlay_amd_power_split_requires_missing_gpu_control() {
        use OverlaySensorStep::*;
        assert!(amd_power_split_applies(true, false));
        assert!(!amd_power_split_applies(true, true));
        assert!(!amd_power_split_applies(false, false));

        let split = [
            ReadApuPowerChannel,
            ReadCpuPowerChannel,
            ReadAmdGpuSensorPowerFallback,
        ];
        let without_dgpu = overlay_sensor_plan_with_gpu_control(true, flags(true), false);
        assert_eq!(without_dgpu, overlay_sensor_plan(true, flags(true)));
        assert!(split.iter().all(|step| without_dgpu.contains(step)));

        let with_dgpu = overlay_sensor_plan_with_gpu_control(true, flags(true), true);
        assert!(split.iter().all(|step| !with_dgpu.contains(step)));
        assert_eq!(
            &with_dgpu[3..],
            [
                ClearUsage,
                ClearMemory,
                ClearClocks,
                InitializeCpuPower,
                ReadCpuPower,
                ReadIntelMsrPower,
                ReadAmdApuPower,
                ReadGpuPower
            ]
        );
        assert!(overlay_sensor_plan_with_gpu_control(false, flags(true), false).is_empty());
    }

    #[test]
    fn dispose_gpu_control_shuts_down_nvidia_libraries_after_clear() {
        assert_eq!(
            dispose_gpu_control_plan(Some(GpuControllerKind::Nvidia)),
            [
                GpuDisposeStep::DisposeController(GpuControllerKind::Nvidia),
                GpuDisposeStep::ClearController,
                GpuDisposeStep::ShutdownNvml,
                GpuDisposeStep::UnloadNvApi
            ]
        );
        assert_eq!(
            dispose_gpu_control_plan(Some(GpuControllerKind::Amd)),
            [
                GpuDisposeStep::DisposeController(GpuControllerKind::Amd),
                GpuDisposeStep::ClearController
            ]
        );
        assert_eq!(
            dispose_gpu_control_plan(None),
            [GpuDisposeStep::ClearController]
        );
    }

    #[test]
    fn unload_nvapi_stops_at_first_failure_and_caps_at_32() {
        let mut calls = 0;
        assert_eq!(
            unload_nvapi(|| {
                calls += 1;
                true
            }),
            32
        );
        assert_eq!(calls, 32);

        let mut calls = 0;
        assert_eq!(
            unload_nvapi(|| {
                calls += 1;
                calls <= 3
            }),
            3
        );
        assert_eq!(calls, 4);
        assert_eq!(nvapi_unload_log(3).as_deref(), Some("NvAPI Unload: 3"));
        assert_eq!(nvapi_unload_log(0), None);
    }

    #[test]
    fn kill_gpu_apps_kills_fixed_list_then_gated_controller_kill() {
        use KillGpuAppsStep::*;
        let fixed = [
            KillByName("EADesktop"),
            KillByName("epicgameslauncher"),
            KillByName("ASUSSmartDisplayControl"),
        ];
        assert_eq!(
            kill_gpu_apps_plan(false, Some(GpuControllerKind::Nvidia)),
            fixed
        );
        assert_eq!(kill_gpu_apps_plan(true, None), fixed);
        let mut gated = fixed.to_vec();
        gated.push(ControllerKill(GpuControllerKind::Amd));
        assert_eq!(
            kill_gpu_apps_plan(true, Some(GpuControllerKind::Amd)),
            gated
        );
        assert_eq!(KILL_GPU_APPS_CONFIG_KEY, "kill_gpu_apps");

        let processes = [
            ProcessEntry {
                pid: 1,
                session_id: 1,
                name: "eadesktop",
            },
            ProcessEntry {
                pid: 2,
                session_id: 1,
                name: "EADesktopHelper",
            },
            ProcessEntry {
                pid: 3,
                session_id: 1,
                name: "EADesktop",
            },
        ];
        let pids: Vec<_> = processes_by_name(&processes, "EADesktop")
            .iter()
            .map(|process| process.pid)
            .collect();
        assert_eq!(pids, [1, 3]);
    }

    #[test]
    fn nvidia_kill_targets_skip_own_pid_session_zero_and_system_names() {
        assert_eq!(NVIDIA_SYSTEM_PROCESS_NAMES.len(), 38);
        let active = [
            ProcessEntry {
                pid: 10,
                session_id: 1,
                name: "Game",
            },
            ProcessEntry {
                pid: 11,
                session_id: 1,
                name: "GHelper",
            },
            ProcessEntry {
                pid: 12,
                session_id: 0,
                name: "Service",
            },
            ProcessEntry {
                pid: 13,
                session_id: 1,
                name: "DWM",
            },
            ProcessEntry {
                pid: 14,
                session_id: 1,
                name: "NVDisplay.Container",
            },
            ProcessEntry {
                pid: 15,
                session_id: 2,
                name: "blender",
            },
        ];
        let pids: Vec<_> = nvidia_kill_targets(true, &active, 11)
            .iter()
            .map(|process| process.pid)
            .collect();
        assert_eq!(pids, [10, 15]);
        assert!(nvidia_kill_targets(false, &active, 11).is_empty());
    }
}
