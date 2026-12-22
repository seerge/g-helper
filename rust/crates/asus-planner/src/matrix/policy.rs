//! `app/AnimeMatrix/AniMatrixControl.cs` 的模式、定时和音频策略。
//! 时间、电源、HID 回复、解码像素和音频频带由调用方传入。

use super::{HidInterface, anime, float_byte, slash};

pub const PICTURE: i32 = 2;
pub const CLOCK: i32 = 3;
pub const AUDIO: i32 = 4;
pub const TEXT: i32 = 5;
pub const BATTERY_INTERVAL_MS: u32 = 180_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Device {
    Matrix(anime::Layout),
    Slash(slash::Slash),
}

pub fn select_device(
    model: &str,
    forced: Option<&str>,
    hid: &[HidInterface<'_>],
) -> Option<Device> {
    if let Some(length) = slash::model_length(model) {
        slash::detect(hid).map(|interface| Device::Slash(slash::Slash { interface, length }))
    } else if anime::model_supported(model) {
        Some(Device::Matrix(anime::Layout::detect(model, forced)))
    } else {
        None
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MatrixConfig {
    pub brightness: i32,
    pub mode: i32,
    pub auto: bool,
    pub ac_online: bool,
    pub lid_gate: bool,
    pub lid_closed: bool,
    pub preview: bool,
    pub sleeping: Option<i32>,
    pub shutdown: Option<i32>,
    pub startup: Option<i32>,
}

impl MatrixConfig {
    pub fn gated(self) -> bool {
        self.brightness == 0 || (self.auto && !self.ac_online) || (self.lid_gate && self.lid_closed)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MatrixStep {
    StopTimer,
    StopAudio,
    ClearFrames,
    Report(Box<anime::Report>),
    Picture,
    ClockTimer(u32),
    StartAudio,
    Text,
}

impl MatrixStep {
    fn report(value: anime::Report) -> Self {
        Self::Report(Box::new(value))
    }
}

pub fn set_matrix(config: MatrixConfig, wake: bool, provider_ready: bool) -> Vec<MatrixStep> {
    use MatrixStep::*;
    let mut steps = vec![StopTimer, StopAudio];
    if !provider_ready {
        return steps;
    }
    if wake {
        steps.push(MatrixStep::report(anime::wake()));
    }
    if config.gated() {
        steps.extend([
            ClearFrames,
            MatrixStep::report(anime::display_state(false)),
            MatrixStep::report(anime::display_state(false)),
        ]);
        if !config.preview {
            return steps;
        }
    } else {
        if wake {
            steps.push(MatrixStep::report(anime::wake()));
        }
        steps.extend([
            MatrixStep::report(anime::display_state(true)),
            MatrixStep::report(anime::brightness(config.brightness)),
        ]);
    }
    match config.mode {
        PICTURE => steps.extend([StopTimer, StopAudio, Picture]),
        CLOCK => steps.extend([
            StopAudio,
            ClearFrames,
            MatrixStep::report(anime::built_in(false)),
            ClockTimer(1000),
        ]),
        AUDIO => steps.extend([
            ClearFrames,
            MatrixStep::report(anime::built_in(false)),
            StartAudio,
        ]),
        TEXT => steps.extend([
            StopTimer,
            StopAudio,
            MatrixStep::report(anime::built_in(false)),
            Text,
        ]),
        running => steps.extend([
            ClearFrames,
            MatrixStep::report(anime::built_in(true)),
            MatrixStep::report(anime::animation(
                running,
                config.sleeping.unwrap_or(1),
                config.shutdown.unwrap_or(1),
                config.startup.unwrap_or(1),
            )),
        ]),
    }
    steps
}

pub fn lid_reapply(device: Option<Device>, lid_gate: bool, force: bool) -> bool {
    matches!(device, Some(Device::Matrix(_))) && (lid_gate || force)
}

pub fn battery_auto_reapply(device: Option<Device>) -> bool {
    matches!(device, Some(Device::Matrix(_)))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatrixTick {
    None,
    NextFrame,
    Clock,
}

pub fn matrix_tick(mode: i32) -> MatrixTick {
    match mode {
        PICTURE | TEXT => MatrixTick::NextFrame,
        CLOCK => MatrixTick::Clock,
        _ => MatrixTick::None,
    }
}

pub fn text_timer_ms(scrolling_frames_created: bool) -> Option<u32> {
    scrolling_frames_created.then_some(100)
}

pub fn picture_frame_delay(speed: Option<i32>, delay_property: Option<&[u8]>) -> Option<i32> {
    let bytes = delay_property?.get(..4)?.try_into().ok()?;
    Some(
        speed
            .unwrap_or(50)
            .max(i32::from_le_bytes(bytes).wrapping_mul(10)),
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PictureStep {
    DisableAnimation,
    ClearFrames,
    Generate(usize),
    AddFrame,
    Present,
    StartTimer(i32),
}

/// 仅在图像读取成功取得帧数后规划；多帧延迟缺失时保留已生成的帧。
pub fn process_picture(
    frame_count: usize,
    speed: Option<i32>,
    delay: Option<&[u8]>,
) -> Vec<PictureStep> {
    use PictureStep::*;
    let mut steps = vec![DisableAnimation, ClearFrames];
    if frame_count > 1 {
        for i in 0..frame_count {
            steps.extend([Generate(i), AddFrame]);
        }
        if let Some(ms) = picture_frame_delay(speed, delay).filter(|&ms| ms > 0) {
            steps.push(StartTimer(ms));
        }
    } else {
        steps.extend([Generate(0), Present]);
    }
    steps
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SlashConfig<'a> {
    pub brightness: i32,
    pub mode: i32,
    pub interval: i32,
    pub custom: Option<&'a str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlashStep {
    StopAudio,
    Send(slash::Report),
    Read(slash::Report),
    StartBatteryTimer(u32),
    BatteryTick,
    StartAudio { mode: i32, brightness: i32 },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SlashReplies {
    pub mode: Option<slash::Report>,
    pub dark: Option<slash::Report>,
}

pub fn set_slash(
    device: slash::Slash,
    config: SlashConfig<'_>,
    wake: bool,
    provider_ready: bool,
    replies: SlashReplies,
) -> Vec<SlashStep> {
    use SlashStep::*;
    let mut steps = vec![StopAudio];
    if !provider_ready {
        return steps;
    }
    if wake {
        steps.extend(device.wake().map(Send));
    }
    steps.push(Send(device.enabled(config.brightness != 0)));
    if config.brightness == 0 {
        return steps;
    }
    match config.mode {
        slash::STATIC if config.custom.is_some_and(|value| !value.is_empty()) => {
            if let Some(data) = config.custom.and_then(slash::parse_custom) {
                steps.extend(device.custom(&data).map(Send));
            }
        }
        slash::BATTERY_LEVEL => steps.extend([StartBatteryTimer(BATTERY_INTERVAL_MS), BatteryTick]),
        slash::AUDIO | slash::AUDIO_SPECTRUM => {
            steps.extend(device.empty().map(Send));
            steps.push(StartAudio {
                mode: config.mode,
                brightness: config.brightness,
            });
        }
        slash::DARK => {
            steps.extend(device.init().map(Send));
            let query = device.record_query(0xab);
            steps.extend([Send(query), Read(query)]);
            if let Some(update) = slash::flag_update(replies.dark, false) {
                steps.push(Send(update));
            }
        }
        _ => {
            steps.extend(device.init().map(Send));
            let query = device.mode_query();
            steps.extend([
                Send(query),
                Read(query),
                Send(device.mode_update(config.mode, replies.mode)),
                Send(device.options(true, config.brightness, config.interval)),
                Send(device.save()),
            ]);
        }
    }
    steps
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BatteryTick {
    NoDevice,
    StopTimer,
    InvalidReading,
    Update(Box<[slash::Report; 4]>),
}

pub fn battery_tick(
    device: Option<slash::Slash>,
    mode: i32,
    brightness: i32,
    percent: Option<u8>,
    limit: Option<i32>,
) -> BatteryTick {
    let Some(device) = device else {
        return BatteryTick::NoDevice;
    };
    if mode != slash::BATTERY_LEVEL {
        return BatteryTick::StopTimer;
    }
    device
        .battery_pattern(brightness, percent, limit)
        .map_or(BatteryTick::InvalidReading, |packets| {
            BatteryTick::Update(Box::new(packets))
        })
}

pub const AUDIO_BANDS: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioTarget {
    MatrixBars(anime::Layout),
    MatrixSpectrogram(anime::Layout),
    Slash {
        device: slash::Slash,
        mode: i32,
        brightness: i32,
    },
}

impl AudioTarget {
    pub fn matrix(layout: anime::Layout, audio_mode: i32) -> Self {
        if audio_mode == 1 {
            Self::MatrixSpectrogram(layout)
        } else {
            Self::MatrixBars(layout)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioFrame {
    Matrix(anime::Frame),
    Slash(slash::Report),
}

#[derive(Debug, Clone, Default)]
pub struct AudioState {
    last_present: i64,
    maxima: Vec<f64>,
    last_spectro: i64,
    peaks: [f64; AUDIO_BANDS],
    slices: Vec<[u8; AUDIO_BANDS]>,
}

impl AudioState {
    /// Matrix SetAudio 清除历史像素切片，保留归一化历史、峰值和时间。
    pub fn clear_slices(&mut self) {
        self.slices.clear();
    }

    #[allow(clippy::chunks_exact_to_as_chunks)]
    pub fn sample(
        &mut self,
        now_ms: i64,
        audio: [f64; AUDIO_BANDS],
        target: AudioTarget,
    ) -> Option<AudioFrame> {
        if now_ms.abs_diff(self.last_present) < 30 {
            return None;
        }
        self.last_present = now_ms;
        let bars = audio.map(|n| (n * 10_000.0).sqrt());
        let max = bars.iter().copied().fold(2.0, f64::max);
        self.maxima.push(max);
        if self.maxima.len() > 20 {
            self.maxima.remove(0);
        }
        let average = self.maxima.iter().sum::<f64>() / self.maxima.len() as f64;
        match target {
            AudioTarget::MatrixBars(layout) => {
                let mut frame = anime::Frame::new(layout);
                if average > 2.0 {
                    for (i, bar) in bars.into_iter().enumerate() {
                        frame.draw_bar(20 - i as i32, bar * 20.0 / average);
                    }
                }
                Some(AudioFrame::Matrix(frame))
            }
            AudioTarget::MatrixSpectrogram(layout) => {
                for (peak, bar) in self.peaks.iter_mut().zip(bars) {
                    *peak = peak.max(bar);
                }
                if now_ms.saturating_sub(self.last_spectro) < 250 || self.maxima.len() < 20 {
                    return None;
                }
                self.last_spectro = now_ms;
                let slice = self
                    .peaks
                    .map(|peak| ((peak / average).powi(2) * 255.0).min(255.0) as u8);
                self.peaks.fill(0.0);
                self.slices.insert(0, slice);
                let depth = (layout.columns + layout.full_rows / 2) as usize;
                if self.slices.len() == 1 {
                    self.slices.resize(depth, slice);
                }
                self.slices.truncate(depth);
                let mut frame = anime::Frame::new(layout);
                for (i, bands) in self.slices.iter().enumerate() {
                    frame.draw_spectrogram_row(i as i32, bands);
                }
                Some(AudioFrame::Matrix(frame))
            }
            AudioTarget::Slash {
                device,
                mode: slash::AUDIO,
                brightness,
            } => {
                let bass = 30.0 * (bars[0] + bars[1]) / average;
                let treble = 10.0 * (bars[3] + bars[4] + bars[5] + bars[6]) / average;
                Some(AudioFrame::Slash(
                    device.audio_pattern(brightness, bass, treble),
                ))
            }
            AudioTarget::Slash { device, .. } => {
                let mut payload = [0; 7];
                for (i, pair) in bars.as_slice().chunks_exact(2).take(7).enumerate() {
                    payload[6 - i] = float_byte(
                        (((pair[0] + pair[1]) / 2.0 / average).powi(2) * 143.0).min(255.0),
                    );
                }
                Some(AudioFrame::Slash(device.continue_custom(&payload)))
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClockLine {
    pub content: ClockContent,
    pub size: f32,
    pub bottom: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClockContent {
    Time,
    Date,
    Battery,
}

pub fn clock_lines(model: anime::Model, battery: bool, default_font: bool) -> Vec<ClockLine> {
    use ClockContent::*;
    let make = |content, size: f32, bottom| {
        let (size, bottom) = if default_font {
            (size, bottom)
        } else if size > 12.0 {
            (13.0, bottom - 2.5)
        } else {
            (10.0, bottom - 2.2)
        };
        ClockLine {
            content,
            size,
            bottom,
        }
    };
    if model == anime::Model::Strix {
        vec![make(if battery { Battery } else { Time }, 15.0, 1.0)]
    } else {
        vec![
            make(Time, 15.0, 6.0),
            make(if battery { Battery } else { Date }, 11.5, 0.0),
        ]
    }
}

pub fn clock_time_format(format: Option<&str>, second: u8, default_font: bool) -> String {
    let format = format.unwrap_or(DEFAULT_TIME_FORMAT);
    if !second.is_multiple_of(2) {
        format.replace(':', if default_font { "  " } else { " " })
    } else {
        format.to_owned()
    }
}

pub const DEFAULT_TIME_FORMAT: &str = "HH:mm";
pub const DEFAULT_DATE_FORMAT: &str = "yy.MM.dd";

/// 返回首次格式化的结果，或要求调用方用默认格式重试。
pub fn clock_format_result(result: Option<&str>, time: bool) -> Result<&str, &'static str> {
    result.ok_or(if time {
        DEFAULT_TIME_FORMAT
    } else {
        DEFAULT_DATE_FORMAT
    })
}

pub fn clock_date_format(format: Option<&str>) -> &str {
    format.unwrap_or(DEFAULT_DATE_FORMAT)
}
