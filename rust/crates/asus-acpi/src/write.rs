//! Gated hardware-write execution.
//!
//! Coordinators for GPU Eco, the boot sound, the charge limit, the performance
//! mode, the fan curves, the CPU power limit, and reapplying saved values, all
//! used by the Windows application. A caller must provide explicit operator consent. Every write is
//! serialized, checked for a successful response, confirmed by readback or, where
//! the firmware has none, by a measured effect, and rolled back when that fails.
//! Reapplying saved values checks only the firmware's response.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use thiserror::Error;

use crate::{
    AcpiError, AcpiWriteRequest, DEVS_METHOD_ID, DeviceId, boot_sound_request, devs_scalar_request,
    dsts_device_value, gpu_eco_request,
};

/// The first endpoint allowed by the write gate.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WriteEndpoint {
    GpuEcoRog,
    GpuEcoVivo,
    GpuMuxRog,
    GpuMuxVivo,
    PerformanceMode,
    BatteryChargeLimit,
    FanCurves,
    PowerLimits,
    BootSound,
    SavedSettings,
}

impl WriteEndpoint {
    pub const fn device_id(self) -> DeviceId {
        match self {
            Self::GpuEcoRog => DeviceId::GPU_ECO_ROG,
            Self::GpuEcoVivo => DeviceId::GPU_ECO_VIVO,
            Self::GpuMuxRog => DeviceId::GPU_MUX_ROG,
            Self::GpuMuxVivo => DeviceId::GPU_MUX_VIVO,
            Self::PerformanceMode => DeviceId::PERFORMANCE_MODE,
            Self::BatteryChargeLimit => DeviceId::BATTERY_LIMIT,
            Self::FanCurves => DeviceId::CPU_FAN_CURVE,
            Self::PowerLimits => DeviceId::PPT_APU_SUSTAINED,
            Self::BootSound => DeviceId::BOOT_SOUND,
            Self::SavedSettings => DeviceId::PERFORMANCE_MODE,
        }
    }
}

/// A value observed through the read-only path before requesting write access.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReadEvidence {
    pub endpoint: WriteEndpoint,
    pub observed_value: i32,
}

impl ReadEvidence {
    pub const fn gpu_eco_rog(observed_value: i32) -> Self {
        Self {
            endpoint: WriteEndpoint::GpuEcoRog,
            observed_value,
        }
    }

    /// `SetGPUEco`：Vivobook、Zenbook 和 ProArt 用另一个端点。
    pub const fn gpu_eco(vivo_zen_pro: bool, observed_value: i32) -> Self {
        Self {
            endpoint: if vivo_zen_pro {
                WriteEndpoint::GpuEcoVivo
            } else {
                WriteEndpoint::GpuEcoRog
            },
            observed_value,
        }
    }

    /// `GPUMux`：0 为独显直连，1 为混合输出。
    pub const fn gpu_mux(vivo_zen_pro: bool, observed_value: i32) -> Self {
        Self {
            endpoint: if vivo_zen_pro {
                WriteEndpoint::GpuMuxVivo
            } else {
                WriteEndpoint::GpuMuxRog
            },
            observed_value,
        }
    }

    pub const fn boot_sound(observed_value: i32) -> Self {
        Self {
            endpoint: WriteEndpoint::BootSound,
            observed_value,
        }
    }

    pub const fn performance_mode(observed_value: i32) -> Self {
        Self {
            endpoint: WriteEndpoint::PerformanceMode,
            observed_value,
        }
    }
}

/// 只有部分机型才有的功耗和风扇数值，每一项由固件探测和机型范围决定有没有。
/// 序号也用于保存和界面，不能改。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Extra {
    /// 98：在基础功耗之上再加多少瓦。
    GpuPower,
    /// C0：Dynamic Boost。
    GpuBoost,
    /// C2：独显温度目标。
    GpuTemperature,
    /// 9F 和 9A：Cross Loading。
    CrossLoad,
    /// 9C：GPU to CPU。
    GpuToCpu,
    /// 9E：CPU 温度。
    CpuTemperature,
    /// C1：fPPT，随功耗上限一起写。
    FastPower,
    /// 风扇升速和降速的迟滞，1 至 5，两个一起写。
    HysteresisUp,
    HysteresisDown,
}

impl Extra {
    pub const COUNT: usize = 9;
    pub const ALL: [Self; Self::COUNT] = [
        Self::GpuPower,
        Self::GpuBoost,
        Self::GpuTemperature,
        Self::CrossLoad,
        Self::GpuToCpu,
        Self::CpuTemperature,
        Self::FastPower,
        Self::HysteresisUp,
        Self::HysteresisDown,
    ];
    /// `SetGPUPower`：与“套用功耗上限”无关，每次换模式都写。
    pub const GPU: [Self; 3] = [Self::GpuPower, Self::GpuBoost, Self::GpuTemperature];
    /// `SetCrossPower`：打开了“套用功耗上限”才写。
    pub const CROSS: [Self; 3] = [Self::GpuToCpu, Self::CrossLoad, Self::CpuTemperature];

    pub const fn is_hysteresis(self) -> bool {
        matches!(self, Self::HysteresisUp | Self::HysteresisDown)
    }

    /// 单独写的端点；fPPT 和迟滞另有写法。
    const fn devices(self) -> &'static [DeviceId] {
        match self {
            Self::GpuPower => &[DeviceId::GPU_POWER],
            Self::GpuBoost => &[DeviceId::PPT_GPU_BOOST],
            Self::GpuTemperature => &[DeviceId::PPT_GPU_TEMP],
            Self::CrossLoad => &[DeviceId::PPT_CROSS, DeviceId::PPT_TOTAL],
            Self::GpuToCpu => &[DeviceId::PPT_GPU_CPU],
            Self::CpuTemperature => &[DeviceId::PPT_TEMP],
            Self::FastPower | Self::HysteresisUp | Self::HysteresisDown => &[],
        }
    }
}

/// Write authority is intentionally difficult to create accidentally. The
/// caller must supply a real model/BIOS identity, supported read evidence and a
/// separate explicit consent flag.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WriteAuthority {
    model: String,
    bios: String,
    endpoint: WriteEndpoint,
    observed_value: i32,
    firmware: Firmware,
}

/// 这台电脑的固件支持什么（`IsSupported`），以及机型决定的写法和范围。
/// 由只读探测和机型表得出，与源码一样不看型号白名单。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Firmware {
    /// `PerformanceMode` 和 `VivoBookMode`；两个都没有时依次尝试。
    pub performance: bool,
    pub vivo: bool,
    /// 充电上限只有 60、80 和 100 三档。
    pub charge_6080: bool,
    /// A3 和 A0：SPL 和 sPPT。
    pub apu_power: bool,
    /// B0：全 AMD 机型的 CPU 上限；这时第二个值是它，不是 sPPT。
    pub cpu_power: bool,
    /// C1：AMD 的 fPPT。
    pub fast_power: bool,
    /// 平台功耗和 CPU 功耗的范围（瓦，含两端）。
    pub total_range: (i32, i32),
    pub cpu_range: (i32, i32),
    /// `DevsCPUFanCurve`：可以写风扇曲线。
    pub fan_curve: bool,
    /// 有第三个（中间）风扇。
    pub mid_fan: bool,
    /// 按 `Extra` 的次序；None 表示固件没有这一项。
    pub extras: [Option<(i32, i32)>; Extra::COUNT],
    /// Cross Loading 的两个端点（9F、9A）各自有没有。
    pub cross_load: (bool, bool),
}

impl Firmware {
    pub const fn has_power(&self) -> bool {
        self.apu_power || self.cpu_power
    }

    /// 第二个功耗值的范围。
    pub const fn second_range(&self) -> (i32, i32) {
        if self.cpu_power {
            self.cpu_range
        } else {
            self.total_range
        }
    }

    pub const fn extra(&self, extra: Extra) -> Option<(i32, i32)> {
        self.extras[extra as usize]
    }

    /// 单独写的附加数值：范围不符或没有端点的跳过，与源码相同。
    fn extra_requests(&self, extras: &Extras, group: &[Extra]) -> Vec<AcpiWriteRequest> {
        let mut requests = Vec::new();
        for extra in group {
            let Some(value) = extras.within(self, *extra) else {
                continue;
            };
            for device in extra.devices() {
                let present = match *device {
                    DeviceId::PPT_CROSS => self.cross_load.0,
                    DeviceId::PPT_TOTAL => self.cross_load.1,
                    _ => true,
                };
                if present {
                    requests.push(devs_scalar_request(*device, value));
                }
            }
        }
        requests
    }

    /// `SetPower`：A3、A0，再 B0 或 C1。fPPT 不低于另外两个值，
    /// 与源码的滑杆互相推动后的结果相同。
    fn power_requests(
        &self,
        (total, second): (i32, i32),
        fast: Option<i32>,
    ) -> Result<Vec<AcpiWriteRequest>, WriteError> {
        for (watts, (low, high)) in [(total, self.total_range), (second, self.second_range())] {
            if !(low..=high).contains(&watts) {
                return Err(WriteError::UnsupportedRequestedValue(watts));
            }
        }
        let slow = if self.cpu_power { total } else { second };
        let mut requests = Vec::new();
        if self.apu_power {
            requests.push(devs_scalar_request(DeviceId::PPT_APU_SUSTAINED, total));
            requests.push(devs_scalar_request(DeviceId::PPT_APU_SLOW, slow));
        }
        if self.cpu_power {
            requests.push(devs_scalar_request(DeviceId::PPT_CPU, second));
        } else if self.fast_power {
            requests.push(devs_scalar_request(
                DeviceId::PPT_APU_FAST,
                slow.max(total).max(fast.unwrap_or(0)),
            ));
        }
        Ok(requests)
    }
}

impl WriteAuthority {
    pub fn authorize_gpu_eco(
        model: &str,
        bios: &str,
        evidence: ReadEvidence,
        operator_consent: bool,
    ) -> Result<Self, WriteError> {
        if !operator_consent {
            return Err(WriteError::ExplicitConsentRequired);
        }
        if is_unknown_identity(model) || is_unknown_identity(bios) {
            return Err(WriteError::UnknownIdentity);
        }
        if !matches!(
            evidence.endpoint,
            WriteEndpoint::GpuEcoRog | WriteEndpoint::GpuEcoVivo
        ) {
            return Err(WriteError::EndpointNotAllowed);
        }
        if !matches!(evidence.observed_value, 0 | 1) {
            return Err(WriteError::UnsupportedObservedValue(
                evidence.observed_value,
            ));
        }
        Ok(Self {
            model: model.to_owned(),
            bios: bios.to_owned(),
            endpoint: evidence.endpoint,
            observed_value: evidence.observed_value,
            firmware: Firmware::default(),
        })
    }

    /// 开机音效：与 GPU Eco 相同的证据和型号条件，DSTS 可以读回。
    pub fn authorize_boot_sound(
        model: &str,
        bios: &str,
        evidence: ReadEvidence,
        operator_consent: bool,
    ) -> Result<Self, WriteError> {
        if evidence.endpoint != WriteEndpoint::BootSound {
            return Err(WriteError::EndpointNotAllowed);
        }
        let eco = ReadEvidence::gpu_eco_rog(evidence.observed_value);
        Ok(Self {
            endpoint: WriteEndpoint::BootSound,
            ..Self::authorize_gpu_eco(model, bios, eco, operator_consent)?
        })
    }

    /// 独显直连：与 GPU Eco 相同的条件。读到 0 或 1 才说明机型有 MUX。
    pub fn authorize_gpu_mux(
        model: &str,
        bios: &str,
        evidence: ReadEvidence,
        operator_consent: bool,
    ) -> Result<Self, WriteError> {
        if !matches!(
            evidence.endpoint,
            WriteEndpoint::GpuMuxRog | WriteEndpoint::GpuMuxVivo
        ) {
            return Err(WriteError::EndpointNotAllowed);
        }
        let eco = ReadEvidence::gpu_eco_rog(evidence.observed_value);
        Ok(Self {
            endpoint: evidence.endpoint,
            ..Self::authorize_gpu_eco(model, bios, eco, operator_consent)?
        })
    }

    pub fn authorize_performance_mode(
        model: &str,
        bios: &str,
        evidence: ReadEvidence,
        operator_consent: bool,
    ) -> Result<Self, WriteError> {
        if !operator_consent {
            return Err(WriteError::ExplicitConsentRequired);
        }
        if is_unknown_identity(model) || is_unknown_identity(bios) {
            return Err(WriteError::UnknownIdentity);
        }
        if evidence.endpoint != WriteEndpoint::PerformanceMode {
            return Err(WriteError::EndpointNotAllowed);
        }
        if !matches!(evidence.observed_value, 0..=4) {
            return Err(WriteError::UnsupportedObservedValue(
                evidence.observed_value,
            ));
        }
        Ok(Self {
            model: model.to_owned(),
            bios: bios.to_owned(),
            endpoint: evidence.endpoint,
            observed_value: evidence.observed_value,
            firmware: Firmware::default(),
        })
    }

    /// 充电上限没有 DSTS 读回，`rollback_limit` 是写入前已知的上限（例如调用方
    /// 持久化的值），只用作失败时的回滚目标，不能当作读回证据。
    pub fn authorize_battery_charge_limit(
        model: &str,
        bios: &str,
        rollback_limit: i32,
        operator_consent: bool,
    ) -> Result<Self, WriteError> {
        if !operator_consent {
            return Err(WriteError::ExplicitConsentRequired);
        }
        if is_unknown_identity(model) || is_unknown_identity(bios) {
            return Err(WriteError::UnknownIdentity);
        }
        if !(BATTERY_LIMIT_MIN..=BATTERY_LIMIT_MAX).contains(&rollback_limit) {
            return Err(WriteError::UnsupportedObservedValue(rollback_limit));
        }
        Ok(Self {
            model: model.to_owned(),
            bios: bios.to_owned(),
            endpoint: WriteEndpoint::BatteryChargeLimit,
            observed_value: rollback_limit,
            firmware: Firmware::default(),
        })
    }

    /// 风扇曲线没有 DSTS 读回（DSTS 返回模式的固件默认曲线），授权不带读证据；
    /// 已知曲线和回滚目标由调用方在写入时提供。
    pub fn authorize_fan_curves(
        model: &str,
        bios: &str,
        operator_consent: bool,
    ) -> Result<Self, WriteError> {
        if !operator_consent {
            return Err(WriteError::ExplicitConsentRequired);
        }
        if is_unknown_identity(model) || is_unknown_identity(bios) {
            return Err(WriteError::UnknownIdentity);
        }
        Ok(Self {
            model: model.to_owned(),
            bios: bios.to_owned(),
            endpoint: WriteEndpoint::FanCurves,
            observed_value: 0,
            firmware: Firmware::default(),
        })
    }

    /// CPU 功耗上限没有 DSTS 读回（只返回支持位），授权不带读证据。
    pub fn authorize_power_limits(
        model: &str,
        bios: &str,
        operator_consent: bool,
    ) -> Result<Self, WriteError> {
        Ok(Self {
            endpoint: WriteEndpoint::PowerLimits,
            ..Self::authorize_fan_curves(model, bios, operator_consent)?
        })
    }

    /// 重新写入用户先前确认过的设置。`operator_consent` 是用户打开自动套用时给的同意。
    pub fn authorize_saved_settings(
        model: &str,
        bios: &str,
        firmware: Firmware,
        operator_consent: bool,
    ) -> Result<Self, WriteError> {
        Ok(Self {
            endpoint: WriteEndpoint::SavedSettings,
            firmware,
            ..Self::authorize_fan_curves(model, bios, operator_consent)?
        })
    }

    pub fn model(&self) -> &str {
        &self.model
    }

    pub fn bios(&self) -> &str {
        &self.bios
    }

    pub const fn endpoint(&self) -> WriteEndpoint {
        self.endpoint
    }

    pub const fn observed_value(&self) -> i32 {
        self.observed_value
    }
}

pub const BATTERY_LIMIT_MIN: i32 = 40;
pub const BATTERY_LIMIT_MAX: i32 = 100;

/// 间接读回需要的电池观测：交流电是否接通、当前电量百分比和是否在充电。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChargeObservation {
    pub ac_online: bool,
    pub percent: i32,
    pub charging: bool,
}

/// 充电上限生效后，在当前电量下应看到的充电状态。电量离上限不足 2 个百分点时
/// 固件可能处于保持区间，结果不可判定，返回 None。
pub fn expected_charging(limit: i32, observation: ChargeObservation) -> Option<bool> {
    if !observation.ac_online {
        return None;
    }
    if observation.percent <= limit - 2 {
        Some(true)
    } else if observation.percent >= limit {
        Some(false)
    } else {
        None
    }
}

/// 写入前检查：目标上限必须让充电状态发生可观察的变化，否则无法确认写入生效。
pub fn charge_limit_observable(
    requested: i32,
    observation: ChargeObservation,
) -> Result<bool, WriteError> {
    match expected_charging(requested, observation) {
        Some(expected) if expected != observation.charging => Ok(expected),
        Some(_) => Err(WriteError::IndirectReadbackUnobservable(
            "the battery charging state would not change".to_owned(),
        )),
        None => Err(WriteError::IndirectReadbackUnobservable(format!(
            "AC online {} at {}% gives no decisive charging state for limit {requested}",
            observation.ac_online, observation.percent
        ))),
    }
}

/// 间接读回的观测来源；实现应在超时内反复采样，看到预期状态才返回 `Ok(true)`。
pub trait ChargeObserver {
    fn observe(&mut self) -> Result<ChargeObservation, String>;
    fn wait_for_charging(&mut self, expected: bool) -> Result<bool, String>;
}

/// 性能模式的档位顺序：Silent(2) < Balanced(0) < Turbo(1)。Full speed 和
/// Manual 不在间接读回支持的集合内。
pub const fn performance_tier(mode: i32) -> Option<i32> {
    match mode {
        2 => Some(0),
        0 => Some(1),
        1 => Some(2),
        _ => None,
    }
}

/// 性能模式间接读回的采样间隔和判据。调用方须在整个过程保持恒定的 CPU 负载。
pub const MODE_POLL_MS: u64 = 5000;
/// 写入前必须连续这么多次采样都稳定。
pub const MODE_STABLE_SAMPLES: usize = 6;
pub const MODE_STABLE_POLLS: u32 = 36;
pub const MODE_STABLE_FAN_SPAN: i32 = 2;
pub const MODE_STABLE_TEMP_SPAN: i32 = 3;
pub const MODE_CONFIRM_POLLS: u32 = 12;
/// 写入后温度偏离基线超过这个值的样本不算数，避免把温度效果当成模式效果。
pub const MODE_TEMP_DRIFT: i32 = 4;

/// 最近的（风扇, 温度）样本是否稳定；稳定时返回基线（风扇中位数, 温度中位数）。
pub fn stable_baseline(samples: &[(i32, i32)]) -> Option<(i32, i32)> {
    let window = samples.get(samples.len().checked_sub(MODE_STABLE_SAMPLES)?..)?;
    let sorted = |pick: fn(&(i32, i32)) -> i32| {
        let mut values: Vec<i32> = window.iter().map(pick).collect();
        values.sort_unstable();
        values
    };
    let fans = sorted(|sample| sample.0);
    let temps = sorted(|sample| sample.1);
    let last = MODE_STABLE_SAMPLES - 1;
    (fans[last] - fans[0] <= MODE_STABLE_FAN_SPAN
        && temps[last] - temps[0] <= MODE_STABLE_TEMP_SPAN)
        .then(|| (fans[last / 2], temps[last / 2]))
}

/// CPU、GPU 两条 16 字节曲线（8 个温度点 + 8 个百分比）。
pub type FanCurvePair = [[u8; 16]; 2];

/// 两条曲线在给定温度下的百分比差至少这么多点，写入才可被转速判定。
pub const FAN_CURVE_PERCENT_DELTA: i32 = 15;
/// 风扇读数单位为 100 RPM；确认要求较快风扇至少变化 5 个单位。
pub const FAN_CONFIRM_DELTA: i32 = 5;
pub const FAN_CONFIRM_SAMPLES: u32 = 3;
pub const FAN_CONFIRM_POLLS: u32 = 20;
pub const FAN_POLL_MS: u64 = 3000;

/// 曲线在温度 `temp` 时的百分比：取第一个温度点不低于 `temp` 的百分比，
/// 高于所有点时取最后一个。
pub fn fan_percent_at(curve: &[u8; 16], temp: i32) -> i32 {
    let index = (0..8).find(|&i| i32::from(curve[i]) >= temp).unwrap_or(7);
    i32::from(curve[8 + index].min(100))
}

/// 新旧曲线在当前温度下的方向：Some(true) 升、Some(false) 降、None 差距不足。
pub fn fan_curve_direction(
    known: &FanCurvePair,
    requested: &FanCurvePair,
    temp: i32,
) -> Option<bool> {
    let level =
        |pair: &FanCurvePair| fan_percent_at(&pair[0], temp).max(fan_percent_at(&pair[1], temp));
    let delta = level(requested) - level(known);
    if delta >= FAN_CURVE_PERCENT_DELTA {
        Some(true)
    } else if delta <= -FAN_CURVE_PERCENT_DELTA {
        Some(false)
    } else {
        None
    }
}

/// 风扇变化是否达到预期方向。
pub fn fan_change_confirms(rising: bool, baseline: i32, level: i32) -> bool {
    if rising {
        level >= baseline + FAN_CONFIRM_DELTA
    } else {
        level <= baseline - FAN_CONFIRM_DELTA
    }
}

/// 实测功耗上限（`set_power_limits`）时允许的范围（W）。下限要与探测值拉开距离。
/// 日常写入的范围按机型取，见 `Firmware`。
pub const POWER_LIMIT_MIN: i32 = 15;
pub const POWER_LIMIT_MAX: i32 = 80;
/// 间接读回先写入的探测上限，满载功耗必须降到这里才证明写入有效。
pub const POWER_PROBE_LIMIT: i32 = 10;
pub const POWER_POLL_MS: u64 = 2000;
pub const POWER_STABLE_SAMPLES: usize = 3;
pub const POWER_POLLS: u32 = 20;
/// 稳定窗口的最大跨度，也是功耗允许超出上限的幅度（W）。
pub const POWER_TOLERANCE: f64 = 1.5;
/// 离开探测状态至少要相差的功耗（W）。
pub const POWER_STEP: f64 = 3.0;

/// 功耗上限的目标状态。固件默认值读不出来，只能用重写性能模式恢复；
/// 重写模式会载入默认风扇曲线，所以随后写回 `curves`。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PowerTarget {
    Limit(i32),
    ModeDefault { mode: i32, curves: FanCurvePair },
}

/// 功耗上限写入的结果：写前、探测、写后的满载功耗（W）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PowerOutcome {
    pub before: f64,
    pub probed: f64,
    pub after: f64,
}

impl PowerOutcome {
    /// 满载功耗是否贴住上限；没有贴住时只能确认上限不低于 `after`。
    pub fn binding(&self, limit: i32) -> bool {
        self.after >= f64::from(limit) - 2.0
    }
}

/// 源码 `SetPower` 的顺序：先 SPL（A3），再 SPPT（A0）。
fn power_requests(target: PowerTarget) -> Result<Vec<AcpiWriteRequest>, WriteError> {
    match target {
        PowerTarget::Limit(watts) => Ok(vec![
            devs_scalar_request(DeviceId::PPT_APU_SUSTAINED, watts),
            devs_scalar_request(DeviceId::PPT_APU_SLOW, watts),
        ]),
        PowerTarget::ModeDefault { mode, curves } => {
            let mut requests = vec![devs_scalar_request(DeviceId::PERFORMANCE_MODE, mode)];
            for (fan, curve) in [
                (crate::FanDevice::Cpu, &curves[0]),
                (crate::FanDevice::Gpu, &curves[1]),
            ] {
                requests.push(
                    crate::fan_curve_request(fan, curve, 100)
                        .map_err(|_| WriteError::RequestMismatch)?,
                );
            }
            Ok(requests)
        }
    }
}

/// 开机、唤醒和切换电源后重新写入的设置。None 表示用该模式的固件默认值。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SavedSettings {
    pub charge_limit: i32,
    pub mode: i32,
    pub curves: Option<FanCurvePair>,
    /// 平台功耗（A3，SPL），以及 A0（sPPT）或全 AMD 机型的 B0（CPU）。
    pub power_limit: Option<(i32, i32)>,
    /// 中间风扇的曲线，只随 `curves` 一起写。
    pub mid_curve: Option<[u8; 16]>,
    pub extras: Extras,
    /// `fan_scale`：写入前把曲线的百分比乘以它再除以 100；没有设过是 100。
    pub fan_scale: i32,
}

/// 按 `Extra` 的次序；None 表示没有设过，不写。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Extras(pub [Option<i32>; Extra::COUNT]);

impl Extras {
    /// 设过、固件有这一项，而且在范围内。
    fn within(&self, firmware: &Firmware, extra: Extra) -> Option<i32> {
        let (low, high) = firmware.extra(extra)?;
        self.0[extra as usize].filter(|value| (low..=high).contains(value))
    }
}

/// 全速曲线，与源码的校准曲线相同。
const FULL_SPEED: [u8; 16] = [
    20, 30, 40, 50, 60, 70, 80, 90, 100, 100, 100, 100, 100, 100, 100, 100,
];
const FAN_MAXIMUM_STABLE: u32 = 15;
const FAN_MAXIMUM_POLLS: u32 = 120;

/// `TUFKeyboardBrightness`、`TUFKeyboardRGB`（只用于白光键盘）和 `TUFKeyboardPower`。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AcpiKeyboard {
    /// 0 至 3。
    Brightness(i32),
    Color {
        mode: u8,
        color: [u8; 3],
        speed: u8,
    },
    Power {
        awake: bool,
        boot: bool,
        sleep: bool,
        shutdown: bool,
        /// 部分机型不接受“保存背光”这一位。
        save: bool,
    },
    /// `KBD_BACKLIGHT_OOBE`：Vivobook 和 Zenbook 首次使用后键盘灯才会亮。
    FirstUse,
}

/// 功能键触发的固件动作，读不回结果，只检查固件是否接受。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Button {
    /// `UniversalControl` 的 `Airplane`。
    Airplane,
    /// 0 或 1；哪个表示开启由机型决定。
    FnLock(i32),
    MicMuteLed(bool),
    SoundMuteLed(bool),
    /// `CameraShutter`：0、1，或由固件切换的 4、5。
    Camera(i32),
    /// XG Mobile：0 断开，1 或 0x101（`xgm_special`）接通。
    XgMobile(i32),
    /// 屏幕、第二屏、指示灯、核心数和显存这类单一数值的设置；
    /// 能写哪些端点、哪些值见 `setting_allowed`。
    Setting(DeviceId, i32),
}

/// `DeviceSet` 里没有其他检查的单值设置：只放行源码会写的端点和值。
const fn setting_allowed(device: DeviceId, value: i32) -> bool {
    match device {
        DeviceId::SCREENPAD_TOGGLE
        | DeviceId::SCREEN_OVERDRIVE
        | DeviceId::SCREEN_MINILED_1
        | DeviceId::SCREEN_HDR_CONTROL
        | DeviceId::SCREEN_OPTIMAL_BRIGHTNESS
        | DeviceId::SCREEN_FHD => matches!(value, 0 | 1),
        DeviceId::SCREENPAD_BRIGHTNESS => matches!(value, 0..=255),
        DeviceId::SCREEN_MINILED_2 => matches!(value, 0..=2),
        DeviceId::STATUS_LED => matches!(value, 0 | 7),
        // 高字节是能效核，低字节是性能核；至少留一个性能核。
        DeviceId::CORES_CPU => value >= 0 && value >> 8 <= 16 && matches!(value & 0xff, 1..=16),
        DeviceId::APU_MEM => value == 0 || matches!(value, 0x102..=0x109),
        DeviceId::VRAM_MEM => matches!(value, 0..=0xffff),
        _ => false,
    }
}

/// `PerformanceFullSpeed`：部分 Vivobook 才有。
pub const MODE_FULL_SPEED: i32 = 3;
/// `PerformanceManual`：套用功耗时部分机型要用的模式。
pub const MODE_MANUAL: i32 = 4;

/// 检查过范围、等待写入的全部请求。
struct SavedRequests {
    charge: AcpiWriteRequest,
    /// 依次尝试，有一条被接受就够（`SetPerformanceMode`）。
    mode: Vec<AcpiWriteRequest>,
    curves: Vec<AcpiWriteRequest>,
    /// 固件不接受曲线时改用的转速范围（`SetFanRange`）。
    ranges: Vec<AcpiWriteRequest>,
    /// 中间风扇和迟滞；与源码一样，固件不接受也不影响另外两条曲线。
    optional: Vec<AcpiWriteRequest>,
    power: Vec<AcpiWriteRequest>,
}

fn saved_requests(saved: &SavedSettings, firmware: &Firmware) -> Result<SavedRequests, WriteError> {
    let limit = saved.charge_limit;
    let charge = crate::battery_charge_limit_request(limit, limit, firmware.charge_6080)
        .ok_or(WriteError::UnsupportedRequestedValue(limit))?;
    if performance_tier(saved.mode).is_none()
        && ![MODE_FULL_SPEED, MODE_MANUAL].contains(&saved.mode)
    {
        return Err(WriteError::UnsupportedRequestedValue(saved.mode));
    }
    let (curves, ranges) = match &saved.curves {
        Some(curves) => (
            curve_requests(curves, saved.fan_scale)?,
            range_requests(curves)?,
        ),
        None => (Vec::new(), Vec::new()),
    };
    let mut optional = Vec::new();
    if saved.curves.is_some() {
        if let Some(curve) = saved.mid_curve.filter(|_| firmware.mid_fan) {
            optional.push(
                crate::fan_curve_request_signed(crate::FanDevice::Mid, &curve, saved.fan_scale)
                    .map_err(|_| WriteError::RequestMismatch)?,
            );
        }
        optional.extend(hysteresis_request(&saved.extras, firmware));
    }
    let fast = saved.extras.within(firmware, Extra::FastPower);
    Ok(SavedRequests {
        optional,
        charge,
        mode: mode_requests(saved.mode, firmware),
        curves,
        ranges,
        power: match saved.power_limit {
            Some(limits) => firmware.power_requests(limits, fast)?,
            None => Vec::new(),
        },
    })
}

/// `SetFanHysteresis`：两个值都有才写。
fn hysteresis_request(extras: &Extras, firmware: &Firmware) -> Option<AcpiWriteRequest> {
    let value = |extra| u8::try_from(extras.within(firmware, extra)?).ok();
    Some(crate::fan_hysteresis_request(
        value(Extra::HysteresisUp)?,
        value(Extra::HysteresisDown)?,
        firmware.mid_fan,
    ))
}

fn mode_requests(mode: i32, firmware: &Firmware) -> Vec<AcpiWriteRequest> {
    crate::performance_mode_requests(mode, firmware.performance, firmware.vivo)
}

fn range_requests(curves: &FanCurvePair) -> Result<Vec<AcpiWriteRequest>, WriteError> {
    [crate::FanDevice::Cpu, crate::FanDevice::Gpu]
        .into_iter()
        .zip(curves)
        .map(|(fan, curve)| {
            crate::fan_range_request(fan, curve).map_err(|_| WriteError::RequestMismatch)
        })
        .collect()
}

/// 依次尝试，返回第一条被接受的；全部被拒绝时返回最后一个错误。
fn execute_any<T: AcpiWriteIo>(
    io: &mut T,
    requests: &[AcpiWriteRequest],
) -> Result<(), WriteError> {
    let mut result = Err(WriteError::RequestMismatch);
    for request in requests {
        result = execute_all(io, std::slice::from_ref(request));
        if result.is_ok() {
            break;
        }
    }
    result
}

/// `AutoFans`：先写曲线，不接受就写转速范围，再不接受就是机型不支持。
fn execute_curves<T: AcpiWriteIo>(io: &mut T, requests: &SavedRequests) -> Result<(), WriteError> {
    match execute_all(io, &requests.curves) {
        Err(WriteError::Rejected(_)) => match execute_all(io, &requests.ranges) {
            Err(WriteError::Rejected(_)) => return Err(WriteError::FanCurvesUnsupported),
            result => result?,
        },
        result => result?,
    }
    execute_each(io, &requests.optional).or_else(|error| match error {
        WriteError::Rejected(_) => Ok(()),
        error => Err(error),
    })
}

/// 每一条都写，被拒绝的不影响后面的；返回第一次拒绝。
fn execute_each<T: AcpiWriteIo>(
    io: &mut T,
    requests: &[AcpiWriteRequest],
) -> Result<(), WriteError> {
    let mut refused = Ok(());
    for request in requests {
        match execute_all(io, std::slice::from_ref(request)) {
            Err(WriteError::Rejected(status)) => {
                refused = refused.and(Err(WriteError::Rejected(status)));
            }
            result => result?,
        }
    }
    refused
}

fn curve_requests(curves: &FanCurvePair, scale: i32) -> Result<Vec<AcpiWriteRequest>, WriteError> {
    [crate::FanDevice::Cpu, crate::FanDevice::Gpu]
        .into_iter()
        .zip(curves)
        .map(|(fan, curve)| {
            crate::fan_curve_request_signed(fan, curve, scale)
                .map_err(|_| WriteError::RequestMismatch)
        })
        .collect()
}

/// 逐条执行，任一条状态不是 1 就停。
fn execute_all<T: AcpiWriteIo>(
    io: &mut T,
    requests: &[AcpiWriteRequest],
) -> Result<(), WriteError> {
    for request in requests {
        let bytes = io
            .execute(request)
            .map_err(|error| WriteError::Io(error.to_string()))?;
        match decode_write_status(&bytes)? {
            1 => {}
            status => return Err(WriteError::Rejected(status)),
        }
    }
    Ok(())
}

/// 采样到连续 `POWER_STABLE_SAMPLES` 个样本都稳定且满足 `accept`，返回平均值。
fn settled_power(
    sample: &mut dyn FnMut() -> Option<f64>,
    accept: &dyn Fn(f64) -> bool,
) -> Option<f64> {
    let mut window: Vec<f64> = Vec::new();
    for _ in 0..POWER_POLLS {
        match sample().filter(|watts| accept(*watts)) {
            Some(watts) => window.push(watts),
            None => window.clear(),
        }
        if window.len() > POWER_STABLE_SAMPLES {
            window.remove(0);
        }
        let low = window.iter().copied().fold(f64::INFINITY, f64::min);
        let high = window.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        if window.len() == POWER_STABLE_SAMPLES && high - low <= POWER_TOLERANCE {
            return Some(window.iter().sum::<f64>() / window.len() as f64);
        }
    }
    None
}

/// 读 CPU/GPU 风扇（`GetFan` 解码），取较快者。
fn fan_level<T: AcpiWriteIo>(io: &mut T) -> Option<i32> {
    let mut best: Option<i32> = None;
    for device in [DeviceId::CPU_FAN, DeviceId::GPU_FAN] {
        if let Ok(bytes) = io.read_dsts(device)
            && let Ok(value) = crate::dsts_fan_value(&bytes)
            && value >= 0
        {
            best = Some(best.map_or(value, |current| current.max(value)));
        }
    }
    best
}

fn is_unknown_identity(value: &str) -> bool {
    let value = value.trim();
    value.is_empty() || value.eq_ignore_ascii_case("unknown")
}

/// The only I/O surface needed by the checked executor. The Windows
/// implementation is isolated in `windows.rs`, while tests use a fake.
pub trait AcpiWriteIo: Send {
    fn read_dsts(&mut self, device: DeviceId) -> Result<Vec<u8>, AcpiError>;
    fn execute(&mut self, request: &AcpiWriteRequest) -> Result<Vec<u8>, AcpiError>;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WriteOutcome {
    pub endpoint: WriteEndpoint,
    pub previous_value: i32,
    pub requested_value: i32,
    pub readback_value: i32,
    pub changed: bool,
    pub rolled_back: bool,
}

#[derive(Debug, Error, Eq, PartialEq)]
pub enum WriteError {
    #[error("hardware write requires explicit operator consent")]
    ExplicitConsentRequired,
    #[error("model and BIOS identity are required before a hardware write")]
    UnknownIdentity,
    #[error("the requested endpoint is not in the enabled write set")]
    EndpointNotAllowed,
    #[error("this model does not accept custom fan curves")]
    FanCurvesUnsupported,
    #[error("the observed value {0} is outside the enabled endpoint set")]
    UnsupportedObservedValue(i32),
    #[error("read evidence changed from {expected} to {observed} before the write")]
    ReadEvidenceChanged { expected: i32, observed: i32 },
    #[error("the requested value {0} is outside the enabled endpoint set")]
    UnsupportedRequestedValue(i32),
    #[error("the write request does not match the authorized endpoint")]
    RequestMismatch,
    #[error("ACPI write failed: {0}")]
    Io(String),
    #[error("ACPI write returned status {0}, expected 1")]
    Rejected(i32),
    #[error(
        "write readback was {observed}, expected {requested}, rollback attempted: {rolled_back}"
    )]
    ReadbackMismatch {
        requested: i32,
        observed: i32,
        rolled_back: bool,
    },
    #[error("indirect readback cannot confirm this write: {0}")]
    IndirectReadbackUnobservable(String),
    #[error("indirect readback did not confirm the write; rolled back: {rolled_back}")]
    IndirectReadbackFailed { rolled_back: bool },
    #[error("rollback failed after a write error: {0}")]
    RollbackFailed(String),
    #[error("the serialized write coordinator is poisoned")]
    CoordinatorPoisoned,
    #[error("the write coordinator is faulted after an unsuccessful rollback")]
    Faulted,
}

/// A serialized, checked writer. The mutex makes this the single writer for
/// all callers that share this coordinator.
pub struct WriteCoordinator<T> {
    authority: WriteAuthority,
    io: Mutex<T>,
    faulted: AtomicBool,
}

static PROCESS_WRITE_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn process_write_lock() -> &'static Mutex<()> {
    PROCESS_WRITE_LOCK.get_or_init(|| Mutex::new(()))
}

impl<T> WriteCoordinator<T>
where
    T: AcpiWriteIo,
{
    pub fn new(authority: WriteAuthority, io: T) -> Self {
        Self {
            authority,
            io: Mutex::new(io),
            faulted: AtomicBool::new(false),
        }
    }

    pub fn authority(&self) -> &WriteAuthority {
        &self.authority
    }

    pub fn set_gpu_eco(&self, requested: i32) -> Result<WriteOutcome, WriteError> {
        let endpoint = match self.authority.endpoint {
            WriteEndpoint::GpuEcoVivo => WriteEndpoint::GpuEcoVivo,
            _ => WriteEndpoint::GpuEcoRog,
        };
        self.set_switch(endpoint, requested)
    }

    pub fn set_boot_sound(&self, enabled: bool) -> Result<WriteOutcome, WriteError> {
        self.set_switch(WriteEndpoint::BootSound, i32::from(enabled))
    }

    /// `SetGPUMode` 的 MUX 写入，重启后才生效，所以读回旧值不算失败。
    /// 固件没有接受、读数也没有变时，什么都没有发生，不需要恢复。
    pub fn set_gpu_mux(&self, requested: i32) -> Result<WriteOutcome, WriteError> {
        self.write_gpu_mux(requested, false)
    }

    /// 恢复组合键：读到的已经是混合输出时也照写一次 1，与源码相同。
    pub fn recover_gpu_mux(&self) -> Result<WriteOutcome, WriteError> {
        self.write_gpu_mux(1, true)
    }

    fn write_gpu_mux(&self, requested: i32, repeat: bool) -> Result<WriteOutcome, WriteError> {
        if self.faulted.load(Ordering::Acquire) {
            return Err(WriteError::Faulted);
        }
        let _process_guard = process_write_lock()
            .lock()
            .map_err(|_: PoisonError<MutexGuard<'_, ()>>| WriteError::CoordinatorPoisoned)?;
        if !matches!(
            self.authority.endpoint,
            WriteEndpoint::GpuMuxRog | WriteEndpoint::GpuMuxVivo
        ) {
            return Err(WriteError::EndpointNotAllowed);
        }
        if !matches!(requested, 0 | 1) {
            return Err(WriteError::UnsupportedRequestedValue(requested));
        }
        let mut io = self.lock_io()?;
        let endpoint = self.authority.endpoint.device_id();
        let previous = read_value(&mut *io, endpoint)?;
        if previous != self.authority.observed_value {
            return Err(WriteError::ReadEvidenceChanged {
                expected: self.authority.observed_value,
                observed: previous,
            });
        }
        let outcome = |readback_value, changed| WriteOutcome {
            endpoint: self.authority.endpoint,
            previous_value: previous,
            requested_value: requested,
            readback_value,
            changed,
            rolled_back: false,
        };
        if previous == requested && !repeat {
            return Ok(outcome(previous, false));
        }
        let result = io
            .execute(&devs_scalar_request(endpoint, requested))
            .map_err(|error| WriteError::Io(error.to_string()))
            .and_then(|bytes| match decode_write_status(&bytes)? {
                1 => Ok(()),
                status => Err(WriteError::Rejected(status)),
            });
        let readback = read_value(&mut *io, endpoint);
        match (result, readback) {
            (Ok(()), readback) => Ok(outcome(readback.unwrap_or(previous), true)),
            (Err(WriteError::Rejected(_)), Ok(value))
                if value == requested && previous != requested =>
            {
                Ok(outcome(value, true))
            }
            (Err(error), Ok(value)) if value == previous => Err(error),
            (Err(error), _) => {
                self.rollback_or_fault(&mut *io, endpoint, previous)?;
                Err(error)
            }
        }
    }

    /// 取值 0 / 1 且 DSTS 可读回的端点。
    fn set_switch(
        &self,
        allowed: WriteEndpoint,
        requested: i32,
    ) -> Result<WriteOutcome, WriteError> {
        if self.faulted.load(Ordering::Acquire) {
            return Err(WriteError::Faulted);
        }
        let _process_guard = process_write_lock()
            .lock()
            .map_err(|_: PoisonError<MutexGuard<'_, ()>>| WriteError::CoordinatorPoisoned)?;
        if self.authority.endpoint != allowed {
            return Err(WriteError::EndpointNotAllowed);
        }
        if !matches!(requested, 0 | 1) {
            return Err(WriteError::UnsupportedRequestedValue(requested));
        }

        let mut io = self.lock_io()?;
        let endpoint = self.authority.endpoint.device_id();
        let previous = read_value(&mut *io, endpoint)?;
        if !matches!(previous, 0 | 1) {
            return Err(WriteError::UnsupportedObservedValue(previous));
        }
        if previous != self.authority.observed_value {
            return Err(WriteError::ReadEvidenceChanged {
                expected: self.authority.observed_value,
                observed: previous,
            });
        }
        if previous == requested {
            return Ok(WriteOutcome {
                endpoint: self.authority.endpoint,
                previous_value: previous,
                requested_value: requested,
                readback_value: previous,
                changed: false,
                rolled_back: false,
            });
        }

        let request = match allowed {
            WriteEndpoint::BootSound => boot_sound_request(requested == 1),
            _ => gpu_eco_request(allowed == WriteEndpoint::GpuEcoVivo, previous, requested)
                .ok_or(WriteError::RequestMismatch)?,
        };
        validate_scalar_request(&request, endpoint, requested)?;
        let status = match io.execute(&request) {
            Ok(bytes) => match decode_write_status(&bytes) {
                Ok(status) => status,
                Err(error) => {
                    self.rollback_or_fault(&mut *io, endpoint, previous)?;
                    return Err(error);
                }
            },
            Err(error) => {
                self.rollback_or_fault(&mut *io, endpoint, previous)?;
                return Err(WriteError::Io(error.to_string()));
            }
        };
        if status != 1 {
            self.rollback_or_fault(&mut *io, endpoint, previous)?;
            return Err(WriteError::Rejected(status));
        }

        let readback = match read_value(&mut *io, endpoint) {
            Ok(value) => value,
            Err(error) => {
                self.rollback_or_fault(&mut *io, endpoint, previous)?;
                return Err(error);
            }
        };
        if readback != requested {
            self.rollback_or_fault(&mut *io, endpoint, previous)?;
            return Err(WriteError::ReadbackMismatch {
                requested,
                observed: readback,
                rolled_back: true,
            });
        }

        Ok(WriteOutcome {
            endpoint: self.authority.endpoint,
            previous_value: previous,
            requested_value: requested,
            readback_value: readback,
            changed: true,
            rolled_back: false,
        })
    }

    pub fn set_performance_mode(&self, requested: i32) -> Result<WriteOutcome, WriteError> {
        if self.faulted.load(Ordering::Acquire) {
            return Err(WriteError::Faulted);
        }
        let _process_guard = process_write_lock()
            .lock()
            .map_err(|_: PoisonError<MutexGuard<'_, ()>>| WriteError::CoordinatorPoisoned)?;
        if self.authority.endpoint != WriteEndpoint::PerformanceMode {
            return Err(WriteError::EndpointNotAllowed);
        }
        if !matches!(requested, 0..=4) {
            return Err(WriteError::UnsupportedRequestedValue(requested));
        }

        let mut io = self.lock_io()?;
        let endpoint = self.authority.endpoint.device_id();
        let previous = read_value(&mut *io, endpoint)?;
        if !matches!(previous, 0..=4) {
            return Err(WriteError::UnsupportedObservedValue(previous));
        }
        if previous != self.authority.observed_value {
            return Err(WriteError::ReadEvidenceChanged {
                expected: self.authority.observed_value,
                observed: previous,
            });
        }
        if previous == requested {
            return Ok(WriteOutcome {
                endpoint: self.authority.endpoint,
                previous_value: previous,
                requested_value: requested,
                readback_value: previous,
                changed: false,
                rolled_back: false,
            });
        }

        let request = devs_scalar_request(endpoint, requested);
        validate_scalar_request(&request, endpoint, requested)?;
        let status = match io.execute(&request) {
            Ok(bytes) => match decode_write_status(&bytes) {
                Ok(status) => status,
                Err(error) => {
                    self.rollback_or_fault(&mut *io, endpoint, previous)?;
                    return Err(error);
                }
            },
            Err(error) => {
                self.rollback_or_fault(&mut *io, endpoint, previous)?;
                return Err(WriteError::Io(error.to_string()));
            }
        };
        if status != 1 {
            self.rollback_or_fault(&mut *io, endpoint, previous)?;
            return Err(WriteError::Rejected(status));
        }

        let readback = match read_value(&mut *io, endpoint) {
            Ok(value) => value,
            Err(error) => {
                self.rollback_or_fault(&mut *io, endpoint, previous)?;
                return Err(error);
            }
        };
        if readback != requested {
            self.rollback_or_fault(&mut *io, endpoint, previous)?;
            return Err(WriteError::ReadbackMismatch {
                requested,
                observed: readback,
                rolled_back: true,
            });
        }

        Ok(WriteOutcome {
            endpoint: self.authority.endpoint,
            previous_value: previous,
            requested_value: requested,
            readback_value: readback,
            changed: true,
            rolled_back: false,
        })
    }

    /// `AsusACPI.SetPerformanceMode` 的 DEVS 写入（GA401QM 支持 `PerformanceMode`，
    /// 不走 VivoBook 分支）。DSTS 读不回模式；固件切换模式时会载入该模式的默认
    /// 风扇曲线，所以在恒定负载下用风扇转速间接确认：先等风扇和 CPU 温度都稳定，
    /// 写入后要求温度不漂移、风扇按档位方向变化至少 `FAN_CONFIRM_DELTA`，连续
    /// `FAN_CONFIRM_SAMPLES` 次才算成功，否则回滚到授权时的模式。等不到稳定就不写。
    /// 只做 DEVS 一步；源码随后的 StatusMode、GPU 时钟、AutoFans、AutoPower 和
    /// Windows 电源模式都不执行。
    ///
    /// `custom` 是正在生效的自定义风扇曲线。它的转速不能和目标模式的默认曲线比较，
    /// 所以先重写当前模式换回该模式的默认曲线再取基线；没有切换成功就把它写回。
    pub fn set_performance_mode_indirect(
        &self,
        requested: i32,
        custom: Option<&FanCurvePair>,
        sleep: &mut dyn FnMut(),
    ) -> Result<WriteOutcome, WriteError> {
        if self.faulted.load(Ordering::Acquire) {
            return Err(WriteError::Faulted);
        }
        let _process_guard = process_write_lock()
            .lock()
            .map_err(|_: PoisonError<MutexGuard<'_, ()>>| WriteError::CoordinatorPoisoned)?;
        if self.authority.endpoint != WriteEndpoint::PerformanceMode {
            return Err(WriteError::EndpointNotAllowed);
        }
        let previous = self.authority.observed_value;
        let (Some(from), Some(to)) = (performance_tier(previous), performance_tier(requested))
        else {
            return Err(WriteError::UnsupportedRequestedValue(requested));
        };
        if from == to {
            return Err(WriteError::IndirectReadbackUnobservable(
                "the requested mode equals the known mode".to_owned(),
            ));
        }
        let restore = match custom {
            Some(curves) => curve_requests(curves, 100)?,
            None => Vec::new(),
        };

        let mut io = self.lock_io()?;
        let result = if custom.is_some() {
            let endpoint = self.authority.endpoint.device_id();
            execute_all(&mut *io, &[devs_scalar_request(endpoint, previous)])
        } else {
            Ok(())
        };
        let result = result.and_then(|()| self.switch_mode(&mut *io, requested, to > from, sleep));
        if matches!(&result, Err(error) if !matches!(error, WriteError::RollbackFailed(_))) {
            self.curve_rollback_or_fault(&mut *io, &restore)?;
        }
        result
    }

    fn switch_mode(
        &self,
        io: &mut T,
        requested: i32,
        rising: bool,
        sleep: &mut dyn FnMut(),
    ) -> Result<WriteOutcome, WriteError> {
        let previous = self.authority.observed_value;
        let mut samples = Vec::new();
        let mut baseline = None;
        for _ in 0..MODE_STABLE_POLLS {
            sleep();
            match (fan_level(io), read_value(io, DeviceId::TEMP_CPU)) {
                (Some(fan), Ok(temp)) => samples.push((fan, temp)),
                _ => samples.clear(),
            }
            baseline = stable_baseline(&samples);
            if baseline.is_some() {
                break;
            }
        }
        let (fan_before, temp_before) = baseline.ok_or_else(|| {
            WriteError::IndirectReadbackUnobservable(
                "fan speed and CPU temperature did not settle under load".to_owned(),
            )
        })?;
        if !rising && fan_before < FAN_CONFIRM_DELTA {
            return Err(WriteError::IndirectReadbackUnobservable(format!(
                "fans at {fan_before}00 RPM cannot fall far enough to confirm a lower mode"
            )));
        }

        let endpoint = self.authority.endpoint.device_id();
        let request = devs_scalar_request(endpoint, requested);
        validate_scalar_request(&request, endpoint, requested)?;
        let status = io
            .execute(&request)
            .map_err(|error| WriteError::Io(error.to_string()))
            .and_then(|bytes| decode_write_status(&bytes));
        match status {
            Ok(1) => {}
            Ok(status) => {
                self.status_rollback_or_fault(io, endpoint, previous)?;
                return Err(WriteError::Rejected(status));
            }
            Err(error) => {
                self.status_rollback_or_fault(io, endpoint, previous)?;
                return Err(error);
            }
        }

        let mut matched = 0;
        for _ in 0..MODE_CONFIRM_POLLS {
            sleep();
            match (fan_level(io), read_value(io, DeviceId::TEMP_CPU)) {
                (Some(level), Ok(temp))
                    if (temp - temp_before).abs() <= MODE_TEMP_DRIFT
                        && fan_change_confirms(rising, fan_before, level) =>
                {
                    matched += 1;
                    if matched >= FAN_CONFIRM_SAMPLES {
                        return Ok(WriteOutcome {
                            endpoint: self.authority.endpoint,
                            previous_value: fan_before,
                            requested_value: requested,
                            readback_value: level,
                            changed: true,
                            rolled_back: false,
                        });
                    }
                }
                _ => matched = 0,
            }
        }
        self.status_rollback_or_fault(io, endpoint, previous)?;
        Err(WriteError::IndirectReadbackFailed { rolled_back: true })
    }

    /// `AutoFans` 中的 `SetFanCurve(CPU)`、`SetFanCurve(GPU)`（fan_scale 100）。
    /// DSTS 读不回已写曲线，改用转速间接确认：`known` 是写前生效的曲线（也是回滚
    /// 目标），按当前 CPU 温度比较两条曲线的百分比决定预期方向，差距不足就不写；
    /// 写后在 `FAN_CONFIRM_POLLS` 次采样内连续 `FAN_CONFIRM_SAMPLES` 次看到预期方向
    /// 的变化才算成功，否则写回 `known`；回滚任一条状态不是 1 就锁定。
    /// 源码在写入失败时改用 `SetFanRange` 并重置模式，这里改为回滚。
    pub fn set_fan_curves(
        &self,
        known: &FanCurvePair,
        requested: &FanCurvePair,
        sleep: &mut dyn FnMut(),
    ) -> Result<WriteOutcome, WriteError> {
        if self.faulted.load(Ordering::Acquire) {
            return Err(WriteError::Faulted);
        }
        let _process_guard = process_write_lock()
            .lock()
            .map_err(|_: PoisonError<MutexGuard<'_, ()>>| WriteError::CoordinatorPoisoned)?;
        if self.authority.endpoint != WriteEndpoint::FanCurves {
            return Err(WriteError::EndpointNotAllowed);
        }
        let requests = curve_requests(requested, 100)?;
        let rollbacks = curve_requests(known, 100)?;

        let mut io = self.lock_io()?;
        let temp = read_value(&mut *io, DeviceId::TEMP_CPU)?;
        let rising = fan_curve_direction(known, requested, temp).ok_or_else(|| {
            WriteError::IndirectReadbackUnobservable(format!(
                "at {temp} °C the two curves differ by less than {FAN_CURVE_PERCENT_DELTA} points"
            ))
        })?;
        let baseline = fan_level(&mut *io).ok_or_else(|| {
            WriteError::IndirectReadbackUnobservable("fan speed is unreadable".to_owned())
        })?;
        if !rising && baseline < FAN_CONFIRM_DELTA {
            return Err(WriteError::IndirectReadbackUnobservable(format!(
                "fans at {baseline}00 RPM cannot fall far enough to confirm"
            )));
        }

        for request in &requests {
            let status = io
                .execute(request)
                .map_err(|error| WriteError::Io(error.to_string()))
                .and_then(|bytes| decode_write_status(&bytes));
            match status {
                Ok(1) => {}
                Ok(status) => {
                    self.curve_rollback_or_fault(&mut *io, &rollbacks)?;
                    return Err(WriteError::Rejected(status));
                }
                Err(error) => {
                    self.curve_rollback_or_fault(&mut *io, &rollbacks)?;
                    return Err(error);
                }
            }
        }

        let mut matched = 0;
        for _ in 0..FAN_CONFIRM_POLLS {
            sleep();
            match fan_level(&mut *io) {
                Some(level) if fan_change_confirms(rising, baseline, level) => {
                    matched += 1;
                    if matched >= FAN_CONFIRM_SAMPLES {
                        return Ok(WriteOutcome {
                            endpoint: self.authority.endpoint,
                            previous_value: baseline,
                            requested_value: temp,
                            readback_value: level,
                            changed: true,
                            rolled_back: false,
                        });
                    }
                }
                _ => matched = 0,
            }
        }
        self.curve_rollback_or_fault(&mut *io, &rollbacks)?;
        Err(WriteError::IndirectReadbackFailed { rolled_back: true })
    }

    /// 先直接写 `requested`；与已知曲线太接近、无法判定时，改为先写 `probe`
    /// （高转速曲线）并确认，再从 `probe` 写到 `requested` 并确认。
    /// 第二步没有成功时尝试写回 `known`；写不回就停在已确认的 `probe`。
    /// 返回结果和当前生效的曲线；回滚失败时生效曲线未知，返回 `None`。
    pub fn set_fan_curves_via_probe(
        &self,
        known: &FanCurvePair,
        requested: &FanCurvePair,
        probe: &FanCurvePair,
        sleep: &mut dyn FnMut(),
    ) -> (Result<WriteOutcome, WriteError>, Option<FanCurvePair>) {
        let effective = |result: &Result<WriteOutcome, WriteError>, to, from| match result {
            Ok(_) => Some(to),
            Err(WriteError::RollbackFailed(_) | WriteError::Faulted) => None,
            Err(_) => Some(from),
        };
        let direct = self.set_fan_curves(known, requested, sleep);
        if !matches!(direct, Err(WriteError::IndirectReadbackUnobservable(_))) {
            let now = effective(&direct, *requested, *known);
            return (direct, now);
        }
        let raised = self.set_fan_curves(known, probe, sleep);
        if raised.is_err() {
            let now = effective(&raised, *probe, *known);
            return (raised, now);
        }
        let lowered = self.set_fan_curves(probe, requested, sleep);
        let now = effective(&lowered, *requested, *probe);
        if lowered.is_ok() || now.is_none() {
            return (lowered, now);
        }
        let restored = self.set_fan_curves(probe, known, sleep);
        let now = effective(&restored, *known, *probe);
        match restored {
            Err(error @ WriteError::RollbackFailed(_)) => (Err(error), now),
            _ => (lowered, now),
        }
    }

    /// `ModeControl.SetPower` 的 SPL/SPPT 写入。调用方保持恒定全核负载，`sample`
    /// 等待一个采样间隔后返回 CPU 封装功耗。先写 `POWER_PROBE_LIMIT` 并确认功耗
    /// 降到该值，再写 `requested` 并确认功耗离开探测值、稳定且不超过上限。
    /// 写入后任何一步失败都恢复 `known`，恢复的状态不是 1 就锁定。
    pub fn set_power_limits(
        &self,
        known: PowerTarget,
        requested: PowerTarget,
        sample: &mut dyn FnMut() -> Option<f64>,
    ) -> Result<PowerOutcome, WriteError> {
        if self.faulted.load(Ordering::Acquire) {
            return Err(WriteError::Faulted);
        }
        let _process_guard = process_write_lock()
            .lock()
            .map_err(|_: PoisonError<MutexGuard<'_, ()>>| WriteError::CoordinatorPoisoned)?;
        if self.authority.endpoint != WriteEndpoint::PowerLimits {
            return Err(WriteError::EndpointNotAllowed);
        }
        for target in [known, requested] {
            match target {
                PowerTarget::Limit(watts)
                    if !(POWER_LIMIT_MIN..=POWER_LIMIT_MAX).contains(&watts) =>
                {
                    return Err(WriteError::UnsupportedRequestedValue(watts));
                }
                PowerTarget::ModeDefault { mode, .. } if performance_tier(mode).is_none() => {
                    return Err(WriteError::UnsupportedRequestedValue(mode));
                }
                _ => {}
            }
        }
        let forward = power_requests(requested)?;
        let rollback = power_requests(known)?;
        let probe = f64::from(POWER_PROBE_LIMIT);

        let before = settled_power(sample, &|_| true).ok_or_else(|| {
            WriteError::IndirectReadbackUnobservable(
                "CPU package power did not settle under load".to_owned(),
            )
        })?;
        if before < probe + POWER_STEP {
            return Err(WriteError::IndirectReadbackUnobservable(format!(
                "the load draws only {before:.1} W, too close to the {POWER_PROBE_LIMIT} W probe"
            )));
        }

        let mut io = self.lock_io()?;
        let result = (|| {
            let failed = || WriteError::IndirectReadbackFailed { rolled_back: true };
            execute_all(
                &mut *io,
                &power_requests(PowerTarget::Limit(POWER_PROBE_LIMIT))?,
            )?;
            let probed = settled_power(sample, &|watts| watts <= probe + POWER_TOLERANCE)
                .ok_or_else(failed)?;
            execute_all(&mut *io, &forward)?;
            let ceiling = match requested {
                PowerTarget::Limit(watts) => f64::from(watts) + POWER_TOLERANCE,
                PowerTarget::ModeDefault { .. } => f64::INFINITY,
            };
            let after = settled_power(sample, &|watts| {
                watts >= probed + POWER_STEP && watts <= ceiling
            })
            .ok_or_else(failed)?;
            Ok(PowerOutcome {
                before,
                probed,
                after,
            })
        })();
        if result.is_err()
            && let Err(error) = execute_all(&mut *io, &rollback)
        {
            self.faulted.store(true, Ordering::Release);
            return Err(WriteError::RollbackFailed(error.to_string()));
        }
        result
    }

    /// 只写充电上限，同源码一样只核对固件返回值。
    pub fn write_charge_limit(&self, saved: &SavedSettings) -> Result<(), WriteError> {
        self.write_accepted(saved, |_, io, requests| {
            execute_all(io, std::slice::from_ref(&requests.charge))
        })
    }

    /// 写性能模式和该模式的曲线、功耗上限，同源码一样只核对固件返回值。
    pub fn write_mode(&self, saved: &SavedSettings) -> Result<(), WriteError> {
        self.write_accepted(saved, Self::apply_mode_and_custom)
    }

    /// 只写曲线和功耗上限。被拒绝时重写性能模式，让固件载入该模式的默认值；
    /// 重写也失败就锁定。
    pub fn write_custom(&self, saved: &SavedSettings) -> Result<(), WriteError> {
        self.write_accepted(saved, Self::apply_custom)
    }

    /// `SetGPUPower` 和 `SetCrossPower`。固件拒绝时原来的值不变，所以不用写回。
    /// Dynamic Boost 返回 0 时源码再写一次。
    pub fn write_extras(&self, extras: &Extras, group: &[Extra]) -> Result<(), WriteError> {
        let firmware = &self.authority.firmware;
        self.accepted(|_, io| {
            let mut result = Ok(());
            for extra in group {
                let requests = firmware.extra_requests(extras, std::slice::from_ref(extra));
                let mut written = execute_each(io, &requests);
                if *extra == Extra::GpuBoost && written == Err(WriteError::Rejected(0)) {
                    written = execute_each(io, &requests);
                }
                result = result.and(written);
            }
            result
        })
    }

    /// `PowerLimit Fix`：写过曲线而没有套用功耗时，把 A0 和 A3 定为 80 W。
    pub fn write_power_fix(&self) -> Result<(), WriteError> {
        const WATTS: i32 = 80;
        if !self.authority.firmware.apu_power {
            return Ok(());
        }
        let requests = [DeviceId::PPT_APU_SLOW, DeviceId::PPT_APU_SUSTAINED]
            .map(|device| devs_scalar_request(device, WATTS));
        self.accepted(|_, io| execute_each(io, &requests))
    }

    /// `ButtonACPISend_Click`：调试面板的一次 `DEVS`，返回固件的状态值。设备和数值由
    /// 用户给出，没有检查、读回或恢复；调用方只在配置有 `debug=1` 时使用。
    pub fn send_devs_test(&self, device: DeviceId, status: i32) -> Result<i32, WriteError> {
        let mut answer = 0;
        self.accepted(|_, io| {
            let bytes = io
                .execute(&devs_scalar_request(device, status))
                .map_err(|error| WriteError::Io(error.to_string()))?;
            answer = decode_write_status(&bytes)?;
            Ok(())
        })?;
        Ok(answer)
    }

    /// `ShutdownReset`、`SleepReset`：关机和睡眠前只写性能模式这一个端点。
    pub fn write_mode_reset(&self, mode: i32) -> Result<(), WriteError> {
        if !(0..=MODE_FULL_SPEED).contains(&mode) {
            return Err(WriteError::UnsupportedRequestedValue(mode));
        }
        let request = devs_scalar_request(DeviceId::PERFORMANCE_MODE, mode);
        self.accepted(|_, io| execute_all(io, &[request]))
    }

    /// `StatusMode`：写性能模式之前告诉固件是不是静音。
    pub fn write_status_mode(&self, silent: bool) -> Result<(), WriteError> {
        let value = [0, if silent { 2 } else { 3 }];
        let request = crate::devs_buffer_request(DeviceId::STATUS_MODE, &value);
        self.accepted(|_, io| execute_all(io, &[request]))
    }

    /// `TrackHysteresis_MouseUp`：松开滑杆就写。
    pub fn write_hysteresis(&self, extras: &Extras) -> Result<(), WriteError> {
        let request = hysteresis_request(extras, &self.authority.firmware)
            .ok_or(WriteError::RequestMismatch)?;
        self.accepted(|_, io| execute_all(io, &[request]))
    }

    /// TUF、Vivobook 和 Zenbook 经 ACPI 控制的键盘灯；依次尝试源码的几种写法。
    pub fn write_keyboard(&self, light: AcpiKeyboard) -> Result<(), WriteError> {
        let requests = match light {
            AcpiKeyboard::Brightness(level) if (0..=3).contains(&level) => {
                vec![crate::tuf_keyboard_brightness_request(level)]
            }
            AcpiKeyboard::Brightness(level) => {
                return Err(WriteError::UnsupportedRequestedValue(level));
            }
            AcpiKeyboard::Color { mode, color, speed } => {
                crate::tuf_keyboard_rgb_requests(mode, color, speed)
            }
            AcpiKeyboard::Power {
                awake,
                boot,
                sleep,
                shutdown,
                save,
            } => crate::tuf_keyboard_power_requests(awake, boot, sleep, shutdown, save),
            AcpiKeyboard::FirstUse => vec![devs_scalar_request(DeviceId::KBD_BACKLIGHT_OOBE, 1)],
        };
        self.accepted(|_, io| execute_any(io, &requests))
    }

    /// `DeviceInit`：让固件开始发出按键事件。源码不检查回应，这里原样返回。
    pub fn init_device(&self) -> Result<Vec<u8>, WriteError> {
        let request = AcpiWriteRequest {
            method_id: crate::INIT_METHOD_ID,
            args: vec![0; 8],
        };
        let mut response = Vec::new();
        self.accepted(|_, io| {
            response = io
                .execute(&request)
                .map_err(|error| WriteError::Io(error.to_string()))?;
            Ok(())
        })?;
        Ok(response)
    }

    /// 半开半关时把固件已经报告的值再写一次；与现在的读数不同就不写，
    /// 所以不能用来切换显卡。
    pub fn repeat_gpu_eco(&self, vivo: bool, value: i32) -> Result<(), WriteError> {
        let device = crate::gpu_eco_device(vivo);
        self.accepted(|_, io| {
            let observed = read_value(io, device)?;
            if !matches!(value, 0 | 1) || observed != value {
                return Err(WriteError::ReadEvidenceChanged {
                    expected: value,
                    observed,
                });
            }
            execute_any(io, &[devs_scalar_request(device, value)])
        })
    }

    /// 按下功能键后的一次写入。
    pub fn press_button(&self, button: Button) -> Result<(), WriteError> {
        const AIRPLANE: i32 = 0x88;
        let request = match button {
            Button::Airplane => crate::universal_control_request(AIRPLANE),
            Button::FnLock(value @ (0 | 1)) => devs_scalar_request(DeviceId::FN_LOCK, value),
            Button::Camera(value @ (0 | 1 | 4 | 5)) => {
                devs_scalar_request(DeviceId::CAMERA_SHUTTER, value)
            }
            Button::XgMobile(value @ (0 | 1 | 0x101)) => {
                devs_scalar_request(DeviceId::GPU_XG, value)
            }
            Button::FnLock(value) | Button::Camera(value) | Button::XgMobile(value) => {
                return Err(WriteError::UnsupportedRequestedValue(value));
            }
            Button::Setting(device, value) if setting_allowed(device, value) => {
                devs_scalar_request(device, value)
            }
            Button::Setting(_, value) => {
                return Err(WriteError::UnsupportedRequestedValue(value));
            }
            Button::MicMuteLed(muted) => crate::mic_mute_led_request(muted),
            Button::SoundMuteLed(muted) => crate::mute_led_request(muted),
        };
        self.accepted(|_, io| execute_any(io, &[request]))
    }

    /// ROG Ally 的 AutoTDP：依次写 sPPT、SPL 和 fPPT。源码不看固件的回应，
    /// 这里每一条都写，最后返回第一个错误。
    pub fn write_auto_tdp(&self, watts: i32) -> Result<(), WriteError> {
        let (low, high) = self.authority.firmware.total_range;
        if !(low..=high).contains(&watts) {
            return Err(WriteError::UnsupportedRequestedValue(watts));
        }
        let requests = [
            DeviceId::PPT_APU_SLOW,
            DeviceId::PPT_APU_SUSTAINED,
            DeviceId::PPT_APU_FAST,
        ]
        .map(|device| devs_scalar_request(device, watts));
        self.accepted(|_, io| execute_each(io, &requests))
    }

    fn write_accepted(
        &self,
        saved: &SavedSettings,
        write: impl FnOnce(&Self, &mut T, &SavedRequests) -> Result<(), WriteError>,
    ) -> Result<(), WriteError> {
        // 全部检查完才写第一条。
        let requests = saved_requests(saved, &self.authority.firmware);
        self.accepted(|this, io| write(this, io, &requests?))
    }

    fn accepted(
        &self,
        write: impl FnOnce(&Self, &mut T) -> Result<(), WriteError>,
    ) -> Result<(), WriteError> {
        if self.faulted.load(Ordering::Acquire) {
            return Err(WriteError::Faulted);
        }
        let _process_guard = process_write_lock()
            .lock()
            .map_err(|_: PoisonError<MutexGuard<'_, ()>>| WriteError::CoordinatorPoisoned)?;
        if self.authority.endpoint != WriteEndpoint::SavedSettings {
            return Err(WriteError::EndpointNotAllowed);
        }
        let mut io = self.lock_io()?;
        write(self, &mut *io)
    }

    /// 写性能模式，再写曲线和功耗上限；后者被拒绝就退回该模式的固件默认值。
    fn apply_mode_and_custom(
        &self,
        io: &mut T,
        requests: &SavedRequests,
    ) -> Result<(), WriteError> {
        execute_any(io, &requests.mode)?;
        self.apply_custom(io, requests)
    }

    fn apply_custom(&self, io: &mut T, requests: &SavedRequests) -> Result<(), WriteError> {
        let result = execute_curves(io, requests).and_then(|()| execute_all(io, &requests.power));
        if result.is_err()
            && let Err(error) = execute_any(io, &requests.mode)
        {
            self.faulted.store(true, Ordering::Release);
            return Err(WriteError::RollbackFailed(error.to_string()));
        }
        result
    }

    /// `FanSensorControl.StartCalibration`：极速模式加全速曲线，等全部风扇连续
    /// `FAN_MAXIMUM_STABLE` 次没有更快，返回最高读数（单位 100 RPM）。
    /// 每个风扇各自判断，没有这个风扇或读数不合理的是 0；全都不合理才算失败。
    /// 无论测量是否成功都写回 `restore` 的模式、曲线和功耗上限；写不回去就锁定。
    pub fn measure_fan_maximum(
        &self,
        restore: &SavedSettings,
        wait: &mut dyn FnMut(),
    ) -> Result<[i32; 3], WriteError> {
        if self.faulted.load(Ordering::Acquire) {
            return Err(WriteError::Faulted);
        }
        let _process_guard = process_write_lock()
            .lock()
            .map_err(|_: PoisonError<MutexGuard<'_, ()>>| WriteError::CoordinatorPoisoned)?;
        if self.authority.endpoint != WriteEndpoint::SavedSettings {
            return Err(WriteError::EndpointNotAllowed);
        }
        let firmware = &self.authority.firmware;
        let scale = restore.fan_scale;
        let restore = saved_requests(restore, firmware)?;
        let turbo = mode_requests(1, firmware);
        let full = curve_requests(&[FULL_SPEED; 2], scale)?;
        let mid = crate::fan_curve_request_signed(crate::FanDevice::Mid, &FULL_SPEED, scale)
            .map_err(|_| WriteError::RequestMismatch)?;
        let fans = [DeviceId::CPU_FAN, DeviceId::GPU_FAN, DeviceId::MID_FAN];
        let count = if firmware.mid_fan { 3 } else { 2 };

        let mut io = self.lock_io()?;
        let started = execute_any(&mut *io, &turbo).and_then(|()| {
            // 只有一个风扇的机型会拒绝另一条曲线。
            let results: Vec<_> = full
                .iter()
                .map(|request| execute_all(&mut *io, std::slice::from_ref(request)))
                .collect();
            let accepted = results.iter().any(Result::is_ok);
            results.into_iter().find(|_| !accepted).unwrap_or(Ok(()))
        });
        let measured = started.and_then(|()| {
            if firmware.mid_fan {
                // 与源码一样不看中间风扇的结果。
                let _ = execute_all(&mut *io, &[mid]);
            }
            let (mut top, mut same) = ([0; 3], 0);
            for _ in 0..FAN_MAXIMUM_POLLS {
                wait();
                same += 1;
                for (top, device) in top.iter_mut().zip(fans).take(count) {
                    let fan = io
                        .read_dsts(device)
                        .ok()
                        .and_then(|bytes| crate::dsts_fan_value(&bytes).ok());
                    if let Some(fan) = fan.filter(|fan| *fan > *top) {
                        *top = fan;
                        same = 0;
                    }
                }
                if same >= FAN_MAXIMUM_STABLE {
                    break;
                }
            }
            // 源码的有效范围：30 至 104（不含两端）。
            let valid = top.map(|fan| if (31..104).contains(&fan) { fan } else { 0 });
            if same < FAN_MAXIMUM_STABLE || valid == [0; 3] {
                return Err(WriteError::IndirectReadbackUnobservable(format!(
                    "fan maxima {top:?} did not settle"
                )));
            }
            Ok(valid)
        });
        if let Err(error) = self.apply_mode_and_custom(&mut *io, &restore) {
            self.faulted.store(true, Ordering::Release);
            return Err(WriteError::RollbackFailed(error.to_string()));
        }
        measured
    }

    fn curve_rollback_or_fault(
        &self,
        io: &mut T,
        rollbacks: &[AcpiWriteRequest],
    ) -> Result<(), WriteError> {
        for request in rollbacks {
            let status = io
                .execute(request)
                .map_err(|error| WriteError::Io(error.to_string()))
                .and_then(|bytes| decode_write_status(&bytes));
            if status != Ok(1) {
                self.faulted.store(true, Ordering::Release);
                return Err(WriteError::RollbackFailed(format!("{status:?}")));
            }
        }
        Ok(())
    }

    /// `SetBatteryChargeLimit` 的 DEVS 写入。GA401QM 的 DSTS 读不回上限，所以用
    /// 充电状态做间接读回：写入前要求目标会改变充电状态，写后在观测超时内看到
    /// 预期状态才算成功；否则回滚到授权时的上限，回滚的 DEVS 状态不是 1 就锁定。
    /// 回滚只检查 DEVS 状态，不再等待充电状态，因为保持区间可能让它不可判定。
    pub fn set_battery_charge_limit(
        &self,
        requested: i32,
        observer: &mut dyn ChargeObserver,
    ) -> Result<WriteOutcome, WriteError> {
        if self.faulted.load(Ordering::Acquire) {
            return Err(WriteError::Faulted);
        }
        let _process_guard = process_write_lock()
            .lock()
            .map_err(|_: PoisonError<MutexGuard<'_, ()>>| WriteError::CoordinatorPoisoned)?;
        if self.authority.endpoint != WriteEndpoint::BatteryChargeLimit {
            return Err(WriteError::EndpointNotAllowed);
        }
        if !(BATTERY_LIMIT_MIN..=BATTERY_LIMIT_MAX).contains(&requested) {
            return Err(WriteError::UnsupportedRequestedValue(requested));
        }
        let previous = self.authority.observed_value;
        let before = observer.observe().map_err(WriteError::Io)?;
        let expected = charge_limit_observable(requested, before)?;

        let mut io = self.lock_io()?;
        let endpoint = self.authority.endpoint.device_id();
        let request = devs_scalar_request(endpoint, requested);
        validate_scalar_request(&request, endpoint, requested)?;
        let status = match io.execute(&request) {
            Ok(bytes) => match decode_write_status(&bytes) {
                Ok(status) => status,
                Err(error) => {
                    self.status_rollback_or_fault(&mut *io, endpoint, previous)?;
                    return Err(error);
                }
            },
            Err(error) => {
                self.status_rollback_or_fault(&mut *io, endpoint, previous)?;
                return Err(WriteError::Io(error.to_string()));
            }
        };
        if status != 1 {
            self.status_rollback_or_fault(&mut *io, endpoint, previous)?;
            return Err(WriteError::Rejected(status));
        }

        match observer.wait_for_charging(expected) {
            Ok(true) => Ok(WriteOutcome {
                endpoint: self.authority.endpoint,
                previous_value: previous,
                requested_value: requested,
                readback_value: requested,
                changed: true,
                rolled_back: false,
            }),
            _ => {
                self.status_rollback_or_fault(&mut *io, endpoint, previous)?;
                Err(WriteError::IndirectReadbackFailed { rolled_back: true })
            }
        }
    }

    fn status_rollback_or_fault(
        &self,
        io: &mut T,
        endpoint: DeviceId,
        previous: i32,
    ) -> Result<(), WriteError> {
        let result = (|| {
            let request = devs_scalar_request(endpoint, previous);
            validate_scalar_request(&request, endpoint, previous)?;
            let status = decode_write_status(
                &io.execute(&request)
                    .map_err(|error| WriteError::Io(error.to_string()))?,
            )?;
            if status != 1 {
                return Err(WriteError::Rejected(status));
            }
            Ok(())
        })();
        if let Err(error) = result {
            self.faulted.store(true, Ordering::Release);
            return Err(WriteError::RollbackFailed(error.to_string()));
        }
        Ok(())
    }

    fn lock_io(&self) -> Result<MutexGuard<'_, T>, WriteError> {
        self.io
            .lock()
            .map_err(|_: PoisonError<MutexGuard<'_, T>>| WriteError::CoordinatorPoisoned)
    }

    fn rollback_or_fault(
        &self,
        io: &mut T,
        endpoint: DeviceId,
        previous: i32,
    ) -> Result<(), WriteError> {
        if let Err(error) = rollback(io, endpoint, previous) {
            self.faulted.store(true, Ordering::Release);
            return Err(WriteError::RollbackFailed(error.to_string()));
        }
        Ok(())
    }
}

fn read_value<T: AcpiWriteIo>(io: &mut T, endpoint: DeviceId) -> Result<i32, WriteError> {
    let bytes = io
        .read_dsts(endpoint)
        .map_err(|error| WriteError::Io(error.to_string()))?;
    dsts_device_value(&bytes).map_err(|error| WriteError::Io(error.to_string()))
}

fn rollback<T: AcpiWriteIo>(
    io: &mut T,
    endpoint: DeviceId,
    previous: i32,
) -> Result<(), WriteError> {
    let request = devs_scalar_request(endpoint, previous);
    validate_scalar_request(&request, endpoint, previous)?;
    let status = decode_write_status(
        &io.execute(&request)
            .map_err(|error| WriteError::Io(error.to_string()))?,
    )?;
    if status != 1 {
        return Err(WriteError::Rejected(status));
    }
    let readback = read_value(io, endpoint)?;
    if readback != previous {
        return Err(WriteError::ReadbackMismatch {
            requested: previous,
            observed: readback,
            rolled_back: false,
        });
    }
    Ok(())
}

fn validate_scalar_request(
    request: &AcpiWriteRequest,
    endpoint: DeviceId,
    value: i32,
) -> Result<(), WriteError> {
    if request.method_id != DEVS_METHOD_ID
        || request.args.len() != 8
        || request.args[..4] != endpoint.raw().to_le_bytes()
        || request.args[4..] != (value as u32).to_le_bytes()
    {
        return Err(WriteError::RequestMismatch);
    }
    Ok(())
}

fn decode_write_status(bytes: &[u8]) -> Result<i32, WriteError> {
    if bytes.len() < 4 {
        return Err(WriteError::Io(format!(
            "write response is too short: need 4 bytes, got {}",
            bytes.len()
        )));
    }
    Ok(i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

#[cfg(test)]
mod performance_mode_indirect_tests {
    use super::*;

    const GA401QM: Firmware = Firmware {
        performance: true,
        vivo: false,
        charge_6080: false,
        apu_power: true,
        cpu_power: false,
        fast_power: false,
        total_range: (5, 150),
        cpu_range: (5, 100),
        fan_curve: true,
        mid_fan: false,
        extras: [None; Extra::COUNT],
        cross_load: (false, false),
    };

    const BARE: SavedSettings = SavedSettings {
        charge_limit: 100,
        mode: 0,
        curves: None,
        power_limit: None,
        mid_curve: None,
        extras: Extras([None; Extra::COUNT]),
        fan_scale: 100,
    };

    /// 每次 sleep 推进一个（风扇, 温度）样本，用完后停在最后一个。
    struct ModeIo {
        samples: Vec<(i32, i32)>,
        reads: usize,
        statuses: Vec<i32>,
        writes: Vec<i32>,
    }

    impl AcpiWriteIo for ModeIo {
        fn read_dsts(&mut self, device: DeviceId) -> Result<Vec<u8>, AcpiError> {
            let (fan, temp) = self.samples[self.reads.min(self.samples.len() - 1)];
            let value = if device == DeviceId::TEMP_CPU {
                self.reads += 1; // 协调器每个样本最后读温度
                temp
            } else {
                fan
            };
            let mut bytes = vec![0; 16];
            bytes[..4].copy_from_slice(&(value as u32).wrapping_add(0x1_0000).to_le_bytes());
            Ok(bytes)
        }

        fn execute(&mut self, request: &AcpiWriteRequest) -> Result<Vec<u8>, AcpiError> {
            // `SetFanRange` 只有两个字节的数据。
            let mut word = [0; 4];
            for (to, from) in word.iter_mut().zip(&request.args[4..]) {
                *to = *from;
            }
            self.writes.push(i32::from_le_bytes(word));
            let status = if self.statuses.is_empty() {
                1
            } else {
                self.statuses.remove(0)
            };
            Ok(status.to_le_bytes().to_vec())
        }
    }

    fn run(
        requested: i32,
        samples: Vec<(i32, i32)>,
        statuses: Vec<i32>,
    ) -> (Result<WriteOutcome, WriteError>, Vec<i32>) {
        run_with(requested, None, samples, statuses)
    }

    fn run_with(
        requested: i32,
        custom: Option<&FanCurvePair>,
        samples: Vec<(i32, i32)>,
        statuses: Vec<i32>,
    ) -> (Result<WriteOutcome, WriteError>, Vec<i32>) {
        let c = WriteCoordinator::new(
            WriteAuthority::authorize_performance_mode(
                "GA401QM",
                "GA401QM.416",
                ReadEvidence::performance_mode(0),
                true,
            )
            .unwrap(),
            ModeIo {
                samples,
                reads: 0,
                statuses,
                writes: vec![],
            },
        );
        let result = c.set_performance_mode_indirect(requested, custom, &mut || {});
        let writes = c.io.lock().unwrap().writes.clone();
        (result, writes)
    }

    fn settled(after: &[(i32, i32)]) -> Vec<(i32, i32)> {
        let mut samples = vec![(50, 73), (46, 74)];
        samples.extend([(43, 76); 6]);
        samples.extend(after);
        samples
    }

    #[test]
    fn tiers_and_stability() {
        assert_eq!(performance_tier(2), Some(0));
        assert_eq!(performance_tier(0), Some(1));
        assert_eq!(performance_tier(1), Some(2));
        assert_eq!(performance_tier(3), None);
        assert_eq!(stable_baseline(&[(43, 76); 5]), None);
        assert_eq!(stable_baseline(&[(43, 76); 6]), Some((43, 76)));
        let drifting: Vec<_> = (0..6).map(|i| (50 - i, 76)).collect();
        assert_eq!(stable_baseline(&drifting), None);
    }

    #[test]
    fn measured_turbo_and_silent_responses_confirm() {
        // GA401QM 实测：Balanced 43–44，Turbo 升到 54–59，Silent 降到 36。
        let (result, writes) = run(
            1,
            settled(&[(43, 76), (54, 76), (59, 76), (56, 76)]),
            vec![],
        );
        assert!(result.unwrap().changed);
        assert_eq!(writes, vec![1]);
        let (result, writes) = run(
            2,
            settled(&[(41, 77), (36, 77), (36, 77), (36, 77)]),
            vec![],
        );
        assert!(result.unwrap().changed);
        assert_eq!(writes, vec![2]);
    }

    #[test]
    fn a_custom_curve_is_replaced_before_the_baseline_and_restored_on_failure() {
        let curve = [30, 45, 55, 65, 75, 85, 92, 98, 0, 0, 0, 20, 38, 56, 74, 90];
        let first = i32::from_le_bytes([30, 45, 55, 65]);
        let silent = settled(&[(41, 77), (36, 77), (36, 77), (36, 77)]);
        let (result, writes) = run_with(2, Some(&[curve; 2]), silent, vec![]);
        assert!(result.unwrap().changed);
        assert_eq!(writes, vec![0, 2]);
        // 没有变化：先写回模式，再写回两条曲线。
        let (result, writes) = run_with(2, Some(&[curve; 2]), settled(&[(43, 76)]), vec![]);
        assert_eq!(
            result,
            Err(WriteError::IndirectReadbackFailed { rolled_back: true })
        );
        assert_eq!(writes, vec![0, 2, 0, first, first]);
        // 第一步就被拒绝时不切换模式。
        let (result, writes) = run_with(2, Some(&[curve; 2]), settled(&[]), vec![0]);
        assert_eq!(result, Err(WriteError::Rejected(0)));
        assert_eq!(writes, vec![0, first, first]);
        // 曲线写不回去就锁定。
        let statuses = vec![1, 1, 0];
        let (result, _) = run_with(2, Some(&[curve; 2]), settled(&[(43, 76)]), statuses);
        assert!(matches!(result, Err(WriteError::RollbackFailed(_))));
    }

    #[test]
    fn saved_settings_are_checked_first_and_fall_back_to_the_mode() {
        let curve = [30, 45, 55, 65, 75, 85, 92, 98, 0, 0, 0, 20, 38, 56, 74, 90];
        let first = i32::from_le_bytes([30, 45, 55, 65]);
        let saved = SavedSettings {
            charge_limit: 60,
            mode: 2,
            curves: Some([curve; 2]),
            power_limit: Some((25, 20)),
            ..BARE
        };
        let run = |saved: SavedSettings, statuses: Vec<i32>| {
            let authority =
                WriteAuthority::authorize_saved_settings("GA401QM", "GA401QM.416", GA401QM, true)
                    .unwrap();
            let c = WriteCoordinator::new(
                authority,
                ModeIo {
                    samples: vec![(0, 0)],
                    reads: 0,
                    statuses,
                    writes: vec![],
                },
            );
            let result = c.write_mode(&saved);
            let writes = c.io.lock().unwrap().writes.clone();
            (result, writes)
        };
        // 日常改动只写自己的部分。
        for (charge_only, expected) in [(true, vec![60]), (false, vec![2, first, first, 25, 20])] {
            let authority =
                WriteAuthority::authorize_saved_settings("GA401QM", "GA401QM.416", GA401QM, true)
                    .unwrap();
            let c = WriteCoordinator::new(
                authority,
                ModeIo {
                    samples: vec![(0, 0)],
                    reads: 0,
                    statuses: vec![],
                    writes: vec![],
                },
            );
            let write = if charge_only {
                c.write_charge_limit(&saved)
            } else {
                c.write_mode(&saved)
            };
            assert_eq!(write, Ok(()));
            assert_eq!(c.io.lock().unwrap().writes, expected);
        }
        assert_eq!(run(saved, vec![]), (Ok(()), vec![2, first, first, 25, 20]));
        let scaled = saved_requests(
            &SavedSettings {
                fan_scale: 50,
                ..saved
            },
            &GA401QM,
        )
        .unwrap();
        // 前 4 个字节是设备，再 4 个是长度，后面是温度和百分比。
        assert!(
            scaled.curves[0]
                .args
                .ends_with(&[0, 0, 0, 10, 19, 28, 37, 45])
        );
        let bare = SavedSettings {
            curves: None,
            power_limit: None,
            ..saved
        };
        assert_eq!(run(bare, vec![]), (Ok(()), vec![2]));
        // 任一个值超出范围就一条也不写。
        for bad in [
            SavedSettings {
                charge_limit: 20,
                ..saved
            },
            SavedSettings { mode: 5, ..saved },
            SavedSettings {
                power_limit: Some((25, 151)),
                ..saved
            },
        ] {
            let (result, writes) = run(bad, vec![]);
            assert!(matches!(
                result,
                Err(WriteError::UnsupportedRequestedValue(_))
            ));
            assert!(writes.is_empty());
        }
        // 曲线被拒绝：改写转速范围；范围也被拒绝才退回该模式的固件默认值。
        let range = i32::from_le_bytes([0, 229, 0, 0]);
        let (result, writes) = run(saved, vec![1, 1, 0]);
        assert_eq!(result, Ok(()));
        assert_eq!(writes, vec![2, first, first, range, range, 25, 20]);
        let (result, writes) = run(saved, vec![1, 0, 0]);
        assert_eq!(result, Err(WriteError::FanCurvesUnsupported));
        assert_eq!(writes, vec![2, first, range, 2]);
        // 功耗上限被拒绝同样退回。
        let (result, writes) = run(saved, vec![1, 1, 1, 0]);
        assert_eq!(result, Err(WriteError::Rejected(0)));
        assert_eq!(writes, vec![2, first, first, 25, 2]);
        let (result, _) = run(saved, vec![1, 0, 0, 0]);
        assert!(matches!(result, Err(WriteError::RollbackFailed(_))));
        assert_eq!(
            WriteAuthority::authorize_saved_settings("GA401QM", "GA401QM.416", GA401QM, false),
            Err(WriteError::ExplicitConsentRequired)
        );
        assert_eq!(
            WriteAuthority::authorize_saved_settings("unknown", "GA401QM.416", GA401QM, true),
            Err(WriteError::UnknownIdentity)
        );
    }

    #[test]
    fn each_model_uses_the_endpoints_its_firmware_reports() {
        let saved = SavedSettings {
            charge_limit: 70,
            mode: 1,
            curves: None,
            power_limit: Some((70, 45)),
            ..BARE
        };
        let run = |firmware: Firmware, statuses: Vec<i32>| {
            let c = WriteCoordinator::new(
                WriteAuthority::authorize_saved_settings("FA707", "FA707.300", firmware, true)
                    .unwrap(),
                RecordIo {
                    statuses,
                    writes: vec![],
                },
            );
            let result = c
                .write_charge_limit(&saved)
                .and_then(|()| c.write_mode(&saved));
            let writes = c.io.lock().unwrap().writes.clone();
            (result, writes)
        };
        let base = Firmware {
            charge_6080: true,
            ..GA401QM
        };
        let (charge, mode) = (
            (DeviceId::BATTERY_LIMIT, 70),
            (DeviceId::PERFORMANCE_MODE, 1),
        );
        let spl = (DeviceId::PPT_APU_SUSTAINED, 70);
        // fPPT 不低于另外两个值。
        let fast = Firmware {
            fast_power: true,
            ..base
        };
        assert_eq!(
            run(fast, vec![]),
            (
                Ok(()),
                vec![
                    charge,
                    mode,
                    spl,
                    (DeviceId::PPT_APU_SLOW, 45),
                    (DeviceId::PPT_APU_FAST, 70)
                ]
            )
        );
        // 全速模式只有 Vivobook 有，写到它自己的端点；没有这个编号的模式不写。
        let vivo = Firmware {
            performance: false,
            vivo: true,
            ..GA401QM
        };
        for (mode, wanted) in [
            (MODE_FULL_SPEED, Ok(())),
            (5, Err(WriteError::UnsupportedRequestedValue(5))),
        ] {
            let c = WriteCoordinator::new(
                WriteAuthority::authorize_saved_settings("K6602", "K6602.300", vivo, true).unwrap(),
                RecordIo {
                    statuses: vec![],
                    writes: vec![],
                },
            );
            assert_eq!(c.write_mode(&SavedSettings { mode, ..BARE }), wanted);
            let writes = c.io.lock().unwrap().writes.clone();
            let full = [(DeviceId::VIVOBOOK_MODE, MODE_FULL_SPEED)];
            assert_eq!(writes, if wanted.is_ok() { &full[..] } else { &[] });
        }
        // 全 AMD：第二个值是 CPU 上限。
        let all_amd = Firmware {
            cpu_power: true,
            fast_power: true,
            ..base
        };
        assert_eq!(
            run(all_amd, vec![]).1[2..],
            [spl, (DeviceId::PPT_APU_SLOW, 70), (DeviceId::PPT_CPU, 45)]
        );
        // Vivobook 的极速和静音编号相反；两个端点都没报告时依次尝试。
        let none = Firmware {
            performance: false,
            apu_power: false,
            ..base
        };
        let vivo = (DeviceId::VIVOBOOK_MODE, 2);
        assert_eq!(
            run(Firmware { vivo: true, ..none }, vec![]).1,
            [charge, vivo]
        );
        assert_eq!(run(none, vec![1, 0]).1, [charge, mode, vivo]);
        assert_eq!(run(none, vec![1, 0, 0]).0, Err(WriteError::Rejected(0)));
    }

    #[test]
    fn device_init_matches_the_source_request_and_ignores_the_response() {
        struct InitIo(Vec<AcpiWriteRequest>);
        impl AcpiWriteIo for InitIo {
            fn read_dsts(&mut self, _: DeviceId) -> Result<Vec<u8>, AcpiError> {
                unreachable!("initialisation reads nothing")
            }
            fn execute(&mut self, request: &AcpiWriteRequest) -> Result<Vec<u8>, AcpiError> {
                self.0.push(request.clone());
                Ok(vec![0; 16])
            }
        }
        let authority =
            WriteAuthority::authorize_saved_settings("K6602", "K6602.300", GA401QM, true).unwrap();
        let c = WriteCoordinator::new(authority, InitIo(vec![]));
        assert_eq!(c.init_device(), Ok(vec![0; 16]));
        let sent = &c.io.lock().unwrap().0;
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].envelope(), crate::device_init_request().input);
        let c = WriteCoordinator::new(
            WriteAuthority::authorize_fan_curves("GA401QM", "GA401QM.416", true).unwrap(),
            InitIo(vec![]),
        );
        assert_eq!(c.init_device(), Err(WriteError::EndpointNotAllowed));
        assert!(c.io.lock().unwrap().0.is_empty());
    }

    #[test]
    fn devs_test_sends_one_request_and_returns_any_status() {
        let coordinator = |statuses| {
            WriteCoordinator::new(
                WriteAuthority::authorize_saved_settings("GA401QM", "GA401QM.416", GA401QM, true)
                    .unwrap(),
                RecordIo {
                    statuses,
                    writes: vec![],
                },
            )
        };
        for status in [1, 0, -2] {
            let c = coordinator(vec![status]);
            assert_eq!(
                c.send_devs_test(DeviceId::FAN_HYSTERESIS, 0x303),
                Ok(status)
            );
            // 不重试，也不写回。
            assert_eq!(
                c.io.lock().unwrap().writes,
                [(DeviceId::FAN_HYSTERESIS, 0x303)]
            );
        }
        let c = coordinator(vec![]);
        c.faulted.store(true, Ordering::Release);
        assert_eq!(
            c.send_devs_test(DeviceId::FAN_HYSTERESIS, 0x303),
            Err(WriteError::Faulted)
        );
        assert!(c.io.lock().unwrap().writes.is_empty());
    }

    #[test]
    fn buttons_write_one_accepted_request_each() {
        use DeviceId as Id;
        let press = |button, statuses| {
            let c = WriteCoordinator::new(
                WriteAuthority::authorize_saved_settings("K6602", "K6602.300", GA401QM, true)
                    .unwrap(),
                RecordIo {
                    statuses,
                    writes: vec![],
                },
            );
            let result = c.press_button(button);
            let writes = c.io.lock().unwrap().writes.clone();
            (result, writes)
        };
        for (button, request) in [
            (Button::Airplane, (Id::UNIVERSAL_CONTROL, 0x88)),
            (Button::FnLock(1), (Id::FN_LOCK, 1)),
            (Button::Camera(5), (Id::CAMERA_SHUTTER, 5)),
            (Button::MicMuteLed(true), (Id::MIC_MUTE_LED, 1)),
            (Button::SoundMuteLed(false), (Id::SOUND_MUTE_LED, 0)),
            (
                Button::Setting(Id::SCREEN_OVERDRIVE, 1),
                (Id::SCREEN_OVERDRIVE, 1),
            ),
            (
                Button::Setting(Id::CORES_CPU, 0x806),
                (Id::CORES_CPU, 0x806),
            ),
            (Button::Setting(Id::APU_MEM, 0), (Id::APU_MEM, 0)),
        ] {
            assert_eq!(press(button, vec![]), (Ok(()), vec![request]));
        }
        for value in [2, 6] {
            let refused = Err(WriteError::UnsupportedRequestedValue(value));
            assert_eq!(press(Button::Camera(value), vec![]), (refused, vec![]));
        }
        // 没有性能核、不认识的指示灯值，以及不属于这一类的端点。
        for (device, value) in [
            (Id::CORES_CPU, 0x800),
            (Id::CORES_CPU, -1),
            (Id::STATUS_LED, 1),
            (Id::SCREEN_MINILED_2, 3),
            (Id::APU_MEM, 0x101),
            (Id::PPT_TOTAL, 50),
            (Id::PERFORMANCE_MODE, 0),
        ] {
            let refused = Err(WriteError::UnsupportedRequestedValue(value));
            assert_eq!(
                press(Button::Setting(device, value), vec![]),
                (refused, vec![])
            );
        }
        let (result, writes) = press(Button::FnLock(0), vec![0]);
        assert!(result.is_err() && writes == [(Id::FN_LOCK, 0)]);
    }

    #[test]
    fn mode_details_write_only_their_own_endpoints() {
        use DeviceId as Id;
        let coordinator = |firmware| {
            WriteCoordinator::new(
                WriteAuthority::authorize_saved_settings("GU605MV", "GU605MV.300", firmware, true)
                    .unwrap(),
                RecordIo {
                    statuses: vec![],
                    writes: vec![],
                },
            )
        };
        let c = coordinator(GA401QM);
        c.write_power_fix().unwrap();
        c.write_mode_reset(2).unwrap();
        c.write_status_mode(true).unwrap();
        let refused = Err(WriteError::UnsupportedRequestedValue(4));
        assert_eq!(c.write_mode_reset(MODE_MANUAL), refused);
        let writes = c.io.lock().unwrap().writes.clone();
        assert_eq!(
            writes[..3],
            [
                (Id::PPT_APU_SLOW, 80),
                (Id::PPT_APU_SUSTAINED, 80),
                (Id::PERFORMANCE_MODE, 2)
            ]
        );
        assert_eq!(writes[3..], [(Id::STATUS_MODE, 0x200)]);
        let c = coordinator(Firmware {
            apu_power: false,
            ..GA401QM
        });
        c.write_power_fix().unwrap();
        assert!(c.io.lock().unwrap().writes.is_empty());
    }

    #[test]
    fn extra_limits_and_the_middle_fan_are_written_only_where_supported() {
        use DeviceId as Id;
        let curve = [30, 45, 55, 65, 75, 85, 92, 98, 0, 0, 0, 20, 38, 56, 74, 90];
        let mut extras = Extras::default();
        for (extra, value) in [
            (Extra::GpuPower, 20),
            (Extra::GpuBoost, 15),
            (Extra::GpuTemperature, 99),
            (Extra::CrossLoad, 30),
            (Extra::FastPower, 90),
            (Extra::HysteresisUp, 2),
            (Extra::HysteresisDown, 4),
        ] {
            extras.0[extra as usize] = Some(value);
        }
        let mut firmware = Firmware {
            fast_power: true,
            mid_fan: true,
            cross_load: (false, true),
            ..GA401QM
        };
        for (extra, range) in [
            (Extra::GpuPower, (0, 75)),
            (Extra::GpuBoost, (5, 25)),
            (Extra::GpuTemperature, (75, 87)),
            (Extra::CrossLoad, (0, 40)),
            (Extra::FastPower, (5, 150)),
            (Extra::HysteresisUp, (1, 5)),
            (Extra::HysteresisDown, (1, 5)),
        ] {
            firmware.extras[extra as usize] = Some(range);
        }
        let saved = SavedSettings {
            curves: Some([curve; 2]),
            mid_curve: Some(curve),
            power_limit: Some((70, 80)),
            extras,
            ..BARE
        };
        let run = |firmware, statuses| {
            let c = WriteCoordinator::new(
                WriteAuthority::authorize_saved_settings("GU605", "GU605.300", firmware, true)
                    .unwrap(),
                RecordIo {
                    statuses,
                    writes: vec![],
                },
            );
            let result = [
                c.write_custom(&saved),
                c.write_extras(&extras, &Extra::GPU),
                c.write_extras(&extras, &Extra::CROSS),
                c.write_hysteresis(&extras),
            ];
            let writes = c.io.lock().unwrap().writes.clone();
            (result, writes)
        };
        let first = i32::from_le_bytes([30, 45, 55, 65]);
        let hysteresis = (Id::FAN_HYSTERESIS, i32::from_le_bytes([2, 4, 0, 0]));
        let custom = [
            (Id::CPU_FAN_CURVE, first),
            (Id::GPU_FAN_CURVE, first),
            (Id::MID_FAN_CURVE, first),
            hysteresis,
            (Id::PPT_APU_SUSTAINED, 70),
            (Id::PPT_APU_SLOW, 80),
            (Id::PPT_APU_FAST, 90),
        ];
        // 温度超出范围不写；Cross Loading 只写有的那个端点。
        let extra = [
            (Id::GPU_POWER, 20),
            (Id::PPT_GPU_BOOST, 15),
            (Id::PPT_TOTAL, 30),
            hysteresis,
        ];
        let (result, writes) = run(firmware, vec![]);
        assert_eq!(result, [Ok(()), Ok(()), Ok(()), Ok(())]);
        assert_eq!(writes, [&custom[..], &extra[..]].concat());
        // 中间风扇和迟滞被拒绝不影响其他；C0 返回 0 时再写一次。
        let (result, writes) = run(firmware, vec![1, 1, 0, 0, 1, 1, 1, 1, 0, 1]);
        assert_eq!(result, [Ok(()), Ok(()), Ok(()), Ok(())]);
        assert_eq!(writes[..7], custom);
        assert_eq!(writes[8..10], [(Id::PPT_GPU_BOOST, 15); 2]);
        // 固件没有的一项也不写。
        let (result, writes) = run(GA401QM, vec![]);
        assert_eq!(result[1..3], [Ok(()), Ok(())]);
        assert_eq!(result[3], Err(WriteError::RequestMismatch));
        assert_eq!(writes.len(), 4);
    }

    struct RecordIo {
        statuses: Vec<i32>,
        writes: Vec<(DeviceId, i32)>,
    }

    impl AcpiWriteIo for RecordIo {
        fn read_dsts(&mut self, _: DeviceId) -> Result<Vec<u8>, AcpiError> {
            unreachable!("saved settings are written without reading")
        }

        fn execute(&mut self, request: &AcpiWriteRequest) -> Result<Vec<u8>, AcpiError> {
            // 状态模式只有两个字节的数据。
            let mut args = request.args.clone();
            args.resize(args.len().max(8), 0);
            let word = |at: usize| args[at..at + 4].try_into().unwrap();
            self.writes.push((
                DeviceId::new(u32::from_le_bytes(word(0))),
                i32::from_le_bytes(word(4)),
            ));
            let status = if self.statuses.is_empty() {
                1
            } else {
                self.statuses.remove(0)
            };
            Ok(status.to_le_bytes().to_vec())
        }
    }

    #[test]
    fn fan_maximum_is_measured_and_settings_are_restored() {
        let measure = |fans: &[i32], statuses: Vec<i32>| {
            let authority =
                WriteAuthority::authorize_saved_settings("GA401QM", "GA401QM.416", GA401QM, true)
                    .unwrap();
            let c = WriteCoordinator::new(
                authority,
                ModeIo {
                    samples: fans.iter().map(|fan| (*fan, 0)).collect(),
                    reads: 0,
                    statuses,
                    writes: vec![],
                },
            );
            let saved = SavedSettings {
                charge_limit: 60,
                mode: 0,
                curves: None,
                power_limit: Some((25, 20)),
                ..BARE
            };
            let result = c.measure_fan_maximum(&saved, &mut || {});
            let writes = c.io.lock().unwrap().writes.clone();
            (result, writes)
        };
        let point = i32::from_le_bytes([20, 30, 40, 50]);
        let (result, writes) = measure(&[70], vec![]);
        assert_eq!(result, Ok([70, 70, 0]));
        assert_eq!(writes, vec![1, point, point, 0, 25, 20]);
        // 读数不合理或曲线被拒绝：没有结果，但设置都写回了。
        let (result, writes) = measure(&[12], vec![]);
        assert!(matches!(
            result,
            Err(WriteError::IndirectReadbackUnobservable(_))
        ));
        assert_eq!(writes, vec![1, point, point, 0, 25, 20]);
        let (result, writes) = measure(&[70], vec![1, 0, 0]);
        assert_eq!(result, Err(WriteError::Rejected(0)));
        assert_eq!(writes, vec![1, point, point, 0, 25, 20]);
        // 只有一个风扇：另一条曲线被拒绝，读数一直是 0。
        let (result, _) = measure(&[70], vec![1, 1, 0]);
        assert_eq!(result, Ok([70, 70, 0]));
        // 写不回去：锁定。
        let (result, _) = measure(&[70], vec![1, 1, 1, 0]);
        assert!(matches!(result, Err(WriteError::RollbackFailed(_))));
    }

    #[test]
    fn unchanged_or_opposite_fans_roll_back() {
        for after in [(43, 76), (36, 76)] {
            let (result, writes) = run(1, settled(&[after]), vec![]);
            assert_eq!(
                result,
                Err(WriteError::IndirectReadbackFailed { rolled_back: true })
            );
            assert_eq!(writes, vec![1, 0]);
        }
    }

    #[test]
    fn temperature_drift_does_not_confirm() {
        let (result, writes) = run(1, settled(&[(55, 85)]), vec![]);
        assert_eq!(
            result,
            Err(WriteError::IndirectReadbackFailed { rolled_back: true })
        );
        assert_eq!(writes, vec![1, 0]);
    }

    #[test]
    fn unsettled_same_tier_and_unsupported_write_nothing() {
        let unsettled = (0..60).map(|i| (40 + (i % 2) * 6, 76)).collect();
        let (result, writes) = run(1, unsettled, vec![]);
        assert!(matches!(
            result,
            Err(WriteError::IndirectReadbackUnobservable(_))
        ));
        assert!(writes.is_empty());
        let (result, writes) = run(0, settled(&[]), vec![]);
        assert!(matches!(
            result,
            Err(WriteError::IndirectReadbackUnobservable(_))
        ));
        assert!(writes.is_empty());
        let (result, writes) = run(3, settled(&[]), vec![]);
        assert_eq!(result, Err(WriteError::UnsupportedRequestedValue(3)));
        assert!(writes.is_empty());
    }

    #[test]
    fn failed_rollback_is_reported() {
        let (result, writes) = run(1, settled(&[]), vec![0, 0]);
        assert!(matches!(result, Err(WriteError::RollbackFailed(_))));
        assert_eq!(writes, vec![1, 0]);
    }
}

#[cfg(test)]
mod fan_curve_tests {
    use super::*;

    const KNOWN: FanCurvePair = [
        [30, 45, 55, 65, 75, 85, 92, 98, 0, 0, 0, 20, 38, 56, 74, 90],
        [30, 45, 55, 65, 75, 85, 92, 98, 0, 0, 0, 22, 40, 58, 76, 92],
    ];
    const TEST_80: FanCurvePair = [
        [
            30, 45, 55, 65, 75, 85, 92, 98, 80, 80, 80, 80, 80, 80, 80, 80,
        ],
        [
            30, 45, 55, 65, 75, 85, 92, 98, 80, 80, 80, 80, 80, 80, 80, 80,
        ],
    ];

    struct FanIo {
        temp: i32,
        fans: Vec<i32>,
        statuses: Vec<i32>,
        writes: Vec<(u32, u8)>,
    }

    fn dsts(value: i32) -> Vec<u8> {
        let mut bytes = vec![0; 16];
        bytes[..4].copy_from_slice(&(value as u32).wrapping_add(0x1_0000).to_le_bytes());
        bytes
    }

    impl AcpiWriteIo for FanIo {
        fn read_dsts(&mut self, device: DeviceId) -> Result<Vec<u8>, AcpiError> {
            if device == DeviceId::TEMP_CPU {
                return Ok(dsts(self.temp));
            }
            let value = if device == DeviceId::CPU_FAN && self.fans.len() > 1 {
                self.fans.remove(0)
            } else {
                self.fans[0]
            };
            Ok(dsts(value))
        }

        fn execute(&mut self, request: &AcpiWriteRequest) -> Result<Vec<u8>, AcpiError> {
            let device = u32::from_le_bytes(request.args[..4].try_into().unwrap());
            self.writes.push((device, request.args[4 + 8]));
            let status = if self.statuses.is_empty() {
                1
            } else {
                self.statuses.remove(0)
            };
            Ok(status.to_le_bytes().to_vec())
        }
    }

    fn coordinator(fans: Vec<i32>, statuses: Vec<i32>) -> WriteCoordinator<FanIo> {
        WriteCoordinator::new(
            WriteAuthority::authorize_fan_curves("GA401QM", "GA401QM.416", true).unwrap(),
            FanIo {
                temp: 53,
                fans,
                statuses,
                writes: vec![],
            },
        )
    }

    #[test]
    fn percent_lookup_and_direction() {
        assert_eq!(fan_percent_at(&KNOWN[0], 53), 0);
        assert_eq!(fan_percent_at(&KNOWN[0], 60), 20);
        assert_eq!(fan_percent_at(&KNOWN[0], 120), 90);
        assert_eq!(fan_curve_direction(&KNOWN, &TEST_80, 53), Some(true));
        assert_eq!(fan_curve_direction(&TEST_80, &KNOWN, 53), Some(false));
        assert_eq!(fan_curve_direction(&KNOWN, &KNOWN, 53), None);
    }

    #[test]
    fn rising_fans_confirm_both_curves() {
        let c = coordinator(vec![32, 36, 45, 52, 55, 55], vec![]);
        let outcome = c.set_fan_curves(&KNOWN, &TEST_80, &mut || {}).unwrap();
        assert!(outcome.changed);
        let writes = &c.io.lock().unwrap().writes;
        assert_eq!(writes.len(), 2);
        assert_eq!(writes[0].0, DeviceId::CPU_FAN_CURVE.raw());
        assert_eq!(writes[1].0, DeviceId::GPU_FAN_CURVE.raw());
    }

    #[test]
    fn flat_fans_write_back_known_curves() {
        let c = coordinator(vec![32], vec![]);
        assert_eq!(
            c.set_fan_curves(&KNOWN, &TEST_80, &mut || {}),
            Err(WriteError::IndirectReadbackFailed { rolled_back: true })
        );
        let writes = &c.io.lock().unwrap().writes;
        assert_eq!(writes.len(), 4);
        assert_eq!(writes[2].1, 0, "rollback writes the known CPU curve");
    }

    /// 只把 CPU 最高温度点调高 5 个百分点，53°C 时与 KNOWN 相同。
    fn small_edit() -> FanCurvePair {
        let mut curves = KNOWN;
        curves[0][15] = 95;
        curves
    }

    #[test]
    fn small_edit_is_confirmed_through_the_probe() {
        // CPU_FAN 取走队首，GPU_FAN 只看新的队首，所以每次读数是相邻两项的较大值：
        // 基线 32，三次 55；第二步基线 55，三次 32。
        let c = coordinator(vec![32, 32, 55, 55, 55, 32, 32, 32, 32], vec![]);
        let (result, now) = c.set_fan_curves_via_probe(&KNOWN, &small_edit(), &TEST_80, &mut || {});
        assert!(result.unwrap().changed);
        assert_eq!(now, Some(small_edit()));
        let writes = &c.io.lock().unwrap().writes;
        let first_percent: Vec<u8> = writes.iter().map(|w| w.1).collect();
        assert_eq!(first_percent, vec![80, 80, 0, 0]);
    }

    #[test]
    fn probe_failure_keeps_known_and_stuck_fans_keep_probe() {
        let c = coordinator(vec![32], vec![]);
        let (result, now) = c.set_fan_curves_via_probe(&KNOWN, &small_edit(), &TEST_80, &mut || {});
        assert_eq!(
            result,
            Err(WriteError::IndirectReadbackFailed { rolled_back: true })
        );
        assert_eq!(now, Some(KNOWN));

        let c = coordinator(vec![32, 32, 55, 55, 55], vec![]);
        let (result, now) = c.set_fan_curves_via_probe(&KNOWN, &small_edit(), &TEST_80, &mut || {});
        assert_eq!(
            result,
            Err(WriteError::IndirectReadbackFailed { rolled_back: true })
        );
        assert_eq!(now, Some(TEST_80));
        assert_eq!(c.io.lock().unwrap().writes.last().unwrap().1, 80);
    }

    #[test]
    fn failed_probe_rollback_reports_unknown_curves() {
        let c = coordinator(vec![32], vec![0, 0]);
        let (result, now) = c.set_fan_curves_via_probe(&KNOWN, &small_edit(), &TEST_80, &mut || {});
        assert!(matches!(result, Err(WriteError::RollbackFailed(_))));
        assert_eq!(now, None);
    }

    #[test]
    fn small_difference_writes_nothing() {
        let c = coordinator(vec![32], vec![]);
        assert!(matches!(
            c.set_fan_curves(&KNOWN, &KNOWN, &mut || {}),
            Err(WriteError::IndirectReadbackUnobservable(_))
        ));
        assert!(c.io.lock().unwrap().writes.is_empty());
    }

    #[test]
    fn rejected_gpu_curve_rolls_back_and_failed_rollback_faults() {
        let c = coordinator(vec![32], vec![1, 0, 0]);
        assert!(matches!(
            c.set_fan_curves(&KNOWN, &TEST_80, &mut || {}),
            Err(WriteError::RollbackFailed(_))
        ));
        assert_eq!(
            c.set_fan_curves(&KNOWN, &TEST_80, &mut || {}),
            Err(WriteError::Faulted)
        );
    }
}

#[cfg(test)]
mod charge_limit_tests {
    use super::*;

    struct StatusIo {
        statuses: Vec<i32>,
        writes: Vec<i32>,
    }

    impl AcpiWriteIo for StatusIo {
        fn read_dsts(&mut self, _device: DeviceId) -> Result<Vec<u8>, AcpiError> {
            Err(AcpiError::NotImplemented)
        }

        fn execute(&mut self, request: &AcpiWriteRequest) -> Result<Vec<u8>, AcpiError> {
            self.writes
                .push(i32::from_le_bytes(request.args[4..8].try_into().unwrap()));
            let status = if self.statuses.is_empty() {
                1
            } else {
                self.statuses.remove(0)
            };
            Ok(status.to_le_bytes().to_vec())
        }
    }

    struct Observer {
        now: ChargeObservation,
        confirms: bool,
        waited: Vec<bool>,
    }

    impl ChargeObserver for Observer {
        fn observe(&mut self) -> Result<ChargeObservation, String> {
            Ok(self.now)
        }

        fn wait_for_charging(&mut self, expected: bool) -> Result<bool, String> {
            self.waited.push(expected);
            Ok(self.confirms)
        }
    }

    const AC_96_IDLE: ChargeObservation = ChargeObservation {
        ac_online: true,
        percent: 96,
        charging: false,
    };

    fn coordinator(statuses: Vec<i32>) -> WriteCoordinator<StatusIo> {
        let authority =
            WriteAuthority::authorize_battery_charge_limit("GA401QM", "GA401QM.416", 60, true)
                .unwrap();
        WriteCoordinator::new(
            authority,
            StatusIo {
                statuses,
                writes: Vec::new(),
            },
        )
    }

    fn observer(confirms: bool) -> Observer {
        Observer {
            now: AC_96_IDLE,
            confirms,
            waited: Vec::new(),
        }
    }

    #[test]
    fn expected_charging_bands() {
        let at = |percent, ac_online| ChargeObservation {
            ac_online,
            percent,
            charging: false,
        };
        assert_eq!(expected_charging(100, at(96, true)), Some(true));
        assert_eq!(expected_charging(60, at(96, true)), Some(false));
        assert_eq!(expected_charging(60, at(60, true)), Some(false));
        assert_eq!(expected_charging(60, at(59, true)), None);
        assert_eq!(expected_charging(60, at(58, true)), Some(true));
        assert_eq!(expected_charging(100, at(96, false)), None);
    }

    #[test]
    fn authority_requires_consent_identity_and_range() {
        let auth = WriteAuthority::authorize_battery_charge_limit;
        assert_eq!(
            auth("GA401QM", "GA401QM.416", 60, false),
            Err(WriteError::ExplicitConsentRequired)
        );
        assert_eq!(
            auth("unknown", "GA401QM.416", 60, true),
            Err(WriteError::UnknownIdentity)
        );
        assert_eq!(
            auth("GA401QM", "GA401QM.416", 39, true),
            Err(WriteError::UnsupportedObservedValue(39))
        );
        assert!(auth("GA402XV", "GA402XV.310", 60, true).is_ok());
    }

    #[test]
    fn confirmed_write_does_not_roll_back() {
        let coordinator = coordinator(vec![1]);
        let mut observer = observer(true);
        let outcome = coordinator
            .set_battery_charge_limit(100, &mut observer)
            .unwrap();
        assert!(outcome.changed);
        assert_eq!(observer.waited, vec![true]);
        assert_eq!(coordinator.io.lock().unwrap().writes, vec![100]);
    }

    #[test]
    fn unobservable_target_is_refused_without_writing() {
        let coordinator = coordinator(vec![]);
        let mut observer = observer(true);
        assert!(matches!(
            coordinator.set_battery_charge_limit(80, &mut observer),
            Err(WriteError::IndirectReadbackUnobservable(_))
        ));
        assert!(coordinator.io.lock().unwrap().writes.is_empty());
    }

    #[test]
    fn unconfirmed_write_rolls_back_to_authorized_limit() {
        let coordinator = coordinator(vec![1, 1]);
        let mut observer = observer(false);
        assert_eq!(
            coordinator.set_battery_charge_limit(100, &mut observer),
            Err(WriteError::IndirectReadbackFailed { rolled_back: true })
        );
        assert_eq!(coordinator.io.lock().unwrap().writes, vec![100, 60]);
    }

    #[test]
    fn rejected_write_and_failed_rollback_fault_the_coordinator() {
        let coordinator = coordinator(vec![0, 0]);
        let mut observer = observer(true);
        assert!(matches!(
            coordinator.set_battery_charge_limit(100, &mut observer),
            Err(WriteError::RollbackFailed(_))
        ));
        assert_eq!(
            coordinator.set_battery_charge_limit(100, &mut observer),
            Err(WriteError::Faulted)
        );
    }

    #[test]
    fn wrong_endpoint_authority_is_refused() {
        let authority = WriteAuthority::authorize_gpu_eco(
            "GA401QM",
            "GA401QM.416",
            ReadEvidence::gpu_eco_rog(0),
            true,
        )
        .unwrap();
        let coordinator = WriteCoordinator::new(
            authority,
            StatusIo {
                statuses: vec![],
                writes: vec![],
            },
        );
        assert_eq!(
            coordinator.set_battery_charge_limit(100, &mut observer(true)),
            Err(WriteError::EndpointNotAllowed)
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct FakeIo {
        value: i32,
        forward_status: i32,
        rollback_status: i32,
        force_readback: Option<i32>,
        writes: Vec<(DeviceId, i32)>,
    }

    impl AcpiWriteIo for FakeIo {
        fn read_dsts(&mut self, device: DeviceId) -> Result<Vec<u8>, AcpiError> {
            let value = self.force_readback.unwrap_or(self.value);
            let raw = (value as u32).wrapping_add(0x1_0000).to_le_bytes();
            let mut bytes = vec![0; 16];
            bytes[..4].copy_from_slice(&raw);
            if ![
                DeviceId::GPU_ECO_ROG,
                DeviceId::PERFORMANCE_MODE,
                DeviceId::BOOT_SOUND,
                DeviceId::GPU_MUX_ROG,
                DeviceId::GPU_MUX_VIVO,
            ]
            .contains(&device)
            {
                return Err(AcpiError::NotImplemented);
            }
            Ok(bytes)
        }

        fn execute(&mut self, request: &AcpiWriteRequest) -> Result<Vec<u8>, AcpiError> {
            let device = DeviceId::new(u32::from_le_bytes(request.args[..4].try_into().unwrap()));
            let value = i32::from_le_bytes(request.args[4..8].try_into().unwrap());
            self.writes.push((device, value));
            let status = if value == 0 {
                self.rollback_status
            } else {
                self.forward_status
            };
            if status == 1 {
                self.value = value;
            }
            Ok(status.to_le_bytes().to_vec())
        }
    }

    fn authority(observed: i32) -> WriteAuthority {
        WriteAuthority::authorize_gpu_eco(
            "GA401QM",
            "GA401QM.416",
            ReadEvidence::gpu_eco_rog(observed),
            true,
        )
        .unwrap()
    }

    fn performance_authority(observed: i32) -> WriteAuthority {
        WriteAuthority::authorize_performance_mode(
            "GA401QM",
            "GA401QM.416",
            ReadEvidence::performance_mode(observed),
            true,
        )
        .unwrap()
    }

    #[test]
    fn authority_requires_consent_identity_and_supported_read_evidence() {
        assert_eq!(
            WriteAuthority::authorize_gpu_eco(
                "GA401QM",
                "GA401QM.416",
                ReadEvidence::gpu_eco_rog(0),
                false,
            ),
            Err(WriteError::ExplicitConsentRequired)
        );
        assert_eq!(
            WriteAuthority::authorize_gpu_eco(
                "unknown",
                "GA401QM.416",
                ReadEvidence::gpu_eco_rog(0),
                true,
            ),
            Err(WriteError::UnknownIdentity)
        );
        assert_eq!(
            WriteAuthority::authorize_gpu_eco(
                "GA401QM",
                "GA401QM.416",
                ReadEvidence::gpu_eco_rog(3),
                true,
            ),
            Err(WriteError::UnsupportedObservedValue(3))
        );
    }

    #[test]
    fn coordinator_skips_same_value_and_serializes_a_confirmed_change() {
        let io = FakeIo {
            value: 0,
            forward_status: 1,
            rollback_status: 1,
            ..Default::default()
        };
        let coordinator = WriteCoordinator::new(authority(0), io);
        let same = coordinator.set_gpu_eco(0).unwrap();
        assert!(!same.changed);
        let changed = coordinator.set_gpu_eco(1).unwrap();
        assert_eq!(changed.previous_value, 0);
        assert_eq!(changed.readback_value, 1);
        assert!(changed.changed);
    }

    fn mux(vivo: bool, observed: i32, io: FakeIo) -> WriteCoordinator<FakeIo> {
        let evidence = ReadEvidence::gpu_mux(vivo, observed);
        let authority = WriteAuthority::authorize_gpu_mux("GA402", "1", evidence, true).unwrap();
        WriteCoordinator::new(authority, io)
    }

    #[test]
    fn mux_takes_the_model_endpoint_and_may_read_the_old_value_until_restart() {
        for (vivo, device) in [
            (false, DeviceId::GPU_MUX_ROG),
            (true, DeviceId::GPU_MUX_VIVO),
        ] {
            let c = mux(
                vivo,
                1,
                FakeIo {
                    value: 1,
                    rollback_status: 1,
                    force_readback: Some(1),
                    ..Default::default()
                },
            );
            let outcome = c.set_gpu_mux(0).unwrap();
            assert!(outcome.changed);
            assert_eq!(outcome.readback_value, 1);
            assert_eq!(c.io.lock().unwrap().writes, [(device, 0)]);
        }
    }

    #[test]
    fn refused_mux_write_changes_nothing_and_does_not_lock() {
        let io = FakeIo {
            value: 1,
            ..Default::default()
        };
        let c = mux(false, 1, io);
        assert_eq!(c.set_gpu_mux(0), Err(WriteError::Rejected(0)));
        assert_eq!(c.io.lock().unwrap().writes, [(DeviceId::GPU_MUX_ROG, 0)]);
        assert_eq!(c.set_gpu_mux(1).map(|outcome| outcome.changed), Ok(false));
        assert_eq!(c.set_gpu_eco(1), Err(WriteError::EndpointNotAllowed));
    }

    #[test]
    fn mux_recovery_writes_again_and_reports_a_refusal() {
        let io = FakeIo {
            value: 1,
            forward_status: 1,
            force_readback: Some(1),
            ..Default::default()
        };
        let c = mux(false, 1, io);
        assert!(c.recover_gpu_mux().unwrap().changed);
        assert_eq!(c.io.lock().unwrap().writes, [(DeviceId::GPU_MUX_ROG, 1)]);
        let refused = FakeIo {
            value: 1,
            ..Default::default()
        };
        let c = mux(false, 1, refused);
        assert_eq!(c.recover_gpu_mux(), Err(WriteError::Rejected(0)));
    }

    #[test]
    fn mux_needs_consent_and_a_valid_reading() {
        let authorize = |observed, consent| {
            let evidence = ReadEvidence::gpu_mux(false, observed);
            WriteAuthority::authorize_gpu_mux("GA402", "1", evidence, consent)
        };
        assert_eq!(
            authorize(1, false),
            Err(WriteError::ExplicitConsentRequired)
        );
        assert_eq!(
            authorize(-1, true),
            Err(WriteError::UnsupportedObservedValue(-1))
        );
        let eco = ReadEvidence::gpu_eco_rog(1);
        assert_eq!(
            WriteAuthority::authorize_gpu_mux("GA402", "1", eco, true),
            Err(WriteError::EndpointNotAllowed)
        );
    }

    #[test]
    fn performance_mode_authority_and_readback_are_gated() {
        assert_eq!(
            WriteAuthority::authorize_performance_mode(
                "GA401QM",
                "GA401QM.416",
                ReadEvidence::performance_mode(5),
                true,
            ),
            Err(WriteError::UnsupportedObservedValue(5))
        );
        let io = FakeIo {
            value: 3,
            forward_status: 1,
            rollback_status: 1,
            ..Default::default()
        };
        let coordinator = WriteCoordinator::new(performance_authority(3), io);
        let outcome = coordinator.set_performance_mode(2).unwrap();
        assert_eq!(outcome.endpoint, WriteEndpoint::PerformanceMode);
        assert_eq!(outcome.previous_value, 3);
        assert_eq!(outcome.readback_value, 2);
    }

    #[test]
    fn boot_sound_writes_its_own_endpoint_and_reads_it_back() {
        let authority = WriteAuthority::authorize_boot_sound(
            "GA401QM",
            "GA401QM.416",
            ReadEvidence::boot_sound(1),
            true,
        )
        .unwrap();
        assert!(
            WriteAuthority::authorize_boot_sound(
                "GA401QM",
                "GA401QM.416",
                ReadEvidence::gpu_eco_rog(1),
                true,
            )
            .is_err()
        );
        let io = FakeIo {
            value: 1,
            forward_status: 1,
            rollback_status: 1,
            ..Default::default()
        };
        let coordinator = WriteCoordinator::new(authority, io);
        assert_eq!(
            coordinator.set_gpu_eco(0),
            Err(WriteError::EndpointNotAllowed)
        );
        let outcome = coordinator.set_boot_sound(false).unwrap();
        assert_eq!((outcome.previous_value, outcome.readback_value), (1, 0));
        assert_eq!(
            coordinator.lock_io().unwrap().writes,
            vec![(DeviceId::BOOT_SOUND, 0)]
        );
    }

    #[test]
    fn coordinator_rejects_stale_read_evidence_before_writing() {
        let io = FakeIo {
            value: 1,
            forward_status: 1,
            rollback_status: 1,
            ..Default::default()
        };
        let coordinator = WriteCoordinator::new(authority(0), io);
        assert_eq!(
            coordinator.set_gpu_eco(1),
            Err(WriteError::ReadEvidenceChanged {
                expected: 0,
                observed: 1,
            })
        );
    }

    #[test]
    fn coordinator_rolls_back_when_readback_does_not_confirm() {
        let io = FakeIo {
            value: 0,
            forward_status: 1,
            rollback_status: 1,
            force_readback: Some(0),
            ..Default::default()
        };
        let coordinator = WriteCoordinator::new(authority(0), io);
        assert_eq!(
            coordinator.set_gpu_eco(1),
            Err(WriteError::ReadbackMismatch {
                requested: 1,
                observed: 0,
                rolled_back: true,
            })
        );
    }

    #[test]
    fn rejected_write_attempts_rollback_to_the_observed_value() {
        let io = FakeIo {
            value: 0,
            forward_status: 0,
            rollback_status: 1,
            ..Default::default()
        };
        let coordinator = WriteCoordinator::new(authority(0), io);
        assert_eq!(coordinator.set_gpu_eco(1), Err(WriteError::Rejected(0)));
    }

    #[test]
    fn rollback_failure_faults_the_coordinator_and_blocks_follow_up_writes() {
        let io = FakeIo {
            value: 0,
            forward_status: 0,
            rollback_status: 0,
            ..Default::default()
        };
        let coordinator = WriteCoordinator::new(authority(0), io);
        assert!(matches!(
            coordinator.set_gpu_eco(1),
            Err(WriteError::RollbackFailed(_))
        ));
        assert_eq!(coordinator.set_gpu_eco(1), Err(WriteError::Faulted));
    }

    /// 模拟固件：满载功耗取自然功耗与上限的较小值；写性能模式清除上限。
    struct PowerIo {
        state: std::sync::Arc<Mutex<(f64, Vec<u32>)>>,
        ignore: Option<i32>,
        reject: Option<i32>,
    }

    impl AcpiWriteIo for PowerIo {
        fn read_dsts(&mut self, _: DeviceId) -> Result<Vec<u8>, AcpiError> {
            Err(AcpiError::NotImplemented)
        }

        fn execute(&mut self, request: &AcpiWriteRequest) -> Result<Vec<u8>, AcpiError> {
            let word = |at: usize| u32::from_le_bytes(request.args[at..at + 4].try_into().unwrap());
            let (device, value) = (DeviceId::new(word(0)), word(4) as i32);
            let mut state = self.state.lock().unwrap();
            state.1.push(device.raw());
            if self.reject == Some(value) {
                return Ok(0i32.to_le_bytes().to_vec());
            }
            if device == DeviceId::PERFORMANCE_MODE {
                state.0 = 1000.0;
            } else if device == DeviceId::PPT_APU_SLOW && self.ignore != Some(value) {
                state.0 = f64::from(value);
            }
            Ok(1i32.to_le_bytes().to_vec())
        }
    }

    const DEFAULT_POWER: PowerTarget = PowerTarget::ModeDefault {
        mode: 0,
        curves: [[
            30, 40, 50, 60, 70, 80, 90, 98, 5, 10, 20, 30, 40, 50, 60, 70,
        ]; 2],
    };

    fn run_power(
        known: PowerTarget,
        requested: PowerTarget,
        ignore: Option<i32>,
        reject: Option<i32>,
    ) -> (Result<PowerOutcome, WriteError>, f64, Vec<u32>, bool) {
        let limit = if let PowerTarget::Limit(watts) = known {
            f64::from(watts)
        } else {
            1000.0
        };
        let state = std::sync::Arc::new(Mutex::new((limit, Vec::new())));
        let io = PowerIo {
            state: state.clone(),
            ignore,
            reject,
        };
        let authority =
            WriteAuthority::authorize_power_limits("GA401QM", "GA401QM.416", true).unwrap();
        let coordinator = WriteCoordinator::new(authority, io);
        let result = coordinator.set_power_limits(known, requested, &mut || {
            Some(state.lock().unwrap().0.min(23.0))
        });
        let faulted = coordinator.faulted.load(Ordering::Acquire);
        let (limit, writes) = state.lock().unwrap().clone();
        (result, limit, writes, faulted)
    }

    #[test]
    fn power_limit_is_confirmed_through_the_probe() {
        let (result, limit, writes, _) =
            run_power(DEFAULT_POWER, PowerTarget::Limit(18), None, None);
        let outcome = result.unwrap();
        assert_eq!(
            (outcome.before, outcome.probed, outcome.after),
            (23., 10., 18.)
        );
        assert!(outcome.binding(18));
        assert_eq!(limit, 18.);
        assert_eq!(writes, [0x1200A3, 0x1200A0, 0x1200A3, 0x1200A0]);
        let (result, ..) = run_power(PowerTarget::Limit(15), PowerTarget::Limit(80), None, None);
        let outcome = result.unwrap();
        assert_eq!(outcome.after, 23.);
        assert!(!outcome.binding(80));
        let (result, limit, ..) = run_power(PowerTarget::Limit(15), DEFAULT_POWER, None, None);
        assert_eq!((result.unwrap().after, limit), (23., 1000.));
    }

    #[test]
    fn power_limit_failure_restores_the_known_state() {
        for (ignore, reject) in [(Some(10), None), (Some(18), None), (None, Some(18))] {
            let (result, limit, writes, faulted) =
                run_power(DEFAULT_POWER, PowerTarget::Limit(18), ignore, reject);
            assert!(result.is_err());
            assert_eq!((limit, faulted), (1000., false));
            assert_eq!(writes[writes.len() - 3..], [0x120075, 0x110024, 0x110025]);
        }
        let (result, .., faulted) =
            run_power(DEFAULT_POWER, PowerTarget::Limit(18), Some(18), Some(0));
        assert!(matches!(result, Err(WriteError::RollbackFailed(_))) && faulted);
    }

    #[test]
    fn power_limit_rejects_out_of_range_and_wrong_authority_without_writing() {
        for target in [14, 81] {
            let (result, _, writes, _) =
                run_power(DEFAULT_POWER, PowerTarget::Limit(target), None, None);
            assert_eq!(result, Err(WriteError::UnsupportedRequestedValue(target)));
            assert!(writes.is_empty());
        }
        assert_eq!(
            WriteAuthority::authorize_power_limits("unknown", "GA401QM.416", true),
            Err(WriteError::UnknownIdentity)
        );
        let coordinator = WriteCoordinator::new(performance_authority(0), FakeIo::default());
        assert_eq!(
            coordinator.set_power_limits(DEFAULT_POWER, PowerTarget::Limit(18), &mut || None),
            Err(WriteError::EndpointNotAllowed)
        );
    }
}
