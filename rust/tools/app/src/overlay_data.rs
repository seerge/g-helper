//! 游戏浮层的纯计算部分：`HardwareOverlay` 的显示项默认值、名称缩写、功耗图，
//! 以及 `EtwFpsMonitor.SampleFps`。

/// 显示项，次序与设置界面相同；`Prefs::overlay_blocks` 用这些名字加模式号作键。
pub const BLOCKS: [&str; 11] = [
    "fps", "temp", "fans", "chart", "power", "usage", "clocks", "memory", "names", "one-line",
    "battery",
];
/// `OverlayMode`：0 Default、1 Light、2 Full、3 Complete。
pub const LIGHT: i32 = 1;
const FULL: i32 = 2;
const COMPLETE: i32 = 3;

/// `BatteryState`：-1 用电池时才显示、0 不显示、1 一直显示。`saved` 是 G-Helper 的键
/// `overlay_show_battery_{mode}`，`shown` 是旧版设置里的开关。
pub fn battery_state(saved: Option<i32>, shown: bool) -> i32 {
    saved.unwrap_or(if shown { -1 } else { 0 })
}

/// 勾选框每点一次的次序：不显示、一直、用电池时。
pub fn next_battery_state(state: i32) -> i32 {
    match state {
        0 => 1,
        1 => -1,
        _ => 0,
    }
}

/// `BlockShown` 和 `BatteryState` 的默认值。
pub fn block_default(block: &str, mode: i32) -> bool {
    match block {
        "fans" | "chart" | "battery" => mode != LIGHT,
        "usage" => mode == FULL || mode == COMPLETE,
        "memory" | "clocks" => mode == COMPLETE,
        "names" | "one-line" => false,
        _ => true,
    }
}

/// 点击浮层时的次序：Light、Default、Full、Complete。
pub fn next_mode(mode: i32) -> i32 {
    match mode {
        LIGHT => 0,
        0 => FULL,
        FULL => COMPLETE,
        _ => LIGHT,
    }
}

/// `ShortGpuName`。
pub fn short_gpu_name(full: &str) -> String {
    let words: Vec<&str> = full.split_whitespace().collect();
    for tag in ["RTX", "GTX", "RX", "Arc"] {
        if let Some(at) = words.iter().position(|word| word.eq_ignore_ascii_case(tag)) {
            let end = if words.get(at + 2) == Some(&"Ti") {
                at + 3
            } else {
                at + 2
            };
            return words[at..end.min(words.len())].join(" ");
        }
    }
    full.to_owned()
}

/// `ShortCpuName`。
pub fn short_cpu_name(name: &str) -> String {
    let characters: Vec<char> = name.chars().collect();
    let word = |character: &char| character.is_alphanumeric() || *character == '_';
    let run = |from: usize, accepts: &dyn Fn(&char) -> bool| {
        (characters[from..].iter())
            .take_while(|character| accepts(character))
            .count()
    };
    let text =
        |from: usize, length: usize| -> String { characters[from..from + length].iter().collect() };
    // `i[3579]-\w+`
    for at in 0..characters.len().saturating_sub(3) {
        if characters[at] == 'i'
            && matches!(characters[at + 1], '3' | '5' | '7' | '9')
            && characters[at + 2] == '-'
        {
            let length = run(at + 3, &word);
            if length > 0 {
                return text(at, 3 + length);
            }
        }
    }
    let words: Vec<&str> = name.split_whitespace().collect();
    // `Ultra\s+\d+\s+(\w*\d\w*)`
    for part in words.windows(3) {
        let number = part[1].bytes().all(|byte| byte.is_ascii_digit());
        let model: String = part[2].chars().take_while(|part| word(part)).collect();
        if part[0].ends_with("Ultra")
            && number
            && model.contains(|part: char| part.is_ascii_digit())
        {
            return format!("Ultra {model}");
        }
    }
    if name.to_lowercase().contains("ryzen") {
        // `(?:[A-Z]{2,}\s+)?\d{3,}\w*`
        let digits = |from: usize| run(from, &char::is_ascii_digit) >= 3;
        for at in 0..characters.len() {
            let letters = run(at, &char::is_ascii_uppercase);
            let spaces = run(at + letters, &|character| character.is_whitespace());
            let number = at + letters + spaces;
            if letters >= 2 && spaces > 0 && digits(number) {
                return format!("Ryzen {}", text(at, number - at + run(number, &word)));
            }
            if digits(at) {
                return format!("Ryzen {}", text(at, run(at, &word)));
            }
        }
        return String::from("Ryzen");
    }
    words.first().copied().unwrap_or_default().to_owned()
}

/// 功耗图的 SVG 路径。
#[derive(Debug, Default, PartialEq)]
pub struct Chart {
    pub cpu_area: String,
    pub gpu_area: String,
    pub cpu_line: String,
    pub gpu_line: String,
}

/// 两块叠加面积和它们的上沿。横坐标 0 至 120，纵坐标 0 至 `rows`；
/// 峰值至少按 10 W 计算，与 `DrawStackedChart` 相同。
pub fn chart(history: &[(f32, f32)], rows: f32) -> Chart {
    use std::fmt::Write;
    if history.len() < 2 {
        return Default::default();
    }
    let peak = history
        .iter()
        .fold(10f32, |peak, (cpu, gpu)| peak.max(cpu + gpu));
    let start = 60usize.saturating_sub(history.len());
    let across = |index: usize| (start + index) as f32 * 120. / 59.;
    let height = |watts: f32| rows - watts / peak * rows;
    let line = |top: &dyn Fn(&(f32, f32)) -> f32| {
        let mut path = String::new();
        for (index, point) in history.iter().enumerate() {
            let command = if index == 0 { 'M' } else { 'L' };
            let _ = write!(
                path,
                "{command} {:.1} {:.1} ",
                across(index),
                height(top(point))
            );
        }
        path
    };
    let area = |top: &dyn Fn(&(f32, f32)) -> f32, bottom: &dyn Fn(&(f32, f32)) -> f32| {
        let mut path = line(top);
        for (index, point) in history.iter().enumerate().rev() {
            let _ = write!(path, "L {:.1} {:.1} ", across(index), height(bottom(point)));
        }
        path.push('Z');
        path
    };
    Chart {
        cpu_area: area(&|point| point.0, &|_| 0.),
        gpu_area: area(&|point| point.0 + point.1, &|point| point.0),
        cpu_line: line(&|point| point.0),
        gpu_line: line(&|point| point.0 + point.1),
    }
}

/// `SampleFps`：最近一秒内的平均帧率；超过四秒没有新帧就是 0。
/// `frames` 按时间排列，单位是每秒 `frequency` 次的计数。
pub fn frame_rate(frames: &[i64], now: i64, frequency: i64) -> f64 {
    let Some(&newest) = frames.last() else {
        return 0.;
    };
    if now - newest > 4 * frequency {
        return 0.;
    }
    let first = frames.partition_point(|frame| *frame < newest - frequency);
    let elapsed = (newest - frames[first]) as f64 / frequency as f64;
    if elapsed <= 0. {
        return 0.;
    }
    (frames.len() - first - 1) as f64 / elapsed
}

/// `DesktopApps`：在前台时不计帧，也不会触发“只在游戏中显示”。
const DESKTOP: &[&str] = &[
    "chrome",
    "msedge",
    "firefox",
    "opera",
    "brave",
    "vivaldi",
    "iexplore",
    "chromium",
    "librewolf",
    "arc",
    "waterfox",
    "thorium",
    "windowsterminal",
    "conhost",
    "cmd",
    "powershell",
    "pwsh",
    "alacritty",
    "wezterm-gui",
    "mintty",
    "discord",
    "slack",
    "teams",
    "ms-teams",
    "spotify",
    "whatsapp",
    "signal",
    "telegram",
    "code",
    "notion",
    "obsidian",
    "zoom",
    "skype",
    "element",
    "viber",
    "line",
    "wechat",
    "weixin",
    "wechatappex",
    "notepad",
    "notepad++",
    "sublime_text",
    "devenv",
    "rider64",
    "idea64",
    "pycharm64",
    "webstorm64",
    "steam",
    "steamwebhelper",
    "epicgameslauncher",
    "battle.net",
    "galaxyclient",
    "eadesktop",
    "ubisoftconnect",
    "vlc",
    "mpv",
    "mpc-hc64",
    "mpc-be64",
    "potplayermini64",
    "wmplayer",
    "smplayer",
    "foobar2000",
    "aimp",
    "winword",
    "excel",
    "powerpnt",
    "outlook",
    "acrobat",
    "acrord32",
    "sumatrapdf",
    "thunderbird",
    "mailspring",
    "onenote",
    "githubdesktop",
    "7zfm",
    "winrar",
    "snippingtool",
    "spacesniffer",
    "explorer",
    "shellexperiencehost",
    "shellhost",
    "searchhost",
    "startmenuexperiencehost",
    "applicationframehost",
    "systemsettings",
    "taskmgr",
    "microsoft.cmdpal.ui",
];

pub fn is_desktop_program(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.starts_with("powertoys.") || DESKTOP.contains(&name.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_shortened() {
        assert_eq!(
            short_gpu_name("NVIDIA GeForce RTX 3060 Laptop GPU"),
            "RTX 3060"
        );
        assert_eq!(short_gpu_name("NVIDIA GeForce RTX 3080 Ti"), "RTX 3080 Ti");
        assert_eq!(
            short_cpu_name("AMD Ryzen 9 5900HS with Radeon Graphics"),
            "Ryzen 5900HS"
        );
        assert_eq!(
            short_cpu_name("13th Gen Intel(R) Core(TM) i9-13980HX"),
            "i9-13980HX"
        );
        assert_eq!(
            short_cpu_name("Intel(R) Core(TM) Ultra 9 185H"),
            "Ultra 185H"
        );
        for (full, short) in [
            ("AMD RYZEN AI MAX+ 395 w/ Radeon 8060S", "Ryzen 395"),
            ("AMD Ryzen AI 9 HX 370 w/ Radeon 890M", "Ryzen HX 370"),
            ("AMD Ryzen Z1 Extreme", "Ryzen"),
            ("Intel(R) Core(TM) 7 240H", "Intel(R)"),
            ("", ""),
        ] {
            assert_eq!(short_cpu_name(full), short);
        }
    }

    #[test]
    fn frame_rate_uses_the_last_second() {
        let frames: Vec<i64> = (0..300).map(|frame| frame * 10).collect();
        assert_eq!(frame_rate(&frames, 3000, 1000).round(), 100.);
        assert_eq!(frame_rate(&frames, 7000, 1000), 0.);
        assert_eq!(frame_rate(&[5], 5, 1000), 0.);
        assert_eq!(frame_rate(&[], 5, 1000), 0.);
    }

    #[test]
    fn modes_cycle_and_choose_blocks() {
        assert_eq!([1, 0, 2, 3].map(next_mode), [0, 2, 3, 1]);
        assert!(!block_default("chart", LIGHT));
        assert!(block_default("chart", 0));
        assert!(!block_default("usage", 0));
        assert!(block_default("memory", COMPLETE));
    }

    #[test]
    fn battery_states_cycle_and_keep_the_old_switch() {
        assert_eq!([0, 1, -1].map(next_battery_state), [1, -1, 0]);
        assert_eq!(battery_state(None, true), -1);
        assert_eq!(battery_state(None, false), 0);
        assert_eq!(battery_state(Some(1), false), 1);
    }

    #[test]
    fn chart_stacks_gpu_on_cpu() {
        let Chart {
            cpu_area: cpu,
            gpu_area: gpu,
            cpu_line,
            ..
        } = chart(&[(10., 10.), (5., 0.)], 100.);
        assert_eq!(cpu_line, "M 118.0 50.0 L 120.0 75.0 ");
        assert_eq!(
            cpu,
            "M 118.0 50.0 L 120.0 75.0 L 120.0 100.0 L 118.0 100.0 Z"
        );
        assert_eq!(gpu, "M 118.0 0.0 L 120.0 75.0 L 120.0 75.0 L 118.0 50.0 Z");
    }
}
