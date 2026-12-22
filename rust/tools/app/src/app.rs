//! 界面与控制层的连接。所有状态都在 Slint 事件循环线程上；读取、写入和快捷键
//! 各有自己的线程，用 `slint::invoke_from_event_loop` 送回结果。

use crate::control::{Action, Control, Proposal, SMART_DISPLAY, light_name, no_firmware};
use crate::curve_edit::{self, Curves};
use crate::events::{self, Event};
use crate::hotkeys::{FnKeys, Hotkey, Hotkeys};
use crate::keyboard_light::{KeyboardLight, REAR_MODES};
use crate::keys::Extras;
use crate::overlay::{self, GameOverlay, Look};
use crate::performance::power_source;
use crate::peripherals::manager::{Command, Devices};
use crate::prefs::Prefs;
use crate::screen::Choice;
use crate::self_update::{self, Outcome};
use crate::snapshot::{Reader, Snapshot, detected_identity, timestamp, wide};
use crate::text::Language;
use crate::windows_settings::{
    PlanSetting, PowerMode, balanced_plan, external_display, on_ac_power, read_plan_setting,
};
use crate::{
    ambient, amd_gpu, buttons, care, dynamic_lighting, elevate, hotkeys, journal, keys,
    nvidia_reader, overlay_data, registry, services, smu, startup, status_format, t, updates,
    visual,
};
use asus_acpi::write::Extra;
use asus_planner::display::{ASUS_REFRESH_KEY, ASUS_REFRESH_VALUE, set_asus_refresh_flag};
use asus_planner::fan::{Range, chart_y_label, default_curve, format_fan, ranges};
use asus_planner::input::aura::{CUSTOM, has_random_color, has_second_color};
use asus_planner::input::dispatcher::{
    Action as KeyAction, BacklightIdle, EventContext, KeyCommandPlan, backlight_idle,
    event_actions, key_command_plan, set_backlight_plan,
};
use asus_planner::interface::{self, Donate, format_custom_colors, parse_custom_colors};
use asus_planner::orchestration::lid_settle_delay_ms;
use asus_planner::ppt::ppt_limits;
use asus_planner::updates::{Release, Update, UpdateStatus, bios_and_model};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::{
    CloseRequestResponse, ComponentHandle, Global, Model, ModelRc, PhysicalPosition, SharedString,
    VecModel,
};
use std::cell::{Cell, RefCell};
use std::ptr::{null, null_mut};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HWND, RECT};
use windows_sys::Win32::Globalization::{
    GetUserDefaultLocaleName, GetUserDefaultUILanguage, LCIDToLocaleName,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, INFINITE, NORMAL_PRIORITY_CLASS, SetEvent, SetPriorityClass,
    SetProcessWorkingSetSize, WaitForSingleObject,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    VK_LWIN, VK_MEDIA_PLAY_PAUSE, VK_OEM_1, VK_SNAPSHOT, VK_VOLUME_DOWN, VK_VOLUME_MUTE,
    VK_VOLUME_UP,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DeleteMenu, GWL_EXSTYLE, GWL_STYLE, GetSystemMenu, GetWindowLongPtrW, HTCAPTION, MF_BYCOMMAND,
    SC_MOVE, SPI_GETCLIENTAREAANIMATION, SPI_GETWORKAREA, SW_SHOWNORMAL, SWP_FRAMECHANGED,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetForegroundWindow, SetWindowLongPtrW,
    SetWindowPos, SystemParametersInfoW, WS_MAXIMIZEBOX, WS_MINIMIZEBOX,
};

mod gadgets;
mod options;
mod toast;
use crate::ally::manager::{Ally, Command as AllyCommand, fps_text};
use crate::matrix::manager::{Command as MatrixCommand, Matrix};
use gadgets::{Gadgets, parse_color};

pub mod ui {
    #![allow(clippy::all, unsafe_op_in_unsafe_fn, unused_qualifications)]
    slint::include_modules!();
}
use ui::{
    App, Binding as KeyBinding, Change, ClassicExtra, ClassicFans, ClassicOverlay, ClassicUpdates,
    ClassicWindow, CurvePoint, Dialog, Extra as ExtraRow, Light, ModernPanel, ModernWindow,
    OptionRow, Reading, Status, Toast, ToastIcon, Tray, UpdateRow, Words,
};

/// `sensor_timer` 的默认值（毫秒）。
const SENSOR_TIMER: i32 = 1000;
const SETTINGS_INTERVAL: Duration = Duration::from_secs(5);
const PERIPHERALS_INTERVAL: Duration = Duration::from_secs(60);
/// 图上保留的历史点数。
const TRAIL: usize = 180;
/// `SetAutoModes` 的 `skipDelay`：刚套用过就不再重复，唤醒时间隔更长。
const AUTO_INTERVAL: Duration = Duration::from_secs(3);
const WAKE_INTERVAL: Duration = Duration::from_secs(10);
/// `powerSettleTimer`：插拔充电器后等状态稳定。
const POWER_SETTLE: Duration = Duration::from_secs(2);
/// 插拔充电器的固件事件（`OnChargerEvent`）。
const CHARGER_EVENT: i32 = 123;
const XGM_EVENTS: [i32; 2] = [186, 194];
/// `modeToggleTimer`：连按切换键时只写最后选中的模式。
const MODE_DELAY: i32 = 1000;
/// `AutoGPUMode(delay: 1000)`。
const GPU_DELAY: Duration = Duration::from_secs(1);
/// `reapplyTimer` 的默认间隔（秒）。
const TUNING_INTERVAL: i32 = 30;
/// 每次检查按键，每五次更新一次读数。
const OVERLAY_POLL: Duration = Duration::from_millis(200);
/// 没有别的事时读取线程睡多久。
const FOREVER: Duration = Duration::from_secs(86_400);
/// 源码写死的 XG Mobile 风扇转速范围。
const XGM_RANGE: Range = Range {
    min: 18,
    max: 72,
    corrected: false,
};
/// 窗口隐藏这么久之后卸载 NVIDIA 的程序库。
const GPU_IDLE: Duration = Duration::from_secs(10);
/// 询问是否更新本程序的对话框，见 `Dialog.kind`。
const OFFER: i32 = 3;
/// 询问是否重启；没有等待确认的写入时表示已经写好了。
const RESTART: i32 = 2;
/// 询问要不要打开 ASUS 的卸载程序网页。
const UNINSTALLER: i32 = 4;
/// 询问要不要打开 ASUS 驱动的安装说明。
const DRIVER: i32 = 5;
const DRIVER_HELP: &str = "https://www.asus.com/support/FAQ/1047338/";
const ARMOURY_UNINSTALLER: &str =
    "https://dlcdnets.asus.com/pub/ASUS/mb/14Utilities/Armoury_Crate_Uninstall_Tool.zip";
/// 这个服务运行时由它处理功能键。
pub const OPTIMIZATION: &str = "AsusOptimization";
/// `IsOSDRunning`：ASUS 自己的屏幕提示。
const ASUS_OSD: &str = "AsusOSD";

#[derive(Clone, Copy, Debug, PartialEq)]
enum View {
    Classic,
    Fans,
    Extra,
    Updates,
    Overlay,
    Panel,
    Modern,
    /// 外设设置。
    Device,
}

/// 已完成的改动及其撤销动作。
struct Entry {
    change: Change,
    undo: Option<Action>,
}

/// 一次改动请求。
#[derive(Clone, Copy)]
struct Request {
    /// 从哪个窗口点的；None 为快捷键或自动套用，失败只记日志。
    view: Option<View>,
    action: Action,
    /// 用户手动选择了固定值，同时关闭对应的自动切换。
    ends_auto: Option<Auto>,
    /// 成功后标记为已撤销的记录。
    undoes: Option<usize>,
    /// 自动切换显卡时，独显正在使用，要先问。
    asks: bool,
}

impl Request {
    fn new(view: Option<View>, action: Action) -> Self {
        Self {
            view,
            action,
            ends_auto: None,
            undoes: None,
            // 换 MUX 会重启电脑，与源码一样先问。
            asks: restarts(action),
        }
    }

    /// 改的是同一项设置：后来的取代还在排队的。
    fn replaces(&self, other: &Self) -> bool {
        use std::mem::discriminant;
        match (self.action, other.action) {
            (Action::Plan(one, _), Action::Plan(two, _)) => one == two,
            (Action::Extra(one, _), Action::Extra(two, _)) => one == two,
            (Action::Keyboard(one), Action::Keyboard(two)) => {
                discriminant(&one) == discriminant(&two)
            }
            (Action::Option(one), Action::Option(two)) => discriminant(&one) == discriminant(&two),
            (one, two) => discriminant(&one) == discriminant(&two),
        }
    }

    /// 要等几秒以上的写入，界面上显示进度并停用相关按钮。
    fn long(&self) -> bool {
        matches!(
            self.action,
            Action::GpuEco(_)
                | Action::GpuMux(_)
                | Action::XgMobile(_)
                | Action::CalibrateFans
                | Action::AsusServices(_)
        )
    }
}

/// 写入后要重启电脑，所以先问。
fn restarts(action: Action) -> bool {
    matches!(
        action,
        Action::GpuMux(_) | Action::Option(Choice::Fhd(_) | Choice::Cores(..))
    )
}

#[derive(Clone, Copy, PartialEq)]
enum Auto {
    Gpu,
    Screen,
}

/// 各窗口共用的列表。逐行更新，避免拖动曲线时重建控件。
struct Lists {
    curves: [Rc<VecModel<CurvePoint>>; 4],
    floor: [Rc<VecModel<CurvePoint>>; 3],
    trail: [Rc<VecModel<CurvePoint>>; 3],
    /// 附加数值：功耗、显卡、风扇。
    extras: [Rc<VecModel<ExtraRow>>; 3],
    lights: Rc<VecModel<Light>>,
    /// 颜色选择器里可以改的 14 个颜色。
    custom: Rc<VecModel<i32>>,
    light_modes: Rc<VecModel<SharedString>>,
    /// 全部性能模式的名称，以及只有自定义模式的。
    modes: [Rc<VecModel<SharedString>>; 2],
    rpm: [Rc<VecModel<SharedString>>; 3],
    xgm_rpm: Rc<VecModel<SharedString>>,
    /// 曲线图提示用的转速范围；界面取值时不能借用 `CORE`。
    ranges: Rc<Cell<[Range; 3]>>,
    changes: Rc<VecModel<Change>>,
    readings: Rc<VecModel<Reading>>,
    bios: Rc<VecModel<UpdateRow>>,
    drivers: Rc<VecModel<UpdateRow>>,
    bindings: Rc<VecModel<KeyBinding>>,
    /// 只有部分机型有的开关和下拉框，以及可选的核心数。
    checks: Rc<VecModel<OptionRow>>,
    choices: Rc<VecModel<OptionRow>>,
    e_cores: Rc<VecModel<SharedString>>,
    p_cores: Rc<VecModel<SharedString>>,
    gamuts: Rc<VecModel<SharedString>>,
}

/// 颜色选择器的自定义颜色，与 Windows 的颜色对话框格式相同。
const CUSTOM_COLORS: &str = "aura_color_custom";

struct Core {
    control: Arc<Control>,
    reader: mpsc::Sender<()>,
    /// 每隔多少毫秒读一次传感器；0 是不读，见 `interface::sensor_interval`。
    sensor_wait: Arc<AtomicI32>,
    sensor_timer: i32,
    hotkeys: Hotkeys,
    prefs: Prefs,
    startup: bool,
    /// 装有 PawnIO 驱动。
    pawn: bool,
    last_auto: Option<Instant>,
    /// 最近一次套用时的电源：0 电池，1 圆口，2 USB-C。
    source: i32,
    display_on: bool,
    lid_closed: bool,
    session_locked: bool,
    /// 快捷键连按开始时的模式。
    cycled_from: Option<i32>,
    /// 接下来套用的模式是用户选的，不是自动套用。
    mode_asked: bool,
    mode_timer: slint::Timer,
    /// 读到的功耗上限（`labelRisky`）。
    tuning_note: String,
    power_timer: slint::Timer,
    lid_timer: slint::Timer,
    toast_timer: slint::Timer,
    dimming_timer: slint::Timer,
    screenpad_timer: slint::Timer,
    /// 现在的能效核和性能核在列表中的序号。
    cores: (i32, i32),
    /// 可选的色域；没有色彩配置时为空，画面设置随之隐藏。
    gamuts: Vec<(i32, &'static str)>,
    /// 没有色彩配置，但 ASUS 网站上有这个机型的。
    color_profiles: bool,
    energy_saver: bool,
    armoury: bool,
    /// `gpuError`。
    gpu_error: Option<String>,
    /// 已安装和正在运行的 ASUS 服务数量。
    asus_services: (usize, usize),
    cpu_name: String,
    font: &'static str,
    snapshot: Option<Snapshot>,
    ranges: [Range; 3],
    curves: Curves,
    /// 曲线图的纵轴是转速还是百分比；与源码一样不保存。
    chart_rpm: bool,
    edited: bool,
    lists: Lists,
    entries: Vec<Entry>,
    dialog: Dialog,
    dialog_view: View,
    pending: Option<(Request, Proposal)>,
    busy: Option<(Request, String, Instant)>,
    queue: Vec<Request>,
    quitting: bool,
    classic: Option<ClassicWindow>,
    fans: Option<ClassicFans>,
    extra: Option<ClassicExtra>,
    updates: Option<ClassicUpdates>,
    overlay_settings: Option<ClassicOverlay>,
    /// 还没回来的查询数；窗口打开和刷新时各查 BIOS 和驱动。
    checking: u8,
    updates_error: String,
    /// 调试面板最近一次的结果，空字符串为还没有。
    acpi_result: String,
    serial: String,
    /// 比当前版本新的发布。
    release: Option<Release>,
    release_checked: Option<Instant>,
    updating: bool,
    /// 新版：点托盘弹出的面板，以及从面板打开的完整窗口。
    panel: Option<ModernPanel>,
    modern: Option<ModernWindow>,
    tray: Tray,
    toast: Option<Toast>,
    overlay: Option<GameOverlay>,
    overlay_timer: slint::Timer,
    /// 浮层关着时保管的功耗图读数。
    overlay_history: Vec<(f32, f32)>,
    /// 键盘灯没有因为闲置而关掉。
    backlight_active: bool,
    /// 屏幕翻成帐篷，键盘灯关着。
    tent: bool,
    gadgets: Gadgets,
    /// 捐款按钮：启动时的次数；已经弹出新数字；已经道谢。
    donate: Donate,
    donate_popped: bool,
    donate_thanks: bool,
}

thread_local! {
    static CORE: RefCell<Option<Core>> = const { RefCell::new(None) };
}

fn with<R>(run: impl FnOnce(&mut Core) -> R) -> Option<R> {
    CORE.with_borrow_mut(|core| core.as_mut().map(run))
}

/// 从其他线程回到界面线程。
fn post(run: impl FnOnce(&mut Core) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || {
        with(run);
    });
}

/// 从任何线程退出本程序；管理员身份的另一份已经启动。
pub(crate) fn quit_soon() {
    post(Core::quit);
}

pub fn run() -> Result<(), String> {
    let mut arguments = std::env::args().skip(1);
    let first = arguments.next();
    match first.as_deref() {
        Some("--boot") => return apply_at_boot(arguments.next()),
        // 源码的开机任务用的参数；没有给出文件夹时用当前帐户的。
        Some("charge") => {
            let folder = arguments.next().or_else(|| std::env::var("APPDATA").ok());
            return apply_at_boot(folder);
        }
        _ => {}
    }
    let hidden = std::env::args().any(|argument| argument == "--hidden");
    // 接手的这一份不叫前一份显示窗口：它正在退出，做完手上的写入才会结束。
    let follows = self_update::follows_another(first.as_deref());
    // 登录任务在切换回这个帐户时也会触发；已经在运行就不要弹出窗口。
    let mut instance = single_instance(!hidden && !follows);
    if follows {
        for _ in 0..600 {
            if instance.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
            instance = single_instance(false);
        }
        // 前一份没有退出：显示它。
        if instance.is_none() {
            instance = single_instance(true);
        }
    }
    let Some(show_event) = instance else {
        return Ok(());
    };
    self_update::clean_up(first.as_deref());
    let prefs = Prefs::load();
    let locale = prefs.language.clone().unwrap_or_else(ui_locale);
    Language::from_locale(&locale).select();
    let tray = Tray::new().map_err(|error| error.to_string())?;
    journal::trim();
    select_translation(&locale);
    set_han_fallback(&locale);

    let model = detected_identity();
    let control = Arc::new(Control::new(model.clone(), prefs.memory.clone()));
    control.attach_lights();
    crate::windows_settings::attach_settings(&control);
    let sensor_timer = (control.option("sensor_timer"))
        .filter(|wait| *wait > 0)
        .unwrap_or(SENSOR_TIMER);
    let always = control.is("sensors_always");
    let sensor_wait = interface::sensor_interval(sensor_timer, false, always, false);
    let sensor_wait = Arc::new(AtomicI32::new(sensor_wait));
    let (reader, requests) = mpsc::channel();
    control.attach_reader(reader.clone());
    spawn_reader(Arc::clone(&control), Arc::clone(&sensor_wait), requests);
    let ending = Arc::clone(&control);
    let allowed = || matches!(asus_acpi::running_foreign_writer(), Ok(None));
    let devices = Arc::new(Devices::start(allowed, |found| {
        post(move |core| core.devices_changed(found));
    }));
    control.attach_devices(Arc::clone(&devices));
    control.share_saved_look();
    devices.send(Command::Detect);
    let limit = Arc::clone(&control);
    let matrix = Matrix::start(
        &model.model,
        devices.store.clone(),
        allowed,
        move || limit.charge_limit(),
        |update| post(move |core| core.matrix_changed(update)),
    );
    let ally = Ally::start(
        Arc::clone(&control),
        devices.store.clone(),
        allowed,
        |update| {
            post(move |core| core.ally_changed(update));
        },
    );
    let fn_keys = FnKeys {
        no_m_keys: model.no_m_keys(),
        media: model.media_keys(),
        backlight_f11: model.is_z13() || model.is_duo(),
    };
    status_format::set_fahrenheit(control.is("fahrenheit"));
    nvidia_reader::set_clock_limits(&amd_gpu::adapter_name(&["NVIDIA"]), |name| {
        control.option(name)
    });
    services::STOP_ARMOURY.store(model.is_ally() || control.is("stop_ac"), Ordering::Release);
    let table = hotkeys::table(
        model.is_ally(),
        model.is_duo() || model.is_vivo_zen_pro() && control.is_oled(),
        |name| control.option(name),
        |name| control.text(name),
    );
    let hotkeys = Hotkeys::start(fn_keys, table, |hotkey| {
        post(move |core| core.hotkey(hotkey));
    });
    hotkeys.set_arrow_lock(model.is_duo() && control.is("arrow_lock"));
    HANDHELD.store(model.is_ally(), Ordering::Release);
    let cpu_name = control.cpu.name.clone();
    let ranges = ranges(
        &model,
        [prefs.fan_max[0], prefs.fan_max[1], prefs.fan_max_mid],
    );
    connect_tray(&tray);
    // `start_count`：`AppConfig.Get` 没有值时是 -1。
    let count = |name| control.option(name).unwrap_or(-1);
    let donate = Donate {
        starts: count("start_count").saturating_add(1),
        click: count("donate_click"),
        dismissed: control.is("donate_dismissed"),
    };
    control.set_option("start_count", donate.starts);
    let core = Core {
        control,
        reader,
        sensor_wait,
        sensor_timer,
        hotkeys,
        startup: startup::scheduled().unwrap_or(false),
        pawn: smu::installed(),
        last_auto: None,
        source: 0,
        display_on: true,
        lid_closed: false,
        session_locked: false,
        cycled_from: None,
        mode_asked: false,
        mode_timer: slint::Timer::default(),
        tuning_note: String::new(),
        power_timer: slint::Timer::default(),
        lid_timer: slint::Timer::default(),
        toast_timer: slint::Timer::default(),
        dimming_timer: slint::Timer::default(),
        screenpad_timer: slint::Timer::default(),
        cores: (0, 0),
        gamuts: Vec::new(),
        color_profiles: false,
        energy_saver: false,
        armoury: false,
        gpu_error: None,
        asus_services: services::asus_count(),
        cpu_name,
        font: interface_font(&locale),
        snapshot: None,
        lists: Lists::new(&ranges),
        ranges,
        chart_rpm: true,
        curves: Curves::default(),
        edited: false,
        entries: Vec::new(),
        dialog: Dialog::default(),
        dialog_view: View::Panel,
        pending: None,
        busy: None,
        queue: Vec::new(),
        quitting: false,
        classic: None,
        fans: None,
        extra: None,
        updates: None,
        overlay_settings: None,
        checking: 0,
        updates_error: String::new(),
        acpi_result: String::new(),
        serial: String::new(),
        release: None,
        release_checked: None,
        updating: false,
        panel: None,
        modern: None,
        tray,
        toast: None,
        overlay: None,
        overlay_timer: slint::Timer::default(),
        overlay_history: Vec::new(),
        backlight_active: true,
        tent: false,
        gadgets: Gadgets::new(devices, matrix, ally),
        donate,
        donate_popped: false,
        donate_thanks: false,
        prefs,
    };
    CORE.set(Some(core));
    buttons::listen(Arc::clone(&ending), |event| {
        post(move |core| {
            if event == CHARGER_EVENT {
                core.schedule_power_check();
            }
            // 接上或拔掉 XG Mobile：立刻重读状态。
            if XGM_EVENTS.contains(&event) {
                let _ = core.reader.send(());
            }
            core.key_event(event, true);
        });
    });
    let keyboard = Arc::clone(&ending);
    keys::listen(
        model,
        move || log("function keys", keyboard.init_keys()),
        |event| post(move |core| core.key_event(event.into(), false)),
    );
    events::listen(move |event| {
        // `GPUModeControl.suspended`。
        match event {
            Event::Suspending => ending.gpu.suspended.store(true, Ordering::Release),
            Event::Resumed | Event::DisplayOn => {
                ending.gpu.suspended.store(false, Ordering::Release);
            }
            _ => {}
        }
        if event == Event::Ending {
            // 返回之后 Windows 随时会结束本程序。
            log("GPU mode", ending.standard_mode_fix());
            log("mode at shutdown", ending.reset_mode(false));
            log("charge limit at shutdown", ending.write_charge());
            log("status LED", ending.auto_status_led(false));
            log("XG Mobile", ending.shut_down_xgm());
        } else if event == Event::Suspending {
            log("GPU mode", ending.standard_mode_fix());
            log("mode at shutdown", ending.reset_mode(false));
            log("mode at sleep", ending.reset_mode(true));
            log("status LED", ending.auto_status_led(false));
            log("XG Mobile", ending.shut_down_xgm());
        } else {
            post(move |core| core.event(event));
        }
    });
    with(|core| {
        core.control.add_full_speed();
        let custom = core.control.text(CUSTOM_COLORS);
        update(
            &core.lists.custom,
            parse_custom_colors(custom.as_deref()).to_vec(),
        );
        core.tray
            .set_modes(ModelRc::from(Rc::clone(&core.lists.modes[0])));
        core.find_gamuts();
        core.show_bindings();
        core.share_gpu_options();
        core.push();
        core.tray.show().map_err(|error| error.to_string())?;
        if !hidden {
            core.show_main();
        }
        core.apply_fn_lock();
        // 旧版单独记着摄像头的状态；`InitCamera` 由 `init_input` 做。
        if let Some(status) = core.prefs.camera.take() {
            core.control.set_option(buttons::CAMERA_STATUS, status);
        }
        core.set_auto_modes(false, true, false);
        core.apply_clamshell();
        core.show_overlay();
        core.offer_driver();
        core.start_action(first.as_deref());
        Ok::<(), String>(())
    })
    .unwrap_or(Ok(()))?;
    std::thread::spawn(move || {
        let event = show_event as *mut std::ffi::c_void;
        while unsafe { WaitForSingleObject(event, INFINITE) } == 0 {
            post(Core::show_main);
        }
    });
    let timer = slint::Timer::default();
    let mut hovered = false;
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_secs(1),
        move || {
            with(|core| {
                core.share_backlight();
                if core.main_visible() {
                    core.gadgets.refresh(false);
                }
                if core
                    .busy
                    .as_ref()
                    .is_some_and(|(request, ..)| request.long())
                {
                    core.push();
                }
                // `TrayIcon_MouseMove`：托盘提示在指向托盘时更新，至少隔两秒。
                hovered =
                    !hovered && core.sensor_wait.load(Ordering::Acquire) == 0 && over_taskbar();
                if hovered {
                    let _ = core.reader.send(());
                }
            });
        },
    );
    let idle = slint::Timer::default();
    let refresh = with(|core| core.control.option("keyboard_timeout_refresh"));
    let refresh = refresh.flatten().filter(|wait| *wait > 0).unwrap_or(1000);
    let refresh = Duration::from_millis(refresh as u64);
    idle.start(slint::TimerMode::Repeated, refresh, || {
        with(Core::backlight_timeout);
    });
    let tuning = slint::Timer::default();
    let interval = with(|core| {
        let seconds = core.control.option("reapply_time");
        let seconds = seconds.unwrap_or(TUNING_INTERVAL);
        u64::try_from(seconds)
            .ok()
            .filter(|seconds| *seconds > 0 && core.control.cpu.amd)
    });
    if let Some(seconds) = interval.flatten() {
        let interval = Duration::from_secs(seconds);
        tuning.start(slint::TimerMode::Repeated, interval, || {
            with(|core| {
                if core.control.known().reapply {
                    core.background("CPU tuning", Control::reapply_tuning);
                }
            });
        });
    }
    // 登录任务以高优先级启动它；抢先就绪之后不再占优先。
    unsafe { SetPriorityClass(GetCurrentProcess(), NORMAL_PRIORITY_CLASS) };
    slint::run_event_loop_until_quit().map_err(|error| error.to_string())?;
    // 窗口必须在事件循环所在线程上先于 Slint 释放。
    drop(CORE.take());
    self_update::restart().map_err(|error| error.to_string())
}

/// 登录之前没有用户环境，所以由任务给出设置所在的文件夹。
fn apply_at_boot(folder: Option<String>) -> Result<(), String> {
    let folder = folder.ok_or("--boot needs the settings folder")?;
    // 这时还没有其他线程。
    unsafe { std::env::set_var("APPDATA", folder) };
    let result = crate::control::apply_at_boot(detected_identity(), Prefs::load().memory);
    journal::write(&match &result {
        Ok(()) => String::from("charge limit applied before sign-in"),
        Err(error) => format!("the charge limit was not applied before sign-in: {error}"),
    });
    result
}

/// 已有实例时返回 None；`show` 时通知它显示窗口。
fn single_instance(show: bool) -> Option<isize> {
    let name = wide(r"Local\asus-laptop-control-show");
    unsafe {
        let event = CreateEventW(null(), 0, 0, name.as_ptr());
        let exists = GetLastError() == ERROR_ALREADY_EXISTS;
        if event.is_null() || exists {
            if exists {
                if show {
                    SetEvent(event);
                }
                CloseHandle(event);
            }
            return None;
        }
        Some(event as isize)
    }
}

fn position(modes: &[i32], mode: i32) -> i32 {
    modes.iter().position(|item| *item == mode).unwrap_or(0) as i32
}

/// `GetModelShort`：注册表里的型号带有重复的主板名，例如 `… GA401QM_GA401QM`。
fn display_model(model: &str) -> &str {
    match model.rfind('_') {
        Some(end) if end > 0 => &model[..end],
        _ => model,
    }
}

/// Windows 显示语言的区域名称。
fn ui_locale() -> String {
    locale_name(unsafe { GetUserDefaultUILanguage() })
}

fn locale_name(language: u16) -> String {
    let mut buffer = [0u16; 85];
    let length = unsafe {
        LCIDToLocaleName(
            u32::from(language),
            buffer.as_mut_ptr(),
            buffer.len() as i32,
            0,
        )
    };
    String::from_utf16_lossy(&buffer[..(length.max(1) - 1) as usize])
}

/// Windows 为该语言配的界面字体；其他语言用窗口自己的字体。
fn interface_font(locale: &str) -> &'static str {
    match (Language::from_locale(locale), locale.get(..2)) {
        (Language::Traditional, _) => "Microsoft JhengHei UI",
        (Language::Simplified, _) => "Microsoft YaHei UI",
        (_, Some("ja")) => "Yu Gothic UI",
        (_, Some("ko")) => "Malgun Gothic",
        _ => "",
    }
}

/// 缺字时的汉字字体，见 `text::han_fonts`。没有安装的字体跳过。
fn set_han_fallback(locale: &str) {
    use slint::fontique_012::{fontique, shared_collection};
    let mut buffer = [0u16; 85];
    let length = unsafe { GetUserDefaultLocaleName(buffer.as_mut_ptr(), buffer.len() as i32) };
    let region = String::from_utf16_lossy(&buffer[..(length.max(1) - 1) as usize]);
    let mut collection = shared_collection();
    let fonts: Vec<_> = crate::text::han_fonts(locale, &region)
        .iter()
        .filter_map(|name| collection.family_id(name))
        .collect();
    if !fonts.is_empty() {
        let han = fontique::Script::from_bytes(*b"Hani");
        collection.set_fallbacks(fontique::FallbackKey::new(han, None), fonts.into_iter());
    }
}

/// 先找完整区域名，再找只含语言的目录；都没有时保留英文。
fn select_translation(locale: &str) {
    let language = locale.split('-').next().unwrap_or_default();
    let chinese = match Language::from_locale(locale) {
        Language::Traditional => "zh-TW",
        Language::Simplified => "zh-CN",
        Language::English => "",
    };
    let regional = match language {
        "cs" => "cs-CZ",
        "pt" if locale != "pt-BR" => "pt-PT",
        _ => chinese,
    };
    for name in [regional, locale, language] {
        if !name.is_empty() && slint::select_bundled_translation(name).is_ok() {
            return;
        }
    }
}

/// 按 `sensor_wait` 的间隔读传感器；为 0 时停在这里等请求。
fn spawn_reader(control: Arc<Control>, sensor_wait: Arc<AtomicI32>, requests: mpsc::Receiver<()>) {
    std::thread::spawn(move || {
        let mut reader = Reader::new(Arc::clone(&control));
        control.note_gpu(&mut reader);
        // 窗口每次打开只试着加载一次，显卡关着时不会一直重试。
        let mut tried = false;
        let mut refresh = true;
        let every = || {
            let wait = sensor_wait.load(Ordering::Acquire);
            (wait > 0).then(|| Duration::from_millis(wait as u64))
        };
        // 上次读传感器、设置和外设的时间。
        let (mut sensed, mut configured, mut listed) = (None, None, None);
        let left = |last: Option<Instant>, every: Duration| {
            last.map_or(Duration::ZERO, |last| every.saturating_sub(last.elapsed()))
        };
        loop {
            let held = control.gpu_held(&mut reader);
            if !held {
                control.try_gpu_search(&mut reader);
            }
            let wait = every();
            let shown = wait.is_some();
            tried &= shown && !held;
            let sensors = refresh || wait.is_some_and(|wait| left(sensed, wait).is_zero());
            let settings = refresh || shown && left(configured, SETTINGS_INTERVAL).is_zero();
            if sensors || settings {
                // 托盘提示只要显卡温度，固件报得出来就不必加载。
                let needed = shown || reader.snapshot.sensors.gpu_temperature.is_none();
                if needed
                    && !tried
                    && !held
                    && control.gpu_found()
                    && reader.snapshot.settings.gpu_eco != Some(1)
                {
                    tried = true;
                    reader.load_gpu();
                }
                if sensors {
                    sensed = Some(Instant::now());
                    reader.sample_cpu();
                    reader.read_sensors(control.shows_gpu_power.load(Ordering::Acquire));
                }
                if settings {
                    configured = Some(Instant::now());
                    reader.read_settings();
                }
                if listed.is_none() || shown && left(listed, PERIPHERALS_INTERVAL).is_zero() {
                    listed = Some(Instant::now());
                    // 先送出一次结果，外设查询可能要等几百毫秒。
                    let snapshot = reader.snapshot.clone();
                    post(move |core| core.receive(snapshot));
                    reader.read_peripherals();
                }
                let snapshot = reader.snapshot.clone();
                post(move |core| core.receive(snapshot));
            }
            // 正在切到节能时等它放开，不去找显卡。
            let search = (control.gpu_search_wait())
                .filter(|_| !held)
                .unwrap_or(FOREVER);
            refresh = if let Some(wait) = every() {
                let wait = left(sensed, wait)
                    .min(left(configured, SETTINGS_INTERVAL))
                    .min(search);
                match requests.recv_timeout(wait) {
                    Ok(()) => true,
                    Err(mpsc::RecvTimeoutError::Timeout) => false,
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                }
            } else {
                let idle = if reader.gpu_loaded() {
                    GPU_IDLE
                } else {
                    FOREVER
                };
                match requests.recv_timeout(search.min(idle)) {
                    Ok(()) => true,
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        if idle <= search {
                            reader.release_gpu();
                        }
                        false
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                }
            };
        }
    });
}

/// `ReadPowerSource`：0 电池，1 圆口，2 USB-C。
fn read_source(control: &Control) -> i32 {
    match on_ac_power() {
        Some(false) => 0,
        _ if control.on_usbc_charger() => 2,
        _ => 1,
    }
}

fn log(what: &str, result: Result<(), String>) {
    if let Err(error) = result {
        journal::write(&format!("{what}: {error}"));
    }
}

/// 鼠标在任务栏或隐藏图标的弹出窗口上。
fn over_taskbar() -> bool {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GA_ROOT, GetAncestor, GetClassNameW, GetCursorPos, WindowFromPoint,
    };
    let mut name = [0u16; 64];
    let length = unsafe {
        let mut cursor = POINT::default();
        GetCursorPos(&mut cursor);
        let root = GetAncestor(WindowFromPoint(cursor), GA_ROOT);
        GetClassNameW(root, name.as_mut_ptr(), name.len() as i32)
    };
    matches!(
        String::from_utf16_lossy(&name[..length.max(0) as usize]).as_str(),
        "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "NotifyIconOverflowWindow"
            | "TopLevelWindowForOverflowXamlIsland"
    )
}

fn points(curve: &[u8; 16]) -> Vec<CurvePoint> {
    (0..8)
        .map(|i| CurvePoint {
            temp: i32::from(curve[i]),
            percent: i32::from(curve[i + 8]),
        })
        .collect()
}

fn update<T: Clone + PartialEq + 'static>(model: &VecModel<T>, values: Vec<T>) {
    if model.row_count() != values.len() {
        model.set_vec(values);
        return;
    }
    for (row, value) in values.into_iter().enumerate() {
        if model.row_data(row).as_ref() != Some(&value) {
            model.set_row_data(row, value);
        }
    }
}

fn update_row(update: &Update) -> Option<UpdateRow> {
    Some(UpdateRow {
        category: update.category.as_str().into(),
        title: update.title.as_str().into(),
        date: update.date.as_str().into(),
        version: update.version.replace("latest version at the ", "").into(),
        url: update.url.as_str().into(),
        installed: update.installed.as_str().into(),
        state: match update.status {
            UpdateStatus::UpToDate => 0,
            UpdateStatus::New => 1,
            UpdateStatus::NotFound => 2,
            UpdateStatus::Hidden => return None,
        },
    })
}

impl Lists {
    fn new(ranges: &[Range; 3]) -> Self {
        let curve = || Rc::new(VecModel::from(points(&[0; 16])));
        let empty = || Rc::new(VecModel::default());
        Self {
            curves: std::array::from_fn(|_| curve()),
            floor: [empty(), empty(), empty()],
            trail: [empty(), empty(), empty()],
            extras: std::array::from_fn(|_| Rc::new(VecModel::default())),
            lights: Rc::new(VecModel::default()),
            custom: Rc::new(VecModel::default()),
            light_modes: Rc::new(VecModel::default()),
            modes: Default::default(),
            rpm: [0, 1, 2].map(|fan| Rc::new(VecModel::from(speed_labels(&ranges[fan], true)))),
            xgm_rpm: Rc::new(VecModel::from(speed_labels(&XGM_RANGE, true))),
            ranges: Rc::new(Cell::new(*ranges)),
            changes: Rc::new(VecModel::default()),
            readings: Rc::new(VecModel::default()),
            bios: Rc::new(VecModel::default()),
            drivers: Rc::new(VecModel::default()),
            bindings: Rc::new(VecModel::default()),
            checks: Rc::new(VecModel::default()),
            choices: Rc::new(VecModel::default()),
            e_cores: Rc::new(VecModel::default()),
            p_cores: Rc::new(VecModel::default()),
            gamuts: Rc::new(VecModel::default()),
        }
    }
}

/// 图左侧的刻度：0% 至 100% 对应的转速，或百分比。
fn speed_labels(range: &Range, rpm: bool) -> Vec<SharedString> {
    (0..=10)
        .map(|step| chart_y_label(step * 10, range.min, range.max, rpm, "").into())
        .collect()
}

fn connect_overlay(window: &ui::Overlay) {
    window.on_next_mode(|| {
        with(|core| core.change_overlay(|prefs| prefs.mode = overlay_data::next_mode(prefs.mode)));
    });
    window.on_resize(|step| {
        with(|core| {
            core.change_overlay(|prefs| prefs.size = (prefs.size + step).clamp(35, 300));
        });
    });
    window.on_reset_size(|| {
        with(|core| core.change_overlay(|prefs| prefs.size = 100));
    });
    let weak = window.as_weak();
    window.on_drag(move || {
        // 拖动期间 Windows 自己循环处理消息，所以不能占着 CORE。
        if let Some(window) = weak.upgrade() {
            drag(window.window());
        }
        with(|core| {
            if let Some((place, screen)) = core.overlay.as_ref().and_then(GameOverlay::place) {
                core.control.set_text("overlay_screen", &screen);
                core.change_overlay(|prefs| prefs.place = place);
            }
        });
    });
}

fn connect_tray(tray: &Tray) {
    tray.on_open(|| {
        with(Core::toggle_main);
    });
    tray.on_act(|id, value| {
        with(|core| core.act(core.main_view(), &id, value, 0));
    });
    tray.on_look(|name| {
        with(|core| core.open_window(&name));
    });
    tray.on_quit(|| {
        with(Core::quit);
    });
}

impl Core {
    /// 建窗口时接一次：列表共用，回调带上来源窗口。
    fn connect<'a, W>(&self, window: &'a W, view: View)
    where
        W: ComponentHandle + 'static,
        App<'a>: Global<'a, W>,
    {
        let app = window.global::<App>();
        let lists = &self.lists;
        app.set_cpu_curve(ModelRc::from(Rc::clone(&lists.curves[0])));
        app.set_gpu_curve(ModelRc::from(Rc::clone(&lists.curves[1])));
        app.set_cpu_floor(ModelRc::from(Rc::clone(&lists.floor[0])));
        app.set_gpu_floor(ModelRc::from(Rc::clone(&lists.floor[1])));
        app.set_cpu_trail(ModelRc::from(Rc::clone(&lists.trail[0])));
        app.set_gpu_trail(ModelRc::from(Rc::clone(&lists.trail[1])));
        app.set_cpu_rpm(ModelRc::from(Rc::clone(&lists.rpm[0])));
        app.set_gpu_rpm(ModelRc::from(Rc::clone(&lists.rpm[1])));
        app.set_mid_curve(ModelRc::from(Rc::clone(&lists.curves[2])));
        app.set_xgm_curve(ModelRc::from(Rc::clone(&lists.curves[3])));
        app.set_xgm_rpm(ModelRc::from(Rc::clone(&lists.xgm_rpm)));
        app.set_mid_floor(ModelRc::from(Rc::clone(&lists.floor[2])));
        app.set_mid_trail(ModelRc::from(Rc::clone(&lists.trail[2])));
        app.set_mid_rpm(ModelRc::from(Rc::clone(&lists.rpm[2])));
        let ranges = Rc::clone(&lists.ranges);
        app.on_speed_label(move |fan, percent, rpm| {
            let ranges = ranges.get();
            let range = ranges.get(fan as usize).unwrap_or(&XGM_RANGE);
            chart_y_label(percent, range.min, range.max, rpm, " RPM").into()
        });
        app.set_cpu_extras(ModelRc::from(Rc::clone(&lists.extras[0])));
        app.set_gpu_extras(ModelRc::from(Rc::clone(&lists.extras[1])));
        app.set_fan_extras(ModelRc::from(Rc::clone(&lists.extras[2])));
        app.set_lights(ModelRc::from(Rc::clone(&lists.lights)));
        app.set_light_modes(ModelRc::from(Rc::clone(&lists.light_modes)));
        app.set_modes(ModelRc::from(Rc::clone(&lists.modes[0])));
        app.set_custom_modes(ModelRc::from(Rc::clone(&lists.modes[1])));
        app.set_gadgets(ModelRc::from(Rc::clone(&self.gadgets.list)));
        app.on_open_gadget(|id| {
            with(|core| core.open_gadget(id));
        });
        let devices = Arc::clone(&self.gadgets.devices);
        app.on_hover_gadget(move |id| devices.send(Command::Hover(id as u32)));
        app.on_rename_mode(|name| {
            with(|core| core.rename_mode(&name));
        });
        app.set_custom_colors(ModelRc::from(Rc::clone(&lists.custom)));
        app.on_save_colors(|| {
            with(|core| {
                let mut colors = parse_custom_colors(None);
                for (slot, color) in colors.iter_mut().zip(core.lists.custom.iter()) {
                    *slot = color;
                }
                let text = format_custom_colors(&colors);
                core.control.set_text(CUSTOM_COLORS, &text);
                core.push();
            });
        });
        app.on_parse_color(|text| parse_color(&text).unwrap_or(-1));
        app.on_color_text(|color| format!("#{color:06X}").into());
        app.set_changes(ModelRc::from(Rc::clone(&lists.changes)));
        app.set_readings(ModelRc::from(Rc::clone(&lists.readings)));
        app.set_bios_updates(ModelRc::from(Rc::clone(&lists.bios)));
        app.set_driver_updates(ModelRc::from(Rc::clone(&lists.drivers)));
        app.set_bindings(ModelRc::from(Rc::clone(&lists.bindings)));
        app.set_option_checks(ModelRc::from(Rc::clone(&lists.checks)));
        app.set_option_lists(ModelRc::from(Rc::clone(&lists.choices)));
        app.set_e_cores(ModelRc::from(Rc::clone(&lists.e_cores)));
        app.set_p_cores(ModelRc::from(Rc::clone(&lists.p_cores)));
        app.set_gamuts(ModelRc::from(Rc::clone(&lists.gamuts)));
        app.on_set_custom(|slot, command| {
            with(|core| core.set_custom(slot, &command));
        });
        app.on_test_acpi(|command, value| {
            with(|core| core.test_acpi(command.into(), value.into()));
        });
        app.on_refresh_updates(|| {
            with(Core::check_updates);
        });
        app.on_act(move |id, first, second| {
            with(|core| core.act(view, &id, first, second));
        });
        app.on_answer(|yes| {
            with(|core| core.answer(yes));
        });
        app.on_undo(move |row| {
            with(|core| core.undo(view, row));
        });
        app.on_commit_curve(move || {
            with(|core| {
                if core.edited {
                    core.act(view, "fans", 0, 0);
                }
            });
        });
        app.on_move_point(|fan, index, temp, percent, clamp, all| {
            with(|core| core.move_point(fan, index, (temp, percent), clamp, all));
        });
        app.on_open_window(|name| {
            with(|core| core.open_window(&name));
        });
        app.on_open_link(|name| {
            if name == "donate" {
                with(Core::donated);
            }
            open_link(&name);
        });
        let weak = window.as_weak();
        // 读数到了以后可能多出一行，重新对齐工作区下边缘。
        app.on_resized(move || {
            let place = match view {
                View::Device => with(|core| core.beside_main()),
                // 刚打开时内容变了，仍按打开时的位置摆放。
                _ if OPENING.load(Ordering::Acquire) => Some(Place::Corner),
                _ => Some(Place::Resized),
            };
            if let Some(place) = place {
                settle(weak.clone(), place, view == View::Device, false, 0);
            }
        });
        let weak = window.as_weak();
        app.on_themed(move |dark| {
            if let Some(window) = weak.upgrade() {
                theme_title_bar(window.window(), dark);
            }
        });
        app.on_quit(|| {
            with(Core::quit);
        });
        window.window().on_close_requested(move || {
            with(|core| core.closed(view));
            CloseRequestResponse::HideWindow
        });
    }

    /// `Button_Click`：点过之后数字清零，再启动 50 次才又出现。
    fn donated(&mut self) {
        self.control.set_option("donate_click", self.donate.starts);
        self.donate_thanks = true;
        self.push();
    }

    /// `Settings_VisibleChanged`：按钮第一次出现 1.5 秒后换成新数字。
    fn pop_badge(&mut self) {
        let (badge, from) = self.donate.badge();
        if from < badge && !self.donate_popped {
            slint::Timer::single_shot(Duration::from_millis(1500), || {
                with(|core| {
                    core.donate_popped = true;
                    core.push();
                });
            });
        }
    }

    fn main_view(&self) -> View {
        if self.prefs.classic {
            View::Classic
        } else {
            View::Panel
        }
    }

    /// 面板旁边展开的页；没有展开时为 -1。
    fn side_page(&self) -> i32 {
        self.modern
            .as_ref()
            .filter(|window| window.window().is_visible())
            .map_or(-1, |window| window.get_page())
    }

    /// 在面板旁边展开一页。与 `FansToggle` 一样，再按一次收起；点另一个风扇时只换曲线。
    fn toggle_side(&mut self, page: i32, fan: Option<i32>) {
        if self.modern.is_none() {
            self.modern = ModernWindow::new().ok();
            if let Some(window) = &self.modern {
                self.connect(window, View::Modern);
            }
        }
        let Some(window) = &self.modern else { return };
        let same_fan = fan.is_none_or(|fan| fan == window.get_fan());
        if self.side_page() == page && same_fan {
            self.close_side();
            return;
        }
        window.set_page(page);
        if let Some(fan) = fan {
            window.set_fan(fan);
        }
        show(self.modern.as_ref(), self.beside_main());
        self.update_gpu_power();
        if page == 0 {
            self.find_gpu();
        } else if page == 1 {
            self.load_options();
            // 新版的捐款按钮在设置页上。
            self.pop_badge();
        }
    }

    /// `Fans.InitGPU`：独显开着却还没有找到时，打开窗口再找一次。
    /// 驱动可能要等 Windows 装完才有，比切回 Standard 后的几次重试还晚。
    fn find_gpu(&self) {
        let snapshot = self.snapshot.as_ref();
        let eco = snapshot.and_then(|known| known.settings.gpu_eco);
        if eco != Some(1) && self.control.find_gpu() {
            let _ = self.reader.send(());
        }
    }

    fn close_side(&mut self) {
        if let Some(window) = &self.modern {
            let _ = window.hide();
        }
        self.closed(View::Modern);
    }

    fn show_main(&mut self) {
        let shown = if self.prefs.classic {
            if self.classic.is_none() {
                self.classic = ClassicWindow::new().ok();
                if let Some(window) = &self.classic {
                    self.connect(window, View::Classic);
                }
            }
            // 先填内容再显示，窗口一出现就是最终高度。
            self.push();
            self.pop_badge();
            show(self.classic.as_ref(), Place::Corner)
        } else {
            if self.panel.is_none() {
                self.panel = ModernPanel::new().ok();
                if let Some(window) = &self.panel {
                    self.connect(window, View::Panel);
                }
            }
            self.push();
            show(self.panel.as_ref(), Place::Corner)
        };
        if shown {
            self.sensor_wait
                .store(self.sensor_interval(), Ordering::Release);
            let _ = self.reader.send(());
            self.gadgets.refresh(true);
            self.check_release();
        }
        self.push();
    }

    fn hide_all(&mut self) {
        self.hide_windows();
        self.trim_memory(None);
    }

    fn hide_windows(&mut self) {
        for window in [
            self.classic.as_ref().map(ComponentHandle::window),
            self.fans.as_ref().map(ComponentHandle::window),
            self.extra.as_ref().map(ComponentHandle::window),
            self.updates.as_ref().map(ComponentHandle::window),
            self.overlay_settings.as_ref().map(ComponentHandle::window),
            self.panel.as_ref().map(ComponentHandle::window),
            self.modern.as_ref().map(ComponentHandle::window),
        ]
        .into_iter()
        .flatten()
        {
            let _ = window.hide();
        }
        self.close_gadget();
        self.update_reading();
    }

    /// `SettingsToggle`：看得见但没有焦点时先提到前面，再按一次才隐藏。
    fn toggle_main(&mut self) {
        if self.main_visible() && (self.prefs.topmost || events::focused()) {
            self.hide_all();
        } else {
            self.show_main();
        }
    }

    fn main_visible(&self) -> bool {
        let window = if self.prefs.classic {
            self.classic.as_ref().map(ComponentHandle::window)
        } else {
            self.panel.as_ref().map(ComponentHandle::window)
        };
        window.is_some_and(slint::Window::is_visible)
    }

    /// 窗口关闭：主窗口带走子窗口，未回答的对话框按否处理。
    fn closed(&mut self, view: View) {
        if self.dialog.open && self.dialog_view == view {
            if self.dialog.kind == OFFER {
                // 没有回答，下次检查时再问。
                self.dialog.open = false;
            }
            self.answer(false);
        }
        if matches!(view, View::Classic | View::Panel) {
            self.hide_all();
        } else if view == View::Device {
            self.gadget_closed();
        } else if view == View::Modern {
            // 窗口此时还没有隐藏，稍后再更新面板上的按钮。
            post(Self::push);
        } else if view == View::Updates {
            self.trim_memory(None);
        }
    }

    /// `FansToggle` 等：再按一次按钮关闭已经打开的窗口。
    fn close_open(&self, name: &str) -> bool {
        let window = match name {
            "fans" => self.fans.as_ref().map(ComponentHandle::window),
            "extra" => self.extra.as_ref().map(ComponentHandle::window),
            "updates" => self.updates.as_ref().map(ComponentHandle::window),
            "overlay" => self.overlay_settings.as_ref().map(ComponentHandle::window),
            _ => None,
        };
        let closed = window.is_some_and(|window| window.is_visible() && window.hide().is_ok());
        if closed && name == "updates" {
            self.trim_memory(None);
        }
        closed
    }

    /// `MemoryHelper.TrimAfter`：把用不到的内存还给系统，`gc` 为 0 时不做。
    /// 等这一轮事件结束、窗口隐藏或释放之后才执行；`after` 断开前最多等三秒。
    fn trim_memory(&self, after: Option<mpsc::Receiver<()>>) {
        if self.control.option("gc") == Some(0) {
            return;
        }
        slint::Timer::single_shot(Duration::ZERO, move || {
            std::thread::spawn(move || {
                if let Some(after) = after {
                    let _ = after.recv_timeout(Duration::from_secs(3));
                }
                unsafe { SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX) };
            });
        });
    }

    fn open_window(&mut self, name: &str) {
        if self.close_open(name) {
            return;
        }
        match name {
            "matrix" => self.toggle_matrix(),
            "controller" => self.toggle_controller(),
            "laptop-keys" => self.toggle_laptop_keys(),
            "fans" => {
                if self.fans.is_none() {
                    self.fans = ClassicFans::new().ok();
                    if let Some(window) = &self.fans {
                        self.connect(window, View::Fans);
                    }
                }
                show(self.fans.as_ref(), self.beside_main());
                self.find_gpu();
            }
            "extra" => {
                if self.extra.is_none() {
                    self.extra = ClassicExtra::new().ok();
                    if let Some(window) = &self.extra {
                        self.connect(window, View::Extra);
                    }
                }
                show(self.extra.as_ref(), self.beside_main());
                self.load_options();
            }
            "updates" => {
                if self.updates.is_none() {
                    self.updates = ClassicUpdates::new().ok();
                    if let Some(window) = &self.updates {
                        self.connect(window, View::Updates);
                    }
                }
                show(self.updates.as_ref(), self.beside_main());
                self.check_updates();
            }
            "overlay" => {
                if self.overlay_settings.is_none() {
                    self.overlay_settings = ClassicOverlay::new().ok();
                    if let Some(window) = &self.overlay_settings {
                        self.connect(window, View::Overlay);
                    }
                }
                show(self.overlay_settings.as_ref(), self.beside_main());
            }
            "hide" => self.hide_all(),
            "close" => self.close_side(),
            "full" => self.toggle_side(0, None),
            "cpu" => self.toggle_side(0, Some(0)),
            "gpu" => self.toggle_side(0, Some(1)),
            "settings" => self.toggle_side(1, None),
            "readings" => self.toggle_side(2, None),
            "classic" | "modern" => {
                self.prefs.classic = name == "classic";
                self.save_prefs();
                self.hide_windows();
                self.show_main();
            }
            _ => {}
        }
        self.push();
    }

    /// `CheckForUpdates`：查询本程序的新版本。
    fn check_release(&mut self) {
        let recent = |time: Instant| time.elapsed() < self_update::INTERVAL;
        if self.prefs.skip_updates || self.release_checked.is_some_and(recent) {
            return;
        }
        self.release_checked = Some(Instant::now());
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_secs(1));
            match self_update::check() {
                Ok(Some(release)) => post(move |core| core.offer_release(release)),
                Ok(None) => {}
                Err(error) => journal::write(&format!("update check: {error}")),
            }
        });
    }

    fn offer_release(&mut self, release: Release) {
        let version = release.version.clone();
        self.release = Some(release);
        if std::env::args().nth(1).as_deref() == Some(self_update::FORCED) {
            self.install_release();
        } else if self.prefs.skip_version.as_ref() != Some(&version) && !self.dialog.open {
            self.dialog = Dialog {
                open: true,
                kind: OFFER,
                title: format!("GHelper_Rust {version}").into(),
                body: t!(
                    "A new version is available. Download it and restart the program?",
                    "有新版本。要下載並重新啟動程式嗎？",
                    "有新版本。要下载并重新启动程序吗？"
                )
                .into(),
                detail: SharedString::new(),
            };
            self.dialog_view = self.main_view();
        }
        self.push();
    }

    /// 启动时连不上 ASUS ACPI：源码问要不要看安装说明，然后退出；这里留着只读的界面。
    fn offer_driver(&mut self) {
        let model = &self.control.model;
        if asus_acpi::open_read_only().is_ok() || !model.is_asus() || care::is_desktop() {
            return;
        }
        self.dialog = Dialog {
            open: true,
            kind: DRIVER,
            title: t!("Startup Error", "啟動錯誤", "启动错误").into(),
            body: t!(
                "Can't connect to ASUS ACPI. Application can't function without it. Try to install Asus System Control Interface",
                "無法連結到華碩 ACPI，應用程式無法執行。 請嘗試安裝 Asus System Control Interface",
                "无法连接到ASUS ACPI。 没有它应用程序将无法运行。 请尝试安装Asus System Control Interface驱动。"
            )
            .into(),
            detail: SharedString::new(),
        };
        self.dialog_view = self.main_view();
        self.show_main();
    }

    /// 命令行参数，与 `Program.Main` 相同：`RunAsAdmin` 重新启动之后接着做。
    fn start_action(&mut self, action: Option<&str>) {
        let administrator = self.control.administrator;
        match action {
            Some(page @ (elevate::CPU | elevate::GPU | elevate::TUNING)) => {
                std::thread::spawn(move || {
                    log("startup task", startup::reschedule(administrator));
                });
                let tab = match page {
                    elevate::GPU => 1,
                    elevate::TUNING => 2,
                    _ => 0,
                };
                if self.prefs.classic {
                    self.open_window("fans");
                    if let Some(window) = &self.fans {
                        window.set_tab(tab);
                    }
                } else {
                    self.open_window(if tab == 1 { "gpu" } else { "cpu" });
                }
                if tab == 2 {
                    self.propose(Request::new(None, Action::ApplyTuning));
                }
            }
            Some(elevate::SERVICES) => {
                let classic = self.prefs.classic;
                self.open_window(if classic { "extra" } else { "settings" });
                let run = self.asus_services.1 == 0;
                self.propose(Request::new(None, Action::AsusServices(run)));
            }
            Some(elevate::COLORS) => self.install_colors(),
            _ => {
                std::thread::spawn(move || {
                    log("startup task", startup::repair(administrator));
                });
            }
        }
    }

    /// 点版本号：有新版本就更新，没有就打开发布页。
    fn update_self(&mut self) {
        if self.release.is_some() {
            self.install_release();
        } else {
            open_path(self_update::RELEASES);
        }
    }

    fn install_release(&mut self) {
        let Some(release) = self.release.clone().filter(|_| !self.updating) else {
            return;
        };
        self.updating = true;
        self.push();
        let administrator = self.control.administrator;
        std::thread::spawn(move || {
            let result = self_update::install(&release, administrator);
            post(move |core| {
                core.updating = false;
                match result {
                    Ok(Outcome::Replaced | Outcome::Elevated) => core.quit(),
                    Ok(Outcome::Declined) => core.push(),
                    Err(error) => {
                        journal::write(&format!("update: {error}"));
                        open_path(self_update::RELEASES);
                        core.push();
                    }
                }
            });
        });
    }

    /// 查询 ASUS 的更新列表；两份列表各自返回，先到先显示。
    fn check_updates(&mut self) {
        if self.checking > 0 {
            return;
        }
        self.checking = 2;
        self.updates_error.clear();
        update(&self.lists.bios, Vec::new());
        update(&self.lists.drivers, Vec::new());
        let identity = &self.control.model;
        let (bios, model) = bios_and_model(&identity.bios);
        let (bios, model) = (bios.to_owned(), model.to_owned());
        let rog = identity.model.contains("ROG");
        let target = (model.clone(), bios);
        std::thread::spawn(move || {
            let found = updates::bios(&target.0, &target.1, rog);
            let serial = updates::serial_number().unwrap_or_default();
            post(move |core| {
                core.serial = serial;
                core.show_updates(true, found);
            });
        });
        std::thread::spawn(move || {
            let found = updates::drivers(&model, rog);
            post(move |core| core.show_updates(false, found));
        });
        self.push();
    }

    fn show_updates(&mut self, bios: bool, found: Result<Vec<Update>, String>) {
        self.checking = self.checking.saturating_sub(1);
        match found {
            Ok(found) => {
                let list = if bios {
                    &self.lists.bios
                } else {
                    &self.lists.drivers
                };
                update(list, found.iter().filter_map(update_row).collect());
            }
            Err(error) => self.updates_error = error,
        }
        self.push();
    }

    /// 与源码一样，子窗口贴在主窗口左侧。
    fn beside_main(&self) -> Place {
        let main = if self.prefs.classic {
            self.classic.as_ref().map(ComponentHandle::window)
        } else {
            self.panel.as_ref().map(ComponentHandle::window)
        };
        main.map_or(Place::Centre, |window| {
            let (position, size) = (window.position(), window.size());
            Place::LeftOf(position.x, position.y + size.height as i32)
        })
    }

    fn save_prefs(&self) {
        if let Err(error) = self.prefs.save() {
            journal::write(&format!("settings: {error}"));
        }
    }

    fn save_memory(&mut self) {
        let memory = self.control.memory();
        if self.prefs.memory != memory {
            self.prefs.memory = memory;
            self.save_prefs();
        }
    }

    /// 立刻收起界面；正在进行的写入做完才结束进程。
    fn quit(&mut self) {
        self.save_memory();
        self.hide_all();
        let _ = self.tray.hide();
        self.quitting = true;
        self.queue.clear();
        if self.busy.is_none() {
            let control = Arc::clone(&self.control);
            std::thread::spawn(move || {
                control.wait_for_mode();
                control.release_lights();
                log("XG Mobile", control.shut_down_xgm());
                let _ = slint::quit_event_loop();
            });
        }
    }

    fn receive(&mut self, snapshot: Snapshot) {
        self.raise_fan_max(&snapshot.sensors);
        self.update_gpu_power();
        for (fan, temp, raw) in [
            (
                0,
                snapshot.sensors.cpu_temperature,
                snapshot.sensors.cpu_fan,
            ),
            (1, snapshot.gpu_temperature(), snapshot.sensors.gpu_fan),
            // 中间风扇没有自己的温度，按 CPU 温度画。
            (
                2,
                snapshot.sensors.cpu_temperature,
                snapshot.sensors.mid_fan,
            ),
        ] {
            let percent = self.fan_percent(fan, raw);
            let Some(temp) = temp.filter(|temp| *temp > 0 && percent >= 0) else {
                continue;
            };
            let point = CurvePoint { temp, percent };
            let trail = &self.lists.trail[fan];
            if trail.row_count() == 0
                || trail.row_data(trail.row_count() - 1) != Some(point.clone())
            {
                trail.push(point);
                if trail.row_count() > TRAIL {
                    trail.remove(0);
                }
            }
        }
        let readings = snapshot
            .readings(&self.gadgets.batteries())
            .into_iter()
            .map(|(name, value)| Reading {
                name: name.into(),
                value: value.into(),
            });
        update(&self.lists.readings, readings.collect());
        // `GetFanFloor`：30 至 100 °C 每 10 °C 一个百分比。
        for (fan, floor) in snapshot.settings.fan_floors.iter().enumerate() {
            let floor = floor.iter().flatten().zip(3..);
            let floor = floor.map(|(percent, ten)| CurvePoint {
                temp: ten * 10,
                percent: i32::from(*percent),
            });
            update(&self.lists.floor[fan], floor.collect());
        }
        // 充到 99% 以上时，一次充满就算完成；上限在下次套用时写回。
        if snapshot
            .charge_percent()
            .is_some_and(|percent| percent > 99.0)
            && self.control.memory().charge_full
        {
            self.control.remember(|memory| memory.charge_full = false);
        }
        if let Some((_, max)) = snapshot.settings.refresh {
            let max = self.control.max_rate(max) as i32;
            if self.control.option("max_frequency") != Some(max) {
                self.control.set_option("max_frequency", max);
            }
        }
        self.snapshot = Some(snapshot);
        if !self.edited {
            self.show_known_curves();
        }
        self.push();
    }

    fn firmware_curves(&self) -> Option<Curves> {
        // 固件把全速模式当作 Balanced（`GetFanCurve`）。
        let base = self.control.base() as usize;
        let curves = self.snapshot.as_ref()?.settings.firmware_curves;
        let curves = *curves.get(base).unwrap_or(&curves[0]);
        curves.map(|curves| curves.normalized(base as i32, self.control.clamps_fans()))
    }

    fn show_known_curves(&mut self) {
        let firmware = self.firmware_curves();
        let settings = self.control.settings();
        if let Some(main) = settings.fans.or(firmware.map(|curves| curves.main)) {
            self.curves.main = main;
        }
        let has_mid = self.control.firmware().is_some_and(|found| found.mid_fan);
        self.curves.mid = has_mid.then(|| {
            settings
                .mid_fan
                .or(firmware.and_then(|curves| curves.mid))
                .unwrap_or_else(|| default_curve(self.control.base(), false))
        });
        // `IsXGConnected() || XGM.IsConnected()`；固件的回答用最近一次读到的。
        let connected = self
            .snapshot
            .as_ref()
            .is_some_and(|known| known.settings.xgm.is_some());
        self.curves.xgm = (connected || self.control.xgm_found()).then(|| {
            self.control
                .xgm_curve(firmware.map(|curves| curves.main[0]))
        });
        for fan in 0..4 {
            if let Some(curve) = self.curves.get(fan) {
                update(&self.lists.curves[fan], points(curve));
            }
        }
    }

    /// `at` 是温度和百分比；`all` 时其余的点跟着上下移动。
    fn move_point(&mut self, fan: i32, index: i32, at: (i32, i32), clamp: bool, all: bool) {
        let (Some(curve), Ok(index)) = (self.curves.get_mut(fan as usize), usize::try_from(index))
        else {
            return;
        };
        let before = *curve;
        let (temp, percent) = at;
        if all {
            curve_edit::move_all(curve, index, temp, percent, clamp);
        } else {
            curve_edit::move_point(curve, index, temp, percent, clamp);
        }
        if *curve == before {
            return;
        }
        update(&self.lists.curves[fan as usize], points(curve));
        self.edited = true;
        self.push();
    }

    fn show_modes(&self) {
        let words = self.tray.global::<Words>();
        let names: Vec<_> = self
            .control
            .mode_list()
            .into_iter()
            .map(|mode| words.invoke_mode(mode, self.control.mode_name(mode).into()))
            .collect();
        update(&self.lists.modes[1], names[3..].to_vec());
        update(&self.lists.modes[0], names);
    }

    fn rename_mode(&mut self, name: &str) {
        self.control.rename_mode(self.control.mode(), name);
        self.push();
    }

    /// `ButtonRemove_Click`：删除当前的自定义模式，换到 Balanced。
    fn remove_mode(&mut self, view: View) {
        let mode = self.control.mode();
        if mode <= 2 {
            return;
        }
        if let Err(reason) = self.control.gate() {
            return self.refuse(view, reason);
        }
        self.mode_timer.stop();
        self.cycled_from = None;
        let name = self.control.mode_name(mode);
        self.control.remove_mode(mode);
        self.control.select_mode(0);
        // 编号会被下一个新模式用上，指向它的撤销不再有效。
        for entry in &mut self.entries {
            if matches!(entry.undo, Some(Action::PerformanceMode(old)) if old == mode) {
                entry.undo = None;
                entry.change.undoable = false;
            }
        }
        self.mode_asked = true;
        self.switch_mode(name, None);
    }

    fn show_lights(&self) {
        let colors = self.control.look().colors.map(|value| Light {
            value,
            hex: format!("#{value:06X}").into(),
        });
        update(&self.lists.lights, colors.to_vec());
        // 名称的译文在界面文件里。
        let words = self.tray.global::<Words>();
        let names = self.control.light_modes();
        let names = names
            .iter()
            .map(|mode| words.invoke_light(self.control.shown_light_mode(*mode)));
        update(&self.lists.light_modes, names.collect());
    }

    /// 固件有的附加数值，分到三个列表。
    fn show_extras(&self, gpu_on: bool) {
        let Some(firmware) = self.control.firmware() else {
            return;
        };
        let settings = self.snapshot.as_ref().map(|snapshot| &snapshot.settings);
        let row = |extra: Extra| {
            let (minimum, mut maximum) = firmware.extra(extra)?;
            let mut base = 0;
            let stored = settings.and_then(|settings| match extra {
                Extra::GpuPower => settings.gpu_extra,
                Extra::HysteresisUp => settings.hysteresis.map(|(up, _)| up),
                Extra::HysteresisDown => settings.hysteresis.map(|(_, down)| down),
                _ => None,
            });
            if extra == Extra::GpuPower {
                base = settings?.gpu_base?;
                // `InitGPUPower`：总功耗减去基础功耗和 Dynamic Boost 的最大值。
                if let Some(total) = settings?.gpu_max {
                    let boost = ppt_limits(&self.control.model).max_gpu_boost;
                    maximum = maximum.min(total - base - boost).max(minimum + 1);
                }
            }
            Some(ExtraRow {
                id: extra as i32,
                kind: match extra {
                    Extra::GpuTemperature | Extra::CpuTemperature => 1,
                    _ if extra.is_hysteresis() => 2,
                    _ => 0,
                },
                minimum,
                maximum,
                step: if extra == Extra::GpuToCpu { 5 } else { 1 },
                value: self.control.extra_value(extra, stored).min(maximum),
                base,
            })
        };
        let groups: [&[Extra]; 3] = [
            &[
                Extra::FastPower,
                Extra::CrossLoad,
                Extra::GpuToCpu,
                Extra::CpuTemperature,
            ],
            if gpu_on { &Extra::GPU } else { &[] },
            &[Extra::HysteresisUp, Extra::HysteresisDown],
        ];
        for (list, group) in self.lists.extras.iter().zip(groups) {
            update(list, group.iter().filter_map(|extra| row(*extra)).collect());
        }
    }

    /// `SetFanMax`：保存各风扇的最高转速，并重画纵轴。
    fn set_fan_max(&mut self, [cpu, gpu, mid]: [Option<i32>; 3]) {
        (self.prefs.fan_max, self.prefs.fan_max_mid) = ([cpu, gpu], mid);
        self.ranges = ranges(&self.control.model, [cpu, gpu, mid]);
        self.show_speeds();
        self.save_prefs();
    }

    /// 曲线图的纵轴。
    fn show_speeds(&self) {
        self.lists.ranges.set(self.ranges);
        for (list, range) in self.lists.rpm.iter().zip(&self.ranges) {
            list.set_vec(speed_labels(range, self.chart_rpm));
        }
        let xgm = speed_labels(&XGM_RANGE, self.chart_rpm);
        self.lists.xgm_rpm.set_vec(xgm);
    }

    /// `FormatFan`：读数高于记住的最高转速时记下新的。
    fn raise_fan_max(&mut self, sensors: &crate::snapshot::Sensors) {
        let mut raised = false;
        for (fan, raw) in [sensors.cpu_fan, sensors.gpu_fan, sensors.mid_fan]
            .into_iter()
            .enumerate()
        {
            let reading = raw.and_then(|raw| format_fan(raw, self.ranges[fan].max, true));
            if let Some(max) = reading.and_then(|reading| reading.new_max) {
                match fan {
                    2 => self.prefs.fan_max_mid = Some(max),
                    fan => self.prefs.fan_max[fan] = Some(max),
                }
                self.ranges[fan].max = max;
                raised = true;
            }
        }
        if raised {
            self.show_speeds();
            self.save_prefs();
        }
    }

    /// `FormatFan`：转速，或相对最高转速的百分比；没有读数时为空。
    fn fan_text(&self, fan: usize, raw: Option<i32>, rpm: bool) -> SharedString {
        raw.and_then(|raw| format_fan(raw, self.ranges[fan].max, rpm))
            .map_or_else(SharedString::new, |reading| reading.text.into())
    }

    /// 转速换算成曲线图的百分比，与纵轴标签使用同一范围；未知为 -1。
    fn fan_percent(&self, fan: usize, raw: Option<i32>) -> i32 {
        let range = self.ranges[fan];
        match raw {
            Some(0) => 0,
            Some(raw) if raw > 0 => {
                ((raw - range.min) * 100 / (range.max - range.min).max(1)).clamp(0, 100)
            }
            _ => -1,
        }
    }

    fn status(&self) -> Status {
        let control = &self.control;
        let mode = control.mode();
        let settings = control.settings();
        let known = *control.known();
        let (key_level, key_mode) = control.keyboard();
        let tuning = control.tuning_limits();
        let temperature_limit = settings.temperature_limit.unwrap_or(tuning.default_temp);
        let (sustained, slow) = settings.power.unwrap_or_else(|| control.default_power());
        let firmware = control.firmware().unwrap_or_default();
        let (visual_mode, visual_temp) = control.visual();
        let look = control.look();
        let effects = control.has_light_modes();
        let colors = effects && !control.white_light();
        let acpi = (control.model.is_tuf() || control.model.is_vivo_zen_pro())
            && !control.model.dynamic_lighting_only();
        let (matrix, matrix_brightness, matrix_running) = self.gadgets.matrix_state();
        let ally = self.gadgets.ally_state;
        let bounds = nvidia_reader::clock_bounds();
        let overlay_look = Look::load(control, &self.prefs.overlay);
        let mut status = Status {
            matrix,
            matrix_brightness,
            matrix_running,
            ally: self.gadgets.ally.is_some(),
            controller: match ally.mode {
                1 => "Gamepad",
                3 => "Mouse",
                -1 => "Skip",
                _ => "Auto",
            }
            .into(),
            fps_limit: fps_text(ally.fps_limit).into(),
            fps_limited: ally.fps_limit > 0,
            auto_tdp: ally.auto_tdp,
            xgm: -1,
            has_xgm_fan: self.curves.xgm.is_some(),
            xgm_light: if control.xgm_found() {
                i32::from(control.xgm_light())
            } else {
                -1
            },
            amd_igpu: control.model.is_amd_igpu() || self.gadgets.ally.is_some(),
            model: display_model(&control.model.model).into(),
            cpu_name: self.cpu_name.as_str().into(),
            font: self.font.into(),
            bios: control.model.bios.replace('.', " ").into(),
            synced: self.gadgets.synced(),
            cpu_temp: -1,
            gpu_temp: -1,
            cpu_fan: -1,
            gpu_fan: -1,
            mid_fan: -1,
            has_mid: firmware.mid_fan,
            gpu: -1,
            power_mode: -1,
            boost: -1,
            aspm: -1,
            standby_net: -1,
            boot_sound: -1,
            hibernate: -1,
            mode,
            mode_base: control.base(),
            mode_index: position(&control.mode_list(), mode),
            mode_name: control.mode_name(mode).into(),
            mode_proof: proof(known.mode),
            gpu_auto: self.prefs.gpu_auto,
            screen_auto: self.prefs.screen_auto,
            pawn: self.pawn,
            side: self.side_page(),
            amd: control.cpu.amd,
            undervolts: control.cpu.undervolts(),
            undervolts_igpu: control.cpu.undervolts_igpu(),
            temp_min: tuning.min_temp,
            temp_max: tuning.default_temp,
            undervolt_min: tuning.min_cpu_uv,
            undervolt_max: tuning.max_cpu_uv,
            igpu_min: tuning.min_igpu_uv,
            igpu_max: tuning.max_igpu_uv,
            igpu_undervolt: settings.igpu_undervolt,
            tuning_note: self.tuning_note.as_str().into(),
            undervolt: settings.undervolt,
            temp_limit: temperature_limit,
            auto_tuning: settings.apply_tuning,
            tuning_applied: control.tuning_applied(&settings),
            power_total: sustained,
            power_slow: slow,
            power_watts: control.custom_watts(&settings),
            power_known: firmware.has_power() || control.smu_power(),
            total_known: firmware.apu_power || control.smu_power(),
            smu_power: control.smu_power(),
            second_cpu: firmware.cpu_power,
            total_min: firmware.total_range.0,
            total_max: firmware.total_range.1,
            second_min: firmware.second_range().0,
            second_max: firmware.second_range().1,
            apply_power: settings.apply_power,
            apply_fans: settings.apply_fans,
            key_level,
            key_effects: effects,
            key_color: colors,
            key_color2: colors && has_second_color(key_mode, acpi),
            key_random: has_random_color(key_mode),
            key_custom: key_mode == CUSTOM,
            dynamic_lighting: control.dynamic_lighting_conflict(),
            ambient_light: control.ambient_light(),
            rear: control.model.is_z13(),
            rear_mode: position(&REAR_MODES, look.rear),
            key_zones: control.light_zones(),
            key_mode: position(&control.light_modes(), key_mode),
            key_proof: proof(known.keyboard),
            charge_limit: control.charge_limit(),
            charge_full: control.memory().charge_full,
            charge_proof: proof(known.charge),
            startup: self.startup,
            key_timeout_ac: self.prefs.keyboard_timeout[0],
            key_timeout_battery: self.prefs.keyboard_timeout[1],
            key_speed: look.speed,
            key_power: control.light_power(),
            stop_gpu_apps: self.prefs.stop_gpu_apps,
            nvidia_services: self.prefs.nvidia_services,
            usbc_eco: self.prefs.usbc_eco,
            clamshell: self.prefs.clamshell.is_some(),
            asus_services: self.asus_services.1 as i32,
            asus_installed: self.asus_services.0 as i32,
            overlay: self.prefs.overlay.on,
            overlay_games: self.prefs.overlay.games_only,
            overlay_mode: self.prefs.overlay.mode,
            overlay_size: self.prefs.overlay.size,
            overlay_opacity: (overlay_look.alpha * 100 + 127) / 255,
            overlay_battery: overlay_look.battery,
            overlay_cpu_color: overlay_look.cpu,
            overlay_gpu_color: overlay_look.gpu,
            overlay_cpu_hex: format!("#{:06X}", overlay_look.cpu).into(),
            overlay_gpu_hex: format!("#{:06X}", overlay_look.gpu).into(),
            overlay_blocks: overlay_data::BLOCKS
                .iter()
                .enumerate()
                .filter(|(_, block)| self.prefs.overlay.shows(block))
                .map(|(index, _)| 1 << index)
                .sum(),
            fn_lock: i32::from(self.prefs.fn_lock),
            visual: visual_mode as i32,
            visual_temp: visual_temp as i32,
            visual_supported: !self.gamuts.is_empty()
                && !control.is("hide_visual")
                && visual::splendid_path().is_some(),
            vivo: control.model.is_vivo_zen_pro(),
            color_profiles: self.color_profiles,
            energy_saver: self.energy_saver,
            armoury: self.armoury,
            gpu_error: self.gpu_error.clone().unwrap_or_default().into(),
            core_min: bounds.min_core,
            core_max: bounds.max_core,
            memory_min: bounds.min_memory,
            memory_max: bounds.max_memory,
            clock_min: bounds.min_clock,
            fahrenheit: status_format::fahrenheit(),
            charge_watt: control.is("charge_watt"),
            gamut: position(
                &self.gamuts.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
                control.gamut(),
            ),
            dimming: if control.is_oled() && !control.is("hide_visual") {
                control.dimming().get()
            } else {
                -1
            },
            amd_oled: visual::blocked_by_amd(),
            visual_forced: control.force_visual.load(Ordering::Acquire),
            min_hz: control.min_rate() as i32,
            screen_on: true,
            miniled: -1,
            hdr_control: -1,
            fhd: -1,
            key_kind: Extras::of(&control.model) as i32,
            e_core: self.cores.0,
            p_core: self.cores.1,
            donate_badge: match (self.donate.badge(), self.donate_popped) {
                _ if self.donate_thanks => 0,
                ((badge, _), true) => badge,
                ((_, from), false) => from,
            },
            donate_thanks: self.donate_thanks,
            no_gpu_model: control.no_gpu(),
            can_calibrate: firmware.fan_curve,
            still: !animations_enabled(),
            flat: interface::flat_theme(control.text("theme").as_deref()),
            topmost: self.prefs.topmost,
            admin: control.administrator,
            writable: control.writable(),
            locked: control.locked(),
            version: self_update::VERSION.into(),
            update: self
                .release
                .as_ref()
                .map_or_else(SharedString::new, |found| {
                    let wait = if self.updating { " …" } else { "" };
                    format!("{} → {}{wait}", self_update::VERSION, found.version).into()
                }),
            ..Status::default()
        };
        if control.firmware().is_none() {
            status.note = no_firmware().into();
        }
        let Some(snapshot) = &self.snapshot else {
            return status;
        };
        let (sensors, settings) = (&snapshot.sensors, &snapshot.settings);
        let rpm = |raw: Option<i32>| raw.filter(|raw| *raw >= 0).map_or(-1, |raw| raw * 100);
        status.cpu_temp = sensors.cpu_temperature.filter(|t| *t > 0).unwrap_or(-1);
        status.gpu_temp = snapshot.gpu_temperature().unwrap_or(-1);
        status.cpu_fan = rpm(sensors.cpu_fan);
        status.gpu_fan = rpm(sensors.gpu_fan);
        status.mid_fan = rpm(sensors.mid_fan);
        // `fan_rpm`，默认显示转速。
        let in_rpm = control.option("fan_rpm") != Some(0);
        status.cpu_fan_text = self.fan_text(0, sensors.cpu_fan, in_rpm);
        status.gpu_fan_text = self.fan_text(1, sensors.gpu_fan, in_rpm);
        status.mid_fan_text = self.fan_text(2, sensors.mid_fan, in_rpm);
        status.xgm = if control.xgm_test() {
            0
        } else {
            settings.xgm.map_or(-1, i32::from)
        };
        status.cpu_load = sensors.cpu_usage.map_or(0, i32::from);
        status.cpu_watts = sensors.cpu_power.unwrap_or(0.0) as f32;
        status.gpu_watts = sensors.nvidia.and_then(|n| n.power_w).unwrap_or(0.0);
        status.charge_wh = snapshot.sensors.battery.map_or(0.0, |battery| {
            battery.remaining_capacity_mwh as f32 / 1000.0
        });
        status.charge = snapshot.charge_percent().unwrap_or(0.0) as f32;
        status.gpu_supported = matches!(settings.gpu_eco, Some(0 | 1));
        status.mux_supported = matches!(settings.gpu_mux, Some(0 | 1));
        // `InitGPUMode`、`VisualiseGPUButtons`；ROG Ally 用自己的一行。
        if !status.ally {
            let modes = status.gpu_supported || status.mux_supported;
            status.no_gpu = control.no_gpu() || (!modes && status.gpu_fan < 0);
            status.stop_gpu = !status.gpu_supported;
        }
        status.gpu_direct = status.gpu_supported && control.model.is_always_ultimate();
        status.gpu = match (settings.gpu_mux, settings.gpu_eco) {
            (Some(0), _) => 2,
            (_, Some(eco @ (0 | 1))) => eco,
            (Some(1), _) => 0,
            _ => -1,
        };
        if let Some((current, max)) = settings.refresh {
            status.hz = current as i32;
            status.max_hz = control.max_rate(max) as i32;
        } else if let Some(max) = control.option("max_frequency").filter(|max| *max > 0) {
            // 内屏关着时用上次记下的。
            status.max_hz = max;
        }
        status.screen_on = settings.refresh.is_some();
        let screen = settings.screen;
        status.overdrive = screen.overdrive == 1;
        status.overdrive_setting = screen.overdrive_supported && !control.is("no_overdrive");
        status.hdr = screen.hdr;
        status.advanced_color = screen.hdr || screen.acm;
        if screen.has_miniled() {
            status.miniled = screen.miniled_level();
            status.miniled_zones = screen.miniled[0] < 0;
        }
        status.hdr_control = screen.hdr_control;
        status.fhd = screen.fhd;
        status.power_mode = settings.power_mode.map_or(-1, PowerMode::index);
        status.power_flow = sensors
            .battery
            .map(|battery| f64::from(battery.rate_mw) / 1000.0)
            .filter(|watts| watts.abs() >= 0.05)
            .map(|watts| {
                let (charging, watts) = (watts > 0.0, format!("{:.1}W", watts.abs()));
                if charging {
                    t!("Charging: {watts}", "充電：{watts}", "充电：{watts}")
                } else {
                    t!("Discharging: {watts}", "放電：{watts}", "放电：{watts}")
                }
            })
            .unwrap_or_default()
            .into();
        let first = |value: Option<(u32, u32)>| value.map_or(-1, |(ac, _)| ac as i32);
        status.boost = first(settings.boost);
        // 源码的这两个勾选框显示记住的选择，不是计划现在的值；勾上是 0。
        let kept = |value, key, other| match first(value) {
            -1 => -1,
            _ if control.option(key) == Some(0) => other,
            _ => 0,
        };
        status.aspm = kept(settings.pcie, "aspm", 2);
        status.standby_net = kept(settings.standby_network, "standby_networking", 1);
        status.health = match sensors.battery_health {
            // `Math.Round(batteryHealth, 1)`；-1 是未知。
            health if health > 0.0 => format!("{}%", (health * 10.0).round() / 10.0).into(),
            _ => SharedString::new(),
        };
        status.hibernate = settings
            .hibernate_after
            .map_or(-1, |(_, seconds)| (seconds / 60) as i32);
        status.boot_sound = settings
            .boot_sound
            .filter(|value| matches!(value, 0 | 1))
            .unwrap_or(-1);
        // 独显休眠时显示记住的值；改动时会唤醒它。
        let stored = self.control.settings();
        let (core, memory) = stored.clocks.unwrap_or_default();
        let clocks = (core, memory, stored.clock_limit.unwrap_or(0));
        let (core, memory, limit) = settings.clocks.unwrap_or(clocks);
        status.clocks_known = control.has_clocks() && status.gpu != 1;
        status.gpu_name = snapshot.gpu_name.as_str().into();
        status.no_offsets = settings.no_offsets;
        status.gpu_core = core;
        status.gpu_memory = memory;
        status.gpu_clock_limit = limit;
        if let (true, Some(found)) = (status.note.is_empty(), &settings.foreign_writer) {
            status.note = t!(
                "{found} is running. It changes the same settings, so writing here is blocked until you close it.",
                "{found} 正在執行，會變更相同的設定。關閉它之後才能在這裡寫入。",
                "{found} 正在运行，会更改相同的设置。关闭它之后才能在这里写入。"
            )
            .into();
        }
        status
    }

    /// 把全部状态写到每个窗口。
    fn push(&mut self) {
        self.save_memory();
        let status = self.status();
        self.show_extras(status.clocks_known);
        self.show_lights();
        self.show_modes();
        let sensors = self.snapshot.as_ref().map(|snapshot| &snapshot.sensors);
        let [cpu, gpu, mid] = [
            sensors.and_then(|sensors| sensors.cpu_fan),
            sensors.and_then(|sensors| sensors.gpu_fan),
            sensors.and_then(|sensors| sensors.mid_fan),
        ];
        let (cpu, gpu, mid) = (
            self.fan_percent(0, cpu),
            self.fan_percent(1, gpu),
            self.fan_percent(2, mid),
        );
        let long = self.busy.as_ref().filter(|(request, ..)| request.long());
        let (busy, seconds) = long.map_or_else(
            || (SharedString::new(), 0),
            |(_, what, since)| (what.into(), since.elapsed().as_secs() as i32),
        );
        let clamp = self.control.clamps_fans();
        let debug = self.control.is("debug");
        let ui_mode = self.control.text("ui_mode");
        let dark = interface::dark_theme(ui_mode.as_deref(), crate::care::dark_taskbar);
        FORCED_DARK.store(dark.map_or(-1, i32::from), Ordering::Release);
        let fill = |app: App, view: View| {
            if let Some(dark) = dark {
                app.invoke_set_dark(dark);
            }
            app.set_status(status.clone());
            app.set_cpu_fan_percent(cpu);
            app.set_clamp(clamp);
            app.set_gpu_fan_percent(gpu);
            app.set_mid_fan_percent(mid);
            app.set_chart_rpm(self.chart_rpm);
            app.set_busy(busy.clone());
            app.set_busy_seconds(seconds);
            app.set_debug(debug);
            app.set_acpi_result(self.acpi_result.as_str().into());
            let mut dialog = self.dialog.clone();
            dialog.open &= self.dialog_view == view;
            app.set_dialog(dialog);
        };
        if let Some(window) = &self.classic {
            fill(window.global(), View::Classic);
        }
        if let Some(window) = &self.fans {
            fill(window.global(), View::Fans);
        }
        if let Some(window) = &self.extra {
            fill(window.global(), View::Extra);
        }
        if let Some(window) = &self.overlay_settings {
            fill(window.global(), View::Overlay);
        }
        if let Some(window) = &self.gadgets.window {
            fill(window.global(), View::Device);
        }
        if let Some(window) = &self.updates {
            fill(window.global(), View::Updates);
            let rows = self.lists.bios.iter().chain(self.lists.drivers.iter());
            let app = window.global::<App>();
            app.set_new_updates(rows.filter(|row| row.state == 1).count() as i32);
            app.set_updates_loading(self.checking > 0);
            app.set_updates_error(self.updates_error.as_str().into());
            app.set_serial(self.serial.as_str().into());
        }
        if let Some(window) = &self.panel {
            fill(window.global(), View::Panel);
        }
        if let Some(window) = &self.modern {
            fill(window.global(), View::Modern);
        }
        self.tray.set_overlay(status.overlay);
        self.tray.set_overlay_games(status.overlay_games);
        self.tray.set_classic(self.prefs.classic);
        self.tray.set_eco(status.gpu == 1);
        self.tray.set_icon_mode(self.control.is("icon_mode"));
        self.tray.set_bw_icon(self.control.is("bw_icon"));
        self.tray.set_mode_base(status.mode_base);
        self.tray.set_dark(crate::care::dark_taskbar());
        self.tray.set_mode(status.mode_index);
        self.tray.set_gpu(status.gpu);
        self.tray.set_gpu_auto(status.gpu_auto);
        // `HideGPUModes`：没有独显时菜单里也没有这一组。
        self.tray
            .set_gpu_supported(status.gpu_supported && !status.no_gpu);
        self.tray
            .set_mux_supported(status.mux_supported && !status.no_gpu);
        self.tray.set_writable(status.writable);
        self.tray.set_switching(!busy.is_empty());
        let tip = self.snapshot.as_ref().map(|snapshot| {
            let battery = snapshot.sensors.battery;
            status_format::tray_tip(
                (status.cpu_temp, &status.cpu_fan_text),
                (status.gpu_temp, &status.gpu_fan_text),
                battery.map_or(0, |battery| battery.rate_mw),
            )
        });
        let tip = tip.unwrap_or_else(|| String::from("GHelper_Rust"));
        self.tray.set_summary(tip.into());
    }

    fn message(&mut self, view: View, title: String, body: String) {
        self.dialog = Dialog {
            open: true,
            kind: 1,
            title: title.into(),
            body: body.into(),
            detail: SharedString::new(),
        };
        self.dialog_view = view;
        self.push();
    }

    fn act(&mut self, view: View, id: &str, first: i32, second: i32) {
        let plan = |setting: PlanSetting, value: i32| {
            read_plan_setting(setting)
                .map(|now| Action::Plan(setting, setting.target(value as u32, now)))
        };
        let action = match id {
            "self-update" => return self.update_self(),
            "open-log" => {
                if let Some(path) = journal::path("log.txt").filter(|path| path.exists()) {
                    open_path(&path.to_string_lossy());
                } else {
                    self.message(
                        view,
                        t!("The log is empty", "日誌是空的", "日志是空的"),
                        t!(
                            "Changes and errors are recorded here once there are any.",
                            "有改動或錯誤時會記錄在這裡。",
                            "有改动或错误时会记录在这里。"
                        ),
                    );
                }
                return;
            }
            "scan" => return start_scan(view),
            "matrix-brightness" => return self.set_matrix("matrix_brightness", first),
            "matrix-running" => return self.set_matrix("matrix_running", first),
            "controller-mode" => return self.gadgets.send_ally(AllyCommand::ToggleMode),
            "fps-limit" => return self.gadgets.send_ally(AllyCommand::ToggleFps(false)),
            "auto-tdp" => return self.gadgets.send_ally(AllyCommand::ToggleAutoTdp),
            "xgm" => return self.toggle_xgm(Some(view)),
            "xgm-light" => {
                self.control
                    .remember(|memory| memory.xgm_light = Some(first == 1));
                self.background("XG Mobile", move |control| {
                    control.set_xgm_light(first == 1)
                });
                return self.push();
            }
            // 捐款按钮的右键菜单：已经捐过、不感兴趣。
            "donated" => {
                self.control.set_option("donate_dismissed", 1);
                self.donate.dismissed = true;
                self.donate_thanks |= first == 1;
                return self.push();
            }
            "topmost" => {
                self.prefs.topmost = first == 1;
                self.save_prefs();
                return self.push();
            }
            "fn-lock" => {
                return self.toggle_fn_lock();
            }
            "fan-rpm" => {
                let rpm = self.control.option("fan_rpm") != Some(0);
                self.control.set_option("fan_rpm", i32::from(!rpm));
                let _ = self.reader.send(());
                return self.push();
            }
            "chart-rpm" => {
                self.chart_rpm = !self.chart_rpm;
                self.show_speeds();
                return self.push();
            }
            // 只关闭程序，不写固件，所以不看能不能写入。
            "stop-gpu" => {
                let control = Arc::clone(&self.control);
                std::thread::spawn(move || log("GPU apps", control.stop_gpu_programs()));
                return;
            }
            "stop-gpu-apps" | "nvidia-services" | "usbc-eco" => {
                match id {
                    "stop-gpu-apps" => self.prefs.stop_gpu_apps = first == 1,
                    "nvidia-services" => self.prefs.nvidia_services = first == 1,
                    _ => self.prefs.usbc_eco = first == 1,
                }
                self.share_gpu_options();
                self.save_prefs();
                return self.push();
            }
            "overlay" => {
                self.prefs.overlay.on = first == 1;
                self.save_prefs();
                self.show_overlay();
                return self.push();
            }
            "overlay-toggle" => return self.toggle_overlay(false),
            "overlay-color" => return self.set_overlay_color(first, second),
            "overlay-reset" => return self.reset_overlay(),
            "overlay-opacity" => {
                let alpha = (first.clamp(0, 100) * 255 + 50) / 100;
                self.control.set_option("overlay_alpha", alpha);
                self.refresh_overlay();
                return self.push();
            }
            "overlay-battery" => {
                let mode = self.prefs.overlay.mode;
                let state = Look::load(&self.control, &self.prefs.overlay).battery;
                let state = overlay_data::next_battery_state(state);
                self.control.set_option(&overlay::battery_key(mode), state);
                self.refresh_overlay();
                return self.push();
            }
            "overlay-games" | "overlay-mode" | "overlay-size" | "overlay-block" => {
                let overlay = &mut self.prefs.overlay;
                match id {
                    "overlay-games" => overlay.games_only = first == 1,
                    "overlay-mode" => overlay.mode = first.clamp(0, 3),
                    "overlay-size" => overlay.size = first.clamp(35, 300),
                    _ => overlay.set_block(overlay_data::BLOCKS[first as usize], second == 1),
                }
                self.save_prefs();
                if id == "overlay-games" {
                    // `ToggleOverlayGameOnly`：关掉再打开，重新认一次游戏。
                    self.stop_overlay();
                    self.show_overlay();
                }
                self.refresh_overlay();
                return self.push();
            }
            "calibrate" => Ok(Action::CalibrateFans),
            "dimming" => {
                self.set_dimming(Some(first), 0);
                return;
            }
            "energy-saver" => {
                return self.background("energy saver", |_| care::stop_energy_saver());
            }
            "battery-report" => {
                return self.background("battery report", |_| care::battery_report());
            }
            "bw-icon" | "icon-mode" => {
                self.control
                    .set_option(&id.replace('-', "_"), i32::from(first == 1));
                return self.push();
            }
            "charge-watt" => {
                let on = !self.control.is("charge_watt");
                self.control.set_option("charge_watt", i32::from(on));
                return self.push();
            }
            "gpu-error" => {
                self.check_gpu();
                return open_path("devmgmt.msc");
            }
            "armoury" => {
                self.dialog = Dialog {
                    open: true,
                    kind: UNINSTALLER,
                    title: "Armoury Crate".into(),
                    body: t!(
                        "Armoury Crate is active, download official uninstaller app?",
                        "Armoury Crate 正在執行，要下載官方的解除安裝程式嗎？",
                        "Armoury Crate 正在运行，要下载官方的卸载程序吗？"
                    )
                    .into(),
                    detail: SharedString::new(),
                };
                self.dialog_view = view;
                return self.push();
            }
            "dynamic-lighting" => return dynamic_lighting::open_settings(),
            "amd-oled" => return self.stop_oled_power(),
            "color-profiles" => return self.install_colors(),
            // 点开被 HDR 挡住的画面设置。
            "force-visual" => {
                self.control.force_visual.store(true, Ordering::Release);
                return self.push();
            }
            "clamshell" => {
                let previous = self.prefs.clamshell.take();
                if first == 1 {
                    // 源码把原来的 0 当作睡眠恢复；这里原样恢复，不改掉用户自己设的“不动作”。
                    match read_plan_setting(PlanSetting::LidAction) {
                        Ok((action, _)) => {
                            self.prefs.clamshell = Some(action);
                            self.apply_clamshell();
                        }
                        Err(error) => journal::write(&format!("clamshell: {error}")),
                    }
                } else if let Some(action) = previous {
                    self.set_lid(action);
                }
                self.save_prefs();
                return self.push();
            }
            "gpu-auto" => {
                // `ButtonOptimized_Click`：再按一次关闭。
                self.prefs.gpu_auto = !self.prefs.gpu_auto;
                self.save_prefs();
                if self.prefs.gpu_auto && self.control.gpu_direct() {
                    // `AutoGPUMode(optimized)`：先离开独显直连。
                    self.propose(Request::new(Some(view), Action::GpuMux(1)));
                } else if self.prefs.gpu_auto {
                    self.apply_gpu_auto(Duration::ZERO);
                }
                return self.push();
            }
            "screen-auto" => {
                self.prefs.screen_auto = true;
                self.save_prefs();
                self.apply_screen(true);
                return self.push();
            }
            "apply-fans" | "apply-power" => {
                let curves = self.curves;
                let default_power = self.control.default_power();
                self.control.edit_mode(|settings| {
                    if id == "apply-fans" {
                        settings.fans.get_or_insert(curves.main);
                        settings.mid_fan = settings.mid_fan.or(curves.mid);
                        settings.xgm_fan = settings.xgm_fan.or(curves.xgm);
                        settings.apply_fans = first == 1;
                    } else {
                        settings.power.get_or_insert(default_power);
                        settings.apply_power = first == 1;
                    }
                });
                if let Err(reason) = self.control.gate() {
                    return self.refuse(view, reason);
                }
                let before = self.cycled_from.take().unwrap_or(self.control.mode());
                self.mode_timer.stop();
                self.mode_asked = true;
                self.apply_mode(before);
                // 源码勾选时不为功耗重开自己，要到拖动滑杆才会；这里先说明原因。
                if id == "apply-power" && first == 1 && self.control.smu_power() {
                    let reason = if !self.pawn {
                        smu::not_installed()
                    } else if !self.control.administrator {
                        smu::needs_administrator()
                    } else {
                        return;
                    };
                    self.refuse(view, reason);
                }
                return;
            }
            "read-limits" => {
                let control = Arc::clone(&self.control);
                std::thread::spawn(move || {
                    let line = control.read_limits().unwrap_or_else(|error| error);
                    post(move |core| {
                        core.tuning_note = line;
                        core.push();
                    });
                });
                return;
            }
            "undervolt" | "igpu-undervolt" | "temp-limit" => {
                // 只记下来；按“套用”才写入，自动套用随之关闭。
                let default = self.control.tuning_limits().default_temp;
                self.control.edit_mode(|settings| {
                    if id == "undervolt" {
                        settings.undervolt = first;
                    } else if id == "igpu-undervolt" {
                        settings.igpu_undervolt = first;
                    } else {
                        settings.temperature_limit = (first < default).then_some(first);
                    }
                    settings.apply_tuning = false;
                });
                return self.push();
            }
            "bind" => {
                let slot = first as usize;
                match Extras::of(&self.control.model).chosen(slot, second as usize) {
                    Some(action) => {
                        let name = keys::SLOTS[slot].to_owned();
                        self.prefs.keys.insert(name, action.to_owned());
                    }
                    None => self.reset_key(keys::SLOTS[slot]),
                }
                self.save_prefs();
                self.show_bindings();
                return self.apply_mkeys(false);
            }
            "bind-reset" => {
                // 源码只清除 M1 至 M5。
                for name in ["m1", "m2", "m3", "m4", "m5"] {
                    self.reset_key(name);
                    self.prefs.custom.remove(name);
                    if self.custom_command(name).is_some() {
                        self.prefs.custom.insert(name.to_owned(), String::new());
                    }
                }
                self.save_prefs();
                self.show_bindings();
                return self.apply_mkeys(true);
            }
            "key-timeout" => {
                self.prefs.keyboard_timeout[first as usize] = second;
                self.save_prefs();
                return self.push();
            }
            "mode" => return self.set_mode(Some(view), first, None),
            // `ComboModes_SelectedValueChanged`：选中当前的没有反应。
            "mode-pick" => {
                return match self.control.mode_list().get(first as usize) {
                    Some(mode) if *mode != self.control.mode() => {
                        self.set_mode(Some(view), *mode, None);
                    }
                    _ => self.push(),
                };
            }
            // `ButtonAdd_Click`：编号用完时重新套用当前模式。
            "mode-add" => {
                if let Err(reason) = self.control.gate() {
                    return self.refuse(view, reason);
                }
                let mode = self.control.add_mode();
                return self.set_mode(
                    Some(view),
                    mode.unwrap_or_else(|| self.control.mode()),
                    None,
                );
            }
            "mode-remove" => return self.remove_mode(view),
            "gpu" => Ok(self.gpu_action(first)),
            "refresh" => Ok(Action::Refresh(first as u32)),
            "visual" => Ok(Action::Visual(first as usize, second as usize)),
            "key-level" => Ok(Action::Keyboard(KeyboardLight::Level(first))),
            "key-mode" => self
                .control
                .light_modes()
                .get(first as usize)
                .map(|mode| Action::Keyboard(KeyboardLight::Mode(*mode)))
                .ok_or_else(String::new),
            "key-speed" => Ok(Action::Keyboard(KeyboardLight::Speed(first))),
            "key-color" => Ok(Action::Keyboard(KeyboardLight::Color(
                first as usize,
                second,
            ))),
            "rear-mode" => REAR_MODES
                .get(first as usize)
                .map(|mode| Action::Keyboard(KeyboardLight::Rear(*mode)))
                .ok_or_else(String::new),
            "key-power" => Ok(Action::Keyboard(KeyboardLight::Power(first))),
            "asus-services" => Ok(Action::AsusServices(first == 1)),
            "charge" => Ok(Action::ChargeLimit(first)),
            "startup" => Ok(Action::Startup(first == 1)),
            "charge-full" => Ok(Action::ChargeFull(first == 1)),
            "power-mode" => Ok(Action::PowerMode(PowerMode::from_index(first))),
            // 这三项先记下来：源码就算不用改 Windows 也保存用户的选择。
            "boost" | "aspm" | "standby-net" => {
                if let Err(reason) = self.control.gate() {
                    return self.refuse(view, reason);
                }
                let action = match id {
                    "boost" => plan(PlanSetting::Boost, first),
                    "aspm" => plan(PlanSetting::PcieLinkState, first),
                    _ => {
                        let value = if first == 0 { (0, 0) } else { (1, 2) };
                        Ok(Action::Plan(PlanSetting::StandbyNetwork, value))
                    }
                };
                if let Ok(Action::Plan(setting, value)) = action {
                    self.control.keep_plan(setting, value);
                }
                // `SetBalancedASPM`。
                if id == "aspm" && !balanced_plan() {
                    return self.push();
                }
                action
            }
            "fan-clamp" => {
                self.control.set_option("fan_clamp", first);
                return self.push();
            }
            "hibernate" => plan(PlanSetting::HibernateAfter, first * 60),
            "boot-sound" => Ok(Action::BootSound(first == 1)),
            "power-limit" => Ok(Action::PowerLimit(first, second)),
            "extra" => Extra::ALL
                .get(first as usize)
                .map(|extra| Action::Extra(*extra, second))
                .ok_or_else(String::new),
            // `SetRyzen(true)`。
            "apply-tuning" if !self.control.administrator => {
                return match self.control.gate() {
                    Ok(()) => elevate::ask(elevate::TUNING),
                    Err(reason) => self.refuse(view, reason),
                };
            }
            "apply-tuning" => Ok(Action::ApplyTuning),
            "auto-tuning" => Ok(Action::AutoTuning(first == 1)),
            "clock-offsets" => Ok(Action::ClockOffsets(first, second)),
            "clock-limit" => Ok(Action::ClockLimit(first)),
            "fans" => Ok(Action::Fans(self.curves)),
            "fans-factory" => Ok(Action::FactoryDefaults),
            _ => match self.option_action(id, first, second) {
                Some(choice) => Ok(Action::Option(choice)),
                None => return,
            },
        };
        if let Ok(Action::Refresh(rate)) = action {
            // `Button60Hz_Click`、`Button120Hz_Click`。
            self.write_overdrive(Some(i32::from(rate > self.control.min_rate())));
            clear_asus_refresh(self.control.administrator);
        }
        // 自动切换开着时，再点当前值只表示改为手动。
        let auto = match id {
            "gpu" if self.prefs.gpu_auto => Some(Auto::Gpu),
            "refresh" if self.prefs.screen_auto => Some(Auto::Screen),
            _ => None,
        };
        let current = self.status();
        let unchanged = match auto {
            Some(Auto::Gpu) => current.gpu == first,
            Some(Auto::Screen) => current.hz == first,
            None => false,
        };
        if let (Some(auto), true) = (auto, unchanged) {
            return self.end_auto(auto);
        }
        match action {
            Ok(action) => self.propose(Request {
                ends_auto: auto,
                ..Request::new(Some(view), action)
            }),
            Err(error) => self.refuse(view, error),
        }
    }

    /// `ToggleXGM`：接通不问；断开时先还原风扇、关掉占用它的程序，从窗口来的再问一次。
    fn toggle_xgm(&mut self, view: Option<View>) {
        let request = move |enable: bool| Request {
            asks: view.is_some() && !enable,
            ..Request::new(view, Action::XgMobile(enable))
        };
        let control = Arc::clone(&self.control);
        if self.busy.is_some() || !control.writable() {
            return;
        }
        std::thread::spawn(move || match control.xgm_state() {
            Some(true) => {
                control.prepare_xgm_stop();
                post(move |core| core.propose(request(false)));
            }
            Some(false) => post(move |core| core.propose(request(true))),
            None => {}
        });
    }

    /// 0 Standard、1 Eco、2 Ultimate。离开 Ultimate 时只写 MUX，重启后是 Standard。
    fn gpu_action(&self, mode: i32) -> Action {
        if mode == 2 {
            Action::GpuMux(0)
        } else if self.control.gpu_direct() {
            Action::GpuMux(1)
        } else {
            Action::GpuEco(mode)
        }
    }

    fn end_auto(&mut self, auto: Auto) {
        match auto {
            Auto::Gpu => self.prefs.gpu_auto = false,
            Auto::Screen => self.prefs.screen_auto = false,
        }
        self.save_prefs();
        self.push();
    }

    fn refuse(&mut self, view: View, reason: String) {
        self.message(
            view,
            t!("Nothing was written", "沒有寫入", "没有写入"),
            reason,
        );
    }

    fn propose(&mut self, request: Request) {
        if let Action::PerformanceMode(mode) = request.action {
            return self.set_mode(request.view, mode, request.undoes);
        }
        if let Some(auto) = request.ends_auto {
            self.end_auto(auto);
        }
        if self.busy.is_some() {
            self.queue.retain(|waiting| !request.replaces(waiting));
            self.queue.push(request);
            return;
        }
        match self.control.prepare(request.action) {
            Ok(proposal) if request.asks => {
                let restarts = restarts(request.action);
                let view = request.view;
                self.dialog = Dialog {
                    open: true,
                    kind: if restarts { 2 } else { 0 },
                    title: proposal.title.as_str().into(),
                    body: proposal.body.as_str().into(),
                    detail: proposal.detail.as_str().into(),
                };
                self.pending = Some((request, proposal));
                // 从托盘菜单或快捷键来时主窗口可能没有打开。
                if view.is_none_or(|view| view == self.main_view()) {
                    self.show_main();
                }
                self.dialog_view = view.unwrap_or_else(|| self.main_view());
                self.push();
            }
            Ok(proposal) => self.start(request, proposal),
            Err(reason) => {
                self.edited = false;
                self.show_known_curves();
                match request.view {
                    // 已经是这个值：和源码一样没有反应。
                    _ if reason.is_empty() => self.push(),
                    Some(view) => self.refuse(view, reason),
                    None => {
                        journal::write(&format!("{:?}: {reason}", request.action));
                        self.push();
                    }
                }
                self.next();
            }
        }
    }

    /// 执行排在后面的请求。
    fn next(&mut self) {
        if self.busy.is_none() && !self.queue.is_empty() {
            let request = self.queue.remove(0);
            self.propose(request);
        }
    }

    /// `SetPerformanceMode`：立刻选中，在后台写入；再选一次会取消还没写完的。
    fn set_mode(&mut self, view: Option<View>, mode: i32, undoes: Option<usize>) {
        if let Err(reason) = self.control.gate() {
            match view {
                Some(view) => self.refuse(view, reason),
                None => journal::write(&format!("mode: {reason}")),
            }
            return;
        }
        let before = self.cycled_from.take().unwrap_or(self.control.mode());
        self.mode_timer.stop();
        self.control.select_mode(mode);
        self.mode_asked = true;
        if let Some(entry) = undoes.and_then(|index| self.entries.get_mut(index)) {
            entry.change.state = 2;
            entry.change.undoable = false;
            entry.undo = None;
        }
        self.apply_mode(before);
    }

    fn apply_mode(&mut self, before: i32) {
        let undo = (before != self.control.mode()).then_some(Action::PerformanceMode(before));
        self.switch_mode(self.control.mode_name(before), undo);
    }

    fn switch_mode(&mut self, before: String, undo: Option<Action>) {
        let change = Change {
            time: timestamp().get(..5).unwrap_or_default().into(),
            what: t!("Performance mode", "效能模式", "性能模式").into(),
            before: before.into(),
            after: self.control.mode_name(self.control.mode()).into(),
            proof: t!("Accepted by the firmware", "韌體已接受", "固件已接受").into(),
            state: 0,
            undoable: undo.is_some(),
        };
        let ticket = self.control.begin_mode();
        let asked = std::mem::take(&mut self.mode_asked);
        let control = Arc::clone(&self.control);
        std::thread::spawn(move || {
            let accepted = change.clone();
            let result = control.apply_mode(ticket, asked, move || {
                post(move |core| {
                    core.log(accepted, undo);
                    core.push();
                });
            });
            post(move |core| {
                if let Err(error) = result {
                    core.fail(Change {
                        proof: error.into(),
                        state: 1,
                        undoable: false,
                        ..change
                    });
                }
                let _ = core.reader.send(());
                core.push();
            });
            log("CPU tuning", control.late_tuning(ticket));
        });
        self.edited = false;
        self.show_known_curves();
        self.push();
    }

    /// 源码只把失败写进日志；这里另外用短提示说一声，不挡操作。
    fn fail(&mut self, change: Change) {
        let what = change.what.to_string();
        self.log(change, None);
        self.toast(t!(
            "{what}: not applied, see the log",
            "{what}：沒有套用成功，詳見日誌",
            "{what}：没有套用成功，详见日志"
        ));
    }

    /// 自动写入：在后台执行，失败只记日志。
    fn background(
        &self,
        what: &'static str,
        run: impl FnOnce(&Control) -> Result<(), String> + Send + 'static,
    ) {
        if !self.control.writable() {
            return;
        }
        let control = Arc::clone(&self.control);
        std::thread::spawn(move || {
            log(what, run(&control));
            post(Self::push);
        });
    }

    fn undo(&mut self, view: View, row: i32) {
        // 界面上新的在前。
        let Some(index) = self.entries.len().checked_sub(row as usize + 1) else {
            return;
        };
        if let Some(action) = self.entries[index].undo {
            self.propose(Request {
                undoes: Some(index),
                ..Request::new(Some(view), action)
            });
        }
    }

    fn answer(&mut self, yes: bool) {
        if self.dialog.open && self.dialog.kind == OFFER {
            self.dialog.open = false;
            if yes {
                self.install_release();
            } else {
                self.prefs.skip_version = self.release.as_ref().map(|found| found.version.clone());
                self.save_prefs();
            }
            self.push();
            return;
        }
        if self.dialog.open && self.dialog.kind == UNINSTALLER {
            self.dialog.open = false;
            if yes {
                open_link(ARMOURY_UNINSTALLER);
            }
            return self.push();
        }
        if self.dialog.open && self.dialog.kind == DRIVER {
            self.dialog.open = false;
            if yes {
                open_link(DRIVER_HELP);
            }
            return self.push();
        }
        if self.dialog.open && self.dialog.kind == RESTART && self.pending.is_none() {
            self.dialog.open = false;
            if yes {
                restart_windows();
            }
            return self.push();
        }
        self.dialog.open = false;
        if let Some((request, proposal)) = self.pending.take() {
            if yes && self.busy.is_none() {
                self.start(request, proposal);
            } else if yes {
                self.queue.push(Request {
                    asks: false,
                    ..request
                });
            } else {
                if matches!(request.action, Action::GpuEco(_)) {
                    let control = Arc::clone(&self.control);
                    std::thread::spawn(move || control.keep_gpu_mode());
                }
                self.apply_screen(false);
            }
        }
        self.push();
    }

    /// 在工作线程上执行一项写入。
    fn start(&mut self, request: Request, proposal: Proposal) {
        self.busy = Some((request, proposal.what.clone(), Instant::now()));
        let control = Arc::clone(&self.control);
        std::thread::spawn(move || {
            let Proposal {
                what,
                before,
                after,
                undo,
                run,
                ..
            } = proposal;
            let result = run(&control);
            post(move |core| {
                let done = result.is_ok();
                let proof = result.unwrap_or_else(|error| error);
                let change = Change {
                    time: timestamp().get(..5).unwrap_or_default().into(),
                    what: what.into(),
                    before: before.into(),
                    after: after.into(),
                    proof: proof.into(),
                    state: i32::from(!done),
                    undoable: done && undo.is_some(),
                };
                core.finish(request, change, undo.filter(|_| done));
            });
        });
        self.push();
    }

    fn finish(&mut self, request: Request, change: Change, undo: Option<Action>) {
        self.busy = None;
        let failed = change.state != 0;
        if !failed {
            // 同一项设置只有最近一次改动可以撤销。
            for entry in &mut self.entries {
                if entry.change.what == change.what {
                    entry.change.undoable = false;
                    entry.undo = None;
                }
            }
            if let Some(entry) = request.undoes.and_then(|index| self.entries.get_mut(index)) {
                entry.change.state = 2;
            }
        }
        if failed {
            self.fail(change);
        } else {
            self.log(change, undo);
        }
        self.asus_services = services::asus_count();
        if let (Action::AsusServices(run), false) = (request.action, failed) {
            self.prefs.asus_services_stopped = !run;
            self.save_prefs();
            self.background("function keys", |control| {
                let result = control.init_input();
                post(|core| core.gadgets.send_ally(AllyCommand::ServicesChanged));
                result
            });
        }
        if let Some(measured) = self.control.take_fan_max() {
            // 源码先清除三个旧结果；没有测到的换回型号默认值。
            self.set_fan_max(measured.map(|top| Some(top).filter(|top| *top > 0)));
        }
        self.startup = startup::scheduled().unwrap_or(self.startup);
        self.edited = false;
        self.show_known_curves();
        let _ = self.reader.send(());
        if !failed {
            // `SetGPUMode`、`InitGPUMode`：快捷键和自动切换也算。0 标准、1 节能、2 独显直连。
            match request.action {
                Action::GpuEco(eco) => self.control.set_option("gpu_mode", eco),
                Action::GpuMux(mux) => {
                    self.control
                        .set_option("gpu_mode", if mux == 0 { 2 } else { 0 });
                }
                _ => {}
            }
        } else if matches!(request.action, Action::GpuEco(_)) {
            // 源码切换之后总是再读一次，没有换成也一样。
            self.background("GPU mode", |control| {
                control.keep_gpu_mode();
                Ok(())
            });
        }
        if matches!(request.action, Action::GpuMux(_)) && !failed {
            restart_windows();
        }
        if matches!(
            request.action,
            Action::PowerLimit(..) | Action::Extra(Extra::FastPower, _)
        ) && !failed
            && self.control.settings().apply_power
        {
            let ticket = self.control.ticket.load(Ordering::Acquire);
            self.background("CPU tuning", move |control| control.late_tuning(ticket));
        }
        if let (Action::Option(choice), false) = (request.action, failed) {
            self.option_done(choice, request.view);
        }
        if matches!(request.action, Action::GpuEco(_)) && !failed {
            self.background("keyboard light", Control::refresh_gpu_color);
            // `SetGPUEco`：换完显卡再选刷新率，然后重新套用性能模式。
            let settle = self.control.option("refresh_delay").unwrap_or(500).max(0);
            let settle = Duration::from_millis(settle as u64);
            slint::Timer::single_shot(settle, || {
                with(|core| core.apply_screen(false));
            });
            if self.control.option("mode_reapply") != Some(0) {
                slint::Timer::single_shot(settle + Duration::from_secs(1), || {
                    with(|core| core.apply_mode(core.control.mode()));
                });
            } else {
                self.background("GPU clocks", |control| {
                    control.write_clocks_after_eco();
                    Ok(())
                });
            }
            self.check_gpu();
        }
        self.push();
        if self.quitting {
            self.quit();
        } else {
            self.next();
        }
    }

    /// `AutoGPUMode`：接电源用 Standard，电池用 Eco；不用切换时接着选刷新率。
    /// 独显正在使用或接着外接屏幕时先问。
    fn apply_gpu_auto(&mut self, delay: Duration) {
        let auto = self.prefs.gpu_auto;
        let forced = self.control.forced_gpu_mode().filter(|_| !auto);
        if !(auto || matches!(forced, Some(0 | 1))) || !self.control.writable() {
            self.background("GPU mode", |control| {
                control.keep_gpu_mode();
                Ok(())
            });
            return self.apply_screen(false);
        }
        let usbc_eco = self.prefs.usbc_eco;
        let control = Arc::clone(&self.control);
        std::thread::spawn(move || {
            let (switch, target) = match forced {
                Some(mode) => control.gpu_target(mode),
                None => control.gpu_auto_target(usbc_eco),
            };
            let asks = switch
                && target == 1
                && (control.gpu_in_use() || auto && control.gpu_display_connected());
            if switch && !asks {
                std::thread::sleep(delay);
            } else if !switch {
                control.keep_gpu_mode();
            }
            post(move |core| {
                if switch {
                    core.propose(Request {
                        asks,
                        ..Request::new(None, Action::GpuEco(target))
                    });
                } else {
                    core.apply_screen(false);
                }
            });
        });
    }

    /// 按设置打开或关闭游戏浮层。
    fn show_overlay(&mut self) {
        if !self.prefs.overlay.on {
            self.stop_overlay();
        } else if self.overlay.is_none() {
            let names = (
                overlay_data::short_cpu_name(&self.cpu_name),
                overlay_data::short_gpu_name(
                    self.snapshot
                        .as_ref()
                        .map_or("", |snapshot| &snapshot.gpu_name),
                ),
            );
            let exclude = self.control.text("overlay_exclude").unwrap_or_default();
            match GameOverlay::new(names, &exclude, self.prefs.overlay.games_only) {
                Ok(mut overlay) => {
                    overlay.history = std::mem::take(&mut self.overlay_history);
                    self.control.reset_cpu_power.store(true, Ordering::Release);
                    events::WATCH_FOREGROUND
                        .store(self.prefs.overlay.games_only, Ordering::Release);
                    connect_overlay(&overlay.window);
                    self.overlay = Some(overlay);
                    // 第一次就取读数，之后每秒一次。
                    let mut round = 4;
                    let mode = slint::TimerMode::Repeated;
                    self.overlay_timer.start(mode, OVERLAY_POLL, move || {
                        round = (round + 1) % 5;
                        with(|core| {
                            if let Some(overlay) = &mut core.overlay {
                                overlay.poll_keys(&Look::load(&core.control, &core.prefs.overlay));
                            }
                            if round == 0 {
                                core.tick_overlay();
                            }
                        });
                    });
                }
                Err(error) => journal::write(&format!("overlay: {error}")),
            }
        }
        self.update_reading();
    }

    fn stop_overlay(&mut self) {
        events::WATCH_FOREGROUND.store(false, Ordering::Release);
        self.overlay_timer.stop();
        if let Some(mut overlay) = self.overlay.take() {
            let _ = overlay.window.hide();
            self.overlay_history = std::mem::take(&mut overlay.history);
            // 帧率的线程结束之前，内核的缓冲区还算在本程序的内存里。
            let tracing = overlay.tracing();
            drop(overlay);
            self.trim_memory(tracing);
        }
    }

    /// `PickColor`：0 CPU、1 GPU。
    fn set_overlay_color(&mut self, slot: i32, color: i32) {
        let key = if slot == 0 {
            "overlay_color_cpu"
        } else {
            "overlay_color_gpu"
        };
        self.control
            .set_text(key, &format!("{:06X}", color.clamp(0, 0xFF_FF_FF)));
        self.refresh_overlay();
        self.push();
    }

    /// `ButtonReset_Click`。写回默认值而不是删掉，免得又读到 G-Helper 配置里的旧值。
    fn reset_overlay(&mut self) {
        for mode in 0..4 {
            let state = if mode == overlay_data::LIGHT { 0 } else { -1 };
            self.control.set_option(&overlay::battery_key(mode), state);
        }
        self.control.set_option("overlay_alpha", overlay::ALPHA);
        self.set_overlay_color(0, overlay::CPU_COLOR);
        self.set_overlay_color(1, overlay::GPU_COLOR);
        self.change_overlay(|prefs| {
            prefs.blocks.clear();
            prefs.size = 100;
        });
    }

    fn tick_overlay(&mut self) {
        if let Some(overlay) = &mut self.overlay {
            let look = Look::load(&self.control, &self.prefs.overlay);
            overlay.tick(&self.prefs.overlay, &look, self.snapshot.as_ref());
        }
        self.update_reading();
    }

    /// 设置变了：只重画浮层。
    fn refresh_overlay(&mut self) {
        if let Some(overlay) = &mut self.overlay {
            let look = Look::load(&self.control, &self.prefs.overlay);
            overlay.refresh(&self.prefs.overlay, &look, self.snapshot.as_ref());
        }
        self.update_reading();
    }

    fn overlay_reads(&self) -> bool {
        self.display_on && self.overlay.as_ref().is_some_and(|overlay| !overlay.hidden)
    }

    /// 只有浮层和“所有读数”页显示独显的功耗和显存；源码也只在浮层里读。
    fn update_gpu_power(&self) {
        let shows = self.overlay_reads() || self.side_page() == 2;
        let shown = &self.control.shows_gpu_power;
        if shown.swap(shows, Ordering::AcqRel) != shows && shows {
            let _ = self.reader.send(());
        }
    }

    /// 主窗口或浮层看得见时才读传感器；要读得更快时立刻读一次。
    fn update_reading(&self) {
        self.update_gpu_power();
        let wait = self.sensor_interval();
        let before = self.sensor_wait.swap(wait, Ordering::AcqRel);
        if wait > 0 && (before == 0 || wait < before) {
            let _ = self.reader.send(());
        }
    }

    fn sensor_interval(&self) -> i32 {
        let main = [
            self.classic.as_ref().map(ComponentHandle::window),
            self.panel.as_ref().map(ComponentHandle::window),
            self.modern.as_ref().map(ComponentHandle::window),
        ]
        .into_iter()
        .flatten()
        .any(slint::Window::is_visible);
        let always = self.control.is("sensors_always");
        interface::sensor_interval(self.sensor_timer, main, always, self.overlay_reads())
    }

    fn change_overlay(&mut self, change: impl FnOnce(&mut crate::prefs::Overlay)) {
        change(&mut self.prefs.overlay);
        self.save_prefs();
        self.refresh_overlay();
        self.push();
    }

    fn share_gpu_options(&self) {
        let control = &self.control;
        control
            .stop_gpu_apps
            .store(self.prefs.stop_gpu_apps, Ordering::Relaxed);
        control
            .nvidia_services
            .store(self.prefs.nvidia_services, Ordering::Relaxed);
    }

    /// `ToggleLidAction`：接着外接屏幕和电源时合盖不动作，否则恢复原来的动作。
    fn apply_clamshell(&mut self) {
        if let Some(action) = self.prefs.clamshell {
            let powered = on_ac_power() == Some(true) || self.control.is("clamshell_battery");
            let ready = powered && external_display();
            self.set_lid(if ready { 0 } else { action });
        }
    }

    /// `ScheduleLidToggle`：屏幕有变化后等它稳定。
    fn schedule_clamshell(&self) {
        if self.prefs.clamshell.is_none() {
            return;
        }
        let delay = self.control.option("clamshell_delay").unwrap_or(-1);
        let delay = Duration::from_millis(lid_settle_delay_ms(delay) as u64);
        self.lid_timer
            .start(slint::TimerMode::SingleShot, delay, || {
                with(Self::apply_clamshell);
            });
    }

    fn set_lid(&mut self, action: u32) {
        let Ok(current) = read_plan_setting(PlanSetting::LidAction) else {
            return;
        };
        if current.0 == action {
            return;
        }
        let target = PlanSetting::LidAction.target(action, current);
        let action = Action::Plan(PlanSetting::LidAction, target);
        self.propose(Request::new(None, action));
    }

    /// `SetAutoModes`：启动、换电源和唤醒时，按源码的次序套用全部设置。
    /// 刚套用过就跳过并返回 false。
    fn set_auto_modes(&mut self, power_changed: bool, init: bool, wakeup: bool) -> bool {
        let interval = if wakeup { WAKE_INTERVAL } else { AUTO_INTERVAL };
        if self.last_auto.is_some_and(|last| last.elapsed() < interval) {
            return false;
        }
        self.last_auto = Some(Instant::now());
        if !self.control.writable() {
            return true;
        }
        if init {
            self.control.remember(|memory| memory.charge_full = false);
        }
        let stop_services =
            init && self.prefs.asus_services_stopped && !self.control.is("services_skip");
        let (lid, tent) = (self.lid_closed, self.tent);
        let ally = self.gadgets.ally.is_some() && self.control.model.is_ally();
        if self.gadgets.ally.is_some() && !ally {
            self.gadgets.send_ally(AllyCommand::Init);
        }
        let before = self.control.mode();
        let saved = self.control.select_mode_for_source();
        let control = Arc::clone(&self.control);
        std::thread::spawn(move || {
            let source = read_source(&control);
            post(move |core| core.source = source);
            log("charge limit", control.write_charge());
            if init {
                control.capture_nvidia_boot();
                control.fix_eco_half_state();
                log("ScreenPad", control.init_screenpad());
            }
            log("dynamic lighting", control.init_dynamic_lighting());
            log("optimal brightness", control.init_optimal_brightness());
            // 与源码一样在套用模式之前，免得初始化盖掉刚写的模式。
            log("function keys", control.init_input());
            post(move |core| {
                core.apply_mode(before);
                core.gadgets.send_matrix(MatrixCommand::Auto(power_changed));
            });
            log("status LED", control.auto_status_led(true));
            log("XG Mobile", control.init_xgm());
            if ally {
                post(|core| core.gadgets.send_ally(AllyCommand::Init));
            } else {
                log("tablet mode", control.tablet_mode());
                if !lid && (!tent || left_tent(&control)) {
                    ambient::reset();
                    log("keyboard light", control.write_keyboard());
                }
            }
            ambient::init(&control);
            log("Mini LED", control.init_miniled());
            if control.is_oled() && control.dimming().init().is_some() {
                log("dimming", control.write_dimming());
            }
            post(|core| {
                core.apply_fn_lock();
                core.show_bindings();
            });
            if init {
                control.init_number_pad();
                log("screen colours", control.write_visual());
                services::stop_named(&[SMART_DISPLAY]);
                control.fix_standard_half_state();
                let (armoury, problem) = (services::armoury_running(), care::gpu_problem());
                post(move |core| {
                    (core.armoury, core.gpu_error) = (armoury, problem);
                });
                if stop_services && services::asus_count().1 > 0 {
                    log("ASUS services", services::set_asus(false));
                    log("function keys", control.init_input());
                }
            }
            post(Self::push);
        });
        self.backlight_active = true;
        if power_changed && saved {
            self.toast_mode();
        }
        self.apply_gpu_auto(GPU_DELAY);
        true
    }

    /// 屏幕、上盖、电源和登录事件。
    fn event(&mut self, event: Event) {
        match event {
            Event::DisplayOff if self.display_on => {
                self.display_on = false;
                // `SuspendForDisplayOff`
                self.stop_overlay();
                self.update_reading();
                self.background("keyboard light", |control| {
                    log("XG Mobile", control.shut_down_xgm());
                    if control.keeps_sleep_light() {
                        return Ok(());
                    }
                    control.light_level(Some(0))
                });
            }
            Event::DisplayOn if !self.display_on => {
                self.display_on = true;
                self.update_reading();
                slint::Timer::single_shot(Duration::from_secs(1), || {
                    with(|core| {
                        if !core.set_auto_modes(false, false, true) {
                            core.background("charge limit", Control::write_charge);
                        }
                        // `ResumeForDisplayOn`；这一秒里屏幕可能又关了。
                        if core.display_on {
                            core.show_overlay();
                        }
                    });
                });
                self.renew_fn_lock();
                self.gadgets.devices.send(Command::Restore);
            }
            Event::LidClosed => {
                self.lid_closed = true;
                self.background("charge limit", Control::write_charge);
                self.background("keyboard light", |control| control.light_level(Some(0)));
                self.gadgets.send_matrix(MatrixCommand::Lid(true));
            }
            Event::LidOpened if self.lid_closed => {
                self.lid_closed = false;
                self.backlight_active = true;
                self.background("keyboard light", |control| control.light_level(None));
                self.gadgets.send_matrix(MatrixCommand::Lid(false));
                self.renew_fn_lock();
            }
            Event::HidChanged => self.hid_changed(),
            Event::Foreground(process) => {
                if let Some(overlay) = &mut self.overlay {
                    overlay.foreground_changed(&self.prefs.overlay, process);
                }
                self.update_reading();
            }
            Event::Resumed => self.background("charge limit", Control::write_charge),
            Event::EnergySaver(on) => {
                self.energy_saver = on;
                self.push();
            }
            Event::PowerStatus => self.schedule_power_check(),
            Event::DisplayChanged => {
                self.schedule_clamshell();
                if self.control.is("screen_force") {
                    self.apply_screen(false);
                }
                if self.control.forced_miniled() {
                    self.background("miniLED", Control::init_miniled);
                }
            }
            Event::SettingsChanged => self.keep_title_bars(),
            Event::Locked => {
                self.session_locked = true;
                self.control.aura.locked.store(true, Ordering::Release);
            }
            Event::Unlocked => {
                let locked = std::mem::take(&mut self.session_locked);
                self.control.aura.locked.store(false, Ordering::Release);
                self.background("keyboard light", |control| {
                    services::stop_named(&[SMART_DISPLAY]);
                    if control.is("skip_aura") {
                        return Ok(());
                    }
                    control.light_effect()
                });
                slint::Timer::single_shot(Duration::from_secs(2), move || {
                    with(|core| {
                        core.apply_screen(false);
                        let recent = core
                            .last_auto
                            .is_some_and(|last| last.elapsed() < WAKE_INTERVAL);
                        if locked && !recent {
                            core.background(
                                "CPU temperature limit",
                                Control::repeat_temperature_limit,
                            );
                        }
                    });
                });
            }
            _ => {}
        }
    }

    /// `ui_mode` 指定深浅时，winit 仍会在 Windows 换色后改标题栏，等它改完再换回来。
    fn keep_title_bars(&self) {
        if FORCED_DARK.load(Ordering::Acquire) < 0 {
            return;
        }
        slint::Timer::single_shot(Duration::from_millis(500), || {
            with(|core| {
                // `windows` 跟着任务栏的颜色，先重新读一次。
                core.push();
                let dark = FORCED_DARK.load(Ordering::Acquire);
                if dark < 0 {
                    return;
                }
                let windows = [
                    core.classic.as_ref().map(ComponentHandle::window),
                    core.fans.as_ref().map(ComponentHandle::window),
                    core.extra.as_ref().map(ComponentHandle::window),
                    core.updates.as_ref().map(ComponentHandle::window),
                    core.overlay_settings.as_ref().map(ComponentHandle::window),
                    core.gadgets.window.as_ref().map(ComponentHandle::window),
                    core.panel.as_ref().map(ComponentHandle::window),
                    core.modern.as_ref().map(ComponentHandle::window),
                ];
                for window in windows.into_iter().flatten() {
                    if window.is_visible() {
                        theme_title_bar(window, dark == 1);
                    }
                }
            });
        });
    }

    /// `OnPowerSettled`：电池、圆口和 USB-C 之间真的换了才套用。
    /// `SchedulePowerCheck`。
    fn schedule_power_check(&self) {
        if self.control.is("disable_power_event") {
            return;
        }
        let wait = self.control.option("charger_delay").unwrap_or(0).max(0);
        let wait = POWER_SETTLE.max(Duration::from_millis(wait as u64));
        self.power_timer
            .start(slint::TimerMode::SingleShot, wait, || {
                with(Self::power_settled);
            });
    }

    fn power_settled(&mut self) {
        let control = Arc::clone(&self.control);
        std::thread::spawn(move || {
            let source = read_source(&control);
            post(move |core| {
                if core.source != source {
                    core.source = source;
                    core.set_auto_modes(true, false, false);
                }
            });
        });
    }

    /// 屏幕或上盖打开后重新登记 F1 至 F11，或再写一次硬件 FN-Lock。
    fn renew_fn_lock(&self) {
        slint::Timer::single_shot(Duration::from_secs(2), || {
            with(|core| core.apply_fn_lock());
        });
    }

    /// `HardwareFnLock`；固件没有这项功能时改为登记热键。
    fn apply_fn_lock(&self) {
        let enabled = self.prefs.fn_lock;
        let control = Arc::clone(&self.control);
        std::thread::spawn(move || {
            if !control.hardware_fn_lock() {
                return post(move |core| core.hotkeys.set_fn_lock(enabled));
            }
            if control.writable() && matches!(asus_acpi::running_foreign_writer(), Ok(None)) {
                log("FN-Lock", control.write_fn_lock(enabled));
            }
        });
    }

    /// `AutoKeyboard`：上盖合着或屏幕翻成帐篷时不亮灯。
    fn auto_keyboard(&self) {
        let (lid, tent) = (self.lid_closed, self.tent);
        self.background("keyboard light", move |control| {
            log("tablet mode", control.tablet_mode());
            if lid || tent && !left_tent(control) {
                return Ok(());
            }
            post(|core| {
                core.apply_fn_lock();
                core.backlight_active = true;
            });
            ambient::reset();
            control.write_keyboard()
        });
    }

    /// `TentMode`：翻成帐篷时关键盘灯，翻回来恢复。
    fn tent_changed(&mut self) {
        let control = Arc::clone(&self.control);
        std::thread::spawn(move || {
            let Some(tent) = control.tent() else { return };
            post(move |core| {
                core.tent = tent;
                core.background("keyboard light", move |control| {
                    control.light_level(tent.then_some(0))
                });
            });
        });
    }

    fn toggle_camera(&self) {
        self.background("camera", |control| {
            let off = control.toggle_camera()?;
            post(move |core| {
                core.toast(match off {
                    Some(true) => t!("Camera off", "相機已關閉", "摄像头已关闭"),
                    Some(false) => t!("Camera on", "相機已開啟", "摄像头已开启"),
                    None => t!("Camera toggled", "相機已切換", "摄像头已切换"),
                });
            });
            Ok(())
        });
    }

    fn log(&mut self, change: Change, undo: Option<Action>) {
        journal::write(&format!(
            "{}: {} -> {} ({})",
            change.what, change.before, change.after, change.proof
        ));
        self.entries.push(Entry { change, undo });
        let changes = self.entries.iter().rev().map(|entry| entry.change.clone());
        self.lists.changes.set_vec(changes.collect::<Vec<_>>());
    }

    /// 按键选好的动作：没有选过时沿用 G-Helper 的；空文字是默认动作。
    fn key_action(&self, name: &str) -> Option<String> {
        let own = self.prefs.keys.get(name).cloned();
        own.or_else(|| self.control.text(name))
    }

    /// 动作为 custom 时执行的命令。
    fn custom_command(&self, name: &str) -> Option<String> {
        let own = self.prefs.custom.get(name).cloned();
        own.or_else(|| self.control.text(&format!("{name}_custom")))
    }

    /// 换回默认动作；G-Helper 的配置里有别的动作时记成空文字，免得又读到它。
    fn reset_key(&mut self, name: &str) {
        self.prefs.keys.remove(name);
        if self.key_action(name).is_some() {
            self.prefs.keys.insert(name.to_owned(), String::new());
        }
    }

    /// 显示各按键的动作，并接管改绑过的音量键。
    fn show_bindings(&mut self) {
        let saved = |name: &str| self.key_action(name).filter(|action| !action.is_empty());
        let model = &self.control.model;
        let kind = Extras::of(model);
        let rows = keys::rows(model).into_iter().filter_map(|(name, label)| {
            let slot = keys::SLOTS.iter().position(|slot| *slot == name)?;
            Some(KeyBinding {
                slot: slot as i32,
                label: label.into(),
                action: kind.index(slot, saved(name).as_deref()) as i32,
                custom: self.custom_command(name).unwrap_or_default().into(),
            })
        });
        update(&self.lists.bindings, rows.collect());
        self.control.set_key_actions(&self.prefs.keys);
        // 源码不接管这些机型的音量键，也不接管改写到键盘里的。
        let own = !model.is_z13() && !model.is_ally() && !model.is_vivo_zen_pro();
        let own = |name| own && saved(name).is_some() && !self.control.firmware_key(name);
        self.hotkeys.set_volume_keys(own("m1"), own("m2"));
    }

    /// `MKeyControl.ApplyAll`、`Reset`；改写成功的键不再登记热键。
    fn apply_mkeys(&self, reset: bool) {
        self.background("M key remap", move |control| {
            let result = control.apply_mkeys(reset);
            post(Self::show_bindings);
            result
        });
    }

    fn set_custom(&mut self, slot: i32, command: &str) {
        let name = keys::SLOTS[slot as usize].to_owned();
        self.prefs.custom.insert(name, command.to_owned());
        self.save_prefs();
    }

    /// 键盘或固件（WMI）上报的事件。G-Helper 运行时由它处理；ASUS Optimization 运行时，
    /// 源码不读键盘，固件事件中也只处理那个服务不管的。
    fn key_event(&mut self, event: i32, firmware: bool) {
        let optimization_running = services::process_running(OPTIMIZATION);
        if !matches!(asus_acpi::running_foreign_writer(), Ok(None))
            || optimization_running && !firmware
        {
            return;
        }
        let model = &self.control.model;
        let shift = keys::shift_only();
        let context = EventContext {
            shift_only: shift,
            optimization_running,
            hardware_hotkeys: model.is_hardware_hotkeys(),
            matrix: self.gadgets.slash.is_some(),
            ally: model.is_ally(),
            duo: model.is_duo(),
            control_only: keys::control_only(),
            oled: self.control.is_oled(),
        };
        let m5 = self.control.key_binding("m5");
        let step = |delta| Hotkey::KeyboardLevel(delta);
        for action in event_actions(event, context, m5) {
            match action {
                KeyAction::Slot(name) => self.key_command(name),
                KeyAction::CycleMode(back) => self.hotkey(Hotkey::CycleMode(back)),
                KeyAction::CycleAura(step) => self.cycle_light(step),
                KeyAction::Backlight(delta) => self.hotkey(step(delta)),
                KeyAction::CycleMatrix(delta) => self.cycle_matrix(delta),
                KeyAction::DisplayBrightness(up) => self.step_brightness(up),
                KeyAction::Dimming(delta) => self.step_dimming(delta),
                KeyAction::Screenpad(delta) => self.step_screenpad(delta),
                KeyAction::ToggleScreenpad => self.toggle_screenpad(),
                KeyAction::ArrowLock => self.toggle_arrow_lock(),
                KeyAction::Touchpad => {
                    // FA507 的键盘自己切换，这里只显示结果。
                    self.toggle_touchpad(!self.control.model.is_hardware_touchpad_toggle());
                }
                KeyAction::AutoKeyboard => self.auto_keyboard(),
                KeyAction::Airplane => self.background("airplane mode", Control::airplane),
                KeyAction::Camera => self.toggle_camera(),
                KeyAction::Tent => self.tent_changed(),
                KeyAction::WinLock => self.toast(t!(
                    "Windows key lock toggled",
                    "Windows 鍵鎖定已切換",
                    "Windows 键锁定已切换"
                )),
                KeyAction::Sleep => hotkeys::sleep(),
                KeyAction::ScreenOff => keys::screen_off(),
                KeyAction::FnLock => self.toggle_fn_lock(),
                KeyAction::Emoji => hotkeys::press(&[VK_LWIN, VK_OEM_1]),
                KeyAction::Paddle | KeyAction::PaddleRelease => {
                    if let Some(overlay) = &mut self.overlay {
                        let look = Look::load(&self.control, &self.prefs.overlay);
                        overlay.set_drag_key(action == KeyAction::Paddle, &look);
                    }
                }
                KeyAction::OnScreenKeyboard => crate::ally::touch_keyboard::show(),
                KeyAction::MuteLed => self.background("mute light", Control::sound_event),
                KeyAction::RecordSleepTime => hotkeys::record_sleep(),
            }
        }
    }

    fn key_command(&mut self, name: &'static str) {
        if name == "m4" && keys::recovery_held() {
            return recover_mux(Arc::clone(&self.control));
        }
        let saved = self.key_action(name);
        match key_command_plan(
            name,
            saved.as_deref(),
            services::process_running(OPTIMIZATION),
            keys::shift_only(),
        ) {
            KeyCommandPlan::VolumeMute => hotkeys::press(&[VK_VOLUME_MUTE]),
            KeyCommandPlan::VolumeDown => hotkeys::press(&[VK_VOLUME_DOWN]),
            KeyCommandPlan::VolumeUp => hotkeys::press(&[VK_VOLUME_UP]),
            KeyCommandPlan::BacklightDown => self.hotkey(Hotkey::KeyboardLevel(-1)),
            KeyCommandPlan::BacklightUp => self.hotkey(Hotkey::KeyboardLevel(1)),
            KeyCommandPlan::PlayPause => hotkeys::press(&[VK_MEDIA_PLAY_PAUSE]),
            KeyCommandPlan::Screenshot => hotkeys::press(&[VK_SNAPSHOT]),
            KeyCommandPlan::LockScreen => keys::lock_screen(),
            KeyCommandPlan::ScreenOff => keys::screen_off(),
            KeyCommandPlan::CycleAura(step) => self.cycle_light(step),
            KeyCommandPlan::CycleVisual(delta) => {
                let visual = |action| match action {
                    Action::Visual(mode, temperature) => Some((mode, temperature)),
                    _ => None,
                };
                let (mode, temperature) = self
                    .waiting(visual)
                    .unwrap_or_else(|| self.control.visual());
                if self.gamuts.is_empty() {
                    return;
                }
                let model = &self.control.model;
                let modes = visual::modes(model);
                let count = modes.len() as i32;
                let next = (mode as i32 + delta).rem_euclid(count);
                self.toast_icon(visual::name(modes[next as usize]), ToastIcon::BrightnessUp);
                self.propose(Request::new(
                    None,
                    Action::Visual(next as usize, temperature),
                ));
            }
            KeyCommandPlan::CyclePerformance(back) => self.hotkey(Hotkey::CycleMode(back)),
            KeyCommandPlan::ToggleApp => self.toggle_main(),
            KeyCommandPlan::FnLock => self.toggle_fn_lock(),
            KeyCommandPlan::MicMute => self.mute_microphone(),
            KeyCommandPlan::ToggleOverlay => self.toggle_overlay(true),
            KeyCommandPlan::BrightnessUp => self.step_brightness(true),
            KeyCommandPlan::BrightnessDown => self.step_brightness(false),
            KeyCommandPlan::ToggleMiniled => self.toggle_miniled(),
            KeyCommandPlan::ScreenpadUp => self.step_screenpad(10),
            KeyCommandPlan::ScreenpadDown => self.step_screenpad(-10),
            KeyCommandPlan::Touchscreen => self.toggle_touchscreen(),
            KeyCommandPlan::Touchpad => self.toggle_touchpad(true),
            KeyCommandPlan::Controller => {
                self.gadgets.send_ally(AllyCommand::ToggleModeHotkey);
            }
            KeyCommandPlan::Calculator => open_unelevated("calc.exe"),
            KeyCommandPlan::Custom => {
                if let Some(command) = self.custom_command(name).filter(|text| !text.is_empty()) {
                    run_command(&command);
                }
            }
            KeyCommandPlan::Noop => {}
        }
    }

    /// 只在游戏中显示时，按了快捷键也看不到变化，所以提示一下。
    fn toggle_overlay(&mut self, from_hotkey: bool) {
        self.prefs.overlay.on = !self.prefs.overlay.on;
        self.save_prefs();
        self.show_overlay();
        if from_hotkey && self.prefs.overlay.games_only {
            self.toast(if self.prefs.overlay.on {
                t!("Overlay on", "浮層開啟", "浮层开启")
            } else {
                t!("Overlay off", "浮層關閉", "浮层关闭")
            });
        }
        self.push();
    }

    fn toggle_fn_lock(&mut self) {
        self.prefs.fn_lock = !self.prefs.fn_lock;
        self.save_prefs();
        self.apply_fn_lock();
        let text = if self.prefs.fn_lock {
            t!("FN-Lock on", "FN-Lock 開啟", "FN-Lock 开启")
        } else {
            t!("FN-Lock off", "FN-Lock 關閉", "FN-Lock 关闭")
        };
        self.toast_icon(text, ToastIcon::FnLock);
        self.push();
    }

    fn mute_microphone(&mut self) {
        match keys::toggle_microphone() {
            Ok(muted) => {
                if muted {
                    let text = t!("Microphone muted", "麥克風已靜音", "麦克风已静音");
                    self.toast_icon(text, ToastIcon::MicrophoneMute);
                } else {
                    let text = t!("Microphone on", "麥克風已開啟", "麦克风已开启");
                    self.toast_icon(text, ToastIcon::Microphone);
                }
                let model = &self.control.model;
                if model.is_vivo_zenbook() || model.is_duo() {
                    self.background("microphone light", move |control| {
                        control.show_microphone(muted)
                    });
                }
            }
            Err(error) => self.toast(error),
        }
    }

    /// 切换后稍等，再从 Windows 读出结果。
    fn toggle_touchpad(&mut self, press: bool) {
        let control = Arc::clone(&self.control);
        std::thread::spawn(move || {
            if press {
                control.switch_touchpad();
            }
            std::thread::sleep(Duration::from_millis(200));
            let on = keys::touchpad_enabled();
            post(move |core| {
                let text = if on {
                    t!("Touchpad on", "觸控板已開啟", "触控板已开启")
                } else {
                    t!("Touchpad off", "觸控板已關閉", "触控板已关闭")
                };
                core.toast_icon(text, ToastIcon::Touchpad);
            });
        });
    }

    /// 下一种或上一种键盘灯效。
    fn cycle_light(&mut self, step: i32) {
        if !self.control.has_light_modes() {
            return;
        }
        let modes = self.control.light_modes();
        let waiting = self.waiting(|action| match action {
            Action::Keyboard(KeyboardLight::Mode(mode)) => Some(mode),
            _ => None,
        });
        let light = waiting.unwrap_or_else(|| self.control.keyboard().1);
        let count = modes.len() as i32;
        let now = modes.iter().position(|item| *item == light);
        let next = now.map_or(0, |index| (index as i32 + step).rem_euclid(count));
        let light = KeyboardLight::Mode(modes[next as usize]);
        let shown = self.control.shown_light_mode(modes[next as usize]);
        let text = light_name(KeyboardLight::Mode(shown));
        self.toast_icon(text, ToastIcon::BacklightUp);
        self.propose(Request::new(None, Action::Keyboard(light)));
    }

    /// 同类改动里最新的、还没写完的值；连按时从它接着算。
    fn waiting<T>(&self, pick: impl Fn(Action) -> Option<T>) -> Option<T> {
        let queued = self.queue.iter().rev().map(|request| request.action);
        let busy = self.busy.iter().map(|(request, ..)| request.action);
        queued.chain(busy).find_map(pick)
    }

    /// `Timer_Elapsed`：闲置后关键盘灯，有操作时恢复。用户设过时间才执行。
    fn backlight_timeout(&mut self) {
        self.share_backlight();
        let timeout = self.prefs.keyboard_timeout[usize::from(on_ac_power() == Some(false))];
        if timeout == 0 && self.backlight_active {
            return;
        }
        let level = self.control.keyboard().0;
        let next = match backlight_idle(level, timeout, keys::idle_seconds(), self.backlight_active)
        {
            BacklightIdle::TurnOff => 0,
            BacklightIdle::RestoreAutomatic => level,
            // 关灯后取消了逾时。
            BacklightIdle::Unchanged if timeout == 0 => level,
            BacklightIdle::Unchanged => return,
        };
        // 屏幕关着时也照样计时：有的机型关屏后还留着睡眠灯。
        if !self.control.writable() || !matches!(asus_acpi::running_foreign_writer(), Ok(None)) {
            return;
        }
        let restores = next == level;
        self.backlight_active = restores;
        self.share_backlight();
        // `SetBacklightAuto`：上盖合着或翻成帐篷时不亮灯。
        if restores && (self.lid_closed || self.tent) {
            return;
        }
        let control = Arc::clone(&self.control);
        std::thread::spawn(move || {
            if let Err(error) = control.send_level(next) {
                journal::write(&format!("keyboard timeout: {error}"));
            }
            if restores {
                ambient::reset();
            }
        });
    }

    fn toast_mode(&mut self) {
        let icon = if on_ac_power() == Some(true) {
            ToastIcon::Charger
        } else {
            ToastIcon::Battery
        };
        self.toast_icon(self.control.mode_name(self.control.mode()), icon);
    }

    /// `SetBacklight`：ASUS Optimization 运行时键盘灯由它写，这里只记下亮度；软件
    /// FN-Lock 的按键那个服务收不到，所以 `force`。
    fn step_backlight(&mut self, delta: i32, force: bool) {
        let waiting = self.waiting(|action| match action {
            Action::Keyboard(KeyboardLight::Level(level)) => Some(level),
            _ => None,
        });
        let level = waiting.unwrap_or_else(|| self.control.keyboard().0);
        let most = self
            .control
            .option("max_brightness")
            .unwrap_or(3)
            .clamp(0, 3);
        let optimization = services::process_running(OPTIMIZATION);
        let level = Some(level);
        let Some(plan) = set_backlight_plan(level, level, true, delta, most, force, optimization)
        else {
            return;
        };
        let next = KeyboardLight::Level(plan.level);
        if !services::process_running(ASUS_OSD) {
            let icon = if delta > 0 {
                ToastIcon::BacklightUp
            } else {
                ToastIcon::BacklightDown
            };
            self.toast_icon(light_name(next), icon);
        }
        if plan.apply_aura {
            self.propose(Request::new(None, Action::Keyboard(next)));
        } else {
            self.control
                .remember(|memory| memory.key_level[power_source()] = Some(plan.level));
            self.push();
        }
    }

    /// 快捷键不打开窗口，只用短提示说明结果。
    fn hotkey(&mut self, hotkey: Hotkey) {
        match hotkey {
            Hotkey::ToggleOverlay => self.toggle_overlay(true),
            Hotkey::ToggleWindow => self.toggle_main(),
            Hotkey::Slot(name) => self.key_command(name),
            Hotkey::Brightness(up) => self.step_brightness(up),
            Hotkey::Dim(delta) if self.control.model.is_duo() => self.step_screenpad(delta),
            Hotkey::Dim(delta) => self.step_dimming(delta),
            Hotkey::Touchscreen => self.toggle_touchscreen(),
            Hotkey::XgMobile => self.toggle_xgm(None),
            Hotkey::Controller => self.gadgets.send_ally(AllyCommand::ToggleModeHotkey),
            Hotkey::FpsLimit => self.gadgets.send_ally(AllyCommand::ToggleFps(true)),
            Hotkey::MouseCombo(index) => self.mouse_combo(index),
            Hotkey::Launch(slot) => self.keyboard_launch(slot),
            Hotkey::MicMute => self.mute_microphone(),
            Hotkey::Touchpad => self.toggle_touchpad(true),
            // `CyclePerformanceMode`：立刻选中并提示，停手一秒后才写入。
            Hotkey::CycleMode(back) => {
                if !self.control.writable() {
                    return;
                }
                let mode = self.control.mode();
                self.cycled_from.get_or_insert(mode);
                self.control.select_mode(self.control.next_mode(back));
                self.toast_mode();
                self.show_known_curves();
                self.push();
                let timer = slint::TimerMode::SingleShot;
                let delay = self.control.option("mode_delay").unwrap_or(MODE_DELAY);
                let delay = Duration::from_millis(delay.max(1) as u64);
                self.mode_timer.start(timer, delay, || {
                    with(|core| core.set_mode(None, core.control.mode(), None));
                });
            }
            Hotkey::Mode(mode) => {
                self.set_mode(None, mode, None);
                self.toast_mode();
            }
            Hotkey::GpuEco(eco) => {
                self.toast(if eco == 1 {
                    t!("Eco", "節能", "节能")
                } else {
                    t!("Standard", "標準", "标准")
                });
                self.propose(Request {
                    ends_auto: self.prefs.gpu_auto.then_some(Auto::Gpu),
                    ..Request::new(None, self.gpu_action(eco))
                });
            }
            Hotkey::KeyboardLevel(delta) => self.step_backlight(delta, false),
            Hotkey::FnKeyboardLevel(delta) => self.step_backlight(delta, true),
            Hotkey::ToggleRefresh => {
                let Some((current, max)) = crate::windows_settings::read_refresh_rates() else {
                    return;
                };
                let min = self.control.min_rate();
                let max = self.control.max_rate(max);
                let next = if current > min { min } else { max };
                self.propose(Request {
                    ends_auto: self.prefs.screen_auto.then_some(Auto::Screen),
                    ..Request::new(None, Action::Refresh(next))
                });
            }
        }
    }
}

/// `RunAsRestrictedUser`：带参数的命令以普通权限执行；链接和文档交给资源管理器。
fn run_command(command: &str) {
    // 一至四个十六进制键码当作按键（`CustomKey`）。
    let keys: Vec<u16> = asus_planner::input::dispatcher::parse_hex_values(command)
        .into_iter()
        .map(u16::from)
        .collect();
    if (1..=4).contains(&keys.len()) {
        return hotkeys::press(&keys);
    }
    if !services::run_restricted(command) {
        open_unelevated(command);
    }
}

/// 状态小方块：3 为固件或设备已接受，0 为只记下还没写入。
fn proof(accepted: bool) -> i32 {
    if accepted { 3 } else { 0 }
}

/// 交给资源管理器打开，这样以管理员身份运行时启动的程序仍是普通权限。
/// 只接受程序路径、文件或网址。
fn open_unelevated(target: &str) {
    if let Err(error) = std::process::Command::new("explorer.exe")
        .arg(target)
        .spawn()
    {
        journal::write(&format!("{target}: {error}"));
    }
}

/// `shutdown /r /t 1`。
fn restart_windows() {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let started = std::process::Command::new("shutdown")
        .args(["/r", "/t", "1"])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
    if let Err(error) = started {
        journal::write(&format!("restart: {error}"));
    }
}

/// `SetAutoRefresh(0)`：手动选刷新率时，让 ASUS 的程序不再自动切换。
fn clear_asus_refresh(administrator: bool) {
    let root = registry::HKEY_LOCAL_MACHINE;
    let found = registry::exists(root, ASUS_REFRESH_KEY);
    if let Some(value) = set_asus_refresh_flag(0, administrator, found) {
        let result = registry::set_dword(root, ASUS_REFRESH_KEY, ASUS_REFRESH_VALUE, value as u32);
        log(ASUS_REFRESH_VALUE, result);
    }
}

/// 记着屏幕翻成帐篷时重新读一次；已经翻回来就返回 true，照常亮灯。
fn left_tent(control: &Control) -> bool {
    if control.tent() == Some(true) {
        return false;
    }
    post(|core| core.tent = false);
    true
}

/// `KeyProcess`：独显直连后黑屏时，按住 Ctrl + Shift + Alt 再按 M4，三秒后换回混合
/// 输出并重启。此时看不到窗口，所以不询问，也不等其他写入；固件没有 MUX 或没有接受时
/// 不重启。
fn recover_mux(control: Arc<Control>) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(3));
        if !keys::recovery_held() {
            return;
        }
        match control.recover_mux() {
            Ok(()) => restart_windows(),
            Err(error) => journal::write(&format!("MUX hybrid recovery: {error}")),
        }
    });
}

/// Windows“动画效果”开关；读不到时按开启处理。
fn animations_enabled() -> bool {
    let mut enabled = 1i32;
    unsafe {
        SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut enabled).cast(), 0);
    }
    enabled != 0
}

#[derive(Clone, Copy)]
enum Place {
    /// 首次显示时放在工作区中央。
    Centre,
    /// 与源码一样靠工作区右下角。
    Corner,
    /// 主窗口换了大小（`SettingsForm_Resize`）：在 ROG Ally 上也靠右下角。
    Resized,
    /// 右边缘和下边缘对齐到给定坐标。
    LeftOf(i32, i32),
}

/// 显示窗口、放到位置并取得前台。
fn show<W: ComponentHandle + 'static>(window: Option<&W>, place: Place) -> bool {
    let Some(window) = window else { return false };
    let first = !window.window().is_visible();
    if window.show().is_err() {
        return false;
    }
    if matches!(place, Place::Corner) {
        OPENING.store(true, Ordering::Release);
    }
    settle(window.as_weak(), place, first, true, 100);
    true
}

/// 主窗口刚打开，还没有放到位置上。
static OPENING: AtomicBool = AtomicBool::new(false);

/// ROG Ally：主窗口离屏幕下边缘远一些。
static HANDHELD: AtomicBool = AtomicBool::new(false);

/// `ui_mode` 指定的深浅；-1 为跟随 Windows。
static FORCED_DARK: AtomicI32 = AtomicI32::new(-1);

/// 尺寸和句柄在窗口真正建立后才可用；程序刚启动时要等事件循环先运行。
fn settle<W: ComponentHandle + 'static>(
    weak: slint::Weak<W>,
    place: Place,
    first: bool,
    take_focus: bool,
    tries: u32,
) {
    slint::Timer::single_shot(Duration::from_millis(10), move || {
        let Some(component) = weak.upgrade() else {
            return;
        };
        let window = component.window();
        let Some(handle) = handle(window) else {
            if tries > 0 {
                settle(weak, place, first, take_focus, tries - 1);
            }
            return;
        };
        unsafe {
            if !matches!(place, Place::Centre) {
                let style = GetWindowLongPtrW(handle, GWL_STYLE);
                let fixed = style & !((WS_MINIMIZEBOX | WS_MAXIMIZEBOX) as isize);
                if style != fixed {
                    SetWindowLongPtrW(handle, GWL_STYLE, fixed);
                    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED;
                    SetWindowPos(handle, null_mut(), 0, 0, 0, 0, flags);
                }
            }
            // 换色时窗口可能还没有建立，标题栏在这里补上。
            let dark = FORCED_DARK.load(Ordering::Acquire);
            if first && dark >= 0 {
                theme_title_bar(window, dark == 1);
            }
            if matches!(place, Place::Corner) {
                // 从托盘弹出的窗口固定在角落：没有“移动”这一项，标题栏就拖不动。
                DeleteMenu(GetSystemMenu(handle, 0), SC_MOVE, MF_BYCOMMAND);
                round_corners(handle);
            }
            if first || matches!(place, Place::Corner | Place::Resized) {
                move_to(window, handle, place);
            }
            if take_focus && matches!(place, Place::Corner) {
                // 打开时改过的内容在下一轮事件之前才通知换了大小。
                slint::Timer::single_shot(Duration::ZERO, || {
                    OPENING.store(false, Ordering::Release);
                });
            }
            if take_focus {
                SetForegroundWindow(handle);
            }
        }
    });
}

unsafe fn move_to(window: &slint::Window, handle: HWND, place: Place) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, GetWindowRect, SM_CYSCREEN,
    };
    let (mut area, mut frame) = (RECT::default(), RECT::default());
    unsafe {
        SystemParametersInfoW(SPI_GETWORKAREA, 0, (&raw mut area).cast(), 0);
        GetWindowRect(handle, &mut frame);
    }
    let (width, height) = (frame.right - frame.left, frame.bottom - frame.top);
    let gap = (10.0 * window.scale_factor()) as i32;
    if matches!(place, Place::Corner) && HANDHELD.load(Ordering::Acquire) {
        let screen = unsafe { GetSystemMetrics(SM_CYSCREEN) };
        window.set_position(PhysicalPosition::new(
            (area.right - gap - width).max(area.left),
            interface::ally_top(screen, height),
        ));
        return;
    }
    let (right, bottom) = match place {
        Place::LeftOf(x, y) => (x, y),
        // `IsTaskbarTop`：任务栏在上方时靠右上角。
        Place::Corner | Place::Resized if area.top > 0 => {
            (area.right - gap, area.top + gap + height)
        }
        Place::Corner | Place::Resized => (area.right - gap, area.bottom - gap),
        Place::Centre => (
            (area.left + area.right + width) / 2,
            (area.top + area.bottom + height) / 2,
        ),
    };
    window.set_position(PhysicalPosition::new(
        (right - width).max(area.left),
        (bottom - height).max(area.top),
    ));
}

pub fn handle(window: &slint::Window) -> Option<HWND> {
    match window.window_handle().window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as HWND),
        _ => None,
    }
}

/// 没有标题栏的面板也用 Windows 11 的圆角和阴影；更早的系统会忽略。
fn round_corners(handle: HWND) {
    use windows_sys::Win32::Graphics::Dwm::{
        DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
    };
    let round = DWMWCP_ROUND;
    unsafe {
        DwmSetWindowAttribute(
            handle,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            (&raw const round).cast(),
            size_of_val(&round) as u32,
        );
    }
}

/// winit 换色后不重画没有焦点的标题栏，它会停在旧颜色，直到窗口下次取得焦点。
fn theme_title_bar(window: &slint::Window, dark: bool) {
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos,
    };
    let Some(handle) = handle(window) else { return };
    let dark = i32::from(dark);
    let keep = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
    unsafe {
        DwmSetWindowAttribute(
            handle,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            (&raw const dark).cast(),
            size_of::<i32>() as u32,
        );
        SetWindowPos(handle, null_mut(), 0, 0, 0, 0, keep | SWP_FRAMECHANGED);
    }
}

fn drag(window: &slint::Window) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
    use windows_sys::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_NCLBUTTONDOWN};
    if let Some(handle) = handle(window) {
        unsafe {
            ReleaseCapture();
            SendMessageW(handle, WM_NCLBUTTONDOWN, HTCAPTION as usize, 0);
        }
    }
}

/// 扫描约需数秒，放在后台；同一时间只扫一次，完成后打开结果文件。
fn start_scan(view: View) {
    static SCANNING: AtomicBool = AtomicBool::new(false);
    if SCANNING.swap(true, Ordering::AcqRel) {
        return;
    }
    std::thread::spawn(move || {
        let result = journal::scan();
        SCANNING.store(false, Ordering::Release);
        let _ = slint::invoke_from_event_loop(move || match result {
            Ok(path) => open_path(&path.to_string_lossy()),
            Err(error) => {
                journal::write(&format!("scan: {error}"));
                let title = t!("The scan failed", "掃描失敗", "扫描失败");
                with(|core| core.message(view, title, error));
            }
        });
    });
}

/// 打开捐款页，或更新列表里由 ASUS 提供的 HTTPS 地址。
fn open_link(name: &str) {
    let address = match name {
        "donate" => "https://g-helper.com/support",
        "pawnio" => "https://pawnio.eu/",
        "help" => {
            "https://github.com/seerge/g-helper/wiki/Power-user-settings#custom-hotkey-actions"
        }
        _ if name.starts_with("https://") => name,
        _ => return,
    };
    open_path(address);
}

/// 用 Windows 关联的程序打开。
pub fn open_path(address: &str) {
    let (verb, address) = (wide("open"), wide(address));
    unsafe {
        ShellExecuteW(
            null_mut(),
            verb.as_ptr(),
            address.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    };
}
