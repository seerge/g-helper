//! `PeripheralsProvider.cs` 的连接、就绪通知、Omni 接口配对和热插拔防抖计划。
//!
//! 这里只根据调用方给出的设备列表、路径、同步结果和计时器事件返回有序步骤；
//! 打开 HID、睡眠、订阅事件、写报告和线程调度都由调用方执行。

use super::HidInterfaceObservation;
use crate::peripherals::{OMNI_RECEIVER_PRODUCT_ID, omni_instance};

/// `Connect` 在设备未就绪时最多重试 `SynchronizeDevice` 的次数。
pub const CONNECT_SYNC_MAX_TRIES: u32 = 3;
/// 每次重试 `SynchronizeDevice` 前的 `Thread.Sleep` 毫秒数。
pub const CONNECT_SYNC_RETRY_DELAY_MS: u64 = 250;
/// `System.Timers.Timer(1000)` 的热插拔防抖间隔。
pub const DEVICE_CHANGE_DEBOUNCE_MS: u64 = 1000;
/// Omni 接收器和鼠标通道流的读写超时。
pub const OMNI_STREAM_TIMEOUT_MS: u64 = 2000;

/// 接收器配对查询所在的接口。
pub const OMNI_RECEIVER_INTERFACE: &str = "mi_02&col01";
/// 键盘流量所在的接口（0xFF00）。
pub const OMNI_KEYBOARD_INTERFACE: &str = "mi_02&col02";
/// 鼠标流量所在的接口（0xFF01）。
pub const OMNI_MOUSE_INTERFACE: &str = "mi_02&col03";

/// 一个 Omni 接收器（col01）及其同实例的鼠标通道（col03）。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OmniReceiverPairing {
    pub receiver: usize,
    pub mouse_channel: Option<usize>,
}

fn is_omni_interface(device: &HidInterfaceObservation, interface: &str) -> bool {
    device.product_id == OMNI_RECEIVER_PRODUCT_ID && device.path.contains(interface)
}

/// 复制无参 `DedectOmniMouse`：按枚举顺序取每个 col01 接收器，并取第一个
/// `OmniInstance` 相同的 col03 通道。`devices` 应为已按 ASUS VID 枚举的列表
/// （上游 `asusHidDevices`），这里只比较 PID 与路径，路径匹配区分大小写。
pub fn omni_receiver_pairings(devices: &[HidInterfaceObservation]) -> Vec<OmniReceiverPairing> {
    devices
        .iter()
        .enumerate()
        .filter(|(_, device)| is_omni_interface(device, OMNI_RECEIVER_INTERFACE))
        .map(|(receiver, omni)| {
            let instance = omni_instance(&omni.path);
            let mouse_channel = devices.iter().position(|device| {
                is_omni_interface(device, OMNI_MOUSE_INTERFACE)
                    && omni_instance(&device.path) == instance
            });
            OmniReceiverPairing {
                receiver,
                mouse_channel,
            }
        })
        .collect()
}

/// 与接收器同实例的第一个 col02 键盘通道。
pub fn omni_keyboard_channel(
    devices: &[HidInterfaceObservation],
    receiver: usize,
) -> Option<usize> {
    let instance = omni_instance(&devices.get(receiver)?.path);
    devices.iter().position(|device| {
        is_omni_interface(device, OMNI_KEYBOARD_INTERFACE)
            && omni_instance(&device.path) == instance
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn omni(product_id: u16, path: &str) -> HidInterfaceObservation {
        HidInterfaceObservation {
            vendor_id: 0x0b05,
            product_id,
            path: path.to_owned(),
            max_output_report_length: 64,
            usage_pages: Vec::new(),
        }
    }

    #[test]
    fn omni_pairing_matches_receiver_channels_by_instance() {
        let devices = [
            omni(
                0x1ace,
                r"\\?\hid#vid_0b05&pid_1ace&mi_02&col03#7&bbb&0&0002#{x}",
            ),
            omni(
                0x1ace,
                r"\\?\hid#vid_0b05&pid_1ace&mi_02&col01#7&aaa&0&0000#{x}",
            ),
            omni(
                0x1ace,
                r"\\?\hid#vid_0b05&pid_1ace&mi_02&col02#7&aaa&0&0001#{x}",
            ),
            omni(
                0x1ace,
                r"\\?\hid#vid_0b05&pid_1ace&mi_02&col03#7&aaa&0&0002#{x}",
            ),
            omni(
                0x1ace,
                r"\\?\hid#vid_0b05&pid_1ace&mi_02&col01#7&ccc&0&0000#{x}",
            ),
            // PID 不同或大小写不同的路径不参与配对。
            omni(
                0x1acf,
                r"\\?\hid#vid_0b05&pid_1acf&mi_02&col03#7&ccc&0&0002#{x}",
            ),
            omni(
                0x1ace,
                r"\\?\hid#vid_0b05&pid_1ace&MI_02&COL03#7&ccc&0&0002#{x}",
            ),
        ];
        assert_eq!(
            omni_receiver_pairings(&devices),
            vec![
                OmniReceiverPairing {
                    receiver: 1,
                    mouse_channel: Some(3),
                },
                OmniReceiverPairing {
                    receiver: 4,
                    mouse_channel: None,
                },
            ]
        );
        assert_eq!(omni_keyboard_channel(&devices, 1), Some(2));
        assert_eq!(omni_keyboard_channel(&devices, 4), None);
    }
}
