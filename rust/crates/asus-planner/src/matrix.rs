//! 固定上游 `app/AnimeMatrix/` 的纯规划。
//! `Communication/Packet.cs` 提供报文边界，`AnimeMatrixDevice.cs` 的
//! `Present`、坐标转换及绘制方法提供分块和 LED 布局。
//! `SlashDevice.cs` 提供 HID 报文、读回分支和动态填充公式。
//! `AniMatrixControl.cs` 提供开关、模式切换和动态更新顺序。
//! 输入由调用方提供。范围排除设备访问、计时器执行、音频采集、字体与图像栅格化及 UI。

pub mod anime;
pub mod policy;
pub mod slash;

#[cfg(test)]
mod tests;

pub const VENDOR_ID: u16 = 0x0b05;
pub const MATRIX_PRODUCT_ID: u16 = 0x193b;
const SIGNATURE: &[u8] = b"ASUS Tech.Inc.";

fn packet<const N: usize>(report_id: u8, command: &[u8]) -> [u8; N] {
    let mut data = [0; N];
    data[0] = report_id;
    // Packet.AppendData reserves the final byte.
    let count = command.len().min(N - 2);
    data[1..1 + count].copy_from_slice(&command[..count]);
    data
}

fn off_bit(enabled: bool) -> u8 {
    if enabled { 0 } else { 0x80 }
}

/// 上游 unchecked byte 转换，对非有限数明确返回零。
fn float_byte(value: f64) -> u8 {
    if value.is_finite() {
        value.trunc().rem_euclid(256.0) as u8
    } else {
        0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HidInterface<'a> {
    pub vendor_id: u16,
    pub product_id: u16,
    pub feature_len: Option<usize>,
    pub feature_ids: &'a [u8],
}

/// 对应 WindowsUsbProvider 构造器的首个长度匹配项。
pub fn provider_index(
    interfaces: &[HidInterface<'_>],
    product_id: u16,
    size: usize,
) -> Option<usize> {
    interfaces.iter().position(|d| {
        d.vendor_id == VENDOR_ID
            && d.product_id == product_id
            && d.feature_len.is_some_and(|n| n >= size)
    })
}
