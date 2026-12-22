//! AniMe Matrix 和 Slash 设置窗口的内容（`Matrix.cs`、`Slash.cs`）。

use crate::peripherals::store::Store;
use crate::peripherals::{Page, Row};
use asus_planner::matrix::anime::{Layout, TEXT_FONTS};
use asus_planner::matrix::policy::{
    AUDIO, CLOCK, DEFAULT_DATE_FORMAT, DEFAULT_TIME_FORMAT, PICTURE, TEXT,
};

/// 窗口上方四个按钮的次序。
pub const MODES: [i32; 4] = [PICTURE, CLOCK, AUDIO, TEXT];
pub const DIM_LEVELS: [i32; 6] = [10, 20, 30, 40, 50, 100];
pub const MAX_INTERVAL: i32 = 5;

const QUALITIES: [&str; 8] = [
    "{Default}",
    "{Low}",
    "{High}",
    "Bilinear",
    "Bicubic",
    "NearestNeighbor",
    "HighQualityBilinear",
    "HighQualityBicubic",
];

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| (*name).to_owned()).collect()
}

fn index(value: i32, length: usize) -> Option<usize> {
    let last = length as i32 - 1;
    usize::try_from(value.clamp(0, last)).ok()
}

pub fn matrix_page(store: &Store, layout: Layout) -> Page {
    let get = |key: &str, default: i32| store.int(key).unwrap_or(default);
    let mode = get("matrix_running", 0);
    let chosen = MODES.iter().position(|item| *item == mode);
    let tabs = names(&["{Picture}", "{Clock}", "{Audio}", "{Text}"]);
    let mut below = Vec::new();
    match mode {
        CLOCK => {
            let text = |key: &str, default: &str| store.text(key).unwrap_or_else(|| default.into());
            let battery = store.is("matrix_clock_battery");
            below.extend([
                Row::text(
                    "matrix_time",
                    "{Time Format}",
                    text("matrix_time", DEFAULT_TIME_FORMAT),
                ),
                Row::text(
                    "matrix_date",
                    "{Date Format}",
                    text("matrix_date", DEFAULT_DATE_FORMAT),
                )
                .enabled(!battery),
                Row::check("matrix_clock_battery", "{Battery Level}", battery),
                Row::check("matrix_flip", "{Rotate 180°}", store.is("matrix_flip")),
            ]);
        }
        AUDIO => {
            let kinds = names(&["{Bars}", "{Spectrogram}"]);
            let kind = index(get("matrix_audio_mode", 0), kinds.len());
            below.push(Row::combo(
                "matrix_audio_mode",
                "{Visualizer Mode}",
                kind,
                kinds,
            ));
        }
        TEXT => {
            for (line, prefix) in ["matrix_text", "matrix_text2"].into_iter().enumerate() {
                let default = if line == 0 { "Hello!" } else { "" };
                let text = store.text(prefix).unwrap_or_else(|| default.into());
                let mut fonts = names(&TEXT_FONTS);
                fonts[0] = String::from("{Default}");
                let font = index(get(&format!("{prefix}_font"), 0), fonts.len());
                let size = get(&format!("{prefix}_size"), 15).clamp(8, 30);
                below.extend([
                    Row::text(prefix, &format!("{{Text}} {}", line + 1), text),
                    Row::combo(&format!("{prefix}_font"), "{Font}", font, fonts),
                    Row::slider(
                        &format!("{prefix}_size"),
                        "{Font Size}",
                        size,
                        (8, 30, 1),
                        "",
                    ),
                ]);
            }
            let running = store.is("matrix_text_running");
            below.push(Row::check("matrix_text_running", "{Running Text}", running));
        }
        _ => {
            let slider = |key: &str, label: &str, default: i32, range: (i32, i32, i32)| {
                let value = get(key, default).min(range.1);
                Row::slider(key, label, value, range, "%")
            };
            let rotations = names(&["{Straight}", "{Diagonal}"]);
            below.extend([
                slider("matrix_zoom", "{Zoom}", 100, (10, 200, 1)),
                Row::combo(
                    "matrix_quality",
                    "{Scaling Quality}",
                    index(get("matrix_quality", 0), QUALITIES.len()),
                    names(&QUALITIES),
                ),
                Row::combo(
                    "matrix_rotation",
                    "{Image Rotation}",
                    index(get("matrix_rotation", 0), rotations.len()),
                    rotations,
                ),
                slider("matrix_contrast", "{Contrast}", 100, (10, 200, 1)),
                slider("matrix_gamma", "{Brightness}", 0, (-100, 100, 1)),
            ]);
        }
    }
    match mode {
        AUDIO => {}
        CLOCK | TEXT => below.push(Row::action("matrix-reset", &["{Reset}"])),
        _ => below.push(Row::action(
            "matrix-buttons",
            &["{Picture / Gif}", "{Reset}"],
        )),
    }
    below.extend(power_rows(store));
    Page {
        title: String::from("{Anime Matrix}"),
        rows: vec![Row::choice("matrix-mode", "", chosen, tabs)],
        // 每格 12×4 点，比例与预览图相同。
        picture: Some((
            ((layout.columns + 1) * 12) as f32,
            ((layout.rows + 1) * 4) as f32,
        )),
        below,
        ..Page::default()
    }
}

fn power_rows(store: &Store) -> [Row; 2] {
    [
        Row::check(
            "matrix_auto",
            "{Disable on battery}",
            store.is("matrix_auto"),
        ),
        Row::check(
            "matrix_lid",
            "{Disable on lid close}",
            store.is("matrix_lid"),
        ),
    ]
}

/// 从设备读出的 Slash 动画开关（`LoadFlags`）。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SlashFlags {
    pub boot: bool,
    pub sleep: bool,
    /// 睡眠时用系统的动画还是当前图案；没有读到时为 None。
    pub pattern: Option<bool>,
    pub low_battery: bool,
    pub battery_level: bool,
    pub power_saving: bool,
}

pub fn slash_page(store: &Store, flags: SlashFlags) -> Page {
    let interval = store.int("matrix_interval").unwrap_or(0).min(MAX_INTERVAL);
    let mut interval = Row::slider(
        "matrix_interval",
        "{Interval}",
        interval,
        (0, MAX_INTERVAL, 1),
        "s",
    );
    interval.zero = String::from("{Off}");
    let dim = store.int("slash_dim").unwrap_or(20);
    let dim = DIM_LEVELS.iter().position(|level| *level == dim);
    let levels = DIM_LEVELS.map(|level| match level {
        100 => String::from("{Always}"),
        _ => format!("{level} %"),
    });
    let patterns = names(&["{System Default}", "{Animation Pattern}"]);
    let mut rows = vec![Row::section("{Power}")];
    rows.extend(power_rows(store));
    rows.extend([
        interval,
        Row::section("{Animations}"),
        Row::check("boot", "{Startup and shutdown animation}", flags.boot),
        Row::check("sleep", "{Sleep animation}", flags.sleep),
        Row::combo(
            "sleep-pattern",
            "",
            flags.pattern.map(usize::from),
            patterns,
        ),
        Row::check("low-battery", "{Low battery alert}", flags.low_battery),
        Row::check(
            "battery-level",
            "{Battery level indicator}",
            flags.battery_level,
        ),
        Row::check("power-saving", "{Dim on low battery}", flags.power_saving),
        Row::combo("slash_dim", "", Some(dim.unwrap_or(0)), levels.to_vec()),
    ]);
    Page {
        title: String::from("Slash"),
        rows,
        ..Page::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use asus_planner::matrix::anime::Model;

    fn ids(page: &Page) -> Vec<&str> {
        page.below.iter().map(|row| row.id.as_str()).collect()
    }

    #[test]
    fn each_matrix_mode_shows_its_own_settings() {
        let store = Store::load(None, |_| None);
        let layout = Layout::new(Model::Ga402);
        let page = matrix_page(&store, layout);
        // 内置动画时按图片的设置显示，但没有按下任何一个按钮。
        assert_eq!(page.rows[0].value, -1);
        assert_eq!(ids(&page)[..2], ["matrix_zoom", "matrix_quality"]);
        assert_eq!(page.picture, Some((420., 248.)));
        store.set_int("matrix_running", CLOCK);
        store.set_int("matrix_clock_battery", 1);
        let page = matrix_page(&store, layout);
        assert_eq!(page.rows[0].value, 1);
        assert_eq!(page.below[0].text, "HH:mm");
        assert!(!page.below[1].enabled);
        store.set_int("matrix_running", TEXT);
        let page = matrix_page(&store, layout);
        assert_eq!(page.below[0].text, "Hello!");
        assert_eq!(page.below.len(), 6 + 1 + 1 + 2);
        store.set_int("matrix_running", AUDIO);
        let page = matrix_page(&store, layout);
        assert_eq!(
            ids(&page),
            ["matrix_audio_mode", "matrix_auto", "matrix_lid"]
        );
    }

    #[test]
    fn slash_page_shows_saved_and_read_values() {
        let store = Store::load(None, |_| None);
        store.set_int("slash_dim", 100);
        store.set_int("matrix_interval", 9);
        let flags = SlashFlags {
            sleep: true,
            pattern: Some(true),
            ..SlashFlags::default()
        };
        let page = slash_page(&store, flags);
        let value = |id: &str| page.rows.iter().find(|row| row.id == id).unwrap().value;
        assert_eq!(value("slash_dim"), 5);
        assert_eq!(value("matrix_interval"), MAX_INTERVAL);
        assert_eq!(
            (value("sleep"), value("sleep-pattern"), value("boot")),
            (1, 1, 0)
        );
    }
}
