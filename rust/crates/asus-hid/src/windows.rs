use hidapi::{HidApi, HidDevice};
use thiserror::Error;
use windows::Win32::Devices::HumanInterfaceDevice::{
    HIDP_BUTTON_CAPS, HIDP_CAPS, HIDP_STATUS_SUCCESS, HIDP_VALUE_CAPS, HidD_FreePreparsedData,
    HidD_GetPreparsedData, HidP_Feature, HidP_GetButtonCaps, HidP_GetCaps, HidP_GetValueCaps,
    PHIDP_PREPARSED_DATA,
};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::core::PCWSTR;

use crate::{HidDeviceSummary, HidInterface};

#[derive(Debug, Error)]
pub enum HidProviderError {
    #[error("HID API failed: {0}")]
    HidApi(String),
    #[error("HID device was not found for VID {vendor_id:04X}, PID {product_id:04X}{detail}")]
    DeviceNotFound {
        vendor_id: u16,
        product_id: u16,
        detail: String,
    },
    #[error("Windows HID report capabilities could not be read: {0}")]
    Capabilities(String),
    #[error("HID timeout is outside the supported range: {0} ms")]
    InvalidTimeout(u32),
}

fn map_hid_error(error: hidapi::HidError) -> HidProviderError {
    HidProviderError::HidApi(error.to_string())
}

/// Every caller lists the devices only when it needs them.
fn hid_api() -> Result<HidApi, HidProviderError> {
    HidApi::disable_device_discovery();
    HidApi::new().map_err(map_hid_error)
}

fn listed_devices() -> Result<HidApi, HidProviderError> {
    let mut api = hid_api()?;
    api.refresh_devices().map_err(map_hid_error)?;
    Ok(api)
}

fn timeout_i32(timeout_ms: u32) -> Result<i32, HidProviderError> {
    i32::try_from(timeout_ms).map_err(|_| HidProviderError::InvalidTimeout(timeout_ms))
}

fn path_matches(path: &str, part: &str) -> bool {
    path.contains(part)
}

/// HidSharp reports device paths in lower case and the source matches parts
/// such as `mi_02&col01` case-sensitively; hidapi keeps the registry's case.
fn device_path(path: &std::ffi::CStr) -> String {
    path.to_string_lossy().to_lowercase()
}

fn find_path_device(
    api: &HidApi,
    vendor_id: u16,
    product_id: u16,
    path_part: &str,
) -> Result<hidapi::DeviceInfo, HidProviderError> {
    api.device_list()
        .find(|device| {
            device.vendor_id() == vendor_id
                && device.product_id() == product_id
                && path_matches(&device_path(device.path()), path_part)
        })
        .cloned()
        .ok_or_else(|| HidProviderError::DeviceNotFound {
            vendor_id,
            product_id,
            detail: format!(" whose path contains {path_part:?}"),
        })
}

/// Enumerate HID metadata without opening a device or sending a report.
pub fn enumerate(vendor_id: Option<u16>) -> Result<Vec<HidDeviceSummary>, HidProviderError> {
    let api = listed_devices()?;
    Ok(api
        .device_list()
        .filter(|device| vendor_id.is_none_or(|id| device.vendor_id() == id))
        .map(|device| HidDeviceSummary {
            vendor_id: device.vendor_id(),
            product_id: device.product_id(),
            path: device_path(device.path()),
            usage_page: Some(device.usage_page()),
            usage: Some(device.usage()),
        })
        .collect())
}

/// List the interfaces of one vendor with their report lengths and product
/// names. No report is sent.
pub fn interfaces(vendor_id: u16) -> Result<Vec<HidInterface>, HidProviderError> {
    let api = listed_devices()?;
    Ok(api
        .device_list()
        .filter(|device| device.vendor_id() == vendor_id)
        .map(|device| {
            let path = device_path(device.path());
            let (input, output) = with_preparsed(&path, |_, caps| {
                (caps.InputReportByteLength, caps.OutputReportByteLength)
            })
            .unwrap_or_default();
            HidInterface {
                product_id: device.product_id(),
                path,
                usage_page: device.usage_page(),
                input_length: usize::from(input),
                output_length: usize::from(output),
                product: device.product_string().unwrap_or_default().to_owned(),
            }
        })
        .collect())
}

/// Read the parsed report descriptor. The handle asks for no access rights,
/// so collections that Windows keeps to itself, such as keyboards, also work.
fn with_preparsed<R>(
    path: &str,
    read: impl FnOnce(PHIDP_PREPARSED_DATA, HIDP_CAPS) -> R,
) -> Result<R, HidProviderError> {
    let wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
    let handle = unsafe {
        CreateFileW(
            PCWSTR(wide.as_ptr()),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
    }
    .map_err(|error| HidProviderError::Capabilities(error.to_string()))?;

    let mut preparsed = PHIDP_PREPARSED_DATA(0);
    let acquired = unsafe { HidD_GetPreparsedData(handle, &mut preparsed) };
    unsafe {
        let _ = CloseHandle(handle);
    }
    if !acquired {
        return Err(HidProviderError::Capabilities(
            "HidD_GetPreparsedData returned FALSE".to_owned(),
        ));
    }
    let mut caps = HIDP_CAPS::default();
    let status = unsafe { HidP_GetCaps(preparsed, &mut caps) };
    let result = if status == HIDP_STATUS_SUCCESS {
        Ok(read(preparsed, caps))
    } else {
        Err(HidProviderError::Capabilities(format!(
            "HidP_GetCaps returned NTSTATUS 0x{:08X}",
            status.0
        )))
    };
    unsafe {
        let _ = HidD_FreePreparsedData(preparsed);
    }
    result
}

fn max_feature_report_length(path: &str) -> Result<usize, HidProviderError> {
    with_preparsed(path, |_, caps| usize::from(caps.FeatureReportByteLength))
}

/// `ReportDescriptor.TryGetReport(ReportType.Feature, id)`.
fn has_feature_report(path: &str, report_id: u8) -> bool {
    with_preparsed(path, |preparsed, caps| {
        let mut count = caps.NumberFeatureValueCaps;
        let mut values = vec![HIDP_VALUE_CAPS::default(); usize::from(count)];
        let found = count > 0
            && unsafe {
                HidP_GetValueCaps(HidP_Feature, values.as_mut_ptr(), &mut count, preparsed)
            } == HIDP_STATUS_SUCCESS
            && values.iter().any(|value| value.ReportID == report_id);
        let mut count = caps.NumberFeatureButtonCaps;
        let mut buttons = vec![HIDP_BUTTON_CAPS::default(); usize::from(count)];
        found
            || (count > 0
                && unsafe {
                    HidP_GetButtonCaps(HidP_Feature, buttons.as_mut_ptr(), &mut count, preparsed)
                } == HIDP_STATUS_SUCCESS
                && buttons.iter().any(|button| button.ReportID == report_id))
    })
    .unwrap_or(false)
}

fn find_feature_device(
    api: &HidApi,
    vendor_id: u16,
    product_ids: &[u16],
    minimum_feature_report_length: usize,
) -> Result<hidapi::DeviceInfo, HidProviderError> {
    for device in api.device_list().filter(|device| {
        device.vendor_id() == vendor_id && product_ids.contains(&device.product_id())
    }) {
        let path = device_path(device.path());
        if max_feature_report_length(&path)? >= minimum_feature_report_length {
            return Ok(device.clone());
        }
    }
    Err(HidProviderError::DeviceNotFound {
        vendor_id,
        product_id: product_ids.first().copied().unwrap_or_default(),
        detail: format!(" with feature report length >= {minimum_feature_report_length}"),
    })
}

/// A Windows HID stream with the operation surface used by `WindowsUsbProvider`.
pub struct WindowsHidProvider {
    device: HidDevice,
    read_timeout_ms: u32,
    write_timeout_ms: u32,
    feature_length: usize,
}

impl WindowsHidProvider {
    /// Open the first device whose path contains `path_part`, preserving the
    /// source's case-sensitive `String.Contains` selection.
    pub fn open_by_path(
        vendor_id: u16,
        product_id: u16,
        path_part: &str,
        timeout_ms: u32,
    ) -> Result<Self, HidProviderError> {
        let api = listed_devices()?;
        let info = find_path_device(&api, vendor_id, product_id, path_part)?;
        let device = info.open_device(&api).map_err(map_hid_error)?;
        Ok(Self {
            device,
            read_timeout_ms: timeout_ms,
            write_timeout_ms: timeout_ms,
            feature_length: max_feature_report_length(&device_path(info.path())).unwrap_or(0),
        })
    }

    /// Open the interface with exactly this path, without listing devices.
    pub fn open_path(path: &str, timeout_ms: u32) -> Result<Self, HidProviderError> {
        let api = hid_api()?;
        let name = std::ffi::CString::new(path)
            .map_err(|error| HidProviderError::HidApi(error.to_string()))?;
        Ok(Self {
            device: api.open_path(&name).map_err(map_hid_error)?,
            read_timeout_ms: timeout_ms,
            write_timeout_ms: timeout_ms,
            feature_length: max_feature_report_length(path).unwrap_or(0),
        })
    }

    /// Open the first device among `product_ids` whose Windows HID capabilities report at least
    /// `minimum_feature_report_length` bytes.
    pub fn open_by_feature_report_length(
        vendor_id: u16,
        product_ids: &[u16],
        minimum_feature_report_length: usize,
    ) -> Result<Self, HidProviderError> {
        let api = listed_devices()?;
        let info =
            find_feature_device(&api, vendor_id, product_ids, minimum_feature_report_length)?;
        let device = info.open_device(&api).map_err(map_hid_error)?;
        Ok(Self {
            device,
            read_timeout_ms: 0,
            write_timeout_ms: 0,
            feature_length: max_feature_report_length(&device_path(info.path())).unwrap_or(0),
        })
    }

    /// Open every device among `product_ids` whose descriptor has a feature
    /// report with `report_id`. Devices that cannot be opened are left out.
    pub fn open_by_feature_report(
        vendor_id: u16,
        product_ids: &[u16],
        report_id: u8,
        timeout_ms: u32,
    ) -> Result<Vec<(u16, Self)>, HidProviderError> {
        let api = listed_devices()?;
        Ok(api
            .device_list()
            .filter(|info| {
                info.vendor_id() == vendor_id
                    && product_ids.contains(&info.product_id())
                    && has_feature_report(&device_path(info.path()), report_id)
            })
            .filter_map(|info| {
                let device = info.open_device(&api).ok()?;
                Some((
                    info.product_id(),
                    Self {
                        device,
                        read_timeout_ms: timeout_ms,
                        write_timeout_ms: timeout_ms,
                        feature_length: max_feature_report_length(&device_path(info.path()))
                            .unwrap_or(0),
                    },
                ))
            })
            .collect())
    }

    /// `GetMaxFeatureReportLength`; 0 when Windows does not report it.
    pub fn feature_length(&self) -> usize {
        self.feature_length
    }

    /// Usage page and usage of the opened collection, as HidSharp combines them.
    pub fn usage(&self) -> Option<u32> {
        let info = self.device.get_device_info().ok()?;
        Some(u32::from(info.usage_page()) << 16 | u32::from(info.usage()))
    }

    pub fn set(&self, data: &[u8]) -> Result<(), HidProviderError> {
        self.device.send_feature_report(data).map_err(map_hid_error)
    }

    pub fn get(&self, seed: &[u8]) -> Result<Vec<u8>, HidProviderError> {
        let mut data = seed.to_vec();
        self.device
            .get_feature_report(&mut data)
            .map_err(map_hid_error)?;
        Ok(data)
    }

    pub fn read(&self, buffer: &mut [u8]) -> Result<usize, HidProviderError> {
        self.device
            .read_timeout(buffer, timeout_i32(self.read_timeout_ms)?)
            .map_err(map_hid_error)
    }

    /// Read one input report laid out as HidSharp returns it: byte 0 is the
    /// report ID. hidapi strips a leading report ID of 0 on Windows, so for
    /// report ID 0 the payload is read into `buffer[1..]` and `buffer[0]` is
    /// set to 0. A return of 0 means the read timed out.
    pub fn read_report(&self, buffer: &mut [u8], report_id: u8) -> Result<usize, HidProviderError> {
        let timeout = timeout_i32(self.read_timeout_ms)?;
        crate::read_report_with(buffer, report_id, |target| {
            self.device
                .read_timeout(target, timeout)
                .map_err(map_hid_error)
        })
    }

    /// Return a report that is already queued, or 0 without waiting.
    pub fn read_queued(&self, buffer: &mut [u8]) -> Result<usize, HidProviderError> {
        self.device.read_timeout(buffer, 0).map_err(map_hid_error)
    }

    /// Drain until the HID API reports the one-millisecond timeout. hidapi
    /// returns `Ok(0)` on timeout, so that ends the drain as well as an error.
    pub fn drain(&self, packet_size: usize) -> Result<(), HidProviderError> {
        let mut buffer = vec![0u8; packet_size];
        crate::drain_with(|| {
            self.device
                .read_timeout(&mut buffer, 1)
                .map_err(map_hid_error)
        });
        Ok(())
    }

    pub fn write(&self, data: &[u8]) -> Result<usize, HidProviderError> {
        let _ = self.write_timeout_ms;
        self.device.write(data).map_err(map_hid_error)
    }
}
