//! G-Helper `app/HardwareControl.cs`（`ddece35f5cb3`）中仍缺的决策与解析逻辑。
//!
//! 这里只描述 Windows 调用的请求布局、常量、调用顺序、缓存与回退规则。
//! 所有 OS 调用都通过调用方实现的 trait 或闭包注入，本模块不触碰任何硬件。
//! 已在 `crate::telemetry`、`crate::gpu` 中移植的解码与公式直接复用。

pub mod battery_device;
pub mod cpu_power;
pub mod cpu_sensors;
pub mod gpu_lifecycle;
pub mod wmi;
