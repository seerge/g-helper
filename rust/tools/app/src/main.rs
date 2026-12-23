// 测试是控制台程序：窗口程序没有人等它结束，也就看不到结果。
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod ally;
#[cfg_attr(not(windows), allow(dead_code))]
mod audio;
mod curve_edit;
mod import;
mod journal;
mod machine;
mod matrix;
#[cfg_attr(not(windows), allow(dead_code))]
mod overlay_data;
mod peripherals;
mod prefs;
mod setting_write;
mod status_format;
mod text;
mod tuning;

#[cfg(windows)]
mod ambient;
#[cfg(windows)]
mod amd_gpu;
#[cfg(windows)]
mod app;
#[cfg(windows)]
mod battery_rate;
#[cfg(windows)]
mod buttons;
#[cfg(windows)]
mod care;
#[cfg(windows)]
mod control;
#[cfg(windows)]
mod dialogs;
#[cfg(windows)]
mod dynamic_lighting;
#[cfg(windows)]
mod elevate;
#[cfg(windows)]
mod events;
#[cfg(windows)]
mod extra;
#[cfg(windows)]
mod fps;
#[cfg(windows)]
mod gpu_control;
#[cfg(windows)]
mod hotkeys;
#[cfg(windows)]
mod intel_msr;
#[cfg(windows)]
mod keyboard_light;
#[cfg(windows)]
mod keys;
#[cfg(windows)]
mod nvidia_reader;
#[cfg(windows)]
mod oled_power;
#[cfg(windows)]
mod options;
#[cfg(windows)]
mod overlay;
#[cfg(windows)]
mod performance;
#[cfg(windows)]
mod registry;
#[cfg(windows)]
mod ryzen;
#[cfg(windows)]
mod screen;
#[cfg(windows)]
mod screen_colors;
#[cfg(windows)]
mod self_update;
#[cfg(windows)]
mod services;
#[cfg(windows)]
mod smu;
#[cfg(windows)]
mod snapshot;
#[cfg(windows)]
mod startup;
#[cfg(windows)]
mod updates;
#[cfg(windows)]
mod visual;
#[cfg(windows)]
mod windows_sensors;
#[cfg(windows)]
mod windows_settings;
#[cfg(windows)]
mod xgm;

#[cfg(windows)]
fn main() {
    if let Err(error) = app::run() {
        eprintln!("asus-laptop-control: {error}");
        std::process::exit(1);
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("asus-laptop-control is a Windows application");
}
