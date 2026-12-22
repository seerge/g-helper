//! `app/USB/AsusLampArray.cs` 的 FindDevice、ReadLampCount、ReadLamps、
//! Control、Reset、SetMode、Blend 和 SendMulti。外部提供报文与设备状态。

use super::{
    aura::{Color, weighted_color},
    hid::{Device, MAIN_AURA_PIDS, matching_devices, padded_feature},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReportBase {
    Standard,
    Alternate,
}

impl ReportBase {
    fn id(self, offset: u8) -> u8 {
        (match self {
            Self::Standard => 0,
            Self::Alternate => 0x40,
        }) + offset
    }

    pub fn attributes(self, length: usize) -> Option<Vec<u8>> {
        padded_feature(&[self.id(1)], length)
    }

    pub fn lamp_query(self, id: u16, length: usize) -> Option<(Vec<u8>, Vec<u8>)> {
        let [lo, hi] = id.to_le_bytes();
        Some((
            padded_feature(&[self.id(2), lo, hi], length)?,
            padded_feature(&[self.id(3)], length)?,
        ))
    }
}

pub fn select_device<'a>(devices: &'a [Device<'a>]) -> Option<(ReportBase, &'a Device<'a>)> {
    [ReportBase::Standard, ReportBase::Alternate]
        .into_iter()
        .find_map(|base| {
            matching_devices(devices, base.id(4), Some(MAIN_AURA_PIDS))
                .find(|device| device.feature_ids.contains(&base.id(6)))
                .map(|device| (base, device))
        })
}

pub fn lamp_count(report: &[u8]) -> Option<u16> {
    let count = u16::from_le_bytes(report.get(1..3)?.try_into().ok()?);
    (1..=512).contains(&count).then_some(count)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lamp {
    pub x: i32,
    pub y: i32,
    pub usage: u8,
    pub purpose: i32,
    pub zone: usize,
    pub position: f64,
}

pub fn lamps(reports: &[Option<&[u8]>]) -> Vec<Lamp> {
    let mut bounds = [(i32::MAX, i32::MIN); 2];
    let mut lamps: Vec<_> = reports
        .iter()
        .map(|report| {
            let report = report.unwrap_or_default();
            let field = |offset| {
                report
                    .get(offset..offset + 4)
                    .and_then(|bytes| bytes.try_into().ok())
                    .map_or(0, i32::from_le_bytes)
            };
            let x = field(3);
            let purpose = field(19);
            let group = usize::from(purpose & 1 == 0);
            bounds[group].0 = bounds[group].0.min(x);
            bounds[group].1 = bounds[group].1.max(x);
            Lamp {
                x,
                y: field(7),
                usage: report.get(28).copied().unwrap_or(0),
                purpose,
                zone: group * 4,
                position: 0.0,
            }
        })
        .collect();
    for lamp in &mut lamps {
        let (min, max) = bounds[lamp.zone / 4];
        lamp.position =
            f64::from(lamp.x.wrapping_sub(min)) / f64::from(max.wrapping_sub(min).max(1));
    }
    lamps
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ControlStep {
    AuraEnable,
    Lamp([u8; 2]),
    ApplyPower,
    AuraReset,
}

pub const AURA_ENABLE: [u8; 4] = [0x5d, 0xc0, 3, 1];
pub const AURA_RESET: [u8; 5] = [0x5d, 0xc0, 4, 1, 1];

pub fn control(base: ReportBase) -> [ControlStep; 4] {
    [
        ControlStep::AuraEnable,
        ControlStep::Lamp([base.id(6), 1]),
        ControlStep::Lamp([base.id(6), 0]),
        ControlStep::ApplyPower,
    ]
}

pub fn reset(base: ReportBase, reopened: bool) -> Vec<ControlStep> {
    let mut steps = Vec::new();
    if reopened {
        steps.push(ControlStep::Lamp([base.id(6), 1]));
    }
    steps.push(ControlStep::AuraReset);
    steps
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ModeChange {
    Unavailable,
    ClearControlled,
    Reset,
}

pub fn mode_change(available: bool, mode: i32) -> ModeChange {
    if !available {
        ModeChange::Unavailable
    } else if matches!(mode, 20 | 22 | 24..=28) {
        ModeChange::ClearControlled
    } else {
        ModeChange::Reset
    }
}

pub fn zone_colors(lamps: &[Lamp], zones: &[Color; 8]) -> Vec<Color> {
    lamps
        .iter()
        .map(|lamp| {
            let scaled = lamp.position.clamp(0., 1.) * 3.;
            let first = scaled as usize;
            weighted_color(
                zones[lamp.zone + first],
                zones[lamp.zone + (first + 1).min(3)],
                (scaled - first as f64) as f32,
            )
        })
        .collect()
}

pub fn multi_reports(base: ReportBase, colors: &[Color]) -> Vec<[u8; 51]> {
    let chunks = colors.chunks(8);
    let count = chunks.len();
    chunks
        .enumerate()
        .map(|(chunk, colors)| {
            let mut report = [0; 51];
            report[..3].copy_from_slice(&[
                base.id(4),
                colors.len() as u8,
                u8::from(chunk + 1 == count),
            ]);
            for (index, color) in colors.iter().enumerate() {
                report[3 + index * 2..5 + index * 2]
                    .copy_from_slice(&((chunk * 8 + index) as u16).to_le_bytes());
                let [r, g, b] = *color;
                report[19 + index * 4..23 + index * 4].copy_from_slice(&[r, g, b, 255]);
            }
            report
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lamp_query_and_count_boundaries() {
        assert_eq!(
            ReportBase::Alternate.lamp_query(257, 4),
            Some((vec![0x42, 1, 1, 0], vec![0x43, 0, 0, 0]))
        );
        assert_eq!(lamp_count(&[0x41, 0, 2]), Some(512));
        assert_eq!(lamp_count(&[0x41, 1, 2]), None);
        assert_eq!(lamp_count(&[0x41, 0, 0]), None);
    }

    #[test]
    fn lamp_regions_include_failed_read_and_normalize_independently() {
        let mut key = [0; 29];
        key[3] = 10;
        key[7] = 5;
        key[19] = 1;
        key[28] = 31;
        let mut bar = [0; 29];
        bar[3] = 30;
        let mut mid = bar;
        mid[3] = 15;
        let lamps = lamps(&[Some(&key), Some(&bar), None, Some(&mid)]);
        assert_eq!(
            lamps[0],
            Lamp {
                x: 10,
                y: 5,
                usage: 31,
                purpose: 1,
                zone: 0,
                position: 0.0
            }
        );
        assert_eq!(
            (
                lamps[1].zone,
                lamps[1].position,
                lamps[2].position,
                lamps[3].position
            ),
            (4, 1., 0., 0.5)
        );
        assert_eq!(
            zone_colors(
                &lamps,
                &[
                    [9; 3], [0; 3], [0; 3], [0; 3], [0; 3], [100; 3], [201; 3], [255; 3]
                ]
            ),
            [[9; 3], [255; 3], [0; 3], [150; 3]]
        );
    }

    #[test]
    fn multi_report_packs_separate_ids_rgb_and_completion() {
        let reports = multi_reports(ReportBase::Alternate, &[[7, 8, 9]; 9]);
        assert_eq!(reports.len(), 2);
        assert_eq!(
            reports[0][..19],
            [0x44, 8, 0, 0, 0, 1, 0, 2, 0, 3, 0, 4, 0, 5, 0, 6, 0, 7, 0]
        );
        assert_eq!(reports[1][..5], [0x44, 1, 1, 8, 0]);
        assert_eq!(reports[1][19..23], [7, 8, 9, 255]);
        assert_eq!(reports[1][23..], [0; 28][..]);
        assert!(multi_reports(ReportBase::Standard, &[]).is_empty());
    }

    #[test]
    fn control_and_reset_keep_aura_reports_in_order() {
        assert_eq!(
            control(ReportBase::Alternate),
            [
                ControlStep::AuraEnable,
                ControlStep::Lamp([0x46, 1]),
                ControlStep::Lamp([0x46, 0]),
                ControlStep::ApplyPower
            ]
        );
        assert_eq!(reset(ReportBase::Standard, false), [ControlStep::AuraReset]);
        assert_eq!(
            reset(ReportBase::Standard, true),
            [ControlStep::Lamp([6, 1]), ControlStep::AuraReset]
        );
        assert_eq!(mode_change(true, 23), ModeChange::Reset);
        assert_eq!(mode_change(true, 28), ModeChange::ClearControlled);
    }
}
