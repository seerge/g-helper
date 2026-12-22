//! 游戏浮层窗口（`HardwareOverlay`）：不取得焦点、默认让鼠标穿过。
//!
//! 与源码不同：源码用逐像素透明的分层窗口，这里整个窗口用同一个不透明度。

use crate::app::handle;
use crate::app::ui::{Overlay as Window, OverlayBlocks, OverlayRow};
use crate::fps::FpsMonitor;
use crate::overlay_data::{chart, is_desktop_program};
use crate::prefs::Overlay as Prefs;
use crate::services::process_name;
use crate::snapshot::Snapshot;
use slint::{ComponentHandle, PhysicalPosition};
use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, MONITORINFO,
    MonitorFromPoint, MonitorFromWindow,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_MENU, VK_SHIFT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetCursorPos, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect,
    GetWindowThreadProcessId, HWND_TOPMOST, LWA_ALPHA, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SetForegroundWindow, SetLayeredWindowAttributes, SetWindowLongPtrW,
    SetWindowPos, ShowWindow, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
};

const HISTORY: usize = 60;
/// `MinGameFps`、`_gameTicks`：连续两次达到这个帧率才算游戏。
const GAME_FPS: i32 = 6;
const GAME_TICKS: u32 = 2;
/// `BaseScale`：不随 Windows 缩放变化。
const BASE_SCALE: f32 = 2.0;
const EDGE: i32 = 5;

pub struct GameOverlay {
    pub window: Window,
    fps: Option<FpsMonitor>,
    history: Vec<(f32, f32)>,
    names: (String, String),
    foreground: u32,
    desktop: bool,
    /// “只在游戏中显示”认定的游戏进程。
    game: u32,
    ticks: u32,
    styled: bool,
    pub hidden: bool,
    movable: bool,
    drag_key: bool,
}

impl GameOverlay {
    /// 需要在界面线程上建立。没有管理员权限时没有帧率。
    pub fn new(names: (String, String)) -> Result<Self, String> {
        let window = Window::new().map_err(|error| error.to_string())?;
        let fps = FpsMonitor::start()
            .inspect_err(|error| eprintln!("overlay frame rate: {error}"))
            .ok();
        let previous = unsafe { GetForegroundWindow() };
        window.show().map_err(|error| error.to_string())?;
        unsafe { SetForegroundWindow(previous) };
        Ok(Self {
            window,
            fps,
            history: Vec::new(),
            names,
            foreground: 0,
            desktop: false,
            game: 0,
            ticks: 0,
            styled: false,
            hidden: false,
            movable: false,
            drag_key: false,
        })
    }

    fn handle(&self) -> Option<HWND> {
        handle(self.window.window())
    }

    fn style(&mut self, handle: HWND, prefs: &Prefs) {
        unsafe {
            let style = GetWindowLongPtrW(handle, GWL_EXSTYLE);
            let fixed = (WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW) as isize;
            let through = WS_EX_TRANSPARENT as isize;
            let wanted = (style | fixed) & !through | if self.movable { 0 } else { through };
            if style != wanted || !self.styled {
                SetWindowLongPtrW(handle, GWL_EXSTYLE, wanted);
                self.styled = true;
            }
            let alpha = (prefs.opacity.clamp(20, 100) * 255 / 100) as u8;
            SetLayeredWindowAttributes(handle, 0, alpha, LWA_ALPHA);
        }
    }

    /// `SetDragKey`：Ally 的背键按着时可以拖动。
    pub fn set_drag_key(&mut self, down: bool, prefs: &Prefs) {
        if down && self.hidden {
            return;
        }
        self.drag_key = down;
        self.poll_keys(prefs);
    }

    /// 按着 Ctrl+Shift+Alt 且鼠标在浮层上时可以操作，免得挡住游戏里的点击。
    pub fn poll_keys(&mut self, prefs: &Prefs) {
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
            self.style(handle, prefs);
        }
    }

    pub fn tick(&mut self, prefs: &Prefs, snapshot: Option<&Snapshot>) {
        let rate = self.frame_rate();
        let Some(handle) = self.handle() else { return };
        self.style(handle, prefs);
        self.follow_game(handle, prefs, rate);
        if self.hidden {
            return;
        }
        let Some(snapshot) = snapshot else { return };
        self.fill(prefs, snapshot, rate);
        self.settle(handle, prefs);
    }

    /// 前台程序的帧率。前台是浮层自己或本应用时保持原来的目标。
    fn frame_rate(&mut self) -> i32 {
        let mut process = 0;
        unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut process) };
        let Some(fps) = &self.fps else { return 0 };
        if process != 0 && process != std::process::id() && process != self.foreground {
            self.foreground = process;
            self.desktop = process_name(process).is_some_and(|name| is_desktop_program(&name));
            fps.watch(if self.desktop { 0 } else { process });
            return 0;
        }
        fps.sample()
    }

    /// `UpdateGameVisibility`。
    fn follow_game(&mut self, handle: HWND, prefs: &Prefs, rate: i32) {
        self.ticks = if rate >= GAME_FPS && !self.desktop {
            self.ticks + 1
        } else {
            0
        };
        if self.ticks >= GAME_TICKS {
            self.game = self.foreground;
        }
        let hidden = prefs.games_only && (self.game == 0 || self.game != self.foreground);
        if hidden != self.hidden {
            self.hidden = hidden;
            unsafe { ShowWindow(handle, if hidden { SW_HIDE } else { SW_SHOWNOACTIVATE }) };
        }
    }

    fn fill(&mut self, prefs: &Prefs, snapshot: &Snapshot, rate: i32) {
        let sensors = &snapshot.sensors;
        // 独显休眠或关闭时读不到温度，其余读数也不显示。
        let nvidia = sensors
            .nvidia
            .filter(|_| snapshot.gpu_temperature().is_some());
        let temp = |name: &str, value: Option<i32>| {
            let value = value.filter(|value| *value > 0);
            value.map_or_else(
                || format!("{name}: -- "),
                |value| format!("{name}:{value:>3}°"),
            )
        };
        let fan = |raw: Option<i32>| {
            raw.filter(|raw| *raw >= 0)
                .map(|raw| format!("{}RPM", raw * 100))
                .unwrap_or_default()
        };
        let watts = |value: Option<f64>| value.map(|value| format!("{value:.1}W"));
        let clock = |value: Option<i32>| value.map(|value| format!("{value}MHz"));
        let gigabytes = |mib: u64| format!("{:.1}GB", mib as f64 / 1024.);
        let gpu_power = nvidia.and_then(|gpu| gpu.power_w);
        let memory = nvidia.and_then(|gpu| gpu.vram_mib);

        self.history.push((
            sensors.cpu_power.unwrap_or_default().max(0.) as f32,
            gpu_power.unwrap_or_default().max(0.),
        ));
        if self.history.len() > HISTORY {
            self.history.remove(0);
        }
        let window = &self.window;
        let (cpu, gpu) = chart(
            &self.history,
            if prefs.shows("one-line") { 18. } else { 37. },
        );
        window.set_cpu_area(cpu.into());
        window.set_gpu_area(gpu.into());
        window.set_fps(if rate > 0 {
            rate.to_string().into()
        } else {
            "--".into()
        });
        window.set_gpu(OverlayRow {
            name: self.names.1.as_str().into(),
            temp: temp("GPU", snapshot.gpu_temperature()).into(),
            fan: fan(sensors.gpu_fan).into(),
            power: watts(gpu_power.map(f64::from)).unwrap_or_default().into(),
            usage: nvidia.map_or(-1, |gpu| gpu.usage_percent.unwrap_or(0)),
            clock: clock(nvidia.and_then(|gpu| gpu.clock_mhz))
                .unwrap_or_default()
                .into(),
            memory: memory
                .map(|memory| gigabytes(memory.0.max(0) as u64))
                .unwrap_or_default()
                .into(),
            memory_usage: memory.map_or(0, |memory| (memory.0 * 100 / memory.1.max(1)) as i32),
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
        let battery = sensors.battery.filter(|battery| !battery.ac_online);
        window.set_battery_level(
            format!("{:.0}%", snapshot.charge_percent().unwrap_or_default()).into(),
        );
        window.set_battery_rate(
            battery
                .filter(|battery| battery.rate_mw != 0)
                .map(|battery| format!("{:+.1}W", f64::from(battery.rate_mw) / 1000.))
                .unwrap_or_default()
                .into(),
        );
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
            battery: prefs.shows("battery") && battery.is_some(),
        });
        let scale = window.window().scale_factor();
        window.set_unit(BASE_SCALE * prefs.size as f32 / 100. / scale);
    }

    /// 留在最上层，并在内容宽度改变后仍贴着原来的角。
    fn settle(&self, handle: HWND, prefs: &Prefs) {
        unsafe {
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
            SetWindowPos(handle, HWND_TOPMOST, 0, 0, 0, 0, flags);
        }
        if self.movable {
            return;
        }
        let Some((screen, area)) = (unsafe { screen_and_area(handle) }) else {
            return;
        };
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

    /// `SavePosition`：离哪个角近就记哪个角。
    pub fn place(&self) -> Option<(i32, i32, i32)> {
        let (screen, area) = unsafe { screen_and_area(self.handle()?)? };
        let right = area.left + area.right > screen.left + screen.right;
        let bottom = area.top + area.bottom > screen.top + screen.bottom;
        Some((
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
        ))
    }
}

/// 浮层所在的屏幕和浮层自身的范围；浮层不在任何屏幕上时用主屏。
unsafe fn screen_and_area(handle: HWND) -> Option<(RECT, RECT)> {
    unsafe {
        let mut area = RECT::default();
        if GetWindowRect(handle, &mut area) == 0 {
            return None;
        }
        let mut monitor = MonitorFromWindow(handle, MONITOR_DEFAULTTONEAREST);
        if monitor.is_null() {
            monitor = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        }
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        (GetMonitorInfoW(monitor, &mut info) != 0).then_some((info.rcMonitor, area))
    }
}
