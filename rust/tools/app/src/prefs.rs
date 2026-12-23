//! 本应用自己的设置，存于 `%APPDATA%\asus-laptop-control\settings.json`；
//! 程序旁边有 `asus-laptop-control.json` 时用那一份。
#![cfg_attr(not(windows), allow(dead_code))]

use asus_acpi::write::Extra;
use config_compat::LegacyConfig;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

/// 一个性能模式自己的设置，对应源码中带模式号的键。None 表示没有设过。
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct ModeSettings {
    pub fans: Option<[[u8; 16]; 2]>,
    /// 中间风扇。
    pub mid_fan: Option<[u8; 16]>,
    /// XG Mobile 的风扇。
    pub xgm_fan: Option<[u8; 16]>,
    pub apply_fans: bool,
    /// SPL 和 sPPT，单位瓦。
    pub power: Option<(i32, i32)>,
    pub apply_power: bool,
    pub boost: Option<u32>,
    /// 与该模式的默认值不同时才记，值见 `PowerMode::index`。
    pub power_mode: Option<i32>,
    /// CPU 降压级数和温度上限，以及是否随模式自动写入。
    pub undervolt: i32,
    pub igpu_undervolt: i32,
    pub temperature_limit: Option<i32>,
    pub apply_tuning: bool,
    /// 独显核心、显存偏移和频率上限（MHz，0 为不限制）。
    pub clocks: Option<(i32, i32)>,
    pub clock_limit: Option<i32>,
    /// 按 `Extra` 的次序。改变长度会让已有的设置文件读不出来。
    pub extras: [Option<i32>; Extra::COUNT],
}

/// 用户自己加的性能模式，对应 `mode_base_N`、`mode_name_N`。
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct CustomMode {
    /// 写给固件的模式：0 Balanced、1 Turbo、2 Silent、3 Full Speed。
    pub base: i32,
    pub name: String,
    /// None 表示沿用 G-Helper 配置中的值。
    pub settings: Option<ModeSettings>,
}

/// 用户选过的硬件设置。启动、唤醒和换电源时按源码的次序重新写入。
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Memory {
    pub mode: Option<i32>,
    /// 电池和接电源时各用哪个模式。
    pub performance: [Option<i32>; 2],
    pub modes: [Option<ModeSettings>; 3],
    /// 键为 3 至 19；None 表示没有改过，沿用 G-Helper 配置中的自定义模式。
    pub custom: Option<BTreeMap<i32, CustomMode>>,
    pub charge_limit: Option<i32>,
    /// 这一次充到 100%。
    pub charge_full: bool,
    /// 电池和接电源时的键盘亮度。
    pub key_level: [Option<i32>; 2],
    pub key_mode: Option<i32>,
    pub key_speed: Option<i32>,
    pub key_power: Option<i32>,
    /// 键盘以外的灯区和用电池时的亮灯时机：`KeyboardLight::Power` 第三位以上的部分。
    pub key_zones: Option<i32>,
    /// 主色、第二色和背面的灯，0xRRGGBB。
    pub key_colors: [Option<i32>; 3],
    pub rear_mode: Option<i32>,
    /// XG Mobile 的灯。
    pub xgm_light: Option<bool>,
    /// 显示模式和色温的序号。
    pub visual: Option<(usize, usize)>,
    /// 其余设置，键名与 G-Helper 的 config.json 相同。
    pub options: BTreeMap<String, i32>,
    pub texts: BTreeMap<String, String>,
}

/// 游戏浮层。
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Overlay {
    pub on: bool,
    pub games_only: bool,
    /// 0 Default、1 Light、2 Full、3 Complete。
    pub mode: i32,
    /// 百分比。
    pub size: i32,
    /// 旧版整个窗口的不透明度百分比；现在用 `overlay_alpha`，只为读写旧设置而保留。
    pub opacity: i32,
    /// 贴着哪个角（1 右、2 下，按位组合）和到该角的距离。
    pub place: (i32, i32, i32),
    /// 改过的显示项，键是名字加模式号。
    pub blocks: BTreeMap<String, bool>,
}

impl Default for Overlay {
    fn default() -> Self {
        Self {
            on: false,
            games_only: false,
            mode: 0,
            size: 100,
            opacity: 85,
            place: (0, 10, 10),
            blocks: BTreeMap::new(),
        }
    }
}

impl Overlay {
    pub fn shows(&self, block: &str) -> bool {
        self.blocks
            .get(&format!("{block}-{}", self.mode))
            .copied()
            .unwrap_or_else(|| crate::overlay_data::block_default(block, self.mode))
    }

    pub fn set_block(&mut self, block: &str, shown: bool) {
        let key = format!("{block}-{}", self.mode);
        if shown == crate::overlay_data::block_default(block, self.mode) {
            self.blocks.remove(&key);
        } else {
            self.blocks.insert(key, shown);
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Prefs {
    /// 使用经典界面。
    pub classic: bool,
    pub screen_auto: bool,
    pub gpu_auto: bool,
    pub topmost: bool,
    pub memory: Memory,
    pub fn_lock: bool,
    /// 上次给 ASUS 摄像头程序的状态：0 开、1 关、2 切换。
    pub camera: Option<i32>,
    /// ASUS 服务由本程序停止，启动时再停一次。
    pub asus_services_stopped: bool,
    /// 切到节能模式时关闭正在使用独显的程序。
    pub stop_gpu_apps: bool,
    /// 随独显开关停止和启动 NVIDIA 服务。
    pub nvidia_services: bool,
    /// 自动 GPU 模式把 USB-C 充电器当作电池。
    pub usbc_eco: bool,
    /// 接着外接屏幕和电源时合盖不睡眠；值是要恢复的合盖动作。
    pub clamshell: Option<u32>,
    pub overlay: Overlay,
    /// 实测过的 CPU、GPU 风扇最高转速（单位 100 RPM）；没测过用型号默认值。
    pub fan_max: [Option<i32>; 2],
    pub fan_max_mid: Option<i32>,
    /// 改绑过的按键动作，键是 `keys::SLOTS` 中的名字。
    pub keys: BTreeMap<String, String>,
    /// 动作为 custom 时打开的程序或网址。
    pub custom: BTreeMap<String, String>,
    /// 无操作多少秒后关键盘灯，接电源和用电池各一个，0 为不关。改动其中一个时两个一起存；
    /// 没有改过时窗口显示 `KEYBOARD_TIMEOUT`，但不计时。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keyboard_timeout: Option<[i32; 2]>,
    /// 不检查本程序的新版本。
    pub skip_updates: bool,
    /// 用户选了“否”的版本，不再询问。
    pub skip_version: Option<String>,
    /// 界面语言，例如 `zh-TW`；缺省跟随 Windows。
    pub language: Option<String>,
}

fn path() -> Option<PathBuf> {
    // 旁边的 `settings.json` 可能是别的程序的，所以用自己的名字。
    crate::import::beside_program("asus-laptop-control.json")
        .or_else(|| crate::journal::path("settings.json"))
}

fn backup(path: &Path) -> PathBuf {
    path.with_extension("json.bak")
}

/// 损坏或缺失时用上次保存前的备份。
fn read(path: &Path) -> Option<Prefs> {
    let parse = |path: &Path| {
        let config = LegacyConfig::parse_lenient(&std::fs::read_to_string(path).ok()?).ok()?;
        serde_json::from_value(serde_json::Value::Object(config.as_object().clone())).ok()
    };
    parse(path).or_else(|| parse(&backup(path)))
}

/// `WriteAtomic`：先写临时文件并确认已经落盘再换上，原来的先留作备份；
/// 任何时候中断，`path` 都是完整的一份。
fn write(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let temporary = path.with_extension("tmp");
    let mut file = std::fs::File::create(&temporary)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    if path.is_file() {
        std::fs::copy(path, backup(path))?;
    }
    std::fs::rename(&temporary, path)
}

impl Prefs {
    /// 文件和备份都没有或者都损坏时，沿用 G-Helper 的设置。
    pub fn load() -> Self {
        path()
            .and_then(|path| read(&path))
            .or_else(|| Some(crate::import::prefs(crate::import::config()?)))
            .unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        let path = path().ok_or("APPDATA is not set")?;
        let text = serde_json::to_string_pretty(self).map_err(|error| error.to_string())?;
        write(&path, &text)
            .map_err(|error| format!("{} could not be written: {error}", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::{Prefs, read, write};

    #[test]
    fn a_damaged_file_is_replaced_by_the_backup() {
        let folder = std::env::temp_dir().join(format!("settings-{}", std::process::id()));
        let path = folder.join("settings.json");
        assert_eq!(read(&path), None);
        let classic = |file: &str| {
            std::fs::write(&path, file).unwrap();
            read(&path).map(|prefs| prefs.classic)
        };
        write(&path, r#"{"classic":true}"#).unwrap();
        write(&path, r#"{"topmost":true}"#).unwrap();
        assert!(read(&path).unwrap().topmost);
        assert_eq!(classic("\0\0\0"), Some(true));
        assert_eq!(classic("{\"classic\":false,}"), Some(false));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn unknown_and_missing_fields_are_accepted() {
        let prefs: Prefs = serde_json::from_str(r#"{"classic":true,"later":1}"#).unwrap();
        assert!(prefs.classic && !prefs.screen_auto);
        // 旧版只记曲线和功耗上限。
        let old = r#"{"memory":{"modes":[{"fans":null},null,null]}}"#;
        let prefs: Prefs = serde_json::from_str(old).unwrap();
        assert_eq!(prefs.memory.modes[0], Some(Default::default()));
        assert_eq!(prefs.memory.custom, None);
        let custom = r#"{"memory":{"custom":{"3":{"base":2,"name":"Night"}}}}"#;
        let prefs: Prefs = serde_json::from_str(custom).unwrap();
        let again: Prefs = serde_json::from_str(&serde_json::to_string(&prefs).unwrap()).unwrap();
        assert_eq!(again, prefs);
        assert_eq!(prefs.memory.custom.unwrap()[&3].name, "Night");
    }
}
