//! CPU 降压和温度上限的范围与判断，只含计算。
//!
//! 降压没有读回。GA401QM 实测：睿频关闭、全核满载时，每降一级核心电压约低 2.5 mV，归零后恢复。
#![cfg_attr(not(windows), allow(dead_code))]

use std::time::SystemTime;

/// 实测过的功耗表布局。
pub const TABLE_VERSION: u32 = 0x0040_0005;
/// 源码的默认范围是 -40 至 0。
pub const UNDERVOLT_MIN: i32 = -40;
/// 源码的最低温度上限。
pub const TEMPERATURE_MIN: i32 = 75;
/// 上次写入的降压现在怎样。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Past {
    /// 之后没有重新开机。
    InEffect,
    /// 之后正常关机，降压已清除。
    Cleared,
    /// 之后没有正常关机就重新开机，可能是降压造成死机。
    Stopped,
}

pub fn past(applied: SystemTime, booted: SystemTime, shut_down: Option<SystemTime>) -> Past {
    if applied >= booted {
        Past::InEffect
    } else if shut_down.is_some_and(|time| time >= applied) {
        Past::Cleared
    } else {
        Past::Stopped
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_unclean_restart_counts_as_a_crash() {
        let at = |seconds| SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(seconds);
        assert_eq!(past(at(200), at(100), Some(at(90))), Past::InEffect);
        assert_eq!(past(at(200), at(400), Some(at(390))), Past::Cleared);
        assert_eq!(past(at(200), at(400), Some(at(90))), Past::Stopped);
        assert_eq!(past(at(200), at(400), None), Past::Stopped);
    }
}
