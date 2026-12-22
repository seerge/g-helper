//! `PeripheralsProvider.cs` 的连接、就绪通知、Omni 接口配对和热插拔防抖计划。
//!
//! 这里只根据调用方给出的设备列表、路径、同步结果和计时器事件返回有序步骤；
//! 打开 HID、睡眠、订阅事件、写报告和线程调度都由调用方执行。

use super::HidInterfaceObservation;
use crate::keyboard::KeyboardModel;
use crate::mouse::MouseModel;
use crate::peripherals::{
    OMNI_BOOSTER_QUERY, OMNI_PAIR_QUERY, OMNI_RECEIVER_PRODUCT_ID, PeripheralType,
    first_omni_keyboard, first_omni_mouse, omni_instance, parse_omni_booster, parse_omni_pairs,
};

/// `Connect` 在设备未就绪时最多重试 `SynchronizeDevice` 的次数。
pub const CONNECT_SYNC_MAX_TRIES: u32 = 3;
/// 每次重试 `SynchronizeDevice` 前的 `Thread.Sleep` 毫秒数。
pub const CONNECT_SYNC_RETRY_DELAY_MS: u64 = 250;
/// `System.Timers.Timer(1000)` 的热插拔防抖间隔。
pub const DEVICE_CHANGE_DEBOUNCE_MS: u64 = 1000;
/// Omni 接收器和鼠标通道流的读写超时。
pub const OMNI_STREAM_TIMEOUT_MS: u64 = 2000;
/// Omni 打开配置中的 `OpenOption.Priority`。
pub const OMNI_OPEN_PRIORITY: u8 = 10;
/// 接收器配对查询所在的接口。
pub const OMNI_RECEIVER_INTERFACE: &str = "mi_02&col01";
/// 键盘流量所在的接口（0xFF00）。
pub const OMNI_KEYBOARD_INTERFACE: &str = "mi_02&col02";
/// 鼠标流量所在的接口（0xFF01）。
pub const OMNI_MOUSE_INTERFACE: &str = "mi_02&col03";

/// `Connect(AsusMouse|AsusKeyboard|AsusHeadset)` 的输入。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConnectInput<'a> {
    pub kind: PeripheralType,
    /// 设备对象的 `ProductID()`；Omni 键盘返回接收器 PID 0x1ACE。
    pub product_id: u16,
    /// `IsDeviceConnected(peripheral)`：已在任一已连接列表中。
    pub already_connected: bool,
    /// `Connect()` 没有抛出 `IOException`。
    pub connect_ok: bool,
    /// `Connect()` 之后的 `IsDeviceReady`。
    pub ready_after_connect: bool,
    /// 第 N 次 `SynchronizeDevice` 之后的 `IsDeviceReady`；缺项视为仍未就绪。
    pub sync_results: &'a [bool],
    /// `IsKeyboardAuraSync`。
    pub keyboard_aura_sync: bool,
    /// 键盘的 `HasTransientLighting`。
    pub has_transient_lighting: bool,
}

/// 键盘连接后 `Task.Run` 中的后台步骤。上游用空 `catch` 包住整段，
/// 任一步抛异常时其后的步骤不会执行。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BackgroundStep {
    ReadMultiLayout,
    ReadProfile,
    SyncFromLaptopAura,
    ApplyStoredLighting,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConnectStep {
    /// 已连接，直接返回。
    SkipAlreadyConnected,
    Connect,
    /// `Connect()` 抛出 `IOException`：记录日志后返回，不加入列表。
    AbortConnectFailed,
    SleepMs(u64),
    /// 第 `attempt` 次同步（从 1 开始，与日志 "Try N" 一致）。
    SynchronizeDevice {
        attempt: u32,
    },
    /// Omni 键盘经接收器仍未就绪：`Dispose()` 后返回。
    DisposeAndDrop,
    AddToConnected(PeripheralType),
    SubscribeDisconnect,
    SubscribeReadyChanged,
    SubscribeBatteryUpdated,
    SubscribeButtonBindingsChanged,
    /// `DeviceChanged` 有订阅者时触发。
    NotifyDeviceChanged,
    UpdateSettingsView,
    RefreshHotkeys,
    Background(BackgroundStep),
}

/// 复制 `PeripheralsProvider.Connect` 三个重载的步骤顺序。
pub fn connect_plan(input: &ConnectInput<'_>) -> Vec<ConnectStep> {
    if input.already_connected {
        return vec![ConnectStep::SkipAlreadyConnected];
    }
    let mut steps = vec![ConnectStep::Connect];
    if !input.connect_ok {
        steps.push(ConnectStep::AbortConnectFailed);
        return steps;
    }

    // 设备可能需要几毫秒注册全部子设备，所以未就绪时最多再同步 3 次。
    let mut ready = input.ready_after_connect;
    let mut tries = 0;
    while !ready && tries < CONNECT_SYNC_MAX_TRIES {
        steps.push(ConnectStep::SleepMs(CONNECT_SYNC_RETRY_DELAY_MS));
        steps.push(ConnectStep::SynchronizeDevice { attempt: tries + 1 });
        ready = input
            .sync_results
            .get(tries as usize)
            .copied()
            .unwrap_or(false);
        tries += 1;
    }

    match input.kind {
        PeripheralType::Mouse => steps.extend([
            ConnectStep::AddToConnected(PeripheralType::Mouse),
            ConnectStep::SubscribeDisconnect,
            ConnectStep::SubscribeReadyChanged,
            ConnectStep::SubscribeBatteryUpdated,
            ConnectStep::SubscribeButtonBindingsChanged,
            ConnectStep::NotifyDeviceChanged,
            ConnectStep::UpdateSettingsView,
            ConnectStep::RefreshHotkeys,
        ]),
        PeripheralType::Keyboard => {
            // 只有 Omni 接收器上的键盘在重试后仍未就绪时才丢弃；其他键盘照常加入。
            if input.product_id == OMNI_RECEIVER_PRODUCT_ID && !ready {
                steps.push(ConnectStep::DisposeAndDrop);
                return steps;
            }
            steps.extend([
                ConnectStep::AddToConnected(PeripheralType::Keyboard),
                ConnectStep::SubscribeDisconnect,
                ConnectStep::SubscribeReadyChanged,
                ConnectStep::SubscribeBatteryUpdated,
                ConnectStep::NotifyDeviceChanged,
                ConnectStep::UpdateSettingsView,
                ConnectStep::Background(BackgroundStep::ReadMultiLayout),
                ConnectStep::Background(BackgroundStep::ReadProfile),
            ]);
            if input.keyboard_aura_sync {
                steps.push(ConnectStep::Background(BackgroundStep::SyncFromLaptopAura));
            } else if input.has_transient_lighting {
                steps.push(ConnectStep::Background(BackgroundStep::ApplyStoredLighting));
            }
        }
        PeripheralType::Headset => steps.extend([
            ConnectStep::AddToConnected(PeripheralType::Headset),
            ConnectStep::SubscribeDisconnect,
            ConnectStep::SubscribeReadyChanged,
            ConnectStep::SubscribeBatteryUpdated,
            ConnectStep::NotifyDeviceChanged,
            ConnectStep::UpdateSettingsView,
        ]),
    }
    steps
}

/// 复制 `PeripheralReadyChanged`：总是刷新设置页；就绪的瞬态灯效键盘在
/// 键盘 Aura 同步关闭时于后台重新应用已存灯效。
pub fn peripheral_ready_changed_plan(
    sender: PeripheralType,
    is_ready: bool,
    has_transient_lighting: bool,
    keyboard_aura_sync: bool,
) -> Vec<ConnectStep> {
    let mut steps = vec![ConnectStep::UpdateSettingsView];
    if sender == PeripheralType::Keyboard
        && is_ready
        && has_transient_lighting
        && !keyboard_aura_sync
    {
        steps.push(ConnectStep::Background(BackgroundStep::ApplyStoredLighting));
    }
    steps
}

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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OmniStep {
    /// 没有同实例的 col03 通道：直接返回，连接收器也不打开，键盘也不检测。
    SkipNoMouseChannel,
    /// 以 Interruptible、非独占、优先级 10 打开，读写超时均为 2000 ms。
    Open {
        device: usize,
        read_timeout_ms: u64,
        write_timeout_ms: u64,
        priority: u8,
    },
    Write([u8; 4]),
    Read,
    Close(usize),
    /// 读写失败或超时：被空 `catch` 吞掉并返回，已执行的步骤保留。
    AbortOnError,
    SetKeyboardPath {
        model: KeyboardModel,
        device: usize,
    },
    DetectKeyboard(KeyboardModel),
    SetMousePath {
        model: MouseModel,
        device: usize,
    },
    SetBooster(bool),
    DetectMouse(MouseModel),
}

fn omni_open(device: usize) -> OmniStep {
    OmniStep::Open {
        device,
        read_timeout_ms: OMNI_STREAM_TIMEOUT_MS,
        write_timeout_ms: OMNI_STREAM_TIMEOUT_MS,
        priority: OMNI_OPEN_PRIORITY,
    }
}

/// 复制带参 `DedectOmniMouse(omni, device)`。
///
/// `pair_response` 是接收器对 `OMNI_PAIR_QUERY` 的回应，`None` 表示读写失败；
/// `booster_response` 是鼠标通道对 `OMNI_BOOSTER_QUERY` 的回应。上游读入
/// 64 字节零初始化缓冲区，所以短回应的缺失字节按 0 处理。
pub fn omni_pairing_plan(
    devices: &[HidInterfaceObservation],
    pairing: OmniReceiverPairing,
    pair_response: Option<&[u8]>,
    booster_response: Option<&[u8]>,
) -> Vec<OmniStep> {
    let Some(mouse_channel) = pairing.mouse_channel else {
        return vec![OmniStep::SkipNoMouseChannel];
    };
    let mut steps = vec![
        omni_open(pairing.receiver),
        OmniStep::Write(OMNI_PAIR_QUERY),
        OmniStep::Read,
    ];
    let Some(response) = pair_response else {
        steps.extend([OmniStep::Close(pairing.receiver), OmniStep::AbortOnError]);
        return steps;
    };
    let pairs = parse_omni_pairs(response);
    let mouse = first_omni_mouse(&pairs);
    let keyboard = first_omni_keyboard(&pairs);
    steps.push(OmniStep::Close(pairing.receiver));

    // 键盘走接收器的 col02 通道，而不是鼠标使用的 col03。
    if let Some(model) = keyboard
        && let Some(device) = omni_keyboard_channel(devices, pairing.receiver)
    {
        steps.extend([
            OmniStep::SetKeyboardPath { model, device },
            OmniStep::DetectKeyboard(model),
        ]);
    }

    let Some(model) = mouse else {
        return steps;
    };
    steps.extend([
        OmniStep::SetMousePath {
            model,
            device: mouse_channel,
        },
        omni_open(mouse_channel),
        OmniStep::Write(OMNI_BOOSTER_QUERY),
        OmniStep::Read,
    ]);
    let Some(response) = booster_response else {
        steps.extend([OmniStep::Close(mouse_channel), OmniStep::AbortOnError]);
        return steps;
    };
    steps.extend([
        OmniStep::SetBooster(parse_omni_booster(response).unwrap_or(false)),
        OmniStep::DetectMouse(model),
        OmniStep::Close(mouse_channel),
    ]);
    steps
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HotplugStep {
    /// `HidSharp.DeviceList.Local.Changed += Device_Changed`。
    SubscribeDeviceListChanged,
    /// `HidSharp.DeviceList.Local.Changed -= Device_Changed`。
    UnsubscribeDeviceListChanged,
    StartTimer {
        interval_ms: u64,
    },
    StopTimer,
    DetectAllAsusMice,
    DetectAllAsusKeyboards,
    DetectAllAsusHeadsets,
    InitInputDispatcher,
    InitFnLock,
    XgmInit,
}

pub fn register_for_device_events_plan() -> Vec<HotplugStep> {
    vec![HotplugStep::SubscribeDeviceListChanged]
}

pub fn unregister_for_device_events_plan() -> Vec<HotplugStep> {
    vec![HotplugStep::UnsubscribeDeviceListChanged]
}

/// `Device_Changed` 与 `DeviceTimer_Elapsed` 的计时器状态。
///
/// 推断（来自 .NET `System.Timers.Timer.Enabled` 的行为，不在 G-Helper 源码中）：
/// 计时器已启用时再次 `Start()` 不会重置间隔，所以窗口内的后续事件不延长等待，
/// 第一次事件后 1000 ms 触发一次扫描。处理函数先 `Stop()` 再扫描，扫描期间的
/// 新事件会重新启动计时器。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DeviceChangeDebounce {
    pub timer_running: bool,
}

impl DeviceChangeDebounce {
    /// `Device_Changed`：计时器未运行时启动；已运行时不产生步骤。
    pub fn on_device_changed(&mut self) -> Vec<HotplugStep> {
        if self.timer_running {
            return Vec::new();
        }
        self.timer_running = true;
        vec![HotplugStep::StartTimer {
            interval_ms: DEVICE_CHANGE_DEBOUNCE_MS,
        }]
    }

    /// `DeviceTimer_Elapsed`：停止计时器后依次扫描鼠标、键盘、耳机；可拆键盘机型
    /// 重新初始化输入分发器和 FnLock；最后 `XGM.Init()`。
    pub fn on_timer_elapsed(&mut self, detachable_keyboard: bool) -> Vec<HotplugStep> {
        self.timer_running = false;
        let mut steps = vec![
            HotplugStep::StopTimer,
            HotplugStep::DetectAllAsusMice,
            HotplugStep::DetectAllAsusKeyboards,
            HotplugStep::DetectAllAsusHeadsets,
        ];
        if detachable_keyboard {
            steps.extend([HotplugStep::InitInputDispatcher, HotplugStep::InitFnLock]);
        }
        steps.push(HotplugStep::XgmInit);
        steps
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(kind: PeripheralType, sync_results: &[bool]) -> ConnectInput<'_> {
        ConnectInput {
            kind,
            product_id: 0x1234,
            already_connected: false,
            connect_ok: true,
            ready_after_connect: false,
            sync_results,
            keyboard_aura_sync: false,
            has_transient_lighting: false,
        }
    }

    fn retries(count: u32) -> Vec<ConnectStep> {
        (1..=count)
            .flat_map(|attempt| {
                [
                    ConnectStep::SleepMs(250),
                    ConnectStep::SynchronizeDevice { attempt },
                ]
            })
            .collect()
    }

    fn omni(product_id: u16, path: &str) -> HidInterfaceObservation {
        HidInterfaceObservation {
            vendor_id: 0x0b05,
            product_id,
            path: path.to_owned(),
            max_output_report_length: 64,
            usage_pages: Vec::new(),
        }
    }

    fn pair_response(pids: &[u16]) -> Vec<u8> {
        let mut response = vec![0u8; 64];
        for (slot, pid) in pids.iter().enumerate() {
            let offset = 5 + slot * 4;
            response[offset..offset + 2].copy_from_slice(&pid.to_le_bytes());
        }
        response
    }

    #[test]
    fn connect_skips_connected_and_aborts_on_io_error() {
        let mut connected = input(PeripheralType::Mouse, &[]);
        connected.already_connected = true;
        assert_eq!(
            connect_plan(&connected),
            vec![ConnectStep::SkipAlreadyConnected]
        );
        let mut failed = input(PeripheralType::Keyboard, &[]);
        failed.connect_ok = false;
        assert_eq!(
            connect_plan(&failed),
            vec![ConnectStep::Connect, ConnectStep::AbortConnectFailed]
        );
    }

    #[test]
    fn connect_mouse_retries_three_times_then_adds_anyway() {
        let mut expected = vec![ConnectStep::Connect];
        expected.extend(retries(3));
        expected.extend([
            ConnectStep::AddToConnected(PeripheralType::Mouse),
            ConnectStep::SubscribeDisconnect,
            ConnectStep::SubscribeReadyChanged,
            ConnectStep::SubscribeBatteryUpdated,
            ConnectStep::SubscribeButtonBindingsChanged,
            ConnectStep::NotifyDeviceChanged,
            ConnectStep::UpdateSettingsView,
            ConnectStep::RefreshHotkeys,
        ]);
        assert_eq!(
            connect_plan(&input(PeripheralType::Mouse, &[false, false, false])),
            expected
        );
    }

    #[test]
    fn connect_stops_retrying_once_ready() {
        let mut ready_now = input(PeripheralType::Headset, &[]);
        ready_now.ready_after_connect = true;
        assert_eq!(
            connect_plan(&ready_now),
            vec![
                ConnectStep::Connect,
                ConnectStep::AddToConnected(PeripheralType::Headset),
                ConnectStep::SubscribeDisconnect,
                ConnectStep::SubscribeReadyChanged,
                ConnectStep::SubscribeBatteryUpdated,
                ConnectStep::NotifyDeviceChanged,
                ConnectStep::UpdateSettingsView,
            ]
        );
        let steps = connect_plan(&input(PeripheralType::Headset, &[false, true, false]));
        assert_eq!(steps[1..5], retries(2)[..]);
        assert_eq!(
            steps[5],
            ConnectStep::AddToConnected(PeripheralType::Headset)
        );
    }

    #[test]
    fn connect_drops_unready_omni_keyboard_only() {
        let mut omni_keyboard = input(PeripheralType::Keyboard, &[]);
        omni_keyboard.product_id = 0x1ace;
        let mut expected = vec![ConnectStep::Connect];
        expected.extend(retries(3));
        expected.push(ConnectStep::DisposeAndDrop);
        assert_eq!(connect_plan(&omni_keyboard), expected);

        // 非 Omni 键盘未就绪也加入列表。
        let wired = connect_plan(&input(PeripheralType::Keyboard, &[]));
        assert_eq!(
            wired[7],
            ConnectStep::AddToConnected(PeripheralType::Keyboard)
        );
    }

    #[test]
    fn connect_keyboard_runs_background_layout_profile_then_lighting() {
        let mut keyboard = input(PeripheralType::Keyboard, &[true]);
        keyboard.product_id = 0x1ace;
        keyboard.has_transient_lighting = true;
        let mut expected = vec![ConnectStep::Connect];
        expected.extend(retries(1));
        expected.extend([
            ConnectStep::AddToConnected(PeripheralType::Keyboard),
            ConnectStep::SubscribeDisconnect,
            ConnectStep::SubscribeReadyChanged,
            ConnectStep::SubscribeBatteryUpdated,
            ConnectStep::NotifyDeviceChanged,
            ConnectStep::UpdateSettingsView,
            ConnectStep::Background(BackgroundStep::ReadMultiLayout),
            ConnectStep::Background(BackgroundStep::ReadProfile),
            ConnectStep::Background(BackgroundStep::ApplyStoredLighting),
        ]);
        assert_eq!(connect_plan(&keyboard), expected);

        keyboard.keyboard_aura_sync = true;
        assert_eq!(
            connect_plan(&keyboard).last(),
            Some(&ConnectStep::Background(BackgroundStep::SyncFromLaptopAura))
        );

        keyboard.keyboard_aura_sync = false;
        keyboard.has_transient_lighting = false;
        assert_eq!(
            connect_plan(&keyboard).last(),
            Some(&ConnectStep::Background(BackgroundStep::ReadProfile))
        );
    }

    #[test]
    fn ready_changed_reapplies_transient_keyboard_lighting_without_aura_sync() {
        let apply = vec![
            ConnectStep::UpdateSettingsView,
            ConnectStep::Background(BackgroundStep::ApplyStoredLighting),
        ];
        let only_view = vec![ConnectStep::UpdateSettingsView];
        assert_eq!(
            peripheral_ready_changed_plan(PeripheralType::Keyboard, true, true, false),
            apply
        );
        assert_eq!(
            peripheral_ready_changed_plan(PeripheralType::Keyboard, false, true, false),
            only_view
        );
        assert_eq!(
            peripheral_ready_changed_plan(PeripheralType::Keyboard, true, false, false),
            only_view
        );
        assert_eq!(
            peripheral_ready_changed_plan(PeripheralType::Keyboard, true, true, true),
            only_view
        );
        assert_eq!(
            peripheral_ready_changed_plan(PeripheralType::Mouse, true, true, false),
            only_view
        );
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

    #[test]
    fn omni_pairing_plan_detects_keyboard_then_mouse_with_booster() {
        let devices = [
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
        ];
        let pairing = omni_receiver_pairings(&devices)[0];
        let response = pair_response(&[0x1a85, 0x1b65]);
        let mut booster = vec![0u8; 64];
        booster[5] = 0x01;
        let open = |device| OmniStep::Open {
            device,
            read_timeout_ms: 2000,
            write_timeout_ms: 2000,
            priority: 10,
        };
        assert_eq!(
            omni_pairing_plan(&devices, pairing, Some(&response), Some(&booster)),
            vec![
                open(0),
                OmniStep::Write([0x01, 0xa0, 0x00, 0x00]),
                OmniStep::Read,
                OmniStep::Close(0),
                OmniStep::SetKeyboardPath {
                    model: KeyboardModel::AzothOmni,
                    device: 1,
                },
                OmniStep::DetectKeyboard(KeyboardModel::AzothOmni),
                OmniStep::SetMousePath {
                    model: MouseModel::HarpeAceMiniOmni,
                    device: 2,
                },
                open(2),
                OmniStep::Write([0x03, 0x7d, 0x20, 0x02]),
                OmniStep::Read,
                OmniStep::SetBooster(true),
                OmniStep::DetectMouse(MouseModel::HarpeAceMiniOmni),
                OmniStep::Close(2),
            ]
        );
    }

    #[test]
    fn omni_pairing_plan_stops_on_missing_channel_or_errors() {
        let devices = [
            omni(
                0x1ace,
                r"\\?\hid#vid_0b05&pid_1ace&mi_02&col01#7&aaa&0&0000#{x}",
            ),
            omni(
                0x1ace,
                r"\\?\hid#vid_0b05&pid_1ace&mi_02&col03#7&aaa&0&0002#{x}",
            ),
        ];
        let no_mouse_channel = OmniReceiverPairing {
            receiver: 0,
            mouse_channel: None,
        };
        let keyboard_only = pair_response(&[0x1a85]);
        assert_eq!(
            omni_pairing_plan(&devices, no_mouse_channel, Some(&keyboard_only), None),
            vec![OmniStep::SkipNoMouseChannel]
        );

        let pairing = omni_receiver_pairings(&devices)[0];
        assert_eq!(
            omni_pairing_plan(&devices, pairing, None, None)[3..],
            [OmniStep::Close(0), OmniStep::AbortOnError]
        );
        // 键盘已配对但没有 col02 通道：不检测键盘；也没有鼠标，所以读完配对表即结束。
        assert_eq!(
            omni_pairing_plan(&devices, pairing, Some(&keyboard_only), None).last(),
            Some(&OmniStep::Close(0))
        );
        let mouse_only = pair_response(&[0x1b65]);
        let steps = omni_pairing_plan(&devices, pairing, Some(&mouse_only), None);
        assert_eq!(
            steps[steps.len() - 2..],
            [OmniStep::Close(1), OmniStep::AbortOnError]
        );
        let steps = omni_pairing_plan(&devices, pairing, Some(&mouse_only), Some(&[0; 64]));
        assert!(steps.contains(&OmniStep::SetBooster(false)));
    }

    #[test]
    fn device_event_registration_is_symmetric() {
        assert_eq!(
            register_for_device_events_plan(),
            vec![HotplugStep::SubscribeDeviceListChanged]
        );
        assert_eq!(
            unregister_for_device_events_plan(),
            vec![HotplugStep::UnsubscribeDeviceListChanged]
        );
    }

    #[test]
    fn device_change_debounce_starts_once_and_rescans_in_order() {
        let mut debounce = DeviceChangeDebounce::default();
        assert_eq!(
            debounce.on_device_changed(),
            vec![HotplugStep::StartTimer { interval_ms: 1000 }]
        );
        assert_eq!(debounce.on_device_changed(), Vec::new());
        assert_eq!(
            debounce.on_timer_elapsed(false),
            vec![
                HotplugStep::StopTimer,
                HotplugStep::DetectAllAsusMice,
                HotplugStep::DetectAllAsusKeyboards,
                HotplugStep::DetectAllAsusHeadsets,
                HotplugStep::XgmInit,
            ]
        );
        assert_eq!(
            debounce.on_device_changed(),
            vec![HotplugStep::StartTimer { interval_ms: 1000 }]
        );
        assert_eq!(
            debounce.on_timer_elapsed(true),
            vec![
                HotplugStep::StopTimer,
                HotplugStep::DetectAllAsusMice,
                HotplugStep::DetectAllAsusKeyboards,
                HotplugStep::DetectAllAsusHeadsets,
                HotplugStep::InitInputDispatcher,
                HotplugStep::InitFnLock,
                HotplugStep::XgmInit,
            ]
        );
    }
}
