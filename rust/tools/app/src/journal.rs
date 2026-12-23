//! `Logger` 和 `ScanRange`：日志与只读的设备 ID 扫描，都写到设置文件所在的目录。
//! 只在有改动或出错时写入，空闲时不碰磁盘。
#![cfg_attr(not(windows), allow(dead_code))]

use asus_acpi::ScanHit;
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::PathBuf;
use std::time::SystemTime;

/// 与源码的 `Cleanup` 一样只留最后 2000 行。
const KEEP: usize = 2000;

/// 设置、日志等文件的位置。所有写入都经过这里：单元测试只写临时文件夹，调试版用自己的文件夹，
/// 所以开发时不会改到使用者的设置和日志。
pub fn path(name: &str) -> Option<PathBuf> {
    if cfg!(test) {
        let folder = format!("asus-laptop-control-test-{}", std::process::id());
        return Some(std::env::temp_dir().join(folder).join(name));
    }
    let folder = if cfg!(debug_assertions) {
        "asus-laptop-control-dev"
    } else {
        "asus-laptop-control"
    };
    let root = PathBuf::from(std::env::var_os("APPDATA")?);
    Some(root.join(folder).join(name))
}

/// 降压生效时留下的记录：CPU 和核显的级数，以及写入时间。写入前先记，死机后才查得到；归零后删除。
pub fn set_undervolt_record(cpu: i32, igpu: i32) -> std::io::Result<()> {
    let path = path("undervolt.txt").ok_or(std::io::ErrorKind::NotFound)?;
    if (cpu, igpu) == (0, 0) {
        return match std::fs::remove_file(path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        };
    }
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let mut file = std::fs::File::create(path)?;
    write!(file, "{cpu} {igpu}")?;
    file.sync_all()
}

pub fn undervolt_record() -> Option<([i32; 2], SystemTime)> {
    let path = path("undervolt.txt")?;
    let time = path.metadata().ok()?.modified().ok()?;
    // 内容可能因死机而没有写完整；时间仍然有用。
    Some((record_steps(&std::fs::read_to_string(path).ok()?), time))
}

/// 旧版只记 CPU 一个数。
fn record_steps(text: &str) -> [i32; 2] {
    let mut steps = text
        .split_whitespace()
        .map(|word| word.parse().unwrap_or(0));
    [steps.next().unwrap_or(0), steps.next().unwrap_or(0)]
}

fn append(name: &str, text: &str) -> std::io::Result<PathBuf> {
    let path = path(name).ok_or(std::io::ErrorKind::NotFound)?;
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)?;
    file.write_all(text.as_bytes())?;
    Ok(path)
}

/// 保留末尾的行；不需要裁剪时返回 `None`。
fn tail(text: &str, keep: usize) -> Option<String> {
    let extra = text.lines().count().checked_sub(keep).filter(|n| *n > 0)?;
    Some(
        text.lines()
            .skip(extra)
            .fold(String::new(), |out, line| out + line + "\r\n"),
    )
}

/// 启动时裁剪一次。
pub fn trim() {
    let Some(path) = path("log.txt") else { return };
    let text = std::fs::read(&path).unwrap_or_default();
    if let Some(kept) = tail(&String::from_utf8_lossy(&text), KEEP) {
        let _ = std::fs::write(path, kept);
    }
}

/// 日志本身写不了时没有别处可报，忽略。
#[cfg(windows)]
pub fn write(line: &str) {
    let now = crate::snapshot::date_and_time();
    let _ = append("log.txt", &format!("{now}: {line}\r\n"));
}

/// 与源码相同的行格式：`00120057: 003C (60)`，或 `…: BUF 01-02-…`。
fn scan_line(hit: &ScanHit) -> String {
    match hit {
        ScanHit::Scalar { device_id, value } => format!("{device_id:08X}: {value:04X} ({value})"),
        ScanHit::Buffer { device_id, bytes } => {
            let bytes: Vec<_> = bytes.iter().map(|byte| format!("{byte:02X}")).collect();
            format!("{device_id:08X}: BUF {}", bytes.join("-"))
        }
    }
}

/// 逐个读取源码列出的 5888 个 ID，只读，不写固件。固件拒绝的 ID 跳过，源码也不列出它们。
#[cfg(windows)]
pub fn scan() -> Result<PathBuf, String> {
    use asus_acpi::{DeviceId, ReadOnlyAcpi, classify_scan_buffer, scan_range_ids};
    let backend = asus_acpi::open_read_only().map_err(|error| error.to_string())?;
    let hits = scan_range_ids().filter_map(|id| {
        let bytes = backend.read_dsts_large(DeviceId::new(id), 8, 64).ok()?;
        classify_scan_buffer(id, &bytes).ok()?
    });
    let text = report(&crate::snapshot::date_and_time(), hits);
    append("scan.txt", &text).map_err(|error| error.to_string())
}

fn report(started: &str, hits: impl Iterator<Item = ScanHit>) -> String {
    let mut text = format!("Scan started {started}\r\n");
    for hit in hits {
        let _ = write!(text, "{}\r\n", scan_line(&hit));
    }
    text + "---------------------\r\n"
}

#[cfg(test)]
mod tests {
    use super::{path, record_steps, report, tail};
    use asus_acpi::ScanHit;

    #[test]
    fn tests_never_use_the_users_folder() {
        let used = path("settings.json").unwrap();
        assert!(used.starts_with(std::env::temp_dir()), "{used:?}");
        if let Some(root) = std::env::var_os("APPDATA") {
            assert!(!used.starts_with(root), "{used:?}");
        }
    }

    #[test]
    fn undervolt_records_of_older_versions_are_read() {
        assert_eq!(record_steps("-15"), [-15, 0]);
        assert_eq!(record_steps("-15 -10"), [-15, -10]);
        assert_eq!(record_steps(""), [0, 0]);
    }

    #[test]
    fn only_the_last_lines_are_kept() {
        assert_eq!(tail("a\r\nb\r\n", 2), None);
        assert_eq!(tail("a\r\nb\r\nc\r\n", 2).as_deref(), Some("b\r\nc\r\n"));
    }

    #[test]
    fn scan_report_matches_the_source_format() {
        let hits = [
            ScanHit::Scalar {
                device_id: 0x0012_0057,
                value: 60,
            },
            ScanHit::Buffer {
                device_id: 0x0011_0024,
                bytes: vec![1, 0xAB],
            },
        ];
        assert_eq!(
            report("now", hits.into_iter()),
            "Scan started now\r\n00120057: 003C (60)\r\n00110024: BUF 01-AB\r\n---------------------\r\n"
        );
    }
}
