//! `ProcessHelper.RunAsAdmin`：以管理员身份重新启动本程序。
//!
//! 只在源码同样会这样做的用户操作之后调用。Windows 自己弹出 UAC 询问；用户不同意时
//! 继续运行，除了用户再次操作之外不会再问。

use crate::journal;
use crate::snapshot::wide;
use std::ptr::{null, null_mut};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};
use windows_sys::Win32::UI::Shell::{IsUserAnAdmin, ShellExecuteW};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// 与源码的参数同名：重新启动后打开哪一页、接着做什么。
pub const CPU: &str = "cpu";
pub const GPU: &str = "gpu";
pub const TUNING: &str = "uv";
pub const SERVICES: &str = "services";
pub const COLORS: &str = "colors";
/// 源码这时不带参数。新的一份要知道前一份正在退出，所以带上这个。
pub const PLAIN: &str = "--elevated";

/// 两次询问至少隔这么久。
const INTERVAL: Duration = Duration::from_millis(2000);
static LAST: Mutex<Option<Instant>> = Mutex::new(None);

/// 由前一份程序以管理员身份启动。
pub fn relaunched(argument: &str) -> bool {
    [CPU, GPU, TUNING, SERVICES, COLORS, PLAIN].contains(&argument)
}

/// 等用户回答 UAC；启动了新的一份时返回 true，本程序随后退出。
pub fn run_as_admin(argument: &str) -> bool {
    {
        let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
        if last.is_some_and(|time| time.elapsed() < INTERVAL) {
            return false;
        }
        *last = Some(Instant::now());
    }
    if unsafe { IsUserAnAdmin() } != 0 {
        return false;
    }
    match start(argument) {
        Ok(()) => {
            crate::app::quit_soon();
            true
        }
        Err(error) => {
            journal::write(&format!("run as administrator: {error}"));
            false
        }
    }
}

/// 同上，在后台等回答。
pub fn ask(argument: &'static str) {
    std::thread::spawn(move || run_as_admin(argument));
}

/// 动词 `runas` 启动本程序。
pub fn start(argument: &str) -> Result<(), String> {
    let program = std::env::current_exe().map_err(|error| error.to_string())?;
    let (verb, file, argument) = (
        wide("runas"),
        wide(&program.to_string_lossy()),
        wide(argument),
    );
    let result = unsafe {
        ShellExecuteW(
            null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            argument.as_ptr(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    if result as isize > 32 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error().to_string())
    }
}
