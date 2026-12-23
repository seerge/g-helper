//! `Startup.cs`：登录时启动的计划任务。以管理员身份运行时任务用最高权限。
//! 任务名与 G-Helper 不同，不读也不改它的任务。

use crate::setting_write::{SettingError, apply};
use crate::t;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::ptr::null_mut;
use windows_sys::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FIXEDFILEINFO, VerQueryValueW,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// 调试版用自己的任务名：它的版本往往较新，`repair` 会把使用者的任务改成指向它。
const TASK: &str = if cfg!(debug_assertions) {
    "ASUS Laptop Control Dev"
} else {
    "ASUS Laptop Control"
};
/// `GHelperCharge` 的对应项：登录之前写入保存的设置。
const BOOT_TASK: &str = if cfg!(debug_assertions) {
    "ASUS Laptop Control Dev Boot"
} else {
    "ASUS Laptop Control Boot"
};

fn schtasks(arguments: &[&str]) -> Result<bool, String> {
    Command::new("schtasks.exe")
        .args(arguments)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|output| output.status.success())
        .map_err(|error| format!("schtasks.exe: {error}"))
}

pub fn scheduled() -> Result<bool, String> {
    schtasks(&["/Query", "/TN", TASK])
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// 登录任务以高优先级启动，程序就绪后自己降回普通。管理员另外建开机任务；
/// 快速启动不算开机，所以同源码一样也监听内核启动事件 27。
fn create(administrator: bool) -> Result<(), String> {
    let program = std::env::current_exe().map_err(|error| error.to_string())?;
    let variable = |name| std::env::var(name).map_err(|_| format!("{name} is not set"));
    let user = escape(&format!(
        r"{}\{}",
        variable("USERDOMAIN")?,
        variable("USERNAME")?
    ));
    let level = if administrator {
        "HighestAvailable"
    } else {
        "LeastPrivilege"
    };
    // 命令行参数建不出“仅本用户登录、电池下也运行”的任务，所以用 XML。
    let xml = |reconnect: &str| {
        format!(
            r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Triggers><LogonTrigger><UserId>{user}</UserId><Delay>PT1S</Delay></LogonTrigger>{reconnect}</Triggers>
  <Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>{level}</RunLevel></Principal></Principals>
  <Settings>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>1</Priority>
  </Settings>
  <Actions Context="Author"><Exec><Command>{}</Command><Arguments>--hidden</Arguments></Exec></Actions>
</Task>"#,
            escape(&program.to_string_lossy())
        )
    };
    // 快速切换用户后回到这个帐户时也启动；不监听解锁，那每次都会触发。
    // Windows 不接受这个触发器时，至少保留登录触发器。
    let reconnect = format!(
        "<SessionStateChangeTrigger><StateChange>ConsoleConnect</StateChange><UserId>{user}</UserId><Delay>PT1S</Delay></SessionStateChangeTrigger>"
    );
    register(TASK, &xml(&reconnect)).or_else(|_| register(TASK, &xml("")))?;
    if administrator { create_boot() } else { Ok(()) }
}

/// `ScheduleCharge`。
fn create_boot() -> Result<(), String> {
    let program = std::env::current_exe().map_err(|error| error.to_string())?;
    let folder = escape(&std::env::var("APPDATA").map_err(|_| "APPDATA is not set")?);
    let boot = format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Triggers>
    <BootTrigger/>
    <EventTrigger><Subscription>&lt;QueryList&gt;&lt;Query Id='0' Path='System'&gt;&lt;Select Path='System'&gt;*[System[Provider[@Name='Microsoft-Windows-Kernel-Boot'] and EventID=27]]&lt;/Select&gt;&lt;/Query&gt;&lt;/QueryList&gt;</Subscription></EventTrigger>
  </Triggers>
  <Principals><Principal id="Author"><UserId>S-1-5-18</UserId><RunLevel>HighestAvailable</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT1M</ExecutionTimeLimit>
    <Priority>1</Priority>
  </Settings>
  <Actions Context="Author"><Exec><Command>{}</Command><Arguments>--boot "{folder}"</Arguments></Exec></Actions>
</Task>"#,
        escape(&program.to_string_lossy())
    );
    register(BOOT_TASK, &boot)
}

fn register(task: &str, xml: &str) -> Result<(), String> {
    let bytes: Vec<u8> = std::iter::once(0xfeff)
        .chain(xml.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    let file = std::env::temp_dir().join(format!("asus-laptop-control-{}.xml", std::process::id()));
    std::fs::write(&file, bytes).map_err(|error| error.to_string())?;
    let created = schtasks(&[
        "/Create",
        "/F",
        "/TN",
        task,
        "/XML",
        &file.to_string_lossy(),
    ]);
    let _ = std::fs::remove_file(&file);
    created?.then_some(()).ok_or_else(|| {
        t!(
            "Can't create a start up task. Try running Task Scheduler by hand and manually deleting {task} task if it exists there.",
            "無法建立開機工作。請自行開啟工作排程器，刪除其中的 {task} 工作。",
            "无法创建开机任务。请自行打开任务计划程序，删除其中的 {task} 任务。"
        )
    })
}

/// 文件版本；没有版本信息时为 None。
fn file_version(path: &Path) -> Option<u64> {
    let path: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    unsafe {
        let size = GetFileVersionInfoSizeW(path.as_ptr(), null_mut());
        let mut data = vec![0u8; size as usize];
        if size == 0 || GetFileVersionInfoW(path.as_ptr(), 0, size, data.as_mut_ptr().cast()) == 0 {
            return None;
        }
        let (mut info, mut length) = (null_mut(), 0);
        let root = [u16::from(b'\\'), 0];
        if VerQueryValueW(data.as_ptr().cast(), root.as_ptr(), &mut info, &mut length) == 0
            || (length as usize) < size_of::<VS_FIXEDFILEINFO>()
        {
            return None;
        }
        let info = info.cast::<VS_FIXEDFILEINFO>().read_unaligned();
        Some(u64::from(info.dwFileVersionMS) << 32 | u64::from(info.dwFileVersionLS))
    }
}

/// 任务里的程序路径。
fn command(xml: &str) -> Option<String> {
    let (_, rest) = xml.split_once("<Command>")?;
    let (command, _) = rest.split_once("</Command>")?;
    Some(
        command
            .trim()
            .trim_matches('"')
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&amp;", "&"),
    )
}

/// 与源码一样，主任务改不了时仍然补开机任务。
fn log_repair(result: Result<(), String>) {
    if let Err(error) = result {
        crate::journal::write(&format!("startup task: {error}"));
    }
}

/// `StartupCheck`：任务里的程序已经不在，或者比这个旧，才改成这个。
pub fn repair(administrator: bool) -> Result<(), String> {
    let program = std::env::current_exe().map_err(|error| error.to_string())?;
    let output = Command::new("schtasks.exe")
        .args(["/Query", "/XML", "/TN", TASK])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|error| format!("schtasks.exe: {error}"))?;
    let text = String::from_utf8_lossy(&output.stdout);
    // 没有任务就是用户没有打开。
    if !output.status.success() {
        return Ok(());
    }
    // 路径含非 ASCII 字符时输出的编码不定，不判断。
    if let Some(scheduled) = command(&text).filter(|path| path.is_ascii()) {
        let scheduled = Path::new(&scheduled);
        let older = || Some(file_version(scheduled)? < file_version(&program)?);
        if !scheduled.exists() || older() == Some(true) {
            log_repair(create(administrator));
        }
    }
    // 缺少开机任务时补上；它只有管理员能建。
    if administrator && !schtasks(&["/Query", "/TN", BOOT_TASK])? {
        create_boot()?;
    }
    Ok(())
}

/// `ReScheduleAdmin`：有任务时重建，这样才有最高权限和开机任务。
pub fn reschedule(administrator: bool) -> Result<(), String> {
    if administrator && scheduled()? {
        create(administrator)?;
    }
    Ok(())
}

pub fn set(enabled: bool, administrator: bool) -> Result<bool, SettingError> {
    apply(
        &enabled,
        &mut scheduled,
        &mut |enabled| {
            if *enabled {
                create(administrator)
            } else {
                if schtasks(&["/Query", "/TN", BOOT_TASK])? {
                    schtasks(&["/Delete", "/F", "/TN", BOOT_TASK])?;
                }
                schtasks(&["/Delete", "/F", "/TN", TASK])?
                    .then_some(())
                    .ok_or_else(|| {
                        t!(
                            "Can't remove task. Try running Task Scheduler by hand and manually deleting {TASK} task if it exists there.",
                            "無法移除工作。請自行開啟工作排程器，刪除其中的 {TASK} 工作。",
                            "无法移除任务。请自行打开任务计划程序，删除其中的 {TASK} 任务。"
                        )
                    })
            }
        },
        &mut || {},
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_scheduled_program() {
        let xml = r"<Exec><Command>C:\A &amp; B\app.exe</Command></Exec>";
        assert_eq!(command(xml).as_deref(), Some(r"C:\A & B\app.exe"));
        assert_eq!(command("ERROR"), None);
    }

    #[test]
    fn reads_file_versions() {
        let root = std::env::var("SystemRoot").unwrap();
        // 没有兼容清单的程序读到的系统文件版本是 6.2。
        assert!(file_version(&Path::new(&root).join("explorer.exe")) >= Some(6 << 48));
        assert_eq!(file_version(Path::new("missing.exe")), None);
    }
}
