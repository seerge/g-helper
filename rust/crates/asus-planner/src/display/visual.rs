//! `app/Display/VisualControl.cs` 的色域、视觉模式、双屏命令、输出分类、
//! 拒绝回退、单次初始化重试和 OLED 调光参数。结果只包含数值参数及分支。
//! 不定位二进制文件，不启动进程，不提权、不访问 ICC 文件或注册表。

use asus_model::ModelIdentity;

use super::{
    brightness::dimming_level,
    native::{ColorLookupError, ColorStatus},
};

pub const DEFAULT_COLOR_TEMP: i32 = 50;
pub const E_READING_PROFILE: &str = "Asus_Monochrome.icm";

pub mod command {
    pub const NONE: i32 = -1;
    pub const VIVO_NORMAL: i32 = 1;
    pub const VIVO_VIVID: i32 = 2;
    pub const VIVO_MANUAL: i32 = 6;
    pub const VIVO_EYECARE: i32 = 7;
    pub const INIT: i32 = 10;
    pub const DIMMING_VIVO: i32 = 9;
    pub const DIMMING_VISUAL: i32 = 19;
    pub const DIMMING_DUO: i32 = 109;
    pub const DIMMING_VISUAL_DUO: i32 = 319;
    pub const GAMUT: i32 = 200;
    pub const GAMUT_DUO: i32 = 201;
    pub const DEFAULT: i32 = 11;
    pub const RACING: i32 = 21;
    pub const SCENERY: i32 = 22;
    pub const RTS: i32 = 23;
    pub const FPS: i32 = 24;
    pub const CINEMA: i32 = 25;
    pub const VIVID: i32 = 13;
    pub const EYECARE: i32 = 17;
    pub const E_READING: i32 = 212;
    pub const E_READING_DUO: i32 = 213;
    pub const E_READING_VIVO: i32 = 210;
    pub const E_READING_VIVO_DUO: i32 = 211;
    pub const DISABLED: i32 = 18;
}

use command::*;

pub const TEMPERATURES: [(i32, &str); 7] = [
    (0, "Warmest"),
    (15, "Warmer"),
    (30, "Warm"),
    (50, "Neutral"),
    (70, "Cold"),
    (85, "Colder"),
    (100, "Coldest"),
];
pub const EYE_CARE_LEVELS: [i32; 5] = [0, 1, 2, 3, 4];

pub fn default_gamut(model: &ModelIdentity) -> i32 {
    if model.is_vivo_zen_pro() { 0 } else { 50 }
}

pub fn default_visual_mode(model: &ModelIdentity) -> i32 {
    if model.is_vivo_zen_pro() {
        VIVO_NORMAL
    } else {
        DEFAULT
    }
}

pub fn visual_modes(model: &ModelIdentity) -> &'static [(i32, &'static str)] {
    if model.is_vivo_zen_pro() {
        &[
            (VIVO_NORMAL, "Default"),
            (VIVO_VIVID, "Vivid"),
            (VIVO_MANUAL, "Manual"),
            (VIVO_EYECARE, "Eyecare"),
            (E_READING, "E-Reading"),
        ]
    } else {
        &[
            (DEFAULT, "Default"),
            (RACING, "Racing"),
            (SCENERY, "Scenery"),
            (RTS, "RTS/RPG"),
            (FPS, "FPS"),
            (CINEMA, "Cinema"),
            (VIVID, "Vivid"),
            (EYECARE, "Eyecare"),
            (E_READING, "E-Reading"),
            (DISABLED, "Disabled"),
        ]
    }
}

/// File names are observed *.icm entries in directory enumeration order.
pub fn gamut_modes(model: &ModelIdentity, icm_names: &[&str]) -> Vec<(i32, &'static str)> {
    if icm_names.is_empty() {
        return Vec::new();
    }
    let base = default_gamut(model);
    let mut modes = vec![(base, "Gamut: Native")];
    for name in icm_names {
        for (delta, marker, label) in [
            (1, "sRGB", "Gamut: sRGB"),
            (3, "DCIP3", "Gamut: DCIP3"),
            (4, "DisplayP3", "Gamut: DisplayP3"),
        ] {
            let id = base + delta;
            if name.contains(marker) && !modes.iter().any(|&(existing, _)| existing == id) {
                modes.push((id, label));
            }
        }
    }
    modes
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VisualRegistryStatus {
    MissingKey,
    MissingValue,
    Value(i32),
}

pub fn visual_enabled(status: VisualRegistryStatus) -> bool {
    match status {
        VisualRegistryStatus::MissingKey => false,
        VisualRegistryStatus::MissingValue => true,
        VisualRegistryStatus::Value(value) => value > 0,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SplendidCall {
    pub command: i32,
    pub params: [Option<i32>; 3],
}

impl SplendidCall {
    fn new(command: i32, p1: Option<i32>, p2: Option<i32>, p3: Option<i32>) -> Self {
        Self {
            command,
            params: [p1, p2, p3],
        }
    }

    /// Null fields are empty. The separators are present even at the end.
    pub fn argument_text(self) -> String {
        let [p1, p2, p3] = self
            .params
            .map(|value| value.map_or_else(String::new, |n| n.to_string()));
        format!("{} {p1} {p2} {p3}", self.command)
    }
}

pub fn duo_command(command: i32, duo: bool) -> Option<i32> {
    if !duo {
        return None;
    }
    Some(match command {
        VIVO_NORMAL | VIVO_VIVID | VIVO_MANUAL | VIVO_EYECARE => command + 100,
        DIMMING_VIVO => DIMMING_DUO,
        DIMMING_VISUAL => DIMMING_VISUAL_DUO,
        GAMUT => GAMUT_DUO,
        E_READING_VIVO => E_READING_VIVO_DUO,
        E_READING => E_READING_DUO,
        DEFAULT | VIVID | EYECARE | DISABLED | RACING | SCENERY | RTS | FPS | CINEMA => {
            command + 300
        }
        _ => return None,
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SplendidAvailability {
    pub oled: bool,
    pub amd: bool,
    pub amd_oled_optimization: bool,
    pub internal_display: bool,
    pub external_display: bool,
    pub splendid_available: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SplendidDispatch {
    OledPowerOptimization,
    InternalOffWithExternal,
    Unavailable,
    Calls(Vec<SplendidCall>),
}

pub fn splendid_calls(
    call: SplendidCall,
    availability: SplendidAvailability,
    model: &ModelIdentity,
) -> SplendidDispatch {
    if availability.oled && availability.amd && availability.amd_oled_optimization {
        return SplendidDispatch::OledPowerOptimization;
    }
    if !availability.internal_display && availability.external_display {
        return SplendidDispatch::InternalOffWithExternal;
    }
    if !availability.splendid_available {
        return SplendidDispatch::Unavailable;
    }
    let mut calls = Vec::new();
    if let Some(command) = duo_command(call.command, model.is_duo()) {
        calls.push(SplendidCall { command, ..call });
    }
    calls.push(call);
    SplendidDispatch::Calls(calls)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SplendidResult {
    Done,
    Refused,
    NeedsInit,
    VisualDisabled,
}

pub fn classify_splendid_output(text: &str, model: &ModelIdentity) -> SplendidResult {
    if text.contains("file not exist") || (text.is_empty() && !model.is_vivo_zen_pro()) {
        SplendidResult::NeedsInit
    } else if text.contains("return code: -1") {
        SplendidResult::Refused
    } else if text.contains("Visual is disabled") {
        SplendidResult::VisualDisabled
    } else {
        SplendidResult::Done
    }
}

impl SplendidResult {
    /// RunSplendid proposes ActiveGVStatus=1 before returning the needs-init code.
    pub fn active_gv_status(self) -> Option<i32> {
        (self == Self::VisualDisabled).then_some(1)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GamutSetting {
    pub saved_gamut: i32,
    pub call: SplendidCall,
}

pub fn set_gamut(
    mode: Option<i32>,
    skip_gamut: bool,
    model: &ModelIdentity,
) -> Option<GamutSetting> {
    if skip_gamut {
        return None;
    }
    let mode = mode
        .filter(|&mode| mode >= 0)
        .unwrap_or_else(|| default_gamut(model));
    Some(GamutSetting {
        saved_gamut: mode,
        call: gamut_call(mode),
    })
}

fn gamut_call(mode: i32) -> SplendidCall {
    SplendidCall::new(GAMUT, Some(0), Some(mode), None)
}

pub fn init_gamut(
    mode: Option<i32>,
    skip_gamut: bool,
    model: &ModelIdentity,
) -> Option<GamutSetting> {
    let mode = mode.filter(|&mode| mode >= 0 && !matches!(mode, 0 | 50))?;
    set_gamut(Some(mode), skip_gamut, model)
}

/// A reset only proposes the configuration change. The source suppresses
/// reentrant SetGamut while refreshing its UI.
pub fn reset_gamut(saved: Option<i32>, model: &ModelIdentity) -> Option<i32> {
    let mode = default_gamut(model);
    (saved != Some(mode)).then_some(mode)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VisualOptions {
    pub mode: i32,
    pub white_balance: i32,
    pub init: bool,
    pub amd: bool,
}

impl Default for VisualOptions {
    fn default() -> Self {
        Self {
            mode: DEFAULT,
            white_balance: DEFAULT_COLOR_TEMP,
            init: false,
            amd: false,
        }
    }
}

/// Configuration is saved before the async phase of upstream SetVisual.
pub fn visual_config(options: VisualOptions) -> Option<[(&'static str, i32); 2]> {
    if options.mode == NONE
        || (options.init
            && ((matches!(options.mode, DEFAULT | VIVO_NORMAL)
                && options.white_balance == DEFAULT_COLOR_TEMP)
                || (options.mode == DISABLED && !options.amd)))
    {
        return None;
    }
    Some([
        ("visual", options.mode),
        ("color_temp", options.white_balance),
    ])
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VisualObservation {
    pub force_visual: bool,
    pub color: Result<ColorStatus, ColorLookupError>,
    pub refresh_rate: Option<i32>,
    pub administrator: bool,
    pub ereading_profile_exists: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VisualSetting {
    Skipped,
    ColorLookupFailed(ColorLookupError),
    EyeCareOverflow,
    Apply {
        call: SplendidCall,
        ereading_needs_admin: bool,
    },
}

pub fn set_visual(
    options: VisualOptions,
    observed: VisualObservation,
    model: &ModelIdentity,
) -> VisualSetting {
    if visual_config(options).is_none() {
        return VisualSetting::Skipped;
    }
    if !observed.force_visual {
        let color = match observed.color {
            Ok(color) => color,
            Err(error) => return VisualSetting::ColorLookupFailed(error),
        };
        if color.hdr || color.acm || observed.refresh_rate.is_none_or(|rate| rate < 0) {
            return VisualSetting::Skipped;
        }
    }
    let ereading_needs_admin = !options.init
        && options.mode == E_READING
        && !observed.administrator
        && !observed.ereading_profile_exists;
    let mut mode = options.mode;
    let temp = options.white_balance;
    let call = match mode {
        DISABLED => SplendidCall::new(mode, Some(2), None, None),
        EYECARE => SplendidCall::new(mode, Some(0), Some(4), None),
        VIVO_NORMAL | VIVO_VIVID => SplendidCall::new(mode, Some(0), None, None),
        VIVO_EYECARE => {
            let Some(offset) = temp.wrapping_sub(50).checked_abs() else {
                return VisualSetting::EyeCareOverflow;
            };
            let value = offset.wrapping_mul(3) / 50 + i32::from(temp < 50);
            SplendidCall::new(mode, Some(0), Some(value), None)
        }
        E_READING => {
            if model.is_duo() && model.is_vivo_zen_pro() {
                mode = E_READING_VIVO;
            }
            SplendidCall::new(mode, Some(0), Some(2), Some(temp))
        }
        _ => SplendidCall::new(mode, Some(0), Some(temp), None),
    };
    VisualSetting::Apply {
        call,
        ereading_needs_admin,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RetryState {
    pub init_available: bool,
    pub download_available: bool,
}

impl Default for RetryState {
    fn default() -> Self {
        Self {
            init_available: true,
            download_available: true,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SplendidFollowup {
    pub state: RetryState,
    pub calls: Vec<SplendidCall>,
    pub request_profile_install: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SettingKind {
    Visual,
    Gamut,
}

pub fn setting_followup(
    kind: SettingKind,
    call: SplendidCall,
    result: SplendidResult,
    state: RetryState,
    administrator: bool,
    model: &ModelIdentity,
) -> SplendidFollowup {
    let mut outcome = SplendidFollowup {
        state,
        calls: Vec::new(),
        request_profile_install: false,
    };
    match result {
        SplendidResult::Refused => {
            let fallback = match kind {
                SettingKind::Visual => {
                    SplendidCall::new(DEFAULT, Some(0), Some(DEFAULT_COLOR_TEMP), None)
                }
                SettingKind::Gamut => gamut_call(default_gamut(model)),
            };
            outcome.calls.push(fallback);
            if administrator && state.download_available {
                outcome.state.download_available = false;
                outcome.request_profile_install = true;
            }
        }
        SplendidResult::NeedsInit | SplendidResult::VisualDisabled if state.init_available => {
            outcome.state.init_available = false;
            outcome.calls.extend([
                SplendidCall::new(INIT, None, None, None),
                SplendidCall {
                    params: [Some(0), call.params[1], call.params[2]],
                    ..call
                },
            ]);
        }
        _ => {}
    }
    outcome
}

pub fn dimming_call(brightness: i32, model: &ModelIdentity) -> SplendidCall {
    let mode = if model.is_vivo_zen_pro() {
        DIMMING_VIVO
    } else {
        DIMMING_VISUAL
    };
    SplendidCall::new(mode, Some(0), Some(dimming_level(brightness)), None)
}

pub fn dimming_followup(
    call: SplendidCall,
    result: SplendidResult,
    state: RetryState,
) -> SplendidFollowup {
    if result == SplendidResult::Done || !state.init_available {
        return SplendidFollowup {
            state,
            calls: Vec::new(),
            request_profile_install: false,
        };
    }
    SplendidFollowup {
        state: RetryState {
            init_available: false,
            ..state
        },
        calls: vec![
            SplendidCall::new(INIT, None, None, None),
            SplendidCall::new(INIT, Some(4), None, None),
            call,
        ],
        request_profile_install: false,
    }
}
