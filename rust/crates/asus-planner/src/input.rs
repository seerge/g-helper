//! 固定 G-Helper 源码的键盘事件、背光策略及 HID/ACPI 请求描述。
//! 各子模块记录对应源码。设备枚举、驱动访问、UI、键盘 hook、
//! 进程和计时器由范围外的调用方处理。
pub mod aura;
pub mod dispatcher;
pub mod hid;
pub mod lamp;
pub mod mkey;
pub mod numberpad;
