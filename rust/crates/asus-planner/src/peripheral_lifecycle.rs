//! Pure lifecycle plans for the keyboard and headset HID wrappers.
//!
//! The source classes still own HID enumeration, callbacks, audio handlers and
//! disposal. This module fixes their observable ordering without opening a
//! device.

pub mod provider;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PeripheralKind {
    Keyboard,
    Headset,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LifecycleStep {
    RestoreProfile,
    Enumerate,
    RequireCandidate,
    FilterVendorProduct,
    FilterKeyboardOutputLength,
    PreferKeyboardVendorUsage,
    FilterHeadsetOutputLength,
    PreferHeadsetUsagePage,
    DisposeCandidate,
    OpenCandidate(usize),
    ProbeKeyboardInterface(usize),
    SelectCandidate(usize),
    SelectFirstCandidate,
    SubscribeDeviceChanges,
    StartKeyboardEventListener,
    ReadBattery,
    SignalDisconnect,
    StopKeyboardEventListener,
    UnsubscribeDeviceChanges,
    DisposeProvider,
}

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

/// Build the source-equivalent `AsusKeyboard.SetProvider` plan. Each entry is
/// the result of `ProbeInterface` for one candidate. A single candidate skips
/// probing, while a multi-candidate device falls back to its first interface.
pub fn keyboard_provider_plan(probe_results: &[bool]) -> Vec<LifecycleStep> {
    if probe_results.is_empty() {
        return vec![
            LifecycleStep::Enumerate,
            LifecycleStep::FilterKeyboardOutputLength,
            LifecycleStep::PreferKeyboardVendorUsage,
            LifecycleStep::RequireCandidate,
        ];
    }
    if probe_results.len() == 1 {
        return vec![
            LifecycleStep::Enumerate,
            LifecycleStep::FilterKeyboardOutputLength,
            LifecycleStep::PreferKeyboardVendorUsage,
            LifecycleStep::OpenCandidate(0),
            LifecycleStep::SelectCandidate(0),
        ];
    }

    let mut steps = vec![
        LifecycleStep::Enumerate,
        LifecycleStep::FilterKeyboardOutputLength,
        LifecycleStep::PreferKeyboardVendorUsage,
    ];
    for (index, answered) in probe_results.iter().copied().enumerate() {
        steps.extend([
            LifecycleStep::DisposeCandidate,
            LifecycleStep::OpenCandidate(index),
            LifecycleStep::ProbeKeyboardInterface(index),
        ]);
        if answered {
            steps.push(LifecycleStep::SelectCandidate(index));
            return steps;
        }
    }
    steps.extend([
        LifecycleStep::DisposeCandidate,
        LifecycleStep::OpenCandidate(0),
        LifecycleStep::SelectFirstCandidate,
    ]);
    steps
}

pub fn keyboard_connect_plan(test_mode: bool, probe_results: &[bool]) -> Vec<LifecycleStep> {
    let mut steps = vec![LifecycleStep::RestoreProfile];
    if test_mode {
        return steps;
    }
    steps.extend(keyboard_provider_plan(probe_results));
    if !probe_results.is_empty() {
        steps.push(LifecycleStep::SubscribeDeviceChanges);
    }
    steps
}

/// Build the fixed `AsusHeadset.SetProvider` and `Connect` ordering.
pub fn headset_connect_plan(test_mode: bool) -> Vec<LifecycleStep> {
    if test_mode {
        return Vec::new();
    }
    vec![
        LifecycleStep::Enumerate,
        LifecycleStep::FilterVendorProduct,
        LifecycleStep::FilterHeadsetOutputLength,
        LifecycleStep::PreferHeadsetUsagePage,
        LifecycleStep::RequireCandidate,
        LifecycleStep::OpenCandidate(0),
        LifecycleStep::SubscribeDeviceChanges,
    ]
}

pub fn device_change_plan(kind: PeripheralKind, connected: bool) -> Vec<LifecycleStep> {
    if connected {
        vec![LifecycleStep::ReadBattery]
    } else {
        match kind {
            PeripheralKind::Keyboard | PeripheralKind::Headset => {
                vec![LifecycleStep::SignalDisconnect]
            }
        }
    }
}

pub fn dispose_plan(kind: PeripheralKind) -> Vec<LifecycleStep> {
    match kind {
        PeripheralKind::Keyboard => vec![
            LifecycleStep::StopKeyboardEventListener,
            LifecycleStep::UnsubscribeDeviceChanges,
            LifecycleStep::DisposeProvider,
        ],
        PeripheralKind::Headset => vec![
            LifecycleStep::UnsubscribeDeviceChanges,
            LifecycleStep::DisposeProvider,
        ],
    }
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
    fn keyboard_provider_probes_candidates_and_defaults_to_first() {
        assert_eq!(
            keyboard_provider_plan(&[false, true]),
            vec![
                LifecycleStep::Enumerate,
                LifecycleStep::FilterKeyboardOutputLength,
                LifecycleStep::PreferKeyboardVendorUsage,
                LifecycleStep::DisposeCandidate,
                LifecycleStep::OpenCandidate(0),
                LifecycleStep::ProbeKeyboardInterface(0),
                LifecycleStep::DisposeCandidate,
                LifecycleStep::OpenCandidate(1),
                LifecycleStep::ProbeKeyboardInterface(1),
                LifecycleStep::SelectCandidate(1),
            ]
        );
        assert_eq!(
            keyboard_provider_plan(&[false, false]),
            vec![
                LifecycleStep::Enumerate,
                LifecycleStep::FilterKeyboardOutputLength,
                LifecycleStep::PreferKeyboardVendorUsage,
                LifecycleStep::DisposeCandidate,
                LifecycleStep::OpenCandidate(0),
                LifecycleStep::ProbeKeyboardInterface(0),
                LifecycleStep::DisposeCandidate,
                LifecycleStep::OpenCandidate(1),
                LifecycleStep::ProbeKeyboardInterface(1),
                LifecycleStep::DisposeCandidate,
                LifecycleStep::OpenCandidate(0),
                LifecycleStep::SelectFirstCandidate,
            ]
        );
        assert_eq!(
            keyboard_provider_plan(&[false]),
            vec![
                LifecycleStep::Enumerate,
                LifecycleStep::FilterKeyboardOutputLength,
                LifecycleStep::PreferKeyboardVendorUsage,
                LifecycleStep::OpenCandidate(0),
                LifecycleStep::SelectCandidate(0),
            ]
        );
    }

    #[test]
    fn connect_plans_keep_test_mode_and_not_found_boundaries() {
        assert_eq!(
            keyboard_connect_plan(true, &[]),
            vec![LifecycleStep::RestoreProfile]
        );
        assert_eq!(
            keyboard_connect_plan(false, &[]),
            vec![
                LifecycleStep::RestoreProfile,
                LifecycleStep::Enumerate,
                LifecycleStep::FilterKeyboardOutputLength,
                LifecycleStep::PreferKeyboardVendorUsage,
                LifecycleStep::RequireCandidate,
            ]
        );
        assert_eq!(headset_connect_plan(true), Vec::<LifecycleStep>::new());
    }

    #[test]
    fn headset_connect_keeps_filter_order_and_change_handlers_are_read_only() {
        assert_eq!(
            headset_connect_plan(false),
            vec![
                LifecycleStep::Enumerate,
                LifecycleStep::FilterVendorProduct,
                LifecycleStep::FilterHeadsetOutputLength,
                LifecycleStep::PreferHeadsetUsagePage,
                LifecycleStep::RequireCandidate,
                LifecycleStep::OpenCandidate(0),
                LifecycleStep::SubscribeDeviceChanges,
            ]
        );
        assert_eq!(
            device_change_plan(PeripheralKind::Headset, true),
            vec![LifecycleStep::ReadBattery]
        );
        assert_eq!(
            device_change_plan(PeripheralKind::Keyboard, false),
            vec![LifecycleStep::SignalDisconnect]
        );
    }

    #[test]
    fn dispose_order_matches_keyboard_and_headset_overrides() {
        assert_eq!(
            dispose_plan(PeripheralKind::Keyboard),
            vec![
                LifecycleStep::StopKeyboardEventListener,
                LifecycleStep::UnsubscribeDeviceChanges,
                LifecycleStep::DisposeProvider,
            ]
        );
        assert_eq!(
            dispose_plan(PeripheralKind::Headset),
            vec![
                LifecycleStep::UnsubscribeDeviceChanges,
                LifecycleStep::DisposeProvider,
            ]
        );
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
