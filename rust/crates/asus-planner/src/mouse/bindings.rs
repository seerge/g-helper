//! AsusMouse.cs、Models/{Chakram,ChakramX,SpathaX,HarpeIIAce}.cs 的绑定报文与槽位映射。

use super::{Mouse, MouseModel::*, ReadRequest, ReadSetting, le_word};

pub const SPEED_SHIFT_CODE: u16 = 0x00fd;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RapidFire {
    pub left: u16,
    pub right: u16,
    pub scroll: u16,
}

impl Default for RapidFire {
    fn default() -> Self {
        Self {
            left: 50,
            right: 0,
            scroll: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BindingLayer {
    Normal,
    SpeedShift,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BindingPlan {
    pub packets: Vec<Vec<u8>>,
    pub cached_normal_action: Option<u16>,
    pub config_update: Option<(String, u16)>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BindingRead {
    pub ready: bool,
    pub slots: [u16; 16],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BindingSlot {
    pub slot: usize,
    pub source: u16,
    pub name: &'static str,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ComboBinding {
    pub code: u16,
    pub label: &'static str,
    pub command: &'static str,
}

impl ComboBinding {
    pub fn config_key(self) -> String {
        format!("mouse_combo_F{}", i32::from(self.code) - 0x68 + 13)
    }
    pub fn resolve(self, configured: Option<&str>) -> &str {
        configured.unwrap_or(self.command)
    }
}

pub fn label_for_binding(code: u16) -> String {
    if code == SPEED_SHIFT_CODE {
        return "Speed Shift".to_owned();
    }
    if let Some(combo) = COMBO_BINDINGS.iter().find(|c| c.code == code) {
        return combo.label.to_owned();
    }
    MOUSE_ACTIONS
        .iter()
        .chain(MULTIMEDIA_ACTIONS)
        .chain(KEYBOARD_ACTIONS)
        .find(|(key, _)| *key == code)
        .map_or_else(
            || format!("Unknown (0x{code:04X})"),
            |(_, label)| (*label).to_owned(),
        )
}

pub fn write_only_binding_key(product_id: u16, slot: usize) -> String {
    format!("mouse_binding_{product_id:04X}_{slot}")
}

pub fn speed_shift_binding_key(product_id: u16, slot: usize) -> String {
    format!("mouse_shift_binding_{product_id:04X}_{slot}")
}

impl Mouse {
    fn chakram_x(self) -> bool {
        matches!(self.model, ChakramX | ChakramXWired)
    }
    fn spatha_x(self) -> bool {
        matches!(self.model, SpathaX | SpathaXWired)
    }

    pub fn button_slots(self) -> &'static [BindingSlot] {
        match self.model {
            Chakram | ChakramWired => CHAKRAM_SLOTS,
            ChakramX | ChakramXWired => CHAKRAM_X_SLOTS,
            SpathaX | SpathaXWired => SPATHA_X_SLOTS,
            _ => DEFAULT_SLOTS,
        }
    }

    pub fn mouse_actions(self) -> &'static [(u16, &'static str)] {
        match self.model {
            Chakram | ChakramWired => CHAKRAM_ACTIONS,
            ChakramX | ChakramXWired => CHAKRAM_X_ACTIONS,
            SpathaX | SpathaXWired => SPATHA_X_ACTIONS,
            HarpeIIAceWireless | HarpeIIExtremeEdition20 => SPEED_SHIFT_ACTIONS,
            _ => MOUSE_ACTIONS,
        }
    }

    pub fn write_only_slots(self) -> &'static [usize] {
        match self.model {
            Chakram | ChakramWired => &[8, 9, 10, 11],
            ChakramX | ChakramXWired => &[6, 7, 8, 9],
            _ => &[],
        }
    }

    pub fn has_speed_shift(self) -> bool {
        matches!(self.model, HarpeIIAceWireless | HarpeIIExtremeEdition20)
    }

    pub fn speed_shift_binding(self, slot: usize, configured: Option<i32>) -> u16 {
        configured.map_or_else(
            || {
                self.button_slots()
                    .iter()
                    .find(|def| def.slot == slot)
                    .map_or(0, |def| def.source)
            },
            |code| code as u16,
        )
    }

    /// 调用方收到有效组 0 才继续请求组 1。
    pub fn next_binding_read(self, group0: Option<&[u8]>) -> Option<ReadRequest> {
        if (self.chakram_x() || self.spatha_x()) && valid_binding_response(group0) {
            self.read_request(ReadSetting::Bindings(1))
        } else {
            None
        }
    }

    pub fn parse_bindings(
        self,
        previous: [u16; 16],
        group0: Option<&[u8]>,
        group1: Option<&[u8]>,
        cached_write_only: &[Option<i32>; 16],
    ) -> BindingRead {
        let mut state = BindingRead {
            ready: false,
            slots: previous,
        };
        let split = self.chakram_x() || self.spatha_x();
        if !self.model.has_button_bindings()
            || !valid_binding_response(group0)
            || (split && !valid_binding_response(group1))
        {
            return state;
        }
        for def in self.button_slots() {
            let slot = def.slot;
            if self.write_only_slots().contains(&slot) {
                state.slots[slot] = cached_write_only[slot].map_or(def.source, |v| v as u16);
                continue;
            }
            let (packet, pos) = if self.chakram_x() {
                if slot < 6 {
                    (group0, if slot < 3 { slot } else { slot + 2 })
                } else {
                    (group1, slot - 8)
                }
            } else if self.spatha_x() && slot >= 8 {
                (group1, slot - 8)
            } else {
                (group0, slot)
            };
            if let Some(code) = packet.and_then(|p| le_word(p, 5 + pos * 2)) {
                state.slots[slot] = code;
            }
        }
        state.ready = true;
        state
    }

    pub fn binding_packet(self, source: u16, action: u16, layer: BindingLayer) -> Vec<u8> {
        let [sl, sh] = source.to_le_bytes();
        let [al, ah] = action.to_le_bytes();
        let sub = match layer {
            BindingLayer::Normal => 0x21,
            BindingLayer::SpeedShift => 0x23,
        };
        vec![self.report_id, 0x51, sub, 0, 0, sl, sh, al, ah]
    }

    pub fn plan_binding(
        self,
        product_id: u16,
        slot: usize,
        action: u16,
        layer: BindingLayer,
        rapid_fire: RapidFire,
    ) -> Option<BindingPlan> {
        if layer == BindingLayer::Normal && !self.model.has_button_bindings() {
            return None;
        }
        let def = self.button_slots().iter().find(|def| def.slot == slot)?;
        let mut packets = vec![self.binding_packet(def.source, action, layer)];
        if layer == BindingLayer::Normal && matches!(action, 0x01c0 | 0x01c1) {
            let mut packet = vec![self.report_id, 0x51, 0x22, 0, 0];
            for delay in [rapid_fire.left, rapid_fire.right, rapid_fire.scroll] {
                packet.extend(delay.to_le_bytes());
            }
            packets.push(packet);
        }
        packets.push(self.save_packet());
        let config_update = if layer == BindingLayer::SpeedShift {
            Some((speed_shift_binding_key(product_id, slot), action))
        } else if self.write_only_slots().contains(&slot) {
            Some((write_only_binding_key(product_id, slot), action))
        } else {
            None
        };
        Some(BindingPlan {
            packets,
            cached_normal_action: (layer == BindingLayer::Normal).then_some(action),
            config_update,
        })
    }

    pub fn plan_binding_reset(self) -> Option<Vec<Vec<u8>>> {
        if !self.model.has_button_bindings() {
            return None;
        }
        let mut packets: Vec<_> = self
            .button_slots()
            .iter()
            .map(|def| self.binding_packet(def.source, def.source, BindingLayer::Normal))
            .collect();
        packets.push(self.save_packet());
        Some(packets)
    }
}

fn valid_binding_response(packet: Option<&[u8]>) -> bool {
    packet.is_some_and(|p| p.len() >= 6 && p.get(1..3) == Some(&[0x12, 5]))
}

pub const MOUSE_ACTIONS: &[(u16, &str)] = &[
    (0x01f0, "Mouse Left"),
    (0x01f1, "Mouse Right"),
    (0x01f2, "Mouse Middle"),
    (0x01e3, "Double Click"),
    (0x01e4, "Mouse Back"),
    (0x01e5, "Mouse Forward"),
    (0x01e6, "DPI Switch"),
    (0x01e7, "Target Focus"),
    (0x01e8, "Scroll Up"),
    (0x01e9, "Scroll Down"),
    (0x01c0, "RapidFire (Toggle)"),
    (0x01c1, "RapidFire (Hold)"),
    (0x0000, "Disabled"),
];

const SPEED_SHIFT_ACTIONS: &[(u16, &str)] = &[
    (0x01f0, "Mouse Left"),
    (0x01f1, "Mouse Right"),
    (0x01f2, "Mouse Middle"),
    (0x01e3, "Double Click"),
    (0x01e4, "Mouse Back"),
    (0x01e5, "Mouse Forward"),
    (0x01e6, "DPI Switch"),
    (0x01e7, "Target Focus"),
    (0x01e8, "Scroll Up"),
    (0x01e9, "Scroll Down"),
    (0x01c0, "RapidFire (Toggle)"),
    (0x01c1, "RapidFire (Hold)"),
    (0x0000, "Disabled"),
    (SPEED_SHIFT_CODE, "Speed Shift"),
];

pub const MULTIMEDIA_ACTIONS: &[(u16, &str)] = &[
    (0x00f6, "Volume Up"),
    (0x00f5, "Volume Down"),
    (0x00f2, "Next Track"),
    (0x00f3, "Previous Track"),
    (0x00f4, "Mute"),
    (0x00f0, "Play/Pause"),
    (0x00f1, "Stop"),
];

pub const KEYBOARD_ACTIONS: &[(u16, &str)] = &[
    (0x0004, "A"),
    (0x0005, "B"),
    (0x0006, "C"),
    (0x0007, "D"),
    (0x0008, "E"),
    (0x0009, "F"),
    (0x000a, "G"),
    (0x000b, "H"),
    (0x000c, "I"),
    (0x000d, "J"),
    (0x000e, "K"),
    (0x000f, "L"),
    (0x0010, "M"),
    (0x0011, "N"),
    (0x0012, "O"),
    (0x0013, "P"),
    (0x0014, "Q"),
    (0x0015, "R"),
    (0x0016, "S"),
    (0x0017, "T"),
    (0x0018, "U"),
    (0x0019, "V"),
    (0x001a, "W"),
    (0x001b, "X"),
    (0x001c, "Y"),
    (0x001d, "Z"),
    (0x001e, "1"),
    (0x001f, "2"),
    (0x0020, "3"),
    (0x0021, "4"),
    (0x0022, "5"),
    (0x0023, "6"),
    (0x0024, "7"),
    (0x0025, "8"),
    (0x0026, "9"),
    (0x0027, "0"),
    (0x0028, "Enter"),
    (0x0029, "Escape"),
    (0x002a, "Backspace"),
    (0x002b, "Tab"),
    (0x002c, "Space"),
    (0x002d, "-"),
    (0x002e, "="),
    (0x002f, "["),
    (0x0030, "]"),
    (0x0033, ";"),
    (0x0034, "'"),
    (0x0036, ","),
    (0x0037, "."),
    (0x0038, "/"),
    (0x003a, "F1"),
    (0x003b, "F2"),
    (0x003c, "F3"),
    (0x003d, "F4"),
    (0x003e, "F5"),
    (0x003f, "F6"),
    (0x0040, "F7"),
    (0x0041, "F8"),
    (0x0042, "F9"),
    (0x0043, "F10"),
    (0x0044, "F11"),
    (0x0045, "F12"),
    (0x0068, "F13"),
    (0x0069, "F14"),
    (0x006a, "F15"),
    (0x006b, "F16"),
    (0x006c, "F17"),
    (0x006d, "F18"),
    (0x006e, "F19"),
    (0x006f, "F20"),
    (0x0070, "F21"),
    (0x0071, "F22"),
    (0x0072, "F23"),
    (0x0073, "F24"),
    (0x0046, "Print Screen"),
    (0x0049, "Insert"),
    (0x004a, "Home"),
    (0x004b, "Page Up"),
    (0x004c, "Delete"),
    (0x004d, "End"),
    (0x004e, "Page Down"),
    (0x004f, "Right"),
    (0x0050, "Left"),
    (0x0051, "Down"),
    (0x0052, "Up"),
    (0x0059, "Num 1"),
    (0x005a, "Num 2"),
    (0x005b, "Num 3"),
    (0x005c, "Num 4"),
    (0x005d, "Num 5"),
    (0x005e, "Num 6"),
    (0x005f, "Num 7"),
    (0x0060, "Num 8"),
    (0x0061, "Num 9"),
    (0x0062, "Num 0"),
    (0x0063, "Num ."),
    (0x00e0, "Left Ctrl"),
    (0x00e1, "Left Shift"),
    (0x00e2, "Left Alt"),
    (0x00e3, "Left Win"),
    (0x00e4, "Right Ctrl"),
    (0x00e5, "Right Shift"),
    (0x00e6, "Right Alt"),
    (0x00e7, "Right Win"),
];

pub const CHAKRAM_ACTIONS: &[(u16, &str)] = &[
    (0x01f0, "Mouse Left"),
    (0x01f1, "Mouse Right"),
    (0x01f2, "Mouse Middle"),
    (0x01e3, "Double Click"),
    (0x01e4, "Mouse Back"),
    (0x01e5, "Mouse Forward"),
    (0x01e6, "DPI Switch"),
    (0x01e7, "Target Focus"),
    (0x01e8, "Scroll Up"),
    (0x01e9, "Scroll Down"),
    (0x01c0, "RapidFire (Toggle)"),
    (0x01c1, "RapidFire (Hold)"),
    (0x01d0, "Joystick Up"),
    (0x01d1, "Joystick Down"),
    (0x01d2, "Joystick Fwd"),
    (0x01d3, "Joystick Back"),
    (0x01d7, "Joystick -Y"),
    (0x01d8, "Joystick +Y"),
    (0x01da, "Joystick -X"),
    (0x01db, "Joystick +X"),
    (0x0000, "Disabled"),
];

pub const CHAKRAM_X_ACTIONS: &[(u16, &str)] = &[
    (0x01f0, "Mouse Left"),
    (0x01f1, "Mouse Right"),
    (0x01f2, "Mouse Middle"),
    (0x01e3, "Double Click"),
    (0x01e4, "Back (L)"),
    (0x01e5, "Forward (L)"),
    (0x01e1, "Back (R)"),
    (0x01e2, "Forward (R)"),
    (0x01e6, "DPI Switch"),
    (0x01e7, "Target Focus"),
    (0x01e8, "Scroll Up"),
    (0x01e9, "Scroll Down"),
    (0x01ea, "Side Button A"),
    (0x01eb, "Side Button B"),
    (0x01ec, "Side Button C"),
    (0x01ed, "Side Button D"),
    (0x01ee, "Side Button E"),
    (0x01ef, "Side Button F"),
    (0x01d0, "Joystick Up"),
    (0x01d1, "Joystick Down"),
    (0x01d2, "Joystick Fwd"),
    (0x01d3, "Joystick Back"),
    (0x01d7, "Joystick -Y"),
    (0x01d8, "Joystick +Y"),
    (0x01da, "Joystick -X"),
    (0x01db, "Joystick +X"),
    (0x0000, "Disabled"),
];

pub const SPATHA_X_ACTIONS: &[(u16, &str)] = &[
    (0x01f0, "Mouse Left"),
    (0x01f1, "Mouse Right"),
    (0x01f2, "Mouse Middle"),
    (0x01e3, "Double Click"),
    (0x01e4, "Back"),
    (0x01e5, "Forward"),
    (0x01e6, "DPI Switch"),
    (0x01e7, "Target Focus"),
    (0x01e8, "Scroll Up"),
    (0x01e9, "Scroll Down"),
    (0x01ea, "Side Button 1"),
    (0x01eb, "Side Button 2"),
    (0x01ec, "Side Button 3"),
    (0x01ed, "Side Button 4"),
    (0x01ee, "Side Button 5"),
    (0x01ef, "Side Button 6"),
    (0x01c0, "RapidFire (Toggle)"),
    (0x01c1, "RapidFire (Hold)"),
    (0x0000, "Disabled"),
];

const DEFAULT_SLOTS: &[BindingSlot] = &[
    BindingSlot {
        slot: 0,
        source: 0x01f0,
        name: "Left Click",
    },
    BindingSlot {
        slot: 1,
        source: 0x01f1,
        name: "Right Click",
    },
    BindingSlot {
        slot: 2,
        source: 0x01f2,
        name: "Scroll Click",
    },
    BindingSlot {
        slot: 3,
        source: 0x01e4,
        name: "Side Back",
    },
    BindingSlot {
        slot: 4,
        source: 0x01e5,
        name: "Side Forward",
    },
    BindingSlot {
        slot: 5,
        source: 0x01e6,
        name: "DPI Button",
    },
    BindingSlot {
        slot: 6,
        source: 0x01e8,
        name: "Scroll Up",
    },
    BindingSlot {
        slot: 7,
        source: 0x01e9,
        name: "Scroll Down",
    },
];

const CHAKRAM_SLOTS: &[BindingSlot] = &[
    BindingSlot {
        slot: 0,
        source: 0x01f0,
        name: "Left Click",
    },
    BindingSlot {
        slot: 1,
        source: 0x01f1,
        name: "Right Click",
    },
    BindingSlot {
        slot: 2,
        source: 0x01f2,
        name: "Scroll Click",
    },
    BindingSlot {
        slot: 3,
        source: 0x01e4,
        name: "Side Back",
    },
    BindingSlot {
        slot: 4,
        source: 0x01e5,
        name: "Side Forward",
    },
    BindingSlot {
        slot: 5,
        source: 0x01e6,
        name: "DPI Button",
    },
    BindingSlot {
        slot: 6,
        source: 0x01e8,
        name: "Scroll Up",
    },
    BindingSlot {
        slot: 7,
        source: 0x01e9,
        name: "Scroll Down",
    },
    BindingSlot {
        slot: 8,
        source: 0x01d0,
        name: "Joystick Up",
    },
    BindingSlot {
        slot: 9,
        source: 0x01d1,
        name: "Joystick Down",
    },
    BindingSlot {
        slot: 10,
        source: 0x01d2,
        name: "Joystick Fwd",
    },
    BindingSlot {
        slot: 11,
        source: 0x01d3,
        name: "Joystick Back",
    },
];

const CHAKRAM_X_SLOTS: &[BindingSlot] = &[
    BindingSlot {
        slot: 0,
        source: 0x01f0,
        name: "Left Click",
    },
    BindingSlot {
        slot: 1,
        source: 0x01f1,
        name: "Right Click",
    },
    BindingSlot {
        slot: 2,
        source: 0x01f2,
        name: "Scroll Click",
    },
    BindingSlot {
        slot: 3,
        source: 0x01e6,
        name: "DPI Button",
    },
    BindingSlot {
        slot: 4,
        source: 0x01e8,
        name: "Scroll Up",
    },
    BindingSlot {
        slot: 5,
        source: 0x01e9,
        name: "Scroll Down",
    },
    BindingSlot {
        slot: 6,
        source: 0x01d0,
        name: "Joystick Up",
    },
    BindingSlot {
        slot: 7,
        source: 0x01d1,
        name: "Joystick Down",
    },
    BindingSlot {
        slot: 8,
        source: 0x01d2,
        name: "Joystick Fwd",
    },
    BindingSlot {
        slot: 9,
        source: 0x01d3,
        name: "Joystick Back",
    },
    BindingSlot {
        slot: 10,
        source: 0x01ea,
        name: "Side Button A",
    },
    BindingSlot {
        slot: 11,
        source: 0x01eb,
        name: "Side Button B",
    },
    BindingSlot {
        slot: 12,
        source: 0x01ec,
        name: "Side Button C",
    },
    BindingSlot {
        slot: 13,
        source: 0x01ed,
        name: "Side Button D",
    },
];

const SPATHA_X_SLOTS: &[BindingSlot] = &[
    BindingSlot {
        slot: 0,
        source: 0x01f0,
        name: "Left Click",
    },
    BindingSlot {
        slot: 1,
        source: 0x01f1,
        name: "Right Click",
    },
    BindingSlot {
        slot: 2,
        source: 0x01f2,
        name: "Scroll Click",
    },
    BindingSlot {
        slot: 3,
        source: 0x01e4,
        name: "Side Back",
    },
    BindingSlot {
        slot: 4,
        source: 0x01e5,
        name: "Side Forward",
    },
    BindingSlot {
        slot: 5,
        source: 0x01e6,
        name: "DPI Button",
    },
    BindingSlot {
        slot: 6,
        source: 0x01e8,
        name: "Scroll Up",
    },
    BindingSlot {
        slot: 7,
        source: 0x01e9,
        name: "Scroll Down",
    },
    BindingSlot {
        slot: 8,
        source: 0x01ea,
        name: "Side Button 1",
    },
    BindingSlot {
        slot: 9,
        source: 0x01eb,
        name: "Side Button 2",
    },
    BindingSlot {
        slot: 10,
        source: 0x01ec,
        name: "Side Button 3",
    },
    BindingSlot {
        slot: 11,
        source: 0x01ed,
        name: "Side Button 4",
    },
    BindingSlot {
        slot: 12,
        source: 0x01ee,
        name: "Side Button 5",
    },
    BindingSlot {
        slot: 13,
        source: 0x01ef,
        name: "Side Button 6",
    },
];

pub const COMBO_BINDINGS: &[ComboBinding] = &[
    ComboBinding {
        code: 0x0068,
        label: "Alt + Tab",
        command: "0xA4 0x09",
    },
    ComboBinding {
        code: 0x0069,
        label: "Alt + F4",
        command: "0xA4 0x73",
    },
    ComboBinding {
        code: 0x006a,
        label: "Win + D",
        command: "0x5B 0x44",
    },
    ComboBinding {
        code: 0x006b,
        label: "Win + E",
        command: "0x5B 0x45",
    },
    ComboBinding {
        code: 0x006c,
        label: "Win + L",
        command: "0x5B 0x4C",
    },
    ComboBinding {
        code: 0x006d,
        label: "Win + Tab",
        command: "0x5B 0x09",
    },
    ComboBinding {
        code: 0x006e,
        label: "Win + V",
        command: "0x5B 0x56",
    },
    ComboBinding {
        code: 0x006f,
        label: "Copy",
        command: "0xA2 0x43",
    },
    ComboBinding {
        code: 0x0070,
        label: "Paste",
        command: "0xA2 0x56",
    },
    ComboBinding {
        code: 0x0071,
        label: "Undo",
        command: "0xA2 0x5A",
    },
    ComboBinding {
        code: 0x0072,
        label: "Task Manager",
        command: "0xA2 0xA0 0x1B",
    },
    ComboBinding {
        code: 0x0073,
        label: "Minimize All",
        command: "0x5B 0x4D",
    },
];
