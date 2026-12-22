//! `app/Display/ScreenBrightness.cs` 的 Get、Set 和 Adjust，及
//! `VisualControl.cs` 的 OLED 亮度存取、初始化与调光定时参数。

use asus_model::ModelIdentity;

use super::PowerLine;

pub const BRIGHTNESS_SCOPE: &str = r"\\.\root\wmi";
pub const BRIGHTNESS_READ_CLASS: &str = "WmiMonitorBrightness";
pub const BRIGHTNESS_PROPERTY: &str = "CurrentBrightness";
pub const BRIGHTNESS_WRITE_CLASS: &str = "WmiMonitorBrightnessMethods";
pub const BRIGHTNESS_WRITE_METHOD: &str = "WmiSetBrightness";
pub const DIMMING_DELAY_MS: u32 = 200;

pub fn get_brightness(instances: &[u8]) -> i32 {
    instances.first().copied().map_or(0, i32::from)
}

/// WmiSetBrightness receives the same arguments for every observed instance.
pub fn set_brightness(brightness: i32) -> [i32; 2] {
    [1, brightness]
}

pub fn adjust_brightness(instances: &[u8], delta: i32) -> [i32; 2] {
    set_brightness(adjust(get_brightness(instances), delta))
}

fn adjust(brightness: i32, delta: i32) -> i32 {
    brightness.wrapping_add(delta).clamp(0, 100)
}

pub fn is_oled(model: &ModelIdentity, registry_oled: bool) -> bool {
    registry_oled
        || [
            "OLED", "GA403", "GU605", "GA605", "GA405", "GU405", "GU606", "GX651", "M7600", "UX64",
            "UX34", "UX53", "K360", "X150", "M340", "M350", "K650", "UM53", "K660", "UX84", "M650",
            "M550", "M540", "K340", "K350", "M140", "S540", "S550", "M7400", "N650", "HN7306",
            "H760", "H740", "UX5406", "M5606", "X513", "N7400", "UX760", "Q530VJ", "TP3407",
            "HT7407", "3607",
        ]
        .iter()
        .any(|name| model.contains_model(name))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OledBrightness {
    pub oled: bool,
    pub save_dimming: bool,
    pub power: PowerLine,
    pub brightness: Option<i32>,
    pub brightness_battery: Option<i32>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DimmingChange {
    pub key: &'static str,
    pub brightness: i32,
    pub restart_timer_ms: u32,
}

impl OledBrightness {
    fn on_battery(self) -> bool {
        self.save_dimming && self.power != PowerLine::Online
    }

    pub fn get(self) -> i32 {
        let saved = if self.on_battery() {
            self.brightness_battery
        } else {
            self.brightness
        };
        saved.unwrap_or(100)
    }

    pub fn set(self, brightness: Option<i32>, delta: i32) -> Option<DimmingChange> {
        if !self.oled {
            return None;
        }
        let brightness = brightness
            .filter(|&value| value >= 0)
            .unwrap_or_else(|| self.get());
        Some(DimmingChange {
            key: if self.on_battery() {
                "brightness_battery"
            } else {
                "brightness"
            },
            brightness: adjust(brightness, delta),
            restart_timer_ms: DIMMING_DELAY_MS,
        })
    }

    pub fn init(self) -> Option<DimmingChange> {
        let brightness = self.get();
        if self.save_dimming && brightness >= 0 {
            self.set(Some(brightness), 0)
        } else {
            None
        }
    }
}

pub fn dimming_level(brightness: i32) -> i32 {
    (40.0 + f64::from(brightness) * 0.6) as i32
}
