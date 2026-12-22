//! AllyControl.cs: binding constants, BindingGroups, DecodeBinding, BindZone,
//! and SetTurbo. BindingGroups contributes protocol codes in source order.
//! Display labels are omitted.

use super::{ALLY_COMMAND, ControllerConfig, ControllerMode, INPUT_ID};

pub const BIND_A: &str = "01-01";
pub const BIND_B: &str = "01-02";
pub const BIND_X: &str = "01-03";
pub const BIND_Y: &str = "01-04";
pub const BIND_LB: &str = "01-05";
pub const BIND_RB: &str = "01-06";
pub const BIND_LS: &str = "01-07";
pub const BIND_RS: &str = "01-08";
pub const BIND_DU: &str = "01-09";
pub const BIND_DD: &str = "01-0A";
pub const BIND_DL: &str = "01-0B";
pub const BIND_DR: &str = "01-0C";
pub const BIND_VB: &str = "01-11";
pub const BIND_MB: &str = "01-12";
pub const BIND_M1: &str = "02-8F";
pub const BIND_M2: &str = "02-8E";
pub const BIND_LT: &str = "01-0D";
pub const BIND_RT: &str = "01-0E";
pub const BIND_XB: &str = "01-13";
pub const BIND_MOUSE_L: &str = "03-01";
pub const BIND_MOUSE_R: &str = "03-02";
pub const BIND_KBU: &str = "02-98";
pub const BIND_KBD: &str = "02-99";
pub const BIND_KBL: &str = "02-9A";
pub const BIND_KBR: &str = "02-9B";
pub const BIND_TAB: &str = "02-0D";
pub const BIND_ENTER: &str = "02-5A";
pub const BIND_BACK: &str = "02-66";
pub const BIND_ESC: &str = "02-76";
pub const BIND_PG_U: &str = "02-96";
pub const BIND_PG_D: &str = "02-97";
pub const BIND_SHIFT: &str = "02-88";
pub const BIND_CTRL: &str = "02-8C";
pub const BIND_ALT: &str = "02-8A";
pub const BIND_WIN: &str = "02-82";
pub const BIND_TASK_MANAGER: &str = "04-03-8C-88-76";
pub const BIND_CLOSE_WINDOW: &str = "04-02-8A-0C";
pub const BIND_BRIGHTNESS_DOWN: &str = "04-04-8C-88-8A-05";
pub const BIND_BRIGHTNESS_UP: &str = "04-04-8C-88-8A-06";
pub const BIND_XGM: &str = "04-04-8C-88-8A-04";
pub const BIND_TOGGLE_MODE: &str = "04-04-8C-88-8A-0C";
pub const BIND_TOGGLE_FPSLIMIT: &str = "04-04-8C-88-8A-01";
pub const BIND_TOGGLE_TOUCH_SCREEN: &str = "04-04-8C-88-8A-0B";
pub const BIND_AMD_OVERLAY: &str = "04-03-8C-88-44";
pub const BIND_OVERLAY: &str = "04-04-8C-88-8A-44";
pub const BIND_SHIFT_TAB: &str = "04-02-88-0D";
pub const BIND_ALT_TAB: &str = "04-02-8A-0D";
pub const BIND_WIN_TAB: &str = "04-02-82-0D";
pub const BIND_VOL_UP: &str = "05-03";
pub const BIND_VOL_DOWN: &str = "05-02";
pub const BIND_PRINT_SCRN: &str = "02-C3";
pub const BIND_PAUSE: &str = "02-91";
pub const BIND_WIN_P: &str = "04-02-82-4D";
pub const BIND_WIN_H: &str = "04-02-82-33";
pub const BIND_SCREENSHOT: &str = "04-03-82-88-1B";
pub const BIND_SHOW_DESKTOP: &str = "04-02-82-23";
pub const BIND_SHOW_KEYBOARD: &str = "05-19";

pub const BINDING_GROUP_CODES: &[&[&str]] = &[
    // Default and disabled
    &["", "00-00"],
    // Controller
    &[
        BIND_A, BIND_B, BIND_X, BIND_Y, BIND_LT, BIND_RT, BIND_LB, BIND_RB, BIND_LS, BIND_RS,
        BIND_DU, BIND_DD, BIND_DL, BIND_DR, BIND_VB, BIND_MB, BIND_XB, BIND_M1, BIND_M2,
    ],
    // Mouse
    &[BIND_MOUSE_L, BIND_MOUSE_R, "03-03", "03-04", "03-05"],
    // System
    &[
        BIND_TOGGLE_MODE,
        BIND_TOGGLE_FPSLIMIT,
        BIND_TOGGLE_TOUCH_SCREEN,
        BIND_VOL_UP,
        BIND_VOL_DOWN,
        BIND_BRIGHTNESS_UP,
        BIND_BRIGHTNESS_DOWN,
        BIND_SHOW_KEYBOARD,
        BIND_SHOW_DESKTOP,
        BIND_SCREENSHOT,
        BIND_OVERLAY,
        BIND_AMD_OVERLAY,
        BIND_TASK_MANAGER,
        BIND_CLOSE_WINDOW,
        BIND_SHIFT_TAB,
        BIND_ALT_TAB,
        BIND_WIN_TAB,
        BIND_XGM,
        BIND_WIN_P,
        "05-1E",
        "05-01",
    ],
    // Modifiers
    &[
        BIND_ESC,
        BIND_BACK,
        BIND_TAB,
        BIND_ENTER,
        BIND_SHIFT,
        BIND_ALT,
        BIND_CTRL,
        BIND_WIN,
        "02-89",
        "02-8B",
        "02-8D",
        "02-84",
        "02-58",
        "02-29",
        BIND_PRINT_SCRN,
        BIND_PAUSE,
        "02-7E",
    ],
    // Navigation
    &[
        BIND_PG_U, BIND_PG_D, BIND_KBU, BIND_KBD, BIND_KBL, BIND_KBR, "02-C2", "02-C0", "02-94",
        "02-95",
    ],
    // Function Keys
    &[
        "02-05", "02-06", "02-04", "02-0C", "02-03", "02-0B", "02-80", "02-0A", "02-01", "02-09",
        "02-78", "02-07",
    ],
    // Keyboard
    &[
        "02-0E", "02-16", "02-1E", "02-26", "02-25", "02-2E", "02-36", "02-3D", "02-3E", "02-46",
        "02-45", "02-4E", "02-55", "02-15", "02-1D", "02-24", "02-2D", "02-2C", "02-35", "02-3C",
        "02-44", "02-4D", "02-54", "02-5B", "02-5D", "02-1C", "02-1B", "02-23", "02-2B", "02-34",
        "02-33", "02-3B", "02-42", "02-4B", "02-4C", "02-52", "02-22", "02-1A", "02-21", "02-2A",
        "02-32", "02-31", "02-3A", "02-41", "02-49",
    ],
    // Numpad
    &[
        "02-77", "02-90", "02-7C", "02-7B", "02-79", "02-81", "02-71", "02-70", "02-69", "02-72",
        "02-7A", "02-6B", "02-73", "02-74", "02-6C", "02-75", "02-7D",
    ],
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum BindingZone {
    DPadUpDown = 1,
    DPadLeftRight = 2,
    StickClick = 3,
    Bumper = 4,
    AB = 5,
    XY = 6,
    ViewMenu = 7,
    M1M2 = 8,
    Trigger = 9,
}

impl BindingZone {
    const NUMERIC_ORDER: [Self; 9] = [
        Self::DPadUpDown,
        Self::DPadLeftRight,
        Self::StickClick,
        Self::Bumper,
        Self::AB,
        Self::XY,
        Self::ViewMenu,
        Self::M1M2,
        Self::Trigger,
    ];

    pub const APPLY_ORDER: [Self; 9] = [
        Self::M1M2,
        Self::DPadUpDown,
        Self::DPadLeftRight,
        Self::StickClick,
        Self::Bumper,
        Self::AB,
        Self::XY,
        Self::ViewMenu,
        Self::Trigger,
    ];

    fn buttons(self) -> [ButtonDefaults; 2] {
        match self {
            Self::DPadUpDown => [
                ButtonDefaults::new("du", BIND_DU, BIND_KBU, Some(BIND_SHOW_KEYBOARD)),
                ButtonDefaults::new("dd", BIND_DD, BIND_KBD, Some(BIND_SHOW_DESKTOP)),
            ],
            Self::DPadLeftRight => [
                ButtonDefaults::new("dl", BIND_DL, BIND_KBL, Some(BIND_BRIGHTNESS_DOWN)),
                ButtonDefaults::new("dr", BIND_DR, BIND_KBR, Some(BIND_BRIGHTNESS_UP)),
            ],
            Self::StickClick => [
                ButtonDefaults::new("ls", BIND_LS, BIND_SHIFT, None),
                ButtonDefaults::new("rs", BIND_RS, BIND_MOUSE_L, Some(BIND_TOGGLE_MODE)),
            ],
            Self::Bumper => [
                ButtonDefaults::new("lb", BIND_LB, BIND_TAB, None),
                ButtonDefaults::new("rb", BIND_RB, BIND_MOUSE_L, None),
            ],
            Self::AB => [
                ButtonDefaults::new("a", BIND_A, BIND_ENTER, None),
                ButtonDefaults::new("b", BIND_B, BIND_ESC, None),
            ],
            Self::XY => [
                ButtonDefaults::new("x", BIND_X, BIND_PG_D, Some(BIND_SCREENSHOT)),
                ButtonDefaults::new("y", BIND_Y, BIND_PG_U, Some(BIND_OVERLAY)),
            ],
            Self::ViewMenu => [
                ButtonDefaults::new("vb", BIND_VB, BIND_VB, None),
                ButtonDefaults::new("mb", BIND_MB, BIND_MB, None),
            ],
            Self::M1M2 => [
                ButtonDefaults::new("m2", BIND_M2, BIND_M2, Some(BIND_M2)),
                ButtonDefaults::new("m1", BIND_M1, BIND_M1, Some(BIND_M1)),
            ],
            Self::Trigger => [
                ButtonDefaults::new("lt", BIND_LT, BIND_SHIFT_TAB, None),
                ButtonDefaults::new("rt", BIND_RT, BIND_MOUSE_R, None),
            ],
        }
    }
}

struct ButtonDefaults {
    suffix: &'static str,
    controller: &'static str,
    desktop: &'static str,
    secondary: Option<&'static str>,
}

impl ButtonDefaults {
    const fn new(
        suffix: &'static str,
        controller: &'static str,
        desktop: &'static str,
        secondary: Option<&'static str>,
    ) -> Self {
        Self {
            suffix,
            controller,
            desktop,
            secondary,
        }
    }

    fn lookup<'a>(
        &self,
        mode: ControllerMode,
        config: &ControllerConfig<'a>,
    ) -> [Option<&'a str>; 2] {
        let primary = if mode == ControllerMode::MOUSE {
            self.desktop
        } else {
            self.controller
        };
        [
            config
                .bindings
                .get(format!("bind_{}", self.suffix).as_str())
                .copied()
                .unwrap_or(Some(primary)),
            config
                .bindings
                .get(format!("bind2_{}", self.suffix).as_str())
                .copied()
                .unwrap_or(self.secondary),
        ]
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BindingLayoutError {
    MissingSecondByte,
    ChordTooLong,
}

fn hex_byte(token: &str) -> Option<u8> {
    let token = token.strip_prefix('+').unwrap_or(token);
    let token = token
        .strip_prefix("0x")
        .or_else(|| token.strip_prefix("0X"))
        .unwrap_or(token);
    if token.is_empty() || !token.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    u8::from_str_radix(token, 16).ok()
}

/// Invalid hexadecimal, null, and empty all produce the upstream two zero
/// bytes. Layout errors happen after successful conversion, outside its catch.
pub fn decode_binding(binding: Option<&str>) -> Result<Vec<u8>, BindingLayoutError> {
    let Some(bytes) = binding
        .filter(|binding| !binding.is_empty())
        .and_then(|binding| binding.split('-').map(hex_byte).collect::<Option<Vec<_>>>())
    else {
        return Ok(vec![0; 2]);
    };

    let (kind, payload) = bytes
        .split_first()
        .expect("split yields at least one token");
    let mut code = vec![0; 10];
    code[0] = *kind;
    if *kind == 4 {
        if payload.len() > 5 {
            return Err(BindingLayoutError::ChordTooLong);
        }
        code[5..5 + payload.len()].copy_from_slice(payload);
    } else {
        let offset = match kind {
            2 => 2,
            3 => 4,
            5 => 3,
            _ => 1,
        };
        code[offset] = *payload
            .first()
            .ok_or(BindingLayoutError::MissingSecondByte)?;
    }
    Ok(code)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BindingSlot {
    LeftPrimary,
    LeftSecondary,
    RightPrimary,
    RightSecondary,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ZoneBindingError {
    pub zone: BindingZone,
    pub slot: BindingSlot,
    pub error: BindingLayoutError,
}

pub fn binding_report(
    zone: BindingZone,
    mode: ControllerMode,
    config: &ControllerConfig<'_>,
) -> Result<Option<[u8; 50]>, ZoneBindingError> {
    let [left, right] = zone.buttons();
    let [left_primary, left_secondary] = left.lookup(mode, config);
    let [right_primary, right_secondary] = right.lookup(mode, config);
    if left_primary == Some("") && right_primary == Some("") {
        return Ok(None);
    }

    let mut report = [0; 50];
    report[..5].copy_from_slice(&[INPUT_ID, ALLY_COMMAND, 2, zone as u8, 0x2c]);
    for (slot, offset, binding) in [
        (BindingSlot::LeftPrimary, 5, left_primary),
        (BindingSlot::LeftSecondary, 16, left_secondary),
        (BindingSlot::RightPrimary, 27, right_primary),
        (BindingSlot::RightSecondary, 38, right_secondary),
    ] {
        let decoded =
            decode_binding(binding).map_err(|error| ZoneBindingError { zone, slot, error })?;
        report[offset..offset + decoded.len()].copy_from_slice(&decoded);
    }
    Ok(Some(report))
}

pub fn turbo_report(config: &ControllerConfig<'_>) -> [u8; 64] {
    let mut report = [0; 64];
    report[..4].copy_from_slice(&[INPUT_ID, ALLY_COMMAND, 0x0f, 0x20]);
    for zone in BindingZone::NUMERIC_ORDER {
        let offset = 4 + (zone as usize - 1) * 4;
        for (index, button) in zone.buttons().iter().enumerate() {
            let suffix = button.suffix;
            report[offset + index * 2] = (config.integer(&format!("turbo_{suffix}"), 0) / 50) as u8;
            report[offset + index * 2 + 1] =
                (config.integer(&format!("turbo2_{suffix}"), 0) / 50) as u8;
        }
    }
    report
}
