//! Pure report and capability planning from Peripherals/Keyboard/AsusKeyboard.cs.
//! HID discovery, transport, timers and configuration storage remain outside this module.

#[cfg(test)]
mod gap_tests;
pub(crate) mod layout_data;
mod plans;

pub use plans::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KeyboardModel {
    Azoth,
    AzothExtreme,
    AzothExtremeSe,
    AzothWireless,
    AzothX,
    AzothXWireless,
    AzothOmni,
    AzothExtremeOmni,
    AzothExtremeSeOmni,
    ClaymoreIi,
    Falchion,
    FalchionWireless,
    FalchionRx,
    FalchionAceHfx,
    FalchionAce75He,
    FalchionAce,
    FalchionRxLowProfileOmni,
    StrixFlare,
    StrixFlareCod,
    StrixFlarePnk,
    StrixFlareIi,
    StrixFlareIiAnimate,
    StrixScopeIi,
    StrixScopeIiRx,
    StrixScope96Wireless,
    StrixScope96RxWireless,
    StrixScope96WirelessOmni,
    StrixScope96RxWirelessOmni,
    StrixScopeRx,
    StrixScopeRxEva,
    StrixScopeRxEva02,
    StrixScopeRxTklWireless,
    StrixScopeRxTklWired,
    TufK1,
    TufK3,
    TufK3GenIi,
    TufK3GenIiMiku,
    TufK3GenIiMikuTg,
    Tx98,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KeyboardLightingMode {
    Static = 0,
    Breathing = 1,
    ColorCycle = 2,
    Reactive = 3,
    Wave = 4,
    Ripple = 5,
    StarryNight = 6,
    Quicksand = 7,
    Current = 8,
    RainDrop = 9,
    Direct = 15,
}

impl KeyboardLightingMode {
    /// 等价于 `Enum.IsDefined(typeof(KeyboardLightingMode), value)` 后的强制转换。
    pub fn from_byte(value: u8) -> Option<Self> {
        Some(match value {
            0 => Self::Static,
            1 => Self::Breathing,
            2 => Self::ColorCycle,
            3 => Self::Reactive,
            4 => Self::Wave,
            5 => Self::Ripple,
            6 => Self::StarryNight,
            7 => Self::Quicksand,
            8 => Self::Current,
            9 => Self::RainDrop,
            15 => Self::Direct,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuraSpeed {
    Slow,
    Normal,
    Fast,
}

impl AuraSpeed {
    /// `(AuraSpeed)AppConfig.Get(...)` 的效果：各 AuraSpeedByte 实现都只判断 Slow(0)
    /// 和 Fast(2)，其余任何整数（含缺省 -1）都落到 Normal 分支。
    pub fn from_config(value: i32) -> Self {
        match value {
            0 => Self::Slow,
            2 => Self::Fast,
            _ => Self::Normal,
        }
    }

    pub fn config_value(self) -> i32 {
        match self {
            Self::Slow => 0,
            Self::Normal => 1,
            Self::Fast => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const BLACK: Self = Self { r: 0, g: 0, b: 0 };
    /// `Color.Red.ToArgb()` 对应的颜色。
    pub const RED: Self = Self { r: 255, g: 0, b: 0 };

    /// `Color.FromArgb(int)`：取 R/G/B 字节，忽略 alpha。
    pub fn from_argb(argb: i32) -> Self {
        let argb = argb as u32;
        Self {
            r: (argb >> 16) as u8,
            g: (argb >> 8) as u8,
            b: argb as u8,
        }
    }

    /// `Color.ToArgb()`：不透明颜色的 alpha 为 0xFF。
    pub fn to_argb(self) -> i32 {
        (0xff00_0000u32 | u32::from(self.r) << 16 | u32::from(self.g) << 8 | u32::from(self.b))
            as i32
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Keyboard {
    pub model: KeyboardModel,
    pub report_id: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KeyboardResponseKind {
    Matched,
    Error,
    Other,
    Truncated,
}

pub fn classify_response(request: &[u8], response: &[u8]) -> KeyboardResponseKind {
    let (Some(expected), Some(actual)) = (request.get(1..3), response.get(1..3)) else {
        return KeyboardResponseKind::Truncated;
    };
    if actual == [0xff, 0xaa] {
        KeyboardResponseKind::Error
    } else if actual == expected {
        KeyboardResponseKind::Matched
    } else {
        KeyboardResponseKind::Other
    }
}

impl Keyboard {
    pub fn new(model: KeyboardModel) -> Self {
        let report_id = match model {
            KeyboardModel::AzothOmni
            | KeyboardModel::AzothExtremeOmni
            | KeyboardModel::AzothExtremeSeOmni
            | KeyboardModel::FalchionRxLowProfileOmni
            | KeyboardModel::StrixScope96WirelessOmni
            | KeyboardModel::StrixScope96RxWirelessOmni => 2,
            _ => 0,
        };
        Self { model, report_id }
    }

    pub fn vendor_id(self) -> u16 {
        0x0b05
    }

    pub fn product_id(self) -> u16 {
        match self.model {
            KeyboardModel::Azoth => 0x1a83,
            KeyboardModel::AzothExtreme => 0x1b3f,
            KeyboardModel::AzothExtremeSe => 0x1cef,
            KeyboardModel::AzothWireless => 0x1a85,
            KeyboardModel::AzothX => 0x1c24,
            KeyboardModel::AzothXWireless => 0x1c25,
            KeyboardModel::AzothOmni
            | KeyboardModel::AzothExtremeOmni
            | KeyboardModel::AzothExtremeSeOmni => 0x1ace,
            KeyboardModel::ClaymoreIi => 0x196b,
            KeyboardModel::Falchion => 0x193c,
            KeyboardModel::FalchionWireless => 0x193e,
            KeyboardModel::FalchionRx => 0x1b04,
            KeyboardModel::FalchionAceHfx => 0x1b7e,
            KeyboardModel::FalchionAce75He => 0x1c7d,
            KeyboardModel::FalchionAce => 0x1a64,
            KeyboardModel::FalchionRxLowProfileOmni => 0x1ace,
            KeyboardModel::StrixFlare => 0x1875,
            KeyboardModel::StrixFlareCod => 0x18af,
            KeyboardModel::StrixFlarePnk => 0x18cf,
            KeyboardModel::StrixFlareIi => 0x19fe,
            KeyboardModel::StrixFlareIiAnimate => 0x19fc,
            KeyboardModel::StrixScopeIi => 0x1ab3,
            KeyboardModel::StrixScopeIiRx => 0x1ab5,
            KeyboardModel::StrixScope96Wireless => 0x1aae,
            KeyboardModel::StrixScope96RxWireless => 0x1b78,
            KeyboardModel::StrixScope96WirelessOmni | KeyboardModel::StrixScope96RxWirelessOmni => {
                0x1ace
            }
            KeyboardModel::StrixScopeRx => 0x1951,
            KeyboardModel::StrixScopeRxEva => 0x1a55,
            KeyboardModel::StrixScopeRxEva02 => 0x1b12,
            KeyboardModel::StrixScopeRxTklWireless => 0x1a07,
            KeyboardModel::StrixScopeRxTklWired => 0x1a05,
            KeyboardModel::TufK1 => 0x1945,
            KeyboardModel::TufK3 => 0x194b,
            KeyboardModel::TufK3GenIi => 0x1b30,
            KeyboardModel::TufK3GenIiMiku => 0x1c60,
            KeyboardModel::TufK3GenIiMikuTg => 0x1c5e,
            KeyboardModel::Tx98 => 0x1b3a,
        }
    }

    /// 构造器传给基类的 `path`；None 时按报告长度和用途页挑选接口。
    pub fn endpoint(self) -> Option<&'static str> {
        match self.model {
            KeyboardModel::Azoth
            | KeyboardModel::AzothExtreme
            | KeyboardModel::AzothExtremeSe
            | KeyboardModel::AzothWireless
            | KeyboardModel::AzothX
            | KeyboardModel::AzothXWireless
            | KeyboardModel::Falchion
            | KeyboardModel::FalchionWireless
            | KeyboardModel::StrixFlareIi
            | KeyboardModel::StrixFlareIiAnimate
            | KeyboardModel::StrixScopeIi
            | KeyboardModel::StrixScopeIiRx
            | KeyboardModel::StrixScope96Wireless
            | KeyboardModel::StrixScope96RxWireless
            | KeyboardModel::TufK3
            | KeyboardModel::TufK3GenIi
            | KeyboardModel::TufK3GenIiMiku
            | KeyboardModel::TufK3GenIiMikuTg
            | KeyboardModel::Tx98 => Some("mi_01"),
            KeyboardModel::TufK1 => Some("mi_02"),
            KeyboardModel::AzothOmni
            | KeyboardModel::AzothExtremeOmni
            | KeyboardModel::AzothExtremeSeOmni
            | KeyboardModel::FalchionRxLowProfileOmni
            | KeyboardModel::StrixScope96WirelessOmni
            | KeyboardModel::StrixScope96RxWirelessOmni => Some("mi_02&col02"),
            KeyboardModel::ClaymoreIi
            | KeyboardModel::FalchionRx
            | KeyboardModel::FalchionAceHfx
            | KeyboardModel::FalchionAce75He
            | KeyboardModel::FalchionAce
            | KeyboardModel::StrixFlare
            | KeyboardModel::StrixFlareCod
            | KeyboardModel::StrixFlarePnk
            | KeyboardModel::StrixScopeRx
            | KeyboardModel::StrixScopeRxEva
            | KeyboardModel::StrixScopeRxEva02
            | KeyboardModel::StrixScopeRxTklWireless
            | KeyboardModel::StrixScopeRxTklWired => None,
        }
    }

    /// Return every keyboard model sharing a product ID. OMNI receivers use
    /// one PID for several physical models, so the caller must use the device
    /// name or report probe to choose among those candidates.
    pub fn models_for_product_id(product_id: u16) -> Vec<KeyboardModel> {
        ALL_KEYBOARD_MODELS
            .into_iter()
            .filter(|model| Keyboard::new(*model).product_id() == product_id)
            .collect()
    }

    pub fn display_name(self) -> &'static str {
        match self.model {
            KeyboardModel::Azoth => "ROG Azoth",
            KeyboardModel::AzothExtreme => "ROG Azoth Extreme",
            KeyboardModel::AzothExtremeSe => "ROG Azoth Extreme SE",
            KeyboardModel::AzothWireless => "ROG Azoth (Wireless)",
            KeyboardModel::AzothX => "ROG Azoth X",
            KeyboardModel::AzothXWireless => "ROG Azoth X (Wireless)",
            KeyboardModel::AzothOmni => "ROG Azoth (OMNI)",
            KeyboardModel::AzothExtremeOmni => "ROG Azoth Extreme (OMNI)",
            KeyboardModel::AzothExtremeSeOmni => "ROG Azoth Extreme SE (OMNI)",
            KeyboardModel::ClaymoreIi => "ROG Claymore II",
            KeyboardModel::Falchion => "ROG Falchion",
            KeyboardModel::FalchionWireless => "ROG Falchion (Wireless)",
            KeyboardModel::FalchionRx => "ROG Falchion RX",
            KeyboardModel::FalchionAceHfx => "ROG Falchion Ace HFX",
            KeyboardModel::FalchionAce75He => "ROG Falchion Ace 75 HE",
            KeyboardModel::FalchionAce => "ROG Falchion Ace",
            KeyboardModel::FalchionRxLowProfileOmni => "ROG Falchion RX LP (OMNI)",
            KeyboardModel::StrixFlare => "ROG Strix Flare",
            KeyboardModel::StrixFlareCod => "ROG Strix Flare COD",
            KeyboardModel::StrixFlarePnk => "ROG Strix Flare PNK LTD",
            KeyboardModel::StrixFlareIi => "ROG Strix Flare II",
            KeyboardModel::StrixFlareIiAnimate => "ROG Strix Flare II Animate",
            KeyboardModel::StrixScopeIi => "ROG Strix Scope II",
            KeyboardModel::StrixScopeIiRx => "ROG Strix Scope II RX",
            KeyboardModel::StrixScope96Wireless => "ROG Strix Scope II 96",
            KeyboardModel::StrixScope96RxWireless => "ROG Strix Scope II 96 RX",
            KeyboardModel::StrixScope96WirelessOmni => "ROG Strix Scope II 96 (OMNI)",
            KeyboardModel::StrixScope96RxWirelessOmni => "ROG Strix Scope II 96 RX (OMNI)",
            KeyboardModel::StrixScopeRx => "ROG Strix Scope RX",
            KeyboardModel::StrixScopeRxEva => "ROG Strix Scope RX EVA Edition",
            KeyboardModel::StrixScopeRxEva02 => "ROG Strix Scope RX EVA-02 Edition",
            KeyboardModel::StrixScopeRxTklWireless | KeyboardModel::StrixScopeRxTklWired => {
                "ROG Strix Scope RX TKL"
            }
            KeyboardModel::TufK1 => "TUF GAMING K1",
            KeyboardModel::TufK3 => "TUF GAMING K3",
            KeyboardModel::TufK3GenIi => "TUF GAMING K3 (Gen II)",
            KeyboardModel::TufK3GenIiMiku | KeyboardModel::TufK3GenIiMikuTg => {
                "TUF GAMING K3 (Gen II) Miku Edition"
            }
            KeyboardModel::Tx98 => "ASUS TX 98",
        }
    }

    /// C# `LayoutName()`；基类返回 "StrixScopeII"，TUFK1 没有覆盖因此也用它。
    pub fn layout_name(self, is_iso: bool) -> &'static str {
        let (ansi, iso) = match self.model {
            KeyboardModel::Azoth
            | KeyboardModel::AzothExtreme
            | KeyboardModel::AzothExtremeSe
            | KeyboardModel::AzothWireless
            | KeyboardModel::AzothX
            | KeyboardModel::AzothXWireless
            | KeyboardModel::AzothOmni
            | KeyboardModel::AzothExtremeOmni
            | KeyboardModel::AzothExtremeSeOmni => ("Azoth", "AzothISO"),
            KeyboardModel::ClaymoreIi => ("ClaymoreNoNumpad", "ClaymoreNoNumpadISO"),
            KeyboardModel::Falchion
            | KeyboardModel::FalchionWireless
            | KeyboardModel::FalchionAce => ("Falchion", "FalchionISO"),
            KeyboardModel::FalchionRx
            | KeyboardModel::FalchionAceHfx
            | KeyboardModel::FalchionRxLowProfileOmni => ("FalchionRX", "FalchionRXISO"),
            KeyboardModel::FalchionAce75He => ("FalchionAce75", "FalchionAce75ISO"),
            KeyboardModel::StrixFlare
            | KeyboardModel::StrixFlareCod
            | KeyboardModel::StrixFlarePnk => ("TUFK7", "TUFK7ISO"),
            KeyboardModel::StrixFlareIi | KeyboardModel::StrixFlareIiAnimate => {
                ("StrixFlareII", "StrixFlareIIISO")
            }
            KeyboardModel::StrixScopeIi | KeyboardModel::StrixScopeIiRx => {
                ("StrixScopeII", "StrixScopeIIISO")
            }
            KeyboardModel::StrixScope96Wireless | KeyboardModel::StrixScope96WirelessOmni => {
                ("StrixScopeII96", "StrixScopeII96ISO")
            }
            KeyboardModel::StrixScope96RxWireless | KeyboardModel::StrixScope96RxWirelessOmni => {
                ("StrixScopeII96Rx", "StrixScopeII96RxISO")
            }
            KeyboardModel::StrixScopeRxTklWireless | KeyboardModel::StrixScopeRxTklWired => {
                ("StrixScopeRXTKL", "StrixScopeRXTKLISO")
            }
            KeyboardModel::StrixScopeRx
            | KeyboardModel::StrixScopeRxEva
            | KeyboardModel::StrixScopeRxEva02 => ("StrixFlareII", "StrixFlareIIISO"),
            KeyboardModel::TufK1 => ("StrixScopeII", "StrixScopeII"),
            KeyboardModel::TufK3 => ("TUFK7", "TUFK7ISO"),
            KeyboardModel::TufK3GenIi
            | KeyboardModel::TufK3GenIiMiku
            | KeyboardModel::TufK3GenIiMikuTg
            | KeyboardModel::Tx98 => ("TUFK3GenII", "TUFK3GenIIISO"),
        };
        if is_iso { iso } else { ansi }
    }

    pub fn packet_size(self) -> usize {
        if matches!(
            self.model,
            KeyboardModel::AzothOmni
                | KeyboardModel::AzothExtremeOmni
                | KeyboardModel::AzothExtremeSeOmni
                | KeyboardModel::FalchionRxLowProfileOmni
                | KeyboardModel::StrixScope96WirelessOmni
                | KeyboardModel::StrixScope96RxWirelessOmni
        ) {
            64
        } else {
            65
        }
    }

    pub fn has_battery(self) -> bool {
        matches!(
            self.model,
            KeyboardModel::Azoth
                | KeyboardModel::AzothExtreme
                | KeyboardModel::AzothExtremeSe
                | KeyboardModel::AzothWireless
                | KeyboardModel::AzothX
                | KeyboardModel::AzothXWireless
                | KeyboardModel::AzothOmni
                | KeyboardModel::AzothExtremeOmni
                | KeyboardModel::AzothExtremeSeOmni
                | KeyboardModel::ClaymoreIi
                | KeyboardModel::Falchion
                | KeyboardModel::FalchionWireless
                | KeyboardModel::FalchionRx
                | KeyboardModel::FalchionRxLowProfileOmni
                | KeyboardModel::StrixScope96Wireless
                | KeyboardModel::StrixScope96RxWireless
                | KeyboardModel::StrixScope96WirelessOmni
                | KeyboardModel::StrixScope96RxWirelessOmni
                | KeyboardModel::StrixScopeRxTklWireless
        )
    }

    pub fn has_per_key_rgb(self) -> bool {
        !matches!(self.model, KeyboardModel::TufK1)
    }

    pub fn supported_lighting_modes(self) -> &'static [KeyboardLightingMode] {
        if self.model == KeyboardModel::TufK1 {
            &[
                KeyboardLightingMode::Static,
                KeyboardLightingMode::Breathing,
                KeyboardLightingMode::ColorCycle,
                KeyboardLightingMode::Wave,
            ]
        } else {
            &[
                KeyboardLightingMode::Static,
                KeyboardLightingMode::Breathing,
                KeyboardLightingMode::ColorCycle,
                KeyboardLightingMode::Reactive,
                KeyboardLightingMode::Wave,
                KeyboardLightingMode::Ripple,
                KeyboardLightingMode::StarryNight,
                KeyboardLightingMode::Quicksand,
                KeyboardLightingMode::Current,
                KeyboardLightingMode::RainDrop,
                KeyboardLightingMode::Direct,
            ]
        }
    }

    pub fn media_key_count(self) -> usize {
        usize::from(self.model == KeyboardModel::ClaymoreIi) * 4
    }

    pub fn has_key_bindings(self) -> bool {
        true
    }

    pub fn has_auto_power_off(self) -> bool {
        self.has_battery()
    }

    pub fn has_low_battery_warning(self) -> bool {
        self.has_battery()
    }

    pub fn low_battery_warning_step(self) -> u8 {
        10
    }

    pub fn low_battery_warning_max(self) -> u8 {
        50
    }

    pub fn max_brightness(self) -> u8 {
        100
    }

    pub fn supports_animation_speed(self, mode: KeyboardLightingMode) -> bool {
        !matches!(
            mode,
            KeyboardLightingMode::Static | KeyboardLightingMode::Direct
        )
    }

    pub fn led_count(self, key_count: usize) -> usize {
        key_count + self.media_key_count()
    }

    pub fn uses_chunked_wave(self) -> bool {
        matches!(
            self.model,
            KeyboardModel::Azoth
                | KeyboardModel::AzothExtreme
                | KeyboardModel::AzothExtremeSe
                | KeyboardModel::AzothWireless
                | KeyboardModel::AzothX
                | KeyboardModel::AzothXWireless
                | KeyboardModel::AzothOmni
                | KeyboardModel::AzothExtremeOmni
                | KeyboardModel::AzothExtremeSeOmni
                | KeyboardModel::FalchionAceHfx
                | KeyboardModel::FalchionAce75He
                | KeyboardModel::FalchionRx
                | KeyboardModel::FalchionRxLowProfileOmni
                | KeyboardModel::StrixScopeIi
                | KeyboardModel::StrixScopeIiRx
                | KeyboardModel::StrixScope96Wireless
                | KeyboardModel::StrixScope96RxWireless
                | KeyboardModel::StrixScope96WirelessOmni
                | KeyboardModel::StrixScope96RxWirelessOmni
        )
    }

    pub fn aura_speed_byte(self, speed: AuraSpeed) -> u8 {
        if self.model == KeyboardModel::TufK1 {
            match speed {
                AuraSpeed::Slow => 0,
                AuraSpeed::Normal => 1,
                AuraSpeed::Fast => 2,
            }
        } else if matches!(
            self.model,
            KeyboardModel::ClaymoreIi
                | KeyboardModel::TufK3
                | KeyboardModel::TufK3GenIi
                | KeyboardModel::TufK3GenIiMiku
                | KeyboardModel::TufK3GenIiMikuTg
                | KeyboardModel::Tx98
        ) {
            match speed {
                AuraSpeed::Slow => 12,
                AuraSpeed::Normal => 8,
                AuraSpeed::Fast => 4,
            }
        } else {
            match speed {
                AuraSpeed::Slow => 255,
                AuraSpeed::Normal => 30,
                AuraSpeed::Fast => 10,
            }
        }
    }

    pub fn supports_color(self, mode: KeyboardLightingMode) -> bool {
        matches!(
            mode,
            KeyboardLightingMode::Static
                | KeyboardLightingMode::Breathing
                | KeyboardLightingMode::Reactive
                | KeyboardLightingMode::StarryNight
                | KeyboardLightingMode::Current
                | KeyboardLightingMode::RainDrop
        )
    }

    pub fn supports_color2(self, mode: KeyboardLightingMode) -> bool {
        self.model != KeyboardModel::TufK1
            && matches!(
                mode,
                KeyboardLightingMode::Breathing
                    | KeyboardLightingMode::Reactive
                    | KeyboardLightingMode::StarryNight
                    | KeyboardLightingMode::Current
                    | KeyboardLightingMode::RainDrop
            )
    }

    pub fn supports_color3(self, mode: KeyboardLightingMode) -> bool {
        matches!(
            mode,
            KeyboardLightingMode::StarryNight
                | KeyboardLightingMode::Current
                | KeyboardLightingMode::RainDrop
        )
    }

    pub fn battery_request(self) -> Option<[u8; 3]> {
        self.has_battery().then_some([self.report_id, 0x12, 0x01])
    }

    pub fn probe_packet(self) -> Vec<u8> {
        let mut packet = vec![0; self.packet_size()];
        packet[..3].copy_from_slice(&[self.report_id, 0x12, 0x00]);
        packet
    }

    pub fn probe_response_valid(response: &[u8]) -> bool {
        response.get(1..3) == Some(&[0x12, 0x00]) && response.get(5) != Some(&0xfa)
    }

    pub fn multi_layout_request(self) -> [u8; 3] {
        [self.report_id, 0x12, 0x12]
    }

    pub fn parse_multi_layout(response: &[u8]) -> Option<u8> {
        if response.get(1..3) == Some(&[0x12, 0x12]) {
            response.get(6).copied()
        } else {
            None
        }
    }

    pub fn energy_packets(self, low_battery_warning: i32, power_off: u8) -> Vec<[u8; 6]> {
        vec![
            [self.report_id, 0x51, 0x37, 0, 0, low_battery_warning as u8],
            [self.report_id, 0x51, 0x38, 0, 0, power_off],
        ]
    }

    pub fn save_lighting_packet(self) -> [u8; 3] {
        [self.report_id, 0x50, 0x55]
    }

    pub fn profile_read_request(self) -> [u8; 3] {
        [self.report_id, 0x12, 0x00]
    }

    pub fn profile_set_packet(self, profile: usize, profile_count: usize) -> Option<[u8; 6]> {
        (profile < profile_count).then_some([self.report_id, 0x51, 0x00, 0, 0, profile as u8])
    }

    /// C# `ReadProfile`：只要 [11] 在 1..=count 就接受档位（count 映射为 0）；
    /// [10] 为 0xF1 时灯效为 Direct，为已定义模式时取该模式，否则 `lighting` 为 None，
    /// 表示保留调用方当前的 Mode。
    pub fn parse_profile(self, response: &[u8], profile_count: usize) -> Option<ProfileState> {
        if response.get(1..3) != Some(&[0x12, 0x00]) {
            return None;
        }
        let reported = *response.get(11)? as usize;
        if !(1..=profile_count).contains(&reported) {
            return None;
        }
        let mode = *response.get(10)?;
        let lighting = if mode == 0xf1 {
            Some(KeyboardLightingMode::Direct)
        } else {
            KeyboardLightingMode::from_byte(mode)
        };
        Some(ProfileState {
            profile: if reported == profile_count {
                0
            } else {
                reported
            },
            lighting,
        })
    }

    pub fn parse_battery(self, response: &[u8]) -> Option<BatteryState> {
        self.battery_request()?;
        if response.get(1..3) != Some(&[0x12, 0x01]) {
            return None;
        }
        // Falchion.ParseBattery 由所有 Falchion 子类继承（含 RX LP OMNI）
        let battery = if matches!(
            self.model,
            KeyboardModel::Falchion
                | KeyboardModel::FalchionWireless
                | KeyboardModel::FalchionRx
                | KeyboardModel::FalchionAceHfx
                | KeyboardModel::FalchionAce75He
                | KeyboardModel::FalchionAce
                | KeyboardModel::FalchionRxLowProfileOmni
        ) {
            *response.get(11)?
        } else {
            *response.get(6)?
        };
        Some(BatteryState {
            battery,
            charging: *response.get(9)? == 1,
            power_off: response.get(7).copied().filter(|v| *v <= 4 || *v == 0xff),
        })
    }

    pub fn build_aura_packet(
        self,
        mode: KeyboardLightingMode,
        color: Rgb,
        color2: Rgb,
        color3: Rgb,
        speed: AuraSpeed,
        brightness: i32,
    ) -> Vec<u8> {
        if self.model == KeyboardModel::TufK1 {
            return self.build_tuf_k1_packet(mode, color, speed, brightness);
        }
        let mut packet = vec![0; 19];
        packet[0] = self.report_id;
        packet[1..3].copy_from_slice(&[0x51, 0x2c]);
        packet[3] = mode as u8;
        packet[5] = self.aura_speed_byte(speed);
        packet[6] = percent_byte(brightness);
        packet[9] = 2;
        if matches!(
            mode,
            KeyboardLightingMode::Wave | KeyboardLightingMode::Ripple
        ) {
            packet[7] = 1;
        } else {
            packet[7] = if color == Rgb::BLACK {
                1
            } else if self.supports_color2(mode) && color2 != Rgb::BLACK {
                16
            } else {
                0
            };
            packet[10..13].copy_from_slice(&[color.r, color.g, color.b]);
            packet[13..16].copy_from_slice(&[color2.r, color2.g, color2.b]);
            if self.supports_color3(mode) {
                packet[16..19].copy_from_slice(&[color3.r, color3.g, color3.b]);
            }
        }
        packet
    }

    fn build_tuf_k1_packet(
        self,
        mode: KeyboardLightingMode,
        color: Rgb,
        speed: AuraSpeed,
        brightness: i32,
    ) -> Vec<u8> {
        let mut packet = vec![0; 12];
        packet[0..3].copy_from_slice(&[self.report_id, 0x51, 0x2c]);
        packet[3] = mode as u8;
        packet[5] = self.aura_speed_byte(speed);
        packet[6] = percent_byte(brightness);
        if color == Rgb::BLACK {
            packet[7] = 1;
        }
        packet[9..12].copy_from_slice(&[color.r, color.g, color.b]);
        packet
    }

    fn is_azoth(self) -> bool {
        matches!(
            self.model,
            KeyboardModel::Azoth
                | KeyboardModel::AzothExtreme
                | KeyboardModel::AzothExtremeSe
                | KeyboardModel::AzothWireless
                | KeyboardModel::AzothX
                | KeyboardModel::AzothXWireless
                | KeyboardModel::AzothOmni
                | KeyboardModel::AzothExtremeOmni
                | KeyboardModel::AzothExtremeSeOmni
        )
    }

    pub fn oled_animation_count(self) -> Option<usize> {
        self.is_azoth().then_some(6)
    }

    pub fn oled_enabled_packet(self, enabled: bool) -> Option<[u8; 6]> {
        self.is_azoth()
            .then_some([self.report_id, 0x69, 0x00, 0x00, 0x00, u8::from(enabled)])
    }

    pub fn oled_brightness_packet(self, brightness: i32) -> Option<[u8; 6]> {
        self.is_azoth().then_some([
            self.report_id,
            0x68,
            0x00,
            0x00,
            0x00,
            brightness.clamp(0, 100) as u8,
        ])
    }

    pub fn oled_animation_packet(self, index: usize) -> Option<[u8; 6]> {
        (index < self.oled_animation_count()?).then_some([
            self.report_id,
            0x61,
            0x00,
            0x00,
            0x00,
            index as u8,
        ])
    }

    pub fn oled_animation_read_request(self) -> Option<[u8; 3]> {
        self.is_azoth().then_some([self.report_id, 0x21, 0x00])
    }

    pub fn parse_oled_animation(self, response: &[u8]) -> Option<usize> {
        if !self.is_azoth() || response.len() <= 5 || response[1] != 0x21 {
            return None;
        }
        (usize::from(response[5]) < self.oled_animation_count()?).then_some(response[5] as usize)
    }

    /// SetLedColors 的逐键部分：每包最多 14 个 (led, R, G, B)；`Dim` 为
    /// `(byte)(channel * StoredBrightness / 100)`，不夹紧亮度。
    pub fn direct_led_packets(
        self,
        colors: &[Rgb],
        led_ids: &[u8],
        brightness: i32,
    ) -> Vec<Vec<u8>> {
        let dim = |channel: u8| (i32::from(channel).wrapping_mul(brightness) / 100) as u8;
        colors
            .chunks(14)
            .enumerate()
            .map(|(chunk_index, chunk)| {
                let mut packet = vec![0; 5 + chunk.len() * 4];
                packet[..5].copy_from_slice(&[self.report_id, 0xc0, 0x81, chunk.len() as u8, 0]);
                for (index, color) in chunk.iter().enumerate() {
                    let color_index = chunk_index * 14 + index;
                    packet[5 + index * 4] = led_ids
                        .get(color_index)
                        .copied()
                        .unwrap_or(color_index as u8);
                    packet[6 + index * 4] = dim(color.r);
                    packet[7 + index * 4] = dim(color.g);
                    packet[8 + index * 4] = dim(color.b);
                }
                packet
            })
            .collect()
    }

    pub fn chunked_wave_packets(
        self,
        mode: KeyboardLightingMode,
        speed: AuraSpeed,
        brightness: i32,
    ) -> Option<Vec<Vec<u8>>> {
        if self.model == KeyboardModel::TufK1 && mode == KeyboardLightingMode::Wave {
            let rainbow = [
                Rgb { r: 255, g: 0, b: 0 },
                Rgb {
                    r: 255,
                    g: 255,
                    b: 0,
                },
                Rgb { r: 0, g: 255, b: 0 },
                Rgb { r: 0, g: 0, b: 255 },
                Rgb {
                    r: 255,
                    g: 0,
                    b: 255,
                },
            ];
            let mut first = vec![0; 14];
            first[0..4].copy_from_slice(&[self.report_id, 0x51, 0x2c, 3]);
            first[5] = self.aura_speed_byte(speed);
            first[6] = percent_byte(brightness);
            first[10] = 5;
            first[11..14].copy_from_slice(&[rainbow[4].r, rainbow[4].g, rainbow[4].b]);
            let mut second = vec![0; 26];
            second[..10].copy_from_slice(&first[..10]);
            for (index, color) in rainbow[..4].iter().enumerate() {
                let offset = 10 + index * 4;
                second[offset] = index as u8 + 1;
                second[offset + 1..offset + 4].copy_from_slice(&[color.r, color.g, color.b]);
            }
            return Some(vec![first, second]);
        }
        if !self.uses_chunked_wave() {
            return None;
        }
        // ApplyChunked：wave/ripple 标签 02/01/00，quicksand 标签 01/00
        match mode {
            KeyboardLightingMode::Wave | KeyboardLightingMode::Ripple => {
                Some(self.chunked_packets(mode, speed, brightness, 2))
            }
            KeyboardLightingMode::Quicksand => {
                Some(self.chunked_packets(mode, speed, brightness, 1))
            }
            _ => None,
        }
    }

    fn chunked_packets(
        self,
        mode: KeyboardLightingMode,
        speed: AuraSpeed,
        brightness: i32,
        first: u8,
    ) -> Vec<Vec<u8>> {
        (0..=first)
            .rev()
            .map(|tag| {
                let mut packet = vec![0; 16];
                packet[0..4].copy_from_slice(&[self.report_id, 0x51, 0x2c, mode as u8]);
                packet[4] = tag;
                if tag == first {
                    packet[5] = self.aura_speed_byte(speed);
                    packet[6] = percent_byte(brightness);
                    packet[7] = 1;
                    packet[9] = 2;
                }
                packet
            })
            .collect()
    }

    pub fn binding_packet(self, source: u16, action: u16) -> Option<Vec<u8>> {
        if source == 0 || action == 0 {
            return None;
        }
        Some(vec![
            self.report_id,
            0x51,
            0x20,
            source as u8,
            0,
            action as u8,
            (action >> 8) as u8,
        ])
    }

    pub fn combo_packets(self, source: u16, keys: &[u16]) -> Option<Vec<Vec<u8>>> {
        if keys.is_empty() {
            return None;
        }
        let mut records = keys
            .iter()
            .map(|key| vec![*key as u8, 2, 0, 0])
            .collect::<Vec<_>>();
        records.extend(keys.iter().rev().map(|key| vec![*key as u8, 1, 0, 0]));
        records.push(vec![0xff, 0, 0, 0]);
        let mut packets = vec![vec![self.report_id, 0x51, 0x18, 2, 0, source as u8]];
        for (chunk_index, chunk) in records.chunks(4).enumerate() {
            let mut packet = vec![0; 5 + chunk.len() * 4];
            packet[..5].copy_from_slice(&[
                self.report_id,
                0x53,
                source as u8,
                chunk.len() as u8,
                u8::from(chunk_index != 0),
            ]);
            for (index, record) in chunk.iter().enumerate() {
                packet[5 + index * 4..9 + index * 4].copy_from_slice(record);
            }
            packets.push(packet);
        }
        Some(packets)
    }
}

pub const ALL_KEYBOARD_MODELS: [KeyboardModel; 39] = [
    KeyboardModel::Azoth,
    KeyboardModel::AzothExtreme,
    KeyboardModel::AzothExtremeSe,
    KeyboardModel::AzothWireless,
    KeyboardModel::AzothX,
    KeyboardModel::AzothXWireless,
    KeyboardModel::AzothOmni,
    KeyboardModel::AzothExtremeOmni,
    KeyboardModel::AzothExtremeSeOmni,
    KeyboardModel::ClaymoreIi,
    KeyboardModel::Falchion,
    KeyboardModel::FalchionWireless,
    KeyboardModel::FalchionRx,
    KeyboardModel::FalchionAceHfx,
    KeyboardModel::FalchionAce75He,
    KeyboardModel::FalchionAce,
    KeyboardModel::FalchionRxLowProfileOmni,
    KeyboardModel::StrixFlare,
    KeyboardModel::StrixFlareCod,
    KeyboardModel::StrixFlarePnk,
    KeyboardModel::StrixFlareIi,
    KeyboardModel::StrixFlareIiAnimate,
    KeyboardModel::StrixScopeIi,
    KeyboardModel::StrixScopeIiRx,
    KeyboardModel::StrixScope96Wireless,
    KeyboardModel::StrixScope96RxWireless,
    KeyboardModel::StrixScope96WirelessOmni,
    KeyboardModel::StrixScope96RxWirelessOmni,
    KeyboardModel::StrixScopeRx,
    KeyboardModel::StrixScopeRxEva,
    KeyboardModel::StrixScopeRxEva02,
    KeyboardModel::StrixScopeRxTklWireless,
    KeyboardModel::StrixScopeRxTklWired,
    KeyboardModel::TufK1,
    KeyboardModel::TufK3,
    KeyboardModel::TufK3GenIi,
    KeyboardModel::TufK3GenIiMiku,
    KeyboardModel::TufK3GenIiMikuTg,
    KeyboardModel::Tx98,
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BatteryState {
    pub battery: u8,
    pub charging: bool,
    pub power_off: Option<u8>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProfileState {
    pub profile: usize,
    /// None：[10] 既不是 0xF1 也不是已定义模式，C# 保留原 Mode
    pub lighting: Option<KeyboardLightingMode>,
}

/// `(byte)Math.Min(100, value)`：只限上界，负数按 C# unchecked 转换回绕。
pub(crate) fn percent_byte(value: i32) -> u8 {
    value.min(100) as u8
}

pub fn profile_from_event(buffer: &[u8], count: usize, current: usize) -> Option<usize> {
    if buffer.len() < 5 || buffer[1] != 0x70 || count == 0 {
        return None;
    }
    let reported = (1..=count).find(|index| buffer[4] == 1u8 << index)?;
    let profile = if reported == count { 0 } else { reported };
    (profile != current).then_some(profile)
}

pub fn short_key_label(name: &str) -> String {
    name.strip_prefix("Num ")
        .or_else(|| name.strip_prefix("Right "))
        .unwrap_or(name)
        .to_owned()
}

pub fn culture_layout(culture: &str) -> i32 {
    match culture {
        "de" => 3,
        "en-GB" => 4,
        "fr" => 5,
        "hu" => 7,
        "it" => 8,
        "nb" | "nn" | "sv" | "da" | "fi" => 11,
        "pt-PT" => 12,
        "es" => 15,
        "tr" => 18,
        _ => culture
            .split('-')
            .next()
            .map_or(-1, |language| match language {
                "de" => 3,
                "fr" => 5,
                "hu" => 7,
                "it" => 8,
                "nb" | "nn" | "sv" | "da" | "fi" => 11,
                "es" => 15,
                "tr" => 18,
                _ => -1,
            }),
    }
}

pub fn regional_key_legend(name: &str, multi_layout: i32) -> String {
    let legend = match (multi_layout, name) {
        (3, "Y") => Some("Z"),
        (3, "Z") => Some("Y"),
        (3, "`") => Some("^"),
        (3, "-") => Some("ß"),
        (3, "=") => Some("´"),
        (3, "[") => Some("Ü"),
        (3, "]") => Some("+"),
        (3, ";") => Some("Ö"),
        (3, "'") => Some("Ä"),
        (3, "/") => Some("-"),
        (3, "Right Alt") => Some("Alt Gr"),
        (4, "<") => Some("\\"),
        (5, "Q") => Some("A"),
        (5, "A") => Some("Q"),
        (5, "W") => Some("Z"),
        (5, "Z") => Some("W"),
        (5, "M") => Some(","),
        (5, ";") => Some("M"),
        (5, ",") => Some(";"),
        (5, ".") => Some(":"),
        (5, "/") => Some("!"),
        (5, "`") => Some("²"),
        (5, "[") => Some("^"),
        (5, "]") => Some("$"),
        (5, "'") => Some("ù"),
        (5, "#") => Some("*"),
        (5, "-") => Some(")"),
        (7, "Y") => Some("Z"),
        (7, "Z") => Some("Y"),
        (7, "`") => Some("0"),
        (7, "0") => Some("Ö"),
        (7, "-") => Some("Ü"),
        (7, "=") => Some("Ó"),
        (7, "[") => Some("Ő"),
        (7, "]") => Some("Ú"),
        (7, ";") => Some("É"),
        (7, "'") => Some("Á"),
        (7, "#") => Some("Ű"),
        (7, "<") => Some("Í"),
        (7, "/") => Some("-"),
        (8, "`") => Some("\\"),
        (8, "-") => Some("'"),
        (8, "=") => Some("ì"),
        (8, "[") => Some("è"),
        (8, "]") => Some("+"),
        (8, ";") => Some("ò"),
        (8, "'") => Some("à"),
        (8, "#") => Some("ù"),
        (8, "/") => Some("-"),
        (11, "`") => Some("|"),
        (11, "-") => Some("+"),
        (11, "=") => Some("\\"),
        (11, "[") => Some("Å"),
        (11, "]") => Some("¨"),
        (11, ";") => Some("ÖØ"),
        (11, "'") => Some("ÄÆ"),
        (11, "#") => Some("'"),
        (11, "/") => Some("-"),
        (12, "`") => Some("\\"),
        (12, "-") => Some("'"),
        (12, "=") => Some("«"),
        (12, "[") => Some("+"),
        (12, "]") => Some("´"),
        (12, ";") => Some("Ç"),
        (12, "'") => Some("º"),
        (12, "#") => Some("~"),
        (12, "/") => Some("-"),
        (15, "`") => Some("º"),
        (15, "-") => Some("'"),
        (15, "=") => Some("¡"),
        (15, "[") => Some("`"),
        (15, "]") => Some("+"),
        (15, ";") => Some("Ñ"),
        (15, "'") => Some("´"),
        (15, "#") => Some("Ç"),
        (15, "/") => Some("-"),
        (18, "`") => Some("\""),
        (18, "-") => Some("*"),
        (18, "=") => Some("-"),
        (18, "[") => Some("Ğ"),
        (18, "]") => Some("Ü"),
        (18, ";") => Some("Ş"),
        (18, "'") => Some("İ"),
        (18, "#") => Some(","),
        (18, ",") => Some("Ö"),
        (18, ".") => Some("Ç"),
        (18, "/") => Some("."),
        _ => None,
    };
    legend.map_or_else(|| short_key_label(name), str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn product_id_lookup_preserves_omni_ambiguity() {
        assert_eq!(
            Keyboard::models_for_product_id(0x1a83),
            vec![KeyboardModel::Azoth]
        );
        assert_eq!(
            Keyboard::models_for_product_id(0x1ace),
            vec![
                KeyboardModel::AzothOmni,
                KeyboardModel::AzothExtremeOmni,
                KeyboardModel::AzothExtremeSeOmni,
                KeyboardModel::FalchionRxLowProfileOmni,
                KeyboardModel::StrixScope96WirelessOmni,
                KeyboardModel::StrixScope96RxWirelessOmni,
            ]
        );
        assert!(Keyboard::models_for_product_id(0xffff).is_empty());
    }

    #[test]
    fn model_identity_and_packet_size_follow_source_overrides() {
        let omni = Keyboard::new(KeyboardModel::AzothOmni);
        assert_eq!(omni.product_id(), 0x1ace);
        assert_eq!(omni.display_name(), "ROG Azoth (OMNI)");
        assert_eq!(omni.layout_name(false), "Azoth");
        assert_eq!(omni.layout_name(true), "AzothISO");
        assert_eq!(omni.report_id, 2);
        assert_eq!(omni.packet_size(), 64);
        for model in [
            KeyboardModel::AzothExtremeOmni,
            KeyboardModel::AzothExtremeSeOmni,
            KeyboardModel::StrixScope96RxWirelessOmni,
        ] {
            let omni = Keyboard::new(model);
            assert_eq!(omni.product_id(), 0x1ace);
            assert_eq!(omni.report_id, 2);
            assert_eq!(omni.packet_size(), 64);
        }
        assert_eq!(
            Keyboard::new(KeyboardModel::StrixFlareIiAnimate).product_id(),
            0x19fc
        );
        assert_eq!(
            Keyboard::new(KeyboardModel::StrixScopeRxEva02).product_id(),
            0x1b12
        );
        assert_eq!(
            Keyboard::new(KeyboardModel::StrixScopeRxEva02).layout_name(false),
            "StrixFlareII"
        );
        // TUFK1 未覆盖 LayoutName，沿用基类 "StrixScopeII"（AsusKeyboard.cs:734）
        assert_eq!(
            Keyboard::new(KeyboardModel::TufK1).layout_name(true),
            "StrixScopeII"
        );
        for model in [
            KeyboardModel::TufK3GenIiMiku,
            KeyboardModel::TufK3GenIiMikuTg,
            KeyboardModel::Tx98,
        ] {
            let keyboard = Keyboard::new(model);
            // TUFK3 系列不覆盖 UsesChunkedWaveEffects（TUFK3.cs）
            assert!(!keyboard.uses_chunked_wave());
            assert_eq!(keyboard.aura_speed_byte(AuraSpeed::Normal), 8);
        }
        assert_eq!(Keyboard::new(KeyboardModel::Azoth).packet_size(), 65);
    }

    #[test]
    fn battery_parser_keeps_falchion_offset_and_power_off_guard() {
        let keyboard = Keyboard::new(KeyboardModel::Falchion);
        let mut response = vec![0; 12];
        response[1..3].copy_from_slice(&[0x12, 1]);
        response[7] = 5;
        response[9] = 1;
        response[11] = 88;
        assert_eq!(
            keyboard.parse_battery(&response),
            Some(BatteryState {
                battery: 88,
                charging: true,
                power_off: None
            })
        );
    }

    #[test]
    fn response_classifier_distinguishes_keyboard_nak_and_command_mismatch() {
        let request = [0, 0x12, 0x01];
        assert_eq!(
            classify_response(&request, &[0, 0x12, 0x01]),
            KeyboardResponseKind::Matched
        );
        assert_eq!(
            classify_response(&request, &[0, 0xff, 0xaa]),
            KeyboardResponseKind::Error
        );
        assert_eq!(
            classify_response(&request, &[0, 0x12, 0x02]),
            KeyboardResponseKind::Other
        );
        assert_eq!(
            classify_response(&request, &[0, 0x12]),
            KeyboardResponseKind::Truncated
        );
    }

    #[test]
    fn probe_layout_and_energy_packets_follow_keyboard_transport() {
        let keyboard = Keyboard::new(KeyboardModel::Azoth);
        assert_eq!(&keyboard.probe_packet()[..3], &[0, 0x12, 0]);
        assert_eq!(keyboard.probe_packet().len(), 65);
        assert!(Keyboard::probe_response_valid(&[0, 0x12, 0, 0, 0, 1]));
        assert!(!Keyboard::probe_response_valid(&[0, 0x12, 0, 0, 0, 0xfa]));
        assert!(!Keyboard::probe_response_valid(&[0, 0x11, 0, 0, 0, 1]));

        let layout = [0, 0x12, 0x12, 0, 0, 0, 17];
        assert_eq!(keyboard.multi_layout_request(), [0, 0x12, 0x12]);
        assert_eq!(Keyboard::parse_multi_layout(&layout), Some(17));
        assert_eq!(
            Keyboard::parse_multi_layout(&[0, 0x12, 0x11, 0, 0, 0, 17]),
            None
        );
        assert_eq!(
            keyboard.energy_packets(60, 4),
            [[0, 0x51, 0x37, 0, 0, 60], [0, 0x51, 0x38, 0, 0, 4]]
        );
    }

    #[test]
    fn aura_packet_clamps_brightness_and_encodes_dual_colors() {
        let keyboard = Keyboard::new(KeyboardModel::Azoth);
        let packet = keyboard.build_aura_packet(
            KeyboardLightingMode::Breathing,
            Rgb { r: 1, g: 2, b: 3 },
            Rgb { r: 4, g: 5, b: 6 },
            Rgb::BLACK,
            AuraSpeed::Fast,
            200,
        );
        assert_eq!(packet.len(), 19);
        assert_eq!(&packet[..10], &[0, 0x51, 0x2c, 1, 0, 10, 100, 16, 0, 2]);
        assert_eq!(&packet[10..16], &[1, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn tuf_k1_uses_short_non_per_key_packet_and_speed_scale() {
        let keyboard = Keyboard::new(KeyboardModel::TufK1);
        let packet = keyboard.build_aura_packet(
            KeyboardLightingMode::Static,
            Rgb {
                r: 10,
                g: 20,
                b: 30,
            },
            Rgb::BLACK,
            Rgb::BLACK,
            AuraSpeed::Slow,
            -3,
        );
        assert_eq!(packet.len(), 12);
        // (byte)Math.Min(100, -3) 在 C# unchecked 下回绕为 253
        assert_eq!(&packet[5..12], &[0, 253, 0, 0, 10, 20, 30]);
    }

    #[test]
    fn chunked_wave_and_binding_packets_preserve_order() {
        let keyboard = Keyboard::new(KeyboardModel::StrixScopeIi);
        let wave = keyboard
            .chunked_wave_packets(KeyboardLightingMode::Wave, AuraSpeed::Normal, 50)
            .unwrap();
        assert_eq!(wave.len(), 3);
        assert_eq!(wave[0][4], 2);
        assert_eq!(wave[2][4], 0);
        assert!(Keyboard::new(KeyboardModel::AzothExtremeSe).uses_chunked_wave());
        assert!(Keyboard::new(KeyboardModel::FalchionRxLowProfileOmni).uses_chunked_wave());
        assert!(Keyboard::new(KeyboardModel::StrixScopeIiRx).uses_chunked_wave());
        assert!(!Keyboard::new(KeyboardModel::FalchionAce).uses_chunked_wave());
        assert!(Keyboard::new(KeyboardModel::AzothX).has_battery());
        assert!(Keyboard::new(KeyboardModel::AzothXWireless).has_battery());
        assert_eq!(keyboard.binding_packet(0, 1), None);
        assert_eq!(
            keyboard.binding_packet(0x12, 0x3456).unwrap(),
            vec![0, 0x51, 0x20, 0x12, 0, 0x56, 0x34]
        );
    }

    #[test]
    fn combo_packet_has_enter_and_reverse_release_records() {
        let packets = Keyboard::new(KeyboardModel::Azoth)
            .combo_packets(0x22, &[0x10, 0x20])
            .unwrap();
        assert_eq!(packets[0], vec![0, 0x51, 0x18, 2, 0, 0x22]);
        assert_eq!(&packets[1][..9], &[0, 0x53, 0x22, 4, 0, 0x10, 2, 0, 0]);
        assert_eq!(&packets[1][9..13], &[0x20, 2, 0, 0]);
        assert_eq!(&packets[2][5..9], &[0xff, 0, 0, 0]);
    }

    #[test]
    fn profile_event_maps_last_bit_to_zero_and_ignores_current() {
        assert_eq!(profile_from_event(&[0, 0x70, 0, 0, 4], 2, 1), Some(0));
        assert_eq!(profile_from_event(&[0, 0x70, 0, 0, 2], 2, 1), None);
        assert_eq!(profile_from_event(&[0, 0x71, 0, 0, 1], 2, 0), None);
    }

    #[test]
    fn keyboard_capabilities_and_profile_packets_follow_model_overrides() {
        let tuf = Keyboard::new(KeyboardModel::TufK1);
        assert_eq!(tuf.supported_lighting_modes().len(), 4);
        assert!(!tuf.has_per_key_rgb());
        assert!(!tuf.supports_color2(KeyboardLightingMode::Breathing));
        assert!(!tuf.supports_animation_speed(KeyboardLightingMode::Static));

        let claymore = Keyboard::new(KeyboardModel::ClaymoreIi);
        assert_eq!(claymore.media_key_count(), 4);
        assert_eq!(claymore.led_count(87), 91);
        assert_eq!(claymore.save_lighting_packet(), [0, 0x50, 0x55]);
        assert_eq!(claymore.profile_read_request(), [0, 0x12, 0]);
        assert_eq!(
            claymore.profile_set_packet(5, 6),
            Some([0, 0x51, 0, 0, 0, 5])
        );
        assert_eq!(claymore.profile_set_packet(6, 6), None);

        let mut response = vec![0; 12];
        response[1..3].copy_from_slice(&[0x12, 0]);
        response[10] = 0xf1;
        response[11] = 6;
        assert_eq!(
            claymore.parse_profile(&response, 6),
            Some(ProfileState {
                profile: 0,
                lighting: Some(KeyboardLightingMode::Direct)
            })
        );
    }

    #[test]
    fn azoth_oled_packets_validate_animation_range_and_response() {
        let keyboard = Keyboard::new(KeyboardModel::Azoth);
        assert_eq!(keyboard.oled_animation_count(), Some(6));
        assert_eq!(
            keyboard.oled_enabled_packet(true),
            Some([0, 0x69, 0, 0, 0, 1])
        );
        assert_eq!(
            keyboard.oled_brightness_packet(125),
            Some([0, 0x68, 0, 0, 0, 100])
        );
        assert_eq!(
            keyboard.oled_animation_packet(5),
            Some([0, 0x61, 0, 0, 0, 5])
        );
        assert_eq!(keyboard.oled_animation_packet(6), None);
        assert_eq!(keyboard.oled_animation_read_request(), Some([0, 0x21, 0]));
        assert_eq!(
            keyboard.parse_oled_animation(&[0, 0x21, 0, 0, 0, 4]),
            Some(4)
        );
        assert_eq!(keyboard.parse_oled_animation(&[0, 0x21, 0, 0, 0, 6]), None);
        assert_eq!(
            Keyboard::new(KeyboardModel::Falchion).oled_animation_count(),
            None
        );
    }

    #[test]
    fn direct_led_packets_split_at_fourteen_and_dim_channels() {
        let colors = vec![
            Rgb {
                r: 200,
                g: 100,
                b: 50
            };
            15
        ];
        let packets = Keyboard::new(KeyboardModel::Azoth).direct_led_packets(&colors, &[9, 8], 50);
        assert_eq!(packets.len(), 2);
        assert_eq!(packets[0].len(), 61);
        assert_eq!(&packets[0][..9], &[0, 0xc0, 0x81, 14, 0, 9, 100, 50, 25]);
        assert_eq!(&packets[1], &[0, 0xc0, 0x81, 1, 0, 14, 100, 50, 25]);
    }

    #[test]
    fn keyboard_layout_labels_follow_regional_fallback_rules() {
        assert_eq!(short_key_label("Num Enter"), "Enter");
        assert_eq!(short_key_label("Right Shift"), "Shift");
        assert_eq!(culture_layout("en-GB"), 4);
        assert_eq!(culture_layout("sv-SE"), 11);
        assert_eq!(culture_layout("en-US"), -1);
        assert_eq!(regional_key_legend("Y", 3), "Z");
        assert_eq!(regional_key_legend("Right Alt", 3), "Alt Gr");
        assert_eq!(regional_key_legend("Num 7", 99), "7");
    }
}
