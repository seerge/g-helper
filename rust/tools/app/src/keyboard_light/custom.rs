//! `AuraMode.CUSTOM`：逐键颜色（`Aura.cs` 的 KeyLayout、KeyColors、ApplyKeyColors 和
//! `CustomRGB.ApplyKeys`）。

use super::{BacklightType, Color, Control, direct_legacy};
use crate::peripherals::laptop::LaptopKeys;
use asus_planner::input::aura::{DirectColors, format_colors, key_targets, parse_colors};
use asus_planner::keyboard_layout::{self, KeyDef, from_lamps, laptop, map_lamps, zones};

const LAYOUT: &str = "aura_layout";
const COLORS: &str = "aura_keys";

impl Control {
    /// `KeyLayoutName`；空字符串是在本程序里改回了自动。
    pub fn key_layout_name(&self) -> Option<String> {
        self.text(LAYOUT).filter(|name| !name.is_empty())
    }

    pub fn set_key_layout(&self, name: &str) {
        self.set_text(LAYOUT, name);
    }

    fn four_zone(&self) -> bool {
        let found = self.aura.detection();
        found.is_some_and(|found| found.kind == BacklightType::MultiZone)
    }

    /// `KeyColors`；还没找过逐灯键盘时先找。
    fn key_colors(&self) -> Vec<Color> {
        let lamps = {
            let mut live = self.aura.live();
            live.lamps.probe(&self.model);
            live.lamps.device.is_some().then(|| live.lamps.lamps.len())
        };
        let layout = self.key_layout_name().is_some();
        let count = key_targets(lamps, layout, self.four_zone());
        let text = self.text(COLORS).unwrap_or_default();
        parse_colors(&text, count, self.look().color(0))
    }

    pub fn store_key_colors(&self, colors: &[Color]) {
        self.set_text(COLORS, &format_colors(colors));
    }

    /// 套用刚存下的颜色。
    pub fn light_keys(&self) -> Result<(), String> {
        self.gate()?;
        self.send_keys(&self.key_colors(), false)
    }

    /// `ApplyKeys`。
    pub(super) fn custom_look(&self) -> Result<(), String> {
        let colors = self.key_colors();
        self.send_keys(&colors, true)?;
        self.send_keys(&colors, false)
    }

    /// `ApplyKeyColors`。
    fn send_keys(&self, colors: &[Color], first: bool) -> Result<(), String> {
        let (on, lamps, start) = {
            let live = self.aura.live();
            (live.on, live.lamps.device.is_some(), first || live.init)
        };
        if lamps && self.key_layout_name().is_none() {
            return if on {
                self.send_lamps(|_| colors.to_vec())
            } else {
                Ok(())
            };
        }
        // 四区键盘只有 8 个颜色；选了键位图的逐灯键盘，源码也只用前 8 个。
        if (lamps || self.four_zone())
            && let Some(zones) = colors.first_chunk()
        {
            return self.zones(zones, first);
        }
        let Ok(keys) = colors.try_into() else {
            return Ok(());
        };
        self.stream(colors[3]);
        if !on {
            return Ok(());
        }
        let steps = direct_legacy(self.layout(), DirectColors::Keys(keys), start);
        self.play(steps.unwrap_or_default())
    }

    /// `KeyLayout`：各行的键，以及每个键对应第几个颜色。
    fn key_layout(&self) -> (Vec<Vec<KeyDef>>, Vec<usize>) {
        let found = self.aura.detection();
        let name = self.key_layout_name();
        let iso = found.is_some_and(|found| found.iso);
        let mut layout = laptop(name.as_deref(), iso, &self.model.model);
        if !found.is_some_and(|found| found.lightbar) {
            layout
                .rows
                .retain(|row| row.iter().any(|key| key.name != "Lightbar"));
        }
        let live = self.aura.live();
        if live.lamps.device.is_some() && name.is_none() {
            let logo = found.is_some_and(|found| found.logo);
            let lamps = live.lamps.lamps.iter().map(|lamp| keyboard_layout::Lamp {
                x: lamp.x,
                y: lamp.y,
                usage: lamp.usage.into(),
                purpose: if logo {
                    lamp.purpose
                } else {
                    lamp.purpose & !4
                },
            });
            let lamps: Vec<_> = lamps.collect();
            return map_lamps(&layout, &lamps).unwrap_or_else(|| from_lamps(&lamps));
        }
        let targets = if self.four_zone() {
            zones(&layout.rows)
        } else {
            layout.led_ids.into_iter().map(usize::from).collect()
        };
        (layout.rows, targets)
    }

    /// 编辑器的内容。
    pub fn laptop_keys(&self, multi_layout: i32) -> LaptopKeys {
        let colors = self.key_colors();
        LaptopKeys::new(
            self.key_layout(),
            colors,
            self.look().color(0),
            multi_layout,
            self.key_layout_name(),
        )
    }
}
