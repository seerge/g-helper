//! Pure headset capabilities, packet construction and response parsing.
//! HID discovery, transport, configuration persistence and audio callbacks stay outside this crate.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HeadsetModel {
    CetraRgb,
    CetraSpeedNova,
    Clavis,
    DeltaS,
    DeltaIi,
    DeltaIiKjp,
    Pelta,
    StrixGo24,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HeadsetLightingMode {
    Off = 0,
    Static = 1,
    Breathing = 2,
    Strobing = 3,
    ColorCycle = 4,
    Rainbow = 5,
    MqaIndicator = 6,
    Music = 7,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const RED: Self = Self { r: 255, g: 0, b: 0 };
    pub const BLACK: Self = Self { r: 0, g: 0, b: 0 };
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Headset {
    pub model: HeadsetModel,
    pub report_id: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HeadsetCapabilities {
    pub battery: bool,
    pub rgb: bool,
    pub brightness: bool,
    pub equalizer: bool,
    pub sidetone: bool,
    pub noise_reduction: bool,
    pub noise_reduction_level: bool,
    pub microphone_type: bool,
    pub voice_prompt: bool,
    pub anc: bool,
    pub dirac: bool,
    pub packet_size: usize,
    pub usage_page: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EqualizerPreset {
    pub name: &'static str,
    pub gains: &'static [u8],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NoiseReductionState {
    pub enabled: bool,
    pub level: u8,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AudioResponse {
    Equalizer { enabled: bool, gains: [u8; 10] },
    SidetoneEnabled(bool),
    SidetoneLevel(u8),
    VoicePrompt(u8),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HeadsetResponseKind {
    Matched,
    Error,
    Other,
    Truncated,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ResponseExchangePlan {
    pub reads: usize,
    pub outcome: HeadsetResponseKind,
}

pub fn classify_response(request: &[u8], response: &[u8]) -> HeadsetResponseKind {
    let (Some(expected), Some(actual)) = (request.get(1..3), response.get(1..3)) else {
        return HeadsetResponseKind::Truncated;
    };
    if actual == [0xff, 0xaa] || response.get(5..7) == Some(&[0xff, 0xaa]) {
        HeadsetResponseKind::Error
    } else if actual == expected {
        HeadsetResponseKind::Matched
    } else {
        HeadsetResponseKind::Other
    }
}

/// Model `AsusHeadset.WriteForResponse`'s one initial read and up to three
/// additional reads used to skip unrelated event reports. The caller supplies
/// captured responses, so this function performs no HID I/O.
pub fn response_exchange_plan(request: &[u8], responses: &[&[u8]]) -> Option<ResponseExchangePlan> {
    let mut last = None;
    let mut reads = 0;
    for response in responses.iter().take(4) {
        reads += 1;
        let outcome = classify_response(request, response);
        let done = matches!(
            outcome,
            HeadsetResponseKind::Matched | HeadsetResponseKind::Error
        );
        last = Some(outcome);
        if done {
            break;
        }
    }
    last.map(|outcome| ResponseExchangePlan { reads, outcome })
}

/// `WriteForResponse` 的各型号实现方式（AsusHeadset.cs:337、CetraRgb.cs:59、StrixGo24.cs:80）。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HeadsetExchangeMode {
    /// 基类：补齐到包长，先 Drain，再 Write + Read，最多再读 3 次跳过事件包。
    DrainWriteRead { max_reads: usize },
    /// CetraRgb：补齐到 32 字节后只 Write，不 Drain、不 Read，始终返回 null。
    WriteOnly,
    /// StrixGo24：补齐后 Set feature，等待 35 ms 再 Get feature，不检查回显。
    SetGetFeature { delay_ms: u32 },
}

/// 一步耳机操作：发送一个包或等待若干毫秒。
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum HeadsetStep {
    Packet(Vec<u8>),
    DelayMs(u32),
}

/// `HeadsetLightingMode` 的整数还原，对应 C# 的 `(HeadsetLightingMode)value` 强制转换。
impl HeadsetLightingMode {
    pub fn from_value(value: i32) -> Option<Self> {
        Some(match value {
            0 => Self::Off,
            1 => Self::Static,
            2 => Self::Breathing,
            3 => Self::Strobing,
            4 => Self::ColorCycle,
            5 => Self::Rainbow,
            6 => Self::MqaIndicator,
            7 => Self::Music,
            _ => return None,
        })
    }
}

const DEFAULT_EQUALIZER_PRESETS: [EqualizerPreset; 8] = [
    EqualizerPreset {
        name: "Default",
        gains: &[50, 50, 50, 50, 50, 50, 50, 50, 50, 50],
    },
    EqualizerPreset {
        name: "Classic",
        gains: &[50, 50, 100, 100, 50, 50, 50, 50, 66, 66],
    },
    EqualizerPreset {
        name: "Hip hop",
        gains: &[50, 50, 90, 58, 40, 40, 50, 50, 82, 82],
    },
    EqualizerPreset {
        name: "Jazz",
        gains: &[50, 50, 50, 74, 74, 74, 50, 66, 82, 82],
    },
    EqualizerPreset {
        name: "Metal",
        gains: &[50, 50, 50, 50, 50, 50, 74, 50, 74, 58],
    },
    EqualizerPreset {
        name: "Rock",
        gains: &[50, 50, 66, 74, 40, 40, 50, 50, 82, 82],
    },
    EqualizerPreset {
        name: "Techno",
        gains: &[50, 50, 82, 40, 40, 32, 50, 50, 90, 90],
    },
    EqualizerPreset {
        name: "Vocal",
        gains: &[50, 50, 66, 58, 50, 50, 50, 50, 32, 8],
    },
];

const PELTA_EQUALIZER_PRESETS: [EqualizerPreset; 14] = [
    EqualizerPreset {
        name: "Default",
        gains: &[12, 12, 12, 12, 12, 12, 12, 12, 12, 12],
    },
    EqualizerPreset {
        name: "Classic",
        gains: &[12, 12, 16, 16, 12, 12, 12, 12, 14, 14],
    },
    EqualizerPreset {
        name: "Hip hop",
        gains: &[11, 16, 17, 13, 12, 12, 12, 12, 16, 16],
    },
    EqualizerPreset {
        name: "Jazz",
        gains: &[12, 12, 12, 15, 15, 15, 12, 14, 16, 16],
    },
    EqualizerPreset {
        name: "Metal",
        gains: &[10, 12, 12, 12, 12, 12, 15, 12, 15, 13],
    },
    EqualizerPreset {
        name: "Rock",
        gains: &[11, 13, 14, 15, 11, 11, 12, 12, 16, 16],
    },
    EqualizerPreset {
        name: "Techno",
        gains: &[10, 13, 16, 11, 11, 10, 12, 12, 16, 16],
    },
    EqualizerPreset {
        name: "Vocal",
        gains: &[10, 12, 14, 13, 12, 12, 12, 12, 10, 7],
    },
    EqualizerPreset {
        name: "Communication",
        gains: &[2, 10, 10, 11, 13, 14, 14, 13, 8, 9],
    },
    EqualizerPreset {
        name: "Immersive",
        gains: &[14, 14, 15, 14, 12, 13, 13, 14, 13, 13],
    },
    EqualizerPreset {
        name: "Movie",
        gains: &[15, 16, 15, 13, 11, 14, 14, 14, 11, 11],
    },
    EqualizerPreset {
        name: "Music",
        gains: &[14, 14, 14, 12, 11, 12, 13, 14, 14, 13],
    },
    EqualizerPreset {
        name: "CS2",
        gains: &[12, 12, 12, 15, 12, 13, 14, 18, 13, 13],
    },
    EqualizerPreset {
        name: "FPS",
        gains: &[0, 8, 10, 9, 12, 13, 15, 15, 10, 10],
    },
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HeadsetBattery {
    pub battery: u8,
    pub charging: bool,
    pub sleep_timer: u8,
    pub low_battery_warning: u8,
    pub low_battery_prompt: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CetraSpeedNovaBattery {
    pub left: u8,
    pub right: u8,
    pub case: u8,
    pub charging: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StrixGo24Battery {
    pub millivolts: u16,
    pub battery: i32,
    pub charging: bool,
    pub sleep_timer_minutes: u16,
}

impl Headset {
    pub fn new(model: HeadsetModel) -> Self {
        Self {
            model,
            report_id: if model == HeadsetModel::StrixGo24 {
                0xff
            } else {
                0xcc
            },
        }
    }

    pub fn vendor_id(self) -> u16 {
        0x0b05
    }

    pub fn display_name(self) -> &'static str {
        match self.model {
            HeadsetModel::CetraRgb => "ROG Cetra RGB",
            HeadsetModel::CetraSpeedNova => "ROG Cetra SpeedNova",
            HeadsetModel::Clavis => "ROG Clavis",
            HeadsetModel::DeltaS => "ROG Delta S",
            HeadsetModel::DeltaIi => "ROG Delta II",
            HeadsetModel::DeltaIiKjp => "ROG Delta II KJP",
            HeadsetModel::Pelta => "ROG Pelta",
            _ => "ROG Strix Go 2.4",
        }
    }

    pub fn product_id(self) -> u16 {
        match self.model {
            HeadsetModel::CetraRgb => 0x1965,
            HeadsetModel::CetraSpeedNova => 0x1ad3,
            HeadsetModel::Clavis => 0x195b,
            HeadsetModel::DeltaS => 0x1943,
            HeadsetModel::DeltaIi => 0x1afa,
            HeadsetModel::DeltaIiKjp => 0x1d41,
            HeadsetModel::Pelta => 0x1b84,
            HeadsetModel::StrixGo24 => 0x18d6,
        }
    }

    pub fn model_for_product_id(product_id: u16) -> Option<Self> {
        ALL_HEADSET_MODELS
            .into_iter()
            .find(|model| Headset::new(*model).product_id() == product_id)
            .map(Headset::new)
    }

    pub fn capabilities(self) -> HeadsetCapabilities {
        let cetra_rgb = self.model == HeadsetModel::CetraRgb;
        let speed_nova = self.model == HeadsetModel::CetraSpeedNova;
        let strix = self.model == HeadsetModel::StrixGo24;
        HeadsetCapabilities {
            battery: !matches!(
                self.model,
                HeadsetModel::CetraRgb | HeadsetModel::Clavis | HeadsetModel::DeltaS
            ),
            rgb: !strix,
            brightness: !matches!(
                self.model,
                HeadsetModel::CetraRgb
                    | HeadsetModel::CetraSpeedNova
                    | HeadsetModel::Clavis
                    | HeadsetModel::DeltaS
            ),
            equalizer: !matches!(
                self.model,
                HeadsetModel::CetraRgb
                    | HeadsetModel::Clavis
                    | HeadsetModel::DeltaS
                    | HeadsetModel::StrixGo24
            ),
            sidetone: !matches!(
                self.model,
                HeadsetModel::CetraRgb
                    | HeadsetModel::CetraSpeedNova
                    | HeadsetModel::Clavis
                    | HeadsetModel::DeltaS
                    | HeadsetModel::StrixGo24
            ),
            noise_reduction: !matches!(
                self.model,
                HeadsetModel::CetraRgb | HeadsetModel::CetraSpeedNova
            ),
            noise_reduction_level: !matches!(
                self.model,
                HeadsetModel::CetraRgb
                    | HeadsetModel::CetraSpeedNova
                    | HeadsetModel::Pelta
                    | HeadsetModel::StrixGo24
            ),
            // 只有 `Clavis` 改写了 `HasMicrophoneType`，Delta S 没有这一项。
            microphone_type: self.model == HeadsetModel::Clavis,
            voice_prompt: !matches!(
                self.model,
                HeadsetModel::CetraRgb
                    | HeadsetModel::Clavis
                    | HeadsetModel::DeltaS
                    | HeadsetModel::StrixGo24
            ),
            anc: speed_nova,
            dirac: speed_nova,
            packet_size: if cetra_rgb { 32 } else { 64 },
            usage_page: if cetra_rgb { 0xff53 } else { 0xff00 },
        }
    }

    pub fn supported_lighting_modes(self) -> &'static [HeadsetLightingMode] {
        match self.model {
            HeadsetModel::CetraRgb => &[
                HeadsetLightingMode::Static,
                HeadsetLightingMode::Breathing,
                HeadsetLightingMode::ColorCycle,
                HeadsetLightingMode::Music,
            ],
            HeadsetModel::CetraSpeedNova | HeadsetModel::Pelta => &[
                HeadsetLightingMode::Static,
                HeadsetLightingMode::Breathing,
                HeadsetLightingMode::Strobing,
                HeadsetLightingMode::ColorCycle,
            ],
            HeadsetModel::Clavis => &[
                HeadsetLightingMode::Static,
                HeadsetLightingMode::Breathing,
                HeadsetLightingMode::Strobing,
                HeadsetLightingMode::ColorCycle,
                HeadsetLightingMode::Music,
                HeadsetLightingMode::MqaIndicator,
            ],
            HeadsetModel::DeltaS => &[
                HeadsetLightingMode::Static,
                HeadsetLightingMode::Breathing,
                HeadsetLightingMode::Strobing,
                HeadsetLightingMode::ColorCycle,
                HeadsetLightingMode::Rainbow,
                HeadsetLightingMode::Music,
            ],
            _ => &[
                HeadsetLightingMode::Static,
                HeadsetLightingMode::Breathing,
                HeadsetLightingMode::Strobing,
                HeadsetLightingMode::ColorCycle,
                HeadsetLightingMode::Rainbow,
            ],
        }
    }

    pub fn max_sidetone(self) -> u8 {
        if self.model == HeadsetModel::Pelta {
            100
        } else {
            20
        }
    }

    pub fn max_equalizer_gain(self) -> u8 {
        if self.model == HeadsetModel::Pelta {
            24
        } else {
            100
        }
    }

    pub fn equalizer_presets(self) -> &'static [EqualizerPreset] {
        if self.model == HeadsetModel::Pelta {
            &PELTA_EQUALIZER_PRESETS
        } else {
            &DEFAULT_EQUALIZER_PRESETS
        }
    }

    pub fn custom_preset_default(self) -> [u8; 10] {
        [self.max_equalizer_gain() / 2; 10]
    }

    pub fn parse_custom_preset(self, csv: &str) -> Vec<u8> {
        let default = self.custom_preset_default();
        let values = csv
            .split(',')
            .map(|value| value.parse::<u8>().unwrap_or(0))
            .collect::<Vec<_>>();
        if values.len() == default.len() {
            values
        } else {
            default.to_vec()
        }
    }

    /// `HasPowerSettings`：默认跟着电池走，Cetra SpeedNova 有电池但没有这一栏。
    pub fn has_power_settings(self) -> bool {
        self.capabilities().battery && self.model != HeadsetModel::CetraSpeedNova
    }

    pub fn has_low_battery_warning(self) -> bool {
        self.model != HeadsetModel::StrixGo24
    }

    pub fn sleep_timers(self) -> &'static [u8] {
        if self.model == HeadsetModel::StrixGo24 {
            &[2, 3, 5, 10, 15, 30]
        } else {
            &[2, 3, 5, 10, 15, 0]
        }
    }

    pub fn has_reset(self) -> bool {
        self.model != HeadsetModel::StrixGo24
    }

    pub fn exchange_mode(self) -> HeadsetExchangeMode {
        match self.model {
            HeadsetModel::CetraRgb => HeadsetExchangeMode::WriteOnly,
            HeadsetModel::StrixGo24 => HeadsetExchangeMode::SetGetFeature { delay_ms: 35 },
            _ => HeadsetExchangeMode::DrainWriteRead { max_reads: 4 },
        }
    }

    /// `Array.Resize(ref packet, USBPacketSize())`：不足补 0，超长截断。
    pub fn padded_packet(self, packet: &[u8]) -> Vec<u8> {
        let mut padded = packet.to_vec();
        padded.resize(self.capabilities().packet_size, 0);
        padded
    }

    /// 只有 `WriteOnly` 型号（CetraRgb）的每次写入都不返回响应。
    pub fn exchange_response(self, request: &[u8], responses: &[&[u8]]) -> Option<Vec<u8>> {
        match self.exchange_mode() {
            HeadsetExchangeMode::WriteOnly => None,
            HeadsetExchangeMode::SetGetFeature { .. } => responses.first().map(|r| r.to_vec()),
            HeadsetExchangeMode::DrainWriteRead { .. } => {
                let plan = response_exchange_plan(request, responses)?;
                (plan.outcome == HeadsetResponseKind::Matched)
                    .then(|| responses[plan.reads - 1].to_vec())
            }
        }
    }

    pub fn battery_request(self) -> Option<Vec<u8>> {
        self.capabilities()
            .battery
            .then_some(vec![self.report_id, 0x12, 0x07])
    }

    pub fn charging_request(self) -> Option<Vec<u8>> {
        self.capabilities()
            .battery
            .then_some(vec![self.report_id, 0x12, 0x08])
    }

    pub fn parse_battery(self, response: &[u8], charging: &[u8]) -> Option<HeadsetBattery> {
        if !self.capabilities().battery
            || response.len() <= 8
            || response[6] > 100
            || charging.len() <= 5
        {
            return None;
        }
        Some(HeadsetBattery {
            battery: response[6],
            charging: charging[5] == 1,
            sleep_timer: response[5],
            low_battery_warning: response[7],
            low_battery_prompt: response[8] == 1,
        })
    }

    pub fn parse_cetra_speed_nova_battery(self, response: &[u8]) -> Option<CetraSpeedNovaBattery> {
        (self.model == HeadsetModel::CetraSpeedNova && response.len() > 8).then_some(
            CetraSpeedNovaBattery {
                left: response[6],
                right: response[7],
                case: response[8],
                charging: response.get(5).is_some_and(|value| value & 0x03 != 0),
            },
        )
    }

    pub fn strix_battery_request(self) -> Option<Vec<u8>> {
        (self.model == HeadsetModel::StrixGo24).then_some(vec![
            self.report_id,
            0x08,
            0x00,
            0xfd,
            0x04,
            0x12,
            0xf1,
            0x03,
            0x52,
            0x01,
        ])
    }

    pub fn parse_strix_battery(self, response: &[u8]) -> Option<StrixGo24Battery> {
        if self.model != HeadsetModel::StrixGo24 || response.len() <= 22 || response[1] != 0x1b {
            return None;
        }
        let millivolts = u16::from_be_bytes([response[12], response[11]]);
        let battery = if millivolts >= 4100 {
            100
        } else if millivolts >= 3800 {
            75
        } else if millivolts >= 3700 {
            50
        } else if millivolts >= 3500 {
            25
        } else {
            10
        };
        Some(StrixGo24Battery {
            millivolts,
            battery,
            charging: response[9] == 0x0a,
            sleep_timer_minutes: u16::from_be_bytes([response[22], response[21]]) / 60,
        })
    }

    /// 基类 `ReadLighting` 读取设备；CetraRgb、DeltaS 改为读 AppConfig（CetraRgb.cs:80、DeltaS.cs:29）。
    fn reads_lighting_from_device(self) -> bool {
        self.capabilities().rgb
            && !matches!(self.model, HeadsetModel::CetraRgb | HeadsetModel::DeltaS)
    }

    pub fn lighting_status_request(self) -> Option<Vec<u8>> {
        self.reads_lighting_from_device()
            .then_some(vec![self.report_id, 0x12, 0x13])
    }

    pub fn lighting_config_request(self) -> Option<Vec<u8>> {
        self.reads_lighting_from_device()
            .then_some(vec![self.report_id, 0x12, 0x03])
    }

    /// AppConfig 中保存灯效的键（只有 CetraRgb、DeltaS 使用）。
    pub fn lighting_config_keys(self) -> Option<(&'static str, &'static str)> {
        match self.model {
            HeadsetModel::CetraRgb => Some(("headset_mode_CetraRgb", "headset_color_CetraRgb")),
            HeadsetModel::DeltaS => Some(("headset_mode_DeltaS", "headset_color_DeltaS")),
            _ => None,
        }
    }

    /// CetraRgb/DeltaS 的 `ReadLighting`：`stored` 缺省为 Static；非 Off 时同时更新 effect。
    pub fn lighting_from_config(
        self,
        previous: HeadsetLightingRead,
        stored_mode: i32,
        stored_color: Rgb,
    ) -> Option<HeadsetLightingRead> {
        self.lighting_config_keys()?;
        let stored = HeadsetLightingMode::from_value(stored_mode)?;
        let mut effect = previous.effect;
        if stored != HeadsetLightingMode::Off {
            effect.mode = stored;
        }
        effect.color = stored_color;
        Some(HeadsetLightingRead {
            mode: stored,
            effect,
        })
    }

    /// 基类 `ReadLighting`：`config` 非空时解析，随后 `status[5] == 0` 为 Off，否则沿用 effect。
    pub fn read_lighting(
        self,
        previous: HeadsetLighting,
        status: Option<&[u8]>,
        config: Option<&[u8]>,
    ) -> Option<HeadsetLightingRead> {
        if !self.reads_lighting_from_device() {
            return None;
        }
        let effect = match config {
            Some(config) => self.parse_lighting(previous, config)?,
            None => previous,
        };
        let mode = match status {
            Some(status) if *status.get(5)? == 0 => HeadsetLightingMode::Off,
            _ => effect.mode,
        };
        Some(HeadsetLightingRead { mode, effect })
    }

    pub fn audio_read_requests(self) -> Vec<Vec<u8>> {
        let capabilities = self.capabilities();
        let mut requests = Vec::new();
        if capabilities.equalizer {
            requests.push(vec![self.report_id, 0x12, 0x21]);
        }
        if capabilities.sidetone {
            requests.extend([
                vec![self.report_id, 0x12, 0x24],
                vec![self.report_id, 0x12, 0x19],
            ]);
        }
        if self.reads_noise_reduction_from_device() {
            requests.push(vec![self.report_id, 0x41, 0x20]);
        }
        if capabilities.voice_prompt {
            requests.push(vec![self.report_id, 0x12, 0x28]);
        }
        requests
    }

    pub fn parse_audio_response(self, request: &[u8], response: &[u8]) -> Option<AudioResponse> {
        if request.len() < 3 || response.len() < 6 || request.get(1..3) != response.get(1..3) {
            return None;
        }
        match request.get(1..3)? {
            [0x12, 0x21] if self.capabilities().equalizer && response.len() >= 16 => {
                let mut gains = [0; 10];
                gains.copy_from_slice(&response[6..16]);
                Some(AudioResponse::Equalizer {
                    enabled: response[5] == 1,
                    gains,
                })
            }
            [0x12, 0x24] if self.capabilities().sidetone => {
                Some(AudioResponse::SidetoneEnabled(response[5] == 1))
            }
            [0x12, 0x19] if self.capabilities().sidetone => Some(AudioResponse::SidetoneLevel(
                response[5].min(self.max_sidetone()),
            )),
            [0x12, 0x28] if self.capabilities().voice_prompt => {
                Some(AudioResponse::VoicePrompt(response[5]))
            }
            _ => None,
        }
    }

    /// Clavis、DeltaS、StrixGo24 覆写 `ReadNoiseReduction` 只读 AppConfig（Clavis.cs:70、StrixGo24.cs:42）。
    fn reads_noise_reduction_from_device(self) -> bool {
        self.capabilities().noise_reduction
            && !matches!(
                self.model,
                HeadsetModel::Clavis | HeadsetModel::DeltaS | HeadsetModel::StrixGo24
            )
    }

    pub fn noise_reduction_config_key(self) -> Option<&'static str> {
        match self.model {
            HeadsetModel::Clavis => Some("headset_nc_Clavis"),
            HeadsetModel::DeltaS => Some("headset_nc_DeltaS"),
            HeadsetModel::StrixGo24 => Some("headset_nc_StrixGo24"),
            _ => None,
        }
    }

    /// `SetNoiseReduction` 写回 AppConfig 的值：Clavis/DeltaS 为 `enabled ? level : -1`，StrixGo24 为 `enabled ? 1 : 0`。
    pub fn noise_reduction_config_value(self, enabled: bool, level: i32) -> Option<i32> {
        match self.model {
            HeadsetModel::Clavis | HeadsetModel::DeltaS => Some(if enabled { level } else { -1 }),
            HeadsetModel::StrixGo24 => Some(i32::from(enabled)),
            _ => None,
        }
    }

    /// 覆写版 `ReadNoiseReduction`：Clavis/DeltaS `enabled = stored >= 0`、`level = max(stored, 0)`；
    /// StrixGo24 只更新 `enabled = stored == 1`，level 保持原值。
    pub fn noise_reduction_from_config(
        self,
        stored: i32,
        previous_level: u8,
    ) -> Option<NoiseReductionState> {
        match self.model {
            HeadsetModel::Clavis | HeadsetModel::DeltaS => Some(NoiseReductionState {
                enabled: stored >= 0,
                level: stored.max(0) as u8,
            }),
            HeadsetModel::StrixGo24 => Some(NoiseReductionState {
                enabled: stored == 1,
                level: previous_level,
            }),
            _ => None,
        }
    }

    /// Clavis `ReadNoiseReduction` 同时还原麦克风类型：`max(AppConfig.Get(MicrophoneKey), 0)`。
    pub fn microphone_type_from_config(self, stored: i32) -> Option<i32> {
        (self.model == HeadsetModel::Clavis || self.model == HeadsetModel::DeltaS)
            .then_some(stored.max(0))
    }

    pub fn microphone_type_config_key(self) -> Option<&'static str> {
        match self.model {
            HeadsetModel::Clavis => Some("headset_mic_Clavis"),
            HeadsetModel::DeltaS => Some("headset_mic_DeltaS"),
            _ => None,
        }
    }

    pub fn microphone_type_packets(self, microphone_type: u8) -> Option<Vec<Vec<u8>>> {
        (self.model == HeadsetModel::Clavis).then(|| self.ai_nc_packets(0x0c, microphone_type))
    }

    fn ai_nc_packets(self, parameter: u8, value: u8) -> Vec<Vec<u8>> {
        let head = [
            self.report_id,
            0x80,
            0x00,
            0xba,
            0x00,
            0x04,
            0x2a,
            0x0c,
            0x20,
        ];
        let packets = vec![
            head.iter().copied().chain([0x10, 0x04, value]).collect(),
            head.iter()
                .copied()
                .chain([0x0c, 0x04, parameter, 0x00, 0x00, 0x21])
                .collect(),
            head.iter().copied().chain([0x08, 0x04, 0x01]).collect(),
            vec![
                self.report_id,
                0x80,
                0x01,
                0xba,
                0x00,
                0x04,
                0x2a,
                0x0c,
                0x20,
                0x08,
                0x04,
            ],
        ];
        packets
    }

    pub fn voice_prompt_packet(self, value: u8) -> Option<Vec<u8>> {
        self.capabilities()
            .voice_prompt
            .then_some(vec![self.report_id, 0x41, 0x0a, 0, 0, value])
    }

    pub fn anc_packets(self, mode: u8, adaptive: bool, level: Option<u8>) -> Option<Vec<Vec<u8>>> {
        if !self.capabilities().anc {
            return None;
        }
        let mut packets = vec![vec![self.report_id, 0x41, 0x08, 0, 0, mode]];
        if mode == 1
            && let Some(level) = level
        {
            packets.extend([
                vec![self.report_id, 0x41, 0x0d, 0, 0, u8::from(adaptive)],
                vec![self.report_id, 0x41, 0x0c, 0, 0, level],
            ]);
        }
        Some(packets)
    }

    pub fn dirac_packet(self, enabled: bool) -> Option<Vec<u8>> {
        self.capabilities().dirac.then_some(vec![
            self.report_id,
            0x41,
            0x05,
            0,
            0,
            u8::from(enabled),
        ])
    }

    pub fn equalizer_packets(self, enabled: bool, band: Option<(u8, u8)>) -> Option<Vec<Vec<u8>>> {
        if !self.capabilities().equalizer {
            return None;
        }
        let mut packets = Vec::new();
        if enabled {
            packets.push(vec![self.report_id, 0x41, 0x03, 0, 0, 1]);
        } else {
            packets.push(vec![self.report_id, 0x41, 0x03, 0, 0, 0]);
        }
        if let Some((band, gain)) = band {
            packets.push(vec![self.report_id, 0x41, 0x06, 0, 0, band, gain]);
        }
        Some(packets)
    }

    /// `SetEqualizerGains`：启用后固件会忽略紧接着的增益表，所以先等 100 ms，再发整表和逐段增益。
    pub fn equalizer_gain_plan(self, gains: &[u8]) -> Option<Vec<HeadsetStep>> {
        if !self.capabilities().equalizer {
            return None;
        }
        let mut steps = vec![
            HeadsetStep::Packet(vec![self.report_id, 0x41, 0x03, 0, 0, 1]),
            HeadsetStep::DelayMs(100),
            HeadsetStep::Packet(
                [self.report_id, 0x41, 0x04, 0, 0]
                    .into_iter()
                    .chain(gains.iter().copied())
                    .collect(),
            ),
        ];
        steps.extend(gains.iter().enumerate().map(|(band, gain)| {
            HeadsetStep::Packet(vec![self.report_id, 0x41, 0x06, 0, 0, band as u8, *gain])
        }));
        Some(steps)
    }

    pub fn sidetone_packets(self, enabled: bool, level: u8) -> Option<Vec<Vec<u8>>> {
        self.capabilities().sidetone.then_some(vec![
            vec![self.report_id, 0x41, 0x11, 0, 0, u8::from(enabled)],
            vec![self.report_id, 0x61, 0x11, 0, 0, level],
        ])
    }

    pub fn noise_reduction_packets(self, enabled: bool, level: u8) -> Option<Vec<Vec<u8>>> {
        if matches!(self.model, HeadsetModel::Clavis | HeadsetModel::DeltaS) {
            let mut packets = self.ai_nc_packets(0x00, u8::from(enabled));
            if enabled {
                packets.extend(self.ai_nc_packets(0x14, level.saturating_add(1)));
            }
            return Some(packets);
        }
        if self.model == HeadsetModel::StrixGo24 {
            return Some(vec![vec![
                self.report_id,
                0x08,
                0x00,
                0xff,
                0x04,
                0x12,
                0xf1,
                0x03,
                0x52,
                if enabled { 0x0d } else { 0x0c },
            ]]);
        }
        if !self.capabilities().noise_reduction {
            return None;
        }
        let mut packets = vec![vec![self.report_id, 0x41, 0x02, 0, 0, u8::from(enabled)]];
        if self.capabilities().noise_reduction_level {
            packets.push(vec![self.report_id, 0x41, 0x10, 0, 0, level]);
        }
        Some(packets)
    }

    pub fn parse_noise_reduction(self, response: &[u8]) -> Option<NoiseReductionState> {
        (self.reads_noise_reduction_from_device() && response.len() > 6).then_some(
            NoiseReductionState {
                enabled: response[5] == 1,
                level: response[6].min(2),
            },
        )
    }

    pub fn reset_packet(self) -> Vec<u8> {
        vec![self.report_id, 0x50, 0x40]
    }

    /// 基类 `TurnLightingOn/Off` 发 `51 10`。CetraRgb、DeltaS 的 TurnLightingOn 为空；
    /// Clavis 只覆写 TurnLightingOff（见 `lighting_off_plan`），开灯仍走基类（Clavis.cs:126）。
    pub fn lighting_toggle_packet(self, enabled: bool) -> Option<Vec<u8>> {
        let overridden = if enabled {
            matches!(self.model, HeadsetModel::CetraRgb | HeadsetModel::DeltaS)
        } else {
            matches!(
                self.model,
                HeadsetModel::CetraRgb | HeadsetModel::Clavis | HeadsetModel::DeltaS
            )
        };
        (self.capabilities().rgb && !overridden).then_some(vec![
            self.report_id,
            0x51,
            0x10,
            0,
            0,
            u8::from(enabled),
        ])
    }

    /// `ParseLighting`：只有合法的效果值才更新 effect，否则保留上一次的 effect。
    /// 基类 config[5] ∈ 1..=5，亮度 `min(config[6], 100)`，颜色 config[7..10]（AsusHeadset.cs:470）；
    /// Clavis config[5] ∈ 1..=6，不读亮度，颜色 config[10..13]（Clavis.cs:99）；
    /// CetraSpeedNova config[6] ∈ 1..=4，不读亮度，颜色 config[7..10]（CetraSpeedNova.cs:53）。
    pub fn parse_lighting(
        self,
        previous: HeadsetLighting,
        config: &[u8],
    ) -> Option<HeadsetLighting> {
        let (effect_offset, max_effect, color_offset, reads_brightness) = match self.model {
            HeadsetModel::CetraSpeedNova => (6, 4, 7, false),
            HeadsetModel::Clavis => (5, 6, 10, false),
            _ => (5, 5, 7, true),
        };
        let effect = *config.get(effect_offset)?;
        let mut lighting = previous;
        if (1..=max_effect).contains(&effect) {
            lighting.mode = HeadsetLightingMode::from_value(i32::from(effect))?;
        }
        if reads_brightness {
            lighting.brightness = (*config.get(6)?).min(100);
        }
        lighting.color = Rgb {
            r: *config.get(color_offset)?,
            g: *config.get(color_offset + 1)?,
            b: *config.get(color_offset + 2)?,
        };
        Some(lighting)
    }

    pub fn lighting_packet(self, mode: HeadsetLightingMode, brightness: u8, color: Rgb) -> Vec<u8> {
        match self.model {
            HeadsetModel::CetraRgb => {
                let animated = u8::from(matches!(
                    mode,
                    HeadsetLightingMode::Breathing | HeadsetLightingMode::ColorCycle
                ));
                let color = if mode == HeadsetLightingMode::ColorCycle {
                    Rgb::BLACK
                } else {
                    color
                };
                vec![
                    self.report_id,
                    0x51,
                    0x28,
                    0,
                    0,
                    mode as u8,
                    animated,
                    0,
                    0xff,
                    0,
                    color.r,
                    color.g,
                    color.b,
                ]
            }
            HeadsetModel::CetraSpeedNova => vec![
                self.report_id,
                0x51,
                0x28,
                0,
                0,
                1,
                mode as u8,
                color.r,
                color.g,
                color.b,
            ],
            HeadsetModel::Clavis => {
                let animated = u8::from(matches!(
                    mode,
                    HeadsetLightingMode::Breathing | HeadsetLightingMode::ColorCycle
                ));
                vec![
                    self.report_id,
                    0x51,
                    0x28,
                    0,
                    0,
                    mode as u8,
                    animated,
                    4,
                    0,
                    0,
                    color.r,
                    color.g,
                    color.b,
                ]
            }
            _ => vec![
                self.report_id,
                0x51,
                0x28,
                0,
                0,
                mode as u8,
                brightness,
                color.r,
                color.g,
                color.b,
            ],
        }
    }

    pub fn apply_lighting_packet(self) -> Vec<u8> {
        vec![self.report_id, 0x50, 0x55]
    }

    pub fn lighting_apply_plan(
        self,
        mode: HeadsetLightingMode,
        brightness: u8,
        color: Rgb,
    ) -> Option<Vec<Vec<u8>>> {
        if !self.capabilities().rgb || self.model == HeadsetModel::DeltaS {
            return None;
        }
        if self.model == HeadsetModel::Clavis {
            return Some(vec![
                self.lighting_packet(mode, brightness, Rgb::BLACK),
                self.apply_lighting_packet(),
                self.lighting_packet(mode, brightness, color),
                self.apply_lighting_packet(),
            ]);
        }
        // 基类 ApplyLighting() 为空，只有 CetraRgb、CetraSpeedNova、Clavis 覆写为发送 50 55（AsusHeadset.cs:484）
        let mut packets = vec![self.lighting_packet(mode, brightness, color)];
        if self.sends_apply_lighting() {
            packets.push(self.apply_lighting_packet());
        }
        Some(packets)
    }

    fn sends_apply_lighting(self) -> bool {
        matches!(
            self.model,
            HeadsetModel::CetraRgb | HeadsetModel::CetraSpeedNova | HeadsetModel::Clavis
        )
    }

    /// DeltaS 关灯需要提交延时，改用 `delta_s_lighting_off_plan`，这里返回 None。
    pub fn lighting_off_plan(self) -> Option<Vec<Vec<u8>>> {
        if !self.capabilities().rgb {
            return None;
        }
        if matches!(self.model, HeadsetModel::CetraRgb | HeadsetModel::Clavis) {
            return Some(vec![
                self.lighting_packet(HeadsetLightingMode::Static, 0, Rgb::BLACK),
                self.apply_lighting_packet(),
            ]);
        }
        self.lighting_toggle_packet(false)
            .map(|packet| vec![packet])
    }

    pub fn energy_settings_packet(
        self,
        low_battery_warning: u8,
        sleep_timer_minutes: u8,
    ) -> Option<Vec<u8>> {
        self.energy_settings_packet_with_prompt(low_battery_warning, sleep_timer_minutes, true)
    }

    pub fn energy_settings_packet_with_prompt(
        self,
        low_battery_warning: u8,
        sleep_timer_minutes: u8,
        low_battery_prompt: bool,
    ) -> Option<Vec<u8>> {
        if self.model == HeadsetModel::StrixGo24 {
            let seconds = u16::from(sleep_timer_minutes) * 60;
            Some(vec![
                self.report_id,
                0x0a,
                0,
                0xff,
                4,
                0x12,
                0xf1,
                5,
                0x52,
                0x0b,
                seconds as u8,
                (seconds >> 8) as u8,
            ])
        } else if self.capabilities().battery {
            Some(vec![
                self.report_id,
                0x51,
                0x37,
                0,
                0,
                sleep_timer_minutes,
                low_battery_warning,
                u8::from(low_battery_prompt),
            ])
        } else {
            None
        }
    }
}

pub const ALL_HEADSET_MODELS: [HeadsetModel; 8] = [
    HeadsetModel::CetraRgb,
    HeadsetModel::CetraSpeedNova,
    HeadsetModel::Clavis,
    HeadsetModel::DeltaS,
    HeadsetModel::DeltaIi,
    HeadsetModel::DeltaIiKjp,
    HeadsetModel::Pelta,
    HeadsetModel::StrixGo24,
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HeadsetLighting {
    pub mode: HeadsetLightingMode,
    pub brightness: u8,
    pub color: Rgb,
}

/// `ReadLighting` 的结果：`mode` 对应 C# `LightingMode`，`effect` 对应 `effect`/`Brightness`/`LightingColor`。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HeadsetLightingRead {
    pub mode: HeadsetLightingMode,
    pub effect: HeadsetLighting,
}

const DELTA_S_CONTROLLERS: [u8; 2] = [0xcc, 0xce];

fn delta_s_register(report_id: u8, controller: u8, register: u8, data: &[u8]) -> Vec<u8> {
    [
        report_id,
        0x80,
        0x00,
        controller,
        0x00,
        0x01,
        register,
        data.len() as u8,
    ]
    .into_iter()
    .chain(data.iter().copied())
    .collect()
}

fn delta_s_pause(report_id: u8, paused: bool) -> Vec<u8> {
    vec![report_id, 0x60, 0x10, 0x00, 0x00, u8::from(!paused)]
}

pub fn delta_s_lighting_frame(
    report_id: u8,
    mode: HeadsetLightingMode,
    color: Option<Rgb>,
) -> Vec<HeadsetStep> {
    let mut steps = vec![HeadsetStep::Packet(delta_s_pause(report_id, true))];
    if let Some(color) = color {
        let mut leds = vec![0x18];
        for _ in 0..8 {
            leds.extend([color.r, color.b, color.g]);
        }
        for controller in DELTA_S_CONTROLLERS {
            steps.push(HeadsetStep::Packet(delta_s_register(
                report_id,
                controller,
                0x00,
                &[0x81, 0x60],
            )));
            steps.push(HeadsetStep::Packet(delta_s_register(
                report_id, controller, 0x03, &leds,
            )));
        }
        steps.push(HeadsetStep::Packet(delta_s_pause(report_id, false)));
        steps.push(HeadsetStep::Packet(delta_s_pause(report_id, true)));
    }
    let mut config = [0; 17];
    config[0] = 0x10;
    config[2] = mode as u8;
    config[16] = 0x01;
    for controller in DELTA_S_CONTROLLERS {
        steps.push(HeadsetStep::Packet(delta_s_register(
            report_id,
            controller,
            0x00,
            &[0x80, 0x20],
        )));
        steps.push(HeadsetStep::Packet(delta_s_register(
            report_id, controller, 0x03, &config,
        )));
    }
    for commit in [0x55, 0xaa] {
        for controller in DELTA_S_CONTROLLERS {
            steps.push(HeadsetStep::Packet(delta_s_register(
                report_id,
                controller,
                0x00,
                &[0x80, 0xa0],
            )));
            steps.push(HeadsetStep::Packet(delta_s_register(
                report_id,
                controller,
                0x01,
                &[commit],
            )));
        }
        steps.push(HeadsetStep::DelayMs(20));
    }
    steps.push(HeadsetStep::Packet(delta_s_pause(report_id, false)));
    steps
}

pub fn delta_s_lighting_plan(
    report_id: u8,
    mode: HeadsetLightingMode,
    color: Rgb,
) -> Vec<HeadsetStep> {
    let has_color = !matches!(
        mode,
        HeadsetLightingMode::ColorCycle | HeadsetLightingMode::Rainbow
    );
    let mut plan = delta_s_lighting_frame(report_id, mode, has_color.then_some(Rgb::BLACK));
    plan.extend(delta_s_lighting_frame(
        report_id,
        mode,
        has_color.then_some(color),
    ));
    plan
}

/// DeltaS `TurnLightingOff`：连续写两帧黑色 Static（DeltaS.cs:132），之后保存 Off 到 AppConfig。
pub fn delta_s_lighting_off_plan(report_id: u8) -> Vec<HeadsetStep> {
    let mut plan = delta_s_lighting_frame(report_id, HeadsetLightingMode::Static, Some(Rgb::BLACK));
    plan.extend(delta_s_lighting_frame(
        report_id,
        HeadsetLightingMode::Static,
        Some(Rgb::BLACK),
    ));
    plan
}

/// DeltaS `SetDirectMode`：每个控制器写 `80 20`/`01 enabled`，再写 `80 2F`/`01 01`（DeltaS.cs:97）。
pub fn delta_s_direct_mode_packets(report_id: u8, enabled: bool) -> Vec<Vec<u8>> {
    let mut packets = Vec::new();
    for controller in DELTA_S_CONTROLLERS {
        packets.extend([
            delta_s_register(report_id, controller, 0x00, &[0x80, 0x20]),
            delta_s_register(report_id, controller, 0x01, &[u8::from(enabled)]),
            delta_s_register(report_id, controller, 0x00, &[0x80, 0x2f]),
            delta_s_register(report_id, controller, 0x01, &[0x01]),
        ]);
    }
    packets
}

/// DeltaS `EnterMusic`：暂停总线后开启直写模式（DeltaS.cs:108）。
pub fn delta_s_enter_music_packets(report_id: u8) -> Vec<Vec<u8>> {
    let mut packets = vec![delta_s_pause(report_id, true)];
    packets.extend(delta_s_direct_mode_packets(report_id, true));
    packets
}

/// DeltaS `ExitMusic`：暂停总线、关闭直写模式、恢复总线（DeltaS.cs:114）。
pub fn delta_s_exit_music_packets(report_id: u8) -> Vec<Vec<u8>> {
    let mut packets = vec![delta_s_pause(report_id, true)];
    packets.extend(delta_s_direct_mode_packets(report_id, false));
    packets.push(delta_s_pause(report_id, false));
    packets
}

pub fn delta_s_music_packet(report_id: u8, color: Rgb) -> Vec<u8> {
    let mut packet = vec![report_id, 0x60, 0x20, 0x00, 0x00];
    for _ in 0..16 {
        packet.extend([color.r, color.b, color.g]);
    }
    packet
}

#[cfg(test)]
mod source_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn product_id_lookup_returns_known_headset_model() {
        assert_eq!(
            Headset::model_for_product_id(0x1ad3).map(|headset| headset.model),
            Some(HeadsetModel::CetraSpeedNova)
        );
        assert_eq!(Headset::model_for_product_id(0xffff), None);
    }

    #[test]
    fn model_identity_and_capabilities_follow_peripheral_overrides() {
        let cetra = Headset::new(HeadsetModel::CetraRgb);
        assert_eq!(cetra.product_id(), 0x1965);
        assert_eq!(cetra.capabilities().packet_size, 32);
        assert!(!cetra.capabilities().battery);
        assert_eq!(cetra.capabilities().usage_page, 0xff53);
        assert_eq!(Headset::new(HeadsetModel::StrixGo24).report_id, 0xff);
    }

    #[test]
    fn overrides_that_differ_from_the_base_class() {
        for model in ALL_HEADSET_MODELS {
            let headset = Headset::new(model);
            let battery = headset.capabilities().battery;
            let power = battery && model != HeadsetModel::CetraSpeedNova;
            assert_eq!(headset.has_power_settings(), power, "{model:?}");
            assert_eq!(
                headset.capabilities().microphone_type,
                model == HeadsetModel::Clavis,
                "{model:?}"
            );
        }
        assert!(
            Headset::new(HeadsetModel::CetraSpeedNova)
                .capabilities()
                .battery
        );
    }

    #[test]
    fn display_names_match_headset_model_overrides() {
        let expected = [
            (HeadsetModel::CetraRgb, "ROG Cetra RGB"),
            (HeadsetModel::CetraSpeedNova, "ROG Cetra SpeedNova"),
            (HeadsetModel::Clavis, "ROG Clavis"),
            (HeadsetModel::DeltaS, "ROG Delta S"),
            (HeadsetModel::DeltaIi, "ROG Delta II"),
            (HeadsetModel::DeltaIiKjp, "ROG Delta II KJP"),
            (HeadsetModel::Pelta, "ROG Pelta"),
        ];
        for (model, name) in expected {
            assert_eq!(Headset::new(model).display_name(), name);
        }
    }

    #[test]
    fn common_battery_parser_uses_source_offsets() {
        let headset = Headset::new(HeadsetModel::DeltaIi);
        let response = [0, 0, 0, 0, 0, 12, 88, 20, 1];
        assert_eq!(
            headset.parse_battery(&response, &[0, 0, 0, 0, 0, 1]),
            Some(HeadsetBattery {
                battery: 88,
                charging: true,
                sleep_timer: 12,
                low_battery_warning: 20,
                low_battery_prompt: true
            })
        );
    }

    #[test]
    fn response_classifier_rejects_headset_nak_payload_and_unmatched_commands() {
        let request = [0xcc, 0x12, 0x07];
        assert_eq!(
            classify_response(&request, &[0xcc, 0x12, 0x07, 0, 0, 1]),
            HeadsetResponseKind::Matched
        );
        assert_eq!(
            classify_response(&request, &[0xcc, 0xff, 0xaa]),
            HeadsetResponseKind::Error
        );
        assert_eq!(
            classify_response(&request, &[0xcc, 0x12, 0x07, 0, 0, 0xff, 0xaa]),
            HeadsetResponseKind::Error
        );
        assert_eq!(
            classify_response(&request, &[0xcc, 0x12, 0x08, 0, 0, 1]),
            HeadsetResponseKind::Other
        );
        assert_eq!(
            classify_response(&request, &[0xcc, 0x12]),
            HeadsetResponseKind::Truncated
        );
    }

    #[test]
    fn response_exchange_skips_events_and_stops_after_match_or_error() {
        let request = [0xcc, 0x12, 0x07];
        let event = [0xcc, 0x70, 0x01];
        let matched = [0xcc, 0x12, 0x07, 0, 0, 1];
        assert_eq!(
            response_exchange_plan(&request, &[&event, &event, &matched]),
            Some(ResponseExchangePlan {
                reads: 3,
                outcome: HeadsetResponseKind::Matched,
            })
        );
        assert_eq!(
            response_exchange_plan(&request, &[&[0xcc, 0xff, 0xaa], &matched]),
            Some(ResponseExchangePlan {
                reads: 1,
                outcome: HeadsetResponseKind::Error,
            })
        );
        assert_eq!(response_exchange_plan(&request, &[]), None);
    }

    #[test]
    fn response_exchange_caps_unmatched_event_reads_at_four() {
        let request = [0xcc, 0x12, 0x07];
        let event = [0xcc, 0x70, 0x01];
        assert_eq!(
            response_exchange_plan(&request, &[&event, &event, &event, &event, &event]),
            Some(ResponseExchangePlan {
                reads: 4,
                outcome: HeadsetResponseKind::Other,
            })
        );
    }

    #[test]
    fn speed_nova_keeps_left_right_case_and_charging_bit() {
        let headset = Headset::new(HeadsetModel::CetraSpeedNova);
        assert_eq!(
            headset.parse_cetra_speed_nova_battery(&[0, 0, 0, 0, 0, 3, 77, 66, 55]),
            Some(CetraSpeedNovaBattery {
                left: 77,
                right: 66,
                case: 55,
                charging: true
            })
        );
    }

    #[test]
    fn strix_go_voltage_mapping_and_sleep_timer_are_pure() {
        let headset = Headset::new(HeadsetModel::StrixGo24);
        let mut response = vec![0; 23];
        response[1] = 0x1b;
        response[9] = 0x0a;
        response[11] = 0xc8;
        response[12] = 0x0f;
        response[21] = 0x3c;
        response[22] = 0x00;
        assert_eq!(
            headset.parse_strix_battery(&response),
            Some(StrixGo24Battery {
                millivolts: 0x0fc8,
                battery: 75,
                charging: true,
                sleep_timer_minutes: 1
            })
        );
    }

    #[test]
    fn model_specific_lighting_packets_preserve_report_and_color_layout() {
        let packet = Headset::new(HeadsetModel::CetraRgb).lighting_packet(
            HeadsetLightingMode::ColorCycle,
            50,
            Rgb { r: 1, g: 2, b: 3 },
        );
        assert_eq!(
            packet,
            vec![0xcc, 0x51, 0x28, 0, 0, 4, 1, 0, 0xff, 0, 0, 0, 0]
        );
        let clavis = Headset::new(HeadsetModel::Clavis).lighting_packet(
            HeadsetLightingMode::Static,
            50,
            Rgb { r: 1, g: 2, b: 3 },
        );
        assert_eq!(&clavis[..10], &[0xcc, 0x51, 0x28, 0, 0, 1, 0, 4, 0, 0]);
        assert_eq!(&clavis[10..], &[1, 2, 3]);
    }

    #[test]
    fn lighting_parser_clamps_brightness_and_energy_packets_encode_minutes() {
        let headset = Headset::new(HeadsetModel::DeltaIi);
        assert_eq!(
            headset.parse_lighting(
                HeadsetLighting {
                    mode: HeadsetLightingMode::Static,
                    brightness: 0,
                    color: Rgb::BLACK
                },
                &[0, 0, 0, 0, 0, 2, 250, 1, 2, 3]
            ),
            Some(HeadsetLighting {
                mode: HeadsetLightingMode::Breathing,
                brightness: 100,
                color: Rgb { r: 1, g: 2, b: 3 }
            })
        );
        assert_eq!(
            headset.energy_settings_packet(20, 5),
            Some(vec![0xcc, 0x51, 0x37, 0, 0, 5, 20, 1])
        );
        assert_eq!(headset.apply_lighting_packet(), vec![0xcc, 0x50, 0x55]);
    }

    #[test]
    fn audio_requests_and_control_packets_follow_capability_gates() {
        let delta = Headset::new(HeadsetModel::DeltaIi);
        assert_eq!(
            delta.audio_read_requests(),
            vec![
                vec![0xcc, 0x12, 0x21],
                vec![0xcc, 0x12, 0x24],
                vec![0xcc, 0x12, 0x19],
                vec![0xcc, 0x41, 0x20],
                vec![0xcc, 0x12, 0x28]
            ]
        );
        assert_eq!(
            Headset::new(HeadsetModel::Clavis).noise_reduction_packets(true, 2),
            Some(vec![
                vec![0xcc, 0x80, 0, 0xba, 0, 4, 0x2a, 0x0c, 0x20, 0x10, 4, 1],
                vec![
                    0xcc, 0x80, 0, 0xba, 0, 4, 0x2a, 0x0c, 0x20, 0x0c, 4, 0, 0, 0, 0x21
                ],
                vec![0xcc, 0x80, 0, 0xba, 0, 4, 0x2a, 0x0c, 0x20, 8, 4, 1],
                vec![0xcc, 0x80, 1, 0xba, 0, 4, 0x2a, 0x0c, 0x20, 8, 4],
                vec![0xcc, 0x80, 0, 0xba, 0, 4, 0x2a, 0x0c, 0x20, 0x10, 4, 3],
                vec![
                    0xcc, 0x80, 0, 0xba, 0, 4, 0x2a, 0x0c, 0x20, 0x0c, 4, 0x14, 0, 0, 0x21
                ],
                vec![0xcc, 0x80, 0, 0xba, 0, 4, 0x2a, 0x0c, 0x20, 8, 4, 1],
                vec![0xcc, 0x80, 1, 0xba, 0, 4, 0x2a, 0x0c, 0x20, 8, 4]
            ])
        );
        assert_eq!(
            delta.sidetone_packets(true, 10),
            Some(vec![
                vec![0xcc, 0x41, 0x11, 0, 0, 1],
                vec![0xcc, 0x61, 0x11, 0, 0, 10]
            ])
        );
        assert_eq!(
            delta.equalizer_packets(true, Some((2, 50))),
            Some(vec![
                vec![0xcc, 0x41, 0x03, 0, 0, 1],
                vec![0xcc, 0x41, 0x06, 0, 0, 2, 50]
            ])
        );
        assert_eq!(delta.max_sidetone(), 20);
        assert_eq!(delta.max_equalizer_gain(), 100);
        assert_eq!(delta.equalizer_presets()[0].name, "Default");
        assert_eq!(delta.parse_custom_preset("1,2"), vec![50; 10]);
        assert_eq!(delta.parse_custom_preset("1,2,3,4,5,6,7,8,9,10")[9], 10);
        assert_eq!(
            delta.equalizer_gain_plan(&[10, 20]).unwrap(),
            vec![
                HeadsetStep::Packet(vec![0xcc, 0x41, 0x03, 0, 0, 1]),
                HeadsetStep::DelayMs(100),
                HeadsetStep::Packet(vec![0xcc, 0x41, 0x04, 0, 0, 10, 20]),
                HeadsetStep::Packet(vec![0xcc, 0x41, 0x06, 0, 0, 0, 10]),
                HeadsetStep::Packet(vec![0xcc, 0x41, 0x06, 0, 0, 1, 20])
            ]
        );
        assert_eq!(
            delta.parse_noise_reduction(&[0, 0, 0, 0, 0, 1, 8]),
            Some(NoiseReductionState {
                enabled: true,
                level: 2
            })
        );
        assert_eq!(delta.reset_packet(), vec![0xcc, 0x50, 0x40]);
        let speed = Headset::new(HeadsetModel::CetraSpeedNova);
        assert_eq!(speed.anc_packets(1, true, Some(2)).unwrap().len(), 3);
        assert_eq!(
            Headset::new(HeadsetModel::CetraRgb).voice_prompt_packet(1),
            None
        );
    }

    #[test]
    fn audio_response_parser_keeps_command_matching_and_model_limits() {
        let headset = Headset::new(HeadsetModel::DeltaIi);
        let mut equalizer = vec![0xcc, 0x12, 0x21, 0, 0, 1];
        equalizer.extend(0..10);
        assert_eq!(
            headset.parse_audio_response(&[0xcc, 0x12, 0x21], &equalizer),
            Some(AudioResponse::Equalizer {
                enabled: true,
                gains: [0, 1, 2, 3, 4, 5, 6, 7, 8, 9]
            })
        );
        assert_eq!(
            headset.parse_audio_response(&[0xcc, 0x12, 0x24], &[0xcc, 0x12, 0x24, 0, 0, 1]),
            Some(AudioResponse::SidetoneEnabled(true))
        );
        assert_eq!(
            headset.parse_audio_response(&[0xcc, 0x12, 0x19], &[0xcc, 0x12, 0x19, 0, 0, 99]),
            Some(AudioResponse::SidetoneLevel(20))
        );
        assert_eq!(
            headset.parse_audio_response(&[0xcc, 0x12, 0x28], &[0xcc, 0x12, 0x28, 0, 0, 2]),
            Some(AudioResponse::VoicePrompt(2))
        );
        assert_eq!(
            headset.parse_audio_response(&[0xcc, 0x12, 0x24], &[0xcc, 0x12, 0x19, 0, 0, 1]),
            None
        );
        assert_eq!(
            Headset::new(HeadsetModel::Clavis)
                .parse_audio_response(&[0xcc, 0x12, 0x21], &equalizer),
            None
        );
    }

    #[test]
    fn headset_special_models_keep_their_register_and_offset_layouts() {
        let clavis = Headset::new(HeadsetModel::Clavis);
        let microphone = clavis.microphone_type_packets(2).unwrap();
        assert_eq!(microphone.len(), 4);
        assert_eq!(
            &microphone[0][..12],
            &[0xcc, 0x80, 0, 0xba, 0, 4, 0x2a, 0x0c, 0x20, 0x10, 4, 2]
        );
        assert_eq!(microphone[3].last(), Some(&0x04));
        let mut config = vec![0; 13];
        config[5] = 6;
        config[10..13].copy_from_slice(&[3, 4, 5]);
        assert_eq!(
            clavis.parse_lighting(
                HeadsetLighting {
                    mode: HeadsetLightingMode::Static,
                    brightness: 100,
                    color: Rgb::BLACK
                },
                &config
            ),
            Some(HeadsetLighting {
                mode: HeadsetLightingMode::MqaIndicator,
                brightness: 100,
                color: Rgb { r: 3, g: 4, b: 5 }
            })
        );

        let strix = Headset::new(HeadsetModel::StrixGo24);
        assert_eq!(
            strix.noise_reduction_packets(true, 0),
            Some(vec![vec![
                0xff, 0x08, 0, 0xff, 4, 0x12, 0xf1, 3, 0x52, 0x0d
            ]])
        );
        assert_eq!(
            Headset::new(HeadsetModel::DeltaIi).lighting_toggle_packet(true),
            Some(vec![0xcc, 0x51, 0x10, 0, 0, 1])
        );
        assert_eq!(
            clavis.lighting_toggle_packet(true),
            Some(vec![0xcc, 0x51, 0x10, 0, 0, 1])
        );
        assert_eq!(clavis.lighting_toggle_packet(false), None);
    }

    #[test]
    fn lighting_apply_plans_preserve_special_model_commit_order() {
        let clavis = Headset::new(HeadsetModel::Clavis);
        let plan = clavis
            .lighting_apply_plan(HeadsetLightingMode::Static, 50, Rgb { r: 1, g: 2, b: 3 })
            .unwrap();
        assert_eq!(plan.len(), 4);
        assert_eq!(&plan[0][10..], &[0, 0, 0]);
        assert_eq!(plan[1], vec![0xcc, 0x50, 0x55]);
        assert_eq!(&plan[2][10..], &[1, 2, 3]);
        assert_eq!(plan[3], vec![0xcc, 0x50, 0x55]);

        let speed = Headset::new(HeadsetModel::CetraSpeedNova);
        assert_eq!(
            speed
                .lighting_apply_plan(HeadsetLightingMode::Static, 0, Rgb::RED)
                .unwrap()
                .len(),
            2
        );
        assert_eq!(
            speed.lighting_off_plan(),
            Some(vec![vec![0xcc, 0x51, 0x10, 0, 0, 0]])
        );
        assert_eq!(
            Headset::new(HeadsetModel::DeltaS).lighting_apply_plan(
                HeadsetLightingMode::Static,
                0,
                Rgb::RED
            ),
            None
        );
    }

    #[test]
    fn delta_s_lighting_plan_keeps_i2c_controller_order_and_commit_delays() {
        let plan = delta_s_lighting_plan(0xcc, HeadsetLightingMode::Static, Rgb::RED);
        assert_eq!(plan.len(), 44);
        assert_eq!(
            plan[0],
            HeadsetStep::Packet(vec![0xcc, 0x60, 0x10, 0, 0, 0])
        );
        let HeadsetStep::Packet(led_packet) = &plan[2] else {
            panic!("expected LED register packet")
        };
        assert_eq!(&led_packet[..9], &[0xcc, 0x80, 0, 0xcc, 0, 1, 3, 25, 0x18]);
        assert!(led_packet[9..].iter().all(|value| *value == 0));
        assert!(plan.contains(&HeadsetStep::DelayMs(20)));
        assert_eq!(
            plan.last(),
            Some(&HeadsetStep::Packet(vec![0xcc, 0x60, 0x10, 0, 0, 1]))
        );
    }

    #[test]
    fn delta_s_color_cycle_omits_color_register_writes() {
        let frame = delta_s_lighting_frame(0xcc, HeadsetLightingMode::ColorCycle, None);
        assert_eq!(frame.len(), 16);
        assert!(!frame.iter().any(|step| matches!(
            step,
            HeadsetStep::Packet(packet) if packet.len() == 33
        )));
    }

    #[test]
    fn delta_s_music_packet_uses_rbg_for_all_sixteen_leds() {
        let packet = delta_s_music_packet(0xcc, Rgb { r: 1, g: 2, b: 3 });
        assert_eq!(packet.len(), 53);
        assert_eq!(&packet[..8], &[0xcc, 0x60, 0x20, 0, 0, 1, 3, 2]);
        assert_eq!(&packet[47..], &[1, 3, 2, 1, 3, 2]);
    }
}
