//! 游戏浮层窗口（`HardwareOverlay`）：不取得焦点、默认让鼠标穿过。
//!
//! Slint 的软件渲染不会把透明度交给 Windows，所以每次更新后取一张带透明度的画面，用
//! `UpdateLayeredWindow` 显示，与源码的分层窗口相同；系统不接受时整个窗口用同一个不透明度。

use crate::app::handle;
use crate::app::ui::{Grid, Overlay as Window, OverlayBlocks, OverlayRow};
use crate::control::Control;
use crate::fps::FpsMonitor;
use crate::overlay_data::{
    HISTORY, bar_cells, battery_fill, battery_state, chart, is_desktop_program, scaled, text_nudge,
};
use crate::prefs::Overlay as Prefs;
use crate::services::process_name;
use crate::snapshot::{GpuReading, Snapshot};
use crate::windows_settings::{battery_percent, on_ac_power};
use slint::{Color, ComponentHandle, PhysicalPosition};
use std::ptr::{null, null_mut};
use std::sync::mpsc::Receiver;
use windows_sys::Win32::Foundation::{HWND, LPARAM, POINT, RECT, SIZE};
use windows_sys::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject,
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST,
    MONITOR_DEFAULTTOPRIMARY, MONITORINFOEXW, MonitorFromPoint, MonitorFromWindow, SelectObject,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_MENU, VK_SHIFT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetCursorPos, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect,
    GetWindowThreadProcessId, HWND_TOPMOST, LWA_ALPHA, MONITORINFOF_PRIMARY, SW_HIDE,
    SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetForegroundWindow,
    SetLayeredWindowAttributes, SetWindowLongPtrW, SetWindowPos, ShowWindow, ULW_ALPHA,
    UpdateLayeredWindow, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
};

/// `MinGameFps`、`_gameTicks`：连续两次达到这个帧率才算游戏。
const GAME_FPS: i32 = 6;
const GAME_TICKS: u32 = 2;
/// `BaseScale`：不随 Windows 缩放变化。
const BASE_SCALE: f32 = 2.0;
const EDGE: i32 = 5;
/// `DragMinAlpha`：拖动时背景不能太透明，否则鼠标会落到后面的窗口上。
const DRAG_ALPHA: i32 = 110;
/// 系统不接受逐像素透明时，整个窗口的不透明度。
const WHOLE_ALPHA: u8 = 216;
/// `DefaultCpuColor`、`DefaultGpuColor` 和 `overlay_alpha` 的默认值。
pub const CPU_COLOR: i32 = 0x3C_DC_FF;
pub const GPU_COLOR: i32 = 0x00_FF_50;
pub const ALPHA: i32 = 128;

/// 保存在 `Control` 里、键名与 G-Helper 相同的浮层设置。
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    /// 背景的不透明度，0 至 255。
    pub alpha: i32,
    pub cpu: i32,
    pub gpu: i32,
    /// `BatteryState`。
    pub battery: i32,
    /// 所在屏幕的设备名；主屏为空。
    screen: String,
    ally: bool,
    /// 需要帧率：显示帧率，或者只在游戏中显示。
    frames: bool,
}

pub fn battery_key(mode: i32) -> String {
    format!("overlay_show_battery_{mode}")
}

impl Look {
    pub fn load(control: &Control, prefs: &Prefs) -> Self {
        let color = |key: &str, default: i32| {
            (control.text(key))
                .and_then(|text| i32::from_str_radix(text.trim_start_matches('#'), 16).ok())
                .filter(|color| (0..=0xFF_FF_FF).contains(color))
                .unwrap_or(default)
        };
        Self {
            alpha: (control.option("overlay_alpha"))
                .unwrap_or(ALPHA)
                .clamp(0, 255),
            cpu: color("overlay_color_cpu", CPU_COLOR),
            gpu: color("overlay_color_gpu", GPU_COLOR),
            battery: battery_state(
                control.option(&battery_key(prefs.mode)),
                prefs.shows("battery"),
            ),
            screen: control.text("overlay_screen").unwrap_or_default(),
            ally: control.model.is_ally(),
            frames: prefs.shows("fps") || prefs.games_only,
        }
    }
}

pub struct GameOverlay {
    pub window: Window,
    fps: Option<FpsMonitor>,
    /// 已经试过一次；没有管理员权限时不再重试。
    fps_tried: bool,
    /// 功耗图的读数；浮层关掉时由 `Core` 保管，再打开时接着画。
    pub history: Vec<(f32, f32)>,
    /// `_currentFps`。
    rate: i32,
    names: (String, String),
    /// `overlay_exclude`：另外当作桌面程序的名称。
    excluded: Vec<String>,
    foreground: u32,
    desktop: bool,
    /// “只在游戏中显示”认定的游戏进程。
    game: u32,
    ticks: u32,
    styled: bool,
    /// 逐像素透明不可用，已经改用整个窗口的不透明度。
    whole: bool,
    /// 上次交给 Windows 的画面大小。
    presented: (u32, u32),
    pub hidden: bool,
    movable: bool,
    drag_key: bool,
}

impl GameOverlay {
    /// 需要在界面线程上建立。
    pub fn new(names: (String, String), exclude: &str, games_only: bool) -> Result<Self, String> {
        let window = Window::new().map_err(|error| error.to_string())?;
        window
            .global::<Grid>()
            .on_scaled(|base, scale| scaled(scale, base));
        let previous = unsafe { GetForegroundWindow() };
        window.show().map_err(|error| error.to_string())?;
        unsafe { SetForegroundWindow(previous) };
        // 只在游戏中显示时，先藏着等认出游戏。
        let hidden = games_only
            && handle(window.window()).is_some_and(|handle| {
                unsafe { ShowWindow(handle, SW_HIDE) };
                true
            });
        Ok(Self {
            window,
            excluded: exclude
                .split(',')
                .map(|name| name.trim().to_lowercase())
                .filter(|name| !name.is_empty())
                .collect(),
            fps: None,
            fps_tried: false,
            history: Vec::new(),
            rate: 0,
            names,
            foreground: 0,
            desktop: false,
            game: 0,
            ticks: 0,
            styled: false,
            whole: false,
            presented: (0, 0),
            hidden,
            movable: false,
            drag_key: false,
        })
    }

    fn handle(&self) -> Option<HWND> {
        handle(self.window.window())
    }

    /// 帧率的线程结束时断开。
    pub fn tracing(&mut self) -> Option<Receiver<()>> {
        self.fps.as_mut().and_then(|fps| fps.ended.take())
    }

    /// `EnsureFpsMonitor`：需要帧率时才订阅，之后一直用到浮层关闭。没有管理员权限时没有帧率。
    fn ensure_fps(&mut self, look: &Look) {
        if look.frames && !self.fps_tried {
            self.fps_tried = true;
            self.fps = FpsMonitor::start()
                .inspect_err(|error| eprintln!("overlay frame rate: {error}"))
                .ok();
        }
    }

    fn style(&mut self, handle: HWND) {
        unsafe {
            let style = GetWindowLongPtrW(handle, GWL_EXSTYLE);
            let fixed = (WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW) as isize;
            let through = WS_EX_TRANSPARENT as isize;
            let wanted = (style | fixed) & !through | if self.movable { 0 } else { through };
            if style != wanted || !self.styled {
                SetWindowLongPtrW(handle, GWL_EXSTYLE, wanted);
                self.styled = true;
            }
        }
    }

    /// 把当前画面连同透明度交给 Windows。
    fn present(&mut self, handle: HWND, look: &Look) {
        let least = if self.movable { DRAG_ALPHA } else { 0 };
        let alpha = if self.whole {
            255
        } else {
            look.alpha.max(least)
        };
        self.window.set_back_alpha(alpha as f32 / 255.);
        if self.whole {
            return;
        }
        let done = picture(self.window.window()).is_some_and(|(pixels, size)| {
            self.presented = size;
            unsafe { show_pixels(handle, &pixels, size, None, 255) }
        });
        if !done {
            crate::journal::write("overlay: per-pixel transparency is unavailable");
            self.whole = true;
            self.window.set_back_alpha(1.);
            unsafe {
                // 用过 `UpdateLayeredWindow` 之后要重新设置分层样式。
                let style = GetWindowLongPtrW(handle, GWL_EXSTYLE);
                SetWindowLongPtrW(handle, GWL_EXSTYLE, style & !(WS_EX_LAYERED as isize));
                SetWindowLongPtrW(handle, GWL_EXSTYLE, style | WS_EX_LAYERED as isize);
                SetLayeredWindowAttributes(handle, 0, WHOLE_ALPHA, LWA_ALPHA);
            }
            self.window.window().request_redraw();
        }
    }

    /// `SetDragKey`：Ally 的背键按着时可以拖动。
    pub fn set_drag_key(&mut self, down: bool, look: &Look) {
        if down && self.hidden {
            return;
        }
        self.drag_key = down;
        self.poll_keys(look);
    }

    /// 按着 Ctrl+Shift+Alt 且鼠标在浮层上时可以操作，免得挡住游戏里的点击。
    pub fn poll_keys(&mut self, look: &Look) {
        self.ensure_fps(look);
        let Some(handle) = self.handle() else { return };
        let down = |key: u16| unsafe { GetAsyncKeyState(i32::from(key)) } < 0;
        let (mut cursor, mut area) = (POINT::default(), RECT::default());
        unsafe {
            GetCursorPos(&mut cursor);
            GetWindowRect(handle, &mut area);
        }
        let over = (area.left..area.right).contains(&cursor.x)
            && (area.top..area.bottom).contains(&cursor.y);
        let movable = self.drag_key || over && down(VK_CONTROL) && down(VK_SHIFT) && down(VK_MENU);
        if movable != self.movable || !self.styled {
            self.movable = movable;
            self.window.set_movable(movable);
            self.style(handle);
            self.present(handle, look);
        }
        // 显示项变了以后，窗口要到下一轮事件才换大小。
        let size = self.window.window().size();
        if !self.hidden && !self.whole && (size.width, size.height) != self.presented {
            self.present(handle, look);
        }
    }

    /// `Tick`：每秒一次。
    pub fn tick(&mut self, prefs: &Prefs, look: &Look, snapshot: Option<&Snapshot>) {
        self.rate = self.frame_rate();
        let Some(handle) = self.handle() else { return };
        self.follow_game(handle, prefs);
        if let Some(snapshot) = snapshot.filter(|_| !self.hidden) {
            self.record(snapshot);
        }
        self.refresh(prefs, look, snapshot);
    }

    /// `RefreshSettings`、`ApplyScale`：只按现有的读数重画，不往图里加读数。
    pub fn refresh(&mut self, prefs: &Prefs, look: &Look, snapshot: Option<&Snapshot>) {
        let Some(handle) = self.handle() else { return };
        self.style(handle);
        if self.hidden {
            return;
        }
        let Some(snapshot) = snapshot else { return };
        self.fill(prefs, look, snapshot);
        self.present(handle, look);
        self.settle(handle, prefs, look);
    }

    /// 前台程序的帧率。前台是浮层自己或本应用时保持原来的目标。
    fn frame_rate(&mut self) -> i32 {
        let mut process = 0;
        unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut process) };
        let Some(fps) = &self.fps else { return 0 };
        if process != 0 && process != std::process::id() && process != self.foreground {
            self.foreground = process;
            self.desktop = process_name(process).is_some_and(|name| {
                is_desktop_program(&name) || self.excluded.contains(&name.to_lowercase())
            });
            fps.watch(if self.desktop { 0 } else { process });
            return 0;
        }
        fps.sample()
    }

    /// `UpdateGameVisibility`。
    fn follow_game(&mut self, handle: HWND, prefs: &Prefs) {
        self.ticks = if self.rate >= GAME_FPS && !self.desktop {
            self.ticks + 1
        } else {
            0
        };
        if self.ticks >= GAME_TICKS {
            self.game = self.foreground;
        }
        let hidden = prefs.games_only && (self.game == 0 || self.game != self.foreground);
        self.set_hidden(handle, hidden);
    }

    fn set_hidden(&mut self, handle: HWND, hidden: bool) {
        if hidden != self.hidden {
            self.hidden = hidden;
            unsafe { ShowWindow(handle, if hidden { SW_HIDE } else { SW_SHOWNOACTIVATE }) };
        }
    }

    /// `OnForegroundChanged`：换到别的程序时立刻隐藏，回到认定的游戏时立刻显示。
    pub fn foreground_changed(&mut self, prefs: &Prefs, process: u32) {
        if prefs.games_only
            && process != 0
            && process != std::process::id()
            && let Some(handle) = self.handle()
        {
            self.set_hidden(handle, self.game == 0 || process != self.game);
        }
    }

    /// 往功耗图里加一次读数。
    fn record(&mut self, snapshot: &Snapshot) {
        let sensors = &snapshot.sensors;
        let active = snapshot.gpu_temperature().is_some();
        let gpu = sensors.gpu.power_w.filter(|_| active);
        self.history.push((
            sensors.cpu_power.unwrap_or_default().max(0.) as f32,
            gpu.unwrap_or_default().max(0.) as f32,
        ));
        if self.history.len() > HISTORY {
            self.history.remove(0);
        }
    }

    fn fill(&mut self, prefs: &Prefs, look: &Look, snapshot: &Snapshot) {
        let sensors = &snapshot.sensors;
        // `gpuActive`：读不到显卡温度时，除功耗数字外的读数也不显示。
        let active = snapshot.gpu_temperature().is_some();
        let gpu = if active {
            sensors.gpu
        } else {
            GpuReading::default()
        };
        let temp = |name: &str, value: Option<i32>| {
            let value = value.filter(|value| *value > 0);
            value.map_or_else(
                || format!("{name}: -- "),
                |value| format!("{name}:{value:>3}°"),
            )
        };
        let fan = |raw: Option<i32>| {
            raw.filter(|raw| *raw >= 0)
                .map(|raw| (raw * 100).to_string())
                .unwrap_or_default()
        };
        let watts = |value: Option<f64>| value.map(|value| format!("{value:.1}W"));
        let clock = |value: Option<i32>| value.map(|value| format!("{value}MHz"));
        let gigabytes = |mib: u64| format!("{:.1}GB", mib as f64 / 1024.);
        let memory = active.then(|| gpu.vram_mib.unwrap_or_default());

        let window = &self.window;
        // `GetScale`：一个基准单位有几个屏幕像素。`factor` 是 Windows 的缩放。
        let scale = BASE_SCALE * (prefs.size as f32 / 100.);
        let factor = window.window().scale_factor();
        window.set_scale(scale);
        window.set_pixel(1. / factor);
        window.set_text_nudge(text_nudge(scale));
        let cells = bar_cells(scale);
        window.set_bar_cells(cells.count);
        window.set_cell_height(cells.height);
        window.set_cell_pitch(cells.pitch);
        window.set_bar_top(cells.top);
        let height = if prefs.shows("one-line") {
            scaled(scale, 18)
        } else {
            scaled(scale, 18) * 2 + scaled(scale, 1)
        };
        let lines = chart(
            &self.history,
            scaled(scale, 120) as f32 / factor,
            height as f32 / factor,
            scale * 0.75 / factor,
        );
        window.set_cpu_area(lines.cpu_area.into());
        window.set_gpu_area(lines.gpu_area.into());
        window.set_cpu_line(lines.cpu_line.into());
        window.set_gpu_line(lines.gpu_line.into());
        window.set_total_line(lines.total_line.into());
        let paint = |color: i32| {
            let [_, red, green, blue] = color.to_be_bytes();
            (
                Color::from_rgb_u8(red, green, blue),
                Color::from_argb_u8(128, red / 3, green / 3, blue / 3),
            )
        };
        let (color, fill) = paint(look.cpu);
        window.set_cpu_color(color);
        window.set_cpu_fill(fill);
        let (color, fill) = paint(look.gpu);
        window.set_gpu_color(color);
        window.set_gpu_fill(fill);
        window.set_fps(if self.rate > 0 {
            self.rate.to_string().into()
        } else {
            "--".into()
        });
        // `Tick`：打开时还没有显卡名称，找到后补上。
        if self.names.1.is_empty() {
            self.names.1 = crate::overlay_data::short_gpu_name(&snapshot.gpu_name);
        }
        window.set_gpu(OverlayRow {
            name: self.names.1.as_str().into(),
            temp: temp("GPU", snapshot.gpu_temperature()).into(),
            fan: fan(sensors.gpu_fan).into(),
            power: watts(sensors.gpu.power_w).unwrap_or_default().into(),
            usage: if active {
                gpu.usage_percent.unwrap_or(0)
            } else {
                -1
            },
            clock: clock(gpu.clock_mhz).unwrap_or_default().into(),
            memory: memory
                .map(|memory| gigabytes(memory.0.max(0) as u64))
                .unwrap_or_default()
                .into(),
            memory_usage: memory.map_or(0, |memory| {
                (memory.0 * 100 / memory.1.max(1)).clamp(0, 100) as i32
            }),
        });
        window.set_cpu(OverlayRow {
            name: self.names.0.as_str().into(),
            temp: temp("CPU", sensors.cpu_temperature).into(),
            fan: fan(sensors.cpu_fan).into(),
            power: watts(sensors.cpu_power.filter(|watts| *watts > 0.))
                .unwrap_or_default()
                .into(),
            usage: sensors.cpu_usage.map_or(-1, i32::from),
            clock: clock(sensors.cpu_clock).unwrap_or_default().into(),
            memory: sensors
                .ram
                .map(|ram| gigabytes(ram.used_mib))
                .unwrap_or_default()
                .into(),
            memory_usage: sensors.ram.map_or(0, |ram| ram.percent as i32),
        });
        let level = i32::from(battery_percent().unwrap_or_default());
        let rate = sensors.battery.map_or(0, |battery| battery.rate_mw);
        window.set_battery_level(if level > 0 {
            format!("{level}%").into()
        } else {
            "--".into()
        });
        window.set_battery_fill(battery_fill(scale, level));
        window.set_battery_charging(rate > 0);
        window.set_battery_rate(if rate == 0 {
            slint::SharedString::default()
        } else {
            format!("{:+.1}", f64::from(rate) / 1000.).into()
        });
        window.set_show(OverlayBlocks {
            fps: prefs.shows("fps"),
            temp: prefs.shows("temp"),
            fans: prefs.shows("fans"),
            chart: prefs.shows("chart"),
            power: prefs.shows("power"),
            usage: prefs.shows("usage"),
            clocks: prefs.shows("clocks"),
            memory: prefs.shows("memory"),
            names: prefs.shows("names"),
            one_line: prefs.shows("one-line"),
            battery: look.battery != 0
                && (look.ally || look.battery == 1 || on_ac_power() != Some(true)),
        });
    }

    /// 留在最上层，并在内容宽度改变后仍贴着原来的角。
    fn settle(&self, handle: HWND, prefs: &Prefs, look: &Look) {
        unsafe {
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
            SetWindowPos(handle, HWND_TOPMOST, 0, 0, 0, 0, flags);
        }
        if self.movable {
            return;
        }
        let mut area = RECT::default();
        if unsafe { GetWindowRect(handle, &mut area) } == 0 {
            return;
        }
        let Some(info) = target_screen(&look.screen) else {
            return;
        };
        let screen = info.monitorInfo.rcMonitor;
        let (width, height) = (area.right - area.left, area.bottom - area.top);
        let (corner, x, y) = prefs.place;
        let left = if corner & 1 == 0 {
            screen.left + x
        } else {
            screen.right - width - x
        };
        let top = if corner & 2 == 0 {
            screen.top + y
        } else {
            screen.bottom - height - y
        };
        let left = left
            .min(screen.right - width - EDGE)
            .max(screen.left + EDGE);
        let top = top
            .min(screen.bottom - height - EDGE)
            .max(screen.top + EDGE);
        if (left, top) != (area.left, area.top) {
            self.window
                .window()
                .set_position(PhysicalPosition::new(left, top));
        }
    }

    /// `SavePosition`：离哪个角近就记哪个角，再加所在屏幕的设备名（主屏为空）。
    pub fn place(&self) -> Option<((i32, i32, i32), String)> {
        let handle = self.handle()?;
        let mut area = RECT::default();
        let monitor = unsafe {
            if GetWindowRect(handle, &mut area) == 0 {
                return None;
            }
            MonitorFromWindow(handle, MONITOR_DEFAULTTONEAREST)
        };
        let info = screen_info(monitor)?;
        let screen = info.monitorInfo.rcMonitor;
        let right = area.left + area.right > screen.left + screen.right;
        let bottom = area.top + area.bottom > screen.top + screen.bottom;
        let place = (
            i32::from(right) | i32::from(bottom) << 1,
            if right {
                screen.right - area.right
            } else {
                area.left - screen.left
            },
            if bottom {
                screen.bottom - area.bottom
            } else {
                area.top - screen.top
            },
        );
        let primary = info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0;
        let name = if primary {
            String::new()
        } else {
            device_name(&info)
        };
        Some((place, name))
    }
}

fn screen_info(monitor: HMONITOR) -> Option<MONITORINFOEXW> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    let read = unsafe { GetMonitorInfoW(monitor, (&raw mut info).cast()) } != 0;
    read.then_some(info)
}

fn device_name(info: &MONITORINFOEXW) -> String {
    let name = &info.szDevice;
    let end = name.iter().position(|unit| *unit == 0);
    String::from_utf16_lossy(&name[..end.unwrap_or(name.len())])
}

/// `TargetScreen`：记住的屏幕；已经拔掉或没有记过时用主屏。
fn target_screen(name: &str) -> Option<MONITORINFOEXW> {
    unsafe extern "system" fn collect(
        monitor: HMONITOR,
        _: HDC,
        _: *mut RECT,
        list: LPARAM,
    ) -> i32 {
        // SAFETY: `list` 指向下面的 Vec，枚举在返回之前结束。
        unsafe { (*(list as *mut Vec<HMONITOR>)).push(monitor) };
        1
    }
    let mut monitors: Vec<HMONITOR> = Vec::new();
    if !name.is_empty() {
        let list = (&raw mut monitors) as LPARAM;
        unsafe { EnumDisplayMonitors(null_mut(), null(), Some(collect), list) };
    }
    (monitors.into_iter())
        .filter_map(screen_info)
        .find(|info| device_name(info) == name)
        .or_else(|| {
            screen_info(unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) })
        })
}

/// 窗口现在的画面：预乘过透明度的 BGRA，以及大小。
pub fn picture(window: &slint::Window) -> Option<(Vec<u32>, (u32, u32))> {
    let image = window.take_snapshot().ok()?;
    let pixels = (image.as_slice().iter())
        .map(|pixel| {
            let premultiplied = |value: u8| (u32::from(value) * u32::from(pixel.a) + 127) / 255;
            u32::from(pixel.a) << 24
                | premultiplied(pixel.r) << 16
                | premultiplied(pixel.g) << 8
                | premultiplied(pixel.b)
        })
        .collect();
    Some((pixels, (image.width(), image.height())))
}

/// 用一张预乘过透明度的 BGRA 画面更新分层窗口。
/// `position` 为 None 时留在原来的位置；`alpha` 再乘到整个画面上。
pub unsafe fn show_pixels(
    handle: HWND,
    pixels: &[u32],
    (width, height): (u32, u32),
    position: Option<POINT>,
    alpha: u8,
) -> bool {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            // 负数表示从上往下存。
            biHeight: -(height as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    };
    unsafe {
        let memory = CreateCompatibleDC(null_mut());
        if memory.is_null() {
            return false;
        }
        let mut bits = null_mut();
        let bitmap = CreateDIBSection(memory, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        let mut done = false;
        if !bitmap.is_null() && !bits.is_null() {
            std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast(), pixels.len());
            let previous = SelectObject(memory, bitmap);
            let size = SIZE {
                cx: width as i32,
                cy: height as i32,
            };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: alpha,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            done = UpdateLayeredWindow(
                handle,
                null_mut(),
                position.as_ref().map_or(null(), std::ptr::from_ref),
                &size,
                memory,
                &POINT::default(),
                0,
                &blend,
                ULW_ALPHA,
            ) != 0;
            SelectObject(memory, previous);
        }
        if !bitmap.is_null() {
            DeleteObject(bitmap);
        }
        DeleteDC(memory);
        done
    }
}
