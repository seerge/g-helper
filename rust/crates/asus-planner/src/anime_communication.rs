//! Pure Anime Matrix communication primitives.
//!
//! The fixed source is `app/AnimeMatrix/Communication/{Device,Packet}.cs`,
//! `app/AnimeMatrix/Communication/Platform/{UsbProvider,WindowsUsbProvider}.cs`,
//! and `app/AnimeMatrix/SlashDevice.cs`. This module describes bytes and the
//! outcomes that callers can observe. It never opens, reads, writes, drains,
//! or disposes a HID stream.

pub const ASUS_VENDOR_ID: u16 = 0x0b05;
pub const ANIME_PRODUCT_ID: u16 = 0x193b;
pub const AURA_PRODUCT_ID: u16 = 0x19b6;

pub const ANIME_PACKET_LENGTH: usize = 640;
pub const SLASH_PACKET_LENGTH: usize = 128;
pub const ANIME_REPORT_ID: u8 = 0x5e;
pub const SLASH_REPORT_ID: u8 = 0x5e;
pub const AURA_SLASH_REPORT_ID: u8 = 0x5d;

pub type AnimeReport = [u8; ANIME_PACKET_LENGTH];
pub type SlashReport = [u8; SLASH_PACKET_LENGTH];

/// Errors that can occur before a fixed packet is built.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PacketError {
    /// `Packet` requires at least the report-ID byte.
    LengthTooShort,
    /// The C# constructor rejects initial data when no payload byte exists.
    InitialDataHasNoPayloadSlot,
}

/// A pure equivalent of the C# `Packet` buffer.
///
/// Byte zero is the report ID. `append_data` writes only through byte `N - 2`
/// because the last byte is reserved by `Packet.AppendData`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Packet<const N: usize> {
    data: [u8; N],
    current_data_index: usize,
}

impl<const N: usize> Packet<N> {
    pub fn new(report_id: u8, initial_data: &[u8]) -> Result<Self, PacketError> {
        if N < 1 {
            return Err(PacketError::LengthTooShort);
        }
        if !initial_data.is_empty() && N < 2 {
            return Err(PacketError::InitialDataHasNoPayloadSlot);
        }

        let mut packet = Self {
            data: [0; N],
            current_data_index: 1,
        };
        packet.data[0] = report_id;
        packet.append_data(initial_data);
        Ok(packet)
    }

    /// Appends as many bytes as fit before the reserved final byte.
    pub fn append_data(&mut self, data: &[u8]) -> usize {
        let available = N.saturating_sub(1).saturating_sub(self.current_data_index);
        let count = available.min(data.len());
        if count > 0 {
            let end = self.current_data_index + count;
            self.data[self.current_data_index..end].copy_from_slice(&data[..count]);
            self.current_data_index = end;
        }
        count
    }

    pub const fn report_id(&self) -> u8 {
        self.data[0]
    }

    pub const fn bytes(&self) -> &[u8; N] {
        &self.data
    }

    pub const fn bytes_written(&self) -> usize {
        self.current_data_index.saturating_sub(1)
    }

    pub const fn is_full(&self) -> bool {
        self.current_data_index >= N.saturating_sub(1)
    }
}

/// An Anime Matrix feature report with the report ID used by `AnimeMatrixDevice`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AnimePacket(Packet<ANIME_PACKET_LENGTH>);

impl AnimePacket {
    pub fn new(command: &[u8]) -> Self {
        Self(Packet::new(ANIME_REPORT_ID, command).expect("fixed Anime packet fits"))
    }

    pub const fn bytes(&self) -> &AnimeReport {
        self.0.bytes()
    }
}

/// A Slash feature report. Standard Slash uses `0x5e`, while Slash Aura uses
/// `0x5d`, as selected by `SlashDevice.reportID`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SlashPacket(Packet<SLASH_PACKET_LENGTH>);

impl SlashPacket {
    pub fn new(report_id: u8, command: &[u8]) -> Self {
        Self(Packet::new(report_id, command).expect("fixed Slash packet fits"))
    }

    pub fn standard(command: &[u8]) -> Self {
        Self::new(SLASH_REPORT_ID, command)
    }

    pub fn aura(command: &[u8]) -> Self {
        Self::new(AURA_SLASH_REPORT_ID, command)
    }

    pub const fn bytes(&self) -> &SlashReport {
        self.0.bytes()
    }
}

/// The data-only operations exposed by `UsbProvider`.
///
/// These values document the protocol boundary. They are descriptions for a
/// caller and do not perform the corresponding Windows HID operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TransportOperation {
    SetFeature,
    GetFeature,
    Read,
    Write,
    Drain,
    Dispose,
}

impl TransportOperation {
    pub const fn description(self) -> &'static str {
        match self {
            Self::SetFeature => "submit a feature report",
            Self::GetFeature => "request a feature report using a seed report",
            Self::Read => "read an input report",
            Self::Write => "write an output report",
            Self::Drain => "discard pending input reports",
            Self::Dispose => "release the provider stream",
        }
    }
}

/// Protocol-level request categories recognized from a fixed report.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RequestKind {
    WakeSignature,
    WakeCommand,
    WakeInitialization,
    Initialize,
    Enable,
    Save,
    ModeQuery,
    ModeUpdate,
    RecordQuery { region: u8 },
    RecordUpdate,
    CustomMetadata,
    CustomSave,
    CustomData { length: u8 },
    Options,
    PowerSaving,
    LightingOnBattery,
    LightingOnLidClose,
    BatteryAnimationQuery,
    BatteryAnimationUpdate,
    Unknown,
}

impl RequestKind {
    pub const fn description(self) -> &'static str {
        match self {
            Self::WakeSignature => "wake the device with the ASUS signature",
            Self::WakeCommand => "send the Slash wake command",
            Self::WakeInitialization => "complete the Slash wake sequence",
            Self::Initialize => "initialize the Slash record region",
            Self::Enable => "enable or disable Slash output",
            Self::Save => "save the selected Slash record",
            Self::ModeQuery => "query the current Slash mode record",
            Self::ModeUpdate => "write the Slash mode record",
            Self::RecordQuery { .. } => "query a Slash record region",
            Self::RecordUpdate => "write a Slash record region",
            Self::CustomMetadata => "write custom-animation metadata",
            Self::CustomSave => "save custom-animation data",
            Self::CustomData { .. } => "write custom-animation pixel data",
            Self::Options => "write Slash display options",
            Self::PowerSaving => "write Slash power-saving settings",
            Self::LightingOnBattery => "write the battery-lighting setting",
            Self::LightingOnLidClose => "write the lid-close lighting setting",
            Self::BatteryAnimationQuery => "query the battery-animation record",
            Self::BatteryAnimationUpdate => "write the battery-animation record",
            Self::Unknown => "unrecognized Anime Matrix communication",
        }
    }
}

/// Classifications needed by the pure read-back branches in `SlashDevice`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResponseKind {
    /// The response is shorter than the fixed 128-byte Slash feature report.
    Truncated,
    /// The response does not use a Slash report ID.
    InvalidReportId,
    /// `SetMode` read-back has byte 5 set to one and can be updated in place.
    ModeReady,
    /// `SetMode` read-back did not advertise an updateable record.
    ModeUnavailable,
    /// A record query returned at least one nonzero byte in positions 6..12.
    RecordPresent,
    /// A record query returned zero in every byte in positions 6..12.
    RecordEmpty,
    /// A complete fixed report has no source-defined read-back classification.
    Complete,
}

impl ResponseKind {
    pub const fn description(self) -> &'static str {
        match self {
            Self::Truncated => "response is shorter than the fixed feature report",
            Self::InvalidReportId => "response uses an unknown Slash report ID",
            Self::ModeReady => "mode record can be updated from the response",
            Self::ModeUnavailable => "mode record requires the fallback update",
            Self::RecordPresent => "record contains data in the source-defined range",
            Self::RecordEmpty => "record contains no data in the source-defined range",
            Self::Complete => "complete feature report with no special classification",
        }
    }
}

/// Classifies a Slash protocol request by the command bytes after its report ID.
pub fn classify_request(report: &[u8]) -> RequestKind {
    if !report
        .first()
        .is_some_and(|id| *id == SLASH_REPORT_ID || *id == AURA_SLASH_REPORT_ID)
    {
        return RequestKind::Unknown;
    }
    let Some(command) = report.get(1..) else {
        return RequestKind::Unknown;
    };

    if command.starts_with(b"ASUS Tech.Inc.") {
        RequestKind::WakeSignature
    } else if command.starts_with(&[0xc2]) {
        RequestKind::WakeCommand
    } else if command.starts_with(&[0xd1, 0x01, 0x00, 0x01]) {
        RequestKind::WakeInitialization
    } else if command.starts_with(&[0xd7, 0x00, 0x00, 0x01, 0xac]) {
        RequestKind::Initialize
    } else if command.starts_with(&[0xd8, 0x02, 0x00, 0x01]) {
        RequestKind::Enable
    } else if command.starts_with(&[0xd4, 0x00, 0x00, 0x01, 0xab]) {
        RequestKind::Save
    } else if command.starts_with(&[0xd2, 0x03, 0x00, 0x0c]) {
        RequestKind::ModeQuery
    } else if command.starts_with(&[0xd3, 0x04, 0x00, 0x0c]) {
        RequestKind::ModeUpdate
    } else if command.starts_with(&[0xd3, 0x03, 0x01, 0x08, 0xab]) {
        RequestKind::Options
    } else if command.starts_with(&[0xd5, 0x00, 0x00, 0x03]) {
        RequestKind::PowerSaving
    } else if command.starts_with(&[0xd8, 0x01, 0x00, 0x01]) {
        RequestKind::LightingOnBattery
    } else if command.starts_with(&[0xd8, 0x00, 0x00, 0x02, 0xa5]) {
        RequestKind::LightingOnLidClose
    } else if command.starts_with(&[0xd2, 0x02, 0x01, 0x08, 0xa3]) {
        RequestKind::BatteryAnimationQuery
    } else if command.starts_with(&[0xd3, 0x03, 0x01, 0x08, 0xa3]) {
        RequestKind::BatteryAnimationUpdate
    } else if command.starts_with(&[0xd3, 0x03, 0x01, 0x08, 0xac]) {
        RequestKind::CustomMetadata
    } else if command.starts_with(&[0xd4, 0x00, 0x00, 0x01, 0xac]) {
        RequestKind::CustomSave
    } else if command.starts_with(&[0xd3, 0x00, 0x00]) {
        command
            .get(3)
            .copied()
            .map_or(RequestKind::Unknown, |length| RequestKind::CustomData {
                length,
            })
    } else if let Some(&region) = command
        .strip_prefix(&[0xd2, 0x02, 0x01, 0x08])
        .and_then(|rest| rest.first())
    {
        RequestKind::RecordQuery { region }
    } else if command.starts_with(&[0xd3, 0x03]) {
        RequestKind::RecordUpdate
    } else {
        RequestKind::Unknown
    }
}

/// Classifies only the read-back branches that `SlashDevice` inspects.
pub fn classify_response(request: RequestKind, response: &[u8]) -> ResponseKind {
    if response.len() < SLASH_PACKET_LENGTH {
        return ResponseKind::Truncated;
    }
    if !response
        .first()
        .is_some_and(|id| *id == SLASH_REPORT_ID || *id == AURA_SLASH_REPORT_ID)
    {
        return ResponseKind::InvalidReportId;
    }

    match request {
        RequestKind::ModeQuery => {
            if response.get(5) == Some(&1) {
                ResponseKind::ModeReady
            } else {
                ResponseKind::ModeUnavailable
            }
        }
        RequestKind::RecordQuery { .. }
        | RequestKind::BatteryAnimationQuery
        | RequestKind::Initialize => {
            if response[6..12].iter().any(|&byte| byte != 0) {
                ResponseKind::RecordPresent
            } else {
                ResponseKind::RecordEmpty
            }
        }
        _ => ResponseKind::Complete,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zero_padded<const N: usize>(prefix: &[u8]) -> [u8; N] {
        assert!(prefix.len() <= N);
        let mut result = [0; N];
        result[..prefix.len()].copy_from_slice(prefix);
        result
    }

    #[test]
    fn packet_matches_csharp_length_and_reserved_tail_rules() {
        let mut packet = Packet::<8>::new(0x5e, &[1, 2, 3, 4, 5, 6, 7]).unwrap();
        assert_eq!(packet.bytes(), &zero_padded(&[0x5e, 1, 2, 3, 4, 5, 6, 0]));
        assert_eq!(packet.bytes_written(), 6);
        assert!(packet.is_full());
        assert_eq!(packet.append_data(&[8, 9]), 0);
        assert_eq!(packet.bytes()[7], 0);

        let mut packet = Packet::<8>::new(0x5e, &[]).unwrap();
        assert_eq!(packet.append_data(&[1, 2, 3]), 3);
        assert_eq!(packet.bytes(), &zero_padded(&[0x5e, 1, 2, 3]));
        assert_eq!(
            Packet::<0>::new(0x5e, &[]),
            Err(PacketError::LengthTooShort)
        );
        assert_eq!(
            Packet::<1>::new(0x5e, &[1]),
            Err(PacketError::InitialDataHasNoPayloadSlot)
        );
    }

    #[test]
    fn fixed_packets_encode_report_ids_lengths_and_padding() {
        let anime = AnimePacket::new(b"ASUS Tech.Inc.");
        assert_eq!(anime.bytes().len(), ANIME_PACKET_LENGTH);
        assert_eq!(&anime.bytes()[..15], b"^ASUS Tech.Inc.");
        assert!(anime.bytes()[15..].iter().all(|&byte| byte == 0));

        let standard = SlashPacket::standard(&[0xd8, 0x02, 0, 1, 0]);
        let aura = SlashPacket::aura(&[0xd8, 0x02, 0, 1, 0]);
        assert_eq!(standard.bytes().len(), SLASH_PACKET_LENGTH);
        assert_eq!(&standard.bytes()[..6], &[0x5e, 0xd8, 2, 0, 1, 0]);
        assert_eq!(&aura.bytes()[..6], &[0x5d, 0xd8, 2, 0, 1, 0]);
        assert!(standard.bytes()[6..].iter().all(|&byte| byte == 0));
    }

    #[test]
    fn request_classification_matches_slash_device_bytes() {
        let cases = [
            (b"ASUS Tech.Inc.".as_slice(), RequestKind::WakeSignature),
            (&[0xc2][..], RequestKind::WakeCommand),
            (&[0xd1, 1, 0, 1][..], RequestKind::WakeInitialization),
            (&[0xd7, 0, 0, 1, 0xac][..], RequestKind::Initialize),
            (&[0xd8, 2, 0, 1, 0x80][..], RequestKind::Enable),
            (&[0xd4, 0, 0, 1, 0xab][..], RequestKind::Save),
            (&[0xd2, 3, 0, 0x0c][..], RequestKind::ModeQuery),
            (&[0xd3, 4, 0, 0x0c, 1][..], RequestKind::ModeUpdate),
            (
                &[0xd2, 2, 1, 8, 0xa3][..],
                RequestKind::BatteryAnimationQuery,
            ),
            (
                &[0xd3, 3, 1, 8, 0xa3, 2][..],
                RequestKind::BatteryAnimationUpdate,
            ),
            (
                &[0xd2, 2, 1, 8, 0x42][..],
                RequestKind::RecordQuery { region: 0x42 },
            ),
            (
                &[0xd3, 0, 0, 7, 1, 2][..],
                RequestKind::CustomData { length: 7 },
            ),
        ];

        for (command, expected) in cases {
            let report = SlashPacket::standard(command);
            assert_eq!(classify_request(report.bytes()), expected, "{command:?}");
        }
        assert_eq!(classify_request(&[]), RequestKind::Unknown);
        assert_eq!(classify_request(&[0x5e, 0xff]), RequestKind::Unknown);
    }

    #[test]
    fn response_classification_matches_mode_and_record_readback() {
        let short = [0; SLASH_PACKET_LENGTH - 1];
        assert_eq!(
            classify_response(RequestKind::ModeQuery, &short),
            ResponseKind::Truncated
        );

        let mut mode = [0; SLASH_PACKET_LENGTH];
        mode[0] = SLASH_REPORT_ID;
        mode[5] = 1;
        assert_eq!(
            classify_response(RequestKind::ModeQuery, &mode),
            ResponseKind::ModeReady
        );
        mode[5] = 0;
        assert_eq!(
            classify_response(RequestKind::ModeQuery, &mode),
            ResponseKind::ModeUnavailable
        );

        let mut empty_record = [0; SLASH_PACKET_LENGTH];
        empty_record[0] = SLASH_REPORT_ID;
        assert_eq!(
            classify_response(RequestKind::RecordQuery { region: 0xab }, &empty_record),
            ResponseKind::RecordEmpty
        );
        let mut record = [0; SLASH_PACKET_LENGTH];
        record[0] = SLASH_REPORT_ID;
        record[11] = 1;
        assert_eq!(
            classify_response(RequestKind::RecordQuery { region: 0xab }, &record),
            ResponseKind::RecordPresent
        );
        assert_eq!(
            classify_response(RequestKind::Save, &record),
            ResponseKind::Complete
        );
    }

    #[test]
    fn classifiers_reject_wrong_report_ids_and_missing_custom_length() {
        assert_eq!(classify_request(&[0, 0xc2]), RequestKind::Unknown);
        assert_eq!(
            classify_request(&[SLASH_REPORT_ID, 0xd3, 0, 0]),
            RequestKind::Unknown
        );

        let mut response = [0; SLASH_PACKET_LENGTH];
        response[0] = 0x00;
        assert_eq!(
            classify_response(RequestKind::Save, &response),
            ResponseKind::InvalidReportId
        );
        response[0] = AURA_SLASH_REPORT_ID;
        assert_eq!(
            classify_response(RequestKind::Save, &response),
            ResponseKind::Complete
        );
    }

    #[test]
    fn transport_operations_remain_descriptions_without_hid_io() {
        assert_eq!(
            TransportOperation::GetFeature.description(),
            "request a feature report using a seed report"
        );
        assert_eq!(
            TransportOperation::Drain.description(),
            "discard pending input reports"
        );
    }
}
