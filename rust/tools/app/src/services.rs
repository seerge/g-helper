//! 停止和启动 Windows 服务、关闭正在使用独显的程序。
//!
//! 对应 `AsusService`、`NvidiaGpuControl.StopNVService`/`RestartNVService` 和
//! `KillGPUApps`。选项都由用户自己打开；服务操作需要管理员权限。

use crate::snapshot::wide;
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::Security::AppLocker::{
    SAFER_COMPUTE_TOKEN_FROM_LEVEL_FLAGS, SAFER_LEVEL_OPEN, SAFER_LEVELID_NORMALUSER,
    SAFER_SCOPEID_USER, SaferCloseLevel, SaferComputeTokenFromLevel, SaferCreateLevel,
};
use windows_sys::Win32::System::ProcessStatus::K32EnumProcesses;
use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows_sys::Win32::System::Services::{
    CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceStatus, SC_MANAGER_CONNECT,
    SERVICE_QUERY_STATUS, SERVICE_STATUS, SERVICE_STOPPED,
};
use windows_sys::Win32::System::Threading::{
    CreateProcessAsUserW, OpenProcess, PROCESS_INFORMATION, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, QueryFullProcessImageNameW, STARTUPINFOW,
    TerminateProcess,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// `AsusService.services`。
const ASUS: [&str; 14] = [
    "ArmouryCrateControlInterface",
    "ArmouryCrateProArtService",
    "AsHidService",
    "ASUSOptimization",
    "AsusAppService",
    "ASUSLinkNear",
    "ASUSLinkRemote",
    "ASUSSoftwareManager",
    "ASUSLiveUpdateAgent",
    "ASUSSwitch",
    "ASUSSystemAnalysis",
    "ASUSSystemDiagnosis",
    "ASUSXGMobileService",
    "AsusCertService",
];

/// `NvidiaGpuControl._systemProcessNames`。
const SYSTEM_PROCESSES: [&str; 41] = [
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
    // 源码没有列出；本应用不结束任务管理器和 G-Helper。
    "taskmgr",
    "ghelper",
    "system",
];

/// 已安装的 ASUS 服务：名称和是否在运行。
fn asus_services() -> Vec<(&'static str, bool)> {
    unsafe {
        let manager = OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT);
        if manager.is_null() {
            return Vec::new();
        }
        let found = ASUS
            .into_iter()
            .filter_map(|name| {
                let service = OpenServiceW(manager, wide(name).as_ptr(), SERVICE_QUERY_STATUS);
                if service.is_null() {
                    return None;
                }
                let mut status = SERVICE_STATUS::default();
                let read = QueryServiceStatus(service, &mut status) != 0;
                CloseServiceHandle(service);
                read.then_some((name, status.dwCurrentState != SERVICE_STOPPED))
            })
            .collect();
        CloseServiceHandle(manager);
        found
    }
}

/// 已安装和正在运行的 ASUS 服务数量。
pub fn asus_count() -> (usize, usize) {
    let services = asus_services();
    let running = services.iter().filter(|(_, running)| *running).count();
    (services.len(), running)
}

fn powershell(script: &str) -> Result<(), String> {
    let root = std::env::var("SystemRoot").map_err(|error| error.to_string())?;
    let output = Command::new(format!(
        r"{root}\System32\WindowsPowerShell\v1.0\powershell.exe"
    ))
    .args(["-NoProfile", "-NonInteractive", "-Command", script])
    .creation_flags(CREATE_NO_WINDOW)
    .output()
    .map_err(|error| format!("powershell.exe: {error}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(crate::text::decode_console(&output.stderr)
            .trim()
            .to_owned())
    }
}

/// `StopAsusServices`、`StartAsusServices`。服务名都来自上面的固定列表。
pub fn set_asus(run: bool) -> Result<(), String> {
    // 源码遇到一个失败的服务会继续处理其余的。
    for (name, running) in asus_services() {
        let result = if run {
            powershell(&format!(
                "$ErrorActionPreference='Stop'; Set-Service -Name '{name}' -StartupType Automatic -Status Running"
            ))
        } else if running {
            powershell(&format!(
                "$ErrorActionPreference='Stop'; Stop-Service -Name '{name}' -Force; Set-Service -Name '{name}' -StartupType Disabled"
            ))
        } else {
            Ok(())
        };
        if let Err(error) = result {
            crate::journal::write(&format!("{name}: {error}"));
        }
    }
    let (installed, running) = asus_count();
    if running == if run { installed } else { 0 } {
        Ok(())
    } else {
        Err(format!("{running} of {installed} services are running"))
    }
}

/// 同名的全部进程；名称不分大小写，不含扩展名。
fn named(names: &[&str]) -> Vec<(u32, String)> {
    let mut ids = vec![0u32; 4096];
    let mut size = 0;
    let bytes = std::mem::size_of_val(&ids[..]) as u32;
    if unsafe { K32EnumProcesses(ids.as_mut_ptr(), bytes, &mut size) } == 0 {
        return Vec::new();
    }
    ids.truncate(size as usize / size_of::<u32>());
    ids.into_iter()
        .filter_map(|pid| Some((pid, process_name(pid)?)))
        .filter(|(_, name)| {
            let stem = name
                .rsplit_once('.')
                .map_or(name.as_str(), |(stem, _)| stem);
            names.iter().any(|item| item.eq_ignore_ascii_case(stem))
        })
        .collect()
}

/// `ProcessHelper.KillByName`：结束同名的全部进程。
pub fn stop_named(names: &[&str]) {
    stop_programs(&named(names));
}

pub fn process_running(name: &str) -> bool {
    !named(&[name]).is_empty()
}

/// `RestrictedProcessHelper.RunAsRestrictedUser`：用普通用户权限执行一条命令行。
pub fn run_restricted(command: &str) -> bool {
    let mut line = crate::snapshot::wide(command);
    unsafe {
        let mut level = null_mut();
        if SaferCreateLevel(
            SAFER_SCOPEID_USER,
            SAFER_LEVELID_NORMALUSER,
            SAFER_LEVEL_OPEN,
            &mut level,
            null(),
        ) == 0
        {
            return false;
        }
        let mut token = null_mut();
        let created = SaferComputeTokenFromLevel(
            level,
            null_mut(),
            &mut token,
            SAFER_COMPUTE_TOKEN_FROM_LEVEL_FLAGS::default(),
            null_mut(),
        );
        SaferCloseLevel(level);
        if created == 0 {
            return false;
        }
        let startup = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            ..STARTUPINFOW::default()
        };
        let mut process = PROCESS_INFORMATION::default();
        let started = CreateProcessAsUserW(
            token,
            null(),
            line.as_mut_ptr(),
            null(),
            null(),
            0,
            0,
            null(),
            null(),
            &startup,
            &mut process,
        );
        CloseHandle(token);
        if started != 0 {
            CloseHandle(process.hProcess);
            CloseHandle(process.hThread);
        }
        started != 0
    }
}

/// `StopNVService`、`RestartNVService`。
pub fn set_nvidia(run: bool) -> Result<(), String> {
    powershell(if run {
        "$ErrorActionPreference='Stop'; Restart-Service -Name 'NVDisplay.ContainerLocalSystem','NvContainerLocalSystem' -Force"
    } else {
        "$ErrorActionPreference='Stop'; Stop-Service -Name 'NvContainerLocalSystem','NVDisplay.ContainerLocalSystem' -Force"
    })
}

fn is_system_process(name: &str) -> bool {
    SYSTEM_PROCESSES
        .iter()
        .any(|item| item.eq_ignore_ascii_case(name))
}

pub fn process_name(pid: u32) -> Option<String> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let mut buffer = [0u16; 1024];
        let mut length = buffer.len() as u32;
        let read = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            buffer.as_mut_ptr(),
            &mut length,
        ) != 0;
        CloseHandle(process);
        let path = String::from_utf16_lossy(&buffer[..length as usize]);
        let file = std::path::Path::new(&path).file_stem()?.to_str()?;
        read.then(|| file.to_owned())
    }
}

/// 使用独显、并且可以关闭的程序：进程号和名称。
pub fn gpu_programs() -> Vec<(u32, String)> {
    crate::nvidia_reader::graphics_processes()
        .into_iter()
        .filter(|pid| *pid != std::process::id())
        .filter(|pid| {
            let mut session = 0;
            unsafe { ProcessIdToSessionId(*pid, &mut session) != 0 && session != 0 }
        })
        .filter_map(|pid| Some((pid, process_name(pid)?)))
        .filter(|(_, name)| !is_system_process(name))
        .collect()
}

/// 关闭确认框里列出的程序。进程号可能已被别的程序占用，所以先核对名称。
pub fn stop_programs(programs: &[(u32, String)]) {
    for (pid, name) in programs {
        if process_name(*pid).as_ref() != Some(name) {
            continue;
        }
        unsafe {
            let process = OpenProcess(PROCESS_TERMINATE, 0, *pid);
            if !process.is_null() {
                TerminateProcess(process, 0);
                CloseHandle(process);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_processes_are_never_listed() {
        assert!(is_system_process("DWM"));
        assert!(is_system_process("explorer"));
        assert!(!is_system_process("blender"));
    }
}
