use super::engine::{Engine, Host, State};
use super::names::GROUPS;
use super::page::{BUTTONS, binding_code, binding_items};
use crate::peripherals::store::Store;
use asus_model::ModelIdentity;
use asus_planner::ally::{BIND_A, FpsLimitRequest, TdpLimits};

#[derive(Default)]
struct Fake {
    missing: usize,
    log: Vec<String>,
    reports: Vec<Vec<u8>>,
    fps: f32,
    power: i32,
    usage: Option<i32>,
}

impl Host for Fake {
    fn found(&mut self) -> bool {
        self.missing = self.missing.saturating_sub(1);
        self.missing == 0
    }
    fn report(&mut self, report: &[u8]) {
        self.log.push(format!("{:02x}", report[2]));
        self.reports.push(report.to_vec());
    }
    fn init_input(&mut self) {
        self.log.push("init".into());
    }
    fn backlight(&mut self) {
        self.log.push("light".into());
    }
    fn sleep(&mut self, ms: u16) {
        self.log.push(format!("wait {ms}"));
    }
    fn start_fps(&mut self) {
        self.log.push("start".into());
    }
    fn stop_fps(&mut self) {
        self.log.push("stop".into());
    }
    fn fps(&mut self) -> f32 {
        self.fps
    }
    fn power(&mut self) -> i32 {
        self.power
    }
    fn usage(&mut self) -> Option<i32> {
        self.usage
    }
    fn fps_limit(&mut self) -> Option<i32> {
        Some(60)
    }
    fn set_fps_limit(&mut self, request: FpsLimitRequest) {
        self.log.push(format!("fps {}", request.ac_fps));
    }
    fn limits(&mut self) -> TdpLimits {
        TdpLimits {
            configured_watts: None,
            current_base_mode: 0,
        }
    }
    fn write_tdp(&mut self, watts: i32) {
        self.log.push(format!("tdp {watts}"));
    }
    fn restore_mode(&mut self) {
        self.log.push("mode".into());
    }
}

fn engine(model: &str) -> Engine<Fake> {
    let model = ModelIdentity::new(model, "");
    Engine::new(Fake::default(), Store::load(None, |_| None), model)
}

fn take(engine: &mut Engine<Fake>) -> String {
    engine.host.reports.clear();
    std::mem::take(&mut engine.host.log).join(" ")
}

const BINDINGS: &str = "02 02 02 02 02 02 02 02 02 0f";

#[test]
fn binding_items_keep_the_order_of_the_source() {
    let code = |group: usize, item: usize| GROUPS[group].1[item].0;
    let sizes: Vec<usize> = GROUPS.iter().map(|(_, items)| items.len()).collect();
    assert_eq!(sizes, [2, 19, 5, 21, 17, 10, 12, 45, 17]);
    assert_eq!([code(0, 0), code(0, 1)], ["", "00-00"]);
    assert_eq!(
        [16, 17, 18].map(|at| code(1, at)),
        ["01-13", "02-8F", "02-8E"]
    );
    assert_eq!([code(2, 0), code(2, 4)], ["03-01", "03-05"]);
    assert_eq!(
        [code(3, 0), code(3, 2)],
        ["04-04-8C-88-8A-0C", "04-04-8C-88-8A-0B"]
    );
    assert_eq!([code(6, 8), code(8, 16)], ["02-01", "02-7D"]);
    // 0 默认、1 停用、2 组名 Controller、3 A。
    assert_eq!(binding_code(0), Some(""));
    assert_eq!(
        (binding_code(2), binding_code(3)),
        (Some(BIND_A), Some(BIND_A))
    );
    assert_eq!(
        binding_items().filter(|(code, _)| code.is_none()).count(),
        8
    );
}

#[test]
fn starting_applies_the_controller_like_the_source() {
    let mut ally = engine("ROG Ally RC71L");
    ally.store.set_int("controller_disabled", 1);
    ally.init();
    assert_eq!(
        take(&mut ally),
        format!("stop init 0b light 01 {BINDINGS} 04 05 06 wait 500 0b start")
    );
    let expected = State {
        mode: 0,
        fps_limit: 60,
        auto_tdp: false,
    };
    assert_eq!(ally.state(), expected);
    assert_eq!(ally.store.int("controller_mode"), Some(0));
}

#[test]
fn xbox_ally_gets_its_own_vibration_reports() {
    let mut ally = engine("ROG Xbox Ally X RC73XA");
    ally.toggle_mode();
    assert_eq!(
        take(&mut ally),
        format!("stop 01 {BINDINGS} 04 05 06 1c 1f start")
    );
}

#[test]
fn a_missing_controller_is_retried_ten_times() {
    let mut ally = engine("ROG Ally RC71L");
    ally.host.missing = 3;
    ally.toggle_mode();
    assert!(take(&mut ally).starts_with("stop wait 500 wait 500 01"));
    ally.host.missing = 100;
    ally.toggle_mode();
    assert_eq!(
        take(&mut ally),
        format!("stop{} start", " wait 500".repeat(10))
    );
}

#[test]
fn mode_button_cycles_and_skip_writes_nothing() {
    let mut ally = engine("ROG Ally RC71L");
    let mut modes = Vec::new();
    for _ in 0..4 {
        ally.toggle_mode();
        modes.push(ally.state().mode);
    }
    assert_eq!(modes, [1, 3, -1, 0]);
    take(&mut ally);
    ally.toggle_mode_hotkey();
    ally.toggle_mode();
    take(&mut ally);
    ally.toggle_mode();
    assert_eq!(ally.state().mode, -1);
    assert_eq!(take(&mut ally), "stop start");
    assert!(!ally.ticking());
}

#[test]
fn auto_mode_switches_after_three_equal_readings() {
    let mut ally = engine("ROG Ally RC71L");
    ally.init();
    take(&mut ally);
    (ally.host.fps, ally.host.usage) = (60., Some(80));
    ally.tick();
    ally.tick();
    assert_eq!(take(&mut ally), "");
    ally.tick();
    assert_eq!(ally.host.reports[0][4], 1);
    assert_eq!(ally.state().mode, 0);
}

#[test]
fn auto_tdp_raises_power_when_frames_drop() {
    let mut ally = engine("ROG Ally RC71L");
    ally.init();
    ally.toggle_auto_tdp();
    take(&mut ally);
    (ally.host.fps, ally.host.power) = (60., 9);
    for _ in 0..8 {
        ally.tick();
    }
    assert_eq!(take(&mut ally), "tdp 14");
    ally.host.fps = 40.;
    ally.tick();
    assert_eq!(take(&mut ally), "tdp 15");
    ally.toggle_auto_tdp();
    assert_eq!(take(&mut ally), "mode");
    ally.toggle_fps_limit();
    assert_eq!(take(&mut ally), "fps 75");
}

#[test]
fn bindings_and_deadzones_are_stored_and_written() {
    let mut ally = engine("ROG Ally RC71L");
    let a = BUTTONS.iter().position(|(name, ..)| *name == "a");
    ally.set("bind", 4);
    assert_eq!(take(&mut ally), "");
    ally.set("key", a.unwrap() as i32);
    ally.set("bind", 4);
    assert_eq!(ally.store.text("bind_a").as_deref(), Some("01-02"));
    assert!(take(&mut ally).starts_with("01 02"));
    ally.set("turbo", 2);
    assert_eq!(ally.store.int("turbo_a"), Some(100));
    let page = ally.page();
    assert!(page.keys[a.unwrap()].bound);
    assert_eq!((page.below[1].value, page.below[2].value), (4, 2));
    ally.set("bind", 0);
    ally.set("turbo", 0);
    assert_eq!(ally.store.text("bind_a"), None);
    assert_eq!(ally.store.int("turbo_a"), None);
    take(&mut ally);
    ally.set("ls_min", 12);
    assert_eq!(ally.host.reports[0][4..8], [12, 100, 0, 100]);
    assert_eq!(take(&mut ally), "04 05 06");
    ally.set("reset", 0);
    assert_eq!(ally.store.int("ls_min"), None);
    assert_eq!(ally.host.reports[0][4..8], [0, 100, 0, 100]);
}
