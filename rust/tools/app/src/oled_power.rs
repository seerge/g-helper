//! AMD 驱动的 OLED 省电（SCE）：开着时 AsusSplendid.exe 的命令不会生效
//! （`AmdGpuControl.GetOledPowerOptimization`）。

use crate::ally::adl::Adl;
use std::sync::{Mutex, PoisonError};

/// 只在第一次用到时加载 AMD 的程序库；没有驱动或内显时一直是 None。
fn with<R>(run: impl FnOnce(&Adl) -> R) -> Option<R> {
    static ADL: Mutex<Option<Option<Adl>>> = Mutex::new(None);
    let mut adl = ADL.lock().unwrap_or_else(PoisonError::into_inner);
    adl.get_or_insert_with(Adl::open).as_ref().map(run)
}

pub fn enabled() -> bool {
    with(Adl::oled_optimization).unwrap_or(false)
}

pub fn disable() -> bool {
    with(Adl::disable_oled_optimization).unwrap_or(false)
}
