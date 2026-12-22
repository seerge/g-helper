//! 型号能力来自 `app/Peripherals/Mouse/Models/*.cs` 与 `AsusMouse.cs`。
use super::LightingZone;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MouseModel {
    /// `Balteus.cs::BalteusQi`
    BalteusQi,
    /// `Balteus.cs::Balteus`
    Balteus,
    /// `BulwarkDock.cs::BulwarkDock`
    BulwarkDock,
    /// `Chakram.cs::Chakram`
    Chakram,
    /// `Chakram.cs::ChakramWired`
    ChakramWired,
    /// `ChakramCore.cs::ChakramCore`
    ChakramCore,
    /// `ChakramX.cs::ChakramX`
    ChakramX,
    /// `ChakramX.cs::ChakramXWired`
    ChakramXWired,
    /// `GladiusII.cs::GladiusIIOrigin`
    GladiusIIOrigin,
    /// `GladiusII.cs::GladiusII`
    GladiusII,
    /// `GladiusII.cs::GladiusIIOriginPink`
    GladiusIIOriginPink,
    /// `GladiusII.cs::GladiusIIOriginCOD`
    GladiusIIOriginCod,
    /// `GladiusII.cs::GladiusIICore`
    GladiusIICore,
    /// `GladiusIIIAimpoint.cs::GladiusIIIAimpoint`
    GladiusIIIAimpoint,
    /// `GladiusIIIAimpoint.cs::GladiusIIIAimpointWired`
    GladiusIIIAimpointWired,
    /// `GladiusIIIAimpoint.cs::GladiusIIIAimpointEva2`
    GladiusIIIAimpointEva2,
    /// `GladiusIIIAimpoint.cs::GladiusIIIAimpointEva2Wired`
    GladiusIIIAimpointEva2Wired,
    /// `GladiusIIIAimpoint.cs::GladiusIIIAimpointOmni`
    GladiusIIIAimpointOmni,
    /// `GladiusIIIWireless.cs::GladiusIIIWireless`
    GladiusIIIWireless,
    /// `GladiusIIIWireless.cs::GladiusIIIWired`
    GladiusIIIWired,
    /// `GladiusIIIWireless.cs::GladiusIII`
    GladiusIII,
    /// `GladiusIIWireless.cs::GladiusIIWireless`
    GladiusIIWireless,
    /// `HarpeAceAimLab.cs::HarpeAceAimLabEdition`
    HarpeAceAimLabEdition,
    /// `HarpeAceAimLab.cs::HarpeAceAimLabEditionWired`
    HarpeAceAimLabEditionWired,
    /// `HarpeAceAimLab.cs::HarpeAceAimLabEditionOmni`
    HarpeAceAimLabEditionOmni,
    /// `HarpeAceAimLab.cs::HarpeAceExtremeWeird`
    HarpeAceExtremeWeird,
    /// `HarpeAceAimLab.cs::HarpeAceExtremeOmni`
    HarpeAceExtremeOmni,
    /// `HarpeAceMini.cs::HarpeAceMiniWired`
    HarpeAceMiniWired,
    /// `HarpeAceMini.cs::HarpeAceMiniOmni`
    HarpeAceMiniOmni,
    /// `HarpeAceMini.cs::HarpeMiniCore`
    HarpeMiniCore,
    /// `HarpeIIAce.cs::HarpeIIAceWired`
    HarpeIIAceWired,
    /// `HarpeIIAce.cs::HarpeIIAceWireless`
    HarpeIIAceWireless,
    /// `HarpeIIAce.cs::HarpeIIExtremeEdition20`
    HarpeIIExtremeEdition20,
    /// `KerisIIAce.cs::KerisIIAceWired`
    KerisIIAceWired,
    /// `KerisIIAce.cs::KerisAceIIOmni`
    KerisAceIIOmni,
    /// `KerisIIOrigin.cs::KerisIIOriginWired`
    KerisIIOriginWired,
    /// `KerisIIOrigin.cs::KerisIIOriginOmni`
    KerisIIOriginOmni,
    /// `KerisIIOrigin.cs::KerisIIOriginKJPWired`
    KerisIIOriginKjpWired,
    /// `KerisIIOrigin.cs::KerisIIOriginKJPOmni`
    KerisIIOriginKjpOmni,
    /// `KerisWireless.cs::KerisWireless`
    KerisWireless,
    /// `KerisWireless.cs::Keris`
    Keris,
    /// `KerisWireless.cs::KerisWirelessWired`
    KerisWirelessWired,
    /// `KerisWireless.cs::KerisWirelessEvaEdition`
    KerisWirelessEvaEdition,
    /// `KerisWireless.cs::KerisWirelessEvaEditionWired`
    KerisWirelessEvaEditionWired,
    /// `KerisWirelssAimpoint.cs::KerisWirelssAimpoint`
    KerisWirelessAimpoint,
    /// `KerisWirelssAimpoint.cs::KerisWirelssAimpointWired`
    KerisWirelessAimpointWired,
    /// `KerisWirelssAimpoint.cs::KerisWirelssAimpointOmni`
    KerisWirelessAimpointOmni,
    /// `MD200.cs::MD200`
    Md200,
    /// `MD301.cs::MD301`
    Md301,
    /// `MD301.cs::MD301Wired`
    Md301Wired,
    /// `Pugio.cs::Pugio`
    Pugio,
    /// `PugioII.cs::PugioII`
    PugioII,
    /// `PugioII.cs::PugioIIWired`
    PugioIIWired,
    /// `SpathaX.cs::SpathaX`
    SpathaX,
    /// `SpathaX.cs::SpathaXWired`
    SpathaXWired,
    /// `StrixArion.cs::StrixArion`
    StrixArion,
    /// `StrixCarry.cs::StrixCarry`
    StrixCarry,
    /// `StrixEvolve.cs::StrixEvolve`
    StrixEvolve,
    /// `StrixImpact.cs::StrixImpact`
    StrixImpact,
    /// `StrixImpactII.cs::StrixImpactII`
    StrixImpactII,
    /// `StrixImpactII.cs::StrixImpactIIElectroPunk`
    StrixImpactIIElectroPunk,
    /// `StrixImpactII.cs::StrixImpactIIMoonlightWhite`
    StrixImpactIIMoonlightWhite,
    /// `StrixImpactIII.cs::StrixImpactIII`
    StrixImpactIII,
    /// `StrixImpactIIIWireless.cs::StrixImpactIIIWirelessOmni`
    StrixImpactIIIWirelessOmni,
    /// `StrixImpactIIWireless.cs::StrixImpactIIWireless`
    StrixImpactIIWireless,
    /// `StrixImpactIIWireless.cs::StrixImpactIIWirelessWired`
    StrixImpactIIWirelessWired,
    /// `TUFM3.cs::TUFM3`
    TufM3,
    /// `TUFM3.cs::TUFM3GenII`
    TufM3GenII,
    /// `TUFM4Air.cs::TUFM4Air`
    TufM4Air,
    /// `TUFM4Wireless.cs::TUFM4Wirelss`
    TufM4Wireless,
    /// `TUFM4Wireless.cs::TUFM4WirelssCN`
    TufM4WirelessCN,
    /// `TUFM4Wireless.cs::TXGamingMini`
    TxGamingMini,
    /// `TUFM4Wireless.cs::TXGamingMiniWired`
    TxGamingMiniWired,
    /// `TUFM4Wireless.cs::TUFGamingMiniMiku`
    TufGamingMiniMiku,
    /// `TUFM4Wireless.cs::TUFGamingMiniMikuWired`
    TufGamingMiniMikuWired,
    /// `TUFM5.cs::TUFM5`
    TufM5,
}
/// 固定来源中全部鼠标型号，顺序与 `MouseModel` 声明一致。
pub const ALL_MOUSE_MODELS: [MouseModel; 76] = [
    MouseModel::BalteusQi,
    MouseModel::Balteus,
    MouseModel::BulwarkDock,
    MouseModel::Chakram,
    MouseModel::ChakramWired,
    MouseModel::ChakramCore,
    MouseModel::ChakramX,
    MouseModel::ChakramXWired,
    MouseModel::GladiusIIOrigin,
    MouseModel::GladiusII,
    MouseModel::GladiusIIOriginPink,
    MouseModel::GladiusIIOriginCod,
    MouseModel::GladiusIICore,
    MouseModel::GladiusIIIAimpoint,
    MouseModel::GladiusIIIAimpointWired,
    MouseModel::GladiusIIIAimpointEva2,
    MouseModel::GladiusIIIAimpointEva2Wired,
    MouseModel::GladiusIIIAimpointOmni,
    MouseModel::GladiusIIIWireless,
    MouseModel::GladiusIIIWired,
    MouseModel::GladiusIII,
    MouseModel::GladiusIIWireless,
    MouseModel::HarpeAceAimLabEdition,
    MouseModel::HarpeAceAimLabEditionWired,
    MouseModel::HarpeAceAimLabEditionOmni,
    MouseModel::HarpeAceExtremeWeird,
    MouseModel::HarpeAceExtremeOmni,
    MouseModel::HarpeAceMiniWired,
    MouseModel::HarpeAceMiniOmni,
    MouseModel::HarpeMiniCore,
    MouseModel::HarpeIIAceWired,
    MouseModel::HarpeIIAceWireless,
    MouseModel::HarpeIIExtremeEdition20,
    MouseModel::KerisIIAceWired,
    MouseModel::KerisAceIIOmni,
    MouseModel::KerisIIOriginWired,
    MouseModel::KerisIIOriginOmni,
    MouseModel::KerisIIOriginKjpWired,
    MouseModel::KerisIIOriginKjpOmni,
    MouseModel::KerisWireless,
    MouseModel::Keris,
    MouseModel::KerisWirelessWired,
    MouseModel::KerisWirelessEvaEdition,
    MouseModel::KerisWirelessEvaEditionWired,
    MouseModel::KerisWirelessAimpoint,
    MouseModel::KerisWirelessAimpointWired,
    MouseModel::KerisWirelessAimpointOmni,
    MouseModel::Md200,
    MouseModel::Md301,
    MouseModel::Md301Wired,
    MouseModel::Pugio,
    MouseModel::PugioII,
    MouseModel::PugioIIWired,
    MouseModel::SpathaX,
    MouseModel::SpathaXWired,
    MouseModel::StrixArion,
    MouseModel::StrixCarry,
    MouseModel::StrixEvolve,
    MouseModel::StrixImpact,
    MouseModel::StrixImpactII,
    MouseModel::StrixImpactIIElectroPunk,
    MouseModel::StrixImpactIIMoonlightWhite,
    MouseModel::StrixImpactIII,
    MouseModel::StrixImpactIIIWirelessOmni,
    MouseModel::StrixImpactIIWireless,
    MouseModel::StrixImpactIIWirelessWired,
    MouseModel::TufM3,
    MouseModel::TufM3GenII,
    MouseModel::TufM4Air,
    MouseModel::TufM4Wireless,
    MouseModel::TufM4WirelessCN,
    MouseModel::TxGamingMini,
    MouseModel::TxGamingMiniWired,
    MouseModel::TufGamingMiniMiku,
    MouseModel::TufGamingMiniMikuWired,
    MouseModel::TufM5,
];

/// 各型号构造器传给 `AsusMouse` 基类的 HID 标识与显示名。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Identity {
    product_id: Option<u16>,
    endpoint: Option<&'static str>,
    wireless: bool,
    display_name: &'static str,
}

impl MouseModel {
    fn identity(self) -> Identity {
        let (product_id, endpoint, wireless, display_name) = match self {
            Self::BalteusQi => (Some(0x1890), Some("col02"), false, "ROG Balteus Qi"),
            Self::Balteus => (Some(0x1891), Some("col02"), false, "ROG Balteus"),
            Self::BulwarkDock => (Some(0x1c7f), Some("mi_01"), false, "ROG Bulwark Dock"),
            Self::Chakram => (Some(0x18e5), Some("mi_00"), true, "ROG Chakram (Wireless)"),
            Self::ChakramWired => (Some(0x18e3), Some("mi_00"), false, "ROG Chakram (Wired)"),
            Self::ChakramCore => (Some(0x1958), Some("mi_00"), false, "ROG Chakram Core"),
            Self::ChakramX => (
                Some(0x1a1a),
                Some("mi_00"),
                true,
                "ROG Chakram X (Wireless)",
            ),
            Self::ChakramXWired => (Some(0x1a18), Some("mi_00"), false, "ROG Chakram X (Wired)"),
            Self::GladiusIIOrigin => (Some(0x1877), Some("mi_02"), false, "Gladius II Origin"),
            Self::GladiusII => (Some(0x1845), Some("mi_02"), false, "Gladius II Origin"),
            Self::GladiusIIOriginPink => (Some(0x18cd), Some("mi_02"), false, "Gladius II PNK LTD"),
            Self::GladiusIIOriginCod => {
                (Some(0x18b1), Some("mi_02"), false, "Gladius II Origin COD")
            }
            Self::GladiusIICore => (Some(0x18dd), Some("mi_00"), false, "ROG Gladius II Core"),
            Self::GladiusIIIAimpoint => (
                Some(0x1a72),
                Some("mi_00"),
                true,
                "ROG Gladius III Aimpoint (Wireless)",
            ),
            Self::GladiusIIIAimpointWired => (
                Some(0x1a70),
                Some("mi_00"),
                false,
                "ROG Gladius III Aimpoint (Wired)",
            ),
            Self::GladiusIIIAimpointEva2 => (
                Some(0x1b0c),
                Some("mi_00"),
                true,
                "ROG Gladius III Eva 2 (Wireless)",
            ),
            Self::GladiusIIIAimpointEva2Wired => (
                Some(0x1b0a),
                Some("mi_00"),
                false,
                "ROG Gladius III Eva 2 (Wired)",
            ),
            Self::GladiusIIIAimpointOmni => (
                Some(0x1ace),
                Some("mi_02&col03"),
                true,
                "ROG Gladius III Aimpoint (OMNI)",
            ),
            Self::GladiusIIIWireless => (
                Some(0x197f),
                Some("mi_00"),
                true,
                "ROG Gladius III (Wireless)",
            ),
            Self::GladiusIIIWired => (
                Some(0x197d),
                Some("mi_00"),
                false,
                "ROG Gladius III (Wired)",
            ),
            Self::GladiusIII => (Some(0x197b), Some("mi_00"), false, "ROG Gladius III"),
            Self::GladiusIIWireless => (Some(0x18a0), Some("mi_02"), true, "Gladius II Wireless"),
            Self::HarpeAceAimLabEdition => (
                Some(0x1a94),
                Some("mi_00"),
                true,
                "ROG Harpe Ace Aim Lab Edition (Wireless)",
            ),
            Self::HarpeAceAimLabEditionWired => (
                Some(0x1a92),
                Some("mi_00"),
                false,
                "ROG Harpe Ace Aim Lab Edition (Wired)",
            ),
            Self::HarpeAceAimLabEditionOmni => (
                Some(0x1ace),
                Some("mi_02&col03"),
                true,
                "ROG Harpe Ace Aim Lab Edition (OMNI)",
            ),
            Self::HarpeAceExtremeWeird => (
                Some(0x1b67),
                Some("mi_00"),
                false,
                "ROG Harpe Ace Extreme (Wired)",
            ),
            Self::HarpeAceExtremeOmni => (
                Some(0x1ace),
                Some("mi_02&col03"),
                true,
                "ROG Harpe Ace Extreme (OMNI)",
            ),
            Self::HarpeAceMiniWired => {
                (Some(0x1b63), Some("mi_00"), false, "Harpe Ace Mini (Wired)")
            }
            Self::HarpeAceMiniOmni => (
                Some(0x1ace),
                Some("mi_02&col03"),
                true,
                "Harpe Ace Mini (OMNI)",
            ),
            Self::HarpeMiniCore => (Some(0x1c8f), Some("mi_00"), false, "ROG Harpe Mini Core"),
            Self::HarpeIIAceWired => (
                Some(0x1c69),
                Some("mi_00"),
                false,
                "ROG HARPE II ACE (Wired)",
            ),
            Self::HarpeIIAceWireless => (
                Some(0x1ad0),
                Some("mi_02&col03"),
                true,
                "ROG HARPE II ACE (Wireless)",
            ),
            Self::HarpeIIExtremeEdition20 => (
                Some(0x1ad0),
                Some("mi_02&col03"),
                true,
                "HARPE II EXTREME EDITION 20 (Wireless)",
            ),
            Self::KerisIIAceWired => (
                Some(0x1b16),
                Some("mi_00"),
                true,
                "ROG Keris II Ace (Wired)",
            ),
            Self::KerisAceIIOmni => (
                Some(0x1ace),
                Some("mi_02&col03"),
                true,
                "ROG Keris II Ace (OMNI)",
            ),
            Self::KerisIIOriginWired => (
                Some(0x1c0c),
                Some("mi_00"),
                true,
                "ROG Keris II Origin (Wired)",
            ),
            Self::KerisIIOriginOmni => (
                Some(0x1ace),
                Some("mi_02&col03"),
                true,
                "ROG Keris II Origin (OMNI)",
            ),
            Self::KerisIIOriginKjpWired => (
                Some(0x1d4c),
                Some("mi_00"),
                true,
                "ROG Keris II Origin KJP (Wired)",
            ),
            Self::KerisIIOriginKjpOmni => (
                Some(0x1ace),
                Some("mi_02&col03"),
                true,
                "ROG Keris II Origin KJP (OMNI)",
            ),
            Self::KerisWireless => (Some(0x1960), Some("mi_00"), true, "ROG Keris (Wireless)"),
            Self::Keris => (Some(0x195c), Some("mi_00"), false, "ROG Keris"),
            Self::KerisWirelessWired => (Some(0x195e), Some("mi_00"), false, "ROG Keris (Wired)"),
            Self::KerisWirelessEvaEdition => {
                (Some(0x1a59), Some("mi_00"), true, "ROG Keris EVA Edition")
            }
            Self::KerisWirelessEvaEditionWired => (
                Some(0x1a57),
                Some("mi_00"),
                false,
                "ROG Keris EVA Edition (Wired)",
            ),
            Self::KerisWirelessAimpoint => (
                Some(0x1a68),
                Some("mi_00"),
                true,
                "ROG Keris Wireless Aimpoint (Wireless)",
            ),
            Self::KerisWirelessAimpointWired => (
                Some(0x1a66),
                Some("mi_00"),
                false,
                "ROG Keris Wireless Aimpoint (Wired)",
            ),
            Self::KerisWirelessAimpointOmni => (
                Some(0x1ace),
                Some("mi_02&col03"),
                true,
                "Keris Wireless Aimpoint (OMNI)",
            ),
            Self::Md200 => (Some(0x1a24), Some("mi_02"), true, "ASUS Mouse MD200"),
            Self::Md301 => (
                Some(0x1cd3),
                Some("mi_03"),
                true,
                "ProArt Mouse MD301 (Wireless)",
            ),
            Self::Md301Wired => (
                Some(0x1cd5),
                Some("mi_03"),
                false,
                "ProArt Mouse MD301 (Wired)",
            ),
            Self::Pugio => (Some(0x1846), Some("mi_02"), false, "ROG Pugio"),
            Self::PugioII => (Some(0x1908), Some("mi_00"), true, "ROG Pugio II (Wireless)"),
            Self::PugioIIWired => (Some(0x1906), Some("mi_00"), false, "ROG Pugio II (Wired)"),
            Self::SpathaX => (Some(0x1979), Some("mi_00"), true, "ROG Spatha X (Wireless)"),
            Self::SpathaXWired => (Some(0x1977), Some("mi_00"), false, "ROG Spatha X (Wired)"),
            Self::StrixArion => (None, None, false, "ROG Strix Arion"),
            Self::StrixCarry => (
                Some(0x18b4),
                Some("mi_01"),
                true,
                "ROG Strix Carry (Wireless)",
            ),
            Self::StrixEvolve => (Some(0x185b), Some("mi_00"), false, "Strix Evolve"),
            Self::StrixImpact => (Some(0x1847), Some("mi_02"), false, "Strix Impact"),
            Self::StrixImpactII => (Some(0x18e1), Some("mi_00"), false, "ROG Strix Impact II"),
            Self::StrixImpactIIElectroPunk => (
                Some(0x1956),
                Some("mi_00"),
                false,
                "ROG Strix Impact II Electro Punk",
            ),
            Self::StrixImpactIIMoonlightWhite => (
                Some(0x19d2),
                Some("mi_00"),
                false,
                "ROG Strix Impact II Moonlight White",
            ),
            Self::StrixImpactIII => (Some(0x1a88), Some("mi_00"), false, "ROG Strix Impact III"),
            Self::StrixImpactIIIWirelessOmni => (
                Some(0x1ace),
                Some("mi_02&col03"),
                true,
                "Strix Impact III Wireless (OMNI)",
            ),
            Self::StrixImpactIIWireless => (
                Some(0x1949),
                Some("mi_00"),
                true,
                "ROG Strix Impact II (Wireless)",
            ),
            Self::StrixImpactIIWirelessWired => (
                Some(0x1947),
                Some("mi_00"),
                false,
                "ROG Strix Impact II (Wired)",
            ),
            Self::TufM3 => (Some(0x1910), Some("mi_01"), false, "TUF GAMING M3"),
            Self::TufM3GenII => (Some(0x1a9b), Some("mi_02"), false, "TUF GAMING M3 (Gen II)"),
            Self::TufM4Air => (Some(0x1a03), Some("mi_00"), false, "TUF GAMING M4 Air"),
            Self::TufM4Wireless => (
                Some(0x19f4),
                Some("mi_00"),
                true,
                "TUF GAMING M4 (Wireless)",
            ),
            Self::TufM4WirelessCN => (
                Some(0x1a8d),
                Some("mi_00"),
                true,
                "TX GAMING MOUSE (Wireless)",
            ),
            Self::TxGamingMini => (
                Some(0x1af5),
                Some("mi_00"),
                true,
                "TX GAMING MOUSE Mini (Wireless)",
            ),
            Self::TxGamingMiniWired => (
                Some(0x1af3),
                Some("mi_00"),
                false,
                "TX GAMING MOUSE Mini (Wired)",
            ),
            Self::TufGamingMiniMiku => (
                Some(0x1c57),
                Some("mi_00"),
                true,
                "TUF GAMING Mini Miku Edition (Wireless)",
            ),
            Self::TufGamingMiniMikuWired => (
                Some(0x1c56),
                Some("mi_00"),
                false,
                "TUF GAMING Mini Miku Edition (Wired)",
            ),
            Self::TufM5 => (Some(0x1898), Some("mi_02"), false, "TUF GAMING M5"),
        };
        Identity {
            product_id,
            endpoint,
            wireless,
            display_name,
        }
    }

    pub fn vendor_id(self) -> u16 {
        0x0b05
    }

    /// `StrixArion` 由 `QueryDosDevice` 按 SCSI 设备名查找，构造器传入 0x0000，
    /// 因此这里不返回可用于 HID 筛选的产品 ID。
    pub fn product_id(self) -> Option<u16> {
        self.identity().product_id
    }

    /// HID 设备路径中用于筛选接口的片段，例如 `mi_00` 或 `mi_02&col03`。
    pub fn endpoint(self) -> Option<&'static str> {
        self.identity().endpoint
    }

    pub fn is_wireless(self) -> bool {
        self.identity().wireless
    }

    /// `GetDisplayName()` 的原样返回值；`GladiusII` 在来源中与 `GladiusIIOrigin` 同名。
    pub fn display_name(self) -> &'static str {
        self.identity().display_name
    }

    /// 返回共用该产品 ID 的全部型号。OMNI 接收器 0x1ace 和 HARPE II ACE 无线 0x1ad0
    /// 都对应多个实体型号，调用方需要用 `resolve_omni_mouse` 或设备名继续区分。
    pub fn models_for_product_id(product_id: u16) -> Vec<MouseModel> {
        ALL_MOUSE_MODELS
            .into_iter()
            .filter(|model| model.product_id() == Some(product_id))
            .collect()
    }
}

impl MouseModel {
    pub fn has_battery(self) -> bool {
        !matches!(
            self,
            Self::BalteusQi
                | Self::Balteus
                | Self::BulwarkDock
                | Self::ChakramCore
                | Self::GladiusIIOrigin
                | Self::GladiusII
                | Self::GladiusIIOriginPink
                | Self::GladiusIIOriginCod
                | Self::GladiusIICore
                | Self::GladiusIII
                | Self::HarpeMiniCore
                | Self::Keris
                | Self::Pugio
                | Self::StrixArion
                | Self::StrixEvolve
                | Self::StrixImpact
                | Self::StrixImpactII
                | Self::StrixImpactIIElectroPunk
                | Self::StrixImpactIIMoonlightWhite
                | Self::StrixImpactIII
                | Self::TufM3
                | Self::TufM3GenII
                | Self::TufM4Air
                | Self::TufM5
        )
    }
    pub fn has_auto_power_off(self) -> bool {
        !matches!(
            self,
            Self::BalteusQi
                | Self::Balteus
                | Self::BulwarkDock
                | Self::ChakramCore
                | Self::GladiusIIOrigin
                | Self::GladiusII
                | Self::GladiusIIOriginPink
                | Self::GladiusIIOriginCod
                | Self::GladiusIICore
                | Self::GladiusIII
                | Self::HarpeMiniCore
                | Self::Keris
                | Self::Md200
                | Self::Pugio
                | Self::StrixArion
                | Self::StrixEvolve
                | Self::StrixImpact
                | Self::StrixImpactII
                | Self::StrixImpactIIElectroPunk
                | Self::StrixImpactIIMoonlightWhite
                | Self::StrixImpactIII
                | Self::TufM3
                | Self::TufM3GenII
                | Self::TufM4Air
                | Self::TufM5
        )
    }
    pub fn has_low_battery_warning(self) -> bool {
        !matches!(
            self,
            Self::BalteusQi
                | Self::Balteus
                | Self::BulwarkDock
                | Self::ChakramCore
                | Self::GladiusIIOrigin
                | Self::GladiusII
                | Self::GladiusIIOriginPink
                | Self::GladiusIIOriginCod
                | Self::GladiusIICore
                | Self::GladiusIII
                | Self::HarpeMiniCore
                | Self::Keris
                | Self::Md200
                | Self::Md301
                | Self::Md301Wired
                | Self::Pugio
                | Self::StrixArion
                | Self::StrixCarry
                | Self::StrixEvolve
                | Self::StrixImpact
                | Self::StrixImpactII
                | Self::StrixImpactIIElectroPunk
                | Self::StrixImpactIIMoonlightWhite
                | Self::StrixImpactIII
                | Self::TufM3
                | Self::TufM3GenII
                | Self::TufM4Air
                | Self::TufM5
        )
    }
    pub fn has_profiles(self) -> bool {
        !matches!(
            self,
            Self::BalteusQi | Self::Balteus | Self::BulwarkDock | Self::StrixArion
        )
    }
    pub fn has_angle_snapping(self) -> bool {
        !matches!(
            self,
            Self::BalteusQi
                | Self::Balteus
                | Self::BulwarkDock
                | Self::Md200
                | Self::Md301
                | Self::Md301Wired
                | Self::StrixArion
                | Self::StrixImpact
        )
    }
    pub fn has_angle_tuning(self) -> bool {
        matches!(
            self,
            Self::ChakramX
                | Self::ChakramXWired
                | Self::GladiusIIIAimpoint
                | Self::GladiusIIIAimpointWired
                | Self::GladiusIIIAimpointEva2
                | Self::GladiusIIIAimpointEva2Wired
                | Self::GladiusIIIAimpointOmni
                | Self::GladiusIIWireless
                | Self::HarpeAceAimLabEdition
                | Self::HarpeAceAimLabEditionWired
                | Self::HarpeAceAimLabEditionOmni
                | Self::HarpeAceExtremeWeird
                | Self::HarpeAceExtremeOmni
                | Self::HarpeAceMiniWired
                | Self::HarpeAceMiniOmni
                | Self::HarpeMiniCore
                | Self::HarpeIIAceWired
                | Self::HarpeIIAceWireless
                | Self::HarpeIIExtremeEdition20
                | Self::KerisIIAceWired
                | Self::KerisAceIIOmni
                | Self::KerisIIOriginWired
                | Self::KerisIIOriginOmni
                | Self::KerisIIOriginKjpWired
                | Self::KerisIIOriginKjpOmni
                | Self::KerisWirelessAimpoint
                | Self::KerisWirelessAimpointWired
                | Self::KerisWirelessAimpointOmni
                | Self::StrixImpactIIIWirelessOmni
        )
    }
    pub fn can_set_polling_rate(self) -> bool {
        !matches!(
            self,
            Self::BalteusQi | Self::Balteus | Self::BulwarkDock | Self::StrixArion
        )
    }
    pub fn has_acceleration(self) -> bool {
        matches!(
            self,
            Self::HarpeAceAimLabEdition
                | Self::HarpeAceAimLabEditionWired
                | Self::HarpeAceAimLabEditionOmni
                | Self::HarpeAceExtremeWeird
                | Self::HarpeAceExtremeOmni
        )
    }
    pub fn has_deceleration(self) -> bool {
        matches!(
            self,
            Self::HarpeAceAimLabEdition
                | Self::HarpeAceAimLabEditionWired
                | Self::HarpeAceAimLabEditionOmni
                | Self::HarpeAceExtremeWeird
                | Self::HarpeAceExtremeOmni
        )
    }
    pub fn has_dpi_colors(self) -> bool {
        matches!(
            self,
            Self::ChakramX
                | Self::ChakramXWired
                | Self::GladiusIIIAimpoint
                | Self::GladiusIIIAimpointWired
                | Self::GladiusIIIAimpointEva2
                | Self::GladiusIIIAimpointEva2Wired
                | Self::GladiusIIIAimpointOmni
                | Self::HarpeAceAimLabEdition
                | Self::HarpeAceAimLabEditionWired
                | Self::HarpeAceAimLabEditionOmni
                | Self::HarpeAceExtremeWeird
                | Self::HarpeAceExtremeOmni
                | Self::HarpeAceMiniWired
                | Self::HarpeAceMiniOmni
                | Self::HarpeMiniCore
                | Self::HarpeIIAceWired
                | Self::HarpeIIAceWireless
                | Self::HarpeIIExtremeEdition20
                | Self::KerisIIAceWired
                | Self::KerisAceIIOmni
                | Self::KerisIIOriginWired
                | Self::KerisIIOriginOmni
                | Self::KerisIIOriginKjpWired
                | Self::KerisIIOriginKjpOmni
                | Self::KerisWirelessAimpoint
                | Self::KerisWirelessAimpointWired
                | Self::KerisWirelessAimpointOmni
                | Self::SpathaX
                | Self::SpathaXWired
                | Self::StrixImpactIIIWirelessOmni
                | Self::TufM3GenII
        )
    }
    pub fn can_change_dpi_profile(self) -> bool {
        match self {
            Self::Chakram
            | Self::ChakramWired
            | Self::ChakramCore
            | Self::KerisWireless
            | Self::Keris
            | Self::KerisWirelessWired
            | Self::KerisWirelessEvaEdition
            | Self::KerisWirelessEvaEditionWired
            | Self::PugioII
            | Self::PugioIIWired
            | Self::StrixCarry
            | Self::StrixImpactIIWireless
            | Self::StrixImpactIIWirelessWired => false,
            Self::GladiusIIOrigin
            | Self::GladiusII
            | Self::GladiusIIOriginPink
            | Self::GladiusIIOriginCod
            | Self::GladiusIICore
            | Self::GladiusIIWireless
            | Self::Pugio
            | Self::StrixEvolve
            | Self::StrixImpact
            | Self::StrixImpactII
            | Self::StrixImpactIIElectroPunk
            | Self::StrixImpactIIMoonlightWhite
            | Self::TufM3
            | Self::TufM3GenII
            | Self::TufM4Wireless
            | Self::TufM4WirelessCN
            | Self::TxGamingMini
            | Self::TxGamingMiniWired
            | Self::TufGamingMiniMiku
            | Self::TufGamingMiniMikuWired
            | Self::TufM5 => true,
            _ => self.dpi_profile_count() > 1,
        }
    }
    pub fn can_change_dpi_count(self) -> bool {
        matches!(
            self,
            Self::HarpeAceMiniWired
                | Self::HarpeAceMiniOmni
                | Self::HarpeMiniCore
                | Self::HarpeIIAceWired
                | Self::HarpeIIAceWireless
                | Self::HarpeIIExtremeEdition20
                | Self::KerisIIOriginWired
                | Self::KerisIIOriginOmni
                | Self::KerisIIOriginKjpWired
                | Self::KerisIIOriginKjpOmni
        )
    }
    pub fn has_xy_dpi(self) -> bool {
        matches!(
            self,
            Self::ChakramX
                | Self::ChakramXWired
                | Self::GladiusIIIAimpoint
                | Self::GladiusIIIAimpointWired
                | Self::GladiusIIIAimpointEva2
                | Self::GladiusIIIAimpointEva2Wired
                | Self::GladiusIIIAimpointOmni
                | Self::HarpeAceAimLabEdition
                | Self::HarpeAceAimLabEditionWired
                | Self::HarpeAceAimLabEditionOmni
                | Self::HarpeAceExtremeWeird
                | Self::HarpeAceExtremeOmni
                | Self::HarpeAceMiniWired
                | Self::HarpeAceMiniOmni
                | Self::HarpeIIAceWired
                | Self::HarpeIIAceWireless
                | Self::HarpeIIExtremeEdition20
                | Self::KerisIIAceWired
                | Self::KerisAceIIOmni
                | Self::KerisIIOriginWired
                | Self::KerisIIOriginOmni
                | Self::KerisIIOriginKjpWired
                | Self::KerisIIOriginKjpOmni
                | Self::KerisWirelessAimpoint
                | Self::KerisWirelessAimpointWired
                | Self::KerisWirelessAimpointOmni
                | Self::StrixImpactIIIWirelessOmni
                | Self::TxGamingMini
                | Self::TxGamingMiniWired
                | Self::TufGamingMiniMiku
                | Self::TufGamingMiniMikuWired
        )
    }
    pub fn has_lift_off_setting(self) -> bool {
        !matches!(
            self,
            Self::BalteusQi
                | Self::Balteus
                | Self::BulwarkDock
                | Self::GladiusIICore
                | Self::GladiusIIWireless
                | Self::Md200
                | Self::Md301
                | Self::Md301Wired
                | Self::StrixArion
                | Self::StrixImpact
                | Self::StrixImpactII
                | Self::StrixImpactIIElectroPunk
                | Self::StrixImpactIIMoonlightWhite
                | Self::StrixImpactIII
                | Self::TufM3
                | Self::TufM3GenII
                | Self::TufM4Wireless
                | Self::TufM4WirelessCN
                | Self::TxGamingMini
                | Self::TxGamingMiniWired
                | Self::TufGamingMiniMiku
                | Self::TufGamingMiniMikuWired
                | Self::TufM5
        )
    }
    pub fn has_debounce_setting(self) -> bool {
        !matches!(
            self,
            Self::BalteusQi
                | Self::Balteus
                | Self::BulwarkDock
                | Self::ChakramCore
                | Self::HarpeAceMiniWired
                | Self::HarpeAceMiniOmni
                | Self::HarpeMiniCore
                | Self::HarpeIIAceWired
                | Self::HarpeIIAceWireless
                | Self::HarpeIIExtremeEdition20
                | Self::KerisIIAceWired
                | Self::KerisAceIIOmni
                | Self::KerisIIOriginWired
                | Self::KerisIIOriginOmni
                | Self::KerisIIOriginKjpWired
                | Self::KerisIIOriginKjpOmni
                | Self::Pugio
                | Self::SpathaX
                | Self::SpathaXWired
                | Self::StrixArion
                | Self::StrixImpactIII
                | Self::StrixImpactIIIWirelessOmni
                | Self::TufM4Air
        )
    }
    pub fn has_motion_sync(self) -> bool {
        matches!(
            self,
            Self::HarpeIIAceWired | Self::HarpeIIAceWireless | Self::HarpeIIExtremeEdition20
        )
    }
    pub fn has_zone_mode(self) -> bool {
        matches!(
            self,
            Self::HarpeIIAceWireless | Self::HarpeIIExtremeEdition20
        )
    }
    pub fn has_rgb(self) -> bool {
        !matches!(
            self,
            Self::Md200
                | Self::Md301
                | Self::Md301Wired
                | Self::StrixCarry
                | Self::TufM4Air
                | Self::TufM4Wireless
                | Self::TufM4WirelessCN
                | Self::TxGamingMini
                | Self::TxGamingMiniWired
        )
    }
    pub fn has_button_bindings(self) -> bool {
        !matches!(
            self,
            Self::BalteusQi | Self::Balteus | Self::BulwarkDock | Self::StrixArion
        )
    }
    pub fn profile_count(self) -> i32 {
        match self {
            Self::BalteusQi
            | Self::Balteus
            | Self::BulwarkDock
            | Self::GladiusIIOrigin
            | Self::GladiusIIOriginCod
            | Self::GladiusIIWireless
            | Self::StrixArion
            | Self::StrixImpact
            | Self::TufM3
            | Self::TufM3GenII => 1,
            Self::Chakram
            | Self::ChakramWired
            | Self::ChakramCore
            | Self::GladiusII
            | Self::GladiusIIOriginPink
            | Self::GladiusIICore
            | Self::KerisWireless
            | Self::Keris
            | Self::KerisWirelessWired
            | Self::KerisWirelessEvaEdition
            | Self::KerisWirelessEvaEditionWired
            | Self::Md301
            | Self::Md301Wired
            | Self::Pugio
            | Self::PugioII
            | Self::PugioIIWired
            | Self::StrixCarry
            | Self::StrixImpactII
            | Self::StrixImpactIIElectroPunk
            | Self::StrixImpactIIMoonlightWhite
            | Self::StrixImpactIII
            | Self::StrixImpactIIWireless
            | Self::StrixImpactIIWirelessWired
            | Self::TufM4Air
            | Self::TufM4Wireless
            | Self::TufM4WirelessCN
            | Self::TxGamingMini
            | Self::TxGamingMiniWired
            | Self::TufGamingMiniMiku
            | Self::TufGamingMiniMikuWired
            | Self::TufM5 => 3,
            Self::ChakramX
            | Self::ChakramXWired
            | Self::GladiusIIIAimpoint
            | Self::GladiusIIIAimpointWired
            | Self::GladiusIIIAimpointEva2
            | Self::GladiusIIIAimpointEva2Wired
            | Self::GladiusIIIAimpointOmni
            | Self::GladiusIIIWireless
            | Self::GladiusIIIWired
            | Self::GladiusIII
            | Self::HarpeAceAimLabEdition
            | Self::HarpeAceAimLabEditionWired
            | Self::HarpeAceAimLabEditionOmni
            | Self::HarpeAceExtremeWeird
            | Self::HarpeAceExtremeOmni
            | Self::HarpeAceMiniWired
            | Self::HarpeAceMiniOmni
            | Self::HarpeMiniCore
            | Self::HarpeIIAceWired
            | Self::HarpeIIAceWireless
            | Self::HarpeIIExtremeEdition20
            | Self::KerisIIAceWired
            | Self::KerisAceIIOmni
            | Self::KerisIIOriginWired
            | Self::KerisIIOriginOmni
            | Self::KerisIIOriginKjpWired
            | Self::KerisIIOriginKjpOmni
            | Self::KerisWirelessAimpoint
            | Self::KerisWirelessAimpointWired
            | Self::KerisWirelessAimpointOmni
            | Self::SpathaX
            | Self::SpathaXWired
            | Self::StrixImpactIIIWirelessOmni => 5,
            Self::Md200 => 4,
            Self::StrixEvolve => 2,
        }
    }
    pub fn dpi_profile_count(self) -> usize {
        match self {
            Self::BalteusQi | Self::Balteus | Self::BulwarkDock | Self::StrixArion => 0,
            Self::Chakram
            | Self::ChakramWired
            | Self::ChakramCore
            | Self::ChakramX
            | Self::ChakramXWired
            | Self::GladiusIICore
            | Self::GladiusIIIAimpoint
            | Self::GladiusIIIAimpointWired
            | Self::GladiusIIIAimpointEva2
            | Self::GladiusIIIAimpointEva2Wired
            | Self::GladiusIIIAimpointOmni
            | Self::GladiusIIIWireless
            | Self::GladiusIIIWired
            | Self::GladiusIII
            | Self::HarpeAceAimLabEdition
            | Self::HarpeAceAimLabEditionWired
            | Self::HarpeAceAimLabEditionOmni
            | Self::HarpeAceExtremeWeird
            | Self::HarpeAceExtremeOmni
            | Self::HarpeAceMiniWired
            | Self::HarpeAceMiniOmni
            | Self::HarpeMiniCore
            | Self::HarpeIIAceWired
            | Self::HarpeIIAceWireless
            | Self::HarpeIIExtremeEdition20
            | Self::KerisIIAceWired
            | Self::KerisAceIIOmni
            | Self::KerisIIOriginWired
            | Self::KerisIIOriginOmni
            | Self::KerisIIOriginKjpWired
            | Self::KerisIIOriginKjpOmni
            | Self::KerisWireless
            | Self::Keris
            | Self::KerisWirelessWired
            | Self::KerisWirelessEvaEdition
            | Self::KerisWirelessEvaEditionWired
            | Self::KerisWirelessAimpoint
            | Self::KerisWirelessAimpointWired
            | Self::KerisWirelessAimpointOmni
            | Self::PugioII
            | Self::PugioIIWired
            | Self::SpathaX
            | Self::SpathaXWired
            | Self::StrixImpactII
            | Self::StrixImpactIIElectroPunk
            | Self::StrixImpactIIMoonlightWhite
            | Self::StrixImpactIII
            | Self::StrixImpactIIIWirelessOmni
            | Self::StrixImpactIIWireless
            | Self::StrixImpactIIWirelessWired
            | Self::TufM3
            | Self::TufM3GenII
            | Self::TufM4Air
            | Self::TufM4Wireless
            | Self::TufM4WirelessCN
            | Self::TxGamingMini
            | Self::TxGamingMiniWired
            | Self::TufGamingMiniMiku
            | Self::TufGamingMiniMikuWired => 4,
            Self::GladiusIIOrigin
            | Self::GladiusII
            | Self::GladiusIIOriginPink
            | Self::GladiusIIOriginCod
            | Self::GladiusIIWireless
            | Self::Md200
            | Self::Pugio
            | Self::StrixCarry
            | Self::StrixEvolve
            | Self::StrixImpact
            | Self::TufM5 => 2,
            Self::Md301 | Self::Md301Wired => 3,
        }
    }
    pub fn dpi_increment(self) -> i32 {
        match self {
            Self::Chakram
            | Self::ChakramWired
            | Self::ChakramCore
            | Self::GladiusIIOrigin
            | Self::GladiusII
            | Self::GladiusIIOriginPink
            | Self::GladiusIIOriginCod
            | Self::GladiusIICore
            | Self::GladiusIIWireless
            | Self::KerisWireless
            | Self::Keris
            | Self::KerisWirelessWired
            | Self::KerisWirelessEvaEdition
            | Self::KerisWirelessEvaEditionWired
            | Self::PugioII
            | Self::PugioIIWired
            | Self::StrixEvolve
            | Self::StrixImpactII
            | Self::StrixImpactIIElectroPunk
            | Self::StrixImpactIIMoonlightWhite
            | Self::StrixImpactIIWireless
            | Self::StrixImpactIIWirelessWired
            | Self::TufM3
            | Self::TufM4Air
            | Self::TufM4Wireless
            | Self::TufM4WirelessCN
            | Self::TufM5 => 100,
            Self::HarpeIIExtremeEdition20 => 1,
            _ => 50,
        }
    }
    pub fn min_dpi(self) -> i32 {
        match self {
            Self::HarpeAceAimLabEdition
            | Self::HarpeAceAimLabEditionWired
            | Self::HarpeAceAimLabEditionOmni
            | Self::HarpeAceExtremeWeird
            | Self::HarpeAceExtremeOmni
            | Self::Pugio
            | Self::StrixCarry
            | Self::StrixEvolve => 50,
            _ => 100,
        }
    }
    pub fn max_dpi(self) -> i32 {
        match self {
            Self::Chakram
            | Self::ChakramWired
            | Self::ChakramCore
            | Self::GladiusIIWireless
            | Self::KerisWireless
            | Self::Keris
            | Self::KerisWirelessWired
            | Self::KerisWirelessEvaEdition
            | Self::KerisWirelessEvaEditionWired
            | Self::PugioII
            | Self::PugioIIWired
            | Self::StrixImpactIIWireless
            | Self::StrixImpactIIWirelessWired
            | Self::TufM4Air => 16_000,
            Self::ChakramX
            | Self::ChakramXWired
            | Self::GladiusIIIAimpoint
            | Self::GladiusIIIAimpointWired
            | Self::GladiusIIIAimpointEva2
            | Self::GladiusIIIAimpointEva2Wired
            | Self::GladiusIIIAimpointOmni
            | Self::HarpeAceAimLabEdition
            | Self::HarpeAceAimLabEditionWired
            | Self::HarpeAceAimLabEditionOmni
            | Self::KerisWirelessAimpoint
            | Self::KerisWirelessAimpointWired
            | Self::KerisWirelessAimpointOmni
            | Self::StrixImpactIIIWirelessOmni => 36_000,
            Self::GladiusIIOrigin
            | Self::GladiusII
            | Self::GladiusIIOriginPink
            | Self::GladiusIIOriginCod
            | Self::HarpeMiniCore
            | Self::StrixImpactIII
            | Self::TufM4Wireless
            | Self::TufM4WirelessCN
            | Self::TxGamingMini
            | Self::TxGamingMiniWired
            | Self::TufGamingMiniMiku
            | Self::TufGamingMiniMikuWired => 12_000,
            Self::GladiusIICore
            | Self::StrixImpactII
            | Self::StrixImpactIIElectroPunk
            | Self::StrixImpactIIMoonlightWhite
            | Self::TufM5 => 6_200,
            Self::GladiusIIIWireless | Self::GladiusIIIWired | Self::GladiusIII => 26_000,
            Self::HarpeAceExtremeWeird
            | Self::HarpeAceExtremeOmni
            | Self::HarpeAceMiniWired
            | Self::HarpeAceMiniOmni
            | Self::HarpeIIAceWired
            | Self::HarpeIIAceWireless
            | Self::KerisIIAceWired
            | Self::KerisAceIIOmni
            | Self::KerisIIOriginWired
            | Self::KerisIIOriginOmni
            | Self::KerisIIOriginKjpWired
            | Self::KerisIIOriginKjpOmni => 42_000,
            Self::HarpeIIExtremeEdition20 => 65_000,
            Self::Md200 => 4_200,
            Self::Md301 | Self::Md301Wired | Self::TufM3GenII => 8_000,
            Self::Pugio | Self::StrixCarry | Self::StrixEvolve => 7_200,
            Self::SpathaX | Self::SpathaXWired => 19_000,
            Self::StrixImpact => 5_000,
            Self::TufM3 => 7_000,
            _ => 2000,
        }
    }
    pub fn max_acceleration(self) -> i32 {
        match self {
            Self::HarpeAceAimLabEdition
            | Self::HarpeAceAimLabEditionWired
            | Self::HarpeAceAimLabEditionOmni
            | Self::HarpeAceExtremeWeird
            | Self::HarpeAceExtremeOmni => 9,
            _ => 0,
        }
    }
    pub fn max_deceleration(self) -> i32 {
        match self {
            Self::HarpeAceAimLabEdition
            | Self::HarpeAceAimLabEditionWired
            | Self::HarpeAceAimLabEditionOmni
            | Self::HarpeAceExtremeWeird
            | Self::HarpeAceExtremeOmni => 9,
            _ => 0,
        }
    }
    pub fn angle_tuning_min(self) -> i32 {
        match self {
            Self::HarpeAceAimLabEdition
            | Self::HarpeAceAimLabEditionWired
            | Self::HarpeAceAimLabEditionOmni
            | Self::HarpeAceExtremeWeird
            | Self::HarpeAceExtremeOmni => -30,
            _ => -20,
        }
    }
    pub fn angle_tuning_max(self) -> i32 {
        match self {
            Self::HarpeAceAimLabEdition
            | Self::HarpeAceAimLabEditionWired
            | Self::HarpeAceAimLabEditionOmni
            | Self::HarpeAceExtremeWeird
            | Self::HarpeAceExtremeOmni => 30,
            _ => 20,
        }
    }
    pub fn angle_tuning_step(self) -> i32 {
        match self {
            Self::HarpeAceMiniWired
            | Self::HarpeAceMiniOmni
            | Self::HarpeMiniCore
            | Self::KerisIIAceWired
            | Self::KerisAceIIOmni
            | Self::KerisIIOriginWired
            | Self::KerisIIOriginOmni
            | Self::KerisIIOriginKjpWired
            | Self::KerisIIOriginKjpOmni
            | Self::StrixImpactIIIWirelessOmni => 5,
            _ => 1,
        }
    }
    pub fn low_battery_warning_step(self) -> i32 {
        match self {
            Self::Chakram
            | Self::ChakramWired
            | Self::GladiusIIWireless
            | Self::PugioII
            | Self::PugioIIWired => 25,
            _ => 10,
        }
    }
    pub fn low_battery_warning_max(self) -> i32 {
        match self {
            Self::Chakram | Self::ChakramWired | Self::PugioII | Self::PugioIIWired => 100,
            _ => 50,
        }
    }
    pub fn max_brightness(self) -> i32 {
        match self {
            Self::BalteusQi
            | Self::Balteus
            | Self::Chakram
            | Self::ChakramWired
            | Self::ChakramCore
            | Self::GladiusIIOrigin
            | Self::GladiusII
            | Self::GladiusIIOriginPink
            | Self::GladiusIIOriginCod
            | Self::GladiusIICore
            | Self::GladiusIIWireless
            | Self::KerisWireless
            | Self::Keris
            | Self::KerisWirelessWired
            | Self::KerisWirelessEvaEdition
            | Self::KerisWirelessEvaEditionWired
            | Self::Pugio
            | Self::PugioII
            | Self::PugioIIWired
            | Self::StrixEvolve
            | Self::StrixImpact
            | Self::StrixImpactII
            | Self::StrixImpactIIElectroPunk
            | Self::StrixImpactIIMoonlightWhite
            | Self::StrixImpactIIWireless
            | Self::StrixImpactIIWirelessWired
            | Self::TufM3
            | Self::TufM5 => 4,
            _ => 100,
        }
    }
    pub fn packet_size(self) -> usize {
        match self {
            Self::GladiusIIIAimpointOmni
            | Self::HarpeAceAimLabEditionOmni
            | Self::HarpeAceExtremeOmni
            | Self::HarpeAceMiniWired
            | Self::HarpeAceMiniOmni
            | Self::HarpeMiniCore
            | Self::HarpeIIAceWired
            | Self::HarpeIIAceWireless
            | Self::HarpeIIExtremeEdition20
            | Self::KerisAceIIOmni
            | Self::KerisIIOriginWired
            | Self::KerisIIOriginOmni
            | Self::KerisIIOriginKjpWired
            | Self::KerisIIOriginKjpOmni
            | Self::KerisWirelessAimpointOmni
            | Self::StrixImpactIIIWirelessOmni => 64,
            _ => 65,
        }
    }
    pub fn polling_rates(self, booster: bool) -> &'static [u8] {
        match self {
            Self::BalteusQi | Self::Balteus | Self::BulwarkDock | Self::StrixArion => &[],
            Self::Chakram
            | Self::ChakramWired
            | Self::ChakramCore
            | Self::GladiusIIOrigin
            | Self::GladiusII
            | Self::GladiusIIOriginPink
            | Self::GladiusIIOriginCod
            | Self::GladiusIICore
            | Self::GladiusIIIWireless
            | Self::GladiusIIIWired
            | Self::GladiusIII
            | Self::GladiusIIWireless
            | Self::KerisWireless
            | Self::Keris
            | Self::KerisWirelessWired
            | Self::KerisWirelessEvaEdition
            | Self::KerisWirelessEvaEditionWired
            | Self::Md301
            | Self::Md301Wired
            | Self::Pugio
            | Self::PugioII
            | Self::PugioIIWired
            | Self::StrixCarry
            | Self::StrixEvolve
            | Self::StrixImpact
            | Self::StrixImpactII
            | Self::StrixImpactIIElectroPunk
            | Self::StrixImpactIIMoonlightWhite
            | Self::StrixImpactIII
            | Self::StrixImpactIIIWirelessOmni
            | Self::StrixImpactIIWireless
            | Self::StrixImpactIIWirelessWired
            | Self::TufM3
            | Self::TufM3GenII
            | Self::TufM4Air
            | Self::TufM4Wireless
            | Self::TufM4WirelessCN
            | Self::TxGamingMini
            | Self::TxGamingMiniWired
            | Self::TufGamingMiniMiku
            | Self::TufGamingMiniMikuWired
            | Self::TufM5 => &[0, 1, 2, 3],
            Self::ChakramX | Self::SpathaX | Self::SpathaXWired => &[1, 2, 3],
            Self::ChakramXWired => &[1, 2, 3, 4, 5, 6],
            Self::GladiusIIIAimpoint
            | Self::GladiusIIIAimpointWired
            | Self::GladiusIIIAimpointEva2
            | Self::GladiusIIIAimpointEva2Wired
            | Self::GladiusIIIAimpointOmni
            | Self::HarpeAceAimLabEdition
            | Self::HarpeAceAimLabEditionWired
            | Self::HarpeAceAimLabEditionOmni
            | Self::HarpeAceExtremeWeird
            | Self::HarpeAceExtremeOmni
            | Self::HarpeAceMiniWired
            | Self::HarpeAceMiniOmni
            | Self::HarpeMiniCore
            | Self::KerisIIAceWired
            | Self::KerisAceIIOmni
            | Self::KerisIIOriginWired
            | Self::KerisIIOriginOmni
            | Self::KerisIIOriginKjpWired
            | Self::KerisIIOriginKjpOmni
            | Self::KerisWirelessAimpoint
            | Self::KerisWirelessAimpointWired
            | Self::KerisWirelessAimpointOmni => {
                if booster {
                    &[0, 1, 2, 3, 4, 5, 6]
                } else {
                    &[0, 1, 2, 3]
                }
            }
            Self::HarpeIIAceWired | Self::HarpeIIAceWireless | Self::HarpeIIExtremeEdition20 => {
                &[0, 1, 2, 3, 4, 5, 6]
            }
            Self::Md200 => &[0, 1],
        }
    }
    pub fn lighting_zones(self) -> &'static [LightingZone] {
        match self {
            Self::Chakram
            | Self::ChakramWired
            | Self::ChakramX
            | Self::ChakramXWired
            | Self::GladiusIIOrigin
            | Self::GladiusII
            | Self::GladiusIIOriginCod
            | Self::GladiusIIIAimpoint
            | Self::GladiusIIIAimpointWired
            | Self::GladiusIIIAimpointOmni
            | Self::GladiusIIIWireless
            | Self::GladiusIIIWired
            | Self::GladiusIII
            | Self::KerisIIOriginWired
            | Self::KerisIIOriginOmni
            | Self::KerisIIOriginKjpWired
            | Self::KerisIIOriginKjpOmni
            | Self::Pugio
            | Self::PugioII
            | Self::PugioIIWired
            | Self::SpathaX
            | Self::SpathaXWired
            | Self::StrixImpactII
            | Self::StrixImpactIIElectroPunk
            | Self::StrixImpactIIMoonlightWhite => &[
                LightingZone::Logo,
                LightingZone::Scrollwheel,
                LightingZone::Underglow,
            ],
            Self::ChakramCore
            | Self::GladiusIICore
            | Self::GladiusIIWireless
            | Self::KerisWireless
            | Self::Keris
            | Self::KerisWirelessWired
            | Self::KerisWirelessEvaEdition
            | Self::KerisWirelessEvaEditionWired
            | Self::StrixImpactIII
            | Self::StrixImpactIIWireless
            | Self::StrixImpactIIWirelessWired => &[LightingZone::Logo, LightingZone::Scrollwheel],
            Self::GladiusIIOriginPink => &[LightingZone::Scrollwheel, LightingZone::Underglow],
            Self::HarpeAceAimLabEdition
            | Self::HarpeAceAimLabEditionWired
            | Self::HarpeAceAimLabEditionOmni
            | Self::HarpeAceExtremeWeird
            | Self::HarpeAceExtremeOmni
            | Self::HarpeAceMiniWired
            | Self::HarpeAceMiniOmni
            | Self::HarpeMiniCore
            | Self::HarpeIIAceWired
            | Self::HarpeIIAceWireless
            | Self::HarpeIIExtremeEdition20
            | Self::StrixImpactIIIWirelessOmni => &[LightingZone::Scrollwheel],
            _ => &[LightingZone::Logo],
        }
    }
    pub fn supports_lighting_mode(self, mode: u8) -> bool {
        match self {
            Self::BalteusQi | Self::Balteus => matches!(mode, 0 | 1 | 2 | 3 | 5),
            Self::BulwarkDock => matches!(mode, 0..=3),
            Self::ChakramCore
            | Self::GladiusIICore
            | Self::StrixEvolve
            | Self::StrixImpact
            | Self::StrixImpactII
            | Self::StrixImpactIIElectroPunk
            | Self::StrixImpactIIMoonlightWhite
            | Self::TufM3
            | Self::TufM3GenII
            | Self::TufM5 => matches!(mode, 0 | 1 | 2 | 4),
            Self::GladiusIIOrigin
            | Self::GladiusII
            | Self::GladiusIIOriginPink
            | Self::GladiusIIOriginCod
            | Self::GladiusIII
            | Self::Pugio => matches!(mode, 0..=5),
            Self::GladiusIIIAimpointEva2 | Self::GladiusIIIAimpointEva2Wired => {
                matches!(mode, 0 | 1 | 2 | 4 | 5 | 6)
            }
            Self::GladiusIIWireless => matches!(mode, 0 | 1 | 2 | 4 | 6),
            Self::HarpeAceAimLabEdition
            | Self::HarpeAceAimLabEditionWired
            | Self::HarpeAceAimLabEditionOmni
            | Self::HarpeAceExtremeWeird
            | Self::HarpeAceExtremeOmni
            | Self::HarpeAceMiniWired
            | Self::HarpeAceMiniOmni
            | Self::HarpeIIAceWired
            | Self::HarpeIIAceWireless
            | Self::HarpeIIExtremeEdition20
            | Self::KerisWireless
            | Self::Keris
            | Self::KerisWirelessWired
            | Self::KerisWirelessEvaEdition
            | Self::KerisWirelessEvaEditionWired
            | Self::StrixImpactIIIWirelessOmni
            | Self::StrixImpactIIWireless
            | Self::StrixImpactIIWirelessWired => matches!(mode, 0 | 1 | 2 | 4 | 6 | 0xf0),
            Self::HarpeMiniCore => (matches!(mode, 0 | 1 | 2 | 4 | 6 | 0xf0)) && mode != 6,
            Self::KerisIIAceWired
            | Self::KerisAceIIOmni
            | Self::KerisIIOriginWired
            | Self::KerisIIOriginOmni
            | Self::KerisIIOriginKjpWired
            | Self::KerisIIOriginKjpOmni => matches!(mode, 0 | 1 | 2 | 6 | 4 | 0xf0),
            Self::KerisWirelessAimpoint
            | Self::KerisWirelessAimpointWired
            | Self::KerisWirelessAimpointOmni => matches!(mode, 0 | 1 | 2 | 6 | 4),
            Self::StrixArion => matches!(mode, 0 | 2 | 3),
            Self::StrixImpactIII => matches!(mode, 0 | 1 | 2 | 4 | 0xf0),
            _ => true,
        }
    }
}
