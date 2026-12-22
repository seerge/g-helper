//! AsusMouse.cs 的 Get*LightingModePacket、ParseLightingSetting 与 Aura 同步。
//! 型号分支来自 Models/ 下各型号的对应方法，含 Arion 的纯寄存器载荷。

use super::dpi::{argb, rgb};
use super::{Mouse, MouseModel::*};

#[repr(u8)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LightingZone {
    Logo = 0,
    Scrollwheel = 1,
    Underglow = 2,
    All = 3,
    Dock = 4,
}

pub const LIGHTING_OFF: u8 = 0xf0;
pub const LIGHTING_STATIC: u8 = 0;
pub const LIGHTING_BREATHING: u8 = 1;
pub const LIGHTING_COLOR_CYCLE: u8 = 2;
pub const LIGHTING_RAINBOW: u8 = 3;
pub const LIGHTING_REACT: u8 = 4;
pub const LIGHTING_COMET: u8 = 5;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Lighting {
    pub mode: u8,
    pub brightness: i32,
    pub argb: u32,
    pub random: bool,
    pub speed: u8,
    pub direction: u8,
}

impl Default for Lighting {
    fn default() -> Self {
        Self {
            mode: 0,
            brightness: 25,
            argb: 0xffff_0000,
            random: false,
            speed: 7,
            direction: 0,
        }
    }
}

impl Lighting {
    pub fn export(self) -> [u8; 12] {
        let mut blob = [0; 12];
        blob[0] = self.mode;
        blob[1..5].copy_from_slice(&self.brightness.to_le_bytes());
        blob[5..9].copy_from_slice(&self.argb.to_le_bytes());
        blob[9..].copy_from_slice(&[u8::from(self.random), self.speed, self.direction]);
        blob
    }

    pub fn import(blob: &[u8]) -> Option<Self> {
        let [mode, a, b, c, d, e, f, g, h, random, speed, direction] =
            *<&[u8; 12]>::try_from(blob).ok()?;
        Some(Self {
            mode,
            brightness: i32::from_le_bytes([a, b, c, d]),
            argb: u32::from_le_bytes([e, f, g, h]),
            random: random != 0,
            speed,
            direction,
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LightingPlan {
    Hid {
        setting: Lighting,
        packets: Vec<Vec<u8>>,
    },
    Arion {
        writes: [ArionRegister; 6],
        config_blob_on_success: [u8; 12],
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ArionRegister {
    pub address: u16,
    pub data: Vec<u8>,
}

impl ArionRegister {
    pub fn scsi_packet(&self) -> Vec<u8> {
        let mut buf = vec![0; 56 + self.data.len()];
        buf[0] = 56;
        buf[6] = 16;
        buf[12..16].copy_from_slice(&(self.data.len() as u32).to_le_bytes());
        buf[16] = 2;
        buf[24] = 56;
        let [hi, lo] = self.address.to_be_bytes();
        buf[36..41].copy_from_slice(&[0xec, 0x41, 0x53, hi, lo]);
        buf[49] = self.data.len() as u8;
        buf[56..].copy_from_slice(&self.data);
        buf
    }
}

pub const ARION_SCSI_CONTROL_CODE: u32 = 0x4d004;

pub fn arion_write_succeeded(io_succeeded: bool, response: &[u8]) -> bool {
    io_succeeded && response.get(2) == Some(&0)
}

pub fn arion_register_plan(setting: Lighting) -> LightingPlan {
    let mode = match setting.mode {
        0 => 1,
        2 => 4,
        3 => 5,
        _ => 0,
    };
    let speed = match setting.speed {
        9 => 4,
        5 => 0,
        _ => 2,
    };
    let [r, g, b] = rgb(setting.argb);
    let scale = |component| ((i32::from(component).wrapping_mul(setting.brightness)) / 100) as u8;
    let colors = [scale(r), scale(b), scale(g)].repeat(4);
    let writes = [
        (0x8160, colors),
        (0x8020, vec![0]),
        (0x8021, vec![mode]),
        (0x8022, vec![speed]),
        (0x8023, vec![setting.direction]),
        (0x80a0, vec![1]),
    ]
    .map(|(address, data)| ArionRegister { address, data });
    LightingPlan::Arion {
        writes,
        config_blob_on_success: setting.export(),
    }
}

#[allow(clippy::chunks_exact_to_as_chunks)]
pub fn arion_restore_lighting(saved_hex: Option<&str>) -> Option<LightingPlan> {
    let hex = saved_hex?.as_bytes();
    if hex.len() != 24 {
        return None;
    }
    let mut blob = [0; 12];
    for (out, pair) in blob.iter_mut().zip(hex.chunks_exact(2)) {
        let hi = char::from(pair[0]).to_digit(16)?;
        let lo = char::from(pair[1]).to_digit(16)?;
        *out = (hi * 16 + lo) as u8;
    }
    Some(arion_register_plan(Lighting::import(&blob)?))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuraLighting {
    Breathing,
    ColorCycle,
    Rainbow,
    Comet,
    Other,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuraAnimationSpeed {
    Slow,
    Fast,
    Other,
}

impl Mouse {
    fn legacy_rainbow(self) -> bool {
        matches!(
            self.model,
            GladiusII | GladiusIIOrigin | GladiusIIOriginCod | GladiusIIWireless | Pugio
        )
    }

    fn validate_legacy_direction(self) -> bool {
        matches!(
            self.model,
            Chakram | ChakramWired | ChakramCore | PugioII | PugioIIWired
        )
    }

    fn simple_packed_lighting(self) -> bool {
        matches!(
            self.model,
            StrixImpactII
                | GladiusIICore
                | StrixImpactIIElectroPunk
                | StrixImpactIIMoonlightWhite
                | StrixImpactIIWireless
                | StrixImpactIIWirelessWired
        )
    }

    pub fn packed_lighting(self) -> bool {
        self.simple_packed_lighting()
            || self.legacy_rainbow()
            || self.validate_legacy_direction()
            || matches!(self.model, StrixImpact | GladiusIIOriginPink)
    }

    fn remaps_react(self) -> bool {
        matches!(
            self.model,
            TufM3
                | TufM3GenII
                | TufM5
                | ChakramCore
                | StrixImpactII
                | GladiusIICore
                | StrixImpactIIElectroPunk
                | StrixImpactIIMoonlightWhite
        )
    }

    pub fn lighting_zone_index(self, zone: LightingZone) -> usize {
        if zone == LightingZone::All {
            return 0;
        }
        self.model
            .lighting_zones()
            .iter()
            .position(|z| *z == zone)
            .unwrap_or(0)
    }

    pub fn cached_lighting(
        self,
        zones: &[Option<Lighting>],
        zone: LightingZone,
    ) -> Option<Lighting> {
        zones.get(self.lighting_zone_index(zone)).copied().flatten()
    }

    pub fn lighting_zoned(zones: &[Option<Lighting>]) -> bool {
        zones.windows(2).any(|w| w[0].is_none() || w[0] != w[1])
    }

    pub fn lighting_supported_in_zone(self, mode: u8, zone: LightingZone) -> bool {
        zone == LightingZone::All
            || matches!(mode, 0 | 1 | 2 | 4)
            || matches!(
                self.model,
                KerisIIOriginWired
                    | KerisIIOriginOmni
                    | KerisIIOriginKjpWired
                    | KerisIIOriginKjpOmni
            )
    }

    pub fn lighting_supports_random(self, mode: u8) -> bool {
        if matches!(self.model, Balteus | BalteusQi) {
            mode == 1
        } else {
            mode == 5
        }
    }

    pub fn lighting_supports_direction(self, mode: u8) -> bool {
        !matches!(self.model, Balteus | BalteusQi) && matches!(mode, 3 | 5)
    }

    pub fn lighting_supports_speed(self, mode: u8) -> bool {
        match self.model {
            Balteus | BalteusQi | BulwarkDock => false,
            StrixArion => mode != 0,
            _ => mode == 3,
        }
    }

    pub fn lighting_read_packet(self, zone: LightingZone) -> Option<Vec<u8>> {
        if !self.model.has_rgb() || self.model == StrixArion {
            return None;
        }
        if self.packed_lighting() {
            return Some(vec![0, 0x12, 3, 0]);
        }
        Some(vec![
            self.report_id,
            0x12,
            3,
            self.lighting_zone_index(zone) as u8,
        ])
    }

    fn lighting_mode_index(self, mode: u8) -> u8 {
        if self.remaps_react() && mode == 4 {
            return 3;
        }
        match (self.model, mode) {
            (BulwarkDock, 2) => 4,
            (BulwarkDock, 3) => 5,
            (
                KerisWireless
                | Keris
                | KerisWirelessWired
                | KerisWirelessEvaEdition
                | KerisWirelessEvaEditionWired
                | StrixImpactIIWireless
                | StrixImpactIIWirelessWired,
                LIGHTING_OFF,
            ) => 0xff,
            _ => mode,
        }
    }

    fn lighting_mode_from_index(self, index: u8) -> u8 {
        if self.remaps_react() && index == 3 {
            return 4;
        }
        if index <= 6
            && (!matches!(self.model, Balteus | BalteusQi)
                || self.model.supports_lighting_mode(index))
        {
            index
        } else {
            LIGHTING_OFF
        }
    }

    fn lighting_packet(self, mut setting: Lighting, zone: LightingZone) -> (Lighting, Vec<u8>) {
        let id = self.report_id;
        let max = self.model.max_brightness();
        let mode = setting.mode;
        let [r, g, b] = rgb(setting.argb);
        let mode_index = self.lighting_mode_index(mode);
        match self.model {
            Balteus | BalteusQi => {
                let speed = match mode {
                    0 => 0,
                    3 => 14,
                    5 => 2,
                    _ => 1,
                };
                let pattern = match mode {
                    1 => {
                        if setting.random {
                            2
                        } else {
                            0
                        }
                    }
                    3 => 0x71,
                    5 => 1,
                    _ => 0xff,
                };
                let mut p = vec![
                    id,
                    0x51,
                    0x28,
                    0,
                    0,
                    mode_index,
                    speed,
                    setting.brightness.min(max) as u8,
                    pattern,
                    0,
                ];
                if mode == 3 {
                    p.extend([
                        0xf5, 0, 0xff, 0, 6, 0xff, 0, 0xfa, 0xff, 1, 0xff, 0, 0xff, 0xf6, 0, 0xff,
                        0x78, 7, 0xff, 0, 0x0d,
                    ]);
                } else {
                    p.extend([r, g, b]);
                }
                return (setting, p);
            }
            BulwarkDock => {
                let direction = if self.lighting_supports_direction(mode) {
                    u8::from(setting.direction == 0)
                } else {
                    0xff
                };
                return (
                    setting,
                    vec![
                        id,
                        0x51,
                        0,
                        0,
                        0,
                        mode_index,
                        setting.brightness.min(max) as u8,
                        r,
                        g,
                        b,
                        0,
                        0,
                        0,
                        if mode == 0 { 0xff } else { 1 },
                        0,
                        0,
                        direction,
                    ],
                );
            }
            StrixImpact => {
                return (
                    setting,
                    vec![
                        id,
                        0x51,
                        0x28,
                        0,
                        0,
                        mode_index,
                        setting.brightness as u8,
                        r,
                        g,
                        b,
                    ],
                );
            }
            _ => {}
        }

        if self.model == GladiusIIOriginPink {
            let speed = if mode == 3 {
                match setting.speed {
                    9 => 0x8c,
                    5 => 0x3f,
                    _ => 0x64,
                }
            } else {
                0
            };
            let direction = if self.lighting_supports_direction(mode) {
                setting.direction
            } else {
                0
            };
            let random = u8::from(setting.random && self.lighting_supports_random(mode));
            return (
                setting,
                vec![
                    id,
                    0x51,
                    0x28,
                    zone as u8,
                    0,
                    mode_index,
                    setting.brightness as u8,
                    0,
                    r,
                    g,
                    b,
                    0,
                    0,
                    0,
                    direction,
                    random,
                    speed,
                ],
            );
        }

        if self.legacy_rainbow() && mode == 3 {
            let speed = match setting.speed {
                5 => 0x8c,
                7 => 0x64,
                _ => 0x3f,
            };
            return (
                setting,
                vec![
                    id,
                    0x51,
                    0x28,
                    zone as u8,
                    0,
                    mode_index,
                    setting.brightness as u8,
                    0xff,
                    0,
                    0,
                    setting.direction,
                    0,
                    speed,
                ],
            );
        }

        if !(0..=max).contains(&setting.brightness) {
            setting.brightness = max / 4;
        }
        if !self.model.supports_lighting_mode(mode) {
            setting.mode = 2;
        }
        let mode = setting.mode;
        let direction = if self.lighting_supports_direction(mode) {
            setting.direction
        } else {
            0
        };
        let speed = if self.lighting_supports_speed(mode) {
            setting.speed
        } else {
            0
        };
        let random = u8::from(setting.random && self.lighting_supports_random(mode));
        (
            setting,
            vec![
                id,
                0x51,
                0x28,
                zone as u8,
                0,
                self.lighting_mode_index(mode),
                setting.brightness as u8,
                r,
                g,
                b,
                direction,
                random,
                speed,
            ],
        )
    }

    pub fn plan_lighting(
        self,
        setting: Option<Lighting>,
        zone: LightingZone,
    ) -> Option<LightingPlan> {
        if !self.model.has_rgb() {
            return None;
        }
        let setting = setting?;
        if self.model == StrixArion {
            return Some(arion_register_plan(setting));
        }
        let (setting, packet) = self.lighting_packet(setting, zone);
        Some(LightingPlan::Hid {
            setting,
            packets: self.with_save(packet),
        })
    }

    pub fn parse_lighting(self, packet: &[u8], zone: LightingZone) -> Option<Lighting> {
        if packet.get(1..3)? != [0x12, 3] {
            return None;
        }
        if matches!(self.model, Balteus | BalteusQi) {
            let mode = *packet.get(5)?;
            return Some(Lighting {
                mode: self.lighting_mode_from_index(mode),
                brightness: i32::from(*packet.get(7)?).min(self.model.max_brightness()),
                random: mode == 1 && *packet.get(8)? == 2,
                argb: argb(packet.get(10..13)?.try_into().ok()?),
                ..Lighting::default()
            });
        }
        let packed = self.packed_lighting();
        let pink = self.model == GladiusIIOriginPink;
        let offset = if pink {
            14 + zone as usize * 9
        } else if packed {
            5 + zone as usize * 5
        } else {
            5
        };
        let color = offset + if pink { 3 } else { 2 };
        let mut setting = Lighting {
            mode: self.lighting_mode_from_index(*packet.get(offset)?),
            brightness: i32::from(*packet.get(offset + 1)?),
            argb: argb(packet.get(color..color + 3)?.try_into().ok()?),
            ..Lighting::default()
        };
        if self.simple_packed_lighting() {
            return Some(setting);
        }
        let flags = if pink {
            32
        } else if packed {
            21
        } else {
            11
        };
        if self.lighting_supports_direction(setting.mode) {
            setting.direction = *packet.get(flags)?;
            if self.validate_legacy_direction() && setting.direction > 1 {
                setting.direction = 0;
            }
        }
        setting.random =
            self.lighting_supports_random(setting.mode) && *packet.get(flags + 1)? == 1;
        setting.speed = if pink && *packet.get(12)? == 3 {
            match *packet.get(34)? {
                0x3f => 5,
                0x8c => 9,
                _ => 7,
            }
        } else if self.lighting_supports_speed(setting.mode) {
            match *packet.get(flags + 2)? {
                value @ (5 | 7 | 9) => value,
                _ => 7,
            }
        } else {
            7
        };
        Some(setting)
    }

    pub fn sync_aura_lighting(
        self,
        ready: bool,
        cached: Option<Lighting>,
        aura: AuraLighting,
        argb: u32,
        speed: AuraAnimationSpeed,
    ) -> Option<LightingPlan> {
        if !self.model.has_rgb() || !ready {
            return None;
        }
        let mut mode = match aura {
            AuraLighting::Breathing => 1,
            AuraLighting::ColorCycle => 2,
            AuraLighting::Rainbow => 3,
            AuraLighting::Comet => 5,
            AuraLighting::Other => 0,
        };
        if mode == 3 && !self.model.supports_lighting_mode(mode) {
            mode = 2;
        }
        if !self.model.supports_lighting_mode(mode) {
            return None;
        }
        let mut setting = cached?;
        setting.mode = mode;
        if matches!(mode, 0 | 1 | 4 | 5) {
            setting.argb = argb;
        }
        if self.lighting_supports_speed(mode) {
            setting.speed = match speed {
                AuraAnimationSpeed::Slow => 9,
                AuraAnimationSpeed::Fast => 5,
                _ => 7,
            };
        }
        self.plan_lighting(Some(setting), LightingZone::All)
    }

    pub fn direct_color_packet(
        self,
        ready: bool,
        other_io_busy: bool,
        elapsed_ms: i64,
        streaming_busy: bool,
        cached: Option<Lighting>,
        argb: u32,
    ) -> Option<Vec<u8>> {
        if !self.model.has_rgb() || !ready || other_io_busy || elapsed_ms < 200 || streaming_busy {
            return None;
        }
        let setting = Lighting {
            argb,
            brightness: cached.map_or(25, |s| s.brightness),
            ..Lighting::default()
        };
        let bytes = if self.model == StrixArion {
            setting.export().to_vec()
        } else {
            self.lighting_packet(setting, LightingZone::All).1
        };
        Some(self.padded_packet(bytes))
    }
}
