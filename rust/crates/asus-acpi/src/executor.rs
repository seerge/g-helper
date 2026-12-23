//! Generic execution of the ACPI request shapes mirrored from `AsusACPI.cs`.
//!
//! The transport is deliberately injected. The Windows implementation is
//! available only behind the existing gated write-handle constructor, while
//! tests can exercise the complete call sequence without hardware.

use crate::AcpiError;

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
    #[error("invalid ACPI action input: {0}")]
    InvalidInput(String),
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
                crate::DeviceId::BATTERY_LIMIT,
                limit,
            ))
            .map_err(AcpiExecutorError::Transport)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WmiDevsRequest;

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
}
