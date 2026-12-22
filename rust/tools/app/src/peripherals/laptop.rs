//! 笔记本键盘的逐键颜色编辑器（`AuraKeys.cs`），显示在外设设置窗口里。

use super::keyboard::{Cell, PALETTE, grid, paint_rows};
use super::{Key, Page, Row};
use asus_planner::input::aura::Color;
use asus_planner::keyboard_layout::{KeyDef, laptop_names};

/// 没有对应灯的键。
const NO_LAMP: i32 = 0x808080;

/// 一次操作的结果。
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    None,
    /// 只换了要涂的颜色。
    Shown,
    /// 涂了颜色，要保存并套用。
    Painted,
    /// 换了键位图；空字符串为自动。
    Layout(String),
}

pub struct LaptopKeys {
    cells: Vec<Cell>,
    /// 各键对应 `colors` 的第几个；超出范围的没有灯。
    targets: Vec<usize>,
    pub colors: Vec<Color>,
    paint: Color,
    /// `aura_layout`；没有设过时不显示键位图的选择。
    layout: Option<String>,
}

fn value([r, g, b]: Color) -> i32 {
    i32::from_be_bytes([0, r, g, b])
}

fn split(value: i32) -> Color {
    let [_, r, g, b] = value.to_be_bytes();
    [r, g, b]
}

impl LaptopKeys {
    pub fn new(
        (rows, targets): (Vec<Vec<KeyDef>>, Vec<usize>),
        colors: Vec<Color>,
        paint: Color,
        multi_layout: i32,
        layout: Option<String>,
    ) -> Self {
        Self {
            cells: grid(&rows, multi_layout).0,
            targets,
            colors,
            paint,
            layout,
        }
    }

    pub fn page(&self) -> Page {
        let mut rows = paint_rows(value(self.paint), true).to_vec();
        if let Some(layout) = &self.layout {
            let mut names = vec![String::from("(auto)")];
            names.extend(laptop_names().into_iter().map(str::to_owned));
            let index = names.iter().position(|name| name == layout);
            rows.push(Row::combo("layout", "", index, names));
        }
        let keys = self.cells.iter().map(|cell| {
            let target = self.targets.get(cell.led);
            let color = target.and_then(|target| self.colors.get(*target));
            Key {
                legend: cell.legend.clone(),
                x: cell.x,
                y: cell.y,
                width: cell.width,
                height: cell.height,
                rgb: color.map_or(NO_LAMP, |color| value(*color)),
                bound: false,
                tip: String::new(),
            }
        });
        Page {
            title: String::from("{Laptop Keyboard}"),
            keys: keys.collect(),
            rows,
            ..Page::default()
        }
    }

    pub fn set(&mut self, id: &str, first: i32) -> Change {
        let index = usize::try_from(first).unwrap_or(usize::MAX);
        match id {
            "paint" => self.paint = split(first),
            "palette" => match PALETTE.get(index) {
                Some(color) => self.paint = split(*color),
                None => return Change::None,
            },
            "fill" => {
                self.colors.fill(self.paint);
                return Change::Painted;
            }
            "key" => return self.click(index),
            "layout" => {
                let names = laptop_names();
                let name = index.checked_sub(1).and_then(|index| names.get(index));
                return Change::Layout(name.copied().unwrap_or_default().to_owned());
            }
            _ => return Change::None,
        }
        Change::Shown
    }

    /// `Key_Click`：合成一个的几个灯一起涂。
    fn click(&mut self, index: usize) -> Change {
        let Some(cell) = self.cells.get(index) else {
            return Change::None;
        };
        let mut change = Change::None;
        for target in self.targets.iter().skip(cell.led).take(cell.span) {
            if let Some(color) = self.colors.get_mut(*target)
                && *color != self.paint
            {
                *color = self.paint;
                change = Change::Painted;
            }
        }
        change
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(layout: Option<&str>) -> LaptopKeys {
        let row = ["Esc", "Enter", "Enter", "Fn"].map(KeyDef::new).to_vec();
        LaptopKeys::new(
            (vec![row], vec![0, 2, 1, usize::MAX]),
            vec![[0; 3]; 3],
            [1, 2, 3],
            -1,
            layout.map(str::to_owned),
        )
    }

    #[test]
    fn a_wide_key_paints_all_its_lamps_once() {
        let mut keys = keys(None);
        assert_eq!(keys.page().keys.len(), 3);
        assert_eq!(keys.set("key", 1), Change::Painted);
        assert_eq!(keys.colors, [[0; 3], [1, 2, 3], [1, 2, 3]]);
        assert_eq!(keys.set("key", 1), Change::None);
        assert_eq!(keys.page().keys[1].rgb, 0x01_0203);
    }

    #[test]
    fn a_key_without_a_lamp_stays_gray() {
        let mut keys = keys(None);
        assert_eq!(keys.set("key", 2), Change::None);
        assert_eq!(keys.set("key", 9), Change::None);
        assert_eq!(keys.set("palette", 2), Change::Shown);
        assert_eq!(keys.set("fill", 0), Change::Painted);
        assert_eq!(keys.colors, [[255, 0, 0]; 3]);
        assert_eq!(keys.page().keys[2].rgb, NO_LAMP);
    }

    #[test]
    fn the_layout_is_offered_only_when_one_was_set() {
        assert_eq!(keys(None).page().rows.len(), 3);
        let mut keys = keys(Some("Strix16"));
        let row = keys.page().rows[3].clone();
        assert_eq!(row.options[row.value as usize], "Strix16");
        assert_eq!(
            keys.set("layout", row.value),
            Change::Layout("Strix16".into())
        );
        assert_eq!(keys.set("layout", 0), Change::Layout(String::new()));
    }
}
