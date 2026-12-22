//! ROG Ally 的手柄、FPS 上限和 AutoTDP（`AllyControl.cs`、`Handheld.cs`）。
//! 只有 Ally 才启动后台线程；手柄不是 Auto、AutoTDP 也没开时，线程停在 `recv`。

#[cfg(windows)]
pub mod adl;
#[cfg_attr(not(windows), allow(dead_code))]
pub mod engine;
#[cfg(windows)]
pub mod manager;
mod names;
#[cfg_attr(not(windows), allow(dead_code))]
mod page;
#[cfg(windows)]
pub mod touch_keyboard;

#[cfg(test)]
mod tests;
