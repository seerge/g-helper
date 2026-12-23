//! `PeripheralsProvider`：一个后台线程找出、打开并操作全部外设，界面只收发消息。
//!
//! 没有外设时线程停在 `recv`，不打开任何设备。设置窗口开着时才轮询事件和灯效预览。

use super::canned::Canned;
use super::headset::HeadsetDevice;
use super::keyboard::{KeyboardDevice, LAUNCH_SLOTS, launch_key};
use super::mouse::MouseDevice;
use super::store::Store;
use super::{Aura, Context, Device, Gone, Kind, Page, Port, Tile};
use crate::snapshot::wide;
use crate::{audio, journal};
use asus_hid::{HidInterface, WindowsHidProvider, interfaces};
use asus_planner::headset::{ALL_HEADSET_MODELS, Headset, HeadsetModel};
use asus_planner::keyboard::{ALL_KEYBOARD_MODELS, Keyboard, KeyboardModel, OledDateTime};
use asus_planner::mouse::{
    ALL_MOUSE_MODELS, ARION_SCSI_CONTROL_CODE, Mouse, MouseModel, arion_write_succeeded,
};
use asus_planner::peripheral_lifecycle::provider::{
    CONNECT_SYNC_MAX_TRIES, CONNECT_SYNC_RETRY_DELAY_MS, OMNI_STREAM_TIMEOUT_MS,
    omni_keyboard_channel, omni_receiver_pairings,
};
use asus_planner::peripheral_lifecycle::{
    HidInterfaceObservation, headset_candidate_index, keyboard_candidate_indices,
};
use asus_planner::peripherals::{
    ASUS_VENDOR_ID, BatteryRefreshStep, OMNI_BOOSTER_QUERY, OMNI_PAIR_QUERY,
    OMNI_RECEIVER_PRODUCT_ID, battery_refresh_plan, first_omni_keyboard, first_omni_mouse,
    parse_keyboard_test_pid, parse_omni_booster, parse_omni_pairs, resolve_harpe_ii_variant,
};
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    CloseHandle, GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE, SYSTEMTIME,
};
use windows_sys::Win32::Globalization::{GetLocaleInfoEx, LOCALE_SSHORTTIME};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, QueryDosDeviceW,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

const INPUT_TIMEOUT_MS: u32 = 300;
const HEADSET_TIMEOUT_MS: u32 = 2000;
/// 这个产品编号下有两种鼠标，靠产品名称分辨。
const HARPE_II_PRODUCT_ID: u16 = 0x1ad0;
const EVENT_POLL: Duration = Duration::from_millis(50);
const FRAME_INTERVAL: Duration = Duration::from_millis(120);
pub const BATTERY_INTERVAL: Duration = Duration::from_secs(20);

pub enum Command {
    /// `DeviceTimer_Elapsed`：设备列表变了，重新查找。
    Detect,
    /// 读电量；没有就绪的设备重新同步。`true` 时不管上次读的时间。
    Refresh(bool),
    /// 鼠标移到没有就绪的设备上。
    Hover(u32),
    Open(u32),
    Close,
    Set(String, i32),
    /// 第几次输入、哪一行和文字。
    Text(u32, String, String),
    Export(PathBuf),
    Import(PathBuf),
    /// 笔记本的灯效；`true` 时同步给打开了同步的设备。
    Aura(Aura, bool),
    Stream(i32),
    /// 系统声音的一帧频谱。
    Sound(Vec<f64>),
    /// `RestoreKeyboardLighting`。
    Restore,
}

pub enum Update {
    Tiles(Vec<(u32, Tile)>),
    /// None 表示设备不能再设置，窗口要关闭。
    Page(Option<Box<Page>>),
    /// 灯效预览的一帧，每个键一种颜色。
    Frame(Vec<i32>),
    /// 鼠标绑定的组合键动作码，和设了命令的启动键。
    Hotkeys(Vec<u16>, [bool; LAUNCH_SLOTS as usize]),
    ImportFailed,
}

type Notify = Box<dyn Fn(Update) + Send>;

/// 界面线程拿着的一端。
pub struct Devices {
    sender: mpsc::Sender<Command>,
    pub store: Store,
}

impl Devices {
    /// `allowed` 返回 false 时不碰任何设备（G-Helper 正在运行）。
    pub fn start(allowed: fn() -> bool, notify: impl Fn(Update) + Send + 'static) -> Self {
        let (sender, receiver) = mpsc::channel();
        let store = Store::load(journal::path("devices.json"), crate::control::ghelper_value);
        let sound = sender.clone();
        let context = Context {
            store: store.clone(),
            aura: Aura::default(),
            now,
        };
        std::thread::spawn(move || {
            Manager::new(context, allowed, Box::new(notify), sound).run(&receiver);
        });
        Self { sender, store }
    }

    pub fn send(&self, command: Command) {
        let _ = self.sender.send(command);
    }

    /// 直接变色；没有打开同步时不惊动线程。
    pub fn stream(&self, rgb: i32) {
        if self.store.is("mouse_aura_sync") || self.store.is("keyboard_aura_sync") {
            self.send(Command::Stream(rgb));
        }
    }
}

struct Slot {
    id: u32,
    product_id: u16,
    /// 设备的名称。接收器后面换了一把键盘时，编号和路径都不变。
    name: String,
    /// 判断是否还连着时，接口路径要包含的文字。
    path: String,
    /// 设置里指定的假设备。
    canned: bool,
    ready: bool,
    device: Box<dyn Device>,
}

struct Manager {
    context: Context,
    allowed: fn() -> bool,
    notify: Notify,
    slots: Vec<Slot>,
    next_id: u32,
    open: Option<u32>,
    /// 最后一次输入。
    text: u32,
    listeners: Vec<(WindowsHidProvider, usize)>,
    next_frame: Option<Instant>,
    /// 有设备读写失败被移除，或者还没有查找过。
    lost: bool,
    arion_checked: bool,
    refreshed: u64,
    started: Instant,
    sent: Vec<(u32, Tile)>,
    hotkeys: (Vec<u16>, [bool; LAUNCH_SLOTS as usize]),
    /// 录音线程把频谱送回本线程。
    sound: mpsc::Sender<Command>,
    listening: bool,
}

/// 订阅声音时用的名字。
const LISTENER: &str = "peripherals";

impl Manager {
    fn new(
        context: Context,
        allowed: fn() -> bool,
        notify: Notify,
        sound: mpsc::Sender<Command>,
    ) -> Self {
        Self {
            context,
            allowed,
            notify,
            slots: Vec::new(),
            next_id: 1,
            open: None,
            text: 0,
            listeners: Vec::new(),
            next_frame: None,
            lost: true,
            arion_checked: false,
            refreshed: 0,
            started: Instant::now(),
            sent: Vec::new(),
            hotkeys: Default::default(),
            sound,
            listening: false,
        }
    }

    fn run(mut self, receiver: &mpsc::Receiver<Command>) {
        loop {
            let first = match self.wait() {
                None => match receiver.recv() {
                    Ok(command) => Some(command),
                    Err(_) => return,
                },
                Some(wait) => match receiver.recv_timeout(wait) {
                    Ok(command) => Some(command),
                    Err(mpsc::RecvTimeoutError::Timeout) => None,
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                },
            };
            let mut waiting: Vec<Command> = first.into_iter().chain(receiver.try_iter()).collect();
            // 颜色和声音来得比设备写得快时只处理最新的。
            for stale in [
                |command: &Command| matches!(command, Command::Stream(_)),
                |command: &Command| matches!(command, Command::Sound(_)),
            ] {
                let last = waiting.iter().rposition(stale);
                let mut index = 0;
                waiting.retain(|command| {
                    index += 1;
                    !stale(command) || Some(index - 1) == last
                });
            }
            for command in waiting {
                self.handle(command);
                self.settle();
            }
            self.poll();
        }
    }

    /// 没有要定时做的事时返回 None。
    fn wait(&self) -> Option<Duration> {
        let now = Instant::now();
        let events = (!self.listeners.is_empty()).then_some(EVENT_POLL);
        self.slots
            .iter()
            .filter_map(|slot| slot.device.due())
            .chain(self.next_frame)
            .map(|due| due.saturating_duration_since(now))
            .chain(events)
            .min()
    }

    fn handle(&mut self, command: Command) {
        if let Command::Text(text, ..) = command {
            self.text = text;
        }
        // 颜色由键盘灯那边检查过才送来。
        let harmless = matches!(
            command,
            Command::Close | Command::Stream(_) | Command::Aura(_, false)
        );
        if !harmless && !(self.allowed)() {
            return;
        }
        match command {
            Command::Detect => self.detect(),
            Command::Refresh(force) => self.refresh(force),
            Command::Hover(id) => self.each(|slot, context| {
                if slot.id == id && !slot.device.tile().ready {
                    slot.device.read_battery(context);
                }
            }),
            Command::Open(id) => self.open(id),
            Command::Close => self.close(),
            Command::Set(id, value) => {
                self.shown(|device, context| device.set(&id, value, context));
                if id == "aura-sync" {
                    self.sync_others();
                    // 主窗口上“笔记本键盘”后面的加号跟着变。
                    self.sent.clear();
                }
            }
            Command::Text(_, id, text) => {
                self.shown(|device, context| device.set_text(&id, &text, context));
            }
            Command::Export(path) => {
                let data = self.shown(|device, _| device.export()).flatten();
                if let Some(Err(error)) = data.map(|data| std::fs::write(path, data)) {
                    journal::write(&format!("profile export: {error}"));
                }
            }
            Command::Import(path) => {
                let data = std::fs::read(path).unwrap_or_default();
                if self.shown(|device, context| device.import(&data, context)) == Some(false) {
                    (self.notify)(Update::ImportFailed);
                }
            }
            Command::Aura(aura, sync) => {
                self.context.aura = aura;
                if sync {
                    self.each(|slot, context| {
                        if synced(slot, context) {
                            slot.device.sync_aura(context);
                        }
                    });
                }
            }
            Command::Stream(rgb) => self.each(|slot, context| {
                if synced(slot, context) {
                    slot.device.stream(rgb, context);
                }
            }),
            Command::Sound(magnitudes) => {
                self.each(|slot, _| slot.device.hear(&magnitudes));
            }
            Command::Restore => self.each(|slot, context| slot.device.restore(context)),
        }
    }

    fn each(&mut self, mut run: impl FnMut(&mut Slot, &Context)) {
        for slot in &mut self.slots {
            run(slot, &self.context);
        }
    }

    /// `SyncKeyboardsWithAura` 和 `SyncHeadsetsWithAura`：勾选同步后，同类的其他设备也跟着变。
    /// 鼠标在源码里只同步正在设置的这一个。
    fn sync_others(&mut self) {
        let open = self.slots.iter().find(|slot| Some(slot.id) == self.open);
        let Some((id, kind)) = open.map(|slot| (slot.id, slot.device.tile().kind)) else {
            return;
        };
        if !matches!(kind, Kind::Keyboard | Kind::Headset) {
            return;
        }
        self.each(|slot, context| {
            if slot.id != id && slot.device.tile().kind == kind && synced(slot, context) {
                slot.device.sync_aura(context);
            }
        });
    }

    /// 对设置窗口正在显示的设备执行，然后更新窗口。
    fn shown<R>(&mut self, run: impl FnOnce(&mut dyn Device, &Context) -> R) -> Option<R> {
        let open = self.open?;
        let slot = self.slots.iter_mut().find(|slot| slot.id == open)?;
        let result = run(slot.device.as_mut(), &self.context);
        self.show();
        Some(result)
    }

    fn show(&self) {
        let slot = self.slots.iter().find(|slot| Some(slot.id) == self.open);
        if let Some(slot) = slot {
            let page = Page {
                text: self.text,
                ..slot.device.page(&self.context)
            };
            (self.notify)(Update::Page(Some(Box::new(page))));
        }
    }

    fn open(&mut self, id: u32) {
        self.close();
        let Some(slot) = self.slots.iter_mut().find(|slot| slot.id == id) else {
            return;
        };
        if !slot.device.tile().ready {
            return;
        }
        self.open = Some(id);
        slot.device.opened(&self.context);
        let (product_id, path, canned) = (slot.product_id, slot.path.clone(), slot.canned);
        if !canned && product_id != 0 {
            self.listeners = listen(product_id, &path);
        }
        self.next_frame = Some(Instant::now());
        self.show();
    }

    fn close(&mut self) {
        self.listeners.clear();
        self.next_frame = None;
        if let Some(open) = self.open.take()
            && let Some(slot) = self.slots.iter_mut().find(|slot| slot.id == open)
        {
            slot.device.closed(&self.context);
        }
    }

    /// 到时间的事：事件报告、灯效预览、键盘屏幕的时钟。
    fn poll(&mut self) {
        let now = Instant::now();
        let mut reports = Vec::new();
        self.listeners.retain(|(device, length)| {
            let mut buffer = vec![0; *length];
            loop {
                match device.read_queued(&mut buffer) {
                    Ok(0) => return true,
                    Ok(count) => reports.push(buffer[..count].to_vec()),
                    Err(_) => return false,
                }
            }
        });
        let open = self.open;
        let mut changed = false;
        let mut frame = None;
        let draw = self.next_frame.is_some_and(|next| next <= now);
        self.each(|slot, context| {
            if Some(slot.id) == open {
                for report in &reports {
                    changed |= slot.device.event(report, context);
                }
                if draw {
                    frame = slot.device.frame(context);
                }
            }
            if slot.device.due().is_some_and(|due| due <= now) {
                slot.device.tick(context);
            }
        });
        if changed {
            self.show();
        }
        if draw {
            self.next_frame = Some(now + FRAME_INTERVAL);
        }
        if let Some(frame) = frame {
            (self.notify)(Update::Frame(frame));
        }
        if changed || !reports.is_empty() {
            self.settle();
        }
    }

    /// 移除断开的设备，处理就绪状态的变化，再把变了的部分告诉界面。
    fn settle(&mut self) {
        let before = self.slots.len();
        self.slots.retain(|slot| {
            let gone = slot.device.gone();
            if gone {
                journal::write(&format!("{} disconnected", slot.device.tile().name));
            }
            !gone
        });
        self.lost |= self.slots.len() != before;
        self.each(|slot, context| {
            let ready = slot.device.tile().ready;
            if ready && !std::mem::replace(&mut slot.ready, ready) {
                slot.device.woke(context);
            }
            slot.ready = ready;
        });
        // 键盘休眠时设置窗口留着，其他设备的窗口关闭。
        let usable = |slot: &Slot| slot.ready || slot.device.tile().kind == Kind::Keyboard;
        if let Some(open) = self.open
            && !self
                .slots
                .iter()
                .any(|slot| slot.id == open && usable(slot))
        {
            self.close();
            (self.notify)(Update::Page(None));
        }
        let listens = self.slots.iter().any(|slot| slot.device.listens());
        if listens != std::mem::replace(&mut self.listening, listens) {
            if listens {
                let sound = self.sound.clone();
                audio::subscribe(LISTENER, move |magnitudes| {
                    let _ = sound.send(Command::Sound(magnitudes.to_vec()));
                });
            } else {
                audio::unsubscribe(LISTENER);
            }
        }
        let tiles: Vec<_> = self
            .slots
            .iter()
            .map(|slot| (slot.id, slot.device.tile()))
            .collect();
        if tiles != self.sent {
            self.sent.clone_from(&tiles);
            (self.notify)(Update::Tiles(tiles));
        }
        let mut combos: Vec<u16> = self
            .slots
            .iter()
            .flat_map(|slot| slot.device.bindings())
            .collect();
        combos.sort_unstable();
        combos.dedup();
        let launch = std::array::from_fn(|slot| {
            let command = self.context.store.text(&launch_key(slot as u16));
            command.is_some_and(|command| !command.is_empty())
        });
        if (&combos, &launch) != (&self.hotkeys.0, &self.hotkeys.1) {
            self.hotkeys = (combos.clone(), launch);
            (self.notify)(Update::Hotkeys(combos, launch));
        }
    }

    /// `RefreshBatteryForAllDevices`。
    fn refresh(&mut self, force: bool) {
        if std::mem::take(&mut self.lost) {
            self.detect();
        }
        // 从 1 算起，第一次一定会读。
        let now = self.started.elapsed().as_millis() as u64 + BATTERY_INTERVAL.as_millis() as u64;
        let ready: Vec<bool> = self
            .slots
            .iter()
            .map(|slot| slot.device.tile().ready)
            .collect();
        let steps = battery_refresh_plan(force, now, self.refreshed, &ready);
        if steps.is_empty() {
            return;
        }
        self.refreshed = now;
        for (slot, step) in self.slots.iter_mut().zip(steps) {
            match step {
                BatteryRefreshStep::Synchronize { .. } => slot.device.synchronize(&self.context),
                BatteryRefreshStep::ReadBattery { .. } => slot.device.read_battery(&self.context),
            }
        }
        self.show();
    }

    fn detect(&mut self) {
        self.lost = false;
        let found = match interfaces(ASUS_VENDOR_ID) {
            Ok(found) => found,
            Err(error) => return journal::write(&format!("peripherals: {error}")),
        };
        let connected = |product_id: u16, path: &str| {
            found
                .iter()
                .any(|item| item.product_id == product_id && item.path.contains(path))
        };
        // `Device_Changed`：不在了就移除，否则读一次电量。
        self.slots.retain_mut(|slot| {
            let present = slot.canned
                || if slot.product_id == 0 {
                    find_arion().is_some()
                } else {
                    connected(slot.product_id, &slot.path)
                };
            if present {
                slot.device.read_battery(&self.context);
            } else {
                journal::write(&format!("{} disconnected", slot.device.tile().name));
            }
            present
        });
        let observed: Vec<HidInterfaceObservation> = found
            .iter()
            .map(|item| HidInterfaceObservation {
                vendor_id: ASUS_VENDOR_ID,
                product_id: item.product_id,
                path: item.path.clone(),
                max_output_report_length: item.output_length,
                usage_pages: vec![item.usage_page],
            })
            .collect();

        self.detect_omni(&found, &observed);
        let harpe = found
            .iter()
            .find(|item| item.product_id == HARPE_II_PRODUCT_ID)
            .map(|item| resolve_harpe_ii_variant(&item.product));
        let listed = ALL_MOUSE_MODELS.into_iter().filter(|model| {
            // 源码有 StrixEvolve 这个类，但没有去找它。
            !matches!(
                model.product_id(),
                None | Some(OMNI_RECEIVER_PRODUCT_ID | HARPE_II_PRODUCT_ID)
            ) && *model != MouseModel::StrixEvolve
        });
        let fake = self.test_id("mouse_test");
        for model in harpe.into_iter().chain(listed) {
            let (Some(product_id), Some(endpoint)) = (model.product_id(), model.endpoint()) else {
                continue;
            };
            if fake == Some(product_id) {
                self.add_canned(Kind::Mouse, product_id, model.display_name(), |port, _| {
                    Box::new(MouseDevice::new(Mouse::new(model, false), port))
                });
            } else if connected(product_id, endpoint) && !self.has(product_id, endpoint) {
                let path = first_path(&found, product_id, endpoint);
                self.add_mouse(model, false, endpoint, path);
            }
        }

        let fake = self.test_id("keyboard_test");
        for model in ALL_KEYBOARD_MODELS {
            let keyboard = Keyboard::new(model);
            let product_id = keyboard.product_id();
            if product_id == OMNI_RECEIVER_PRODUCT_ID {
                continue;
            }
            if fake == Some(product_id) || (fake == Some(1) && model == KeyboardModel::Azoth) {
                let name = keyboard.display_name();
                self.add_canned(Kind::Keyboard, product_id, name, |port, context| {
                    Box::new(KeyboardDevice::new(keyboard, port, context))
                });
            } else if connected(product_id, keyboard.endpoint().unwrap_or_default()) {
                let candidates = keyboard_candidate_indices(
                    ASUS_VENDOR_ID,
                    product_id,
                    keyboard.endpoint(),
                    &observed,
                );
                let paths = candidates.into_iter().map(|index| &*found[index].path);
                self.add_keyboard(keyboard, paths.collect());
            }
        }

        for model in ALL_HEADSET_MODELS {
            let headset = Headset::new(model);
            if self.context.store.is("headset_test") && model == HeadsetModel::DeltaIi {
                let name = headset.display_name();
                self.add_canned(Kind::Headset, headset.product_id(), name, |port, _| {
                    Box::new(HeadsetDevice::new(headset, port))
                });
            } else if connected(headset.product_id(), "") {
                self.add_headset(headset, &found, &observed);
            }
        }

        // 源码只在启动时找一次硬盘盒。
        if !std::mem::replace(&mut self.arion_checked, true)
            && let Some(path) = find_arion()
        {
            let mouse = Mouse::new(MouseModel::StrixArion, false);
            let device = MouseDevice::new(mouse, Box::new(Arion(path.clone())));
            self.connect(0, path, false, Box::new(device));
        }
    }

    /// `KeyboardTestPid`。
    fn test_id(&self, key: &str) -> Option<u16> {
        let text = self.context.store.text(key);
        parse_keyboard_test_pid(text.as_deref())
            .or_else(|| self.context.store.int(key))
            .and_then(|id| u16::try_from(id).ok())
    }

    fn has(&self, product_id: u16, path: &str) -> bool {
        self.slots
            .iter()
            .any(|slot| slot.product_id == product_id && slot.path.contains(path))
    }

    /// `DedectOmniMouse`：问接收器配对了什么，键盘走 col02，鼠标走 col03。
    fn detect_omni(&mut self, found: &[HidInterface], observed: &[HidInterfaceObservation]) {
        for pairing in omni_receiver_pairings(observed) {
            let Some(channel) = pairing.mouse_channel else {
                continue;
            };
            let Some(response) = ask(&found[pairing.receiver].path, &OMNI_PAIR_QUERY) else {
                continue;
            };
            let pairs = parse_omni_pairs(&response);
            if let Some(model) = first_omni_keyboard(&pairs)
                && let Some(index) = omni_keyboard_channel(observed, pairing.receiver)
            {
                self.add_keyboard(Keyboard::new(model), vec![&found[index].path]);
            }
            let Some(model) = first_omni_mouse(&pairs) else {
                continue;
            };
            let path = &found[channel].path;
            let Some(response) = ask(path, &OMNI_BOOSTER_QUERY) else {
                continue;
            };
            if !self.has(OMNI_RECEIVER_PRODUCT_ID, path) {
                let booster = parse_omni_booster(&response).unwrap_or(false);
                self.add_mouse(model, booster, path, path.clone());
            }
        }
    }

    fn add_mouse(&mut self, model: MouseModel, booster: bool, part: &str, path: String) {
        let Some(port) = HidPort::open(&path, INPUT_TIMEOUT_MS, model.display_name()) else {
            return;
        };
        let device = MouseDevice::new(Mouse::new(model, booster), Box::new(port));
        let product_id = model.product_id().unwrap_or(0);
        self.connect(product_id, part.to_owned(), false, Box::new(device));
    }

    /// `AsusKeyboard.SetProvider`：有几个接口可选时，用回答版本查询的那个。
    fn add_keyboard(&mut self, keyboard: Keyboard, paths: Vec<&str>) {
        let name = keyboard.display_name();
        let product_id = keyboard.product_id();
        // `Equals` 连类型一起比。
        let known = |slot: &Slot| {
            slot.product_id == product_id
                && slot.name == name
                && paths.iter().any(|path| slot.path.contains(path))
        };
        if self.slots.iter().any(known) {
            return;
        }
        let open = |path: &str| HidPort::open(path, INPUT_TIMEOUT_MS, name);
        let answers = |path: &&&str| {
            let Some(mut port) = open(path) else {
                return false;
            };
            let packet = keyboard.probe_packet();
            let mut response = vec![0; packet.len()];
            port.drain(packet.len());
            port.write(&packet).is_ok()
                && port
                    .read(&mut response, packet[0])
                    .is_ok_and(|read| read > 0)
                && Keyboard::probe_response_valid(&response)
        };
        let chosen = match paths.as_slice() {
            [only] => Some(*only),
            many => many.iter().find(answers).or(many.first()).copied(),
        };
        let Some((path, mut port)) = chosen.and_then(|path| Some((path, open(path)?))) else {
            return;
        };
        port.wired = Some((product_id, path.to_owned()));
        let device = KeyboardDevice::new(keyboard, Box::new(port), &self.context);
        self.connect(product_id, path.to_owned(), false, Box::new(device));
    }

    fn add_headset(
        &mut self,
        headset: Headset,
        found: &[HidInterface],
        observed: &[HidInterfaceObservation],
    ) {
        let name = headset.display_name();
        let product_id = headset.product_id();
        if self.has(product_id, "") {
            return;
        }
        let capabilities = headset.capabilities();
        let (path, port) = if headset.model == HeadsetModel::StrixGo24 {
            let provider = WindowsHidProvider::open_by_feature_report_length(
                headset.vendor_id(),
                &[product_id],
                capabilities.packet_size,
            );
            match provider {
                Ok(provider) => {
                    let wired = Some((product_id, String::new()));
                    (
                        String::new(),
                        HidPort {
                            device: provider,
                            wired,
                        },
                    )
                }
                Err(error) => return journal::write(&format!("{name}: {error}")),
            }
        } else {
            let index = headset_candidate_index(
                ASUS_VENDOR_ID,
                product_id,
                capabilities.packet_size,
                capabilities.usage_page,
                observed,
            );
            let path = index.map(|index| found[index].path.clone());
            let Some((path, port)) = path.and_then(|path| {
                let mut port = HidPort::open(&path, HEADSET_TIMEOUT_MS, name)?;
                // 耳机只认编号。
                port.wired = Some((product_id, String::new()));
                Some((path, port))
            }) else {
                return;
            };
            (path, port)
        };
        let device = HeadsetDevice::new(headset, Box::new(port));
        self.connect(product_id, path, false, Box::new(device));
    }

    fn add_canned(
        &mut self,
        kind: Kind,
        product_id: u16,
        name: &'static str,
        build: impl FnOnce(Box<dyn Port>, &Context) -> Box<dyn Device>,
    ) {
        if !self.has(product_id, "") {
            let device = build(Box::new(Canned::new(kind, name)), &self.context);
            self.connect(product_id, String::new(), true, device);
        }
    }

    /// `Connect`：设备要一点时间才会回应，最多同步三次；仍没就绪也留在列表里。
    fn connect(
        &mut self,
        product_id: u16,
        path: String,
        canned: bool,
        mut device: Box<dyn Device>,
    ) {
        let context = &self.context;
        device.attach(context);
        for _ in 0..CONNECT_SYNC_MAX_TRIES {
            if device.tile().ready {
                break;
            }
            std::thread::sleep(Duration::from_millis(CONNECT_SYNC_RETRY_DELAY_MS));
            device.synchronize(context);
        }
        let tile = device.tile();
        let keyboard = tile.kind == Kind::Keyboard;
        if keyboard && product_id == OMNI_RECEIVER_PRODUCT_ID && !tile.ready {
            journal::write(&format!("{} does not answer over the receiver", tile.name));
            return;
        }
        journal::write(&format!(
            "{} connected{}",
            tile.name,
            if tile.ready { "" } else { ", not ready" }
        ));
        device.connected(context);
        // 列表里鼠标在前，然后是键盘和耳机。
        let rank = |kind| match kind {
            Kind::Mouse | Kind::Dock => 0,
            Kind::Keyboard => 1,
            Kind::Headset => 2,
        };
        let place = self
            .slots
            .iter()
            .position(|slot| rank(slot.device.tile().kind) > rank(tile.kind))
            .unwrap_or(self.slots.len());
        let id = self.next_id;
        self.next_id += 1;
        self.slots.insert(
            place,
            Slot {
                id,
                product_id,
                name: tile.name,
                path,
                canned,
                ready: tile.ready,
                device,
            },
        );
    }
}

fn synced(slot: &Slot, context: &Context) -> bool {
    context.store.is(match slot.device.tile().kind {
        Kind::Mouse | Kind::Dock => "mouse_aura_sync",
        Kind::Keyboard => "keyboard_aura_sync",
        Kind::Headset => "headset_aura_sync",
    })
}

fn first_path(found: &[HidInterface], product_id: u16, part: &str) -> String {
    found
        .iter()
        .find(|item| item.product_id == product_id && item.path.contains(part))
        .map_or_else(String::new, |item| item.path.clone())
}

/// 向接收器发一个查询，读回 64 字节。
fn ask(path: &str, query: &[u8; 4]) -> Option<Vec<u8>> {
    let mut port = HidPort::open(path, OMNI_STREAM_TIMEOUT_MS as u32, "Omni")?;
    port.write(query).ok()?;
    let mut response = vec![0; 64];
    let read = port.read(&mut response, query[0]).ok()?;
    (read > 0).then_some(response)
}

/// `PeripheralEventListener`：按键动作来自哪个接口因型号而异，除了指针和收发命令的
/// 接口都听。
fn listen(product_id: u16, command_path: &str) -> Vec<(WindowsHidProvider, usize)> {
    interfaces(ASUS_VENDOR_ID)
        .unwrap_or_default()
        .into_iter()
        .filter(|item| {
            item.product_id == product_id
                && item.input_length >= 2
                && !item.path.contains("mi_00")
                && !(!command_path.is_empty() && item.path.contains(command_path))
        })
        .filter_map(|item| {
            let device = WindowsHidProvider::open_path(&item.path, INPUT_TIMEOUT_MS).ok()?;
            Some((device, item.input_length))
        })
        .collect()
}

pub struct HidPort {
    device: WindowsHidProvider,
    /// 判断是否还连着用的产品编号，和接口路径要包含的文字。
    wired: Option<(u16, String)>,
}

impl HidPort {
    pub fn new(device: WindowsHidProvider) -> Self {
        Self {
            device,
            wired: None,
        }
    }

    fn open(path: &str, timeout_ms: u32, name: &str) -> Option<Self> {
        match WindowsHidProvider::open_path(path, timeout_ms) {
            Ok(device) => Some(Self::new(device)),
            Err(error) => {
                journal::write(&format!("{name}: {error}"));
                None
            }
        }
    }
}

impl Port for HidPort {
    fn write(&mut self, packet: &[u8]) -> Result<(), Gone> {
        self.device.write(packet).map(drop).map_err(|_| Gone)
    }

    fn read(&mut self, buffer: &mut [u8], report_id: u8) -> Result<usize, Gone> {
        self.device.read_report(buffer, report_id).map_err(|_| Gone)
    }

    fn drain(&mut self, size: usize) {
        let _ = self.device.drain(size);
    }

    fn set_feature(&mut self, packet: &[u8]) -> Result<(), Gone> {
        self.device.set(packet).map_err(|_| Gone)
    }

    fn get_feature(&mut self, seed: &[u8]) -> Result<Vec<u8>, Gone> {
        self.device.get(seed).map_err(|_| Gone)
    }

    fn present(&self) -> bool {
        let Some((product_id, path)) = &self.wired else {
            return false;
        };
        interfaces(ASUS_VENDOR_ID).is_ok_and(|found| {
            found
                .iter()
                .any(|item| item.product_id == *product_id && item.path.contains(path))
        })
    }
}

/// ROG Strix Arion 硬盘盒，用 SCSI 命令改灯。
struct Arion(String);

impl Port for Arion {
    fn write(&mut self, _: &[u8]) -> Result<(), Gone> {
        Ok(())
    }

    fn read(&mut self, _: &mut [u8], _: u8) -> Result<usize, Gone> {
        Ok(0)
    }

    fn drain(&mut self, _: usize) {}

    fn scsi(&mut self, packets: &[Vec<u8>]) -> bool {
        let path = wide(&self.0);
        let device = unsafe {
            CreateFileW(
                path.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                0,
                null_mut(),
            )
        };
        if device == INVALID_HANDLE_VALUE {
            return false;
        }
        let done = packets.iter().all(|packet| {
            let mut buffer = packet.clone();
            let length = buffer.len() as u32;
            let mut returned = 0;
            let accepted = unsafe {
                DeviceIoControl(
                    device,
                    ARION_SCSI_CONTROL_CODE,
                    buffer.as_ptr().cast(),
                    length,
                    buffer.as_mut_ptr().cast(),
                    length,
                    &mut returned,
                    null_mut(),
                )
            };
            arion_write_succeeded(accepted != 0, &buffer)
        });
        unsafe { CloseHandle(device) };
        done
    }
}

fn find_arion() -> Option<String> {
    let mut names = vec![0u16; 131_072];
    let length = unsafe { QueryDosDeviceW(null(), names.as_mut_ptr(), names.len() as u32) };
    names[..length as usize]
        .split(|unit| *unit == 0)
        .map(String::from_utf16_lossy)
        .find(|name| {
            let name = name.to_ascii_lowercase();
            name.starts_with("scsi#disk&ven_rog") && name.contains("&prod_esd-s1c")
        })
        .map(|name| format!(r"\\?\{name}"))
}

/// 本地时间和系统的短时间格式。
fn now() -> (OledDateTime, String) {
    let mut time = SYSTEMTIME::default();
    let mut pattern = [0u16; 80];
    let length = unsafe {
        GetLocalTime(&mut time);
        GetLocaleInfoEx(
            null(),
            LOCALE_SSHORTTIME,
            pattern.as_mut_ptr(),
            pattern.len() as i32,
        )
    };
    let now = OledDateTime {
        year: i32::from(time.wYear),
        month: time.wMonth as _,
        day: time.wDay as _,
        hour: time.wHour as _,
        minute: time.wMinute as _,
        second: time.wSecond as _,
        millisecond: time.wMilliseconds as _,
    };
    let pattern = String::from_utf16_lossy(&pattern[..(length.max(1) - 1) as usize]);
    (now, pattern)
}

#[cfg(test)]
mod tests {
    use super::super::fake::context;
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// 只记下同步了几次。
    struct Stub(Kind, Arc<AtomicU32>);

    impl Device for Stub {
        fn tile(&self) -> Tile {
            Tile {
                kind: self.0,
                ready: true,
                ..Tile::default()
            }
        }
        fn page(&self, _: &Context) -> Page {
            Page::default()
        }
        fn synchronize(&mut self, _: &Context) {}
        fn read_battery(&mut self, _: &Context) {}
        fn set(&mut self, id: &str, value: i32, context: &Context) {
            let key = match self.0 {
                Kind::Keyboard => "keyboard_aura_sync",
                Kind::Headset => "headset_aura_sync",
                _ => "mouse_aura_sync",
            };
            assert_eq!(id, "aura-sync");
            context.store.set_int(key, value);
        }
        fn sync_aura(&mut self, _: &Context) {
            self.1.fetch_add(1, Ordering::Relaxed);
        }
        fn gone(&self) -> bool {
            false
        }
    }

    /// 第一个设备的窗口里改同步，返回每个设备另外同步了几次。
    fn synced_after(value: i32, kinds: &[Kind]) -> Vec<u32> {
        let (sound, _) = mpsc::channel();
        let mut manager = Manager::new(context(), || true, Box::new(|_| {}), sound);
        let counts: Vec<Arc<AtomicU32>> = kinds.iter().map(|_| Arc::default()).collect();
        for (id, (kind, count)) in (1..).zip(kinds.iter().zip(&counts)) {
            manager.slots.push(Slot {
                id,
                product_id: 0,
                name: String::new(),
                path: String::new(),
                canned: true,
                ready: true,
                device: Box::new(Stub(*kind, count.clone())),
            });
        }
        manager.open = Some(1);
        manager.handle(Command::Set("aura-sync".into(), value));
        counts
            .iter()
            .map(|count| count.load(Ordering::Relaxed))
            .collect()
    }

    #[test]
    fn one_checkbox_syncs_every_keyboard_or_headset_but_only_one_mouse() {
        use Kind::{Headset, Keyboard, Mouse};
        assert_eq!(synced_after(1, &[Keyboard, Keyboard, Mouse]), [0, 1, 0]);
        assert_eq!(synced_after(0, &[Keyboard, Keyboard]), [0, 0]);
        assert_eq!(synced_after(1, &[Headset, Keyboard, Headset]), [0, 0, 1]);
        assert_eq!(synced_after(1, &[Mouse, Mouse]), [0, 0]);
    }
}
