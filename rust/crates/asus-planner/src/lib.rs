//! Pure G-Helper decisions. Observations come from the caller. Every result is
//! data only, including delays, conditional steps and proposed config changes.
//! The probe deliberately has no dependency on this crate.
#![forbid(unsafe_code)]

pub mod ally;
pub mod anime_communication;
pub mod audio;
pub mod battery;
pub mod color;
pub mod display;
pub mod extra;
pub mod fan;
pub mod gpu;
pub mod gpu_tuning;
pub mod hardware_control;
pub mod mode;
pub mod orchestration;
pub mod peripheral_lifecycle;
pub mod peripherals;
pub mod power;
pub mod ppt;
pub mod ryzen_tuning;
pub mod silicon;
pub mod telemetry;
pub mod temperature;
pub mod updates;
pub mod xgm;

pub mod headset;
pub mod hid_transport;
pub mod input;
pub mod interface;
pub mod keyboard;
pub mod keyboard_layout;
pub mod matrix;
pub mod mouse;
