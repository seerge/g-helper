use super::clock::{Culture, Now};
use super::engine::{DragPhase, Engine, Event, Image, Painter, Raster, System};
use crate::peripherals::fake::{FakePort, heads};
use crate::peripherals::store::Store;
use crate::peripherals::{Gone, Port};
use asus_planner::matrix::anime::{Layout, Model};
use asus_planner::matrix::policy::{CLOCK, Device, PICTURE, TEXT};
use asus_planner::matrix::slash::{Interface, Length, Slash};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct Photo(usize);

impl Image for Photo {
    fn size(&self) -> (i32, i32) {
        (40, 40)
    }
    fn frames(&self) -> usize {
        self.0
    }
    fn select(&self, _: usize) {}
    fn delays(&self) -> Option<Vec<u8>> {
        Some(vec![10, 0, 0, 0])
    }
    fn draw(&self, canvas: (i32, i32), _: [f32; 4], _: i32) -> Option<Raster> {
        Some(vec![vec![[200; 3]; canvas.0 as usize]; canvas.1 as usize])
    }
}

/// 每个字画成 4×6 的实心方块。
struct Blocks;

impl Painter for Blocks {
    fn has_font(&self) -> bool {
        true
    }
    fn find_font(&mut self) {}
    fn text(&self, text: &str, _: &str, _: f32, height: i32, y: f32) -> Option<Raster> {
        let row = |at: i32| match at - y as i32 {
            0..6 => vec![[255; 3]; text.chars().count() * 4],
            _ => vec![[0; 3]; text.chars().count() * 4],
        };
        (!text.is_empty()).then(|| (0..height).map(row).collect())
    }
    fn open(&self, path: &str) -> Option<Box<dyn Image>> {
        let frames = path.strip_suffix(".gif").map_or(1, |_| 3);
        Some(Box::new(Photo(frames)))
    }
}

struct Plain;

impl Culture for Plain {
    fn part(&self, token: &str) -> String {
        token.to_owned()
    }
    fn standard(&self, _: char) -> Option<String> {
        None
    }
}

struct Desk {
    plugged_in: bool,
}

impl System for Desk {
    fn now(&self) -> Now {
        Now {
            year: 2026,
            month: 12,
            day: 22,
            hour: 9,
            minute: 5,
            second: 0,
            millisecond: 0,
        }
    }
    fn culture(&self) -> &dyn Culture {
        &Plain
    }
    fn plugged_in(&self) -> bool {
        self.plugged_in
    }
    fn battery(&self) -> Option<u8> {
        Some(40)
    }
    fn charge_limit(&self) -> i32 {
        80
    }
}

/// Slash 的每个查询都有一条打开着的记录。
struct Records(FakePort);

impl Port for Records {
    fn write(&mut self, packet: &[u8]) -> Result<(), Gone> {
        self.0.write(packet)
    }
    fn read(&mut self, _: &mut [u8], _: u8) -> Result<usize, Gone> {
        Err(Gone)
    }
    fn drain(&mut self, _: usize) {}
    fn set_feature(&mut self, packet: &[u8]) -> Result<(), Gone> {
        self.0.write(packet)
    }
    fn get_feature(&mut self, seed: &[u8]) -> Result<Vec<u8>, Gone> {
        let mut reply = seed.to_vec();
        if reply[2] == 3 {
            reply[5] = 1;
        }
        (reply[6], reply[8]) = (7, 1);
        Ok(reply)
    }
}

type Written = Arc<Mutex<Vec<Vec<u8>>>>;

fn start(device: Device, plugged_in: bool) -> (Engine, Store, Written) {
    let port = Records(FakePort::new(|_| None));
    let written = Arc::clone(&port.0.written);
    let store = Store::load(None, |_| None);
    let system = Box::new(Desk { plugged_in });
    let engine = Engine::new(
        device,
        Box::new(port),
        Box::new(Blocks),
        system,
        store.clone(),
    );
    (engine, store, written)
}

fn matrix(plugged_in: bool) -> (Engine, Store, Written) {
    start(Device::Matrix(Layout::new(Model::Ga402)), plugged_in)
}

fn slash() -> (Engine, Store, Written) {
    let slash = Slash {
        interface: Interface::Standard,
        length: Length::Short,
    };
    start(Device::Slash(slash), true)
}

const PAGES: [[u8; 3]; 4] = [
    [0x5e, 0xc0, 2],
    [0x5e, 0xc0, 2],
    [0x5e, 0xc0, 2],
    [0x5e, 0xc0, 3],
];

fn later(engine: &mut Engine, wait: u64) {
    engine.tick(Instant::now() + Duration::from_millis(wait));
}

#[test]
fn built_in_animation_is_selected_after_waking() {
    let (mut engine, store, written) = matrix(true);
    store.set_int("matrix_brightness", 2);
    store.set_int("matrix_running", 1);
    engine.apply(true);
    let packets = heads(&written, 4);
    assert_eq!(packets[0], *b"\x5eASU");
    assert_eq!(packets[1], *b"\x5eASU");
    assert_eq!(packets[2], [0x5e, 0xc3, 1, 0]);
    assert_eq!(packets[3], [0x5e, 0xc0, 4, 2]);
    assert_eq!(packets[4], [0x5e, 0xc4, 1, 0]);
    assert_eq!(packets[5][..2], [0x5e, 0xc5]);
    assert_eq!(packets.len(), 6);
    assert_eq!(engine.due(), None);
}

#[test]
fn battery_and_lid_turn_the_matrix_off() {
    let (mut engine, store, written) = matrix(false);
    store.set_int("matrix_brightness", 2);
    engine.set("matrix_auto", 1);
    let off = [0x5e, 0xc3, 1, 0x80];
    assert_eq!(heads(&written, 4), [off, off]);
    engine.set("matrix_auto", 0);
    heads(&written, 4);
    // 没有打开这个选项时合上盖子什么都不发。
    engine.set_lid(true);
    assert!(heads(&written, 4).is_empty());
    engine.set("matrix_lid", 1);
    let packets = heads(&written, 4);
    assert_eq!(packets[1..], [off, off]);
    engine.set_lid(false);
    assert_eq!(heads(&written, 4)[2], [0x5e, 0xc3, 1, 0]);
}

#[test]
fn clock_is_drawn_every_second() {
    let (mut engine, store, written) = matrix(true);
    store.set_int("matrix_brightness", 1);
    engine.set("matrix_running", CLOCK);
    assert_eq!(engine.events, [Event::State]);
    heads(&written, 3);
    later(&mut engine, 500);
    assert!(heads(&written, 3).is_empty());
    later(&mut engine, 1100);
    assert_eq!(heads(&written, 3).len(), 4);
    engine.set("matrix_clock_battery", 1);
    assert_eq!(heads(&written, 3), PAGES[..]);
}

#[test]
fn unreadable_clock_formats_are_not_saved() {
    let (mut engine, store, _) = matrix(true);
    store.set_int("matrix_running", CLOCK);
    engine.opened();
    engine.write("matrix_time", "'HH");
    engine.write("matrix_date", "dd.MM");
    later(&mut engine, 600);
    assert_eq!(store.text("matrix_time"), None);
    assert_eq!(store.text("matrix_date").as_deref(), Some("dd.MM"));
}

/// 每一次改动以后窗口都重新显示，文字框里正在输入的不能变回保存过的。
#[test]
fn text_boxes_keep_what_was_typed() {
    let shown = |engine: &Engine, id: &str| {
        let row = engine.page().below.into_iter().find(|row| row.id == id);
        row.unwrap().text
    };
    let (mut engine, store, _) = matrix(true);
    store.set_int("matrix_running", TEXT);
    engine.opened();
    engine.write("matrix_text", "Hi");
    assert_eq!(shown(&engine, "matrix_text"), "Hi");
    later(&mut engine, 600);
    assert_eq!(shown(&engine, "matrix_text"), "Hi");

    engine.set("matrix_running", CLOCK);
    engine.write("matrix_time", "'HH");
    engine.write("matrix_date", "dd.MM");
    later(&mut engine, 600);
    // 只有文字的那个定时器才换到文字。
    assert_eq!(store.int("matrix_running"), Some(CLOCK));
    assert_eq!(shown(&engine, "matrix_time"), "'HH");
    assert_eq!(shown(&engine, "matrix_date"), "dd.MM");
    engine.set("matrix-reset", 0);
    assert_eq!(shown(&engine, "matrix_time"), "HH:mm");
    assert_eq!(shown(&engine, "matrix_date"), "yy.MM.dd");
}

#[test]
fn typed_text_is_applied_once_typing_stops() {
    let (mut engine, store, written) = matrix(true);
    store.set_int("matrix_brightness", 1);
    store.set_int("matrix_running", TEXT);
    engine.opened();
    heads(&written, 3);
    engine.write("matrix_text", "Hi");
    later(&mut engine, 100);
    assert!(heads(&written, 3).is_empty());
    later(&mut engine, 600);
    assert_eq!(store.text("matrix_text").as_deref(), Some("Hi"));
    let packets = heads(&written, 3);
    assert_eq!(packets[0], [0x5e, 0xc4, 1]);
    assert_eq!(packets[1..], PAGES);
    engine.set("matrix_text_running", 1);
    heads(&written, 3);
    later(&mut engine, 150);
    assert_eq!(heads(&written, 3), PAGES[..]);
}

/// 打完字马上选了别的画面：灯板换回文字时，窗口也要换到文字那一页。
#[test]
fn the_window_follows_when_typed_text_takes_over() {
    let text_page = |engine: &Engine| engine.page().below[0].id == "matrix_text";
    let (mut engine, _, _) = matrix(true);
    engine.opened();
    engine.set("matrix_running", TEXT);
    engine.write("matrix_text", "Hi");
    engine.set("matrix_running", CLOCK);
    assert!(!text_page(&engine));
    engine.events.clear();
    later(&mut engine, 600);
    assert!(text_page(&engine));
    assert!(engine.events.contains(&Event::Page));
    // 本来就在文字那一页：不用换。
    engine.write("matrix_text", "Ho");
    engine.events.clear();
    later(&mut engine, 600);
    assert!(!engine.events.contains(&Event::Page));
}

#[test]
fn text_and_pictures_can_be_dragged() {
    let (mut engine, store, written) = matrix(true);
    store.set_int("matrix_brightness", 1);
    store.set_int("matrix_running", TEXT);
    engine.opened();
    let cell = (1. / 35., 1. / 62.);
    engine.drag(DragPhase::Start, (0.5, 0.5));
    engine.drag(DragPhase::Move, (0.5 + cell.0 * 3., 0.5 + cell.1 * 5.));
    engine.drag(DragPhase::End, (0., 0.));
    // 上下只移动偶数行。
    assert_eq!(store.int("matrix_text_x"), Some(3));
    assert_eq!(store.int("matrix_text_y"), Some(4));

    engine.choose("photo.png");
    heads(&written, 3);
    engine.drag(DragPhase::Start, (0.5, 0.5));
    engine.drag(DragPhase::Move, (0.5 + cell.0, 0.5 - cell.1 * 2.));
    // 拖动时只画预览，松开才发给灯板。
    assert!(heads(&written, 3).is_empty());
    engine.drag(DragPhase::End, (0., 0.));
    assert_eq!(heads(&written, 3), PAGES[..]);
    assert_eq!(store.int("matrix_x"), Some(-3));
    assert_eq!(store.int("matrix_y"), Some(2));
}

#[test]
fn animated_pictures_play_frame_by_frame() {
    let (mut engine, store, written) = matrix(true);
    store.set_int("matrix_brightness", 1);
    engine.choose("photo.gif");
    assert_eq!(store.int("matrix_running"), Some(PICTURE));
    assert_eq!(heads(&written, 3), [[0x5e, 0xc4, 1]]);
    later(&mut engine, 110);
    assert_eq!(heads(&written, 3), PAGES[..]);
}

#[test]
fn picture_mode_asks_for_a_file_first() {
    let (mut engine, store, written) = matrix(true);
    engine.opened();
    engine.events.clear();
    engine.set("matrix-mode", 0);
    assert_eq!(engine.events, [Event::Choose]);
    assert_eq!(store.int("matrix_running"), None);
    heads(&written, 3);
    // 没有图片时调整参数不改变画面。
    engine.set("matrix_zoom", 150);
    assert!(heads(&written, 3).is_empty());
}

#[test]
fn preview_keeps_drawing_while_the_matrix_is_off() {
    let (mut engine, store, written) = matrix(true);
    store.set_int("matrix_running", TEXT);
    engine.opened();
    let packets = heads(&written, 2);
    assert!(packets.iter().all(|packet| packet[1] != 0xc0));
    let (width, height, pixels) = engine.render().unwrap();
    assert_eq!((width, height), (420, 248));
    assert!(pixels.contains(&255));
    engine.closed();
    assert_eq!(heads(&written, 4), [[0x5e, 0xc3, 1, 0x80]; 2]);
}

#[test]
fn slash_mode_reuses_the_stored_record() {
    let (mut engine, store, written) = slash();
    store.set_int("matrix_brightness", 3);
    store.set_int("matrix_interval", 2);
    engine.apply(true);
    let packets = heads(&written, 13);
    let commands: Vec<u8> = packets.iter().map(|packet| packet[1]).collect();
    assert_eq!(
        commands,
        [b'A', 0xc2, 0xd1, 0xd8, 0xd7, 0xd2, 0xd2, 0xd3, 0xd3, 0xd4]
    );
    // 第 6 字节换成 Bounce 的代码，其余保留读到的内容。
    assert_eq!(packets[7][..9], [0x5e, 0xd3, 4, 0, 12, 1, 0x10, 0, 1]);
    assert_eq!(packets[8][10..13], [255, 0xff, 2]);
}

#[test]
fn slash_battery_level_is_refreshed_until_another_mode_is_chosen() {
    let (mut engine, store, written) = slash();
    store.set_int("matrix_brightness", 3);
    engine.set("matrix_running", 19);
    let packets = heads(&written, 12);
    // 充电上限 80%，40% 就是一半。
    assert_eq!(
        packets.last().unwrap()[5..12],
        [0, 0, 0, 127, 255, 255, 255]
    );
    later(&mut engine, 180_100);
    assert_eq!(heads(&written, 2).len(), 4);
    engine.set("matrix_running", 0);
    heads(&written, 2);
    later(&mut engine, 400_000);
    assert!(heads(&written, 2).is_empty());
    assert_eq!(engine.due(), None);
}

#[test]
fn slash_window_reads_and_writes_the_animation_records() {
    let (mut engine, store, written) = slash();
    engine.opened();
    heads(&written, 5);
    let value = |engine: &Engine, id: &str| {
        let page = engine.page();
        page.rows.iter().find(|row| row.id == id).unwrap().value
    };
    assert_eq!(value(&engine, "boot"), 1);
    assert_eq!(value(&engine, "sleep-pattern"), 1);
    engine.set("boot", 0);
    let packets = heads(&written, 9);
    assert_eq!(packets[1], [0x5e, 0xd3, 3, 1, 8, 0xa0, 7, 0, 0]);
    assert_eq!(packets[3][5], 0xa4);
    engine.set("slash_dim", 5);
    assert_eq!(heads(&written, 7), [[0x5e, 0xd5, 0, 0, 3, 0, 0xff]]);
    assert_eq!(store.int("slash_dim"), Some(100));
    engine.set("matrix_auto", 1);
    assert_eq!(heads(&written, 6), [[0x5e, 0xd8, 1, 0, 1, 0x80]]);
    // 数值没有变就不重写。
    engine.set("matrix_interval", 0);
    assert!(heads(&written, 6).is_empty());
}

#[test]
fn slash_follows_the_music() {
    let (mut engine, store, written) = slash();
    store.set_int("matrix_brightness", 3);
    store.set_int("matrix_running", 20);
    assert!(!engine.listens());
    engine.apply(false);
    assert!(engine.listens());
    heads(&written, 4);
    engine.hear(&[0.1; 33], 1000);
    engine.hear(&[0.1; 33], 1010);
    assert_eq!(heads(&written, 5), [[0x5e, 0xd3, 0, 0, 7]]);
    engine.set("matrix_brightness", 0);
    assert!(!engine.listens());
}
