//! 主窗口上的外设按钮和外设设置窗口（`VisualizePeripherals`、`ButtonPeripheral_Click`）。

use super::ui::{DeviceWindow, Field, Gadget, Gear, KeyCap};
use super::*;
use crate::ally::manager::{Ally, Command as AllyCommand, Update as AllyUpdate};
use crate::dialogs;
use crate::matrix::DragPhase;
use crate::matrix::manager::{Command as MatrixCommand, Matrix, Update as MatrixUpdate};
use crate::peripherals::laptop::{Change, LaptopKeys};
use crate::peripherals::manager::{BATTERY_INTERVAL, Command, Devices, Update as Found};
use crate::peripherals::{Kind, Page, Row, RowKind, Tile};
use asus_planner::input::dispatcher::parse_hex_values;
use asus_planner::keyboard_layout::culture_layout;
use asus_planner::mouse::COMBO_BINDINGS;
use asus_planner::peripheral_lifecycle::provider::DEVICE_CHANGE_DEBOUNCE_MS;
use std::path::PathBuf;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetKeyboardLayout;

const PICTURE_FILTER: (&str, &str) = (
    "Image Files (*.bmp;*.jpg;*.jpeg,*.png,*.gif)",
    "*.BMP;*.JPG;*.JPEG;*.PNG;*.GIF",
);
const PROFILE_FILTER: (&str, &str) = ("G-Helper Mouse Profile V1 (*.gmp1)", "*.gmp1");
/// 按键图单位以外的边距和标题栏，算高度上限时留出来。
const TITLE_BAR: f32 = 40.;

type Options = (Arc<[String]>, ModelRc<SharedString>);

/// 设置窗口里显示的是谁的内容。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Source {
    Device,
    Matrix,
    Ally,
    /// 笔记本键盘的逐键颜色。
    Laptop,
}

pub(super) struct Gadgets {
    pub devices: Arc<Devices>,
    pub matrix: Option<Matrix>,
    /// 找到了灯板（false）或灯条（true）。
    pub slash: Option<bool>,
    pub ally: Option<Ally>,
    pub ally_state: crate::ally::engine::State,
    laptop: Option<LaptopKeys>,
    tiles: Vec<(u32, Tile)>,
    pub list: Rc<VecModel<Gadget>>,
    pub window: Option<DeviceWindow>,
    /// 设置窗口打开着，或者正在等第一页内容。
    pub open: Option<Source>,
    fields: [Rc<VecModel<Field>>; 3],
    keys: Rc<VecModel<KeyCap>>,
    frame: Rc<VecModel<i32>>,
    /// 翻译过的选项列表。按键绑定有一百多项，每行共用同一份。
    options: Vec<Options>,
    turn: i32,
    /// 送出过几次输入的文字，以及窗口打开以后最后一次的序号。
    texts: u32,
    awaited: u32,
    refreshed: Option<Instant>,
    change_timer: slint::Timer,
}

impl Gadgets {
    pub fn new(devices: Arc<Devices>, matrix: Option<Matrix>, ally: Option<Ally>) -> Self {
        let empty = || Rc::new(VecModel::default());
        Self {
            devices,
            matrix,
            slash: None,
            ally,
            ally_state: Default::default(),
            laptop: None,
            tiles: Vec::new(),
            list: Rc::new(VecModel::default()),
            window: None,
            open: None,
            fields: [empty(), empty(), empty()],
            keys: Rc::new(VecModel::default()),
            frame: Rc::new(VecModel::default()),
            options: Vec::new(),
            turn: 0,
            texts: 0,
            awaited: 0,
            refreshed: None,
            change_timer: slint::Timer::default(),
        }
    }

    pub fn synced(&self) -> bool {
        self.devices.store.is("mouse_aura_sync")
    }

    /// 读数页上的“设备电量”。
    pub fn batteries(&self) -> String {
        let known = self.tiles.iter().filter_map(|(_, tile)| {
            let (percent, _) = tile.battery.filter(|_| tile.ready)?;
            Some(format!("{} {percent}%", tile.name))
        });
        let known: Vec<_> = known.collect();
        if known.is_empty() {
            t!("none detected", "沒有偵測到", "没有检测到")
        } else {
            known.join("  ")
        }
    }

    /// `RefreshBatteryForAllDevices`：界面开着时每 20 秒读一次。
    pub fn refresh(&mut self, force: bool) {
        let due = self
            .refreshed
            .is_none_or(|last| last.elapsed() >= BATTERY_INTERVAL);
        if force || (due && !self.tiles.is_empty()) {
            self.refreshed = Some(Instant::now());
            self.devices.send(Command::Refresh(force));
        }
    }

    /// 主窗口上的亮度和画面：0 没有，1 灯板，2 灯条。
    pub fn matrix_state(&self) -> (i32, i32, i32) {
        let get = |key: &str| self.devices.store.int(key).unwrap_or(0);
        let (last, kind) = match self.slash {
            None => return (0, 0, 0),
            Some(false) => (5, 1),
            Some(true) => (21, 2),
        };
        let level = get("matrix_brightness").clamp(0, 3);
        (kind, level, get("matrix_running").min(last))
    }

    pub fn send_matrix(&self, command: MatrixCommand) {
        if let Some(matrix) = &self.matrix {
            matrix.send(command);
        }
    }

    pub fn send_ally(&self, command: AllyCommand) {
        if let Some(ally) = &self.ally {
            ally.send(command);
        }
    }

    fn set(&self, id: String, value: i32) {
        match self.open {
            Some(Source::Device) => self.devices.send(Command::Set(id, value)),
            Some(Source::Matrix) => self.send_matrix(MatrixCommand::Set(id, value)),
            Some(Source::Ally) => self.send_ally(AllyCommand::Set(id, value)),
            Some(Source::Laptop) | None => {}
        }
    }

    fn write(&mut self, id: String, text: String) {
        self.texts += 1;
        self.awaited = self.texts;
        match self.open {
            Some(Source::Device) => self.devices.send(Command::Text(self.texts, id, text)),
            Some(Source::Matrix) => self.send_matrix(MatrixCommand::Text(self.texts, id, text)),
            Some(Source::Ally | Source::Laptop) | None => {}
        }
    }

    fn row(&mut self, words: &Words, row: Row, options: &mut Vec<Options>) -> Field {
        let known = options.iter().chain(&self.options);
        let same = |(list, _): &&Options| Arc::ptr_eq(list, &row.options) || **list == *row.options;
        let model = match known.clone().find(same) {
            Some((_, model)) => model.clone(),
            None => {
                let names = row.options.iter().map(|text| translate(words, text));
                ModelRc::new(VecModel::from(names.collect::<Vec<_>>()))
            }
        };
        if !options.iter().any(|(_, known)| *known == model) {
            options.push((Arc::clone(&row.options), model.clone()));
        }
        let text = if row.kind == RowKind::Color {
            format!("#{:06X}", row.value).into()
        } else if row.kind == RowKind::Text {
            row.text.into()
        } else {
            translate(words, &row.text)
        };
        Field {
            kind: row.kind as i32,
            id: row.id.into(),
            label: translate(words, &row.label),
            value: row.value,
            minimum: row.range.0,
            maximum: row.range.1,
            step: row.range.2,
            scale: row.scale,
            base: row.base,
            text,
            zero: translate(words, &row.zero),
            exponential: row.exponential,
            options: model,
            colors: match row.colors.is_empty() {
                true => ModelRc::default(),
                false => ModelRc::new(VecModel::from(row.colors)),
            },
            removable: row.removable,
            enabled: row.enabled,
        }
    }
}

/// `{}` 括起来的部分换成当前语言。
fn translate(words: &Words, text: &str) -> SharedString {
    let mut parts = text.split('{');
    let mut result = String::from(parts.next().unwrap_or_default());
    for part in parts {
        let (name, rest) = part.split_once('}').unwrap_or((part, ""));
        result.push_str(&words.invoke_text(name.into()));
        result.push_str(rest);
    }
    result.into()
}

impl Core {
    pub(super) fn devices_changed(&mut self, found: Found) {
        match found {
            Found::Tiles(tiles) => {
                self.gadgets.tiles = tiles;
                self.show_gadgets();
                self.push();
            }
            Found::Page(Some(page)) => self.show_page(Source::Device, *page),
            Found::Page(None) if self.gadgets.open == Some(Source::Device) => self.close_gadget(),
            Found::Page(None) => {}
            Found::Frame(frame) => update(&self.gadgets.frame, frame),
            Found::Hotkeys(combos, launch) => self.hotkeys.set_device_keys(&combos, launch),
            Found::ImportFailed => {
                let view = self.main_view();
                self.message(
                    view,
                    String::new(),
                    t!(
                        "Import failed. Selected file is not a valid mouse profile or corrupted.",
                        "匯入失敗。選取的檔案不是有效的滑鼠設定檔，或已損壞。",
                        "导入失败。所选文件不是有效的鼠标配置文件，或已损坏。"
                    ),
                );
            }
        }
    }

    pub(super) fn matrix_changed(&mut self, update: MatrixUpdate) {
        match update {
            MatrixUpdate::Found(slash) => {
                self.gadgets.slash = Some(slash);
                self.push();
            }
            MatrixUpdate::State => self.push(),
            MatrixUpdate::Page(page) => self.show_page(Source::Matrix, *page),
            MatrixUpdate::Preview => {
                let matrix = self.gadgets.matrix.as_ref();
                let Some((width, height, pixels)) = matrix.and_then(Matrix::take_preview) else {
                    return;
                };
                if let Some(window) = &self.gadgets.window {
                    let buffer = slint::SharedPixelBuffer::clone_from_slice(&pixels, width, height);
                    let gear = window.global::<Gear>();
                    gear.set_picture(slint::Image::from_rgb8(buffer));
                }
            }
            MatrixUpdate::Choose => {
                self.choose_file(false, PICTURE_FILTER, |core, path| {
                    let path = path.to_string_lossy().into_owned();
                    core.gadgets.send_matrix(MatrixCommand::Picture(path));
                });
            }
        }
    }

    /// `ButtonMatrix_Click`。
    pub(super) fn toggle_matrix(&mut self) {
        let shown = self.gadgets.open == Some(Source::Matrix);
        self.close_gadget();
        if !shown && self.gadgets.slash.is_some() {
            self.gadgets.open = Some(Source::Matrix);
            self.gadgets.send_matrix(MatrixCommand::Open);
        }
    }

    pub(super) fn ally_changed(&mut self, update: AllyUpdate) {
        match update {
            AllyUpdate::State(state) => {
                self.gadgets.ally_state = state;
                self.push();
            }
            AllyUpdate::Page(page) => self.show_page(Source::Ally, *page),
            AllyUpdate::Toast(text, true) => self.toast_icon(text, ToastIcon::Controller),
            AllyUpdate::Toast(text, false) => self.toast(text),
            AllyUpdate::RestoreMode => self.apply_mode(self.control.mode()),
        }
    }

    /// `ButtonController_Click`。
    pub(super) fn toggle_controller(&mut self) {
        let shown = self.gadgets.open == Some(Source::Ally);
        self.close_gadget();
        if !shown && self.gadgets.ally.is_some() {
            self.gadgets.open = Some(Source::Ally);
            self.gadgets.send_ally(AllyCommand::Open);
        }
    }

    /// `ToggleAuraKeys`。
    pub(super) fn toggle_laptop_keys(&mut self) {
        let shown = self.gadgets.open == Some(Source::Laptop);
        self.close_gadget();
        if !shown {
            self.gadgets.open = Some(Source::Laptop);
            self.load_laptop_keys();
        }
    }

    /// 逐灯键盘还没有找过时要问它每个灯的位置，所以在后台读。
    fn load_laptop_keys(&self) {
        // `InputLanguage.CurrentInputLanguage`，只能在界面线程取。
        let language = unsafe { GetKeyboardLayout(0) } as usize as u16;
        let control = Arc::clone(&self.control);
        std::thread::spawn(move || {
            let keys = control.laptop_keys(culture_layout(&locale_name(language)));
            post(move |core| {
                if core.gadgets.open == Some(Source::Laptop) {
                    core.gadgets.laptop = Some(keys);
                    core.show_laptop_keys();
                }
            });
        });
    }

    fn show_laptop_keys(&mut self) {
        if let Some(page) = self.gadgets.laptop.as_ref().map(LaptopKeys::page) {
            self.show_page(Source::Laptop, page);
        }
    }

    fn change_laptop_keys(&mut self, id: &str, value: i32) {
        let Some(keys) = &mut self.gadgets.laptop else {
            return;
        };
        match keys.set(id, value) {
            Change::None => {}
            Change::Shown => self.show_laptop_keys(),
            Change::Painted => {
                self.control.store_key_colors(&keys.colors);
                self.show_laptop_keys();
                self.push();
                self.background("keyboard light", Control::light_keys);
            }
            Change::Layout(name) => {
                self.control.set_key_layout(&name);
                self.push();
                self.load_laptop_keys();
            }
        }
    }

    pub(super) fn set_matrix(&mut self, key: &str, value: i32) {
        let set = MatrixCommand::Set(key.to_owned(), value);
        self.gadgets.send_matrix(set);
        // `ComboMatrixRunning_SelectedValueChanged`：选了文字就打开窗口去写。
        if key == "matrix_running"
            && value == asus_planner::matrix::policy::TEXT
            && self.gadgets.slash == Some(false)
            && self.gadgets.open != Some(Source::Matrix)
        {
            self.toggle_matrix();
        }
    }

    /// `CycleMatrix`。
    pub(super) fn cycle_matrix(&mut self, delta: i32) {
        let (_, level, _) = self.gadgets.matrix_state();
        let level = (level + delta).clamp(0, 3);
        self.set_matrix("matrix_brightness", level);
        let text = match level {
            0 => t!("Off", "關閉", "关闭"),
            1 => t!("Dim", "暗", "暗"),
            2 => t!("Medium", "中", "中"),
            _ => t!("Bright", "亮", "亮"),
        };
        let icon = if delta > 0 {
            ToastIcon::BacklightUp
        } else {
            ToastIcon::BacklightDown
        };
        self.toast_icon(text, icon);
    }

    /// 最多三个；超过时就绪的排在前面。
    fn show_gadgets(&self) {
        let percent = self.gadgets.devices.store.is("mouse_battery");
        let mut tiles: Vec<_> = self.gadgets.tiles.iter().collect();
        if tiles.len() > 3 {
            tiles.sort_by_key(|(_, tile)| !tile.ready);
        }
        let rows = tiles.into_iter().take(3).map(|(id, tile)| {
            let battery = tile.battery.filter(|_| tile.ready);
            Gadget {
                id: *id as i32,
                name: tile.name.as_str().into(),
                kind: match tile.kind {
                    Kind::Mouse => 0,
                    Kind::Keyboard => 1,
                    Kind::Headset => 2,
                    Kind::Dock => 3,
                },
                ready: tile.ready,
                charging: battery.is_some_and(|(_, charging)| charging),
                level: battery.map_or(-1, |(percent, _)| ((percent + 10) / 20).min(5)),
                percent: battery.map_or(-1, |(percent, _)| percent),
                show_percent: percent && battery.is_some(),
            }
        });
        update(&self.gadgets.list, rows.collect());
    }

    /// 已经打开时关闭，与源码一样不管点的是哪一个。
    pub(super) fn open_gadget(&mut self, id: i32) {
        if self.gadgets.open == Some(Source::Device) || id == 0 {
            return self.close_gadget();
        }
        if let Some((id, _)) = self
            .gadgets
            .tiles
            .iter()
            .find(|(known, tile)| *known as i32 == id && tile.ready)
        {
            let id = *id;
            self.close_gadget();
            self.gadgets.open = Some(Source::Device);
            self.gadgets.devices.send(Command::Open(id));
        }
    }

    pub(super) fn close_gadget(&mut self) {
        if let Some(window) = &self.gadgets.window {
            let _ = window.hide();
        }
        self.gadget_closed();
    }

    /// 窗口已经关上。
    pub(super) fn gadget_closed(&mut self) {
        self.gadgets.awaited = 0;
        match self.gadgets.open.take() {
            Some(Source::Device) => self.gadgets.devices.send(Command::Close),
            Some(Source::Matrix) => self.gadgets.send_matrix(MatrixCommand::Close),
            Some(Source::Ally) => self.gadgets.send_ally(AllyCommand::Close),
            Some(Source::Laptop) => self.gadgets.laptop = None,
            None => {}
        }
    }

    fn show_page(&mut self, source: Source, page: Page) {
        // 关闭之后才送到的内容不再显示。输入之前的也不要，会盖掉刚输入的；新的一页马上就到。
        if self.gadgets.open != Some(source) || page.text < self.gadgets.awaited {
            return;
        }
        if self.gadgets.window.is_none() {
            let Ok(window) = DeviceWindow::new() else {
                return;
            };
            self.connect(&window, View::Device);
            let gear = window.global::<Gear>();
            let gadgets = &self.gadgets;
            gear.set_side(Rc::clone(&gadgets.fields[0]).into());
            gear.set_rows(Rc::clone(&gadgets.fields[1]).into());
            gear.set_below(Rc::clone(&gadgets.fields[2]).into());
            gear.set_keys(Rc::clone(&gadgets.keys).into());
            gear.set_frame(Rc::clone(&gadgets.frame).into());
            gear.on_change(|id, value| {
                with(|core| core.change_gadget(&id, value));
            });
            gear.on_write(|id, text| {
                with(|core| core.gadgets.write(id.into(), text.into()));
            });
            gear.on_drag(|phase, x, y| {
                let phase = match phase {
                    0 => DragPhase::Start,
                    1 => DragPhase::Move,
                    _ => DragPhase::End,
                };
                with(|core| core.gadgets.send_matrix(MatrixCommand::Drag(phase, x, y)));
            });
            self.gadgets.window = Some(window);
        }
        let shown = {
            let gadgets = &mut self.gadgets;
            let Some(window) = gadgets.window.as_ref().map(ComponentHandle::clone_strong) else {
                return;
            };
            let words = window.global::<Words>();
            let mut options = Vec::new();
            for (list, rows) in [page.side, page.rows, page.below].into_iter().enumerate() {
                let rows = rows.into_iter();
                let rows = rows.map(|row| gadgets.row(&words, row, &mut options));
                let rows: Vec<_> = rows.collect();
                update(&gadgets.fields[list], rows);
            }
            gadgets.options = options;
            let edge = |edge: fn(&crate::peripherals::Key) -> f32| {
                page.keys.iter().map(edge).fold(0., f32::max)
            };
            window.set_columns(edge(|key| key.x + key.width));
            window.set_lines(edge(|key| key.y + key.height));
            let keys = page.keys.iter().map(|key| KeyCap {
                legend: key.legend.as_str().into(),
                x: key.x,
                y: key.y,
                width: key.width,
                height: key.height,
                paint: key.rgb,
                bound: key.bound,
                tip: key.tip.as_str().into(),
            });
            update(&gadgets.keys, keys.collect());
            update(&gadgets.frame, Vec::new());
            let gear = window.global::<Gear>();
            gadgets.turn = gadgets.turn.wrapping_add(1);
            gear.set_turn(gadgets.turn);
            gear.set_title(translate(&words, &page.title));
            let shape = page.picture.map_or(0., |(width, height)| height / width);
            gear.set_picture_shape(shape);
            gear.set_has_keys(!page.keys.is_empty());
            gear.set_selected_key(page.selected_key.map_or(-1, |key| key as i32));
            gear.set_battery(match page.battery {
                _ if !page.battery_text.is_empty() => translate(&words, &page.battery_text),
                Some((percent, charging)) => {
                    let charging = match charging {
                        true => format!(" ({})", t!("Charging", "充電中", "充电中")),
                        false => String::new(),
                    };
                    format!("{percent}%{charging}").into()
                }
                None => SharedString::new(),
            });
            window.window().is_visible()
        };
        if !shown {
            let place = self.beside_main();
            if let Some(window) = &self.gadgets.window {
                window.set_classic(self.prefs.classic);
                let mut area = RECT::default();
                unsafe {
                    SystemParametersInfoW(SPI_GETWORKAREA, 0, (&raw mut area).cast(), 0);
                }
                let scale = window.window().scale_factor();
                let height = (area.bottom - area.top) as f32 / scale - TITLE_BAR;
                window.global::<Gear>().set_limit(height);
                show(Some(window), place);
            }
            self.push();
        }
    }

    fn change_gadget(&mut self, id: &str, value: i32) {
        if self.gadgets.open == Some(Source::Laptop) {
            return self.change_laptop_keys(id, value);
        }
        if id != "import-export" {
            return self.gadgets.set(id.to_owned(), value);
        }
        let save = value == 1;
        self.choose_file(save, PROFILE_FILTER, move |core, path| {
            core.gadgets.devices.send(match save {
                true => Command::Export(path),
                false => Command::Import(path),
            });
        });
    }

    /// 在设置窗口上打开文件对话框，选好后回到界面线程。
    fn choose_file(
        &self,
        save: bool,
        filter: (&'static str, &'static str),
        chosen: impl FnOnce(&mut Core, PathBuf) + Send + 'static,
    ) {
        let window = self.gadgets.window.as_ref();
        let owner = window.and_then(|window| handle(window.window()));
        let owner = owner.map_or(0, |owner| owner as isize);
        std::thread::spawn(move || {
            if let Some(path) = dialogs::choose(owner, save, filter) {
                post(move |core| chosen(core, path));
            }
        });
    }

    /// `Device_Changed`：插拔会连续通知，从第一次起等一秒再查找。
    pub(super) fn hid_changed(&self) {
        if self.gadgets.change_timer.running() {
            return;
        }
        let wait = Duration::from_millis(DEVICE_CHANGE_DEBOUNCE_MS);
        let mode = slint::TimerMode::SingleShot;
        self.gadgets.change_timer.start(mode, wait, || {
            with(|core| {
                core.gadgets.devices.send(Command::Detect);
                core.background("XG Mobile", Control::init_xgm);
                // 键盘装回来后要重新初始化，并改听新装上的键盘。
                if core.control.model.is_detachable_keyboard() {
                    core.background("function keys", |control| {
                        let result = control.init_input();
                        keys::reopen();
                        post(|core| {
                            core.apply_mkeys(false);
                            core.apply_fn_lock();
                        });
                        result
                    });
                    let control = Arc::clone(&core.control);
                    std::thread::spawn(move || crate::ambient::init(&control));
                }
            });
        });
    }

    /// 鼠标的组合键只发送按键，不启动程序。
    pub(super) fn mouse_combo(&self, index: u16) {
        let combo = COMBO_BINDINGS
            .iter()
            .find(|combo| combo.code == 0x68 + index);
        let Some(combo) = combo else { return };
        let configured = self.gadgets.devices.store.text(&combo.config_key());
        let keys = parse_hex_values(combo.resolve(configured.as_deref()));
        if (1..=4).contains(&keys.len()) {
            let keys: Vec<u16> = keys.into_iter().map(u16::from).collect();
            hotkeys::press(&keys);
        }
    }

    pub(super) fn keyboard_launch(&self, slot: u16) {
        let key = crate::peripherals::keyboard::launch_key(slot);
        if let Some(command) = self.gadgets.devices.store.text(&key)
            && !command.is_empty()
        {
            run_command(&command);
        }
    }
}

/// `#RRGGBB`；写错时返回 None。
pub(super) fn parse_color(text: &str) -> Option<i32> {
    let digits = text.trim().trim_start_matches('#');
    // `from_str_radix` 也收正负号。
    let valid = digits.len() == 6 && digits.bytes().all(|digit| digit.is_ascii_hexdigit());
    valid.then(|| i32::from_str_radix(digits, 16).ok())?
}
