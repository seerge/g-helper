//! Pure lifecycle plans for the keyboard and headset HID wrappers.
//!
//! The source classes still own HID enumeration, callbacks, audio handlers and
//! disposal. This module fixes their observable ordering without opening a
//! device.

pub mod provider;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HidInterfaceObservation {
    pub vendor_id: u16,
    pub product_id: u16,
    pub path: String,
    pub max_output_report_length: usize,
    pub usage_pages: Vec<u16>,
}

/// Preserve `AsusKeyboard.FindVendorDevices`'s vendor-usage preference and
/// path override. The returned indexes refer to the supplied observations.
pub fn keyboard_candidate_indices(
    vendor_id: u16,
    product_id: u16,
    path_contains: Option<&str>,
    devices: &[HidInterfaceObservation],
) -> Vec<usize> {
    let mut vendor = Vec::new();
    let mut others = Vec::new();
    for (index, device) in devices.iter().enumerate() {
        if device.vendor_id != vendor_id || device.product_id != product_id {
            continue;
        }
        if let Some(path) = path_contains {
            if device.path.contains(path) {
                vendor.push(index);
            }
            continue;
        }
        if device.max_output_report_length < 64 {
            continue;
        }
        if device.usage_pages.contains(&0xff00) {
            vendor.push(index);
        } else {
            others.push(index);
        }
    }
    vendor.extend(others);
    vendor
}

/// Preserve `AsusHeadset.FindVendorDevice`'s first matching control interface.
pub fn headset_candidate_index(
    vendor_id: u16,
    product_id: u16,
    packet_size: usize,
    usage_page: u16,
    devices: &[HidInterfaceObservation],
) -> Option<usize> {
    devices.iter().enumerate().find_map(|(index, device)| {
        (device.vendor_id == vendor_id
            && device.product_id == product_id
            && device.max_output_report_length >= packet_size
            && device.usage_pages.contains(&usage_page))
        .then_some(index)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hid(path: &str, output_length: usize, usage_pages: &[u16]) -> HidInterfaceObservation {
        HidInterfaceObservation {
            vendor_id: 0x0b05,
            product_id: 0x1943,
            path: path.to_owned(),
            max_output_report_length: output_length,
            usage_pages: usage_pages.to_vec(),
        }
    }

    #[test]
    fn keyboard_candidates_prefer_vendor_usage_and_keep_fallback_order() {
        let devices = [
            hid("other", 64, &[0x0001]),
            hid("small", 32, &[0xff00]),
            hid("vendor", 64, &[0xff00]),
        ];
        assert_eq!(
            keyboard_candidate_indices(0x0b05, 0x1943, None, &devices),
            vec![2, 0]
        );
        assert_eq!(
            keyboard_candidate_indices(0x0b05, 0x1943, Some("other"), &devices),
            vec![0]
        );
    }

    #[test]
    fn headset_candidate_requires_packet_length_and_usage_page() {
        let devices = [
            hid("short", 63, &[0xff00]),
            hid("wrong-usage", 64, &[0x0001]),
            hid("control", 64, &[0xff00]),
        ];
        assert_eq!(
            headset_candidate_index(0x0b05, 0x1943, 64, 0xff00, &devices),
            Some(2)
        );
        assert_eq!(
            headset_candidate_index(0x0b05, 0x1943, 65, 0xff00, &devices),
            None
        );
    }
}
