//! `CustomRGB.AmbientData`：把屏幕下部缩成 4 × 2 个颜色，给 Ambient 灯效用。

use asus_planner::color::Rgb;
use std::ptr::null_mut;
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, COLORONCOLOR, CreateCompatibleBitmap, CreateCompatibleDC,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SRCCOPY, SelectObject,
    SetStretchBltMode, StretchBlt,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GUI_INMOVESIZE, GUITHREADINFO, GetGUIThreadInfo, GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN,
};

const WIDTH: usize = 512;
const HEIGHT: usize = 288;

/// 前台窗口正在移动或改变大小。
pub fn moving_window() -> bool {
    let mut info = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    unsafe { GetGUIThreadInfo(0, &mut info) != 0 && info.flags & GUI_INMOVESIZE != 0 }
}

/// 主屏幕去掉上面三分之一和任务栏后的部分。
pub fn lower_screen() -> Option<[[Rgb; 4]; 2]> {
    let (width, height) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    let top = height / 3;
    let part = height - (height as f32 * (0.33 + 0.022)).round() as i32;
    let mut pixels = vec![0u8; WIDTH * HEIGHT * 4];
    let copied = unsafe {
        let screen = GetDC(null_mut());
        let memory = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, WIDTH as i32, HEIGHT as i32);
        let old = SelectObject(memory, bitmap);
        SetStretchBltMode(memory, COLORONCOLOR);
        let (w, h) = (WIDTH as i32, HEIGHT as i32);
        let drawn = StretchBlt(memory, 0, 0, w, h, screen, 0, top, width, part, SRCCOPY);
        SelectObject(memory, old);
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                // 负数：从上到下排列。
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        let buffer = pixels.as_mut_ptr().cast();
        let lines = GetDIBits(
            screen,
            bitmap,
            0,
            h as u32,
            buffer,
            &mut info,
            DIB_RGB_COLORS,
        );
        DeleteObject(bitmap);
        DeleteDC(memory);
        ReleaseDC(null_mut(), screen);
        drawn != 0 && lines == h
    };
    copied.then(|| average(&pixels))
}

/// 每格取平均；源码用 GDI+ 的双三次缩小，结果接近。
fn average(pixels: &[u8]) -> [[Rgb; 4]; 2] {
    const CELL: (usize, usize) = (WIDTH / 4, HEIGHT / 2);
    std::array::from_fn(|row| {
        std::array::from_fn(|column| {
            let mut sum = [0u32; 3];
            for y in row * CELL.1..(row + 1) * CELL.1 {
                let start = (y * WIDTH + column * CELL.0) * 4;
                for pixel in pixels[start..start + CELL.0 * 4].as_chunks::<4>().0 {
                    for (total, value) in sum.iter_mut().zip(pixel) {
                        *total += u32::from(*value);
                    }
                }
            }
            let [b, g, r] = sum.map(|total| (total / (CELL.0 * CELL.1) as u32) as u8);
            Rgb::new(r, g, b)
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_cell_gets_its_own_average() {
        let mut pixels = vec![0u8; WIDTH * HEIGHT * 4];
        // 右下角一格的一半为蓝色。
        for y in HEIGHT / 2..HEIGHT {
            for x in WIDTH / 4 * 3..WIDTH / 8 * 7 {
                pixels[(y * WIDTH + x) * 4] = 200;
            }
        }
        let cells = average(&pixels);
        assert_eq!(cells[1][3], Rgb::new(0, 0, 100));
        assert_eq!(cells[0][3], Rgb::new(0, 0, 0));
    }
}
