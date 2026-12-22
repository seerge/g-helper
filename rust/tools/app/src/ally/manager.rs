//! 手柄的后台线程。

use super::adl::Adl;
use super::engine::{Engine, Host, State};
use crate::control::Control;
use crate::journal;
use crate::keyboard_light::{accepted, input_found, set_feature};
use crate::peripherals::Page;
use crate::peripherals::store::Store;
use asus_planner::ally::{FpsLimitRequest, TIMER_INTERVAL_MS, TdpLimits};
use asus_planner::input::hid::INPUT_ID;
use std::cell::OnceCell;
use std::sync::{Arc, mpsc};
use std::time::Duration;

const TICK: Duration = Duration::from_millis(TIMER_INTERVAL_MS as u64);

pub enum Command {
    /// `SetAutoModes`。
    Init,
    ServicesChanged,
    ToggleMode,
    /// 用按键切换，要提示。
    ToggleModeHotkey,
    ToggleAutoTdp,
    /// `true` 为用快捷键，要提示。
    ToggleFps(bool),
    Set(String, i32),
    Open,
    Close,
}

pub enum Update {
    State(State),
    Page(Box<Page>),
    /// 文字，以及是不是手柄模式。
    Toast(String, bool),
    /// 关掉 AutoTDP 后重新套用性能模式。
    RestoreMode,
}

pub struct Ally(mpsc::Sender<Command>);

impl Ally {
    /// 不是 Ally 时返回 None。`ally_test` 用来在没有实机时查看窗口，写入只记日志。
    pub fn start(
        control: Arc<Control>,
        store: Store,
        allowed: fn() -> bool,
        notify: impl Fn(Update) + Send + 'static,
    ) -> Option<Self> {
        let test = store.is("ally_test");
        if !test && !control.model.is_ally() {
            return None;
        }
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let model = control.model.clone();
            let live = Live {
                control,
                adl: OnceCell::new(),
                test,
                restore: false,
                tdp_error: String::new(),
            };
            Worker {
                engine: Engine::new(live, store, model),
                allowed,
                notify: Box::new(notify),
                shown: None,
                open: false,
            }
            .run(&receiver);
        });
        Some(Self(sender))
    }

    pub fn send(&self, command: Command) {
        let _ = self.0.send(command);
    }
}

struct Live {
    control: Arc<Control>,
    adl: OnceCell<Option<Adl>>,
    test: bool,
    restore: bool,
    tdp_error: String,
}

impl Live {
    fn adl(&self) -> Option<&Adl> {
        self.adl
            .get_or_init(|| if self.test { None } else { Adl::open() })
            .as_ref()
    }
}

fn log(what: &str, result: Result<(), String>) {
    if let Err(error) = result {
        journal::write(&format!("{what}: {error}"));
    }
}

impl Host for Live {
    fn found(&mut self) -> bool {
        self.test || input_found(INPUT_ID)
    }

    fn report(&mut self, report: &[u8]) {
        if self.test {
            let bytes: Vec<String> = report.iter().map(|byte| format!("{byte:02X}")).collect();
            return journal::write(&format!("Ally (Test): {}", bytes.join("-")));
        }
        log("controller", accepted([set_feature(INPUT_ID, report)]));
    }

    fn init_input(&mut self) {
        if !self.test {
            log("function keys", self.control.init_keys());
        }
    }

    fn backlight(&mut self) {
        if !self.test {
            log("controller light", self.control.light_level(None));
            crate::ambient::reset();
        }
    }

    fn sleep(&mut self, ms: u16) {
        std::thread::sleep(Duration::from_millis(ms.into()));
    }

    fn start_fps(&mut self) {
        if let Some(adl) = self.adl() {
            adl.start();
        }
    }

    fn stop_fps(&mut self) {
        if let Some(adl) = self.adl() {
            adl.stop();
        }
    }

    fn fps(&mut self) -> f32 {
        self.adl().map_or(0., Adl::fps)
    }

    fn power(&mut self) -> i32 {
        self.adl().map_or(0, Adl::power)
    }

    fn usage(&mut self) -> Option<i32> {
        self.adl()?.usage()
    }

    fn fps_limit(&mut self) -> Option<i32> {
        self.adl()?.limit()
    }

    fn set_fps_limit(&mut self, request: FpsLimitRequest) {
        if let Some(adl) = self.adl() {
            adl.set_limit(request);
        }
    }

    fn limits(&mut self) -> TdpLimits {
        TdpLimits {
            configured_watts: self.control.settings().power.map(|(total, _)| total),
            current_base_mode: self.control.base(),
        }
    }

    fn write_tdp(&mut self, watts: i32) {
        if self.test {
            return journal::write(&format!("Ally (Test): AutoTDP {watts} W"));
        }
        // 每 300 毫秒可能写一次，同样的错误只记一次。
        let error = self.control.write_auto_tdp(watts).err().unwrap_or_default();
        if error != self.tdp_error {
            if !error.is_empty() {
                journal::write(&format!("AutoTDP: {error}"));
            }
            self.tdp_error = error;
        }
    }

    fn restore_mode(&mut self) {
        self.restore = true;
    }
}

struct Worker {
    engine: Engine<Live>,
    allowed: fn() -> bool,
    notify: Box<dyn Fn(Update) + Send>,
    shown: Option<State>,
    open: bool,
}

impl Worker {
    fn run(mut self, receiver: &mpsc::Receiver<Command>) {
        loop {
            let command = if self.engine.ticking() {
                match receiver.recv_timeout(TICK) {
                    Ok(command) => Some(command),
                    Err(mpsc::RecvTimeoutError::Timeout) => None,
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                }
            } else {
                match receiver.recv() {
                    Ok(command) => Some(command),
                    Err(_) => return,
                }
            };
            match command {
                Some(Command::Close) => self.open = false,
                // G-Helper 运行时由它控制。
                _ if !(self.allowed)() => {
                    if command.is_none() {
                        std::thread::sleep(TICK);
                    }
                }
                Some(command) => self.handle(command),
                None => self.engine.tick(),
            }
            self.settle();
        }
    }

    fn handle(&mut self, command: Command) {
        match command {
            Command::Init => self.engine.init(),
            Command::ServicesChanged => self.engine.services_changed(),
            Command::ToggleMode => self.engine.toggle_mode(),
            Command::ToggleModeHotkey => {
                let mode = self.engine.toggle_mode_hotkey();
                (self.notify)(Update::Toast(mode.to_owned(), true));
            }
            Command::ToggleAutoTdp => self.engine.toggle_auto_tdp(),
            Command::ToggleFps(toast) => {
                self.engine.toggle_fps_limit();
                if toast {
                    let text = fps_text(self.engine.state().fps_limit);
                    (self.notify)(Update::Toast(text, false));
                }
            }
            Command::Set(id, value) => {
                self.engine.set(&id, value);
                self.show();
            }
            Command::Open => {
                self.open = true;
                self.show();
            }
            Command::Close => {}
        }
    }

    fn show(&self) {
        if self.open {
            (self.notify)(Update::Page(Box::new(self.engine.page())));
        }
    }

    fn settle(&mut self) {
        if std::mem::take(&mut self.engine.host.restore) {
            (self.notify)(Update::RestoreMode);
        }
        let state = self.engine.state();
        if self.shown != Some(state) {
            self.shown = Some(state);
            (self.notify)(Update::State(state));
        }
    }
}

/// `VisualiseFPSLimit`；0 为没有限制。
pub fn fps_text(limit: i32) -> String {
    match limit {
        0 => String::from("FPS Limit OFF"),
        limit => format!("FPS Limit {limit}"),
    }
}
