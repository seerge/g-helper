//! AsusMouse.cs 的 GetUpdateDPIPacket、ReadDPI、SetDPIProfile 系列，及 TUFM3.cs 的 Gen II 索引。

use super::{Mouse, MouseModel, le_word};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DpiSetting {
    pub dpi: u32,
    pub argb: u32,
}

impl Default for DpiSetting {
    fn default() -> Self {
        Self {
            dpi: 800,
            argb: 0xffff_0000,
        }
    }
}

impl DpiSetting {
    pub fn export(self) -> [u8; 8] {
        let mut blob = [0; 8];
        blob[..4].copy_from_slice(&self.dpi.to_le_bytes());
        blob[4..].copy_from_slice(&self.argb.to_le_bytes());
        blob
    }

    pub fn import(blob: &[u8]) -> Option<Self> {
        let [a, b, c, d, e, f, g, h] = *<&[u8; 8]>::try_from(blob).ok()?;
        Some(Self {
            dpi: u32::from_le_bytes([a, b, c, d]),
            argb: u32::from_le_bytes([e, f, g, h]),
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DpiChange {
    pub active: i32,
    pub packets: Vec<Vec<u8>>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DpiCountChange {
    pub active: i32,
    pub count: u8,
    pub slots: Vec<Option<DpiSetting>>,
    pub packets: Vec<Vec<u8>>,
}

pub(super) fn rgb(argb: u32) -> [u8; 3] {
    let [_, r, g, b] = argb.to_be_bytes();
    [r, g, b]
}

pub(super) fn argb([r, g, b]: [u8; 3]) -> u32 {
    u32::from_be_bytes([255, r, g, b])
}

impl Mouse {
    fn dpi_packet(self, setting: DpiSetting, profile: u8) -> Option<Vec<u8>> {
        let m = self.model;
        if !(m.min_dpi() as u32..=m.max_dpi() as u32).contains(&setting.dpi) {
            return None;
        }
        let step = i64::from(m.dpi_increment());
        let [lo, hi] = (((i64::from(setting.dpi) - step) / step) as u16).to_le_bytes();
        let mut bytes = vec![self.report_id, 0x51, 0x31, profile - 1, 0, lo, hi];
        if m.has_dpi_colors() {
            bytes.extend(rgb(setting.argb));
        }
        Some(bytes)
    }

    pub fn plan_dpi_value(self, setting: Option<DpiSetting>, profile: u8) -> Option<Vec<Vec<u8>>> {
        if profile == 0 || usize::from(profile) > self.model.dpi_profile_count() {
            return None;
        }
        Some(self.with_save(self.dpi_packet(setting?, profile)?))
    }

    pub fn plan_active_dpi(self, active: i32, count: u8) -> Option<DpiChange> {
        if !self.model.can_change_dpi_profile() {
            return Some(DpiChange {
                active,
                packets: vec![],
            });
        }
        if !(1..=i32::from(count)).contains(&active) {
            return None;
        }
        let wire = active as u8 - u8::from(self.model == MouseModel::TufM3GenII);
        Some(DpiChange {
            active,
            packets: self.with_save(vec![self.report_id, 0x51, 0x31, 9, 0, wire]),
        })
    }

    pub fn legacy_dpi_profile_packet(self, profile: u8) -> [u8; 6] {
        [
            self.report_id,
            0x51,
            0x31,
            10,
            0,
            if self.model == MouseModel::TufM3GenII {
                4
            } else {
                profile
            },
        ]
    }

    /// 上游 SetDPIProfileCount 只校验 2..=4，按槽重发已填值，最后保存。
    pub fn plan_dpi_count(self, count: u8, slots: &[Option<DpiSetting>]) -> Option<Vec<Vec<u8>>> {
        if !(2..=4).contains(&count) {
            return None;
        }
        let slots = slots.get(..usize::from(count))?;
        let mut packets = vec![vec![self.report_id, 0x51, 0x31, 10, 0, count]];
        for (i, slot) in slots.iter().enumerate() {
            if let Some(setting) = slot {
                // Array.Resize turns a null payload into an all-zero report.
                packets.push(self.dpi_packet(*setting, (i + 1) as u8).unwrap_or_default());
            }
        }
        packets.push(self.save_packet());
        Some(packets)
    }

    pub fn add_dpi_slot(
        self,
        count: u8,
        active: i32,
        slots: &[Option<DpiSetting>],
    ) -> Option<DpiCountChange> {
        if count >= 4 {
            return None;
        }
        let mut slots = slots.to_vec();
        let slot = slots.get_mut(usize::from(count))?;
        let setting = slot.get_or_insert_with(DpiSetting::default);
        match count {
            2 => {
                *setting = DpiSetting {
                    dpi: 1600,
                    argb: 0xff00_00ff,
                }
            }
            3 => {
                *setting = DpiSetting {
                    dpi: 3200,
                    argb: 0xff00_8000,
                }
            }
            _ => {}
        }
        let count = count + 1;
        let packets = self.plan_dpi_count(count, &slots)?;
        Some(DpiCountChange {
            active,
            count,
            slots,
            packets,
        })
    }

    pub fn delete_dpi_slot(
        self,
        index: usize,
        count: u8,
        active: i32,
        slots: &[Option<DpiSetting>],
    ) -> Option<DpiCountChange> {
        let last = usize::from(count.checked_sub(1)?);
        if count <= 2 || index > last || last >= slots.len() {
            return None;
        }
        let mut slots = slots.to_vec();
        for i in index..last {
            if let Some(next) = slots[i + 1] {
                slots[i] = Some(next);
            }
        }
        slots[last] = None;
        let count = count - 1;
        let packets = self.plan_dpi_count(count, &slots)?;
        Some(DpiCountChange {
            active: active.min(i32::from(count)),
            count,
            slots,
            packets,
        })
    }

    pub fn parse_dpi_values(self, packet: &[u8]) -> Option<Vec<u32>> {
        let xy = self.model.has_xy_dpi();
        if packet.get(1..4)? != [0x12, 4, if xy { 2 } else { 0 }] {
            return None;
        }
        let stride = if xy { 4 } else { 2 };
        let step = self.model.dpi_increment() as u32;
        (0..self.model.dpi_profile_count())
            .map(|i| Some((u32::from(le_word(packet, 5 + i * stride)?) + 1) * step))
            .collect()
    }

    pub fn parse_dpi_colors(self, packet: &[u8]) -> Option<Vec<u32>> {
        if packet.get(1..4)? != [0x12, 4, 3] {
            return None;
        }
        (0..self.model.dpi_profile_count())
            .map(|i| Some(argb(packet.get(5 + i * 3..8 + i * 3)?.try_into().ok()?)))
            .collect()
    }

    /// ReadDPI 按数值、颜色的顺序更新，全部请求返回后才补齐默认槽。
    pub fn apply_dpi_responses(
        self,
        slots: &mut [Option<DpiSetting>],
        values: Option<&[u8]>,
        colors: Option<&[u8]>,
    ) -> bool {
        let Some(slots) = slots.get_mut(..self.model.dpi_profile_count()) else {
            return false;
        };
        let Some(values) = values else {
            return false;
        };
        if let Some(values) = self.parse_dpi_values(values) {
            for (slot, dpi) in slots.iter_mut().zip(values) {
                slot.get_or_insert_with(DpiSetting::default).dpi = dpi;
            }
        }
        if self.model.has_dpi_colors() {
            let Some(colors) = colors else {
                return false;
            };
            if let Some(colors) = self.parse_dpi_colors(colors) {
                for (slot, argb) in slots.iter_mut().zip(colors) {
                    slot.get_or_insert_with(DpiSetting::default).argb = argb;
                }
            }
        }
        for slot in slots {
            slot.get_or_insert_with(DpiSetting::default);
        }
        true
    }
}
