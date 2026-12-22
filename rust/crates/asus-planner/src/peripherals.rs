//! `PeripheralsProvider.cs` 的纯发现、配对和刷新策略。
//!
//! HID 枚举、设备连接、线程、事件、配置存储和实际读写仍由调用方负责。
//! 这里只返回型号、配对表和下一步判断所需的数据。

use crate::headset::Headset;
use crate::keyboard::{Keyboard, KeyboardModel};
use crate::mouse::MouseModel;

pub const ASUS_VENDOR_ID: u16 = 0x0b05;
pub const OMNI_RECEIVER_PRODUCT_ID: u16 = 0x1ace;
pub const BATTERY_REFRESH_INTERVAL_MS: u64 = 20_000;
pub const OMNI_PAIR_QUERY: [u8; 4] = [0x01, 0xa0, 0x00, 0x00];
pub const OMNI_BOOSTER_QUERY: [u8; 4] = [0x03, 0x7d, 0x20, 0x02];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PeripheralType {
    Mouse,
    Keyboard,
    Headset,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OmniPeripheral {
    Mouse(MouseModel),
    Keyboard(KeyboardModel),
    Unknown(u16),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OmniPair {
    pub response_offset: usize,
    pub product_id: u16,
    pub peripheral: OmniPeripheral,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PeripheralCounts {
    pub mice: usize,
    pub keyboards: usize,
    pub headsets: usize,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct HidInventoryCounts {
    pub keyboards: usize,
    pub headsets: usize,
    pub mice: usize,
    pub other: usize,
}

/// Classifies already enumerated ASUS HID product IDs without opening a
/// device or sending a report.
pub fn classify_hid_product_ids(product_ids: &[u16]) -> HidInventoryCounts {
    let mut counts = HidInventoryCounts::default();
    for product_id in product_ids {
        if !Keyboard::models_for_product_id(*product_id).is_empty() {
            counts.keyboards += 1;
        } else if Headset::model_for_product_id(*product_id).is_some() {
            counts.headsets += 1;
        } else if !MouseModel::models_for_product_id(*product_id).is_empty() {
            counts.mice += 1;
        } else {
            counts.other += 1;
        }
    }
    counts
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuraSyncStep {
    StreamMouseColor,
    StreamKeyboardColor,
    SyncMiceWithKeyboardAura,
    SyncHeadsetsWithAura,
    SyncKeyboardsWithAura,
    RestoreKeyboardLighting,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AuraSyncOptions {
    pub mouse_sync: bool,
    pub keyboard_sync: bool,
    pub headset_sync: bool,
}

/// Describes the source-gated peripheral synchronization calls.
pub fn aura_sync_plan(options: AuraSyncOptions) -> Vec<AuraSyncStep> {
    let mut steps = Vec::new();
    if options.mouse_sync {
        steps.push(AuraSyncStep::StreamMouseColor);
        steps.push(AuraSyncStep::SyncMiceWithKeyboardAura);
    }
    if options.keyboard_sync {
        steps.push(AuraSyncStep::StreamKeyboardColor);
        steps.push(AuraSyncStep::SyncKeyboardsWithAura);
    } else {
        steps.push(AuraSyncStep::RestoreKeyboardLighting);
    }
    if options.headset_sync {
        steps.push(AuraSyncStep::SyncHeadsetsWithAura);
    }
    steps
}

/// `PeripheralsProvider.RestoreKeyboardLighting`：开启键盘 Aura 同步时什么都不做；
/// 否则只对类型恰好是 `StrixScopeII`（不含子类）且 `HasTransientLighting`
/// （`StoredMode == Direct`）的已连接键盘调用 `ApplyStoredLighting`。返回键盘下标。
pub fn restore_keyboard_lighting_targets(
    keyboard_aura_sync: bool,
    keyboards: &[(KeyboardModel, bool)],
) -> Vec<usize> {
    if keyboard_aura_sync {
        return Vec::new();
    }
    keyboards
        .iter()
        .enumerate()
        .filter(|(_, (model, transient))| *model == KeyboardModel::StrixScopeIi && *transient)
        .map(|(index, _)| index)
        .collect()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BatteryRefreshStep {
    Synchronize { index: usize },
    ReadBattery { index: usize },
}

/// Preserves the 20-second gate and per-device ready-state branch used by
/// `RefreshBatteryForAllDevices`.
pub fn battery_refresh_plan(
    force: bool,
    now_ms: u64,
    last_refresh_ms: u64,
    ready: &[bool],
) -> Vec<BatteryRefreshStep> {
    if !battery_refresh_due(force, now_ms, last_refresh_ms) {
        return Vec::new();
    }
    ready
        .iter()
        .enumerate()
        .map(|(index, is_ready)| {
            if *is_ready {
                BatteryRefreshStep::ReadBattery { index }
            } else {
                BatteryRefreshStep::Synchronize { index }
            }
        })
        .collect()
}

impl PeripheralCounts {
    pub const fn any_connected(self) -> bool {
        self.mice > 0 || self.keyboards > 0 || self.headsets > 0
    }

    pub const fn is_connected(self, kind: PeripheralType) -> bool {
        match kind {
            PeripheralType::Mouse => self.mice > 0,
            PeripheralType::Keyboard => self.keyboards > 0,
            PeripheralType::Headset => self.headsets > 0,
        }
    }
}

/// 复制 C# `KeyboardTestPid` 的十六进制和十进制回退顺序。
pub fn parse_keyboard_test_pid(value: Option<&str>) -> Option<i32> {
    let value = value?.trim();
    if let Some(hex) = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
    {
        i32::from_str_radix(hex, 16).ok()
    } else {
        value.parse().ok()
    }
}

/// 复制 `OmniInstance`。设备路径格式不完整时保留原路径。
pub fn omni_instance(device_path: &str) -> &str {
    let component = device_path.split('#').nth(2).unwrap_or(device_path);
    match component.rfind('&') {
        Some(index) if index > 0 => &component[..index],
        _ => component,
    }
}

/// 从 Omni 接收器返回的 4 字节槽位中读取配对产品 ID。
///
/// 上游从偏移 5 开始，每 4 字节读取一个小端 PID，遇到零立即停止。
pub fn parse_omni_pairs(response: &[u8]) -> Vec<OmniPair> {
    let mut pairs = Vec::new();
    let mut offset = 5;
    while offset + 3 < response.len() {
        let product_id = u16::from_le_bytes([response[offset], response[offset + 1]]);
        if product_id == 0 {
            break;
        }
        let peripheral = resolve_omni_product(product_id);
        pairs.push(OmniPair {
            response_offset: offset,
            product_id,
            peripheral,
        });
        offset += 4;
    }
    pairs
}

pub fn first_omni_mouse(pairs: &[OmniPair]) -> Option<MouseModel> {
    pairs.iter().find_map(|pair| match pair.peripheral {
        OmniPeripheral::Mouse(model) => Some(model),
        OmniPeripheral::Keyboard(_) | OmniPeripheral::Unknown(_) => None,
    })
}

pub fn first_omni_keyboard(pairs: &[OmniPair]) -> Option<KeyboardModel> {
    pairs.iter().find_map(|pair| match pair.peripheral {
        OmniPeripheral::Keyboard(model) => Some(model),
        OmniPeripheral::Mouse(_) | OmniPeripheral::Unknown(_) => None,
    })
}

pub fn parse_omni_booster(response: &[u8]) -> Option<bool> {
    response.get(5).map(|value| *value == 0x01)
}

pub fn resolve_omni_mouse(product_id: u16) -> Option<MouseModel> {
    match product_id {
        0x1b65 => Some(MouseModel::HarpeAceMiniOmni),
        0x1c0e => Some(MouseModel::KerisIIOriginOmni),
        0x1d4e => Some(MouseModel::KerisIIOriginKjpOmni),
        0x1a94 => Some(MouseModel::HarpeAceAimLabEditionOmni),
        0x1ad7 => Some(MouseModel::StrixImpactIIIWirelessOmni),
        0x1a72 => Some(MouseModel::GladiusIIIAimpointOmni),
        0x1a68 | 0x1a6a => Some(MouseModel::KerisWirelessAimpointOmni),
        0x1b1a | 0x1b18 => Some(MouseModel::KerisAceIIOmni),
        0x1b68 | 0x1b69 => Some(MouseModel::HarpeAceExtremeOmni),
        _ => None,
    }
}

pub fn resolve_omni_keyboard(product_id: u16) -> Option<KeyboardModel> {
    match product_id {
        0x1a85 => Some(KeyboardModel::AzothOmni),
        0x1b42 => Some(KeyboardModel::AzothExtremeOmni),
        0x1cf1 => Some(KeyboardModel::AzothExtremeSeOmni),
        0x1ab0 => Some(KeyboardModel::StrixScope96WirelessOmni),
        0x1b7a => Some(KeyboardModel::StrixScope96RxWirelessOmni),
        0x1b06 => Some(KeyboardModel::FalchionRxLowProfileOmni),
        _ => None,
    }
}

pub fn resolve_omni_product(product_id: u16) -> OmniPeripheral {
    resolve_omni_mouse(product_id)
        .map(OmniPeripheral::Mouse)
        .or_else(|| resolve_omni_keyboard(product_id).map(OmniPeripheral::Keyboard))
        .unwrap_or(OmniPeripheral::Unknown(product_id))
}

/// `0x1AD0` 的两个上游型号共用 PID，以产品字符串区分 Extreme 版本。
pub fn resolve_harpe_ii_variant(product_name: &str) -> MouseModel {
    if product_name.to_ascii_uppercase().contains("EXTREME") {
        MouseModel::HarpeIIExtremeEdition20
    } else {
        MouseModel::HarpeIIAceWireless
    }
}

pub const fn battery_refresh_due(force: bool, now_ms: u64, last_refresh_ms: u64) -> bool {
    force || now_ms.abs_diff(last_refresh_ms) >= BATTERY_REFRESH_INTERVAL_MS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restore_keyboard_lighting_only_exact_strix_scope_ii_with_direct_mode() {
        let keyboards = [
            (KeyboardModel::StrixScopeIi, true),
            (KeyboardModel::StrixScopeIiRx, true),
            (KeyboardModel::StrixScopeIi, false),
            (KeyboardModel::Azoth, true),
            (KeyboardModel::StrixScopeIi, true),
        ];
        assert_eq!(restore_keyboard_lighting_targets(false, &keyboards), [0, 4]);
        assert!(restore_keyboard_lighting_targets(true, &keyboards).is_empty());
    }

    #[test]
    fn parses_keyboard_test_pid_in_hex_or_decimal() {
        assert_eq!(parse_keyboard_test_pid(Some(" 0x1ACE ")), Some(0x1ace));
        assert_eq!(parse_keyboard_test_pid(Some("6863")), Some(6863));
        assert_eq!(parse_keyboard_test_pid(Some("invalid")), None);
        assert_eq!(parse_keyboard_test_pid(None), None);
    }

    #[test]
    fn preserves_omni_instance_without_interface_suffix() {
        assert_eq!(
            omni_instance("\\\\?\\hid#vid_0b05&pid_1ace#7&abc&mi_02&col01"),
            "7&abc&mi_02"
        );
        assert_eq!(omni_instance("short"), "short");
        assert_eq!(omni_instance("a#b#c"), "c");
    }

    #[test]
    fn decodes_omni_pairs_until_zero_slot() {
        let response = [0, 0, 0, 0, 0, 0x65, 0x1b, 0, 0, 0x42, 0x1b, 0, 0, 0, 0];
        assert_eq!(
            parse_omni_pairs(&response),
            vec![
                OmniPair {
                    response_offset: 5,
                    product_id: 0x1b65,
                    peripheral: OmniPeripheral::Mouse(MouseModel::HarpeAceMiniOmni),
                },
                OmniPair {
                    response_offset: 9,
                    product_id: 0x1b42,
                    peripheral: OmniPeripheral::Keyboard(KeyboardModel::AzothExtremeOmni),
                }
            ]
        );
        assert_eq!(
            first_omni_mouse(&parse_omni_pairs(&response)),
            Some(MouseModel::HarpeAceMiniOmni)
        );
        assert_eq!(
            first_omni_keyboard(&parse_omni_pairs(&response)),
            Some(KeyboardModel::AzothExtremeOmni)
        );
    }

    #[test]
    fn preserves_omni_probe_packets_and_booster_response_offset() {
        assert_eq!(OMNI_PAIR_QUERY, [0x01, 0xa0, 0, 0]);
        assert_eq!(OMNI_BOOSTER_QUERY, [0x03, 0x7d, 0x20, 0x02]);
        assert_eq!(parse_omni_booster(&[0; 5]), None);
        assert_eq!(parse_omni_booster(&[0, 0, 0, 0, 0, 1]), Some(true));
        assert_eq!(parse_omni_booster(&[0, 0, 0, 0, 0, 2]), Some(false));
    }

    #[test]
    fn keeps_unknown_omni_product_ids_for_diagnostics() {
        assert_eq!(
            resolve_omni_product(0x1234),
            OmniPeripheral::Unknown(0x1234)
        );
    }

    #[test]
    fn matches_harpe_ii_product_name_rule() {
        assert_eq!(
            resolve_harpe_ii_variant("ROG Harpe II Extreme"),
            MouseModel::HarpeIIExtremeEdition20
        );
        assert_eq!(
            resolve_harpe_ii_variant("ROG Harpe II Ace"),
            MouseModel::HarpeIIAceWireless
        );
    }

    #[test]
    fn refreshes_battery_only_after_twenty_seconds_unless_forced() {
        assert!(!battery_refresh_due(false, 20_000, 1));
        assert!(battery_refresh_due(false, 20_001, 1));
        assert!(battery_refresh_due(true, 2, 2));
    }

    #[test]
    fn reports_peripheral_presence_by_type() {
        let counts = PeripheralCounts {
            mice: 1,
            keyboards: 0,
            headsets: 2,
        };
        assert!(counts.any_connected());
        assert!(counts.is_connected(PeripheralType::Mouse));
        assert!(!counts.is_connected(PeripheralType::Keyboard));
        assert!(counts.is_connected(PeripheralType::Headset));
    }

    #[test]
    fn classifies_asus_hid_product_ids_without_opening_devices() {
        assert_eq!(
            classify_hid_product_ids(&[0x196b, 0x1965, 0x1a1a, 0x1234]),
            HidInventoryCounts {
                keyboards: 1,
                headsets: 1,
                mice: 1,
                other: 1,
            }
        );
        // 0x1ACE 同时是键盘和鼠标 OMNI 接收器，按键盘优先计数，保持原有分类不变。
        assert_eq!(classify_hid_product_ids(&[0x1ace]).keyboards, 1);
    }

    #[test]
    fn aura_sync_plan_keeps_source_gates_and_restore_fallback() {
        assert_eq!(
            aura_sync_plan(AuraSyncOptions {
                mouse_sync: true,
                keyboard_sync: false,
                headset_sync: true,
            }),
            vec![
                AuraSyncStep::StreamMouseColor,
                AuraSyncStep::SyncMiceWithKeyboardAura,
                AuraSyncStep::RestoreKeyboardLighting,
                AuraSyncStep::SyncHeadsetsWithAura,
            ]
        );
        assert_eq!(
            aura_sync_plan(AuraSyncOptions {
                mouse_sync: false,
                keyboard_sync: true,
                headset_sync: false,
            }),
            vec![
                AuraSyncStep::StreamKeyboardColor,
                AuraSyncStep::SyncKeyboardsWithAura,
            ]
        );
    }

    #[test]
    fn battery_refresh_plan_keeps_interval_gate_and_ready_branch() {
        assert_eq!(
            battery_refresh_plan(false, 20_001, 1, &[false, true]),
            vec![
                BatteryRefreshStep::Synchronize { index: 0 },
                BatteryRefreshStep::ReadBattery { index: 1 },
            ]
        );
        assert!(battery_refresh_plan(false, 20_000, 1, &[true]).is_empty());
        assert_eq!(
            battery_refresh_plan(true, 2, 2, &[true, false]),
            vec![
                BatteryRefreshStep::ReadBattery { index: 0 },
                BatteryRefreshStep::Synchronize { index: 1 },
            ]
        );
    }
}
