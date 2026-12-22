//! `app/AnimeMatrix/SlashDevice.cs` 的接口检测、模式、记录和动态载荷。

use super::{HidInterface, MATRIX_PRODUCT_ID, SIGNATURE, VENDOR_ID, float_byte, off_bit, packet};

pub type Report = [u8; 128];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interface {
    Standard,
    Aura,
}

impl Interface {
    pub const fn product_id(self) -> u16 {
        match self {
            Self::Standard => MATRIX_PRODUCT_ID,
            Self::Aura => 0x19b6,
        }
    }

    pub const fn report_id(self) -> u8 {
        match self {
            Self::Standard => 0x5e,
            Self::Aura => 0x5d,
        }
    }
}

pub fn detect(interfaces: &[HidInterface<'_>]) -> Option<Interface> {
    [Interface::Aura, Interface::Standard]
        .into_iter()
        .find(|&kind| {
            interfaces.iter().any(|d| {
                d.vendor_id == VENDOR_ID
                    && d.product_id == kind.product_id()
                    && d.feature_len.is_some_and(|n| n >= 128)
                    && d.feature_ids.contains(&kind.report_id())
            })
        })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Length {
    Short,
    Long,
}

impl Length {
    pub const fn pixels(self) -> usize {
        match self {
            Self::Short => 7,
            Self::Long => 35,
        }
    }
}

pub fn model_length(model: &str) -> Option<Length> {
    let model = model.to_ascii_uppercase();
    if ["GA405", "GU405", "GU606", "GX651"]
        .iter()
        .any(|p| model.contains(p))
    {
        Some(Length::Long)
    } else if ["GA403", "GU605", "GA605"]
        .iter()
        .any(|p| model.contains(p))
    {
        Some(Length::Short)
    } else {
        None
    }
}

pub const STATIC: i32 = 15;
pub const BATTERY_LEVEL: i32 = 19;
pub const AUDIO: i32 = 20;
pub const DARK: i32 = 21;
pub const AUDIO_SPECTRUM: i32 = 22;

pub fn mode_code(mode: i32) -> u8 {
    const CODES: [u8; 19] = [
        0x10, 0x12, 0x13, 0x1d, 0x1a, 0x19, 0x25, 0x24, 0x26, 0x32, 0x33, 0x34, 0x42, 0x43, 0x44,
        0x06, 0x60, 0x61, 0x62,
    ];
    CODES.get(mode as usize).copied().unwrap_or(0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slash {
    pub interface: Interface,
    pub length: Length,
}

impl Slash {
    fn report(self, command: &[u8]) -> Report {
        packet(self.interface.report_id(), command)
    }

    pub fn wake(self) -> [Report; 3] {
        [
            self.report(SIGNATURE),
            self.report(&[0xc2]),
            self.report(&[0xd1, 1, 0, 1]),
        ]
    }

    pub fn init(self) -> [Report; 2] {
        [self.report(&[0xd7, 0, 0, 1, 0xac]), self.record_query(0xab)]
    }

    pub fn enabled(self, status: bool) -> Report {
        self.report(&[0xd8, 2, 0, 1, off_bit(status)])
    }

    pub fn save(self) -> Report {
        self.report(&[0xd4, 0, 0, 1, 0xab])
    }

    /// 先发送查询报文，再用同一报文作为读取种子。
    pub fn mode_query(self) -> Report {
        self.report(&[0xd2, 3, 0, 0x0c])
    }

    pub fn mode_update(self, mode: i32, reply: Option<Report>) -> Report {
        let code = mode_code(mode);
        if let Some(mut pool) = reply.filter(|p| p[5] == 1) {
            pool[1] = 0xd3;
            pool[2] = 4;
            pool[6] = code;
            pool
        } else {
            self.report(&[
                0xd3, 4, 0, 0x0c, 1, code, 2, 0x42, 3, 0x13, 4, 0x11, 5, 0x12, 6, 0x13,
            ])
        }
    }

    pub fn custom(self, data: &[u8]) -> [Report; 4] {
        [
            self.record_query(0xac),
            self.report(&[0xd3, 3, 1, 8, 0xac, 0xff, 0xff, 1, 5, 0xff, 0xff]),
            self.report(&[0xd4, 0, 0, 1, 0xac]),
            self.continue_custom(data),
        ]
    }

    pub fn continue_custom(self, data: &[u8]) -> Report {
        let pixels = self.length.pixels();
        let mut report = self.report(&[0xd3, 0, 0, pixels as u8]);
        let count = data.len().min(pixels);
        report[5..5 + count].copy_from_slice(&data[..count]);
        report
    }

    pub fn options(self, status: bool, brightness: i32, interval: i32) -> Report {
        self.report(&[
            0xd3,
            3,
            1,
            8,
            0xab,
            0xff,
            1,
            u8::from(status),
            6,
            brightness_byte(brightness),
            0xff,
            interval as u8,
        ])
    }

    pub fn power_saving(self, status: bool, percentage: i32) -> Report {
        let pct = if percentage >= 100 {
            0xff
        } else {
            percentage as u8
        };
        self.report(&[0xd5, 0, 0, 3, off_bit(status), pct])
    }

    pub fn lighting_on_battery(self, status: bool) -> Report {
        self.report(&[0xd8, 1, 0, 1, off_bit(status)])
    }

    pub fn lighting_on_lid_close(self, status: bool) -> Report {
        self.report(&[0xd8, 0, 0, 2, 0xa5, off_bit(status)])
    }

    pub fn record_query(self, region: u8) -> Report {
        self.report(&[0xd2, 2, 1, 8, region])
    }

    pub fn battery_animation(self, status: bool) -> [Report; 2] {
        [
            self.record_query(0xa3),
            self.report(&[0xd3, 3, 1, 8, 0xa3, 2, 0xff, u8::from(status), 2, 0xff, 2]),
        ]
    }

    pub fn battery_pattern(
        self,
        brightness: i32,
        observed_percent: Option<u8>,
        charge_limit: Option<i32>,
    ) -> Option<[Report; 4]> {
        let charge = observed_percent.filter(|&pct| pct != 255).unwrap_or(0);
        let percent = 100.0 * (f64::from(charge) / f64::from(charge_limit.unwrap_or(100)));
        percentage_pattern(self.length, brightness, percent).map(|data| self.custom(&data))
    }

    pub fn empty(self) -> [Report; 4] {
        self.custom(&[])
    }

    pub fn audio_pattern(self, brightness: i32, bass: f64, treble: f64) -> Report {
        let size = self.length.pixels();
        let step = 100.0 / size as f64;
        let mut data = vec![0; size];
        for i in 0..size {
            let start = step * i as f64;
            let end = step * (i + 1) as f64;
            for (level, mask) in [(bass, 32.0), (treble, 80.0)] {
                if level > start {
                    data[size - 1 - i] |= float_byte(
                        ((level - start) / (end - start)).min(1.0) * f64::from(brightness) * mask,
                    );
                }
            }
        }
        self.continue_custom(&data)
    }
}

fn brightness_byte(brightness: i32) -> u8 {
    float_byte(f64::from(brightness) * 85.333)
}

pub fn percentage_pattern(length: Length, brightness: i32, percent: f64) -> Option<Vec<u8>> {
    if percent.is_nan() || percent < 0.0 {
        return None;
    }
    let size = length.pixels();
    let step = 100.0 / size as f64;
    let bracket = (percent / step).floor() as usize;
    let full = brightness_byte(brightness);
    let mut data = vec![full; size];
    if bracket < size {
        let partial = size - 1 - bracket;
        data[..partial].fill(0);
        data[partial] = float_byte(((percent % step) * f64::from(brightness) * 85.333) / step);
    }
    Some(data)
}

pub fn valid_record(reply: Option<Report>) -> Option<Report> {
    reply.filter(|r| r[6..12].iter().any(|&value| value != 0))
}

pub fn record_flag(reply: Option<Report>) -> bool {
    valid_record(reply).is_some_and(|r| r[8] == 1)
}

pub fn record_update(reply: Option<Report>, index: usize, value: u8) -> Option<Report> {
    let mut record = valid_record(reply)?;
    record[1] = 0xd3;
    record[2] = 3;
    *record.get_mut(index)? = value;
    Some(record)
}

pub fn flag_update(reply: Option<Report>, status: bool) -> Option<Report> {
    record_update(reply, 8, u8::from(status))
}

/// 对应 AppConfig.StringToBytes。坏值中断自定义模式。
pub fn parse_custom(text: &str) -> Option<Vec<u8>> {
    text.split('-')
        .map(|part| {
            let part = part.strip_prefix('+').unwrap_or(part);
            let part = part
                .strip_prefix("0x")
                .or_else(|| part.strip_prefix("0X"))
                .unwrap_or(part);
            u8::from_str_radix(part, 16).ok()
        })
        .collect()
}
