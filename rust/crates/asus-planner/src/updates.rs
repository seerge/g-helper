//! BIOS 与驱动更新的比对，移植自 `UpdatesController.cs`。网络和系统查询由调用方提供。

use serde_json::Value;
use std::collections::{HashMap, HashSet};

const SKIP: [&str; 8] = [
    "Armoury Crate & Aura Creator Installer",
    "MyASUS",
    "ASUS Smart Display Control",
    "Aura Wallpaper",
    "Virtual Pet",
    "Virtual Pet- Ultimate Edition",
    "Armoury Crate Control Interface",
    "Virtual Assistant",
];

/// 同一类里通常只装了其中一种的硬件。
const ADAPTERS: [&[&str]; 4] = [
    &["Bluetooth"],
    &["WLAN", "Wireless LAN", "Wi-Fi", "WiFi"],
    &["Realtek LAN"],
    &["Card Reader", "CardReader"],
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UpdateStatus {
    New,
    UpToDate,
    #[default]
    NotFound,
    Hidden,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Update {
    pub category: String,
    pub title: String,
    pub version: String,
    pub url: String,
    pub date: String,
    pub hardware: Vec<String>,
    pub status: UpdateStatus,
    /// 本机版本；没有可比较的版本时为空。
    pub installed: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LocalDriver {
    pub match_id: String,
    pub version: String,
    pub extension: bool,
    pub entry: String,
}

/// `System.Version`：二至四段数字，缺少的段小于 0。
pub fn parse_version(text: &str) -> Option<[i32; 4]> {
    let mut version = [-1; 4];
    let parts: Vec<&str> = text.trim().split('.').collect();
    if !(2..=4).contains(&parts.len()) {
        return None;
    }
    for (slot, part) in version.iter_mut().zip(parts) {
        *slot = part.trim().parse().ok().filter(|value| *value >= 0)?;
    }
    Some(version)
}

fn major(text: &str) -> i32 {
    parse_version(text).map_or(-1, |version| version[0])
}

fn has(text: &str, part: &str) -> bool {
    text.to_lowercase().contains(&part.to_lowercase())
}

/// 源码的两个查询地址，`kind` 为 `GetPDBIOS` 或 `GetPDDrivers`。
pub fn updates_path(kind: &str, model: &str, rog: bool) -> String {
    let model: String = model
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .collect();
    let system = if kind == "GetPDDrivers" {
        "&osid=52"
    } else {
        ""
    };
    let rog = if rog { "&systemCode=rog" } else { "" };
    format!("/support/webapi/product/{kind}?website=global&model={model}&cpu={model}{system}{rog}")
}

/// `SMBIOSBIOSVersion` 形如 `GA401QM.416`，返回 (BIOS, 型号)。
pub fn bios_and_model(raw: &str) -> (&str, &str) {
    let mut parts = raw.split('.');
    let model = parts.next().unwrap_or_default();
    (parts.next().unwrap_or_default(), model)
}

/// 解析 ASUS 的回应。`Ok(None)` 表示接口返回空列表，源码会加随机参数重试一次。
pub fn parse_updates(json: &str) -> Result<Option<Vec<Update>>, String> {
    let data: Value = serde_json::from_str(json).map_err(|error| error.to_string())?;
    let groups = data["Result"]["Obj"].as_array();
    let Some(groups) = groups.filter(|groups| !groups.is_empty()) else {
        return Ok(None);
    };
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let mut updates = Vec::new();
    for group in groups {
        let category = text(&group["Name"]);
        let mut previous = String::new();
        for file in group["Files"].as_array().into_iter().flatten() {
            let mut title = text(&file["Title"]);
            let version = text(&file["Version"]).replace('V', "");
            if title.contains("Realtek LAN") {
                title = format!("{title} {}", major(&version));
            }
            if previous != title
                && !SKIP.contains(&title.as_str())
                && !title.contains("Armoury Crate")
            {
                let hardware = file["HardwareInfoList"].as_array();
                updates.push(Update {
                    category: category.clone(),
                    title: title.clone(),
                    version,
                    url: text(&file["DownloadUrl"]["Global"]),
                    date: text(&file["ReleaseDate"]),
                    hardware: hardware
                        .into_iter()
                        .flatten()
                        .map(|item| clean_device_id(&text(&item["hardwareid"])).to_owned())
                        .collect(),
                    ..Update::default()
                });
            }
            previous = title;
        }
    }
    Ok(Some(updates))
}

fn clean_device_id(id: &str) -> &str {
    id.split("&REV_").next().unwrap_or(id)
}

fn compare(update: &mut Update, installed: &str, newer: bool) {
    update.status = if newer {
        UpdateStatus::New
    } else {
        UpdateStatus::UpToDate
    };
    installed.clone_into(&mut update.installed);
}

/// BIOS 列表：标题含 MCU 或 Firmware 的条目另有本机版本来源。
pub fn resolve_bios(
    updates: &mut [Update],
    bios: &str,
    mcu: impl Fn() -> Option<String>,
    firmware: impl Fn(&str) -> Option<String>,
) {
    for update in updates {
        let installed = if update.title.contains("MCU") {
            mcu()
        } else if update.title.contains("Firmware") {
            firmware(&update.title)
        } else {
            Some(bios.to_owned())
        };
        let Some(installed) = installed else { continue };
        let numbers = (
            update.version.trim().parse::<i32>(),
            installed.trim().parse::<i32>(),
        );
        if let (Ok(offered), Ok(local)) = numbers {
            compare(update, &installed, offered > local);
        }
    }
}

/// 驱动列表。`staged` 按硬件编号查询驱动存储，`packages` 列出已装的商店应用；
/// 两者较慢，只在需要时调用。
pub fn resolve_drivers(
    updates: &mut [Update],
    inventory: &[LocalDriver],
    staged: impl FnOnce(&HashSet<String>) -> HashMap<String, String>,
    packages: impl FnOnce() -> Vec<String>,
) {
    let installed: Vec<Option<String>> = updates
        .iter()
        .map(|update| installed_version(inventory, update))
        .collect();
    let mut wanted: HashSet<String> = HashSet::new();
    for (update, installed) in updates.iter().zip(&installed) {
        if !same_major(installed.as_deref(), &update.version) {
            wanted.extend(update.hardware.iter().map(|id| id.to_lowercase()));
        }
    }
    hide_absent_adapters(updates, inventory, &installed, &mut wanted);
    let staged = if wanted.is_empty() {
        HashMap::new()
    } else {
        staged(&wanted)
    };
    let mut packages = Some(packages);
    let mut listed: Vec<String> = Vec::new();
    for (update, installed) in updates.iter_mut().zip(installed) {
        if update.status == UpdateStatus::Hidden {
            continue;
        }
        let mut version = installed;
        if !same_major(version.as_deref(), &update.version) {
            let found = update
                .hardware
                .iter()
                .filter_map(|id| staged.get(&id.to_lowercase()))
                .filter(|found| major(found) == major(&update.version));
            if let Some(found) = newest(found.map(String::as_str)) {
                version = Some(found.to_owned());
            }
        }
        let offered = parse_version(&update.version);
        let local = version.as_deref().and_then(parse_version);
        if let (Some(version), Some(offered), Some(local)) = (&version, offered, local) {
            compare(update, version, offered > local);
        } else if has(&update.version, "store") {
            if let Some(packages) = packages.take() {
                listed = packages();
            }
            // 商店应用没有版本，只能判断有没有安装。
            let key = update.title.split(' ').next().unwrap_or_default();
            if key.len() >= 3 && listed.iter().any(|name| has(name, key)) {
                update.status = UpdateStatus::UpToDate;
            }
        }
    }
}

fn same_major(installed: Option<&str>, offered: &str) -> bool {
    installed.is_some_and(|installed| major(installed) == major(offered))
}

fn hide_absent_adapters(
    updates: &mut [Update],
    inventory: &[LocalDriver],
    installed: &[Option<String>],
    wanted: &mut HashSet<String>,
) {
    for keys in ADAPTERS {
        let matches = |text: &str| keys.iter().any(|key| has(text, key));
        let members: Vec<usize> = (0..updates.len())
            .filter(|&n| !updates[n].hardware.is_empty() && matches(&updates[n].title))
            .collect();
        let present = inventory
            .iter()
            .any(|driver| !driver.extension && matches(&driver.entry));
        if !present && members.iter().all(|&n| installed[n].is_none()) {
            continue;
        }
        let same =
            |n: usize, updates: &[Update]| same_major(installed[n].as_deref(), &updates[n].version);
        let any_same = members.iter().any(|&n| same(n, updates));
        for n in members {
            if installed[n].is_none() || (any_same && !same(n, updates)) {
                updates[n].status = UpdateStatus::Hidden;
                for id in &updates[n].hardware {
                    wanted.remove(&id.to_lowercase());
                }
            }
        }
    }
}

fn installed_version(inventory: &[LocalDriver], update: &Update) -> Option<String> {
    let offered = major(&update.version);
    let pool: Vec<&LocalDriver> = if update.hardware.is_empty() {
        // Dolby、DisplayHDR 等条目没有硬件编号，按标题首词找扩展。
        let key = update.title.split(' ').next().unwrap_or_default();
        if key.len() < 3 {
            return None;
        }
        inventory
            .iter()
            .filter(|driver| {
                driver.extension && major(&driver.version) == offered && has(&driver.entry, key)
            })
            .collect()
    } else {
        let matched: Vec<&LocalDriver> = inventory
            .iter()
            .filter(|driver| update.hardware.iter().any(|id| has(&driver.match_id, id)))
            .collect();
        let pick = |keep: &dyn Fn(&LocalDriver) -> bool| -> Vec<&LocalDriver> {
            matched
                .iter()
                .copied()
                .filter(|driver| keep(driver))
                .collect()
        };
        let mut pool = pick(&|driver| major(&driver.version) == offered);
        if pool.is_empty() {
            pool = pick(&|driver| !driver.extension || major(&driver.version) > offered);
        }
        if pool.is_empty() { matched } else { pool }
    };
    newest(pool.iter().map(|driver| driver.version.as_str())).map(str::to_owned)
}

/// 版本最高的一个；相同时取先出现的，与源码一致。
pub fn newest<'a>(versions: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let mut best: Option<([i32; 4], &str)> = None;
    for text in versions {
        if let Some(version) = parse_version(text)
            && best.is_none_or(|(current, _)| version > current)
        {
            best = Some((version, text));
        }
    }
    best.map(|(_, text)| text)
}

/// 扩展配置编号：`<inf>:<matchId>,<section>,<date>,<version>`。
pub fn extension_driver(entry: &str) -> Option<LocalDriver> {
    let parts: Vec<&str> = entry.split_once(':')?.1.split(',').collect();
    let version = *parts.last()?;
    (parts.len() >= 2 && parse_version(version).is_some()).then(|| LocalDriver {
        match_id: parts[0].to_owned(),
        version: version.to_owned(),
        extension: true,
        entry: entry.to_owned(),
    })
}

/// INF 里 `DriverVer = <日期>, <版本>` 的版本。
pub fn inf_version(text: &str) -> Option<&str> {
    text.match_indices("DriverVer").find_map(|(at, name)| {
        let rest = text[at + name.len()..].trim_start().strip_prefix('=')?;
        let line = rest.split(['\r', '\n']).next()?;
        let value = line.split_once(',')?.1.trim_start();
        let end = value
            .find(|c: char| !c.is_ascii_digit() && c != '.')
            .unwrap_or(value.len());
        parse_version(&value[..end]).map(|_| &value[..end])
    })
}

/// SMBIOS 类型 1 的序列号。`table` 是 `RSMB` 固件表，前 8 字节是表头。
pub fn smbios_serial(table: &[u8]) -> Option<String> {
    let mut rest = table.get(8..)?;
    while rest.len() >= 4 {
        let (kind, length) = (rest[0], usize::from(rest[1]));
        let strings = rest.get(length..).filter(|_| length >= 4)?;
        let end = strings.windows(2).position(|pair| pair == [0, 0])?;
        if kind == 1 {
            let index = usize::from(*rest[..length].get(7)?);
            let serial = strings[..end].split(|byte| *byte == 0);
            let serial = serial.into_iter().nth(index.checked_sub(1)?)?;
            return Some(String::from_utf8_lossy(serial).trim().to_owned());
        }
        rest = &strings[end + 2..];
    }
    None
}

/// 本程序在 GitHub 上的新版本。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    /// 可执行文件的 HTTPS 地址，分成主机和路径。
    pub host: String,
    pub path: String,
    pub size: u64,
}

/// `CheckForUpdatesAsync`：最新发布比当前版本新时返回它。标签是 `rust-v` 加版本号。
pub fn newer_release(json: &str, current: &str) -> Result<Option<Release>, String> {
    let latest: serde_json::Value =
        serde_json::from_str(json).map_err(|error| error.to_string())?;
    let tag = latest["tag_name"].as_str().unwrap_or_default();
    let version = tag
        .strip_prefix("rust-v")
        .filter(|version| parse_version(version).is_some())
        .ok_or_else(|| format!("unexpected tag {tag:?}"))?;
    if parse_version(version) <= parse_version(current) {
        return Ok(None);
    }
    let assets = latest["assets"].as_array().map_or(&[][..], Vec::as_slice);
    let (address, size) = assets
        .iter()
        .find_map(|asset| {
            let address = asset["browser_download_url"].as_str()?;
            let program = address.ends_with(".exe");
            program.then_some((address, asset["size"].as_u64()?))
        })
        .ok_or_else(|| format!("{version} has no executable"))?;
    let (host, path) = address
        .strip_prefix("https://")
        .and_then(|address| address.split_once('/'))
        .ok_or_else(|| format!("unexpected address {address}"))?;
    Ok(Some(Release {
        version: version.into(),
        host: host.into(),
        path: format!("/{path}"),
        size,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn update(title: &str, version: &str, hardware: &[&str]) -> Update {
        Update {
            title: title.into(),
            version: version.into(),
            hardware: hardware.iter().map(|id| (*id).into()).collect(),
            ..Update::default()
        }
    }

    fn driver(match_id: &str, version: &str, extension: bool, entry: &str) -> LocalDriver {
        LocalDriver {
            match_id: match_id.into(),
            version: version.into(),
            extension,
            entry: entry.into(),
        }
    }

    fn resolve(updates: &mut [Update], inventory: &[LocalDriver]) {
        resolve_drivers(updates, inventory, |_| HashMap::new(), Vec::new);
    }

    #[test]
    fn versions_follow_system_version_rules() {
        assert_eq!(parse_version("1.2"), Some([1, 2, -1, -1]));
        assert!(parse_version("1.2.0") > parse_version("1.2"));
        for bad in ["416", "1.2.3.4.5", "1.x", "", "1.-2"] {
            assert_eq!(parse_version(bad), None);
        }
    }

    #[test]
    fn response_keeps_the_first_file_of_each_title() {
        let file = |title: &str, version: &str| {
            format!(
                r#"{{"Title":"{title}","Version":"{version}","ReleaseDate":"2024/08/02",
                "DownloadUrl":{{"Global":"https://example.test/a.exe"}},
                "HardwareInfoList":[{{"hardwareid":"PCI\\VEN_1&DEV_2&REV_00"}}]}}"#
            )
        };
        let json = format!(
            r#"{{"Result":{{"Obj":[{{"Name":"Networking","Files":[{},{},{},{}]}}]}}}}"#,
            file("WLAN", "V3.1"),
            file("WLAN", "V3.0"),
            file("Realtek LAN", "V10.5"),
            file("MyASUS", "V1.0")
        );
        let updates = parse_updates(&json).unwrap().unwrap();
        let titles: Vec<_> = updates.iter().map(|u| u.title.as_str()).collect();
        assert_eq!(titles, ["WLAN", "Realtek LAN 10"]);
        assert_eq!(updates[0].version, "3.1");
        assert_eq!(updates[0].hardware, [r"PCI\VEN_1&DEV_2"]);
        for empty in [r#"{"Result":""}"#, r#"{"Result":{"Obj":[]}}"#] {
            assert_eq!(parse_updates(empty), Ok(None));
        }
        assert!(parse_updates("<html>").is_err());
    }

    #[test]
    fn bios_numbers_are_compared_as_integers() {
        let mut updates = [
            update("BIOS for ASUS EZ Flash Utility", "417", &[]),
            update("BIOS Update for Windows", "415", &[]),
            update("ROG MCU", "9", &[]),
        ];
        resolve_bios(&mut updates, "416", || None, |_| None);
        let status: Vec<_> = updates.iter().map(|u| u.status).collect();
        use UpdateStatus::{New, NotFound, UpToDate};
        assert_eq!(status, [New, UpToDate, NotFound]);
        assert_eq!(updates[0].installed, "416");
    }

    #[test]
    fn a_driver_is_matched_by_hardware_and_major_version() {
        let inventory = [
            driver(r"PCI\VEN_10DE&DEV_1", "30.0.1.0", false, "GPU"),
            driver(r"PCI\VEN_10DE&DEV_1", "31.0.2.0", true, "ext"),
        ];
        let mut updates = [
            update("Graphic", "31.0.3.0", &[r"pci\ven_10de&dev_1"]),
            update("Graphic old", "29.0.0.0", &[r"PCI\VEN_10DE&DEV_1"]),
            update("Unknown", "1.0", &["USB"]),
        ];
        resolve(&mut updates, &inventory);
        assert_eq!(updates[0].status, UpdateStatus::New);
        assert_eq!(updates[0].installed, "31.0.2.0");
        assert_eq!(updates[1].status, UpdateStatus::UpToDate);
        assert_eq!(updates[2].status, UpdateStatus::NotFound);
    }

    #[test]
    fn an_adapter_that_is_not_fitted_is_hidden() {
        let inventory = [driver("MTK", "3.0", false, "MediaTek Wi-Fi 6E")];
        let mut updates = [
            update("MediaTek WLAN Driver", "3.1", &["MTK"]),
            update("Intel WLAN Driver", "22.0", &["INTEL"]),
        ];
        resolve_drivers(
            &mut updates,
            &inventory,
            |_| panic!("hidden rows need no driver store lookup"),
            Vec::new,
        );
        assert_eq!(updates[0].status, UpdateStatus::New);
        assert_eq!(updates[1].status, UpdateStatus::Hidden);
    }

    #[test]
    fn the_driver_store_and_store_packages_are_fallbacks() {
        let mut updates = [
            update("Radio control", "1.0.0.14", &["ACPI\\ATK4001"]),
            update(
                "Realtek Codec Console",
                "latest version at the MS store",
                &[],
            ),
            update("Nahimic", "latest version at the MS store", &[]),
        ];
        resolve_drivers(
            &mut updates,
            &[],
            |wanted| {
                assert!(wanted.contains("acpi\\atk4001"));
                HashMap::from([("acpi\\atk4001".into(), "1.0.0.13".into())])
            },
            || vec!["RealtekSemiconductorCorp.RealtekAudioControl".into()],
        );
        assert_eq!(updates[0].status, UpdateStatus::New);
        assert_eq!(updates[1].status, UpdateStatus::UpToDate);
        assert_eq!(updates[2].status, UpdateStatus::NotFound);
    }

    #[test]
    fn local_formats_are_parsed() {
        let entry = r"oem1.inf:PCI\VEN_1,Install,01/02/2024,3.1.73.0";
        let parsed = extension_driver(entry).unwrap();
        assert_eq!(parsed.match_id, r"PCI\VEN_1");
        assert_eq!(parsed.version, "3.1.73.0");
        assert_eq!(extension_driver("no colon"), None);
        let inf = "[Version]\r\nDriverVer   = 07/01/2024,16.0.0.27 ; x\r\n";
        assert_eq!(inf_version(inf), Some("16.0.0.27"));
        assert_eq!(inf_version("DriverVersion"), None);
        assert_eq!(bios_and_model("GA401QM.416"), ("416", "GA401QM"));
        assert_eq!(
            updates_path("GetPDDrivers", "GA401QM", true),
            "/support/webapi/product/GetPDDrivers?website=global&model=GA401QM&cpu=GA401QM&osid=52&systemCode=rog"
        );
        assert!(!updates_path("GetPDBIOS", "A B&c=/?", false).contains(' '));
    }

    #[test]
    fn the_serial_comes_from_the_system_record() {
        let mut table = vec![0u8; 8];
        table.extend([0, 4, 0, 0]);
        table.extend(b"BIOS\0\0");
        table.extend([1, 8, 1, 0, 1, 2, 0, 3]);
        table.extend(b"ASUS\0Model\0 TEST123 \0\0");
        assert_eq!(smbios_serial(&table).as_deref(), Some("TEST123"));
        assert_eq!(smbios_serial(&table[..20]), None);
        assert_eq!(smbios_serial(&[]), None);
    }

    #[test]
    fn finds_a_newer_release() {
        let json = r#"{"tag_name":"rust-v0.10.0","assets":[
            {"name":"LICENSE.txt","size":1,"browser_download_url":"https://github.com/a/LICENSE.txt"},
            {"name":"GHelper_Rust.exe","size":9,"browser_download_url":"https://github.com/a/b.exe"}]}"#;
        let release = newer_release(json, "0.9.1").unwrap().unwrap();
        assert_eq!((release.version.as_str(), release.size), ("0.10.0", 9));
        assert_eq!(
            (release.host.as_str(), release.path.as_str()),
            ("github.com", "/a/b.exe")
        );
        assert_eq!(newer_release(json, "0.10.0"), Ok(None));
        assert_eq!(newer_release(json, "0.11.0"), Ok(None));
        // 版本号从 0.3.0 改为跟随 G-Helper 的 0.295。
        let followed = json.replace("0.10.0", "0.295");
        assert!(newer_release(&followed, "0.3.0").unwrap().is_some());
        assert_eq!(newer_release(&followed, "0.295.0"), Ok(None));
        let fixed = json.replace("0.10.0", "0.295.1");
        assert!(newer_release(&fixed, "0.295.0").unwrap().is_some());
        assert!(newer_release(&followed, "0.295.1").unwrap().is_none());
        assert!(newer_release(&json.replace("rust-v", "v"), "0.9.1").is_err());
        assert!(newer_release(&json.replace(".exe", ".zip"), "0.9.1").is_err());
        assert!(newer_release(&json.replace("https:", "http:"), "0.9.1").is_err());
    }
}
