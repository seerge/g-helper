//! AniMe Matrix 灯板和 Slash 灯条（`AnimeMatrix/`、`Matrix.cs`、`Slash.cs`）。
//! 报文和规则来自 `asus-planner`。照源码移植，没有用实际的灯板或灯条验证过。
#![cfg_attr(not(windows), allow(dead_code))]

mod clock;
mod engine;
#[cfg(windows)]
mod gdi;
#[cfg(windows)]
pub mod manager;
mod page;

#[cfg(windows)]
pub use engine::DragPhase;

#[cfg(test)]
mod tests;
