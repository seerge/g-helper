//! G-Helper `app/Ally/AllyControl.cs` (ddece35f5cb3): `Init`, `SetMode`,
//! `ApplyMode`, `WakeUp`, `SetDeadzones`, `DisableXBoxController`,
//! `SetVibrationMode`, `EmitStick`, bindings, FPS and AutoTDP decisions.
//! Reports are the exact payloads passed to `AsusHid.WriteInput`. Device
//! discovery, generic HID initialization/padding, backlight dispatch, ADL,
//! ACPI, configuration persistence, timers and UI belong to the caller.

mod binding;
mod policy;

pub use binding::*;
pub use policy::*;

use asus_model::ModelIdentity;
use std::collections::BTreeMap;

const INPUT_ID: u8 = 0x5a;
const ALLY_COMMAND: u8 = 0xd1;
pub const COMMAND_READY: [u8; 4] = [INPUT_ID, ALLY_COMMAND, 0x0a, 0x01];
pub const TIMER_INTERVAL_MS: u16 = 300;
pub const HID_RETRY_DELAY_MS: u16 = 500;
pub const HID_MAX_RETRIES: usize = 10;

/// The C# enum also accepts unrecognized integers from configuration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ControllerMode(i32);

impl ControllerMode {
    pub const AUTO: Self = Self(0);
    pub const GAMEPAD: Self = Self(1);
    pub const WASD: Self = Self(2);
    pub const MOUSE: Self = Self(3);
    pub const SKIP: Self = Self(-1);

    pub const fn from_raw(value: i32) -> Self {
        Self(value)
    }

    pub const fn raw(self) -> i32 {
        self.0
    }
}

/// Values after the caller has applied AppConfig's integer/string conversion.
/// An absent binding uses its default. A present null value suppresses it.
#[derive(Clone, Debug, Default)]
pub struct ControllerConfig<'a> {
    pub bindings: BTreeMap<&'a str, Option<&'a str>>,
    pub integers: BTreeMap<&'a str, i32>,
}

impl ControllerConfig<'_> {
    fn integer(&self, key: &str, default: i32) -> i32 {
        self.integers.get(key).copied().unwrap_or(default)
    }

    fn enabled(&self, key: &str) -> bool {
        self.integer(key, -1) == 1
    }
}

pub fn is_xbox_ally(model: &ModelIdentity) -> bool {
    model.contains_model("RC73")
}

/// Init's initial selection. The caller supplies the ADL FPS limit separately.
pub fn initial_mode(
    model: &ModelIdentity,
    config: &ControllerConfig<'_>,
) -> Option<ControllerMode> {
    model
        .is_ally()
        .then(|| ControllerMode(config.integer("controller_mode", 0)))
}

pub const fn controller_disabled_report(disabled: bool) -> [u8; 5] {
    [
        INPUT_ID,
        ALLY_COMMAND,
        0x0b,
        1,
        if disabled { 2 } else { 1 },
    ]
}

pub const fn vibration_mode_report(enhanced: bool) -> [u8; 5] {
    [INPUT_ID, ALLY_COMMAND, 0x1f, 1, enhanced as u8]
}

pub fn deadzone_reports(config: &ControllerConfig<'_>, xbox_ally: bool) -> Vec<Vec<u8>> {
    let values = |keys: [&str; 4]| {
        let [l_min, l_max, r_min, r_max] = keys;
        [
            config.integer(l_min, 0) as u8,
            config.integer(l_max, 100) as u8,
            config.integer(r_min, 0) as u8,
            config.integer(r_max, 100) as u8,
        ]
    };
    let vibra = config.integer("vibra", 100) as u8;
    let mut reports = vec![
        [INPUT_ID, ALLY_COMMAND, 4, 4]
            .into_iter()
            .chain(values(["ls_min", "ls_max", "rs_min", "rs_max"]))
            .collect(),
        [INPUT_ID, ALLY_COMMAND, 5, 4]
            .into_iter()
            .chain(values(["lt_min", "lt_max", "rt_min", "rt_max"]))
            .collect(),
        vec![INPUT_ID, ALLY_COMMAND, 6, 2, vibra, vibra],
    ];
    if xbox_ally {
        reports.push(vec![INPUT_ID, ALLY_COMMAND, 0x1c, 2, vibra, vibra]);
    }
    reports
}

pub fn stick_report(stick: i32, x: f32, y: f32) -> [u8; 64] {
    let mut report = [0; 64];
    report[..6].copy_from_slice(&[INPUT_ID, ALLY_COMMAND, 0x15, stick as u8, 4, 0]);
    report[6..8].copy_from_slice(&stick_axis(x).to_be_bytes());
    report[8..10].copy_from_slice(&stick_axis(y).to_be_bytes());
    report
}

fn stick_axis(value: f32) -> i16 {
    let value = value.clamp(-1.0, 1.0);
    if value == -1.0 {
        i16::MIN
    } else {
        (value * 32767.0) as i16
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HidDiscovery {
    Skipped,
    Pending { next_attempt: usize },
    Missing,
    Found { attempt: usize },
}

impl HidDiscovery {
    /// One sleep follows every retry, even the successful one. The first
    /// attempt (number 1) is immediate.
    pub const fn retry_delays(self) -> usize {
        match self {
            Self::Skipped => 0,
            Self::Pending { next_attempt } => next_attempt.saturating_sub(2),
            Self::Missing => HID_MAX_RETRIES,
            Self::Found { attempt } => attempt.saturating_sub(1),
        }
    }
}

pub fn discover_controller(requested: ControllerMode, stream_found: &[bool]) -> HidDiscovery {
    if requested == ControllerMode::SKIP {
        return HidDiscovery::Skipped;
    }
    let max_attempts = HID_MAX_RETRIES + 1;
    match stream_found
        .iter()
        .take(max_attempts)
        .position(|found| *found)
    {
        Some(index) => HidDiscovery::Found { attempt: index + 1 },
        None if stream_found.len() < max_attempts => HidDiscovery::Pending {
            next_attempt: stream_found.len() + 1,
        },
        None => HidDiscovery::Missing,
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ApplyStep {
    /// Delegates to AsusHid.InitInput.
    InitializeInput,
    Report(Vec<u8>),
    /// Delegates to InputDispatcher.SetBacklightAuto.
    ApplyAutomaticBacklight,
    DelayMs(u16),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ControllerApplication {
    /// Upstream updates its applied mode before the first operation.
    pub applied_mode: ControllerMode,
    pub steps: Vec<ApplyStep>,
    /// A structural decode failure stops the sequence after this prefix.
    pub binding_error: Option<ZoneBindingError>,
}

/// Call after successful discovery and disposal of the observed stream.
pub fn plan_apply_mode(
    previous: ControllerMode,
    requested: ControllerMode,
    init: bool,
    discovery: HidDiscovery,
    model: &ModelIdentity,
    config: &ControllerConfig<'_>,
) -> Option<ControllerApplication> {
    if requested == ControllerMode::SKIP || !matches!(discovery, HidDiscovery::Found { .. }) {
        return None;
    }

    let applied_mode = if requested == ControllerMode::AUTO {
        previous
    } else {
        requested
    };
    let mut plan = ControllerApplication {
        applied_mode,
        steps: Vec::new(),
        binding_error: None,
    };
    let steps = &mut plan.steps;
    if init {
        steps.extend([
            ApplyStep::InitializeInput,
            ApplyStep::Report(controller_disabled_report(false).to_vec()),
            ApplyStep::ApplyAutomaticBacklight,
        ]);
    }
    steps.push(ApplyStep::Report(vec![
        INPUT_ID,
        ALLY_COMMAND,
        1,
        1,
        applied_mode.raw() as u8,
    ]));

    for zone in BindingZone::APPLY_ORDER {
        match binding_report(zone, applied_mode, config) {
            Ok(Some(report)) => steps.push(ApplyStep::Report(report.to_vec())),
            Ok(None) => (),
            Err(error) => {
                plan.binding_error = Some(error);
                return Some(plan);
            }
        }
    }
    steps.push(ApplyStep::Report(turbo_report(config).to_vec()));
    let xbox_ally = is_xbox_ally(model);
    steps.extend(
        deadzone_reports(config, xbox_ally)
            .into_iter()
            .map(ApplyStep::Report),
    );
    if xbox_ally {
        steps.push(ApplyStep::Report(
            vibration_mode_report(config.enabled("vibra_enhanced")).to_vec(),
        ));
    }
    if init && config.enabled("controller_disabled") {
        steps.extend([
            ApplyStep::DelayMs(HID_RETRY_DELAY_MS),
            ApplyStep::Report(controller_disabled_report(true).to_vec()),
        ]);
    }
    Some(plan)
}

#[cfg(test)]
mod tests;
