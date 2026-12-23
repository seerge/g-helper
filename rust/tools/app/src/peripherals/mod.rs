//! ASUS 外设：鼠标、键盘和耳机的连接与设置窗口（`Peripherals/` 和三个 `*Settings.cs`）。
//!
//! 报文和各型号的规则来自 `asus-planner`；这里负责收发、记住状态，并把设置窗口的内容
//! 整理成一行一行的 `Row`。除了 `manager`，都不依赖 Windows，可以用假设备测试。
//! 照源码移植，没有用实际的外设验证过。
#![cfg_attr(not(windows), allow(dead_code))]

#[cfg(windows)]
pub mod canned;
pub mod headset;
pub mod keyboard;
pub mod laptop;
#[cfg(windows)]
pub mod manager;
pub mod mouse;
pub mod store;

use asus_planner::keyboard::OledDateTime;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;
use store::Store;

static BUS: Mutex<()> = Mutex::new(());

/// `AsusHid.hidLock`：内置键盘和 Slash 共用一个设备，一问一答之间不能插进别的报文。
pub fn bus() -> MutexGuard<'static, ()> {
    BUS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `Logger.WriteLine`；只有 Windows 上有日志文件。
fn log(line: &str) {
    #[cfg(windows)]
    crate::journal::write(line);
    #[cfg(not(windows))]
    let _ = line;
}

/// `BitConverter.ToString(packet, 0, length)`。
fn hex(packet: &[u8], length: usize) -> String {
    let bytes = packet.iter().take(length).map(|byte| format!("{byte:02X}"));
    bytes.collect::<Vec<_>>().join("-")
}

/// 设备已经断开，或者 Windows 拒绝读写。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gone;

/// 一个打开的 HID 接口。
pub trait Port {
    fn write(&mut self, packet: &[u8]) -> Result<(), Gone>;
    /// 读一个输入报告，第 0 字节是报告编号。返回 0 表示超时。
    fn read(&mut self, buffer: &mut [u8], report_id: u8) -> Result<usize, Gone>;
    /// 丢弃排队中的输入报告。
    fn drain(&mut self, size: usize);
    fn set_feature(&mut self, _packet: &[u8]) -> Result<(), Gone> {
        Err(Gone)
    }
    fn get_feature(&mut self, _seed: &[u8]) -> Result<Vec<u8>, Gone> {
        Err(Gone)
    }
    /// `IsDeviceConnected`：读写失败后，看系统里还有没有这个设备。
    fn present(&self) -> bool {
        true
    }
    /// 设置里指定的假设备（`TestMode`）。
    fn test(&self) -> bool {
        false
    }
    /// 依次发出 SCSI 命令，全部成功才返回 true。只有硬盘盒用。
    fn scsi(&mut self, _packets: &[Vec<u8>]) -> bool {
        false
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum RowKind {
    #[default]
    Section,
    Combo,
    Slider,
    Check,
    Color,
    /// 一排按钮，选中其中一个。
    Choice,
    /// 一排按钮，按下就执行，`id` 后面加上序号。
    Action,
    /// 一排色块，按下后直接选用。
    Palette,
    Text,
}

/// 设置窗口的一行。文字里 `{}` 括起来的部分由界面翻译。
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub kind: RowKind,
    pub id: String,
    pub label: String,
    pub value: i32,
    /// 滑块的范围；显示的数字是 `value * scale + base`，后面接 `text`。
    pub range: (i32, i32, i32),
    pub scale: i32,
    pub base: i32,
    pub text: String,
    /// 滑块为 0 时显示的文字，空则显示数字。
    pub zero: String,
    /// 滑块的刻度按比例分布，并且可以直接输入数字。
    pub exponential: bool,
    pub options: Arc<[String]>,
    /// 各按钮的颜色，0xRRGGBB；空表示没有。
    pub colors: Vec<i32>,
    /// 按钮可以删除，发出 `{id}-delete`。
    pub removable: bool,
    pub enabled: bool,
}

impl Row {
    fn new(kind: RowKind, id: &str, label: &str, value: i32) -> Self {
        Self {
            kind,
            id: id.to_owned(),
            label: label.to_owned(),
            value,
            range: (0, 100, 1),
            scale: 1,
            base: 0,
            text: String::new(),
            zero: String::new(),
            exponential: false,
            options: Arc::from([]),
            colors: Vec::new(),
            removable: false,
            enabled: true,
        }
    }

    pub fn section(label: &str) -> Self {
        Self::new(RowKind::Section, "", label, 0)
    }

    pub fn check(id: &str, label: &str, checked: bool) -> Self {
        Self::new(RowKind::Check, id, label, i32::from(checked))
    }

    pub fn slider(id: &str, label: &str, value: i32, range: (i32, i32, i32), unit: &str) -> Self {
        let mut row = Self::new(RowKind::Slider, id, label, value);
        row.range = range;
        row.text = unit.to_owned();
        row
    }

    /// 没有选中的写 None。
    pub fn combo(id: &str, label: &str, index: Option<usize>, options: Vec<String>) -> Self {
        let mut row = Self::new(RowKind::Combo, id, label, position(index));
        row.options = options.into();
        row
    }

    pub fn choice(id: &str, label: &str, index: Option<usize>, options: Vec<String>) -> Self {
        let mut row = Self::combo(id, label, index, options);
        row.kind = RowKind::Choice;
        row
    }

    pub fn action(id: &str, options: &[&str]) -> Self {
        let options = options.iter().map(|text| (*text).to_owned()).collect();
        let mut row = Self::combo(id, "", None, options);
        row.kind = RowKind::Action;
        row
    }

    pub fn text(id: &str, label: &str, text: String) -> Self {
        let mut row = Self::new(RowKind::Text, id, label, 0);
        row.text = text;
        row
    }

    pub fn color(id: &str, label: &str, rgb: i32) -> Self {
        Self::new(RowKind::Color, id, label, rgb & 0xff_ffff)
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

fn position(index: Option<usize>) -> i32 {
    index
        .and_then(|index| i32::try_from(index).ok())
        .unwrap_or(-1)
}

/// 键盘窗口的按键图。单位是一个标准键宽。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Key {
    pub legend: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub rgb: i32,
    /// 改绑过。
    pub bound: bool,
    /// 指针停在上面时显示的文字；空表示没有。
    pub tip: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    pub title: String,
    /// 没有电池的设备为 None。
    pub battery: Option<(i32, bool)>,
    /// 代替百分比显示的文字。
    pub battery_text: String,
    pub rows: Vec<Row>,
    /// 左边的一栏：按键绑定。
    pub side: Vec<Row>,
    pub keys: Vec<Key>,
    pub selected_key: Option<usize>,
    /// 按键图或预览图下面的行。
    pub below: Vec<Row>,
    /// 灯板预览图的宽和高；没有灯板时为 None。
    pub picture: Option<(f32, f32)>,
    /// 做这一页之前收到的最后一次输入。
    pub text: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Kind {
    #[default]
    Mouse,
    Keyboard,
    Headset,
    /// 硬盘盒和手柄座，归在鼠标里，只是图标不同。
    Dock,
}

/// 主窗口上的一个按钮。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tile {
    pub name: String,
    pub kind: Kind,
    pub ready: bool,
    pub battery: Option<(i32, bool)>,
}

/// 笔记本当前的灯效，同步给外设时用。数值与源码的 `aura_*` 键相同。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Aura {
    pub mode: i32,
    pub speed: i32,
    pub color: i32,
    pub color2: i32,
}

/// 设备处理一次改动时能用到的外部状态。
pub struct Context {
    pub store: Store,
    pub aura: Aura,
    /// 本地时间和系统的短时间格式，键盘屏幕的时钟用。
    pub now: fn() -> (OledDateTime, String),
}

pub trait Device {
    fn tile(&self) -> Tile;
    fn page(&self, context: &Context) -> Page;
    /// `SynchronizeDevice`：读出全部设置。
    fn synchronize(&mut self, context: &Context);
    fn read_battery(&mut self, context: &Context);
    /// 接口刚打开，还没有同步。
    fn attach(&mut self, _context: &Context) {}
    /// 连接成功后、加入列表前做的事。
    fn connected(&mut self, _context: &Context) {}
    fn set(&mut self, id: &str, value: i32, context: &Context);
    fn set_text(&mut self, _id: &str, _text: &str, _context: &Context) {}
    /// 设备从休眠回来；不保存在设备里的灯效要重新写。
    fn woke(&mut self, _context: &Context) {}
    /// `RestoreKeyboardLighting`：屏幕重新点亮。
    fn restore(&mut self, _context: &Context) {}
    /// 笔记本的灯效变了。
    fn sync_aura(&mut self, context: &Context);
    /// 直接显示一种颜色，不保存。
    fn stream(&mut self, _rgb: i32, _context: &Context) {}
    /// 设置窗口开着时收到的事件报告。返回是否需要更新窗口。
    fn event(&mut self, _report: &[u8], _context: &Context) -> bool {
        false
    }
    fn export(&self) -> Option<Vec<u8>> {
        None
    }
    /// 不是这种设备的文件时返回 false。
    fn import(&mut self, _data: &[u8], _context: &Context) -> bool {
        false
    }
    /// 要不要系统正在播放的声音。
    fn listens(&self) -> bool {
        false
    }
    /// 声音的一帧频谱。
    fn hear(&mut self, _magnitudes: &[f64]) {}
    /// 设置窗口打开。
    fn opened(&mut self, _context: &Context) {}
    /// 下一帧灯效预览，没有动画时返回 None。
    fn frame(&mut self, _context: &Context) -> Option<Vec<i32>> {
        None
    }
    /// 下一次定时动作的时间。
    fn due(&self) -> Option<Instant> {
        None
    }
    fn tick(&mut self, _context: &Context) {}
    /// 设置窗口关闭。
    fn closed(&mut self, _context: &Context) {}
    /// 需要注册的全局快捷键绑定过的动作码。
    fn bindings(&self) -> Vec<u16> {
        Vec::new()
    }
    fn gone(&self) -> bool;
}

/// 去掉透明度。
fn rgb(argb: u32) -> i32 {
    (argb & 0xff_ffff) as i32
}

fn argb(rgb: i32) -> u32 {
    0xff00_0000 | (rgb as u32 & 0xff_ffff)
}

#[cfg(test)]
pub(crate) mod fake {
    use super::store::Store;
    use super::{Aura, Context, Gone, OledDateTime, Port};
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};

    pub fn context() -> Context {
        Context {
            store: Store::load(None, |_| None),
            aura: Aura::default(),
            now: || {
                let now = OledDateTime {
                    year: 2026,
                    month: 12,
                    day: 22,
                    hour: 15,
                    minute: 4,
                    second: 30,
                    millisecond: 0,
                };
                (now, String::from("HH:mm"))
            },
        }
    }

    type Reply = Box<dyn Fn(&[u8]) -> Option<Vec<u8>> + Send>;

    /// 按收到的报文回应，并记下全部写入。
    pub struct FakePort {
        pub written: Arc<Mutex<Vec<Vec<u8>>>>,
        queue: VecDeque<Vec<u8>>,
        reply: Reply,
    }

    impl FakePort {
        pub fn new(reply: impl Fn(&[u8]) -> Option<Vec<u8>> + Send + 'static) -> Self {
            Self {
                written: Arc::default(),
                queue: VecDeque::new(),
                reply: Box::new(reply),
            }
        }
    }

    impl Port for FakePort {
        fn write(&mut self, packet: &[u8]) -> Result<(), Gone> {
            self.written.lock().unwrap().push(packet.to_vec());
            self.queue.extend((self.reply)(packet));
            Ok(())
        }
        fn read(&mut self, buffer: &mut [u8], _: u8) -> Result<usize, Gone> {
            let Some(report) = self.queue.pop_front() else {
                return Ok(0);
            };
            let length = report.len().min(buffer.len());
            buffer.fill(0);
            buffer[..length].copy_from_slice(&report[..length]);
            Ok(buffer.len())
        }
        fn drain(&mut self, _: usize) {
            self.queue.clear();
        }
        fn set_feature(&mut self, packet: &[u8]) -> Result<(), Gone> {
            self.write(packet)
        }
        fn get_feature(&mut self, seed: &[u8]) -> Result<Vec<u8>, Gone> {
            Ok(self.queue.pop_front().unwrap_or_else(|| seed.to_vec()))
        }
        fn scsi(&mut self, packets: &[Vec<u8>]) -> bool {
            self.written.lock().unwrap().extend_from_slice(packets);
            true
        }
    }

    /// 除报告编号外全零的写入，取前 `length` 字节方便比较。
    pub fn heads(written: &Arc<Mutex<Vec<Vec<u8>>>>, length: usize) -> Vec<Vec<u8>> {
        let mut written = written.lock().unwrap();
        written
            .drain(..)
            .map(|packet| packet[..length.min(packet.len())].to_vec())
            .collect()
    }
}
