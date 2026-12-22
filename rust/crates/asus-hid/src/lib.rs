//! Windows HID transport used by the upstream G-Helper peripheral and Anime
//! Matrix providers.
//!
//! This crate is a transport adapter. It does not discover or change a device
//! on construction unless the caller explicitly invokes one of the `open_*`
//! methods. The application may enumerate metadata through `enumerate` during
//! its read-only refresh path, while device opening and report I/O stay behind
//! explicit calls.

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HidDeviceSummary {
    pub vendor_id: u16,
    pub product_id: u16,
    pub path: String,
    pub usage_page: Option<u16>,
    pub usage: Option<u16>,
}

/// One HID interface with what is needed to choose among several.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HidInterface {
    pub product_id: u16,
    pub path: String,
    pub usage_page: u16,
    pub input_length: usize,
    pub output_length: usize,
    pub product: String,
}

#[cfg(windows)]
mod windows;

#[cfg(windows)]
pub use windows::{HidProviderError, WindowsHidProvider, enumerate, interfaces};

#[cfg(not(windows))]
#[derive(Debug, thiserror::Error)]
#[error("Windows HID transport is unavailable on this target")]
pub struct HidProviderError;

#[cfg(not(windows))]
pub struct WindowsHidProvider;

#[cfg(not(windows))]
pub fn enumerate(_vendor_id: Option<u16>) -> Result<Vec<HidDeviceSummary>, HidProviderError> {
    Err(HidProviderError)
}

/// Upper bound on queued reports discarded by one drain, so a device that
/// keeps streaming input reports cannot hold the caller forever.
pub const MAX_DRAIN_REPORTS: usize = 64;

/// Discard queued input reports until a read times out (`Ok(0)`), fails, or
/// `MAX_DRAIN_REPORTS` reports were discarded. Returns the discarded count.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn drain_with<E>(mut read: impl FnMut() -> Result<usize, E>) -> usize {
    let mut drained = 0;
    while drained < MAX_DRAIN_REPORTS {
        match read() {
            Ok(0) | Err(_) => break,
            Ok(_) => drained += 1,
        }
    }
    drained
}

/// Lay out one input report as HidSharp does, with the report ID in byte 0.
/// hidapi on Windows drops a leading report ID of 0, so for report ID 0 the
/// payload goes to `buffer[1..]`. A return of 0 still means a timeout.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn read_report_with<E>(
    buffer: &mut [u8],
    report_id: u8,
    read: impl FnOnce(&mut [u8]) -> Result<usize, E>,
) -> Result<usize, E> {
    if report_id != 0 || buffer.is_empty() {
        return read(buffer);
    }
    buffer[0] = 0;
    match read(&mut buffer[1..])? {
        0 => Ok(0),
        bytes => Ok(bytes + 1),
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_DRAIN_REPORTS, drain_with, read_report_with};

    #[test]
    fn drain_stops_on_timeout_error_or_limit() {
        let mut queued = [5usize, 5, 0, 5].into_iter();
        assert_eq!(drain_with(|| Ok::<_, ()>(queued.next().unwrap_or(0))), 2);
        assert_eq!(drain_with(|| Err::<usize, _>(())), 0);
        let mut calls = 0;
        assert_eq!(
            drain_with(|| {
                calls += 1;
                Ok::<_, ()>(65)
            }),
            MAX_DRAIN_REPORTS
        );
        assert_eq!(calls, MAX_DRAIN_REPORTS);
    }

    #[test]
    fn report_id_zero_is_restored_at_byte_zero() {
        let mut buffer = [0xaa; 6];
        let read = read_report_with(&mut buffer, 0, |target| {
            assert_eq!(target.len(), 5);
            target[..3].copy_from_slice(&[0x12, 0x07, 0x50]);
            Ok::<_, ()>(3)
        });
        assert_eq!(read, Ok(4));
        assert_eq!(&buffer[..4], &[0x00, 0x12, 0x07, 0x50]);

        let mut timeout = [0xaa; 4];
        assert_eq!(read_report_with(&mut timeout, 0, |_| Ok::<_, ()>(0)), Ok(0));
    }

    #[test]
    fn nonzero_report_id_is_passed_through() {
        let mut buffer = [0u8; 4];
        let read = read_report_with(&mut buffer, 3, |target| {
            assert_eq!(target.len(), 4);
            target.copy_from_slice(&[0x03, 0x12, 0x07, 0x00]);
            Ok::<_, ()>(4)
        });
        assert_eq!(read, Ok(4));
        assert_eq!(buffer, [0x03, 0x12, 0x07, 0x00]);
        assert_eq!(read_report_with(&mut [], 0, |_| Ok::<_, ()>(0)), Ok(0));
    }
}
