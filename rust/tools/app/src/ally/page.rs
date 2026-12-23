//! 手柄设置窗口（`Handheld.cs`）的内容。

use super::names::GROUPS;
use crate::peripherals::store::Store;
use crate::peripherals::{Key, Page, Row};

/// 名字、按钮上的文字、完整名称，以及所在的列和行。
type Button = (&'static str, &'static str, &'static str, u8, u8);

/// 与源码一样排在机身图的左、上、右三边。左摇杆的名字 `ll` 与源码相同，手柄实际
/// 读的是 `ls`，所以在源码里改它也没有作用。
pub const BUTTONS: [Button; 18] = [
    ("lb", "LBumper", "Left Bumper", 0, 0),
    ("lt", "LTrigger", "Left Trigger", 0, 1),
    ("du", "DpadUp", "DPad Up", 0, 2),
    ("dd", "DpadDown", "DPad Down", 0, 3),
    ("dl", "DpadLeft", "DPad Left", 0, 4),
    ("dr", "DpadRight", "DPad Right", 0, 5),
    ("ll", "LStick", "Left Stick", 0, 6),
    ("vb", "View", "View", 1, 0),
    ("m2", "M2", "M2", 2, 0),
    ("m1", "M1", "M1", 3, 0),
    ("mb", "Menu", "Menu", 4, 0),
    ("rb", "RBumper", "Right Bumper", 5, 0),
    ("rt", "RTrigger", "Right Trigger", 5, 1),
    ("x", "X", "X", 5, 2),
    ("y", "Y", "Y", 5, 3),
    ("a", "A", "A", 5, 4),
    ("b", "B", "B", 5, 5),
    ("rs", "RStick", "Right Stick", 5, 6),
];

/// 四组死区，以及各自的下限和上限的键。
const DEADZONES: [(&str, [&str; 2]); 4] = [
    ("Left Stick Deadzones", ["ls_min", "ls_max"]),
    ("Right Stick Deadzones", ["rs_min", "rs_max"]),
    ("Left Trigger Deadzones", ["lt_min", "lt_max"]),
    ("Right Trigger Deadzones", ["rt_min", "rt_max"]),
];
/// 连发间隔（毫秒），0 为关。
pub const TURBO: [i32; 9] = [0, 50, 100, 150, 200, 250, 300, 400, 500];

/// 滑块的键。
pub fn sliders() -> impl Iterator<Item = &'static str> {
    let ends = DEADZONES.iter().flat_map(|(_, keys)| *keys);
    ends.chain(["vibra"])
}

/// 列表中的一项：组名为 None。
pub fn binding_items() -> impl Iterator<Item = (Option<&'static str>, &'static str)> {
    GROUPS.iter().flat_map(|(group, items)| {
        let title = (!group.is_empty()).then_some((None, *group));
        let items = items.iter().map(|(code, name)| (Some(*code), *name));
        title.into_iter().chain(items)
    })
}

/// 选中的动作代码；选到组名时用它下面的第一项。
pub fn binding_code(index: usize) -> Option<&'static str> {
    binding_items().skip(index).find_map(|(code, _)| code)
}

pub fn page(store: &Store, xbox: bool, selected: Option<usize>) -> Page {
    let get = |key: &str, default| store.int(key).unwrap_or(default);
    let text = |slot: &str, button: &str| store.text(&format!("{slot}_{button}"));
    let bound = |button: &str| {
        ["bind", "bind2"]
            .iter()
            .any(|slot| text(slot, button).is_some_and(|code| !code.is_empty()))
    };
    let keys = BUTTONS.iter().map(|(button, legend, _, column, row)| Key {
        legend: (*legend).to_owned(),
        x: f32::from(*column) * 1.845,
        y: f32::from(*row) * 0.75,
        width: 1.75,
        height: 0.65,
        rgb: 0x4c_4c50,
        bound: bound(button),
        tip: String::new(),
    });
    let mut below = Vec::new();
    if let Some((button, _, name, ..)) = selected.and_then(|index| BUTTONS.get(index)) {
        below.push(Row::section(&format!("{{Binding}}: {name}")));
        for (slot, turbo, label) in [
            ("bind", "turbo", "{Primary}"),
            ("bind2", "turbo2", "{Secondary}"),
        ] {
            let code = text(slot, button).unwrap_or_default();
            let index = binding_items().position(|(item, _)| item == Some(code.as_str()));
            let names = binding_items().map(|(code, name)| match code {
                Some(_) => format!("   {name}"),
                None => format!("— {name} —"),
            });
            below.push(Row::combo(
                slot,
                label,
                Some(index.unwrap_or(0)),
                names.collect(),
            ));
            let every = get(&format!("{turbo}_{button}"), 0);
            let index = TURBO.iter().position(|ms| *ms == every).unwrap_or(0);
            let names = TURBO.iter().map(|ms| match ms {
                0 => String::from("{Off}"),
                ms => ms.to_string(),
            });
            below.push(Row::combo(
                turbo,
                "{Repeat (ms)}",
                Some(index),
                names.collect(),
            ));
        }
    }
    let mut side = Vec::new();
    for (title, [low, high]) in DEADZONES {
        side.push(Row::section(&format!("{{{title}}}")));
        side.push(Row::slider(low, "{Minimum}", get(low, 0), (0, 50, 1), "%"));
        side.push(Row::slider(
            high,
            "{Maximum}",
            get(high, 100),
            (50, 100, 1),
            "%",
        ));
    }
    side.push(Row::section("{Vibration Strength}"));
    side.push(Row::slider(
        "vibra",
        "{Vibration}",
        get("vibra", 100),
        (0, 100, 1),
        "%",
    ));
    side.push(Row::check(
        "controller_disabled",
        "{Disable Controller}",
        store.is("controller_disabled"),
    ));
    if xbox {
        side.push(Row::check(
            "vibra_enhanced",
            "{Enhanced Vibration}",
            store.is("vibra_enhanced"),
        ));
    }
    side.push(Row::action("reset", &["{Reset}"]));
    Page {
        title: String::from("{Controller}"),
        side,
        keys: keys.collect(),
        selected_key: selected,
        below,
        ..Page::default()
    }
}
