//! 更新本程序，照源码的 `AutoUpdateControl`：打开主窗口时查询 GitHub 的最新发布，12 小时最多一次；
//! 有新版本时先问，选“否”之后不再为同一版本询问。
//! 源码下载 zip 再由 PowerShell 覆盖；这里只有一个文件，正在运行的程序可以改名，所以直接替换。

use crate::snapshot::wide;
use crate::updates::download;
use asus_planner::updates::{Release, newer_release};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::OnceLock;
use std::time::Duration;
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// 显示的版本号，与移植的 G-Helper 版本相同（0.295）；只改 Rust 版时才有第三位。
pub const VERSION: &str = match env!("CARGO_PKG_VERSION_PATCH").as_bytes() {
    b"0" => concat!(
        env!("CARGO_PKG_VERSION_MAJOR"),
        ".",
        env!("CARGO_PKG_VERSION_MINOR")
    ),
    _ => env!("CARGO_PKG_VERSION"),
};
pub const RELEASES: &str = "https://github.com/medking82/g-helper/releases";
pub const INTERVAL: Duration = Duration::from_secs(12 * 60 * 60);
/// 以管理员身份重新启动后直接更新，不再询问。与源码的参数相同。
pub const FORCED: &str = "autoupdate";
/// 更新完成后启动新版本时带的参数。
const UPDATED: &str = "--updated";

static RESTART: OnceLock<PathBuf> = OnceLock::new();

pub enum Outcome {
    /// 文件已经替换，本程序退出后启动新版本。
    Replaced,
    /// 已经以管理员身份启动另一份来更新。
    Elevated,
    /// 用户没有同意管理员权限。
    Declined,
}

pub fn check() -> Result<Option<Release>, String> {
    let body = download(
        "api.github.com",
        "/repos/medking82/g-helper/releases/latest",
    )?;
    let json = String::from_utf8(body).map_err(|error| error.to_string())?;
    newer_release(&json, env!("CARGO_PKG_VERSION"))
}

/// 由前一份程序启动，要等它退出。
pub fn follows_another(argument: Option<&str>) -> bool {
    matches!(argument, Some(FORCED | UPDATED))
}

pub fn install(release: &Release, administrator: bool) -> Result<Outcome, String> {
    let program = std::env::current_exe().map_err(|error| error.to_string())?;
    let new = program.with_extension("new");
    // 先确认能写入，再下载。
    if let Err(error) = std::fs::File::create(&new) {
        if error.kind() == ErrorKind::PermissionDenied && !administrator {
            return Ok(elevate(&program));
        }
        return Err(format!("{}: {error}", new.display()));
    }
    let result = download(&release.host, &release.path).and_then(|bytes| {
        if bytes.len() as u64 != release.size || !bytes.starts_with(b"MZ") {
            return Err(format!("incomplete download, {} bytes", bytes.len()));
        }
        std::fs::write(&new, bytes)
            .and_then(|()| replace(&program, &new))
            .map_err(|error| error.to_string())
    });
    if let Err(error) = result {
        let _ = std::fs::remove_file(&new);
        return Err(error);
    }
    let _ = RESTART.set(program);
    Ok(Outcome::Replaced)
}

/// 换上新文件；换不上时恢复原来的。
fn replace(program: &Path, new: &Path) -> std::io::Result<()> {
    let old = program.with_extension("old");
    std::fs::rename(program, &old)?;
    std::fs::rename(new, program).inspect_err(|_| {
        let _ = std::fs::rename(&old, program);
    })
}

fn elevate(program: &Path) -> Outcome {
    let (verb, file, argument) = (
        wide("runas"),
        wide(&program.to_string_lossy()),
        wide(FORCED),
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
        Outcome::Elevated
    } else {
        Outcome::Declined
    }
}

/// 退出前最后一步：启动换好的新版本。
pub fn restart() -> std::io::Result<()> {
    match RESTART.get() {
        Some(program) => std::process::Command::new(program)
            .arg(UPDATED)
            .spawn()
            .map(drop),
        None => Ok(()),
    }
}

/// 新版本已经运行，删除换下来的旧文件。
pub fn clean_up(argument: Option<&str>) {
    if argument == Some(UPDATED) {
        std::thread::spawn(|| {
            // 前一份程序可能还在退出。
            std::thread::sleep(Duration::from_secs(3));
            if let Ok(program) = std::env::current_exe() {
                let _ = std::fs::remove_file(program.with_extension("old"));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::replace;

    #[test]
    fn replaces_the_file_or_restores_it() {
        let folder = std::env::temp_dir().join(format!("self-update-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (program, new) = (folder.join("app.exe"), folder.join("app.new"));
        std::fs::write(&program, "1").unwrap();
        assert!(replace(&program, &new).is_err());
        assert_eq!(std::fs::read_to_string(&program).unwrap(), "1");
        std::fs::write(&new, "2").unwrap();
        replace(&program, &new).unwrap();
        assert_eq!(std::fs::read_to_string(&program).unwrap(), "2");
        assert_eq!(
            std::fs::read_to_string(folder.join("app.old")).unwrap(),
            "1"
        );
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
