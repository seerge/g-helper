//! Read-only boundary for the ASUS ATKACPI device.
//!
//! The application remains read-only in phase one. The separate `write` module
//! exposes a gated coordinator, and the Windows write handle is only created by
//! `open_write_coordinator` after its authority checks.

use serde::Serialize;
use std::collections::BTreeMap;
use thiserror::Error;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{WindowsAcpi, WindowsAcpiWriter, running_foreign_writer};
#[cfg(windows)]
mod wmi;
#[cfg(windows)]
pub use wmi::{WindowsWmi, WindowsWmiEvents, WmiEvent};

pub mod executor;
pub mod write;
pub use executor::{
    AcpiExecutor, AcpiExecutorError, AcpiListener, AcpiTransport, ScanReport,
    TufKeyboardPowerOptions,
};
pub use write::{
    AcpiKeyboard, AcpiWriteIo, BATTERY_LIMIT_MAX, BATTERY_LIMIT_MIN, ChargeObservation,
    ChargeObserver, FAN_POLL_MS, FanCurvePair, Firmware, MODE_POLL_MS, POWER_LIMIT_MAX,
    POWER_LIMIT_MIN, POWER_POLL_MS, PowerOutcome, PowerTarget, ReadEvidence, WriteAuthority,
    WriteCoordinator, WriteEndpoint, WriteError, WriteOutcome, charge_limit_observable,
    expected_charging, fan_curve_direction, performance_tier,
};

#[cfg(windows)]
pub fn open_write_coordinator(
    authority: WriteAuthority,
) -> Result<WriteCoordinator<WindowsAcpiWriter>, AcpiError> {
    let writer = WindowsAcpiWriter::open_write(&authority)?;
    Ok(WriteCoordinator::new(authority, writer))
}

/// The `DeviceSetWmi` fallback of `Program.Charge`: writes the battery charge
/// limit through WMI, and only while the ATKACPI driver cannot be opened. It
/// takes the same write lock as the driver path and refuses while another ASUS
/// control program runs. Returns the firmware status; 1 means accepted.
#[cfg(windows)]
pub fn set_battery_charge_limit_wmi(limit: i32) -> Result<i32, AcpiExecutorError> {
    let _lease = windows::exclusive_writer()?;
    if WindowsAcpi::open_read_only().is_ok() {
        return Err(AcpiExecutorError::InvalidInput(
            "the ATKACPI driver is available".to_owned(),
        ));
    }
    executor::WmiExecutor::new(WindowsWmi::connect()?).set_battery_charge_limit(limit)
}

/// The device path used by the ASUS System Control Interface driver.
pub const ATKACPI_PATH: &str = r"\\.\ATKACPI";

/// Constants copied from the upstream `AsusACPI.cs` request envelope.
pub const ACPI_CONTROL_CODE: u32 = 0x0022_240C;
pub const DSTS_METHOD_ID: u32 = 0x5354_5344;
pub const DEVS_METHOD_ID: u32 = 0x5356_4544;
pub const INIT_METHOD_ID: u32 = 0x5449_4E49;
pub const WDOG_METHOD_ID: u32 = 0x474F_4457;
pub const LISTENER_REGISTER_CODE: u32 = 0x0022_2400;
pub const LISTENER_POLL_CODE: u32 = 0x0022_2408;
pub const DSTS_OUTPUT_SIZE: usize = 16;
pub const WMI_EVENT_QUERY: &str = "SELECT * FROM AsusAtkWmiEvent";

/// Device identifiers copied from the upstream source for documentation and
/// future read-only probing. They are not write authorization.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize)]
pub struct DeviceId(u32);

impl DeviceId {
    pub const UNIVERSAL_CONTROL: Self = Self(0x0010_0021);
    pub const CHARGER_MODE: Self = Self(0x0012_006C);
    pub const BATTERY_LIMIT: Self = Self(0x0012_0057);
    pub const BATTERY_DISCHARGE: Self = Self(0x0012_005A);
    pub const PERFORMANCE_MODE: Self = Self(0x0012_0075);
    pub const GPU_DISPLAY_CONNECT: Self = Self(0x0009_0030);
    pub const SCREEN_OVERDRIVE: Self = Self(0x0005_0019);
    pub const SCREEN_OVERDRIVE_SUPPORT: Self = Self(0x0005_0020);
    pub const SCREEN_MINILED_1: Self = Self(0x0005_001E);
    pub const SCREEN_MINILED_2: Self = Self(0x0005_002E);
    pub const SCREEN_FHD: Self = Self(0x0005_001C);
    pub const SCREEN_HDR_CONTROL: Self = Self(0x0005_0071);
    pub const SCREEN_OPTIMAL_BRIGHTNESS: Self = Self(0x0005_002A);
    pub const CORES_CPU: Self = Self(0x0012_00D2);
    pub const CORES_MAX: Self = Self(0x0012_00D3);
    pub const CORES_MIN: Self = Self(0x0012_00D4);
    pub const CPU_FAN: Self = Self(0x0011_0013);
    pub const GPU_FAN: Self = Self(0x0011_0014);
    pub const MID_FAN: Self = Self(0x0011_0031);
    pub const CPU_FAN_CURVE: Self = Self(0x0011_0024);
    pub const GPU_FAN_CURVE: Self = Self(0x0011_0025);
    pub const MID_FAN_CURVE: Self = Self(0x0011_0032);
    pub const CPU_FAN_SET: Self = Self(0x0011_0022);
    pub const GPU_FAN_SET: Self = Self(0x0011_0023);
    pub const CPU_FAN_FLOOR: Self = Self(0x0011_0026);
    pub const GPU_FAN_FLOOR: Self = Self(0x0011_0027);
    pub const MID_FAN_FLOOR: Self = Self(0x0011_0033);
    pub const FAN_HYSTERESIS: Self = Self(0x0011_0034);
    pub const GPU_ECO_ROG: Self = Self(0x0009_0020);
    pub const GPU_ECO_VIVO: Self = Self(0x0009_0120);
    pub const GPU_XG_CONNECTED: Self = Self(0x0009_0018);
    pub const GPU_XG: Self = Self(0x0009_0019);
    pub const GPU_MUX_ROG: Self = Self(0x0009_0016);
    pub const GPU_MUX_VIVO: Self = Self(0x0009_0026);
    pub const STATUS_MODE: Self = Self(0x0009_0031);
    pub const POWER_SAVING_MODE: Self = Self(0x0009_0032);
    pub const VIVOBOOK_MODE: Self = Self(0x0011_0019);
    pub const TEMP_CPU: Self = Self(0x0012_0094);
    pub const TEMP_GPU: Self = Self(0x0012_0097);
    pub const GPU_POWER: Self = Self(0x0012_0098);
    pub const GPU_BASE: Self = Self(0x0012_0099);
    pub const PPT_TOTAL: Self = Self(0x0012_009A);
    pub const PPT_GPU_CPU: Self = Self(0x0012_009C);
    pub const PPT_TEMP: Self = Self(0x0012_009E);
    pub const PPT_CROSS: Self = Self(0x0012_009F);
    pub const PPT_APU_SLOW: Self = Self(0x0012_00A0);
    pub const PPT_EDC: Self = Self(0x0012_00A1);
    pub const PPT_TDC: Self = Self(0x0012_00A2);
    pub const PPT_APU_SUSTAINED: Self = Self(0x0012_00A3);
    pub const PPT_CPU: Self = Self(0x0012_00B0);
    pub const PPT_TOTAL_SLOW: Self = Self(0x0012_00B1);
    pub const PPT_GPU_BOOST: Self = Self(0x0012_00C0);
    pub const PPT_APU_FAST: Self = Self(0x0012_00C1);
    pub const PPT_GPU_TEMP: Self = Self(0x0012_00C2);
    pub const APU_MEM: Self = Self(0x0006_00C1);
    pub const VRAM_MEM: Self = Self(0x0006_00C4);
    pub const TUF_KB_BRIGHTNESS: Self = Self(0x0005_0021);
    pub const TUF_KB: Self = Self(0x0010_0056);
    pub const TUF_KB2: Self = Self(0x0010_005A);
    pub const TUF_KB_STATE: Self = Self(0x0010_0057);
    pub const KBD_BACKLIGHT_OOBE: Self = Self(0x0005_002F);
    pub const MIC_MUTE_LED: Self = Self(0x0004_0017);
    pub const SOUND_MUTE_LED: Self = Self(0x0004_001C);
    pub const SLATE_MODE: Self = Self(0x0012_0063);
    pub const TABLET_STATE: Self = Self(0x0006_0077);
    pub const TENT_STATE: Self = Self(0x0006_0062);
    pub const FN_LOCK: Self = Self(0x0010_0023);
    pub const SCREENPAD_TOGGLE: Self = Self(0x0005_0031);
    pub const SCREENPAD_BRIGHTNESS: Self = Self(0x0005_0032);
    pub const CAMERA_SHUTTER: Self = Self(0x0006_0078);
    pub const CAMERA_LED: Self = Self(0x0006_0079);
    pub const STATUS_LED: Self = Self(0x0006_00C2);
    pub const BOOT_SOUND: Self = Self(0x0013_0022);
    pub const SCREEN_INIT: Self = Self(0x0005_0011);

    pub const fn new(raw: u32) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u32 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize)]
pub enum FanDevice {
    Cpu,
    Gpu,
    Mid,
}

impl FanDevice {
    pub const fn curve_device(self) -> DeviceId {
        match self {
            Self::Cpu => DeviceId::CPU_FAN_CURVE,
            Self::Gpu => DeviceId::GPU_FAN_CURVE,
            Self::Mid => DeviceId::MID_FAN_CURVE,
        }
    }

    pub const fn floor_device(self) -> DeviceId {
        match self {
            Self::Cpu => DeviceId::CPU_FAN_FLOOR,
            Self::Gpu => DeviceId::GPU_FAN_FLOOR,
            Self::Mid => DeviceId::MID_FAN_FLOOR,
        }
    }
}

/// Port of `GetFanCurve`: ASUS exposes modes 1 and 2 in the opposite order.
pub const fn fan_curve_status_for_mode(mode: u32) -> u32 {
    match mode {
        1 => 2,
        2 => 1,
        _ => 0,
    }
}

/// Port of upstream `IsEmptyCurve`.
pub fn is_empty_fan_curve(curve: &[u8]) -> bool {
    curve.iter().all(|point| *point == 0)
}

/// Port of upstream `IsInvalidCurve`.
pub fn is_invalid_fan_curve(curve: &[u8]) -> bool {
    curve.len() != 16 || is_empty_fan_curve(curve)
}

/// Port of upstream `FixFanCurve`. `clamp_fan_dots` is the source
/// `AppConfig.IsClampFanDots()` branch supplied by the caller.
pub fn fix_fan_curve(curve: &mut [u8], clamp_fan_dots: bool) -> Result<(), FanCurveError> {
    if curve.len() != 16 {
        return Err(FanCurveError::IncorrectLength(curve.len()));
    }

    let mut points = BTreeMap::new();
    let mut old = 0u8;
    for index in 0..8 {
        if curve[index] <= old {
            curve[index] = old.saturating_add(6).min(100);
        }
        points.insert(curve[index], curve[index + 8]);
        old = curve[index];
    }

    let mut fixed = BTreeMap::new();
    let mut fix = false;
    for (count, (&x, &y)) in points.iter().enumerate() {
        if count == 0 && x >= 40 {
            fix = true;
            fixed.insert(30, 0);
        }
        if count != 3 || !fix {
            fixed.insert(x, y);
        }
    }

    for (count, (&x, &y)) in fixed.iter().enumerate() {
        let x = if clamp_fan_dots {
            let min_x = 30 + count * 10;
            let max_x = min_x + 10;
            x.clamp(min_x as u8, max_x as u8)
        } else {
            x
        };
        curve[count] = x;
        curve[count + 8] = y;
    }

    Ok(())
}

#[derive(Clone, Debug, Eq, Error, PartialEq)]
pub enum DstsDecodeError {
    #[error("DSTS buffer is too short: need {needed} bytes, got {actual}")]
    BufferTooShort { needed: usize, actual: usize },
}

#[derive(Clone, Debug, Eq, Error, PartialEq)]
pub enum FanCurveError {
    #[error("fan curve must contain exactly 16 bytes, got {0}")]
    IncorrectLength(usize),
    #[error("fan curve cannot contain only zero bytes")]
    Empty,
}

/// A serialized `DEVS` request. This is only a dry-run representation: the
/// phase-one backend has no method that submits it to hardware.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct AcpiWriteRequest {
    pub method_id: u32,
    pub args: Vec<u8>,
}

impl AcpiWriteRequest {
    /// Build the same method envelope used by the upstream `CallMethod`.
    pub fn envelope(&self) -> Vec<u8> {
        let mut envelope = vec![0u8; 8 + self.args.len()];
        envelope[..4].copy_from_slice(&self.method_id.to_le_bytes());
        envelope[4..8].copy_from_slice(&(self.args.len() as u32).to_le_bytes());
        envelope[8..].copy_from_slice(&self.args);
        envelope
    }
}

/// A dry-run representation of one `DeviceIoControl` call. It does not hold a
/// Windows handle and cannot execute by itself.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct AcpiControlRequest {
    pub control_code: u32,
    pub input: Vec<u8>,
    pub output_size: usize,
}

pub fn call_method_request(method_id: u32, args: &[u8]) -> AcpiControlRequest {
    AcpiControlRequest {
        control_code: ACPI_CONTROL_CODE,
        input: AcpiWriteRequest {
            method_id,
            args: args.to_vec(),
        }
        .envelope(),
        output_size: DSTS_OUTPUT_SIZE,
    }
}

/// Build the large DSTS request used by the upstream `DeviceGetLarge` helper.
/// The executor keeps this separate from the fixed 16-byte read path because
/// VRAM and scan responses use a larger output buffer.
pub fn device_get_large_request(
    device: DeviceId,
    extra_input_len: usize,
    output_size: usize,
) -> AcpiControlRequest {
    let args_len = 4 + extra_input_len;
    let mut args = vec![0u8; args_len];
    args[..4].copy_from_slice(&device.raw().to_le_bytes());
    AcpiControlRequest {
        control_code: ACPI_CONTROL_CODE,
        input: AcpiWriteRequest {
            method_id: DSTS_METHOD_ID,
            args,
        }
        .envelope(),
        output_size,
    }
}

pub fn device_init_request() -> AcpiControlRequest {
    call_method_request(INIT_METHOD_ID, &[0; 8])
}

pub fn device_watchdog_request() -> AcpiControlRequest {
    call_method_request(WDOG_METHOD_ID, &[0; 8])
}

/// Port of the listener's registration call. The source stores the low 16
/// bits of the Windows event handle in the first two bytes of an 8-byte input.
pub fn listener_register_request(event_handle_low16: u16) -> AcpiControlRequest {
    let mut input = [0u8; 8];
    input[..2].copy_from_slice(&event_handle_low16.to_le_bytes());
    AcpiControlRequest {
        control_code: LISTENER_REGISTER_CODE,
        input: input.to_vec(),
        output_size: DSTS_OUTPUT_SIZE,
    }
}

pub fn listener_poll_request() -> AcpiControlRequest {
    AcpiControlRequest {
        control_code: LISTENER_POLL_CODE,
        input: Vec::new(),
        output_size: DSTS_OUTPUT_SIZE,
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub enum ScanHit {
    Scalar { device_id: u32, value: i32 },
    Buffer { device_id: u32, bytes: Vec<u8> },
}

/// Port of `ScanRange`'s ID enumeration. It is separate from any I/O so a
/// caller cannot accidentally perform the 5,888-device scan.
pub fn scan_range_ids() -> impl Iterator<Item = u32> {
    (0u32..=0x0016_0000)
        .step_by(0x1_0000)
        .flat_map(|base| (0u32..=0xFF).map(move |offset| base + offset))
}

/// Classify one large DSTS response the same way `ScanRange` formats it.
pub fn classify_scan_buffer(
    device_id: u32,
    bytes: &[u8],
) -> Result<Option<ScanHit>, DstsDecodeError> {
    if bytes.len() < 4 {
        return Err(DstsDecodeError::BufferTooShort {
            needed: 4,
            actual: bytes.len(),
        });
    }
    let head = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    let has_extra = bytes[4..].iter().any(|byte| *byte != 0);
    if head == 0 && !has_extra {
        return Ok(None);
    }
    if has_extra || head & 0x1_0000 == 0 {
        return Ok(Some(ScanHit::Buffer {
            device_id,
            bytes: bytes.to_vec(),
        }));
    }
    Ok(Some(ScanHit::Scalar {
        device_id,
        value: head.wrapping_sub(0x1_0000) as i32,
    }))
}

impl FanDevice {
    pub const fn set_device(self) -> DeviceId {
        match self {
            Self::Gpu => DeviceId::GPU_FAN_SET,
            Self::Cpu | Self::Mid => DeviceId::CPU_FAN_SET,
        }
    }
}

/// Build the upstream `SetFanRange` payload without submitting it.
pub fn fan_range_request(fan: FanDevice, curve: &[u8]) -> Result<AcpiWriteRequest, FanCurveError> {
    if curve.len() != 16 {
        return Err(FanCurveError::IncorrectLength(curve.len()));
    }
    if is_empty_fan_curve(curve) {
        return Err(FanCurveError::Empty);
    }

    let range = [
        (u16::from(curve[8]) * 255 / 100) as u8,
        (u16::from(curve[15]) * 255 / 100) as u8,
    ];
    Ok(devs_buffer_request(fan.set_device(), &range))
}

/// Build the upstream `SetFanCurve` payload without submitting it. Only the
/// eight fan-percentage bytes are clamped and scaled, matching the C# loop.
pub fn fan_curve_request(
    fan: FanDevice,
    curve: &[u8],
    fan_scale: u32,
) -> Result<AcpiWriteRequest, FanCurveError> {
    fan_curve_request_signed(fan, curve, fan_scale as i32)
}

/// AppConfig.Get returns a signed Int32, including explicitly negative values.
pub fn fan_curve_request_signed(
    fan: FanDevice,
    curve: &[u8],
    fan_scale: i32,
) -> Result<AcpiWriteRequest, FanCurveError> {
    if curve.len() != 16 {
        return Err(FanCurveError::IncorrectLength(curve.len()));
    }
    if is_empty_fan_curve(curve) {
        return Err(FanCurveError::Empty);
    }

    let mut scaled = curve.to_vec();
    for point in &mut scaled[8..] {
        *point = (i32::from((*point).min(100)).wrapping_mul(fan_scale) / 100) as u8;
    }
    Ok(devs_buffer_request(fan.curve_device(), &scaled))
}

/// Build the upstream `SetFanHysteresis` payload.
pub fn fan_hysteresis_request(up: u8, down: u8, has_mid_fan: bool) -> AcpiWriteRequest {
    let mut payload = [0u8; 16];
    let slots = if has_mid_fan { 3 } else { 2 };
    for slot in 0..slots {
        payload[slot * 4] = up;
        payload[slot * 4 + 1] = down;
    }
    devs_buffer_request(DeviceId::FAN_HYSTERESIS, &payload)
}

pub const APU_MEMORY_ENUM: [i32; 9] = [0, 2, 3, 4, 5, 7, 8, 9, 6];

/// Build the source `SetAPUMem` scalar. Invalid menu indices are rejected
/// before a request exists.
pub fn apu_memory_request(memory_index: usize) -> Option<AcpiWriteRequest> {
    let value = *APU_MEMORY_ENUM.get(memory_index)?;
    let status = if memory_index == 0 { 0 } else { 0x100 | value };
    Some(devs_scalar_request(DeviceId::APU_MEM, status))
}

pub fn vram_memory_request(value: i32) -> AcpiWriteRequest {
    devs_scalar_request(DeviceId::VRAM_MEM, value)
}

pub fn universal_control_request(status: i32) -> AcpiWriteRequest {
    devs_scalar_request(DeviceId::UNIVERSAL_CONTROL, status)
}

pub fn mute_led_request(muted: bool) -> AcpiWriteRequest {
    devs_scalar_request(DeviceId::SOUND_MUTE_LED, i32::from(muted))
}

pub fn mic_mute_led_request(muted: bool) -> AcpiWriteRequest {
    devs_scalar_request(DeviceId::MIC_MUTE_LED, i32::from(muted))
}

pub fn status_led_request(enabled: bool) -> AcpiWriteRequest {
    devs_scalar_request(DeviceId::STATUS_LED, if enabled { 7 } else { 0 })
}

pub fn boot_sound_request(enabled: bool) -> AcpiWriteRequest {
    devs_scalar_request(DeviceId::BOOT_SOUND, i32::from(enabled))
}

/// Port of `BatteryControl.SetBatteryChargeLimit`'s validation and the
/// 60/80/100 percent firmware quantization branch.
pub fn normalize_battery_charge_limit(
    set_limit: i32,
    configured_limit: i32,
    charge_limit_6080: bool,
) -> Option<i32> {
    let mut limit = if set_limit < 0 {
        configured_limit
    } else {
        set_limit
    };
    if !(40..=100).contains(&limit) {
        return None;
    }
    if charge_limit_6080 {
        if limit > 85 {
            limit = 100;
        } else {
            limit = limit.clamp(60, 80);
        }
    }
    Some(limit)
}

pub fn battery_charge_limit_request(
    set_limit: i32,
    configured_limit: i32,
    charge_limit_6080: bool,
) -> Option<AcpiWriteRequest> {
    Some(devs_scalar_request(
        DeviceId::BATTERY_LIMIT,
        normalize_battery_charge_limit(set_limit, configured_limit, charge_limit_6080)?,
    ))
}

pub fn screen_overdrive_request(
    supported: bool,
    current: i32,
    desired: i32,
    no_overdrive: bool,
) -> Option<AcpiWriteRequest> {
    if !supported || desired < 0 {
        return None;
    }
    let desired = if no_overdrive { 0 } else { desired };
    (desired != current).then(|| devs_scalar_request(DeviceId::SCREEN_OVERDRIVE, desired))
}

pub fn miniled_request(supports_primary: bool, value: i32) -> Option<AcpiWriteRequest> {
    if value < 0 {
        return None;
    }
    let endpoint = if supports_primary {
        DeviceId::SCREEN_MINILED_1
    } else {
        DeviceId::SCREEN_MINILED_2
    };
    Some(devs_scalar_request(endpoint, value))
}

pub fn optimal_brightness_request(status: i32, online: bool) -> Option<AcpiWriteRequest> {
    if status < 0 {
        return None;
    }
    let status = if status == 2 {
        if online { 0 } else { 1 }
    } else {
        status
    };
    Some(devs_scalar_request(
        DeviceId::SCREEN_OPTIMAL_BRIGHTNESS,
        status,
    ))
}

pub fn toggle_fhd_request(current: i32) -> AcpiWriteRequest {
    devs_scalar_request(DeviceId::SCREEN_FHD, if current == 1 { 0 } else { 1 })
}

pub fn hdr_control_request(status: i32) -> Option<AcpiWriteRequest> {
    (status >= 0).then(|| devs_scalar_request(DeviceId::SCREEN_HDR_CONTROL, status))
}

/// Return the source `ToogleMiniled` target. The caller can then present the
/// localized label and build `miniled_request` with the selected endpoint.
pub fn miniled_toggle_target(miniled1: i32, miniled2: i32) -> Option<i32> {
    if miniled1 >= 0 {
        Some(if miniled1 == 1 { 0 } else { 1 })
    } else {
        Some(match miniled2 {
            1 => 2,
            2 => 0,
            _ => 1,
        })
    }
}

/// Build the source `SetCores` scalar. The source accepts E-cores 0..=16 and
/// P-cores 1..=16.
pub fn cores_request(e_cores: i32, p_cores: i32) -> Option<AcpiWriteRequest> {
    if !(0..=16).contains(&e_cores) || !(1..=16).contains(&p_cores) {
        return None;
    }
    Some(devs_scalar_request(
        DeviceId::CORES_CPU,
        (e_cores << 8) | p_cores,
    ))
}

pub fn tuf_keyboard_brightness_request(brightness: i32) -> AcpiWriteRequest {
    let param = 0x80 | (brightness & 0x7F);
    devs_scalar_request(DeviceId::TUF_KB_BRIGHTNESS, param)
}

/// The six-byte source payload is `[opcode, mode, r, g, b, speed]`.
pub fn tuf_keyboard_rgb_requests(mode: u8, color: [u8; 3], speed: u8) -> Vec<AcpiWriteRequest> {
    let mut setting = [0xB4, mode, color[0], color[1], color[2], speed];
    let primary = devs_buffer_request(DeviceId::TUF_KB, &setting);
    setting[0] = 0xB3;
    let fallback_b3 = devs_buffer_request(DeviceId::TUF_KB2, &setting);
    setting[0] = 0xB4;
    let fallback_b4 = devs_buffer_request(DeviceId::TUF_KB2, &setting);
    vec![primary, fallback_b3, fallback_b4]
}

pub const WMI_KEYBOARD_POWER_BOOT: i32 = 0x03 << 16;
pub const WMI_KEYBOARD_POWER_AWAKE: i32 = 0x0C << 16;
pub const WMI_KEYBOARD_POWER_SLEEP: i32 = 0x30 << 16;
pub const WMI_KEYBOARD_POWER_SHUTDOWN: i32 = 0xC0 << 16;

/// Build the source keyboard power state. The fallback request is included
/// because C# retries without the backlight-save bit when the first call is 0.
pub fn tuf_keyboard_power_requests(
    awake: bool,
    boot: bool,
    sleep: bool,
    shutdown: bool,
    save_backlight: bool,
) -> Vec<AcpiWriteRequest> {
    tuf_keyboard_power_requests_with_oobe(
        awake,
        boot,
        sleep,
        shutdown,
        save_backlight,
        false,
        false,
    )
}

/// Variant that includes the source Vivo/Zen Pro OOBE follow-up when both
/// source predicates are true.
pub fn tuf_keyboard_power_requests_with_oobe(
    awake: bool,
    boot: bool,
    sleep: bool,
    shutdown: bool,
    save_backlight: bool,
    vivo_zen_pro: bool,
    oobe_supported: bool,
) -> Vec<AcpiWriteRequest> {
    let mut state = 0xBD;
    if boot {
        state |= WMI_KEYBOARD_POWER_BOOT;
    }
    if awake {
        state |= WMI_KEYBOARD_POWER_AWAKE;
    }
    if sleep {
        state |= WMI_KEYBOARD_POWER_SLEEP;
    }
    if shutdown {
        state |= WMI_KEYBOARD_POWER_SHUTDOWN;
    }
    if save_backlight {
        state |= 0x100;
    }
    let mut requests = vec![
        devs_scalar_request(DeviceId::TUF_KB_STATE, state),
        devs_scalar_request(DeviceId::TUF_KB_STATE, state & !0x100),
    ];
    if vivo_zen_pro && oobe_supported {
        requests.push(devs_scalar_request(DeviceId::KBD_BACKLIGHT_OOBE, 1));
    }
    requests
}

/// A WMI `DEVS` scalar request. WMI has named fields instead of the byte
/// envelope, so it is kept separate from `AcpiWriteRequest`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct WmiDevsRequest {
    pub device_id: DeviceId,
    pub status: u32,
}

/// `ButtonACPISend_Click`：把调试面板的两段文字换成设备号和数值。规则同
/// `Convert.ToInt32(文字, 进制)`：指令总是十六进制，数值含小写 `x` 时是十六进制，
/// 否则是十进制；不去掉空白。
pub fn parse_devs_test(command: &str, value: &str) -> Result<(DeviceId, i32), String> {
    let status = if value.contains('x') {
        convert_hex(value)?
    } else {
        // 十进制的写法和范围与 `i32::from_str` 相同。
        value
            .parse()
            .map_err(|error| format!("{value:?}: {error}"))?
    };
    Ok((DeviceId::new(convert_hex(command)? as u32), status))
}

/// 十六进制可以带 `+` 和 `0x`，不能带负号；最高位为 1 时是负数，超过 32 位报错。
fn convert_hex(text: &str) -> Result<i32, String> {
    let digits = text.strip_prefix('+').unwrap_or(text);
    let digits = digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"))
        .unwrap_or(digits);
    // `from_str_radix` 自己也接受 `+`，这里不能再有。
    if digits.starts_with('+') {
        return Err(format!("{text:?}: invalid digit found in string"));
    }
    u32::from_str_radix(digits, 16)
        .map(|value| value as i32)
        .map_err(|error| format!("{text:?}: {error}"))
}

pub fn devs_scalar_request(device: DeviceId, status: i32) -> AcpiWriteRequest {
    let mut args = Vec::with_capacity(8);
    args.extend_from_slice(&device.raw().to_le_bytes());
    args.extend_from_slice(&(status as u32).to_le_bytes());
    AcpiWriteRequest {
        method_id: DEVS_METHOD_ID,
        args,
    }
}

pub fn devs_buffer_request(device: DeviceId, params: &[u8]) -> AcpiWriteRequest {
    let mut args = Vec::with_capacity(4 + params.len());
    args.extend_from_slice(&device.raw().to_le_bytes());
    args.extend_from_slice(params);
    AcpiWriteRequest {
        method_id: DEVS_METHOD_ID,
        args,
    }
}

pub const fn wmi_devs_scalar_request(device: DeviceId, status: i32) -> WmiDevsRequest {
    WmiDevsRequest {
        device_id: device,
        status: status as u32,
    }
}

/// Port of `SetVivoMode`'s ASUS mode swap.
pub const fn vivo_mode_status(mode: i32) -> i32 {
    match mode {
        1 => 2,
        2 => 1,
        _ => mode,
    }
}

pub fn vivo_mode_request(mode: i32) -> AcpiWriteRequest {
    devs_scalar_request(DeviceId::VIVOBOOK_MODE, vivo_mode_status(mode))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PerformanceModePlan {
    Performance {
        mode: i32,
    },
    VivoBook {
        mode: i32,
    },
    TryPerformanceThenVivo {
        performance_mode: i32,
        vivo_mode: i32,
    },
}

/// Port of `SetPerformanceMode` without submitting a request.
pub const fn performance_mode_plan(
    mode: i32,
    performance_supported: bool,
    vivobook_supported: bool,
) -> PerformanceModePlan {
    if performance_supported {
        PerformanceModePlan::Performance { mode }
    } else if vivobook_supported {
        PerformanceModePlan::VivoBook {
            mode: vivo_mode_status(mode),
        }
    } else {
        PerformanceModePlan::TryPerformanceThenVivo {
            performance_mode: mode,
            vivo_mode: vivo_mode_status(mode),
        }
    }
}

/// Return ordered candidates. Only a first status other than 1 selects the
/// second candidate. The plan already contains the encoded VivoBook status.
pub fn performance_mode_requests(
    mode: i32,
    performance_supported: bool,
    vivobook_supported: bool,
) -> Vec<AcpiWriteRequest> {
    match performance_mode_plan(mode, performance_supported, vivobook_supported) {
        PerformanceModePlan::Performance { mode } => {
            vec![devs_scalar_request(DeviceId::PERFORMANCE_MODE, mode)]
        }
        PerformanceModePlan::VivoBook { mode } => {
            vec![devs_scalar_request(DeviceId::VIVOBOOK_MODE, mode)]
        }
        PerformanceModePlan::TryPerformanceThenVivo {
            performance_mode,
            vivo_mode,
        } => vec![
            devs_scalar_request(DeviceId::PERFORMANCE_MODE, performance_mode),
            devs_scalar_request(DeviceId::VIVOBOOK_MODE, vivo_mode),
        ],
    }
}

/// Port of `SetGPUEco`'s transition guard. `None` means no write request is
/// planned because the endpoint is unsupported or already has that state.
pub const fn gpu_eco_transition(current: i32, desired: i32) -> Option<i32> {
    match (current, desired) {
        (1, 0) | (0, 1) => Some(desired),
        _ => None,
    }
}

pub const fn gpu_eco_device(vivo_zen_pro: bool) -> DeviceId {
    if vivo_zen_pro {
        DeviceId::GPU_ECO_VIVO
    } else {
        DeviceId::GPU_ECO_ROG
    }
}

/// Build `SetGPUEco` after the caller has supplied the read-only current value.
pub fn gpu_eco_request(vivo_zen_pro: bool, current: i32, desired: i32) -> Option<AcpiWriteRequest> {
    Some(devs_scalar_request(
        gpu_eco_device(vivo_zen_pro),
        gpu_eco_transition(current, desired)?,
    ))
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct GpuModePlan {
    pub requests: Vec<AcpiWriteRequest>,
    pub restart_required: bool,
    pub changed: bool,
}

/// Port the ACPI portion of `GPUModeControl.SetGPUMode`. Dialogs, process
/// teardown, sleeps and reboot execution remain outside this pure planner.
/// Entering Ultimate needs a fresh observation after the 500 ms wait, even
/// if no Eco request was needed. None means no complete transition is known.
pub fn gpu_mode_plan(
    current_mode: i32,
    target_mode: i32,
    vivo_zen_pro: bool,
    mux_supported: bool,
    eco_current: i32,
    eco_after_standard: Option<i32>,
) -> Option<GpuModePlan> {
    if current_mode == target_mode {
        return Some(GpuModePlan {
            requests: Vec::new(),
            restart_required: false,
            changed: false,
        });
    }
    if !(0..=2).contains(&target_mode) {
        return Some(GpuModePlan {
            requests: Vec::new(),
            restart_required: false,
            changed: false,
        });
    }

    let mux = if vivo_zen_pro {
        DeviceId::GPU_MUX_VIVO
    } else {
        DeviceId::GPU_MUX_ROG
    };
    let mut requests = Vec::new();

    if current_mode == 2 {
        requests.push(devs_scalar_request(mux, 1));
        return Some(GpuModePlan {
            requests,
            restart_required: true,
            changed: true,
        });
    }

    if target_mode == 2 {
        if !mux_supported || matches!(eco_after_standard, None | Some(1)) {
            return None;
        }
        requests.extend(gpu_eco_request(vivo_zen_pro, eco_current, 0));
        requests.push(devs_scalar_request(mux, 0));
        return Some(GpuModePlan {
            requests,
            restart_required: true,
            changed: true,
        });
    }

    let eco = if target_mode == 0 { 1 } else { 0 };
    if let Some(request) = gpu_eco_request(vivo_zen_pro, eco_current, eco) {
        requests.push(request);
    }
    Some(GpuModePlan {
        requests,
        restart_required: false,
        changed: true,
    })
}

pub fn toggle_xgm_request(current: i32, special: bool) -> AcpiWriteRequest {
    let status = if current == 1 {
        0
    } else if special {
        0x101
    } else {
        1
    };
    devs_scalar_request(DeviceId::GPU_XG, status)
}

fn dsts_head(bytes: &[u8]) -> Result<i32, DstsDecodeError> {
    if bytes.len() < 4 {
        return Err(DstsDecodeError::BufferTooShort {
            needed: 4,
            actual: bytes.len(),
        });
    }

    Ok(i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

/// Port of upstream `DeviceGet`: decode the status word and remove the ACPI
/// success marker (`0x10000`). Wrapping subtraction matches C# integer behavior.
pub fn dsts_device_value(bytes: &[u8]) -> Result<i32, DstsDecodeError> {
    Ok(dsts_head(bytes)?.wrapping_sub(0x1_0000))
}

/// Port of upstream `IsSupported`: a non-negative `DeviceGet` value is usable.
pub fn dsts_is_supported(bytes: &[u8]) -> Result<bool, DstsDecodeError> {
    Ok(dsts_device_value(bytes)? >= 0)
}

/// Port of upstream `IsMidFanSupported`.
pub fn dsts_mid_fan_supported(bytes: &[u8]) -> Result<bool, DstsDecodeError> {
    dsts_is_supported(bytes)
}

/// Port of upstream `GetFan`. The returned value is the firmware fan value;
/// `-1` means unsupported or invalid.
pub fn dsts_fan_value(bytes: &[u8]) -> Result<i32, DstsDecodeError> {
    let raw = dsts_device_value(bytes)?;
    let fan = raw & 0xFFFF;
    if fan > 120 || (fan == 0 && raw < 0) {
        Ok(-1)
    } else {
        Ok(fan)
    }
}

/// Port of upstream `GetFanHysteresis`. `None` means the endpoint is not
/// supported; otherwise the tuple is `(up, down)` in firmware units.
pub fn dsts_fan_hysteresis(bytes: &[u8]) -> Result<Option<(i32, i32)>, DstsDecodeError> {
    let raw = dsts_device_value(bytes)?;
    if raw < 0 {
        return Ok(None);
    }

    Ok(Some((raw & 0xFF, (raw >> 8) & 0xFF)))
}

/// Port of upstream `GetVramOptions`. The first option is the firmware's
/// sentinel and is kept as zero, matching the C# array initialization.
pub fn dsts_vram_options(bytes: &[u8]) -> Result<(u32, Vec<u16>), DstsDecodeError> {
    if bytes.len() < 6 {
        return Err(DstsDecodeError::BufferTooShort {
            needed: 6,
            actual: bytes.len(),
        });
    }

    let status = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    if status & 0x1_0000 == 0 || status & 0x8_0000 != 0 {
        return Ok((0, Vec::new()));
    }

    let count = ((status & 0xFFFF) as usize).min((bytes.len() - 6) / 2);
    if count < 2 {
        return Ok((0, Vec::new()));
    }

    let unit_mb = if status & 0x2_0000 != 0 { 512 } else { 1 };
    let mut options = vec![0u16; count];
    for (index, option) in options.iter_mut().enumerate().skip(1) {
        let offset = 6 + index * 2;
        *option = u16::from_le_bytes([bytes[offset], bytes[offset + 1]]);
    }

    Ok((unit_mb, options))
}

/// Port of upstream `GetVramMem`.
pub fn dsts_vram_memory(bytes: &[u8]) -> Result<u32, DstsDecodeError> {
    if bytes.len() < 8 {
        return Err(DstsDecodeError::BufferTooShort {
            needed: 8,
            actual: bytes.len(),
        });
    }

    Ok(u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]))
}

/// Port of upstream `IsExternalDisplayConnected`.
pub fn dsts_external_display_connected(bytes: &[u8]) -> Result<bool, DstsDecodeError> {
    let status = dsts_device_value(bytes)?;
    Ok(status >= 0 && ((status >> 4) & status & 0xF) > 0)
}

/// Port of upstream `IsOverdriveSupported`.
pub fn dsts_overdrive_supported(bytes: &[u8]) -> Result<bool, DstsDecodeError> {
    Ok(dsts_device_value(bytes)? == 1)
}

/// Port of upstream `GetCores`; `None` means that the endpoint is unsupported.
pub fn dsts_cores(bytes: &[u8]) -> Result<Option<(i32, i32)>, DstsDecodeError> {
    let value = dsts_device_value(bytes)?;
    if value < 0 {
        return Ok(None);
    }

    Ok(Some(((value >> 8) & 0xFF, value & 0xFF)))
}

/// Port of upstream `IsAllAmdPPT`; the endpoint support checks are supplied
/// by the read-only caller so this helper never performs I/O itself.
pub const fn is_all_amd_ppt(
    cpu_ppt_supported: bool,
    gpu_ppt_supported: bool,
    is_amd_igpu: bool,
) -> bool {
    cpu_ppt_supported && !gpu_ppt_supported && !is_amd_igpu
}

/// Port of upstream `IsNVidiaGPU`; the endpoint and model predicates are
/// supplied by the read-only caller.
pub const fn is_nvidia_gpu(all_amd_ppt: bool, gpu_eco_supported: bool, is_ally: bool) -> bool {
    !all_amd_ppt && gpu_eco_supported && !is_ally
}

/// Port of upstream `IsXGConnected`.
pub fn dsts_xg_connected(bytes: &[u8]) -> Result<bool, DstsDecodeError> {
    Ok(dsts_device_value(bytes)? == 1)
}

/// Port of upstream `GetAPUMem`; returns the source menu index.
pub fn dsts_apu_memory(bytes: &[u8]) -> Result<Option<u8>, DstsDecodeError> {
    const APU_MEMORY_ENUM: [i32; 9] = [0, 2, 3, 4, 5, 7, 8, 9, 6];
    let value = dsts_device_value(bytes)?;
    if value < 0 {
        return Ok(None);
    }

    let firmware_value = value - 0x100;
    let index = APU_MEMORY_ENUM
        .iter()
        .position(|candidate| *candidate == firmware_value)
        .unwrap_or(4);
    Ok(Some(index as u8))
}

/// Port of upstream `GetBatteryDischarge`. The returned integer is in hundredths
/// of the source unit; `None` means the firmware did not expose a value.
pub fn dsts_battery_discharge_centi(bytes: &[u8]) -> Result<Option<i16>, DstsDecodeError> {
    if bytes.len() < 3 {
        return Err(DstsDecodeError::BufferTooShort {
            needed: 3,
            actual: bytes.len(),
        });
    }

    if bytes[2] > 0 {
        Ok(Some(i16::from_le_bytes([bytes[0], bytes[1]])))
    } else {
        Ok(None)
    }
}

#[derive(Debug, Error)]
pub enum AcpiError {
    #[error("ASUS ACPI access is not available on this platform")]
    UnsupportedPlatform,
    #[error("ASUS ACPI probing is not implemented yet; collect a hardware trace first")]
    NotImplemented,
    #[error("ASUS ACPI driver is unavailable: {0}")]
    DriverUnavailable(String),
    #[error("ASUS ACPI write lock is unavailable: {0}")]
    WriteLockUnavailable(String),
    #[error("another ASUS control program is running and writes the same endpoints: {0}")]
    ForeignWriterRunning(String),
}

/// 会写同一组 ATKACPI 端点的其他程序。它们不参与本仓库的跨进程写锁，
/// 运行时写入会被覆盖，因此打开写句柄前必须确认它们都没有运行。
pub const FOREIGN_WRITER_IMAGES: &[&str] = &["GHelper.exe"];

/// 按映像文件名（不分大小写）判断进程路径是否属于其他写入者。
pub fn foreign_writer_image(path: &str) -> Option<&'static str> {
    let name = path.rsplit(['\\', '/']).next().unwrap_or(path);
    FOREIGN_WRITER_IMAGES
        .iter()
        .copied()
        .find(|image| image.eq_ignore_ascii_case(name))
}

#[cfg(test)]
mod devs_test_parsing {
    use super::{DeviceId, parse_devs_test};

    #[test]
    fn follows_convert_to_int32() {
        let parse = |command, value| parse_devs_test(command, value).ok();
        let device = DeviceId::new;
        // 面板预填的内容。
        assert_eq!(parse("110034", "0x0303"), Some((device(0x11_0034), 0x303)));
        assert_eq!(parse("0x00120057", "80"), Some((device(0x12_0057), 80)));
        assert_eq!(parse("0XfF", "+5"), Some((device(0xff), 5)));
        assert_eq!(parse("+0x1", "-1"), Some((device(1), -1)));
        // 十六进制的最高位是符号位。
        assert_eq!(
            parse("FFFFFFFF", "0x80000000"),
            Some((device(u32::MAX), i32::MIN))
        );
        assert_eq!(parse("1", "2147483647"), Some((device(1), i32::MAX)));
        assert_eq!(parse("1", "-2147483648"), Some((device(1), i32::MIN)));
        // 前导零不算溢出。
        assert_eq!(parse("0000000001", "0x0000000002"), Some((device(1), 2)));
    }

    #[test]
    fn rejects_what_convert_to_int32_rejects() {
        for command in [
            "",
            " 1",
            "1 ",
            "-1",
            "0x",
            "g",
            "100000000",
            "++1",
            "0x+1",
            "+",
            "x1",
        ] {
            assert!(parse_devs_test(command, "0").is_err(), "{command:?}");
        }
        for value in [
            "",
            " 1",
            "1 ",
            "1A",
            "0X10",
            "2147483648",
            "-2147483649",
            "-0x1",
            "0x",
            "x",
            "0x1g",
            "0x100000000",
            "1.5",
        ] {
            assert!(parse_devs_test("1", value).is_err(), "{value:?}");
        }
    }
}

#[cfg(test)]
mod foreign_writer_tests {
    use super::foreign_writer_image;

    #[test]
    fn matches_ghelper_by_file_name_only() {
        assert_eq!(
            foreign_writer_image(r"C:\Tools\GHelper\GHelper.exe"),
            Some("GHelper.exe")
        );
        assert_eq!(
            foreign_writer_image(r"C:\x\ghelper.EXE"),
            Some("GHelper.exe")
        );
        assert_eq!(foreign_writer_image(r"C:\GHelper\other.exe"), None);
        assert_eq!(foreign_writer_image("GHelperCharge.exe"), None);
    }
}

/// A deliberately read-only probe result. `write_enabled` is hard-coded false
/// until endpoint evidence and rollback semantics have been established.
#[derive(Clone, Debug, Serialize)]
pub struct AcpiProbe {
    pub device_path: &'static str,
    pub available: bool,
    pub write_enabled: bool,
    pub notes: Vec<String>,
}

impl AcpiProbe {
    pub fn unsupported() -> Self {
        Self {
            device_path: ATKACPI_PATH,
            available: false,
            write_enabled: false,
            notes: vec![String::from(
                "Phase-one probe is read-only and does not execute Windows FFI on this build",
            )],
        }
    }
}

/// Common interface used by the future Windows implementation and by trace-based
/// tests. No method in this trait writes hardware.
pub trait ReadOnlyAcpi: Send + Sync {
    fn probe(&self) -> Result<AcpiProbe, AcpiError>;
    fn read_dsts(&self, device: DeviceId) -> Result<Vec<u8>, AcpiError>;

    /// Port of upstream `DeviceGetBuffer(DeviceID, Status)`. The default keeps
    /// non-Windows backends explicitly unavailable without adding a second path.
    fn read_dsts_with_status(&self, device: DeviceId, _status: u32) -> Result<Vec<u8>, AcpiError> {
        self.read_dsts(device)
    }

    /// Port of upstream `GetFanCurve`; mode 1 and mode 2 are swapped by ASUS.
    fn read_fan_curve(&self, fan: FanDevice, mode: u32) -> Result<Vec<u8>, AcpiError> {
        self.read_dsts_with_status(fan.curve_device(), fan_curve_status_for_mode(mode))
    }

    /// Port of upstream `GetFanFloor`.
    fn read_fan_floor(&self, fan: FanDevice) -> Result<Vec<u8>, AcpiError> {
        self.read_dsts(fan.floor_device())
    }

    /// Port of upstream `GetFanHysteresis`.
    fn read_fan_hysteresis(&self) -> Result<Vec<u8>, AcpiError> {
        self.read_dsts(DeviceId::FAN_HYSTERESIS)
    }

    /// Port of the upstream `DeviceGetLarge` read path used by VRAM settings.
    fn read_dsts_large(
        &self,
        _device: DeviceId,
        _extra_input_len: usize,
        _output_size: usize,
    ) -> Result<Vec<u8>, AcpiError> {
        Err(AcpiError::NotImplemented)
    }
}

/// Placeholder backend. It is intentionally safe to construct on every platform.
#[derive(Default)]
pub struct UnavailableAcpi;

impl ReadOnlyAcpi for UnavailableAcpi {
    fn probe(&self) -> Result<AcpiProbe, AcpiError> {
        Ok(AcpiProbe::unsupported())
    }

    fn read_dsts(&self, _device: DeviceId) -> Result<Vec<u8>, AcpiError> {
        Err(AcpiError::UnsupportedPlatform)
    }
}

/// The platform-selected backend. Keeping the selection here prevents callers
/// from reaching the Windows handle or FFI directly.
pub enum ReadOnlyBackend {
    Unavailable(UnavailableAcpi),
    #[cfg(windows)]
    Windows(WindowsAcpi),
}

impl ReadOnlyAcpi for ReadOnlyBackend {
    fn probe(&self) -> Result<AcpiProbe, AcpiError> {
        match self {
            Self::Unavailable(backend) => backend.probe(),
            #[cfg(windows)]
            Self::Windows(backend) => backend.probe(),
        }
    }

    fn read_dsts(&self, device: DeviceId) -> Result<Vec<u8>, AcpiError> {
        match self {
            Self::Unavailable(backend) => backend.read_dsts(device),
            #[cfg(windows)]
            Self::Windows(backend) => backend.read_dsts(device),
        }
    }

    fn read_dsts_with_status(&self, device: DeviceId, status: u32) -> Result<Vec<u8>, AcpiError> {
        match self {
            Self::Unavailable(backend) => backend.read_dsts_with_status(device, status),
            #[cfg(windows)]
            Self::Windows(backend) => backend.read_dsts_with_status(device, status),
        }
    }

    fn read_dsts_large(
        &self,
        device: DeviceId,
        extra_input_len: usize,
        output_size: usize,
    ) -> Result<Vec<u8>, AcpiError> {
        match self {
            Self::Unavailable(backend) => {
                backend.read_dsts_large(device, extra_input_len, output_size)
            }
            #[cfg(windows)]
            Self::Windows(backend) => backend.read_dsts_large(device, extra_input_len, output_size),
        }
    }
}

/// Returns the phase-one backend. On Windows this opens ATKACPI with read-only
/// access; on other platforms it remains an explicit unavailable backend.
pub fn open_read_only() -> Result<ReadOnlyBackend, AcpiError> {
    #[cfg(windows)]
    {
        Ok(ReadOnlyBackend::Windows(WindowsAcpi::open_read_only()?))
    }

    #[cfg(not(windows))]
    {
        Ok(ReadOnlyBackend::Unavailable(UnavailableAcpi))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_ids_are_documented_without_granting_write_access() {
        let probe = open_read_only()
            .expect("backend selection must be safe")
            .probe()
            .expect("probe must be safe");
        assert!(!probe.write_enabled);
        assert_eq!(DeviceId::BATTERY_LIMIT.raw(), 0x0012_0057);
    }

    #[test]
    fn builds_upstream_devs_scalar_and_buffer_shapes_without_io() {
        let scalar = devs_scalar_request(DeviceId::PERFORMANCE_MODE, 2);
        assert_eq!(scalar.method_id, DEVS_METHOD_ID);
        assert_eq!(scalar.args, [0x75, 0x00, 0x12, 0x00, 2, 0, 0, 0]);
        assert_eq!(
            scalar.envelope(),
            [
                0x44, 0x45, 0x56, 0x53, 8, 0, 0, 0, 0x75, 0x00, 0x12, 0x00, 2, 0, 0, 0
            ]
        );

        let buffer = devs_buffer_request(DeviceId::GPU_FAN_SET, &[10, 20]);
        assert_eq!(buffer.args, [0x23, 0x00, 0x11, 0x00, 10, 20]);
    }

    #[test]
    fn builds_lifecycle_and_listener_shapes_without_io() {
        let init = device_init_request();
        assert_eq!(init.control_code, ACPI_CONTROL_CODE);
        assert_eq!(&init.input[..4], &INIT_METHOD_ID.to_le_bytes());
        assert_eq!(&init.input[4..8], &8u32.to_le_bytes());
        assert_eq!(init.input.len(), 16);

        let watchdog = device_watchdog_request();
        assert_eq!(&watchdog.input[..4], &WDOG_METHOD_ID.to_le_bytes());
        let register = listener_register_request(0x1234);
        assert_eq!(register.control_code, LISTENER_REGISTER_CODE);
        assert_eq!(register.input, [0x34, 0x12, 0, 0, 0, 0, 0, 0]);
        let poll = listener_poll_request();
        assert_eq!(poll.control_code, LISTENER_POLL_CODE);
        assert!(poll.input.is_empty());
        assert_eq!(WMI_EVENT_QUERY, "SELECT * FROM AsusAtkWmiEvent");
    }

    #[test]
    fn enumerates_and_classifies_scan_range_like_upstream() {
        let ids: Vec<_> = scan_range_ids().collect();
        assert_eq!(ids.len(), 23 * 256);
        assert_eq!(ids.first(), Some(&0));
        assert_eq!(ids.last(), Some(&0x0016_00FF));

        assert_eq!(classify_scan_buffer(1, &[0; 8]), Ok(None));
        assert_eq!(
            classify_scan_buffer(2, &[0x03, 0, 0, 0, 0, 0]),
            Ok(Some(ScanHit::Buffer {
                device_id: 2,
                bytes: vec![0x03, 0, 0, 0, 0, 0]
            }))
        );
        assert_eq!(
            classify_scan_buffer(3, &[0x03, 0, 0x01, 0, 0, 0]),
            Ok(Some(ScanHit::Scalar {
                device_id: 3,
                value: 3
            }))
        );
    }

    #[test]
    fn entering_ultimate_requires_a_fresh_non_eco_observation() {
        for previous in [-1, 0, 1] {
            for blocked in [None, Some(1)] {
                assert!(gpu_mode_plan(1, 2, false, true, previous, blocked).is_none());
            }
            for observed in [0, -1] {
                let plan = gpu_mode_plan(1, 2, true, true, previous, Some(observed)).unwrap();
                assert_eq!(plan.requests.len(), 1 + usize::from(previous == 1));
                assert_eq!(
                    plan.requests.last().unwrap().args,
                    [0x26, 0, 9, 0, 0, 0, 0, 0]
                );
                assert!(plan.restart_required);
            }
        }
    }

    #[test]
    fn fan_scale_uses_the_signed_unchecked_config_product_before_division() {
        let curve = [100; 16];
        let request = fan_curve_request(FanDevice::Cpu, &curve, i32::MAX as u32).unwrap();
        // Unchecked (100 * int.MaxValue) / 100 == -1.
        assert_eq!(&request.args[12..], &[255; 8]);
        let negative = fan_curve_request_signed(FanDevice::Gpu, &curve, -10).unwrap();
        assert_eq!(&negative.args[12..], &[246; 8]);
    }

    #[test]
    fn vivobook_mode_is_swapped_once_on_both_paths() {
        for (mode, encoded) in [(0, 0), (1, 2), (2, 1), (3, 3), (4, 4)] {
            let expected = [0x19, 0, 0x11, 0, encoded, 0, 0, 0];
            let direct = performance_mode_requests(mode, false, true);
            assert_eq!(direct.len(), 1);
            assert_eq!(direct[0].args, expected);
            let candidates = performance_mode_requests(mode, false, false);
            assert_eq!(candidates.len(), 2);
            assert_eq!(candidates[0].args, [0x75, 0, 0x12, 0, mode as u8, 0, 0, 0]);
            assert_eq!(candidates[1].args, expected);
        }
    }

    #[test]
    fn builds_write_plans_for_modes_fans_memory_cores_and_keyboard() {
        assert_eq!(vivo_mode_status(1), 2);
        assert_eq!(vivo_mode_status(2), 1);
        assert_eq!(
            performance_mode_plan(2, false, true),
            PerformanceModePlan::VivoBook { mode: 1 }
        );
        let fallback = performance_mode_requests(2, false, false);
        assert_eq!(fallback.len(), 2);
        assert_eq!(
            &fallback[0].args[0..4],
            &DeviceId::PERFORMANCE_MODE.raw().to_le_bytes()
        );
        assert_eq!(
            &fallback[1].args[0..4],
            &DeviceId::VIVOBOOK_MODE.raw().to_le_bytes()
        );
        assert_eq!(gpu_eco_transition(0, 1), Some(1));
        assert_eq!(gpu_eco_transition(1, 1), None);
        assert_eq!(gpu_eco_device(true), DeviceId::GPU_ECO_VIVO);
        assert_eq!(
            gpu_eco_request(false, 0, 1).expect("state transition").args[4..],
            [1, 0, 0, 0]
        );
        assert!(gpu_eco_request(false, 1, 1).is_none());
        assert_eq!(normalize_battery_charge_limit(-1, 75, false), Some(75));
        assert_eq!(normalize_battery_charge_limit(55, 100, true), Some(60));
        assert_eq!(normalize_battery_charge_limit(80, 100, true), Some(80));
        assert_eq!(normalize_battery_charge_limit(90, 100, true), Some(100));
        assert!(normalize_battery_charge_limit(39, 100, false).is_none());
        assert_eq!(
            &battery_charge_limit_request(80, 100, false)
                .expect("valid battery limit")
                .args[4..],
            &[80, 0, 0, 0]
        );
        let standard = gpu_mode_plan(0, 1, false, true, 1, Some(0)).expect("GPU plan");
        assert_eq!(standard.requests.len(), 1);
        assert_eq!(standard.requests[0].args[4], 0);
        let ultimate = gpu_mode_plan(1, 2, false, true, 1, Some(0)).expect("MUX plan");
        assert_eq!(ultimate.requests.len(), 2);
        assert!(ultimate.restart_required);
        assert_eq!(ultimate.requests[1].args[4], 0);
        assert!(gpu_mode_plan(1, 2, false, false, 0, None).is_none());
        assert!(!gpu_mode_plan(1, 1, false, false, -1, None).unwrap().changed);
        assert!(!gpu_mode_plan(1, 3, false, true, 0, None).unwrap().changed);
        assert_eq!(toggle_xgm_request(0, false).args[4], 1);
        assert_eq!(toggle_xgm_request(0, true).args[4..8], [1, 1, 0, 0]);
        assert_eq!(toggle_xgm_request(1, false).args[4], 0);
        assert!(screen_overdrive_request(false, 0, 1, false).is_none());
        assert_eq!(screen_overdrive_request(true, 1, 1, false), None);
        assert_eq!(
            screen_overdrive_request(true, 1, 1, true)
                .expect("disable overdrive")
                .args[4],
            0
        );
        assert_eq!(
            &miniled_request(false, 2).expect("mini-led").args[0..4],
            &DeviceId::SCREEN_MINILED_2.raw().to_le_bytes()
        );
        assert_eq!(optimal_brightness_request(2, true).unwrap().args[4], 0);
        assert_eq!(optimal_brightness_request(2, false).unwrap().args[4], 1);
        assert_eq!(toggle_fhd_request(1).args[4], 0);
        assert!(hdr_control_request(-1).is_none());
        assert_eq!(miniled_toggle_target(1, -1), Some(0));
        assert_eq!(miniled_toggle_target(-1, 1), Some(2));

        let curve = [
            0, 20, 40, 60, 70, 80, 90, 100, 10, 20, 30, 40, 50, 60, 70, 120,
        ];
        let range = fan_range_request(FanDevice::Gpu, &curve).expect("valid curve");
        assert_eq!(range.method_id, DEVS_METHOD_ID);
        assert_eq!(
            &range.args[0..4],
            &DeviceId::GPU_FAN_SET.raw().to_le_bytes()
        );
        assert_eq!(&range.args[4..], &[25, 50]);

        let scaled = fan_curve_request(FanDevice::Mid, &curve, 50).expect("valid curve");
        assert_eq!(
            &scaled.args[0..4],
            &DeviceId::MID_FAN_CURVE.raw().to_le_bytes()
        );
        assert_eq!(&scaled.args[4 + 8..], &[5, 10, 15, 20, 25, 30, 35, 50]);
        assert_eq!(
            fan_range_request(FanDevice::Cpu, &[0; 16]),
            Err(FanCurveError::Empty)
        );

        let hysteresis = fan_hysteresis_request(3, 4, true);
        assert_eq!(&hysteresis.args[4..10], &[3, 4, 0, 0, 3, 4]);
        assert_eq!(
            &apu_memory_request(4).expect("APU menu index").args[4..],
            [0x05, 0x01, 0, 0]
        );
        assert!(apu_memory_request(9).is_none());
        assert!(cores_request(0, 1).is_some());
        assert!(cores_request(17, 1).is_none());
        assert_eq!(
            &tuf_keyboard_brightness_request(3).args[4..],
            &[0x83, 0, 0, 0]
        );
        assert_eq!(
            &universal_control_request(0x20).args[0..4],
            &DeviceId::UNIVERSAL_CONTROL.raw().to_le_bytes()
        );
        assert_eq!(mute_led_request(true).args[4], 1);
        assert_eq!(mic_mute_led_request(false).args[4], 0);
        assert_eq!(status_led_request(true).args[4], 7);
        assert_eq!(boot_sound_request(false).args[4], 0);

        let rgb = tuf_keyboard_rgb_requests(2, [1, 2, 3], 4);
        assert_eq!(rgb.len(), 3);
        assert_eq!(&rgb[0].args[4..], &[0xB4, 2, 1, 2, 3, 4]);
        assert_eq!(&rgb[1].args[0..4], &DeviceId::TUF_KB2.raw().to_le_bytes());
        assert_eq!(&rgb[1].args[4..5], &[0xB3]);
        let power = tuf_keyboard_power_requests(true, false, false, false, true);
        let state = (0xBD | WMI_KEYBOARD_POWER_AWAKE | 0x100) as u32;
        assert_eq!(&power[0].args[4..], &state.to_le_bytes());
        let fallback = (0xBD | WMI_KEYBOARD_POWER_AWAKE) as u32;
        assert_eq!(&power[1].args[4..], &fallback.to_le_bytes());
    }

    #[test]
    fn decodes_the_upstream_device_get_status_word() {
        let bytes = [0x03, 0x00, 0x01, 0x00];
        assert_eq!(dsts_device_value(&bytes), Ok(3));
        assert_eq!(dsts_is_supported(&bytes), Ok(true));
        assert_eq!(dsts_mid_fan_supported(&bytes), Ok(true));
    }

    #[test]
    fn decodes_fan_values_with_upstream_invalid_rules() {
        assert_eq!(dsts_fan_value(&[0x00, 0x00, 0x01, 0x00]), Ok(0));
        assert_eq!(dsts_fan_value(&[0x79, 0x00, 0x01, 0x00]), Ok(-1));
        assert_eq!(dsts_fan_value(&[0x00, 0x00, 0x00, 0x00]), Ok(-1));
    }

    #[test]
    fn swaps_fan_curve_modes_like_upstream() {
        assert_eq!(fan_curve_status_for_mode(0), 0);
        assert_eq!(fan_curve_status_for_mode(1), 2);
        assert_eq!(fan_curve_status_for_mode(2), 1);
        assert_eq!(fan_curve_status_for_mode(99), 0);
    }

    #[test]
    fn validates_and_fixes_fan_curves_like_upstream() {
        assert!(is_empty_fan_curve(&[0; 16]));
        assert!(is_invalid_fan_curve(&[0; 15]));
        assert!(is_invalid_fan_curve(&[0; 16]));

        let mut curve = [0, 0, 0, 20, 40, 60, 80, 100, 1, 2, 3, 4, 5, 6, 7, 8];
        fix_fan_curve(&mut curve, false).expect("curve length is valid");
        assert_eq!(&curve[..8], &[6, 12, 18, 20, 40, 60, 80, 100]);
        assert_eq!(&curve[8..], &[1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(
            fix_fan_curve(&mut [0; 15], false),
            Err(FanCurveError::IncorrectLength(15))
        );
    }

    #[test]
    fn decodes_fan_hysteresis_status_word() {
        assert_eq!(
            dsts_fan_hysteresis(&[0x03, 0x04, 0x01, 0x00]),
            Ok(Some((3, 4)))
        );
        assert_eq!(dsts_fan_hysteresis(&[0x00, 0x00, 0x00, 0x00]), Ok(None));
    }

    #[test]
    fn decodes_vram_options_and_memory_like_upstream() {
        let mut bytes = [0u8; 12];
        bytes[..4].copy_from_slice(&0x0003_0003u32.to_le_bytes());
        bytes[4..8].copy_from_slice(&0x0000_2000u32.to_le_bytes());
        bytes[8..10].copy_from_slice(&0x0100u16.to_le_bytes());
        bytes[10..12].copy_from_slice(&0x0200u16.to_le_bytes());
        assert_eq!(dsts_vram_memory(&bytes), Ok(0x2000));
        assert_eq!(dsts_vram_options(&bytes), Ok((512, vec![0, 0x100, 0x200])));
    }

    #[test]
    fn decodes_source_capability_helpers() {
        assert_eq!(
            dsts_external_display_connected(&[0x11, 0x00, 0x01, 0x00]),
            Ok(true)
        );
        assert_eq!(
            dsts_external_display_connected(&[0x01, 0x00, 0x01, 0x00]),
            Ok(false)
        );
        assert_eq!(
            dsts_overdrive_supported(&[0x01, 0x00, 0x01, 0x00]),
            Ok(true)
        );
        assert_eq!(dsts_cores(&[0x04, 0x03, 0x01, 0x00]), Ok(Some((3, 4))));
        assert_eq!(dsts_cores(&[0x00, 0x00, 0x00, 0x00]), Ok(None));
        assert_eq!(dsts_xg_connected(&[0x01, 0x00, 0x01, 0x00]), Ok(true));
        assert!(is_all_amd_ppt(true, false, false));
        assert!(!is_all_amd_ppt(true, false, true));
        assert!(is_nvidia_gpu(false, true, false));
        assert!(!is_nvidia_gpu(false, true, true));
    }

    #[test]
    fn decodes_apu_memory_menu_index_like_upstream() {
        assert_eq!(dsts_apu_memory(&[0x00, 0x01, 0x01, 0x00]), Ok(Some(0)));
        assert_eq!(dsts_apu_memory(&[0x04, 0x01, 0x01, 0x00]), Ok(Some(3)));
        assert_eq!(dsts_apu_memory(&[0x00, 0x00, 0x00, 0x00]), Ok(None));
        assert_eq!(dsts_apu_memory(&[0xFF, 0x01, 0x01, 0x00]), Ok(Some(4)));
    }

    #[test]
    fn decodes_battery_discharge_status_without_floating_point() {
        assert_eq!(
            dsts_battery_discharge_centi(&[0xD2, 0x04, 0x01]),
            Ok(Some(1234))
        );
        assert_eq!(dsts_battery_discharge_centi(&[0xD2, 0x04, 0x00]), Ok(None));
    }

    #[test]
    fn rejects_short_status_buffers() {
        assert_eq!(
            dsts_device_value(&[0, 0, 0]),
            Err(DstsDecodeError::BufferTooShort {
                needed: 4,
                actual: 3,
            })
        );
        assert_eq!(
            dsts_battery_discharge_centi(&[0, 0]),
            Err(DstsDecodeError::BufferTooShort {
                needed: 3,
                actual: 2,
            })
        );
    }
}
