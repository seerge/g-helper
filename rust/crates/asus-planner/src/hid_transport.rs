//! Pure planning for the Windows HID transport used by G-Helper's Anime Matrix
//! and peripheral communication.
//!
//! The source implementation is `WindowsUsbProvider.cs`. Device enumeration,
//! stream opening and I/O stay in a platform adapter. This module preserves
//! selection order, open options, operation order and the source's error policy
//! without touching a device.

#![forbid(unsafe_code)]

pub const DEFAULT_TIMEOUT_MS: u32 = 500;
pub const DEFAULT_PRIORITY: u8 = 10;
pub const DRAIN_TIMEOUT_MS: u32 = 1;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HidDeviceSelector {
    pub vendor_id: u16,
    pub product_id: u16,
    pub path_contains: Option<String>,
    pub minimum_feature_report_length: Option<usize>,
    pub display_name: String,
}

impl HidDeviceSelector {
    pub fn by_path(vendor_id: u16, product_id: u16, path_contains: impl Into<String>) -> Self {
        Self {
            vendor_id,
            product_id,
            path_contains: Some(path_contains.into()),
            minimum_feature_report_length: None,
            display_name: String::new(),
        }
    }

    pub fn by_feature_report_length(
        vendor_id: u16,
        product_id: u16,
        minimum_feature_report_length: usize,
        display_name: impl Into<String>,
    ) -> Self {
        Self {
            vendor_id,
            product_id,
            path_contains: None,
            minimum_feature_report_length: Some(minimum_feature_report_length),
            display_name: display_name.into(),
        }
    }

    pub fn matches(&self, device: &HidDeviceInfo) -> bool {
        device.vendor_id == self.vendor_id
            && device.product_id == self.product_id
            && self
                .path_contains
                .as_ref()
                .is_none_or(|part| device.path.contains(part))
            && self
                .minimum_feature_report_length
                .is_none_or(|minimum| device.max_feature_report_length >= minimum)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HidDeviceInfo {
    pub vendor_id: u16,
    pub product_id: u16,
    pub path: String,
    pub max_feature_report_length: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HidOpenOptions {
    pub interruptible: bool,
    pub exclusive: bool,
    pub priority: u8,
    pub read_timeout_ms: Option<u32>,
    pub write_timeout_ms: Option<u32>,
}

impl HidOpenOptions {
    pub const fn feature_report() -> Self {
        Self {
            interruptible: true,
            exclusive: false,
            priority: DEFAULT_PRIORITY,
            read_timeout_ms: None,
            write_timeout_ms: None,
        }
    }

    pub const fn path_report(timeout_ms: u32) -> Self {
        Self {
            interruptible: true,
            exclusive: false,
            priority: DEFAULT_PRIORITY,
            read_timeout_ms: Some(timeout_ms),
            write_timeout_ms: Some(timeout_ms),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HidOpenPlan {
    pub selector: HidDeviceSelector,
    pub options: HidOpenOptions,
}

impl HidOpenPlan {
    pub fn select<'a>(&self, devices: &'a [HidDeviceInfo]) -> Option<&'a HidDeviceInfo> {
        devices.iter().find(|device| self.selector.matches(device))
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum HidOperation {
    SetFeature {
        data: Vec<u8>,
        flush: bool,
    },
    GetFeature {
        seed: Vec<u8>,
        flush: bool,
    },
    Read {
        buffer_length: usize,
    },
    Write {
        data: Vec<u8>,
        flush: bool,
    },
    Drain {
        packet_size: usize,
        temporary_timeout_ms: u32,
        restore_timeout_ms: u32,
    },
    Dispose,
}

impl HidOperation {
    pub const fn transport_name(&self) -> &'static str {
        match self {
            Self::SetFeature { .. } => "SetFeature",
            Self::GetFeature { .. } => "GetFeature",
            Self::Read { .. } => "Read",
            Self::Write { .. } => "Write",
            Self::Drain { .. } => "Drain",
            Self::Dispose => "Dispose",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum HidIoOutcome {
    Completed,
    IgnoredZeroNativeError,
    PropagatedNativeError { native_error_code: u32 },
    PropagatedOtherError,
}

/// Mirror `WrapException` in `WindowsUsbProvider`.
pub const fn classify_io_error(
    has_inner_win32_error: bool,
    native_error_code: u32,
) -> HidIoOutcome {
    if has_inner_win32_error && native_error_code == 0 {
        HidIoOutcome::IgnoredZeroNativeError
    } else if has_inner_win32_error {
        HidIoOutcome::PropagatedNativeError { native_error_code }
    } else {
        HidIoOutcome::PropagatedOtherError
    }
}

/// Build one source-equivalent operation while retaining the flush performed
/// by `SetFeature` and `Write`.
pub fn plan_set_feature(data: &[u8]) -> HidOperation {
    HidOperation::SetFeature {
        data: data.to_vec(),
        flush: true,
    }
}

pub fn plan_get_feature(seed: &[u8]) -> HidOperation {
    HidOperation::GetFeature {
        seed: seed.to_vec(),
        flush: true,
    }
}

pub fn plan_read(buffer_length: usize) -> HidOperation {
    HidOperation::Read { buffer_length }
}

pub fn plan_write(data: &[u8]) -> HidOperation {
    HidOperation::Write {
        data: data.to_vec(),
        flush: true,
    }
}

pub fn plan_drain(packet_size: usize, saved_timeout_ms: u32) -> HidOperation {
    HidOperation::Drain {
        packet_size,
        temporary_timeout_ms: DRAIN_TIMEOUT_MS,
        restore_timeout_ms: saved_timeout_ms,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(path: &str, length: usize) -> HidDeviceInfo {
        HidDeviceInfo {
            vendor_id: 0x0b05,
            product_id: 0x193b,
            path: path.to_owned(),
            max_feature_report_length: length,
        }
    }

    #[test]
    fn path_selector_uses_first_matching_device_and_preserves_case_sensitive_contains() {
        let plan = HidOpenPlan {
            selector: HidDeviceSelector::by_path(0x0b05, 0x193b, "mi_03"),
            options: HidOpenOptions::path_report(DEFAULT_TIMEOUT_MS),
        };
        let devices = [
            device("hid#vid_0b05&pid_193b&mi_02", 640),
            device("hid#vid_0b05&pid_193b&mi_03", 640),
            device("hid#vid_0b05&pid_193b&mi_03#second", 640),
        ];
        assert_eq!(plan.select(&devices), Some(&devices[1]));
        assert!(!plan.selector.matches(&device("hid#...&MI_03", 640)));
    }

    #[test]
    fn feature_length_selector_requires_vendor_product_and_minimum_length() {
        let selector = HidDeviceSelector::by_feature_report_length(0x0b05, 0x193b, 640, "Matrix");
        assert!(selector.matches(&device("matrix", 640)));
        assert!(!selector.matches(&device("matrix", 639)));
        assert!(!selector.matches(&HidDeviceInfo {
            vendor_id: 0x0b05,
            product_id: 0x19b6,
            path: "matrix".to_owned(),
            max_feature_report_length: 640,
        }));
    }

    #[test]
    fn open_options_match_both_csharp_constructors() {
        assert_eq!(
            HidOpenOptions::path_report(500),
            HidOpenOptions {
                interruptible: true,
                exclusive: false,
                priority: 10,
                read_timeout_ms: Some(500),
                write_timeout_ms: Some(500),
            }
        );
        assert_eq!(
            HidOpenOptions::feature_report(),
            HidOpenOptions {
                interruptible: true,
                exclusive: false,
                priority: 10,
                read_timeout_ms: None,
                write_timeout_ms: None,
            }
        );
    }

    #[test]
    fn feature_and_write_plans_keep_flush_after_the_io() {
        assert_eq!(
            plan_set_feature(&[1, 2]),
            HidOperation::SetFeature {
                data: vec![1, 2],
                flush: true,
            }
        );
        assert_eq!(
            plan_get_feature(&[3, 4]),
            HidOperation::GetFeature {
                seed: vec![3, 4],
                flush: true,
            }
        );
        assert_eq!(
            plan_write(&[5, 6]),
            HidOperation::Write {
                data: vec![5, 6],
                flush: true,
            }
        );
    }

    #[test]
    fn drain_plan_changes_timeout_and_requires_restoration() {
        assert_eq!(
            plan_drain(128, 500),
            HidOperation::Drain {
                packet_size: 128,
                temporary_timeout_ms: 1,
                restore_timeout_ms: 500,
            }
        );
    }

    #[test]
    fn wrap_exception_only_ignores_zero_native_error() {
        assert_eq!(
            classify_io_error(true, 0),
            HidIoOutcome::IgnoredZeroNativeError
        );
        assert_eq!(
            classify_io_error(true, 5),
            HidIoOutcome::PropagatedNativeError {
                native_error_code: 5
            }
        );
        assert_eq!(
            classify_io_error(false, 0),
            HidIoOutcome::PropagatedOtherError
        );
    }

    #[test]
    fn operation_names_match_provider_surface() {
        assert_eq!(plan_read(64).transport_name(), "Read");
        assert_eq!(HidOperation::Dispose.transport_name(), "Dispose");
    }
}
