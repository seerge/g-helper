//! Generic execution of the ACPI request shapes mirrored from `AsusACPI.cs`.
//!
//! The transport is deliberately injected. The Windows implementation is
//! available only behind the existing gated write-handle constructor, while
//! tests can exercise the complete call sequence without hardware.

use crate::{
    AcpiControlRequest, AcpiError, AcpiWriteRequest, DEVS_METHOD_ID, DSTS_OUTPUT_SIZE, DeviceId,
    FanDevice, INIT_METHOD_ID, LISTENER_POLL_CODE, LISTENER_REGISTER_CODE, ScanHit, WDOG_METHOD_ID,
    call_method_request, classify_scan_buffer, device_get_large_request, listener_poll_request,
    listener_register_request, scan_range_ids,
};

/// The minimal boundary needed to execute an ACPI `DeviceIoControl` request.
pub trait AcpiTransport: Send {
    fn control(&mut self, request: &AcpiControlRequest) -> Result<Vec<u8>, AcpiError>;
}

/// WMI uses named properties and therefore has its own transport boundary. It is
/// private to the crate: a request may name any device.
#[cfg(any(windows, test))]
pub(crate) trait WmiTransport {
    fn device_set_wmi(&mut self, request: &crate::WmiDevsRequest) -> Result<i32, AcpiError>;
}

/// Errors that preserve whether a failure happened while decoding a scan item
/// or while calling the transport.
#[derive(Debug, thiserror::Error)]
pub enum AcpiExecutorError {
    #[error("ACPI transport failed: {0}")]
    Transport(#[from] AcpiError),
    #[error("scan response for 0x{device_id:08X} was invalid: {source}")]
    ScanDecode {
        device_id: u32,
        #[source]
        source: crate::DstsDecodeError,
    },
    #[error("invalid ACPI action input: {0}")]
    InvalidInput(String),
}

/// One scan response and its decoded classification.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScanReport {
    pub hits: Vec<ScanHit>,
    pub requests: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TufKeyboardPowerOptions {
    pub awake: bool,
    pub boot: bool,
    pub sleep: bool,
    pub shutdown: bool,
    pub save_backlight: bool,
    pub vivo_zen_pro: bool,
    pub oobe_supported: bool,
}

/// Executes request descriptions against an injected transport.
pub struct AcpiExecutor<T> {
    transport: T,
}

impl<T> AcpiExecutor<T>
where
    T: AcpiTransport,
{
    pub fn new(transport: T) -> Self {
        Self { transport }
    }

    pub fn into_inner(self) -> T {
        self.transport
    }

    pub fn call_method(
        &mut self,
        method_id: u32,
        args: &[u8],
    ) -> Result<Vec<u8>, AcpiExecutorError> {
        self.transport
            .control(&call_method_request(method_id, args))
            .map_err(AcpiExecutorError::Transport)
    }

    pub fn device_init(&mut self) -> Result<Vec<u8>, AcpiExecutorError> {
        self.call_method(INIT_METHOD_ID, &[0; 8])
    }

    pub fn device_watchdog(&mut self) -> Result<Vec<u8>, AcpiExecutorError> {
        self.call_method(WDOG_METHOD_ID, &[0; 8])
    }

    pub fn device_set_scalar(
        &mut self,
        device: DeviceId,
        status: i32,
    ) -> Result<i32, AcpiExecutorError> {
        let request = crate::devs_scalar_request(device, status);
        self.execute_devs(&request)
    }

    pub fn device_set_buffer(
        &mut self,
        device: DeviceId,
        params: &[u8],
    ) -> Result<i32, AcpiExecutorError> {
        let request = crate::devs_buffer_request(device, params);
        self.execute_devs(&request)
    }

    pub fn execute_devs(&mut self, request: &AcpiWriteRequest) -> Result<i32, AcpiExecutorError> {
        if request.method_id != DEVS_METHOD_ID || request.args.len() < 4 {
            return Err(AcpiExecutorError::Transport(AcpiError::DriverUnavailable(
                "request is not a DEVS call".to_owned(),
            )));
        }
        let response = self
            .transport
            .control(&AcpiControlRequest {
                control_code: crate::ACPI_CONTROL_CODE,
                input: request.envelope(),
                output_size: DSTS_OUTPUT_SIZE,
            })
            .map_err(AcpiExecutorError::Transport)?;
        if response.len() < 4 {
            return Err(AcpiExecutorError::Transport(AcpiError::DriverUnavailable(
                "DEVS response is shorter than four bytes".to_owned(),
            )));
        }
        Ok(i32::from_le_bytes(
            response[..4].try_into().expect("checked response length"),
        ))
    }

    pub fn set_vivo_mode(&mut self, mode: i32) -> Result<i32, AcpiExecutorError> {
        self.execute_devs(&crate::vivo_mode_request(mode))
    }

    pub fn set_performance_mode(
        &mut self,
        mode: i32,
        performance_supported: bool,
        vivobook_supported: bool,
    ) -> Result<i32, AcpiExecutorError> {
        let mut status = -1;
        for request in
            crate::performance_mode_requests(mode, performance_supported, vivobook_supported)
        {
            status = self.execute_devs(&request)?;
            if status == 1 {
                break;
            }
        }
        Ok(status)
    }

    pub fn set_gpu_eco(
        &mut self,
        vivo_zen_pro: bool,
        current: i32,
        desired: i32,
    ) -> Result<i32, AcpiExecutorError> {
        let Some(request) = crate::gpu_eco_request(vivo_zen_pro, current, desired) else {
            return Ok(-1);
        };
        self.execute_devs(&request)
    }

    pub fn set_fan_range(
        &mut self,
        fan: FanDevice,
        curve: &[u8],
    ) -> Result<i32, AcpiExecutorError> {
        let request = crate::fan_range_request(fan, curve)
            .map_err(|error| AcpiExecutorError::InvalidInput(error.to_string()))?;
        self.execute_devs(&request)
    }

    pub fn set_fan_curve(
        &mut self,
        fan: FanDevice,
        curve: &[u8],
        fan_scale: i32,
    ) -> Result<i32, AcpiExecutorError> {
        let request = crate::fan_curve_request_signed(fan, curve, fan_scale)
            .map_err(|error| AcpiExecutorError::InvalidInput(error.to_string()))?;
        self.execute_devs(&request)
    }

    pub fn set_fan_hysteresis(
        &mut self,
        up: u8,
        down: u8,
        has_mid_fan: bool,
    ) -> Result<i32, AcpiExecutorError> {
        self.execute_devs(&crate::fan_hysteresis_request(up, down, has_mid_fan))
    }

    pub fn set_apu_memory(
        &mut self,
        memory_index: usize,
    ) -> Result<Option<i32>, AcpiExecutorError> {
        let Some(request) = crate::apu_memory_request(memory_index) else {
            return Ok(None);
        };
        Ok(Some(self.execute_devs(&request)?))
    }

    pub fn set_vram_memory(&mut self, value: i32) -> Result<i32, AcpiExecutorError> {
        self.execute_devs(&crate::vram_memory_request(value))
    }

    pub fn set_cores(
        &mut self,
        e_cores: i32,
        p_cores: i32,
    ) -> Result<Option<i32>, AcpiExecutorError> {
        let Some(request) = crate::cores_request(e_cores, p_cores) else {
            return Ok(None);
        };
        Ok(Some(self.execute_devs(&request)?))
    }

    pub fn tuf_keyboard_brightness(&mut self, brightness: i32) -> Result<i32, AcpiExecutorError> {
        self.execute_devs(&crate::tuf_keyboard_brightness_request(brightness))
    }

    pub fn tuf_keyboard_rgb(
        &mut self,
        mode: u8,
        color: [u8; 3],
        speed: u8,
    ) -> Result<i32, AcpiExecutorError> {
        let requests = crate::tuf_keyboard_rgb_requests(mode, color, speed);
        let primary = self.execute_devs(&requests[0])?;
        if primary == 1 {
            return Ok(primary);
        }
        let _ = self.execute_devs(&requests[1])?;
        self.execute_devs(&requests[2])
    }

    pub fn tuf_keyboard_power(
        &mut self,
        options: TufKeyboardPowerOptions,
    ) -> Result<Vec<i32>, AcpiExecutorError> {
        let requests = crate::tuf_keyboard_power_requests_with_oobe(
            options.awake,
            options.boot,
            options.sleep,
            options.shutdown,
            options.save_backlight,
            options.vivo_zen_pro,
            options.oobe_supported,
        );
        let mut statuses = vec![self.execute_devs(&requests[0])?];
        if statuses[0] == 0 {
            statuses.push(self.execute_devs(&requests[1])?);
        }
        if requests.len() == 3 {
            statuses.push(self.execute_devs(&requests[2])?);
        }
        Ok(statuses)
    }

    /// Execute the source scan without writing a file. The caller decides how
    /// to persist `ScanReport`, which keeps the library free of side effects.
    pub fn scan_range(&mut self) -> Result<ScanReport, AcpiExecutorError> {
        let mut hits = Vec::new();
        let mut requests = 0;
        for raw in scan_range_ids() {
            requests += 1;
            let device = DeviceId::new(raw);
            let response = self
                .transport
                .control(&device_get_large_request(device, 8, 64))
                .map_err(AcpiExecutorError::Transport)?;
            if let Some(hit) = classify_scan_buffer(raw, &response).map_err(|source| {
                AcpiExecutorError::ScanDecode {
                    device_id: raw,
                    source,
                }
            })? {
                hits.push(hit);
            }
        }
        Ok(ScanReport { hits, requests })
    }

    pub fn scan_one(&mut self, device: DeviceId) -> Result<Option<ScanHit>, AcpiExecutorError> {
        let response = self
            .transport
            .control(&device_get_large_request(device, 8, 64))
            .map_err(AcpiExecutorError::Transport)?;
        classify_scan_buffer(device.raw(), &response).map_err(|source| {
            AcpiExecutorError::ScanDecode {
                device_id: device.raw(),
                source,
            }
        })
    }
}

/// Event registration and polling mirror `RunListener`. Waiting on the event
/// handle belongs to the platform caller, so this type has no hidden thread or
/// infinite loop.
pub struct AcpiListener<T> {
    transport: T,
}

impl<T> AcpiListener<T>
where
    T: AcpiTransport,
{
    pub fn new(transport: T) -> Self {
        Self { transport }
    }

    pub fn register(&mut self, event_handle_low16: u16) -> Result<Vec<u8>, AcpiExecutorError> {
        let request = listener_register_request(event_handle_low16);
        debug_assert_eq!(request.control_code, LISTENER_REGISTER_CODE);
        self.transport
            .control(&request)
            .map_err(AcpiExecutorError::Transport)
    }

    pub fn poll(&mut self) -> Result<i32, AcpiExecutorError> {
        let request = listener_poll_request();
        debug_assert_eq!(request.control_code, LISTENER_POLL_CODE);
        let response = self
            .transport
            .control(&request)
            .map_err(AcpiExecutorError::Transport)?;
        if response.len() < 4 {
            return Err(AcpiExecutorError::Transport(AcpiError::DriverUnavailable(
                "listener response is shorter than four bytes".to_owned(),
            )));
        }
        Ok(i32::from_le_bytes(
            response[..4].try_into().expect("checked response length"),
        ))
    }

    pub fn into_inner(self) -> T {
        self.transport
    }
}

/// `DeviceSetWmi`, limited to the battery charge limit.
#[cfg(any(windows, test))]
pub(crate) struct WmiExecutor<T> {
    transport: T,
}

#[cfg(any(windows, test))]
impl<T> WmiExecutor<T>
where
    T: WmiTransport,
{
    pub(crate) fn new(transport: T) -> Self {
        Self { transport }
    }

    /// One `DEVS` call for `DeviceId::BATTERY_LIMIT`; returns the firmware status.
    /// 100 % is the firmware default, which the boot task does not write.
    pub(crate) fn set_battery_charge_limit(
        &mut self,
        limit: i32,
    ) -> Result<i32, AcpiExecutorError> {
        if !(crate::BATTERY_LIMIT_MIN..crate::BATTERY_LIMIT_MAX).contains(&limit) {
            return Err(AcpiExecutorError::InvalidInput(format!(
                "charge limit {limit}"
            )));
        }
        self.transport
            .device_set_wmi(&crate::wmi_devs_scalar_request(
                DeviceId::BATTERY_LIMIT,
                limit,
            ))
            .map_err(AcpiExecutorError::Transport)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WmiDevsRequest;
    use std::collections::VecDeque;

    #[derive(Default)]
    struct FakeTransport {
        requests: Vec<AcpiControlRequest>,
        responses: VecDeque<Vec<u8>>,
    }

    impl FakeTransport {
        fn with_responses(responses: impl IntoIterator<Item = Vec<u8>>) -> Self {
            Self {
                requests: Vec::new(),
                responses: responses.into_iter().collect(),
            }
        }
    }

    impl AcpiTransport for FakeTransport {
        fn control(&mut self, request: &AcpiControlRequest) -> Result<Vec<u8>, AcpiError> {
            self.requests.push(request.clone());
            Ok(self.responses.pop_front().unwrap_or_else(|| vec![0; 16]))
        }
    }

    #[test]
    fn executes_init_watchdog_and_both_device_set_shapes() {
        let ok = 1i32.to_le_bytes().to_vec();
        let transport =
            FakeTransport::with_responses([vec![0x11; 16], vec![0x22; 16], ok.clone(), ok]);
        let mut executor = AcpiExecutor::new(transport);

        assert_eq!(executor.device_init().unwrap(), vec![0x11; 16]);
        assert_eq!(executor.device_watchdog().unwrap(), vec![0x22; 16]);
        assert_eq!(
            executor
                .device_set_scalar(DeviceId::GPU_ECO_ROG, 1)
                .unwrap(),
            1
        );
        assert_eq!(
            executor
                .device_set_buffer(DeviceId::CPU_FAN_SET, &[10, 20])
                .unwrap(),
            1
        );

        let transport = executor.into_inner();
        assert_eq!(transport.requests.len(), 4);
        assert_eq!(
            &transport.requests[0].input[..4],
            &INIT_METHOD_ID.to_le_bytes()
        );
        assert_eq!(
            &transport.requests[1].input[..4],
            &WDOG_METHOD_ID.to_le_bytes()
        );
        assert_eq!(
            &transport.requests[2].input[8..12],
            &DeviceId::GPU_ECO_ROG.raw().to_le_bytes()
        );
        assert_eq!(transport.requests[3].input.len(), 8 + 6);
    }

    #[test]
    fn scans_one_large_response_without_file_side_effects() {
        let mut bytes = vec![0; 64];
        bytes[..4].copy_from_slice(&0x1_0003u32.to_le_bytes());
        let mut executor = AcpiExecutor::new(FakeTransport::with_responses([bytes]));

        assert_eq!(
            executor.scan_one(DeviceId::GPU_BASE).unwrap(),
            Some(ScanHit::Scalar {
                device_id: DeviceId::GPU_BASE.raw(),
                value: 3,
            })
        );
    }

    #[derive(Default)]
    struct FakeWmi {
        requests: Vec<WmiDevsRequest>,
    }

    impl WmiTransport for FakeWmi {
        fn device_set_wmi(&mut self, request: &WmiDevsRequest) -> Result<i32, AcpiError> {
            self.requests.push(*request);
            Ok(1)
        }
    }

    #[test]
    fn listener_and_wmi_boundaries_preserve_source_shapes() {
        let transport =
            FakeTransport::with_responses([vec![0xAA; 16], 0x1234i32.to_le_bytes().to_vec()]);
        let mut listener = AcpiListener::new(transport);
        assert_eq!(listener.register(0xBEEF).unwrap(), vec![0xAA; 16]);
        assert_eq!(listener.poll().unwrap(), 0x1234);
        let transport = listener.into_inner();
        assert_eq!(transport.requests[0].control_code, LISTENER_REGISTER_CODE);
        assert_eq!(&transport.requests[0].input[..2], &0xBEEFu16.to_le_bytes());
        assert_eq!(transport.requests[1].control_code, LISTENER_POLL_CODE);

        let mut wmi = WmiExecutor::new(FakeWmi::default());
        assert_eq!(wmi.set_battery_charge_limit(80).unwrap(), 1);
        assert_eq!(
            wmi.transport.requests,
            vec![WmiDevsRequest {
                device_id: DeviceId::new(0x0012_0057),
                status: 80,
            }]
        );
    }

    #[test]
    fn wmi_charge_limit_rejects_values_outside_the_range_before_calling() {
        let mut wmi = WmiExecutor::new(FakeWmi::default());
        for limit in [i32::MIN, -1, 0, 39, 100, 101, i32::MAX] {
            assert!(matches!(
                wmi.set_battery_charge_limit(limit),
                Err(AcpiExecutorError::InvalidInput(_))
            ));
        }
        assert!(wmi.transport.requests.is_empty());
        for limit in [40, 99] {
            assert_eq!(wmi.set_battery_charge_limit(limit).unwrap(), 1);
        }
        assert_eq!(wmi.transport.requests.len(), 2);
    }

    #[test]
    fn wmi_charge_limit_makes_one_attempt() {
        struct Broken(usize);
        impl WmiTransport for Broken {
            fn device_set_wmi(&mut self, _: &WmiDevsRequest) -> Result<i32, AcpiError> {
                self.0 += 1;
                Err(AcpiError::NotImplemented)
            }
        }
        let mut wmi = WmiExecutor::new(Broken(0));
        assert!(wmi.set_battery_charge_limit(80).is_err());
        assert_eq!(wmi.transport.0, 1);
    }

    #[test]
    fn action_executor_preserves_source_fallback_and_validation_rules() {
        let status = |value: i32| value.to_le_bytes().to_vec();
        let transport = FakeTransport::with_responses([
            status(0),
            status(1),
            status(1),
            status(0),
            status(1),
            status(0),
            status(1),
        ]);
        let mut executor = AcpiExecutor::new(transport);

        assert_eq!(executor.set_performance_mode(1, false, false).unwrap(), 1);
        assert_eq!(executor.set_gpu_eco(false, 0, 1).unwrap(), 1);
        assert_eq!(executor.set_gpu_eco(false, 0, 0).unwrap(), -1);

        let curve = [
            10, 20, 30, 40, 50, 60, 70, 80, 10, 20, 30, 40, 50, 60, 70, 80,
        ];
        assert_eq!(executor.set_fan_range(FanDevice::Cpu, &curve).unwrap(), 0);
        assert_eq!(
            executor.set_fan_curve(FanDevice::Gpu, &curve, 100).unwrap(),
            1
        );
        assert_eq!(executor.set_fan_hysteresis(2, 3, false).unwrap(), 0);
        assert_eq!(executor.set_apu_memory(99).unwrap(), None);
        assert_eq!(executor.set_cores(17, 1).unwrap(), None);
        assert_eq!(executor.set_vram_memory(512).unwrap(), 1);

        let transport = executor.into_inner();
        assert_eq!(transport.requests.len(), 7);
        assert_eq!(
            &transport.requests[0].input[8..12],
            &DeviceId::PERFORMANCE_MODE.raw().to_le_bytes()
        );
        assert_eq!(
            &transport.requests[1].input[8..12],
            &DeviceId::VIVOBOOK_MODE.raw().to_le_bytes()
        );
    }
}
