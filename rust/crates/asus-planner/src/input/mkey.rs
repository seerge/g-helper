//! `app/Input/MKeyControl.cs` 的 Probe、MapSlots、FindDevice、Apply 和 Reset。
//! 传入的发送结果用于选择后续报文，实际发送和设备缓存由外部负责。

use super::hid::AURA_ID;

pub const PROBE_REQUEST: [u8; 4] = [AURA_ID, 0x9f, 2, 0];
pub const PROBE_TRIES: usize = 10;
pub const PROBE_DELAY_MS: u32 = 20;
pub const PREFERRED_USAGE: u32 = 0xff310079;
pub const CARRIER_EVENT: i32 = 181;
const CARRIER_OPCODE: u8 = 21;

const ACTIONS: [&str; 22] = [
    "micmute_hw",
    "volume_down",
    "volume_up",
    "rog",
    "mute",
    "backlight_down",
    "backlight_up",
    "aura_previous",
    "aura_next",
    "media_previous",
    "media_next",
    "play",
    "media_stop",
    "performance",
    "brightness_down",
    "brightness_up",
    "display_mode",
    "touchpad",
    "sleep",
    "airplane",
    "calculator",
    "screen_off",
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Slot {
    M1,
    M2,
    M3,
    M4,
    M5,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Binding {
    None,
    Hardware,
    Carrier,
}

pub fn carrier_slot(event: i32, m5: Binding) -> Option<Slot> {
    (event == CARRIER_EVENT && m5 == Binding::Carrier).then_some(Slot::M5)
}

pub fn select_device(usages: &[&[u32]]) -> Option<usize> {
    usages
        .iter()
        .position(|u| u.contains(&PREFERRED_USAGE))
        .or_else(|| (!usages.is_empty()).then_some(0))
}

pub fn skip(z13: bool, ally: bool, vivo_zen_pro: bool, no_mkeys: bool, arcnm: bool) -> bool {
    z13 || ally || vivo_zen_pro || no_mkeys || arcnm
}

pub fn probe_defaults(response: &[u8]) -> Option<&[u8]> {
    if !matches!(response, [_, 0x9f, 2, _, 1..=8, ..]) {
        return None;
    }
    response.get(5..5 + usize::from(response[4]))
}

pub fn first_probe_defaults<'a>(responses: &'a [&[u8]]) -> Option<&'a [u8]> {
    responses
        .iter()
        .take(PROBE_TRIES)
        .find_map(|response| probe_defaults(response))
}

pub fn slots(count: u8) -> Vec<(Slot, u8)> {
    let mut result: Vec<_> = [Slot::M1, Slot::M2, Slot::M3]
        .into_iter()
        .zip(0..count)
        .collect();
    if count >= 5 {
        result.push((Slot::M5, count - 2));
    }
    if count > 3 {
        result.push((Slot::M4, count - 1));
    }
    result
}

pub fn set_opcode(key: u8, opcode: u8) -> [u8; 6] {
    [AURA_ID, 0x9f, 3, 1, key, opcode]
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Attempt {
    pub report: [u8; 6],
    pub on_success: Binding,
}

pub fn reset(defaults: &[u8]) -> Vec<[u8; 6]> {
    slots(defaults.len() as u8)
        .into_iter()
        .map(|(_, key)| set_opcode(key, defaults[usize::from(key)]))
        .collect()
}

/// `MKeyControl.Reset`：`Skip` 或不支持时不发送；否则逐槽写回默认操作码，
/// 调用方随后清空已记录的绑定（`bindings.Clear()`）。
pub fn reset_reports(skip: bool, supported: bool, defaults: &[u8]) -> Option<Vec<[u8; 6]>> {
    (!skip && supported).then(|| reset(defaults))
}

/// Follow the attempts until one succeeds. A final failure leaves Binding::None.
pub fn apply(
    slot: Slot,
    action: Option<&str>,
    defaults: &[u8],
    m3: Option<&str>,
    m4: Option<&str>,
) -> Vec<Attempt> {
    let slots = slots(defaults.len() as u8);
    let default = |slot| {
        slots
            .iter()
            .find(|(name, _)| *name == slot)
            .map(|(_, key)| (*key, defaults[usize::from(*key)]))
    };
    let Some((key, fallback)) = default(slot) else {
        return Vec::new();
    };
    let mut attempts = Vec::new();
    let mut append = |opcode, on_success| {
        attempts.push(Attempt {
            report: set_opcode(key, opcode),
            on_success,
        })
    };
    let action = action.unwrap_or_default();
    let hardware = match action {
        "ghelper" if m4.unwrap_or_default().is_empty() => {
            default(Slot::M4).map(|(_, opcode)| opcode)
        }
        "micmute" if m3.unwrap_or_default().is_empty() => {
            default(Slot::M3).map(|(_, opcode)| opcode)
        }
        _ => ACTIONS
            .iter()
            .position(|&name| name == action)
            .map(|index| index as u8 + 1),
    };
    if let Some(opcode) = hardware {
        append(opcode, Binding::Hardware);
    }
    if !action.is_empty() && slot == Slot::M5 {
        append(CARRIER_OPCODE, Binding::Carrier);
    }
    append(fallback, Binding::None);
    attempts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_validates_count_and_maps_physical_keys() {
        assert_eq!(
            probe_defaults(&[0x5d, 0x9f, 2, 0, 5, 2, 3, 1, 0, 4]),
            Some(&[2, 3, 1, 0, 4][..])
        );
        assert_eq!(
            probe_defaults(&[0x5d, 0x9f, 2, 0, 9, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
            None
        );
        assert_eq!(probe_defaults(&[0x5d, 0x9f, 2, 0, 2, 3]), None);
        assert_eq!(
            slots(5),
            [
                (Slot::M1, 0),
                (Slot::M2, 1),
                (Slot::M3, 2),
                (Slot::M5, 3),
                (Slot::M4, 4)
            ]
        );
        assert_eq!(
            slots(4),
            [(Slot::M1, 0), (Slot::M2, 1), (Slot::M3, 2), (Slot::M4, 3)]
        );
        assert_eq!(select_device(&[&[4], &[0xff310079]]), Some(1));
        assert_eq!(select_device(&[&[], &[4]]), Some(0));
    }

    #[test]
    fn reset_writes_default_opcode_per_slot_unless_skipped() {
        let defaults = [2, 3, 1, 7, 4];
        let expected = vec![
            [AURA_ID, 0x9f, 3, 1, 0, 2],
            [AURA_ID, 0x9f, 3, 1, 1, 3],
            [AURA_ID, 0x9f, 3, 1, 2, 1],
            [AURA_ID, 0x9f, 3, 1, 3, 7],
            [AURA_ID, 0x9f, 3, 1, 4, 4],
        ];
        assert_eq!(reset(&defaults), expected);
        assert_eq!(reset_reports(false, true, &defaults), Some(expected));
        assert_eq!(reset_reports(true, true, &defaults), None);
        assert_eq!(reset_reports(false, false, &defaults), None);
        assert_eq!(reset(&[2, 3, 1]).len(), 3);
    }

    #[test]
    fn bindings_try_hardware_then_carrier_then_default() {
        let defaults = [2, 3, 1, 7, 4];
        assert_eq!(
            apply(Slot::M5, Some("ghelper"), &defaults, None, None),
            [
                Attempt {
                    report: [0x5d, 0x9f, 3, 1, 3, 4],
                    on_success: Binding::Hardware
                },
                Attempt {
                    report: [0x5d, 0x9f, 3, 1, 3, 21],
                    on_success: Binding::Carrier
                },
                Attempt {
                    report: [0x5d, 0x9f, 3, 1, 3, 7],
                    on_success: Binding::None
                },
            ]
        );
        assert_eq!(
            apply(
                Slot::M5,
                Some("ghelper"),
                &defaults,
                None,
                Some("volume_up")
            )
            .len(),
            2
        );
        assert_eq!(
            apply(Slot::M5, None, &defaults, None, None),
            [Attempt {
                report: [0x5d, 0x9f, 3, 1, 3, 7],
                on_success: Binding::None
            },]
        );
        assert_eq!(
            apply(Slot::M1, Some("micmute"), &defaults, None, None)[0].report,
            [0x5d, 0x9f, 3, 1, 0, 1]
        );
        assert_eq!(carrier_slot(181, Binding::Hardware), None);
        assert_eq!(carrier_slot(181, Binding::Carrier), Some(Slot::M5));
    }
}
