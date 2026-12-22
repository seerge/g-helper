//! 沿用 G-Helper 的 `config.json`：文件的位置和修复照 `AppConfig` 的静态构造函数；
//! 第一次运行时把本程序单独存放的设置带过来，其余的键由 `Control::option` 等随用随读。
#![cfg_attr(not(windows), allow(dead_code))]

use crate::overlay_data::{BLOCKS, block_default};
use crate::prefs::{Overlay, Prefs};
use config_compat::LegacyConfig;
use std::path::PathBuf;
use std::sync::OnceLock;

/// 界面上固定次序的按键名字，键名与 G-Helper 相同。
const KEYS: [&str; 11] = [
    "m1", "m2", "m3", "m4", "fnf4", "fnc", "fnv", "cc", "paddle", "m5", "fne",
];

/// 程序旁边的 `config.json` 优先，然后是用户文件夹，最后是 ProgramData 里的副本。
/// 只在启动后第一次用到时读一次。
pub fn config() -> Option<&'static LegacyConfig> {
    static CONFIG: OnceLock<Option<LegacyConfig>> = OnceLock::new();
    let load = || {
        let folder = |variable| {
            let root = PathBuf::from(std::env::var_os(variable)?);
            Some(root.join("GHelper").join("config.json"))
        };
        let fallback = folder("ProgramData");
        let path = beside_program("config.json").or_else(|| folder("APPDATA"));
        LegacyConfig::load(&path?, fallback.as_deref())
    };
    CONFIG.get_or_init(load).as_ref()
}

/// 与程序放在一起的设置文件；没有就是 None。
pub fn beside_program(name: &str) -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?;
    Some(program.parent()?.join(name)).filter(|path| path.is_file())
}

/// 本程序不放在 `Memory::options` 里的设置。
pub fn prefs(config: &LegacyConfig) -> Prefs {
    let int = |key: &str| config.int(key);
    let is = |key: &str| int(key) == Some(1);
    let texts = |suffix: &str, shortest: usize| {
        KEYS.iter()
            .filter_map(|key| {
                let text = config.text(&format!("{key}{suffix}"))?;
                (text.len() >= shortest).then(|| ((*key).to_owned(), text))
            })
            .collect()
    };
    // `SetFanMax` 只存 30 至 104（不含 30）的结果。
    let fan = |index: i32| int(&format!("fan_max_{index}")).filter(|top| (31..=104).contains(top));
    Prefs {
        screen_auto: is("screen_auto"),
        gpu_auto: is("gpu_auto"),
        topmost: is("topmost"),
        fn_lock: is("fn_lock"),
        asus_services_stopped: is("services_disabled"),
        stop_gpu_apps: is("kill_gpu_apps"),
        nvidia_services: is("nv_platform"),
        usbc_eco: is("optimized_usbc"),
        // `CheckAndSaveLidAction`：没有记过时是睡眠。
        clamshell: is("toggle_clamshell_mode").then(|| {
            int("clamshell_default_lid_action")
                .and_then(|action| u32::try_from(action).ok())
                .unwrap_or(1)
        }),
        overlay: overlay(config),
        fan_max: [fan(0), fan(1)],
        fan_max_mid: fan(2),
        // 源码把一个字符以下的当作没有设过。
        keys: texts("", 2),
        custom: texts("_custom", 1),
        keyboard_timeout: match ["keyboard_ac_timeout", "keyboard_timeout"].map(int) {
            [None, None] => None,
            seconds => Some(seconds.map(|seconds| seconds.unwrap_or(0).max(0))),
        },
        skip_updates: is("skip_updates"),
        language: config
            .text("language")
            .filter(|language| !language.is_empty()),
        ..Prefs::default()
    }
}

fn overlay(config: &LegacyConfig) -> Overlay {
    let default = Overlay::default();
    let int = |key: &str, other: i32| config.int(key).unwrap_or(other);
    let mut blocks = std::collections::BTreeMap::new();
    for block in BLOCKS {
        for mode in 0..4 {
            let key = match block {
                "names" => String::from("overlay_names"),
                "one-line" => String::from("overlay_inline"),
                "memory" => String::from("overlay_show_ram"),
                _ => format!("overlay_show_{block}"),
            };
            if let Some(shown) = config.int(&format!("{key}_{mode}")).map(|value| value != 0)
                && shown != block_default(block, mode)
            {
                blocks.insert(format!("{block}-{mode}"), shown);
            }
        }
    }
    Overlay {
        on: int("overlay", 0) == 1,
        games_only: int("overlay_game_only", 0) == 1,
        mode: int("overlay_mode", default.mode).clamp(0, 3),
        size: int("overlay_scale_percent", default.size).clamp(35, 300),
        // 源码存 0 至 255。
        opacity: config
            .int("overlay_alpha")
            .map_or(default.opacity, |alpha| {
                (alpha.clamp(0, 255) * 100 / 255).clamp(20, 100)
            }),
        place: (
            int("overlay_anchor", default.place.0) & 3,
            int("overlay_offset_x", default.place.1),
            int("overlay_offset_y", default.place.2),
        ),
        blocks,
    }
}

#[cfg(test)]
mod tests {
    use super::prefs;
    use config_compat::LegacyConfig;

    #[test]
    fn window_settings_are_taken_over() {
        let config = LegacyConfig::parse(
            r#"{"gpu_auto":1,"screen_auto":0,"topmost":1,"nv_platform":1,"optimized_usbc":1,
            "toggle_clamshell_mode":1,"clamshell_default_lid_action":2,"services_disabled":1,
            "keyboard_timeout":60,"keyboard_ac_timeout":-1,"fan_max_0":71,"fan_max_1":-1,
            "fan_max_2":104,"language":"zh-TW","m1":"custom","m1_custom":"notepad","m2":"",
            "overlay":1,"overlay_alpha":128,"overlay_show_fans_1":1,"overlay_show_fans_0":1,
            "overlay_show_battery_0":0,"overlay_show_ram_0":1,"overlay_anchor":3}"#,
        )
        .unwrap();
        let prefs = prefs(&config);
        assert!(prefs.gpu_auto && prefs.topmost && prefs.nvidia_services && prefs.usbc_eco);
        assert!(!prefs.screen_auto && !prefs.stop_gpu_apps && prefs.asus_services_stopped);
        assert_eq!(prefs.clamshell, Some(2));
        assert_eq!(prefs.keyboard_timeout, Some([0, 60]));
        assert_eq!(
            (prefs.fan_max, prefs.fan_max_mid),
            ([Some(71), None], Some(104))
        );
        assert_eq!(prefs.language.as_deref(), Some("zh-TW"));
        assert_eq!(prefs.keys.len(), 1);
        assert_eq!(prefs.custom["m1"], "notepad");
        let overlay = prefs.overlay;
        assert_eq!((overlay.on, overlay.opacity), (true, 50));
        assert_eq!(overlay.place, (3, 10, 10));
        let blocks: Vec<_> = overlay.blocks.into_iter().collect();
        assert_eq!(
            blocks,
            [
                (String::from("battery-0"), false),
                (String::from("fans-1"), true),
                (String::from("memory-0"), true)
            ]
        );
    }

    #[test]
    fn an_empty_config_changes_nothing() {
        let config = LegacyConfig::default();
        assert_eq!(prefs(&config), crate::prefs::Prefs::default());
    }
}
