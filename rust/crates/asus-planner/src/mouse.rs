//! 固定上游 `app/Peripherals/Mouse/AsusMouse.cs` 及 `Models/*.cs` 的纯报文与状态决策。
//! 依据 Get*Packet、Parse*、Import/Export 和对应 Set*/Read* 方法。
//! 报文与跟随动作仅为数据。设备枚举、连接、日志、事件派发和实际读写均在范围之外。

mod bindings;
mod dpi;
mod lighting;
mod models;
mod profile;
#[cfg(test)]
mod tests;

pub use bindings::*;
pub use dpi::*;
pub use lighting::*;
pub use models::{ALL_MOUSE_MODELS, MouseModel};
pub use profile::*;

use MouseModel::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Mouse {
    pub model: MouseModel,
    pub report_id: u8,
    pub booster: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReadSetting {
    Battery,
    Profile,
    Dpi,
    DpiColors,
    Polling,
    LiftOff,
    Debounce,
    Acceleration,
    Lighting(LightingZone),
    MotionSync,
    ZoneMode,
    Bindings(u8),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadRequest {
    pub bytes: Vec<u8>,
    pub match_length: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResponseKind {
    Matched,
    Error,
    Empty,
    Other,
    Truncated,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReadStage {
    Initial,
    DrainUnexpected,
}

pub const RESPONSE_ATTEMPTS: u8 = 3;
pub const USB_TIMEOUT_MS: u16 = 300;
pub const POLLING_HZ: [u32; 8] = [125, 250, 500, 1000, 2000, 4000, 8000, 16000];

/// 移植 WriteForResponseImpl 的判定顺序。进入补读后只匹配报文头。
pub fn classify_response(
    padded_request: &[u8],
    response: &[u8],
    match_length: usize,
    stage: ReadStage,
) -> ResponseKind {
    if stage == ReadStage::Initial {
        if response.get(1..3) == Some(&[0xff, 0xaa]) {
            return ResponseKind::Error;
        }
        if response.get(1..4) == Some(&[0, 0, 0]) {
            return ResponseKind::Empty;
        }
    }
    let length = if match_length >= 4 || stage == ReadStage::Initial {
        4
    } else {
        3
    };
    if response.len() < length {
        return ResponseKind::Truncated;
    }
    let prefix = if match_length >= 4 { 4 } else { 3 };
    match padded_request.get(..prefix) {
        Some(expected) if response.starts_with(expected) => ResponseKind::Matched,
        Some(_) => ResponseKind::Other,
        None => ResponseKind::Truncated,
    }
}

/// 一次写入后最多补读的次数。上游 `WriteForResponseImpl` 对错位报文会无限补读，
/// Rust 侧加上上限，避免设备持续回送其他报文时卡住刷新线程。
pub const DRAIN_READ_LIMIT: usize = 3;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExchangeStep {
    /// 最后一条响应可交给解析函数。错误头 `FF AA` 也在此列，由各解析函数按上游回退。
    Accept,
    /// 继续读取下一条响应。
    ReadAgain,
    /// 放弃本次写入的结果。
    Discard,
}

/// 按 `WriteForResponseImpl` 的顺序判断一次写入后读到的响应序列：首条响应
/// 检查错误头和空包，之后只按报文头匹配，补读次数受 `DRAIN_READ_LIMIT` 限制。
pub fn response_exchange_step(
    padded_request: &[u8],
    responses: &[&[u8]],
    match_length: usize,
) -> ExchangeStep {
    let Some((last, earlier)) = responses.split_last() else {
        return ExchangeStep::ReadAgain;
    };
    let stage = if earlier.is_empty() {
        ReadStage::Initial
    } else {
        ReadStage::DrainUnexpected
    };
    match classify_response(padded_request, last, match_length, stage) {
        ResponseKind::Matched | ResponseKind::Error => ExchangeStep::Accept,
        ResponseKind::Empty => ExchangeStep::Discard,
        ResponseKind::Other | ResponseKind::Truncated if earlier.len() < DRAIN_READ_LIMIT => {
            ExchangeStep::ReadAgain
        }
        ResponseKind::Other | ResponseKind::Truncated => ExchangeStep::Discard,
    }
}

pub fn event_requests_profile_read(buffer: &[u8], count: usize) -> bool {
    count >= 3 && buffer.get(1..3).is_some_and(|h| h[0] == 0x12 && h[1] != 1)
}

pub fn profile_change_notified(before: (i32, i32), after: (i32, i32)) -> bool {
    before != after
}

fn field(packet: &[u8], header: &[u8], offset: usize, fallback: u8) -> Option<u8> {
    if packet.get(1..1 + header.len())? == header {
        packet.get(offset).copied()
    } else {
        Some(fallback)
    }
}

fn le_word(packet: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        packet.get(offset..offset + 2)?.try_into().ok()?,
    ))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BatteryState {
    pub percent: Option<i32>,
    pub charging: Option<bool>,
    pub ready: Option<bool>,
    pub power_off: Option<u8>,
    pub low_warning: Option<i32>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ActiveProfile {
    pub profile: i32,
    pub dpi_profile: Option<i32>,
    pub dpi_count: Option<u8>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PollingState {
    pub rate: u8,
    pub angle_snapping: Option<bool>,
    pub angle_degrees: Option<i16>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SensorSetting {
    Polling(u8),
    AngleSnapping(bool),
    AngleDegrees(i16),
    Acceleration(i32),
    Deceleration(i32),
    LiftOff(u8),
    Debounce(u8),
    MotionSync { enabled: bool, polling: u8 },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ZoneMode {
    pub enabled: bool,
    pub polling: u8,
    pub dpi: i32,
}

impl Default for ZoneMode {
    fn default() -> Self {
        Self {
            enabled: false,
            polling: 5,
            dpi: 1600,
        }
    }
}

impl Mouse {
    /// AsusMouse 与各型号构造器的默认 report ID。
    pub fn new(model: MouseModel, booster: bool) -> Self {
        let report_id = match model {
            Balteus | BalteusQi => 0xee,
            BulwarkDock => 0xec,
            GladiusIIIAimpointOmni
            | HarpeAceAimLabEditionOmni
            | HarpeAceExtremeOmni
            | HarpeAceMiniOmni
            | HarpeIIAceWireless
            | HarpeIIExtremeEdition20
            | KerisAceIIOmni
            | KerisIIOriginOmni
            | KerisIIOriginKjpOmni
            | KerisWirelessAimpointOmni
            | StrixImpactIIIWirelessOmni => 3,
            _ => 0,
        };
        Self {
            model,
            report_id,
            booster,
        }
    }

    pub fn padded_packet(self, mut packet: Vec<u8>) -> Vec<u8> {
        packet.resize(self.model.packet_size(), 0);
        packet
    }

    /// Get*Packet 与 Read* 的能力检查。
    pub fn read_request(self, setting: ReadSetting) -> Option<ReadRequest> {
        use ReadSetting::*;
        let m = self.model;
        let id = self.report_id;
        let (bytes, match_length) = match setting {
            Battery if m.has_battery() || m.has_auto_power_off() => (vec![id, 0x12, 7], 3),
            Profile if m.has_profiles() => (vec![id, 0x12, 0], 4),
            Dpi => (vec![id, 0x12, 4, if m.has_xy_dpi() { 2 } else { 0 }], 4),
            DpiColors if m.has_dpi_colors() => (vec![id, 0x12, 4, 3], 4),
            Polling if m.can_set_polling_rate() => (vec![id, 0x12, 4, 0], 4),
            LiftOff if m.has_lift_off_setting() => (vec![id, 0x12, 6], 3),
            Debounce if m.has_debounce_setting() => (vec![id, 0x12, 4, 0], 3),
            Acceleration if m.has_acceleration() || m.has_deceleration() => {
                (vec![id, 0x12, 4, 1], 3)
            }
            Lighting(zone) => (self.lighting_read_packet(zone)?, 3),
            MotionSync if m.has_motion_sync() => (vec![id, 0x12, 4, 4], 3),
            ZoneMode if m.has_zone_mode() => (vec![id, 0x12, 0x14], 3),
            Bindings(group) if m.has_button_bindings() => (vec![id, 0x12, 5, group, 0, 0], 3),
            _ => return None,
        };
        Some(ReadRequest {
            bytes,
            match_length,
        })
    }

    pub fn save_packet(self) -> Vec<u8> {
        match self.model {
            BulwarkDock => vec![self.report_id, 0x52],
            _ => vec![self.report_id, 0x50, 3],
        }
    }

    fn with_save(self, packet: Vec<u8>) -> Vec<Vec<u8>> {
        vec![packet, self.save_packet()]
    }

    fn legacy_sensor(self) -> bool {
        matches!(
            self.model,
            GladiusIIOrigin
                | GladiusII
                | GladiusIIOriginPink
                | GladiusIIOriginCod
                | GladiusIIWireless
                | StrixImpact
                | StrixCarry
                | TufM5
        )
    }

    fn warning_scale(self) -> i32 {
        if matches!(
            self.model,
            Chakram
                | ChakramWired
                | PugioII
                | PugioIIWired
                | KerisWireless
                | Keris
                | KerisWirelessWired
                | KerisWirelessEvaEdition
                | KerisWirelessEvaEditionWired
                | StrixImpactIIWireless
                | StrixImpactIIWirelessWired
        ) {
            25
        } else {
            1
        }
    }

    fn legacy_lift_off(self) -> bool {
        matches!(
            self.model,
            ChakramCore
                | KerisWireless
                | Keris
                | KerisWirelessWired
                | KerisWirelessEvaEdition
                | KerisWirelessEvaEditionWired
                | StrixImpactIIWireless
                | StrixImpactIIWirelessWired
        )
    }

    pub fn plan_energy(self, low_warning: i32, power_off: u8) -> Option<Vec<Vec<u8>>> {
        let m = self.model;
        if !m.has_auto_power_off() && !m.has_low_battery_warning() {
            return None;
        }
        let id = if m == StrixCarry { 0 } else { self.report_id };
        Some(self.with_save(vec![
            id,
            0x51,
            0x37,
            0,
            0,
            power_off,
            0,
            (low_warning / self.warning_scale()) as u8,
        ]))
    }

    /// None 代表缺响应或字段截断。错误头保留上游的各型号回退值。
    pub fn parse_battery(self, response: Option<&[u8]>) -> Option<BatteryState> {
        let p = response?;
        let m = self.model;
        self.read_request(ReadSetting::Battery)?;
        let mut state = BatteryState {
            percent: None,
            charging: None,
            ready: None,
            power_off: None,
            low_warning: None,
        };
        let header = [0x12, 7];
        if m.has_battery() {
            let percent = if p.get(1..3)? == header {
                let offset = if m == StrixCarry { 7 } else { 5 };
                let factor = if matches!(m, StrixCarry | GladiusIIWireless) {
                    25
                } else {
                    self.warning_scale()
                };
                i32::from(*p.get(offset)?) * factor
            } else if matches!(m, Chakram | ChakramWired | PugioII | PugioIIWired) {
                -25
            } else {
                -1
            };
            state.percent = Some(percent);
            state.charging = Some(field(p, &header, 10, 0)? > 0);
            state.ready = Some(percent > 0);
            if percent <= 0 {
                return Some(state);
            }
        }
        if m.has_auto_power_off() {
            state.power_off = Some(field(
                p,
                &header,
                if m == StrixCarry { 5 } else { 6 },
                0xff,
            )?);
        }
        if m.has_low_battery_warning() {
            state.low_warning = Some(i32::from(field(p, &header, 7, 0)?) * self.warning_scale());
        }
        Some(state)
    }

    pub fn plan_profile(self, profile: i32) -> Option<Vec<Vec<u8>>> {
        if !self.model.has_profiles() || !(0..=self.model.profile_count()).contains(&profile) {
            return None;
        }
        Some(self.with_save(vec![self.report_id, 0x50, 2, profile as u8]))
    }

    pub fn parse_profile(self, packet: &[u8]) -> Option<ActiveProfile> {
        let m = self.model;
        self.read_request(ReadSetting::Profile)?;
        let header = [0x12, 0, 0];
        let offset = if m == StrixCarry { 10 } else { 11 };
        let profile = i32::from(field(packet, &header, offset, 0)?);
        let dpi_profile = if m.dpi_profile_count() > 1 {
            Some(i32::from(field(packet, &header, offset + 1, 1)?) + i32::from(m == TufM3GenII))
        } else {
            None
        };
        let dpi_count = if dpi_profile.is_some() && m.can_change_dpi_count() {
            packet.get(19).copied().filter(|n| (2..=4).contains(n))
        } else {
            None
        };
        Some(ActiveProfile {
            profile,
            dpi_profile,
            dpi_count,
        })
    }

    pub fn parse_polling(self, packet: &[u8]) -> Option<PollingState> {
        let m = self.model;
        self.read_request(ReadSetting::Polling)?;
        let header = [0x12, 4, 0];
        let legacy = self.legacy_sensor();
        let rate = if legacy || m == Pugio {
            field(packet, &header, 9, 0)?
        } else {
            let raw = field(packet, &header, 13, 0)?;
            let rate = if self.booster && raw >> 4 > 0 {
                raw >> 4
            } else {
                raw & 7
            };
            let supported = m.polling_rates(self.booster);
            if supported.contains(&rate) {
                rate
            } else {
                *supported.iter().max()?
            }
        };
        let mut state = PollingState {
            rate,
            angle_snapping: None,
            angle_degrees: None,
        };
        if m.has_angle_snapping() {
            state.angle_snapping =
                Some(field(packet, &header, if legacy { 13 } else { 17 }, 0)? == 1);
            if m.has_angle_tuning() {
                state.angle_degrees = Some(if packet.get(1..4)? == header {
                    le_word(packet, 19)? as i16
                } else {
                    0
                });
            }
        }
        Some(state)
    }

    pub fn plan_sensor(self, setting: SensorSetting) -> Option<Vec<Vec<u8>>> {
        use SensorSetting::*;
        let m = self.model;
        let id = self.report_id;
        let legacy = self.legacy_sensor();
        let (sub, value) = match setting {
            Polling(rate)
                if m.can_set_polling_rate() && m.polling_rates(self.booster).contains(&rate) =>
            {
                (if legacy { 2 } else { 4 }, rate)
            }
            AngleSnapping(enabled) if m.has_angle_snapping() => {
                (if legacy { 4 } else { 6 }, u8::from(enabled))
            }
            AngleDegrees(degrees)
                if m.has_angle_tuning()
                    && (m.angle_tuning_min()..=m.angle_tuning_max())
                        .contains(&i32::from(degrees)) =>
            {
                let [lo, hi] = degrees.to_le_bytes();
                return Some(self.with_save(vec![id, 0x51, 0x31, 0x0b, 0, lo, hi]));
            }
            Acceleration(value)
                if m.has_acceleration() && (0..=m.max_acceleration()).contains(&value) =>
            {
                (7, value as u8)
            }
            Deceleration(value)
                if m.has_deceleration() && (0..=m.max_deceleration()).contains(&value) =>
            {
                (8, value as u8)
            }
            LiftOff(value) if m.has_lift_off_setting() => {
                let packet = if self.legacy_lift_off() {
                    vec![0, 0x51, 0x35, 0, 0, value]
                } else {
                    vec![id, 0x51, 0x35, 0xff, 0, 0xff, value]
                };
                return Some(self.with_save(packet));
            }
            Debounce(value) if m.has_debounce_setting() => (if legacy { 3 } else { 5 }, value),
            MotionSync { enabled, polling }
                if m.has_motion_sync() && (!enabled || polling != 6) =>
            {
                (0x12, u8::from(enabled))
            }
            _ => return None,
        };
        Some(self.with_save(vec![id, 0x51, 0x31, sub, 0, value]))
    }

    pub fn parse_lift_off(self, packet: &[u8]) -> Option<u8> {
        self.read_request(ReadSetting::LiftOff)?;
        field(
            packet,
            &[0x12, 6],
            if self.legacy_lift_off() { 5 } else { 8 },
            0,
        )
    }

    pub fn parse_debounce(self, packet: &[u8]) -> Option<u8> {
        self.read_request(ReadSetting::Debounce)?;
        field(
            packet,
            &[0x12, 4, 0],
            if self.legacy_sensor() { 11 } else { 15 },
            2,
        )
        .map(|v| v.clamp(2, 7))
    }

    pub fn parse_acceleration(self, packet: &[u8]) -> Option<(Option<u8>, Option<u8>)> {
        self.read_request(ReadSetting::Acceleration)?;
        let header = [0x12, 4, 1];
        let a = if self.model.has_acceleration() {
            Some(field(packet, &header, 5, 0)?)
        } else {
            None
        };
        let d = if self.model.has_deceleration() {
            Some(field(packet, &header, 7, 0)?)
        } else {
            None
        };
        Some((a, d))
    }

    pub fn parse_motion_sync(self, packet: &[u8]) -> Option<bool> {
        self.read_request(ReadSetting::MotionSync)?;
        Some(field(packet, &[0x12, 4, 4], 5, 0)? == 1)
    }

    pub fn plan_zone_mode(self, state: ZoneMode) -> Option<Vec<Vec<u8>>> {
        if !self.model.has_zone_mode() {
            return None;
        }
        let step = i64::from(self.model.dpi_increment());
        let [lo, hi] = (((i64::from(state.dpi) - step) / step) as u16).to_le_bytes();
        Some(self.with_save(vec![
            self.report_id,
            0x51,
            0x44,
            0,
            0,
            u8::from(state.enabled),
            state.polling,
            lo,
            hi,
        ]))
    }

    pub fn update_active_zone_mode(self, state: ZoneMode) -> Option<Vec<Vec<u8>>> {
        if !state.enabled {
            return None;
        }
        self.plan_zone_mode(state)
    }

    pub fn parse_zone_mode(self, packet: &[u8]) -> Option<ZoneMode> {
        self.read_request(ReadSetting::ZoneMode)?;
        if packet.get(1..3)? != [0x12, 0x14] {
            return None;
        }
        let encoded = u16::from_le_bytes([*packet.get(7)?, packet.get(8).copied().unwrap_or(0)]);
        Some(ZoneMode {
            enabled: *packet.get(5)? == 1,
            polling: *packet.get(6)?,
            dpi: (i32::from(encoded) + 1) * self.model.dpi_increment(),
        })
    }
}

pub fn debounce_milliseconds(value: u8) -> u8 {
    match value {
        1..=7 => value * 4 + 4,
        _ => 0,
    }
}
