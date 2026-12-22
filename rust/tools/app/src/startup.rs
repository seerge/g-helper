//! `Startup.cs`：登录时启动的计划任务。以管理员身份运行时任务用最高权限。
//! 任务名与 G-Helper 不同，不读也不改它的任务。

use crate::setting_write::{SettingError, apply};
use std::os::windows::process::CommandExt;
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const TASK: &str = "ASUS Laptop Control";
/// `GHelperCharge` 的对应项：登录之前写入保存的设置。
const BOOT_TASK: &str = "ASUS Laptop Control Boot";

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
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Triggers><LogonTrigger><UserId>{user}</UserId></LogonTrigger></Triggers>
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
    );
    register(TASK, &xml)?;
    if !administrator {
        return Ok(());
    }
    let folder = escape(&variable("APPDATA")?);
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
    created?
        .then_some(())
        .ok_or_else(|| String::from("Windows refused to create the startup task"))
}

/// `StartupCheck`：程序换了位置时改正任务里的路径。
pub fn repair(administrator: bool) -> Result<(), String> {
    let program = std::env::current_exe().map_err(|error| error.to_string())?;
    let output = Command::new("schtasks.exe")
        .args(["/Query", "/XML", "/TN", TASK])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|error| format!("schtasks.exe: {error}"))?;
    let text = String::from_utf8_lossy(&output.stdout);
    let path = escape(&program.to_string_lossy());
    // 没有任务就是用户没有打开；路径含非 ASCII 字符时输出的编码不定，不判断。
    if !output.status.success() || !path.is_ascii() || text.contains(&path) {
        return Ok(());
    }
    create(administrator)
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
                    .ok_or_else(|| String::from("Windows refused to delete the startup task"))
            }
        },
        &mut || {},
    )
}
