//! Pure rules of the source's own windows: theme, donate badge and colour dialog.
//! No registry, file or window access.

/// `RForm.IsDarkTheme`. None: follow the Windows colour of applications.
pub fn dark_theme(ui_mode: Option<&str>, system_dark: impl FnOnce() -> bool) -> Option<bool> {
    match ui_mode?.to_lowercase().as_str() {
        "dark" => Some(true),
        "light" => Some(false),
        "windows" => Some(system_dark()),
        _ => None,
    }
}

/// `RForm.flatTheme`.
pub fn flat_theme(theme: Option<&str>) -> bool {
    theme.is_some_and(|theme| theme.to_lowercase() == "flat")
}

/// `SettingsToggle` on ROG Ally: the top of the main window in pixels. The
/// distance leaves room for the taskbar and the on-screen controls.
pub fn ally_top(screen_height: i32, window_height: i32) -> i32 {
    (screen_height - 110 - window_height).max(10)
}

/// `RefreshSensors` with its timer, and `HardwareOverlay._timer`: milliseconds between two
/// readings, 0 for none. The timer of the window keeps its own period, but a reading waits for
/// 2 s, or 6 s when only `sensors_always` asks for it. The overlay always reads each second.
pub fn sensor_interval(timer: i32, visible: bool, always: bool, overlay: bool) -> i32 {
    let throttle = if visible { 2000 } else { 6000 };
    let timer = timer.max(1);
    let window = (throttle + timer - 1) / timer * timer;
    match (visible || always, overlay) {
        (true, true) => window.min(1000),
        (true, false) => window,
        (false, true) => 1000,
        (false, false) => 0,
    }
}

/// Number of starts and the last click on the donate button; -1 is never.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Donate {
    pub starts: i32,
    pub click: i32,
    pub dismissed: bool,
}

impl Donate {
    fn badge_at(self, starts: i32) -> i32 {
        let from = if self.click < 20 {
            20
        } else {
            self.click.saturating_add(50)
        };
        if starts < from {
            0
        } else {
            (starts.saturating_sub(self.click) / 50).clamp(1, 5)
        }
    }

    /// The number on the button and the number it grows from; equal when it does not move.
    pub fn badge(self) -> (i32, i32) {
        if self.dismissed {
            return (0, 0);
        }
        let badge = self.badge_at(self.starts);
        (badge, self.badge_at(self.starts - 1).min(badge))
    }
}

pub const CUSTOM_COLORS: usize = 14;
const WHITE: i32 = 0xff_ffff;

/// COLORREF (0x00BBGGRR) to 0xRRGGBB and back.
const fn swap(color: i32) -> i32 {
    ((color & 0xff) << 16) | (color & 0xff00) | ((color >> 16) & 0xff)
}

/// `aura_color_custom`: decimal COLORREF values joined with "-". Bad items are skipped.
pub fn parse_custom_colors(text: Option<&str>) -> [i32; CUSTOM_COLORS] {
    let mut colors = [WHITE; CUSTOM_COLORS];
    let values = text.unwrap_or_default().split('-');
    let values = values.filter_map(|value| value.trim().parse::<i32>().ok());
    for (slot, value) in colors.iter_mut().zip(values) {
        *slot = swap(value);
    }
    colors
}

pub fn format_custom_colors(colors: &[i32; CUSTOM_COLORS]) -> String {
    let values: Vec<_> = colors
        .iter()
        .map(|color| swap(*color).to_string())
        .collect();
    values.join("-")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_mode_decides_before_windows() {
        assert_eq!(dark_theme(None, || true), None);
        assert_eq!(dark_theme(Some("Dark"), || false), Some(true));
        assert_eq!(dark_theme(Some("LIGHT"), || true), Some(false));
        assert_eq!(dark_theme(Some("windows"), || true), Some(true));
        assert_eq!(dark_theme(Some("windows"), || false), Some(false));
        assert_eq!(dark_theme(Some("other"), || true), None);
        assert!(flat_theme(Some("Flat")));
        assert!(!flat_theme(None));
    }

    #[test]
    fn the_ally_window_keeps_its_distance_from_the_edges() {
        assert_eq!(ally_top(1080, 800), 170);
        assert_eq!(ally_top(1080, 1000), 10);
    }

    #[test]
    fn sensors_follow_the_throttle_and_the_overlay() {
        for (timer, visible, always, overlay, wait) in [
            (1000, true, false, false, 2000),
            (1000, true, true, false, 2000),
            (1000, false, true, false, 6000),
            (1000, false, false, false, 0),
            (1000, false, false, true, 1000),
            (1000, true, false, true, 1000),
            (1500, true, false, false, 3000),
            (5000, true, false, false, 5000),
            (5000, true, false, true, 1000),
            (500, true, false, true, 1000),
            (300, true, false, false, 2100),
        ] {
            let found = sensor_interval(timer, visible, always, overlay);
            assert_eq!(found, wait, "{timer} {visible} {always} {overlay}");
        }
    }

    #[test]
    fn the_badge_starts_at_twenty_and_waits_fifty_starts_after_a_click() {
        let donate = |starts, click| Donate {
            starts,
            click,
            dismissed: false,
        };
        assert_eq!(donate(19, -1).badge(), (0, 0));
        assert_eq!(donate(20, -1).badge(), (1, 0));
        assert_eq!(donate(21, -1).badge(), (1, 1));
        assert_eq!(donate(99, -1).badge(), (2, 1));
        assert_eq!(donate(1000, -1).badge(), (5, 5));
        assert_eq!(donate(99, 50).badge(), (0, 0));
        assert_eq!(donate(100, 50).badge(), (1, 0));
        let dismissed = Donate {
            dismissed: true,
            ..donate(1000, -1)
        };
        assert_eq!(dismissed.badge(), (0, 0));
    }

    #[test]
    fn custom_colors_keep_the_source_format() {
        let colors = parse_custom_colors(Some("255-x-16711680"));
        assert_eq!(colors[..3], [0xff_0000, 0x00_00ff, WHITE]);
        assert_eq!(parse_custom_colors(None), [WHITE; CUSTOM_COLORS]);
        let text = format_custom_colors(&colors);
        assert!(text.starts_with("255-16711680-16777215-"));
        assert_eq!(parse_custom_colors(Some(&text)), colors);
        let long = vec!["1"; 20].join("-");
        assert_eq!(parse_custom_colors(Some(&long)), [0x01_0000; CUSTOM_COLORS]);
    }
}
