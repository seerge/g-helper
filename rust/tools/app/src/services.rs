//! 停止和启动 Windows 服务、关闭正在使用独显的程序。
//!
//! 对应 `AsusService`、`NvidiaGpuControl.StopNVService`/`RestartNVService` 和
//! `KillGPUApps`。选项都由用户自己打开；服务操作需要管理员权限。

use crate::snapshot::wide;
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::Security::AppLocker::{
    SAFER_COMPUTE_TOKEN_FROM_LEVEL_FLAGS, SAFER_LEVEL_OPEN, SAFER_LEVELID_NORMALUSER,
    SAFER_SCOPEID_USER, SaferCloseLevel, SaferComputeTokenFromLevel, SaferCreateLevel,
};
use windows_sys::Win32::Security::{
    DuplicateTokenEx, GetTokenInformation, SECURITY_MANDATORY_LABEL_AUTHORITY, SID,
    SID_AND_ATTRIBUTES, SecurityImpersonation, SetTokenInformation, TOKEN_DUPLICATE,
    TOKEN_MANDATORY_LABEL, TokenElevation, TokenIntegrityLevel, TokenPrimary,
};
use windows_sys::Win32::System::ProcessStatus::K32EnumProcesses;
use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows_sys::Win32::System::Services::{
    CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceStatus, SC_MANAGER_CONNECT,
    SERVICE_QUERY_STATUS, SERVICE_STATUS, SERVICE_STOPPED,
};
use windows_sys::Win32::System::Threading::{
    CreateProcessAsUserW, CreateProcessWithTokenW, OpenProcess, OpenProcessToken,
    PROCESS_INFORMATION, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
    QueryFullProcessImageNameW, STARTF_USESHOWWINDOW, STARTUPINFOW, TerminateProcess,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetShellWindow, GetWindowThreadProcessId};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// 源码给 `DuplicateTokenEx` 的访问权限。
const SHELL_TOKEN_ACCESS: u32 = 0x018b;
const SE_GROUP_INTEGRITY: u32 = 0x20;
const MEDIUM_INTEGRITY: u32 = 0x2000;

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

/// `servicesAC`：Armoury Crate 自己的服务；打开 `stop_ac` 或是 ROG Ally 才一起处理。
const ARMOURY: [&str; 3] = [
    "ArmouryCrateSEService",
    "ArmouryCrateService",
    "LightingService",
];
pub static STOP_ARMOURY: AtomicBool = AtomicBool::new(false);

/// `IsArmouryRunning`。
pub fn armoury_running() -> bool {
    !named(&["ArmouryCrate.Service", "LightingService"]).is_empty()
}

/// 已安装的 ASUS 服务：名称和是否在运行。
fn asus_services() -> Vec<(&'static str, bool)> {
    unsafe {
        let manager = OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT);
        if manager.is_null() {
            return Vec::new();
        }
        let armoury = STOP_ARMOURY.load(Ordering::Relaxed);
        let found = ASUS
            .into_iter()
            .chain(ARMOURY.into_iter().filter(|_| armoury))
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

pub fn powershell(script: &str) -> Result<(), String> {
    powershell_output(script).map(drop)
}

pub fn powershell_output(script: &str) -> Result<String, String> {
    let root = std::env::var("SystemRoot").map_err(|error| error.to_string())?;
    let output = Command::new(format!(
        r"{root}\System32\WindowsPowerShell\v1.0\powershell.exe"
    ))
    .args(["-NoProfile", "-NonInteractive", "-Command", script])
    .creation_flags(CREATE_NO_WINDOW)
    .output()
    .map_err(|error| format!("powershell.exe: {error}"))?;
    if output.status.success() {
        Ok(crate::text::decode_console(&output.stdout))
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
            let start = if ARMOURY.contains(&name) {
                "Manual"
            } else {
                "Disabled"
            };
            powershell(&format!(
                "$ErrorActionPreference='Stop'; Stop-Service -Name '{name}' -Force; Set-Service -Name '{name}' -StartupType {start}"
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
pub fn named(names: &[&str]) -> Vec<(u32, String)> {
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

/// `RunAsRestrictedUser`：在看不见的 cmd 里以普通权限执行一条命令。
pub fn run_in_shell(command: &str, administrator: bool) -> bool {
    if command.trim().is_empty() {
        return true;
    }
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| String::from(r"C:\Windows"));
    let system = format!(r"{root}\System32");
    let shell = format!(r"{system}\cmd.exe");
    if administrator {
        return start_restricted(&format!("\"{shell}\" /C {command}"), Some(&system));
    }
    Command::new(shell)
        .raw_arg(format!("/C {command}"))
        .current_dir(system)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .is_ok()
}

/// `RestrictedProcessHelper.RunAsRestrictedUser`：用普通用户权限执行一条命令行。
pub fn run_restricted(command: &str) -> bool {
    start_restricted(command, None)
}

/// 令牌降到中等完整性级别（`S-1-16-8192`）。
unsafe fn lower_integrity(token: HANDLE) -> bool {
    let mut sid = SID {
        Revision: 1,
        SubAuthorityCount: 1,
        IdentifierAuthority: SECURITY_MANDATORY_LABEL_AUTHORITY,
        SubAuthority: [MEDIUM_INTEGRITY],
    };
    let label = TOKEN_MANDATORY_LABEL {
        Label: SID_AND_ATTRIBUTES {
            Sid: (&raw mut sid).cast(),
            Attributes: SE_GROUP_INTEGRITY,
        },
    };
    unsafe {
        SetTokenInformation(
            token,
            TokenIntegrityLevel,
            (&raw const label).cast(),
            size_of::<TOKEN_MANDATORY_LABEL>() as u32,
        ) != 0
    }
}

/// `GetShellUserToken`：资源管理器所用的令牌。它本身也是管理员权限时不能用。
fn shell_user_token() -> Option<HANDLE> {
    unsafe {
        let mut shell = 0;
        GetWindowThreadProcessId(GetShellWindow(), &mut shell);
        if shell == 0 {
            return None;
        }
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, shell);
        if process.is_null() {
            return None;
        }
        let mut source = null_mut();
        let opened = OpenProcessToken(process, TOKEN_DUPLICATE, &mut source);
        CloseHandle(process);
        if opened == 0 {
            return None;
        }
        let mut token = null_mut();
        let copied = DuplicateTokenEx(
            source,
            SHELL_TOKEN_ACCESS,
            null(),
            SecurityImpersonation,
            TokenPrimary,
            &mut token,
        );
        CloseHandle(source);
        if copied == 0 {
            return None;
        }
        let (mut elevated, mut size) = (0u32, 0);
        let known = GetTokenInformation(
            token,
            TokenElevation,
            (&raw mut elevated).cast(),
            size_of::<u32>() as u32,
            &mut size,
        );
        if known == 0 || elevated != 0 {
            CloseHandle(token);
            return None;
        }
        Some(token)
    }
}

/// 给出 `hidden_in` 时不显示窗口，并从该文件夹开始。
fn start_restricted(command: &str, hidden_in: Option<&str>) -> bool {
    let mut line = wide(command);
    let folder = hidden_in.map(wide);
    let folder = folder.as_ref().map_or(null(), |folder| folder.as_ptr());
    let startup = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        // 只有这个标志时显示方式为 0，即隐藏。
        dwFlags: if hidden_in.is_some() {
            STARTF_USESHOWWINDOW
        } else {
            0
        },
        ..STARTUPINFOW::default()
    };
    let mut process = PROCESS_INFORMATION::default();
    let finish = |process: PROCESS_INFORMATION| unsafe {
        CloseHandle(process.hProcess);
        CloseHandle(process.hThread);
    };
    if let Some(token) = shell_user_token() {
        let started = unsafe {
            let started = CreateProcessWithTokenW(
                token,
                0,
                null(),
                line.as_mut_ptr(),
                0,
                null(),
                folder,
                &startup,
                &mut process,
            );
            if started == 0 {
                let error = std::io::Error::last_os_error();
                crate::journal::write(&format!("CreateProcessWithTokenW: {error}"));
            }
            CloseHandle(token);
            started
        };
        if started != 0 {
            finish(process);
            return true;
        }
        // 可能已经被改过。
        line = wide(command);
    }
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
        if !lower_integrity(token) {
            CloseHandle(token);
            return false;
        }
        let started = CreateProcessAsUserW(
            token,
            null(),
            line.as_mut_ptr(),
            null(),
            null(),
            0,
            0,
            null(),
            folder,
            &startup,
            &mut process,
        );
        CloseHandle(token);
        if started != 0 {
            finish(process);
        }
        started != 0
    }
}

/// `StopNVService`、`RestartNVService`。
pub fn set_nvidia(run: bool) -> Result<(), String> {
    if run {
        return powershell(
            "$ErrorActionPreference='Stop'; Restart-Service -Name 'NVDisplay.ContainerLocalSystem','NvContainerLocalSystem' -Force",
        );
    }
    // 源码分两条命令停止；只装了其中一个时，另一个的错误不能挡住它。
    let stop = |name: &str| {
        powershell(&format!(
            "$ErrorActionPreference='Stop'; Stop-Service -Name '{name}' -Force"
        ))
    };
    let first = stop("NvContainerLocalSystem");
    stop("NVDisplay.ContainerLocalSystem").and(first)
}

/// `RestartNvContainer`。
pub fn restart_nvidia_container() -> Result<(), String> {
    powershell(
        "$ErrorActionPreference='Stop'; Restart-Service -Name 'NvContainerLocalSystem' -Force",
    )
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
