//! 灯板和灯条的后台线程。机型没有这两种硬件时不启动；没有动画时停在 `recv`。

use super::clock::{Culture, Now, Windows, now};
use super::engine::{DragPhase, Engine, Event, System};
use super::gdi::{GdiPainter, download_font};
use crate::peripherals::manager::HidPort;
use crate::peripherals::store::Store;
use crate::peripherals::{Gone, Page, Port};
use crate::windows_settings::{battery_percent, on_ac_power};
use crate::{audio, journal};
use asus_hid::WindowsHidProvider;
use asus_planner::matrix::anime::{Layout, model_supported};
use asus_planner::matrix::policy::Device;
use asus_planner::matrix::slash::{Interface, Length, Slash, model_length};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::{Duration, Instant};

const ASUS_ID: u16 = 0x0b05;
const MATRIX_PRODUCT_ID: u16 = 0x193b;
const MATRIX_REPORT: usize = 640;
const SLASH_REPORT: usize = 128;
/// 播放动画时隔这么久确认一次 G-Helper 没有运行。
const RECHECK: Duration = Duration::from_secs(5);
const LISTENER: &str = "matrix";

pub enum Command {
    /// `SetAutoModes`；`true` 表示换了电源。
    Auto(bool),
    Lid(bool),
    Set(String, i32),
    /// 第几次输入、哪一行和文字。
    Text(u32, String, String),
    Open,
    Close,
    Picture(String),
    /// 位置以预览图的宽高为 1。
    Drag(DragPhase, f32, f32),
    FontReady,
    Sound(Vec<f64>),
}

pub enum Update {
    /// 找到了设备；`true` 是 Slash。
    Found(bool),
    /// 主窗口上的两个选项变了。
    State,
    Page(Box<Page>),
    /// 有新的预览图可以取。
    Preview,
    /// 要选图片。
    Choose,
}

/// 宽、高和逐行的 RGB。
type Preview = (u32, u32, Vec<u8>);

/// 界面线程拿着的一端。
pub struct Matrix {
    sender: mpsc::Sender<Command>,
    preview: Arc<Mutex<Option<Preview>>>,
}

impl Matrix {
    /// 机型没有灯板也没有灯条时返回 None，也不去找设备。
    pub fn start(
        model: &str,
        store: Store,
        allowed: fn() -> bool,
        limit: impl Fn() -> i32 + Send + 'static,
        notify: impl Fn(Update) + Send + 'static,
    ) -> Option<Self> {
        let test = store.is("matrix_test") || store.is("slash_test");
        if !test && model_length(model).is_none() && !model_supported(model) {
            return None;
        }
        let (sender, receiver) = mpsc::channel();
        let (sound, preview) = (sender.clone(), Arc::default());
        let shared = Arc::clone(&preview);
        let model = model.to_owned();
        std::thread::spawn(move || {
            if !allowed() {
                return;
            }
            let Some((device, port)) = find(&model, &store) else {
                return;
            };
            let slash = matches!(device, Device::Slash(_));
            notify(Update::Found(slash));
            let system = Box::new(Live(Box::new(limit)));
            Worker {
                engine: Engine::new(device, port, Box::<GdiPainter>::default(), system, store),
                allowed,
                checked: Instant::now(),
                notify: Box::new(notify),
                sender: sound,
                preview: shared,
                listening: false,
                open: false,
                text: 0,
                test,
            }
            .run(&receiver);
        });
        Some(Self { sender, preview })
    }

    pub fn send(&self, command: Command) {
        let _ = self.sender.send(command);
    }

    pub fn take_preview(&self) -> Option<Preview> {
        let mut preview = self.preview.lock().unwrap_or_else(PoisonError::into_inner);
        preview.take()
    }
}

fn find(model: &str, store: &Store) -> Option<(Device, Box<dyn Port>)> {
    let forced = store.text("matrix_model");
    let layout = || Layout::detect(model, forced.as_deref());
    if store.is("matrix_test") {
        return Some((Device::Matrix(layout()), Box::new(Quiet("Matrix"))));
    }
    let slash = |interface| Slash {
        interface,
        length: model_length(model).unwrap_or(Length::Short),
    };
    if store.is("slash_test") {
        let device = Device::Slash(slash(Interface::Standard));
        return Some((device, Box::new(Quiet("Slash"))));
    }
    let open = |product, length, name: &str| match WindowsHidProvider::open_by_feature_report_length(
        ASUS_ID,
        &[product],
        length,
    ) {
        Ok(device) => {
            journal::write(&format!("{name}: {}", device.feature_length()));
            Some(Box::new(HidPort::new(device)) as Box<dyn Port>)
        }
        Err(error) => {
            journal::write(&format!("{name}: {error}"));
            None
        }
    };
    if model_length(model).is_none() {
        let port = open(MATRIX_PRODUCT_ID, MATRIX_REPORT, "Matrix")?;
        return Some((Device::Matrix(layout()), port));
    }
    let interface = [Interface::Aura, Interface::Standard]
        .into_iter()
        .find(|kind| {
            let products = [kind.product_id()];
            let report = kind.report_id();
            WindowsHidProvider::open_by_feature_report(ASUS_ID, &products, report, 0).is_ok_and(
                |found| {
                    found
                        .iter()
                        .any(|(_, device)| device.feature_length() >= SLASH_REPORT)
                },
            )
        })?;
    let port = open(interface.product_id(), SLASH_REPORT, "Slash")?;
    Some((Device::Slash(slash(interface)), port))
}

struct Live(Box<dyn Fn() -> i32 + Send>);

impl System for Live {
    fn now(&self) -> Now {
        now()
    }

    fn culture(&self) -> &dyn Culture {
        &Windows
    }

    fn plugged_in(&self) -> bool {
        on_ac_power() == Some(true)
    }

    fn battery(&self) -> Option<u8> {
        battery_percent()
    }

    fn charge_limit(&self) -> i32 {
        (self.0)()
    }
}

/// 没有实物时查看窗口用的假设备：设置只记进日志，每一帧画面不记。
struct Quiet(&'static str);

impl Port for Quiet {
    fn write(&mut self, _: &[u8]) -> Result<(), Gone> {
        Ok(())
    }

    fn read(&mut self, _: &mut [u8], _: u8) -> Result<usize, Gone> {
        Ok(0)
    }

    fn drain(&mut self, _: usize) {}

    fn set_feature(&mut self, packet: &[u8]) -> Result<(), Gone> {
        let frame = matches!(packet[1..3], [0xc0, 2 | 3] | [0xd3, 0]);
        if !frame {
            let bytes: Vec<String> = packet.iter().take(17).map(|b| format!("{b:02X}")).collect();
            journal::write(&format!("{} (Test): {}", self.0, bytes.join("-")));
        }
        Ok(())
    }

    fn get_feature(&mut self, seed: &[u8]) -> Result<Vec<u8>, Gone> {
        let mut answer = seed.to_vec();
        (answer[6], answer[8]) = (1, 1);
        Ok(answer)
    }
}

struct Worker {
    engine: Engine,
    allowed: fn() -> bool,
    checked: Instant,
    notify: Box<dyn Fn(Update) + Send>,
    sender: mpsc::Sender<Command>,
    preview: Arc<Mutex<Option<Preview>>>,
    listening: bool,
    open: bool,
    /// 最后一次输入。
    text: u32,
    test: bool,
}

impl Worker {
    fn run(mut self, receiver: &mpsc::Receiver<Command>) {
        loop {
            let first = match self.engine.due() {
                None => match receiver.recv() {
                    Ok(command) => Some(command),
                    Err(_) => return,
                },
                Some(due) => {
                    let wait = due.saturating_duration_since(Instant::now());
                    match receiver.recv_timeout(wait) {
                        Ok(command) => Some(command),
                        Err(mpsc::RecvTimeoutError::Timeout) => None,
                        Err(mpsc::RecvTimeoutError::Disconnected) => return,
                    }
                }
            };
            let mut waiting = first.into_iter().chain(receiver.try_iter()).peekable();
            while let Some(command) = waiting.next() {
                // 声音和拖动来得比设备写得快时只处理最新的。
                let stale = matches!(
                    (&command, waiting.peek()),
                    (Command::Sound(_), Some(Command::Sound(_)))
                        | (
                            Command::Drag(DragPhase::Move, ..),
                            Some(Command::Drag(DragPhase::Move, ..))
                        )
                );
                if !stale {
                    self.handle(command);
                }
            }
            if self.engine.due().is_some() && self.permitted() {
                self.engine.tick(Instant::now());
            }
            self.settle();
        }
    }

    /// 动画播放中不必每一帧都查有没有别的写入者。
    fn permitted(&mut self) -> bool {
        if self.checked.elapsed() >= RECHECK {
            self.checked = Instant::now();
            if !(self.allowed)() {
                self.engine.halt();
                return false;
            }
        }
        true
    }

    fn handle(&mut self, command: Command) {
        if let Command::Text(text, ..) = command {
            self.text = text;
        }
        let frame = matches!(command, Command::Sound(_) | Command::Drag(..));
        let allowed = if frame {
            self.permitted()
        } else {
            (self.allowed)()
        };
        if !allowed && !matches!(command, Command::Close) {
            return;
        }
        let refresh = !frame && !matches!(command, Command::Close);
        match command {
            Command::Auto(power_changed) => self.engine.apply_auto(power_changed),
            Command::Lid(closed) => self.engine.set_lid(closed),
            Command::Set(id, value) => self.engine.set(&id, value),
            Command::Text(_, id, text) => self.engine.write(&id, &text),
            Command::Open => {
                self.open = true;
                if self.engine.opened() && !self.test {
                    self.download();
                }
            }
            Command::Close => {
                self.open = false;
                self.engine.closed();
            }
            Command::Picture(path) => self.engine.choose(&path),
            Command::Drag(phase, x, y) => self.engine.drag(phase, (x, y)),
            Command::FontReady => self.engine.font_ready(),
            Command::Sound(magnitudes) => self.engine.hear(&magnitudes, audio::now_ms()),
        }
        if refresh {
            self.show();
        }
    }

    /// 把现在的内容送到开着的窗口。
    fn show(&self) {
        if self.open {
            let page = Page {
                text: self.text,
                ..self.engine.page()
            };
            (self.notify)(Update::Page(Box::new(page)));
        }
    }

    fn download(&self) {
        let sender = self.sender.clone();
        std::thread::spawn(move || {
            if download_font() {
                let _ = sender.send(Command::FontReady);
            }
        });
    }

    fn settle(&mut self) {
        let listens = self.engine.listens();
        if listens != self.listening {
            self.listening = listens;
            if listens {
                let sender = Mutex::new(self.sender.clone());
                audio::subscribe(LISTENER, move |magnitudes| {
                    let sender = sender.lock().unwrap_or_else(PoisonError::into_inner);
                    let _ = sender.send(Command::Sound(magnitudes.to_vec()));
                });
            } else {
                audio::unsubscribe(LISTENER);
            }
        }
        for event in std::mem::take(&mut self.engine.events) {
            match event {
                Event::State => (self.notify)(Update::State),
                Event::Choose => (self.notify)(Update::Choose),
                Event::Page => self.show(),
                Event::Preview => {
                    let image = self.engine.render();
                    let mut slot = self.preview.lock().unwrap_or_else(PoisonError::into_inner);
                    // 上一张还没取走时换成新的，不再通知。
                    let waiting = std::mem::replace(&mut *slot, image).is_some();
                    drop(slot);
                    if !waiting {
                        (self.notify)(Update::Preview);
                    }
                }
            }
        }
    }
}
