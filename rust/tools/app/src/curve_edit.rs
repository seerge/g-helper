//! 风扇曲线的拖动规则和写入前检查。编辑结果始终满足 `check`。
#![cfg_attr(not(windows), allow(dead_code))]

use crate::t;
use asus_planner::fan::{
    adjust_all_from_point, adjust_curve_point, default_curve, select_profile_curve,
};

/// 最高温度点的最低百分比。源码没有这条限制，是本应用为避免高温低转速加的。
pub const MIN_TOP_PERCENT: u8 = 60;
/// 温度点的允许范围，同样是本应用的限制。
pub const MAX_TEMP: u8 = 100;
pub const MIN_TEMP: u8 = 20;

/// 把第 `index` 点移到（温度, 百分比）。其余点按源码规则让位；与源码不同的是
/// 相邻温度点至少相差 1 °C，且遵守上面的上下限。
pub fn move_point(curve: &mut [u8; 16], index: usize, temp: i32, percent: i32, clamp: bool) {
    if index >= 8 {
        return;
    }
    let slot = index as i32;
    let temp = temp.clamp(i32::from(MIN_TEMP) + slot, i32::from(MAX_TEMP) - (7 - slot));
    let delta_temp = temp - i32::from(curve[index]);
    let delta_percent = percent.clamp(0, 100) - i32::from(curve[index + 8]);
    adjust_curve_point(curve, index, delta_temp, delta_percent, clamp);
    keep_limits(curve, index);
}

/// 按着 Shift 拖动：第 `index` 点左右移动，全部点一起上下移动。上下限和上面相同。
pub fn move_all(curve: &mut [u8; 16], index: usize, temp: i32, percent: i32, clamp: bool) {
    if index >= 8 {
        return;
    }
    let slot = index as i32;
    let temp = temp.clamp(i32::from(MIN_TEMP) + slot, i32::from(MAX_TEMP) - (7 - slot));
    adjust_all_from_point(curve, index, temp, percent, clamp);
    keep_limits(curve, index);
}

fn keep_limits(curve: &mut [u8; 16], index: usize) {
    for i in index + 1..8 {
        curve[i] = curve[i].max(curve[i - 1] + 1);
    }
    for i in (0..index).rev() {
        curve[i] = curve[i].min(curve[i + 1] - 1);
    }
    curve[15] = curve[15].max(MIN_TOP_PERCENT);
}

/// CPU、GPU 风扇的曲线，有第三个风扇的机型上它的曲线，以及接着的 XG Mobile 的曲线。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Curves {
    pub main: [[u8; 16]; 2],
    pub mid: Option<[u8; 16]>,
    pub xgm: Option<[u8; 16]>,
}

impl Curves {
    /// `LoadProfile` 载入固件曲线的部分：没有的换成该模式的默认曲线，重复或倒退的温度拉开。
    pub fn normalized(self, base: i32, clamp: bool) -> Self {
        let fix = |curve: [u8; 16], gpu| {
            select_profile_curve(&[], Some(&curve), default_curve(base, gpu), true, clamp)
        };
        Self {
            main: [fix(self.main[0], false), fix(self.main[1], true)],
            mid: self.mid.map(|curve| fix(curve, false)),
            xgm: self.xgm,
        }
    }

    /// 0 CPU、1 GPU、2 中间、3 XG Mobile。
    pub fn get(&self, fan: usize) -> Option<&[u8; 16]> {
        self.main
            .get(fan)
            .or(self.mid.as_ref().filter(|_| fan == 2))
            .or(self.xgm.as_ref().filter(|_| fan == 3))
    }

    pub fn get_mut(&mut self, fan: usize) -> Option<&mut [u8; 16]> {
        match fan {
            2 => self.mid.as_mut(),
            3 => self.xgm.as_mut(),
            _ => self.main.get_mut(fan),
        }
    }
}

/// 写入前的最后检查。
pub fn check(curve: &[u8; 16]) -> Result<(), String> {
    let (temps, percents) = curve.split_at(8);
    if !temps.iter().all(|t| (MIN_TEMP..=MAX_TEMP).contains(t)) {
        return Err(t!(
            "a point is outside {MIN_TEMP} to {MAX_TEMP} °C",
            "有控制點超出 {MIN_TEMP} 至 {MAX_TEMP} °C",
            "有控制点超出 {MIN_TEMP} 至 {MAX_TEMP} °C"
        ));
    }
    if !temps.windows(2).all(|pair| pair[0] < pair[1]) {
        return Err(t!(
            "the temperatures do not increase",
            "溫度沒有逐點遞增",
            "温度没有逐点递增"
        ));
    }
    if percents.iter().any(|percent| *percent > 100) {
        return Err(t!(
            "a point is above 100%",
            "有控制點超過 100%",
            "有控制点超过 100%"
        ));
    }
    if !percents.windows(2).all(|pair| pair[0] <= pair[1]) {
        return Err(t!(
            "the fan speed drops at a higher temperature",
            "溫度較高時轉速反而下降",
            "温度较高时转速反而下降"
        ));
    }
    if percents[7] < MIN_TOP_PERCENT {
        return Err(t!(
            "the last point is below {MIN_TOP_PERCENT}%",
            "最後一點低於 {MIN_TOP_PERCENT}%",
            "最后一点低于 {MIN_TOP_PERCENT}%"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const USER: [u8; 16] = [30, 45, 55, 65, 75, 85, 92, 98, 0, 0, 0, 20, 38, 56, 74, 90];

    #[test]
    fn moves_one_point_and_leaves_distant_ones() {
        let mut curve = USER;
        move_point(&mut curve, 3, 63, 30, false);
        assert_eq!((curve[3], curve[11]), (63, 30));
        assert_eq!((curve[2], curve[4], curve[12]), (55, 75, 38));
    }

    #[test]
    fn dragging_all_points_shifts_the_speeds_and_one_temperature() {
        let mut curve = USER;
        move_all(&mut curve, 3, 63, 25, false);
        assert_eq!(
            curve,
            [30, 45, 55, 63, 75, 85, 92, 98, 5, 5, 5, 25, 43, 61, 79, 95]
        );
        move_all(&mut curve, 3, 63, 0, false);
        assert_eq!(curve[8..], [0, 0, 0, 0, 18, 36, 54, 70]);
        move_all(&mut curve, 7, 98, 0, false);
        assert_eq!(curve[15], MIN_TOP_PERCENT);
    }

    #[test]
    fn every_drag_leaves_a_writable_curve() {
        for index in 0..8 {
            for temp in (-10..140).step_by(7) {
                for percent in (-10..120).step_by(9) {
                    for clamp in [false, true] {
                        let mut curve = USER;
                        move_point(&mut curve, index, temp, percent, clamp);
                        assert_eq!(check(&curve), Ok(()), "{index} {temp} {percent} {curve:?}");
                        let mut curve = USER;
                        move_all(&mut curve, index, temp, percent, clamp);
                        assert_eq!(check(&curve), Ok(()), "{index} {temp} {percent} {curve:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn firmware_curves_are_made_usable() {
        let mut stock = USER;
        stock[..4].copy_from_slice(&[58, 58, 50, 65]);
        let curves = Curves {
            main: [stock, [0; 16]],
            mid: Some(USER),
            xgm: None,
        };
        let fixed = curves.normalized(1, false);
        assert_eq!(fixed.mid, Some(USER));
        assert_eq!(fixed.main[1], default_curve(1, true));
        assert!(fixed.main[0][..8].windows(2).all(|pair| pair[0] < pair[1]));
        // 第一点太热时从 30 °C、0% 开始。
        assert_eq!((fixed.main[0][0], fixed.main[0][8]), (30, 0));
        let clamped = curves.normalized(1, true);
        for (index, temp) in (0u8..).zip(&clamped.main[1][..8]) {
            assert!((30 + index * 10..=40 + index * 10).contains(temp));
        }
    }

    #[test]
    fn rejects_unsafe_curves() {
        let with = |index: usize, value: u8| {
            let mut curve = USER;
            curve[index] = value;
            curve
        };
        assert_eq!(check(&USER), Ok(()));
        for curve in [
            with(0, 10),
            with(7, 101),
            with(2, 45),
            with(10, 30),
            with(15, 101),
            with(15, 59),
        ] {
            assert!(check(&curve).is_err(), "{curve:?}");
        }
    }
}
