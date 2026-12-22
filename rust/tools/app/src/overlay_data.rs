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
    /// `_totalPen` 的点线。
    pub total_line: String,
}

/// 图上保留的次数；还没有读数的位置画成 0 W。
pub const HISTORY: usize = 60;

/// `S`：单精度的尺寸乘以缩放，舍去小数。
pub fn scaled(scale: f32, base: i32) -> i32 {
    (base as f32 * scale) as i32
}

/// `textY`：文字离这一行顶部的像素数。`Math.Round` 把一半舍入到偶数。
pub fn text_nudge(scale: f32) -> i32 {
    scale.round_ties_even() as i32
}

/// `DrawBatteryIcon` 的 `fillH`：电量对应的像素数。
pub fn battery_fill(scale: f32, level: i32) -> i32 {
    let body = scaled(scale, 15) - scaled(scale, 2).max(1);
    let inner = body - 2 * scaled(scale, 1).max(1);
    (f64::from(inner * level.clamp(0, 100)) / 100.).round_ties_even() as i32
}

/// 负载条的格子，单位是屏幕像素。
#[derive(Debug, PartialEq)]
pub struct BarCells {
    pub count: i32,
    pub height: i32,
    /// 每格连同一个像素的间隔。
    pub pitch: i32,
    /// 离这一行顶部的距离。
    pub top: i32,
}

/// `PerformPaint` 的 `numCells`：条高大致固定，格子和间隔都是整数个像素。
pub fn bar_cells(scale: f32) -> BarCells {
    const GAP: i32 = 1;
    let height = scaled(scale, 1).max(1);
    let pitch = height + GAP;
    let count = ((scaled(scale, 15) + GAP) / pitch).max(2);
    let bar = count * height + (count - 1) * GAP;
    BarCells {
        count,
        height,
        pitch,
        top: (scaled(scale, 18) - bar) / 2 - scaled(scale, 1),
    }
}

/// 两块叠加面积、它们的上沿和总功耗的点线，坐标范围是 `width` 乘 `height`；
/// 峰值至少按 10 W 计算，与 `DrawStackedChart` 相同。`dot` 是点线的粗细。
pub fn chart(history: &[(f32, f32)], width: f32, height: f32, dot: f32) -> Chart {
    use std::fmt::Write;
    let recent = &history[history.len().saturating_sub(HISTORY)..];
    let mut points = [(0f32, 0f32); HISTORY];
    points[HISTORY - recent.len()..].copy_from_slice(recent);
    let peak = points
        .iter()
        .fold(10f32, |peak, (cpu, gpu)| peak.max(cpu + gpu));
    let line = |top: &dyn Fn(&(f32, f32)) -> f32| -> Vec<(f32, f32)> {
        let step = width / (HISTORY - 1) as f32;
        (points.iter().enumerate())
            .map(|(index, point)| (index as f32 * step, height - top(point) / peak * height))
            .collect()
    };
    let path = |points: &mut dyn Iterator<Item = &(f32, f32)>| {
        let mut path = String::new();
        for (index, (x, y)) in points.enumerate() {
            let command = if index == 0 { 'M' } else { 'L' };
            let _ = write!(path, "{command} {x:.2} {y:.2} ");
        }
        path
    };
    let base = line(&|_| 0.);
    let cpu = line(&|point| point.0);
    let total = line(&|point| point.0 + point.1);
    let area = |top: &[(f32, f32)], bottom: &[(f32, f32)]| {
        path(&mut top.iter().chain(bottom.iter().rev())) + "Z"
    };
    Chart {
        cpu_area: area(&cpu, &base),
        gpu_area: area(&total, &cpu),
        cpu_line: path(&mut cpu.iter()),
        gpu_line: path(&mut total.iter()),
        total_line: dotted(&total, dot),
    }
}

/// `DashStyle.Dot`：点和间隔都与线一样粗，经过折点时不重新开始。
/// Slint 的 `stroke-dash-array` 只接受固定的长度，不能随缩放变化，所以在这里切开。
fn dotted(points: &[(f32, f32)], dot: f32) -> String {
    use std::fmt::Write;
    let mut path = String::new();
    if dot <= 0. {
        return path;
    }
    // 当前这一段（点或间隔）还剩多长。
    let (mut drawn, mut left, mut started) = (true, dot, false);
    for pair in points.windows(2) {
        let ((x, y), (to_x, to_y)) = (pair[0], pair[1]);
        let length = (to_x - x).hypot(to_y - y);
        let at = |along: f32| {
            let part = along / length;
            (x + (to_x - x) * part, y + (to_y - y) * part)
        };
        let mut along = 0.;
        while along < length {
            if drawn && !started {
                let (x, y) = at(along);
                let _ = write!(path, "M {x:.2} {y:.2} ");
                started = true;
            }
            let step = left.min(length - along);
            along += step;
            left -= step;
            if drawn {
                let (x, y) = at(along);
                let _ = write!(path, "L {x:.2} {y:.2} ");
            }
            // 剩下的长度小到加不上去时也算画完，免得停在原处。
            if left <= dot * 0.001 {
                (drawn, left, started) = (!drawn, dot, false);
            } else if step < dot * 0.001 {
                break;
            }
        }
    }
    path
}

/// `FlushSession`：游戏在渲染时每次都交出缓冲区，否则每秒一次。
pub fn flush_due(rate: f64, since_last: i64, frequency: i64) -> bool {
    const MIN_FLUSH_FPS: f64 = 10.;
    rate >= MIN_FLUSH_FPS || since_last >= frequency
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
        let lines = chart(&[(10., 10.), (5., 0.)], 118., 100., 1.5);
        // 还没有读数的位置贴着底边。
        assert!(lines.cpu_line.starts_with("M 0.00 100.00 L 2.00 100.00 "));
        assert!(
            lines
                .cpu_line
                .ends_with("L 114.00 100.00 L 116.00 50.00 L 118.00 75.00 ")
        );
        assert!(lines.gpu_line.ends_with("L 116.00 0.00 L 118.00 75.00 "));
        assert!(lines.cpu_area.ends_with("L 2.00 100.00 L 0.00 100.00 Z"));
        assert!(
            lines
                .gpu_area
                .contains("L 116.00 0.00 L 118.00 75.00 L 118.00 75.00 L 116.00 50.00 ")
        );
        assert_eq!(lines.gpu_line.matches(['M', 'L']).count(), HISTORY);
    }

    #[test]
    fn chart_keeps_the_newest_points_and_a_minimum_peak() {
        let mut history = vec![(500., 0.); 5];
        history.extend([(5., 0.); HISTORY]);
        let lines = chart(&history, 59., 10., 1.);
        assert!(lines.cpu_line.starts_with("M 0.00 5.00 "));
        assert!(lines.cpu_line.ends_with("L 59.00 5.00 "));
    }

    #[test]
    fn total_line_is_dotted_across_corners() {
        assert_eq!(
            dotted(&[(0., 0.), (5., 0.)], 1.),
            "M 0.00 0.00 L 1.00 0.00 M 2.00 0.00 L 3.00 0.00 M 4.00 0.00 L 5.00 0.00 "
        );
        // 第二个点跨过折点，不断开。
        assert_eq!(
            dotted(&[(0., 0.), (5., 0.), (5., 3.)], 2.),
            "M 0.00 0.00 L 2.00 0.00 M 4.00 0.00 L 5.00 0.00 L 5.00 1.00 "
        );
        assert_eq!(dotted(&[(0., 0.), (5., 0.)], 0.), "");
        // 240 个像素的平线，点和间隔各 1.5。
        let flat = chart(&[], 240., 74., 1.5).total_line;
        assert_eq!(flat.matches('M').count(), 80);
    }

    #[test]
    fn bars_use_whole_pixel_cells() {
        // 默认大小：缩放 2，正好十格。
        let cells = |count, height, pitch, top| BarCells {
            count,
            height,
            pitch,
            top,
        };
        assert_eq!(bar_cells(2.), cells(10, 2, 3, 1));
        assert_eq!(bar_cells(1.), cells(8, 1, 2, 0));
        assert_eq!(bar_cells(1.4), cells(11, 1, 2, 1));
        assert_eq!(bar_cells(3.), cells(11, 3, 4, 2));
        assert_eq!(scaled(1.4, 15), 21);
        assert_eq!(scaled(2.2, 8), 17);
    }

    #[test]
    fn sizes_are_cut_in_single_precision() {
        let size = |percent: i32, base| scaled(2. * (percent as f32 / 100.), base);
        assert_eq!(size(130, 90), 233);
        assert_eq!([120, 30, 90].map(|base| size(105, base)), [251, 62, 188]);
        assert_eq!(size(210, 120), 503);
        // 双精度的乘积在这里会少一个像素。
        assert_eq!(
            [120, 30, 90, 5].map(|base| size(90, base)),
            [216, 54, 162, 9]
        );
    }

    #[test]
    fn halves_round_to_even() {
        assert_eq!([2., 2.5, 3., 4.5].map(text_nudge), [2, 2, 3, 4]);
        // 默认大小时里面高 22。
        assert_eq!(
            [0, 75, 100, 120].map(|level| battery_fill(2., level)),
            [0, 16, 22, 22]
        );
        assert_eq!(battery_fill(1., 83), 9);
    }

    #[test]
    fn flushes_follow_the_frame_rate() {
        assert!(flush_due(10., 0, 1000));
        assert!(!flush_due(9.9, 999, 1000));
        assert!(flush_due(0., 1000, 1000));
    }
}
