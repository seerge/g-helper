//! 屏幕下方的短暂提示（`ToastForm`、`OSDNativeForm`）：不取得焦点，鼠标穿过。

use super::*;
use crate::overlay::{picture, show_pixels};
use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetSystemMetrics, LWA_ALPHA, SM_CXSCREEN, SM_CYSCREEN, SW_HIDE,
    SW_SHOWNOACTIVATE, SetLayeredWindowAttributes, ShowWindow, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
};

/// `timer.Interval`。
const TOAST_TIME: Duration = Duration::from_secs(2);
/// `_alpha`。
const ALPHA: u8 = 250;
/// 系统不接受逐像素透明时，整个窗口的不透明度。
const WHOLE_ALPHA: u8 = 216;
/// 与主屏幕下边缘的距离，和尺寸一样是屏幕像素，不随 Windows 缩放变化。
const BOTTOM: i32 = 300;

impl Core {
    pub(super) fn toast(&mut self, text: String) {
        self.toast_icon(text, ToastIcon::None);
    }

    /// `RunToast`。
    pub(super) fn toast_icon(&mut self, text: String, icon: ToastIcon) {
        if self.control.is("disable_osd") {
            return;
        }
        let first = self.toast.is_none();
        let Some(toast) = self.toast.take().or_else(|| Toast::new().ok()) else {
            return;
        };
        // Slint 的 `show`、`hide` 会让 winit 清掉分层等样式，再次显示时还会取得焦点；
        // 所以只用一次 `show`，之后直接用 `ShowWindow`。
        if !first && let Some(window) = handle(toast.window()) {
            unsafe { ShowWindow(window, SW_SHOWNOACTIVATE) };
        }
        toast.set_letters(text.encode_utf16().count() as i32);
        toast.set_message(text.into());
        toast.set_picture(icon);
        let previous = unsafe { GetForegroundWindow() };
        if first {
            if toast.show().is_err() {
                return;
            }
            if let Some(window) = handle(toast.window()) {
                // 先设成分层窗口：交出第一张画面之前什么也不显示。
                layer(window);
                give_back_focus(window, previous);
            }
        }
        place(toast.as_weak(), previous as isize, 100);
        // 同一个计时器：新的提示重新计时。
        let mode = slint::TimerMode::SingleShot;
        let weak = toast.as_weak();
        self.toast_timer.start(mode, TOAST_TIME, move || {
            let Some(toast) = weak.upgrade() else { return };
            let Some(window) = handle(toast.window()) else {
                return;
            };
            // 隐藏前先清掉画面，下一次不会先闪出旧的文字。
            let size = toast.window().size();
            let blank = vec![0; size.width as usize * size.height as usize];
            unsafe {
                if !show_pixels(window, &blank, (size.width, size.height), None, 0) {
                    SetLayeredWindowAttributes(window, 0, 0, LWA_ALPHA);
                }
                ShowWindow(window, SW_HIDE);
            }
        });
        self.toast = Some(toast);
    }
}

fn layer(window: HWND) {
    let wanted = WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT;
    unsafe {
        let style = GetWindowLongPtrW(window, GWL_EXSTYLE);
        if style | wanted as isize != style {
            SetWindowLongPtrW(window, GWL_EXSTYLE, style | wanted as isize);
        }
    }
}

fn give_back_focus(window: HWND, previous: HWND) {
    unsafe {
        if GetForegroundWindow() == window {
            SetForegroundWindow(previous);
        }
    }
}

/// 窗口到下一轮事件才换成新的大小，换好之后才交出画面。
fn place(weak: slint::Weak<Toast>, previous: isize, tries: u32) {
    slint::Timer::single_shot(Duration::from_millis(10), move || {
        let Some(toast) = weak.upgrade() else { return };
        let size = toast.window().size();
        let ready = (size.width as f32 - toast.get_wide()).abs() <= 1.0;
        let Some(window) = handle(toast.window()).filter(|_| ready || tries == 0) else {
            if tries > 0 {
                place(weak, previous, tries - 1);
            }
            return;
        };
        layer(window);
        give_back_focus(window, previous as HWND);
        let position = unsafe {
            POINT {
                x: (GetSystemMetrics(SM_CXSCREEN) - size.width as i32) / 2,
                y: GetSystemMetrics(SM_CYSCREEN) - BOTTOM - size.height as i32,
            }
        };
        let done = picture(toast.window()).is_some_and(|(pixels, size)| unsafe {
            show_pixels(window, &pixels, size, Some(position), ALPHA)
        });
        if !done {
            unsafe {
                // 用过 `UpdateLayeredWindow` 之后要重新设置分层样式。
                let style = GetWindowLongPtrW(window, GWL_EXSTYLE);
                SetWindowLongPtrW(window, GWL_EXSTYLE, style & !(WS_EX_LAYERED as isize));
                SetWindowLongPtrW(window, GWL_EXSTYLE, style);
                SetLayeredWindowAttributes(window, 0, WHOLE_ALPHA, LWA_ALPHA);
                let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
                SetWindowPos(window, null_mut(), position.x, position.y, 0, 0, flags);
            }
            toast.window().request_redraw();
        }
    });
}
