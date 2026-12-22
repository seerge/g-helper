//! 全局快捷键和软件 FN-Lock（`InputDispatcher.RegisterKeys` / `KeyPressed`）。
//!
//! 没有硬件 FN-Lock 的机型（如 GA401），源码把 F1 至 F11 注册为热键并换成对应的功能。
//! 需要改硬件设置的按键只发出请求，仍走界面上的确认。
//! 其他程序已占用的组合键注册失败后跳过。

use std::mem::size_of;
use std::ptr::{null, null_mut};
use std::sync::{Mutex, PoisonError, mpsc};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Power::SetSuspendState;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MOD_ALT,
    MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey, SendInput, UnregisterHotKey, VK_CONTROL,
    VK_F1, VK_F2, VK_F3, VK_F4, VK_F5, VK_F7, VK_F8, VK_F9, VK_F11, VK_F12, VK_F13, VK_F14, VK_F15,
    VK_F16, VK_F17, VK_F18, VK_F19, VK_F20, VK_F24, VK_LWIN, VK_MEDIA_NEXT_TRACK,
    VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK, VK_O, VK_P, VK_SNAPSHOT, VK_VOLUME_DOWN,
    VK_VOLUME_MUTE, VK_VOLUME_UP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, WM_APP, WM_HOTKEY,
};

/// 需要由界面处理的快捷键。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hotkey {
    /// 切换触控板。
    Touchpad,
    ToggleWindow,
    /// 下一个或上一个性能模式。
    CycleMode(bool),
    Mode(i32),
    ToggleRefresh,
    GpuEco(i32),
    KeyboardLevel(i32),
    MicMute,
    ToggleOverlay,
    /// 改绑过的 M1、M2（音量键）。
    Slot(&'static str),
    /// 鼠标按键绑定的组合键，由 F13 至 F24 代替，从 0 起。
    MouseCombo(u16),
    /// ROG 键盘的四个启动键。
    Launch(u16),
    /// 以下只有 ROG Ally 有。
    Brightness(bool),
    XgMobile,
    Controller,
    FpsLimit,
}

const FN_LOCK: u32 = WM_APP + 1;
const VOLUME_KEYS: u32 = WM_APP + 2;
const DEVICE_KEYS: u32 = WM_APP + 3;
const NONE: u32 = 0;
const MAIN: u32 = MOD_CONTROL | MOD_SHIFT;
const ALTERNATE: u32 = MAIN | MOD_ALT;

/// 固定注册的组合键，来自源码的默认绑定。
const FIXED: [(u32, u16); 17] = [
    (MAIN, VK_F5),
    (ALTERNATE, VK_F5),
    (MAIN, VK_F12),
    (ALTERNATE, VK_O),
    (ALTERNATE, VK_F13),
    (ALTERNATE, VK_F14),
    (ALTERNATE, VK_F15),
    (ALTERNATE, VK_F16),
    (ALTERNATE, VK_F17),
    (ALTERNATE, VK_F18),
    (ALTERNATE, VK_F19),
    (ALTERNATE, VK_F20),
    (MOD_CONTROL, VK_VOLUME_DOWN),
    (MOD_CONTROL, VK_VOLUME_UP),
    (MOD_SHIFT, VK_VOLUME_DOWN),
    (MOD_SHIFT, VK_VOLUME_UP),
    (MAIN, VK_F20),
];
/// ROG Ally 另外登记的组合键。源码的 F6 切换触控屏，没有移植。
const ALLY: [(u32, u16); 5] = [
    (ALTERNATE, VK_F1),
    (ALTERNATE, VK_F2),
    (ALTERNATE, VK_F3),
    (ALTERNATE, VK_F4),
    (ALTERNATE, VK_F9),
];
const ALLY_BASE: i32 = 30;
/// 改绑的 M1、M2 占用这两个编号。
const VOLUME_BASE: i32 = 50;
/// 外设用的快捷键编号从这里开始。
const DEVICE_BASE: i32 = 200;
const COMBO_KEYS: u16 = 12;
const LAUNCH_KEYS: u16 = 4;
/// F1 至 F11 的热键编号从这里开始。
const FN_BASE: i32 = 100;

/// 软件 FN-Lock 时各机型不同的 F 键。
#[derive(Clone, Copy, Debug)]
pub struct FnKeys {
    /// `NoMKeys`：F2 至 F4 是音量和麦克风。
    pub no_m_keys: bool,
    /// `MediaKeys`：F2 至 F4 是上一首、播放和下一首。
    pub media: bool,
    /// Z13 和 Duo 的 F11 循环键盘亮度。
    pub backlight_f11: bool,
    pub ally: bool,
}

pub struct Hotkeys {
    thread: u32,
}

impl Hotkeys {
    pub fn start(keys: FnKeys, notify: impl Fn(Hotkey) + Send + 'static) -> Self {
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let mut message = MSG::default();
            unsafe {
                // 先建立消息队列，之后其他线程才能投递。
                PeekMessageW(&mut message, null_mut(), 0, 0, PM_NOREMOVE);
                let _ = sender.send(GetCurrentThreadId());
                for (id, (modifiers, key)) in (0..).zip(FIXED) {
                    RegisterHotKey(null_mut(), id, modifiers, u32::from(key));
                }
                for (id, (modifiers, key)) in
                    (ALLY_BASE..).zip(ALLY.into_iter().filter(|_| keys.ally))
                {
                    RegisterHotKey(null_mut(), id, modifiers, u32::from(key));
                }
                while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
                    match message.message {
                        FN_LOCK => register_fn_keys(message.wParam != 0),
                        DEVICE_KEYS => register_device_keys(message.wParam),
                        VOLUME_KEYS => register_volume_keys(message.wParam),
                        WM_HOTKEY => {
                            let modifiers = message.lParam as u32 & 0xffff;
                            let key = (message.lParam as u32 >> 16) as u16;
                            if let Some(hotkey) = pressed(modifiers, key, keys) {
                                notify(hotkey);
                            }
                        }
                        _ => {}
                    }
                }
            }
        });
        Self {
            thread: receiver.recv().unwrap_or(0),
        }
    }

    pub fn set_fn_lock(&self, enabled: bool) {
        unsafe { PostThreadMessageW(self.thread, FN_LOCK, usize::from(enabled), 0) };
    }

    /// 鼠标绑定用到的组合键动作码（0x68 起），和设了命令的启动键。
    pub fn set_device_keys(&self, combos: &[u16], launch: [bool; LAUNCH_KEYS as usize]) {
        let combos = combos.iter().filter_map(|code| code.checked_sub(0x68));
        let combos = combos.filter(|index| *index < COMBO_KEYS);
        let launch = (COMBO_KEYS..).zip(launch).filter(|(_, on)| *on);
        let bits = combos.chain(launch.map(|(bit, _)| bit));
        let keys = bits.fold(0usize, |keys, bit| keys | 1 << bit);
        unsafe { PostThreadMessageW(self.thread, DEVICE_KEYS, keys, 0) };
    }

    /// 接管改绑过的 M1、M2；它们发出的是普通音量键。
    pub fn set_volume_keys(&self, m1: bool, m2: bool) {
        let keys = usize::from(m1) | usize::from(m2) << 1;
        unsafe { PostThreadMessageW(self.thread, VOLUME_KEYS, keys, 0) };
    }
}

/// 低十二位是 F13 至 F24，往上四位是 Ctrl + Shift + Alt + F1 至 F4。
unsafe fn register_device_keys(keys: usize) {
    for bit in 0..COMBO_KEYS + LAUNCH_KEYS {
        let id = DEVICE_BASE + i32::from(bit);
        let (modifiers, key) = match bit.checked_sub(COMBO_KEYS) {
            None => (NONE, VK_F13 + bit),
            Some(slot) => (ALTERNATE, VK_F1 + slot),
        };
        unsafe {
            UnregisterHotKey(null_mut(), id);
            if keys >> bit & 1 == 1 {
                RegisterHotKey(null_mut(), id, modifiers, u32::from(key));
            }
        }
    }
}

unsafe fn register_volume_keys(keys: usize) {
    for (bit, key) in [VK_VOLUME_DOWN, VK_VOLUME_UP].into_iter().enumerate() {
        let id = VOLUME_BASE + bit as i32;
        unsafe {
            UnregisterHotKey(null_mut(), id);
            if keys >> bit & 1 == 1 {
                RegisterHotKey(null_mut(), id, MOD_NOREPEAT, u32::from(key));
            }
        }
    }
}

unsafe fn register_fn_keys(enabled: bool) {
    for index in 0..=VK_F11 - VK_F1 {
        let id = FN_BASE + i32::from(index);
        unsafe {
            if enabled {
                RegisterHotKey(null_mut(), id, NONE, u32::from(VK_F1 + index));
            } else {
                UnregisterHotKey(null_mut(), id);
            }
        }
    }
}

/// 不改硬件设置的按键直接执行，其余交给界面。
fn pressed(modifiers: u32, key: u16, keys: FnKeys) -> Option<Hotkey> {
    match (modifiers, key) {
        (NONE, VK_F13..=VK_F24) => return Some(Hotkey::MouseCombo(key - VK_F13)),
        (ALTERNATE, VK_F1) if keys.ally => return Some(Hotkey::Brightness(false)),
        (ALTERNATE, VK_F2) if keys.ally => return Some(Hotkey::Brightness(true)),
        (ALTERNATE, VK_F3) if keys.ally => return Some(Hotkey::XgMobile),
        (ALTERNATE, VK_F4) if keys.ally => return Some(Hotkey::Controller),
        (ALTERNATE, VK_F9) if keys.ally => return Some(Hotkey::FpsLimit),
        (ALTERNATE, VK_F1..=VK_F4) => return Some(Hotkey::Launch(key - VK_F1)),
        (NONE, VK_F2) if keys.no_m_keys => press(&[VK_VOLUME_DOWN]),
        (NONE, VK_F3) if keys.no_m_keys => press(&[VK_VOLUME_UP]),
        (NONE, VK_F4) if keys.no_m_keys => return Some(Hotkey::MicMute),
        (NONE, VK_F11) if keys.backlight_f11 => return Some(Hotkey::KeyboardLevel(4)),
        (NONE, VK_F2) if keys.media => press(&[VK_MEDIA_PREV_TRACK]),
        (NONE, VK_F3) if keys.media => press(&[VK_MEDIA_PLAY_PAUSE]),
        (NONE, VK_F4) if keys.media => press(&[VK_MEDIA_NEXT_TRACK]),
        (NONE, VK_VOLUME_DOWN) => return Some(Hotkey::Slot("m1")),
        (NONE, VK_VOLUME_UP) => return Some(Hotkey::Slot("m2")),
        (ALTERNATE, VK_O) => return Some(Hotkey::ToggleOverlay),
        (MAIN, VK_F12) => return Some(Hotkey::ToggleWindow),
        (MAIN, VK_F20) => return Some(Hotkey::MicMute),
        (MAIN, VK_F5) => return Some(Hotkey::CycleMode(false)),
        (ALTERNATE, VK_F5) => return Some(Hotkey::CycleMode(true)),
        (ALTERNATE, VK_F13) => return Some(Hotkey::ToggleRefresh),
        (ALTERNATE, VK_F14) => return Some(Hotkey::GpuEco(1)),
        (ALTERNATE, VK_F15) => return Some(Hotkey::GpuEco(0)),
        (ALTERNATE, VK_F16) => return Some(Hotkey::Mode(2)),
        (ALTERNATE, VK_F17) => return Some(Hotkey::Mode(0)),
        (ALTERNATE, VK_F18) => return Some(Hotkey::Mode(1)),
        (ALTERNATE, VK_F19) => return Some(Hotkey::Mode(3)),
        (ALTERNATE, VK_F20) => return Some(Hotkey::Mode(4)),
        (MOD_SHIFT, VK_VOLUME_DOWN) => return Some(Hotkey::KeyboardLevel(-1)),
        (MOD_SHIFT, VK_VOLUME_UP) => return Some(Hotkey::KeyboardLevel(1)),
        (MOD_CONTROL, VK_VOLUME_DOWN) | (NONE, VK_F7) => adjust_brightness(-10),
        (MOD_CONTROL, VK_VOLUME_UP) | (NONE, VK_F8) => adjust_brightness(10),
        (NONE, key) => match key - VK_F1 + 1 {
            1 => press(&[VK_VOLUME_MUTE]),
            2 => return Some(Hotkey::KeyboardLevel(-1)),
            3 => return Some(Hotkey::KeyboardLevel(1)),
            4 => return Some(Hotkey::Slot("fnf4")),
            5 => return Some(Hotkey::CycleMode(false)),
            6 => press(&[VK_SNAPSHOT]),
            9 => press(&[VK_LWIN, VK_P]),
            // 源码在 ROG 上写 HID 报文；这里用它给其他机型的 Windows 快捷键。
            10 => return Some(Hotkey::Touchpad),
            11 => sleep(),
            _ => {}
        },
        _ => {}
    }
    None
}

pub fn toggle_touchpad() {
    press(&[VK_LWIN, VK_CONTROL, VK_F24]);
}

/// 一秒内的第二次按键不算，免得唤醒后马上又睡。
pub fn sleep() {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    if last.is_some_and(|last| last.elapsed() < Duration::from_secs(1)) {
        return;
    }
    unsafe { SetSuspendState(false, false, false) };
    *last = Some(Instant::now());
}

/// 依次按下、反向松开。
pub fn press(keys: &[u16]) {
    let input = |key: u16, up: bool| {
        let extended = if matches!(key, VK_SNAPSHOT | VK_LWIN) {
            KEYEVENTF_EXTENDEDKEY
        } else {
            0
        };
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: key,
                    dwFlags: extended | if up { KEYEVENTF_KEYUP } else { 0 },
                    ..KEYBDINPUT::default()
                },
            },
        }
    };
    let events: Vec<INPUT> = keys
        .iter()
        .map(|key| input(*key, false))
        .chain(keys.iter().rev().map(|key| input(*key, true)))
        .collect();
    unsafe {
        SendInput(
            events.len() as u32,
            events.as_ptr(),
            size_of::<INPUT>() as i32,
        )
    };
}

const QUERY_BRIGHTNESS: u32 = 0x0023_0498;
const SET_BRIGHTNESS: u32 = 0x0023_049c;
/// `DISPLAYPOLICY_BOTH`：交流电和电池共用。
const POLICY_BOTH: u8 = 3;

/// 内屏亮度，读出当前电源对应的值后加减并写回。
pub fn adjust_brightness(delta: i32) {
    unsafe {
        let name = crate::snapshot::wide(r"\\.\LCD");
        let device = CreateFileW(
            name.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            null(),
            OPEN_EXISTING,
            0,
            null_mut(),
        );
        if device.is_null() || device as isize == -1 {
            return;
        }
        let mut state = [0u8; 3];
        let mut returned = 0;
        if control(device, QUERY_BRIGHTNESS, &[], &mut state, &mut returned) && returned == 3 {
            let current = if state[0] == 2 { state[2] } else { state[1] };
            let next = (i32::from(current) + delta).clamp(0, 100) as u8;
            let request = [POLICY_BOTH, next, next];
            control(device, SET_BRIGHTNESS, &request, &mut [], &mut returned);
        }
        CloseHandle(device);
    }
}

unsafe fn control(
    device: HANDLE,
    code: u32,
    input: &[u8],
    output: &mut [u8],
    returned: &mut u32,
) -> bool {
    unsafe {
        DeviceIoControl(
            device,
            code,
            input.as_ptr().cast(),
            input.len() as u32,
            output.as_mut_ptr().cast(),
            output.len() as u32,
            returned,
            null_mut(),
        ) != 0
    }
}
