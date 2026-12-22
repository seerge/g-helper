//! app/Gpu/GPUModeControl.cs, HardwareControl.cs and AppConfig.cs.
//! Decisions are based on caller-supplied observations. A missing confirmation
//! or readback never implies that a mode change succeeded.

use crate::mode::Source;
use asus_acpi::{AcpiWriteRequest, DeviceId, devs_scalar_request, gpu_eco_device, gpu_eco_request};
use asus_model::ModelIdentity;

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
#[repr(i32)]
pub enum Mode {
    Eco = 0,
    Standard = 1,
    Ultimate = 2,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct Flags {
    pub eco: i32,
    pub mux: i32,
}

impl Flags {
    pub fn mode(self) -> Mode {
        if self.mux == 0 {
            Mode::Ultimate
        } else if self.eco == 1 {
            Mode::Eco
        } else {
            Mode::Standard
        }
    }
}

fn matches_model(model: &ModelIdentity, options: &[&str]) -> bool {
    options.iter().any(|name| model.contains_model(name))
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Initial {
    pub mode: Mode,
    pub eco_supported: bool,
    pub mux_supported: bool,
    /// Only relevant when both ACPI endpoints are unsupported.
    pub gpu_exists: Option<bool>,
    /// Dispose the live controller before this forced same-state request.
    pub eco_boot_fix: Option<AcpiWriteRequest>,
}

/// `AppConfig.NoGpu`: the setting, or a model without a usable discrete GPU.
pub fn no_gpu(model: &ModelIdentity, setting: bool) -> bool {
    setting || model.is_only_ai_max() || matches_model(model, &["UX540", "UX5606", "M560", "GZ302"])
}

pub fn init(
    model: &ModelIdentity,
    setting: bool,
    flags: Flags,
    valid_controller: bool,
    cached_gpu: Option<bool>,
    fan: i32,
) -> Option<Initial> {
    if no_gpu(model, setting) {
        return None;
    }
    let force = flags.eco == 1
        && valid_controller
        && matches_model(
            model,
            &["G635L", "G615L", "G835L", "G815L", "FA506", "FX608"],
        );
    Some(Initial {
        mode: flags.mode(),
        eco_supported: flags.eco >= 0,
        mux_supported: flags.mux >= 0,
        gpu_exists: (flags.eco < 0 && flags.mux < 0).then(|| cached_gpu.unwrap_or(fan >= 0)),
        eco_boot_fix: force
            .then(|| devs_scalar_request(gpu_eco_device(model.is_vivo_zen_pro()), 1)),
    })
}

pub fn plugged(source: Source, optimized_usbc: bool) -> bool {
    source == Source::Barrel || (source == Source::UsbC && !optimized_usbc)
}

/// HardwareControl.IsUsedGPU samples again after one second only above threshold.
pub fn used(first: i32, second: Option<i32>, threshold: i32) -> Option<bool> {
    if first <= threshold {
        Some(false)
    } else {
        second.map(|v| v > threshold)
    }
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum Warning {
    ActiveGpu,
    ExternalDisplay,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum Auto {
    NoChange,
    /// SetGPUMode(Standard, 1) can prompt for a restart, but AutoGPUMode
    /// itself still returns false in the optimized Ultimate branch.
    LeaveUltimate,
    Confirm(Warning),
    EcoFlag {
        value: i32,
        delay_ms: u32,
    },
}

impl Auto {
    pub fn switched(self) -> bool {
        matches!(self, Self::EcoFlag { .. })
    }
}

#[derive(Debug, Clone, Copy, Default, Eq, PartialEq)]
pub struct AutoOptions {
    pub automatic: bool,
    pub force_setting: Option<i32>,
    pub configured_mode: Option<Mode>,
    pub optimized: bool,
    pub optimized_usbc: bool,
    pub suspended: bool,
    pub xg_connected: bool,
    pub gpu_in_use: bool,
    pub external_display: bool,
    pub confirmed: Option<bool>,
    pub delay_ms: i32,
}

pub fn auto(model: &ModelIdentity, flags: Flags, source: Source, opts: AutoOptions) -> Auto {
    let force = !opts.automatic
        && (opts.force_setting == Some(1)
            || (model.contains_model("503") && opts.force_setting != Some(0)));
    if (!opts.automatic && !force) || opts.suspended {
        return Auto::NoChange;
    }
    if flags.mux == 0 {
        return if opts.optimized {
            Auto::LeaveUltimate
        } else {
            Auto::NoChange
        };
    }
    let plugged = plugged(source, opts.optimized_usbc);
    let delay_ms = opts.delay_ms.max(0) as u32;
    if flags.eco == 1
        && ((opts.automatic && plugged) || (force && opts.configured_mode == Some(Mode::Standard)))
    {
        return Auto::EcoFlag { value: 0, delay_ms };
    }
    let want_eco =
        (opts.automatic && !plugged) || (force && opts.configured_mode == Some(Mode::Eco));
    if flags.eco != 0 || !want_eco || opts.xg_connected {
        return Auto::NoChange;
    }
    let warning = if opts.gpu_in_use {
        Some(Warning::ActiveGpu)
    } else if opts.automatic && opts.external_display {
        Some(Warning::ExternalDisplay)
    } else {
        None
    };
    match (warning, opts.confirmed) {
        (Some(reason), None) => Auto::Confirm(reason),
        (Some(_), Some(false)) => Auto::NoChange,
        _ => Auto::EcoFlag { value: 1, delay_ms },
    }
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct Change {
    pub current: Option<Mode>,
    pub target: Mode,
    pub auto: i32,
    pub confirmed: Option<bool>,
    /// New observation after the 500 ms wait, including negative device statuses.
    pub eco_after_standard: Option<i32>,
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub enum ChangeStep {
    RememberAuto(i32),
    ConfirmUltimate(bool),
    Request(AcpiWriteRequest),
    StartEco(i32),
    WaitMs(u32),
    ReadEco(DeviceId),
    RememberMode(Mode),
    RestartRequired,
}

/// Preserve the already-planned Eco attempt when a later read blocks the MUX.
pub fn change(vivo: bool, flags: Flags, selection: Change) -> Vec<ChangeStep> {
    use ChangeStep::*;
    let mut steps = vec![RememberAuto(selection.auto)];
    if selection.current == Some(selection.target) {
        return steps;
    }
    let entering = selection.target == Mode::Ultimate;
    let leaving = selection.current == Some(Mode::Ultimate);
    if entering || leaving {
        if entering && flags.mux < 0 {
            return steps;
        }
        match selection.confirmed {
            None => {
                steps.push(ConfirmUltimate(entering));
                return steps;
            }
            Some(false) => return steps,
            Some(true) => {}
        }
        if entering {
            steps.extend(gpu_eco_request(vivo, flags.eco, 0).map(Request));
            steps.extend([WaitMs(500), ReadEco(gpu_eco_device(vivo))]);
            if matches!(selection.eco_after_standard, None | Some(1)) {
                return steps;
            }
        }
        let mux = if vivo {
            DeviceId::GPU_MUX_VIVO
        } else {
            DeviceId::GPU_MUX_ROG
        };
        steps.push(Request(devs_scalar_request(mux, i32::from(leaving))));
    } else {
        steps.push(StartEco(i32::from(selection.target == Mode::Eco)));
    }
    steps.push(RememberMode(selection.target));
    if entering || leaving {
        steps.push(RestartRequired);
    }
    steps
}

pub fn capture_nv_boot(is_nvidia: bool, eco: i32) -> bool {
    is_nvidia && eco == 1
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum GpuControllerKind {
    Nvidia,
    Amd,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum GpuControllerStep {
    DisposeCurrent,
    Probe(GpuControllerKind),
    Activate(GpuControllerKind),
    DisposeCandidate(GpuControllerKind),
    SetXgmSpecial,
    ClearController,
}

/// Preserve `RecreateGpuControl`'s probe order and disposal boundaries. The
/// caller supplies probe results, so this function never loads a GPU library
/// or touches a process.
pub fn recreate_gpu_controller_plan(
    no_gpu: bool,
    nvidia_valid: bool,
    amd_valid: bool,
    amd_full_name: Option<&str>,
) -> Vec<GpuControllerStep> {
    if no_gpu {
        return Vec::new();
    }
    let mut steps = vec![
        GpuControllerStep::DisposeCurrent,
        GpuControllerStep::Probe(GpuControllerKind::Nvidia),
    ];
    if nvidia_valid {
        steps.push(GpuControllerStep::Activate(GpuControllerKind::Nvidia));
        return steps;
    }
    steps.extend([
        GpuControllerStep::DisposeCandidate(GpuControllerKind::Nvidia),
        GpuControllerStep::Probe(GpuControllerKind::Amd),
    ]);
    if amd_valid {
        steps.push(GpuControllerStep::Activate(GpuControllerKind::Amd));
        if amd_full_name.is_some_and(|name| name.contains("6850M")) {
            steps.push(GpuControllerStep::SetXgmSpecial);
        }
    } else {
        steps.extend([
            GpuControllerStep::DisposeCandidate(GpuControllerKind::Amd),
            GpuControllerStep::ClearController,
        ]);
    }
    steps
}

#[derive(Debug, Clone, Copy, Default, Eq, PartialEq)]
pub struct EcoOptions {
    pub vivo: bool,
    pub nv_platform: bool,
    pub nv_restart_pending: bool,
    pub administrator: bool,
    pub refresh_delay_ms: Option<i32>,
    pub nv_delay_ms: Option<i32>,
    pub mode_reapply: Option<i32>,
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub enum EcoStep {
    WaitForMode(u32),
    StopGpuApps,
    DisposeGpu,
    StopNvService,
    Request(AcpiWriteRequest),
    WaitMs(i32),
    RefreshMode,
    AutoScreen,
    RestartNvService,
    RestartNvContainer,
    ClearNvRestartPending,
    Recreate {
        attempts: u8,
        delay_seconds: u8,
        only_if_missing: bool,
    },
    CheckError,
    CheckStandardHalfState,
    AutoPerformance,
    SetGpuClocksWithoutElevation,
}

/// A second retry group is conditional. Each group stops at the first usable
/// controller, or waits even after its final failed attempt (HardwareControl).
pub fn eco(enable: bool, current: i32, options: EcoOptions) -> Vec<EcoStep> {
    use EcoStep::*;
    let mut steps = vec![WaitForMode(5000)];
    if enable {
        steps.extend([StopGpuApps, DisposeGpu]);
        if options.nv_platform {
            steps.push(StopNvService);
        }
    }
    steps.extend(gpu_eco_request(options.vivo, current, enable.into()).map(Request));
    steps.extend([
        WaitMs(options.refresh_delay_ms.unwrap_or(500)),
        RefreshMode,
        AutoScreen,
    ]);
    if !enable {
        if (options.nv_platform || options.nv_restart_pending) && options.administrator {
            steps.extend([
                WaitMs(options.nv_delay_ms.unwrap_or(5000)),
                if options.nv_platform {
                    RestartNvService
                } else {
                    RestartNvContainer
                },
                ClearNvRestartPending,
                RefreshMode,
                WaitMs(1000),
            ]);
        }
        steps.extend([
            Recreate {
                attempts: 3,
                delay_seconds: 2,
                only_if_missing: false,
            },
            Recreate {
                attempts: 3,
                delay_seconds: 5,
                only_if_missing: true,
            },
            CheckError,
            CheckStandardHalfState,
        ]);
    }
    if options.mode_reapply != Some(0) {
        steps.extend([WaitMs(1000), AutoPerformance]);
    } else {
        steps.push(SetGpuClocksWithoutElevation);
    }
    steps
}

pub fn standard_half_state(
    model: &ModelIdentity,
    mode: Mode,
    has_controller: bool,
    enabled: Option<i32>,
    delay: Option<i32>,
) -> Option<(AcpiWriteRequest, i32)> {
    (mode == Mode::Standard
        && !has_controller
        && matches_model(model, &["GU605", "H7606"])
        && enabled != Some(0))
    .then(|| {
        (
            devs_scalar_request(gpu_eco_device(model.is_vivo_zen_pro()), 0),
            delay.unwrap_or(5000),
        )
    })
}

pub fn shutdown_standard(
    model: &ModelIdentity,
    setting: Option<i32>,
    flags: Flags,
) -> Option<AcpiWriteRequest> {
    let enabled =
        setting == Some(1) || (matches_model(model, &["FX506HC", "FA808U"]) && setting != Some(0));
    if !enabled || flags.mux == 0 {
        return None;
    }
    gpu_eco_request(model.is_vivo_zen_pro(), flags.eco, 0)
}

#[cfg(test)]
mod tests;
