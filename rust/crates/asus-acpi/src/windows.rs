//! Windows-only ATKACPI read-only and gated write backends.
//!
//! This module requests `GENERIC_READ` only. It does not call the upstream
//! `DEVS`, `INIT`, or watchdog methods. The write handle is separate and is
//! created only by the gated coordinator; it accepts `DEVS` and `INIT`. All unsafe FFI is isolated here.

use std::ffi::c_void;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{
    CloseHandle, GENERIC_READ, GENERIC_WRITE, GetLastError, HANDLE, INVALID_HANDLE_VALUE,
    WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::ProcessStatus::K32EnumProcesses;
use windows_sys::Win32::System::Threading::{
    CreateMutexW, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    ReleaseMutex, WaitForSingleObject,
};

use crate::{
    ACPI_CONTROL_CODE, ATKACPI_PATH, AcpiControlRequest, AcpiError, AcpiProbe, AcpiTransport,
    AcpiWriteIo, AcpiWriteRequest, DSTS_METHOD_ID, DSTS_OUTPUT_SIZE, DeviceId, ReadOnlyAcpi,
    WriteAuthority,
};

fn dsts_request(device: DeviceId, status: u32) -> [u8; 16] {
    let mut args = [0u8; 8];
    args[..4].copy_from_slice(&device.raw().to_le_bytes());
    args[4..].copy_from_slice(&status.to_le_bytes());
    let mut input = [0u8; 16];
    input[..4].copy_from_slice(&DSTS_METHOD_ID.to_le_bytes());
    input[4..8].copy_from_slice(&(args.len() as u32).to_le_bytes());
    input[8..].copy_from_slice(&args);
    input
}

fn dsts_large_request(device: DeviceId, extra_input_len: usize) -> Vec<u8> {
    let args_len = 4 + extra_input_len;
    let mut input = vec![0u8; 8 + args_len];
    input[..4].copy_from_slice(&DSTS_METHOD_ID.to_le_bytes());
    input[4..8].copy_from_slice(&(args_len as u32).to_le_bytes());
    input[8..12].copy_from_slice(&device.raw().to_le_bytes());
    input
}

pub struct WindowsAcpi {
    handle: isize,
}

impl WindowsAcpi {
    pub fn open_read_only() -> Result<Self, AcpiError> {
        let path: Vec<u16> = ATKACPI_PATH.encode_utf16().chain([0]).collect();
        let handle = unsafe {
            CreateFileW(
                path.as_ptr(),
                GENERIC_READ,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                null_mut(),
            )
        };

        if handle == INVALID_HANDLE_VALUE || handle.is_null() {
            return Err(AcpiError::DriverUnavailable(last_error_message()));
        }

        Ok(Self {
            handle: handle as isize,
        })
    }

    fn handle(&self) -> HANDLE {
        self.handle as HANDLE
    }
}

/// Windows ATKACPI writer used only after a `WriteAuthority` has been created.
/// The application does not open this handle during its read-only startup path.
pub struct WindowsAcpiWriter {
    handle: isize,
    _write_lease: CrossProcessWriteLease,
}

const WRITE_MUTEX_NAME: &str = "Global\\AsusLaptopControlRustAcpiWriter";

pub(crate) struct CrossProcessWriteLease {
    handle: isize,
}

impl CrossProcessWriteLease {
    fn acquire() -> Result<Self, AcpiError> {
        let name: Vec<u16> = WRITE_MUTEX_NAME.encode_utf16().chain([0]).collect();
        let handle = unsafe { CreateMutexW(null(), 0, name.as_ptr()) };
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            return Err(AcpiError::WriteLockUnavailable(last_error_message()));
        }

        let wait = unsafe { WaitForSingleObject(handle, 0) };
        if matches!(wait, WAIT_OBJECT_0 | WAIT_ABANDONED) {
            return Ok(Self {
                handle: handle as isize,
            });
        }

        unsafe {
            let _ = CloseHandle(handle);
        }
        if wait == WAIT_TIMEOUT {
            Err(AcpiError::WriteLockUnavailable(
                "another process owns the ASUS ACPI write lock".to_owned(),
            ))
        } else {
            Err(AcpiError::WriteLockUnavailable(format!(
                "WaitForSingleObject returned 0x{wait:08X}"
            )))
        }
    }
}

/// The write lock, granted only while no other ASUS control program runs.
pub(crate) fn exclusive_writer() -> Result<CrossProcessWriteLease, AcpiError> {
    let write_lease = CrossProcessWriteLease::acquire()?;
    if let Some(found) = running_foreign_writer()? {
        return Err(AcpiError::ForeignWriterRunning(found));
    }
    Ok(write_lease)
}

impl Drop for CrossProcessWriteLease {
    fn drop(&mut self) {
        unsafe {
            let handle = self.handle as HANDLE;
            let _ = ReleaseMutex(handle);
            let _ = CloseHandle(handle);
        }
    }
}

impl WindowsAcpiWriter {
    pub(crate) fn open_write(_authority: &WriteAuthority) -> Result<Self, AcpiError> {
        let write_lease = exclusive_writer()?;
        let path: Vec<u16> = ATKACPI_PATH.encode_utf16().chain([0]).collect();
        let handle = unsafe {
            CreateFileW(
                path.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                null_mut(),
            )
        };

        if handle == INVALID_HANDLE_VALUE || handle.is_null() {
            return Err(AcpiError::DriverUnavailable(last_error_message()));
        }

        Ok(Self {
            handle: handle as isize,
            _write_lease: write_lease,
        })
    }

    fn handle(&self) -> HANDLE {
        self.handle as HANDLE
    }
}

/// 枚举进程，找到 `FOREIGN_WRITER_IMAGES` 中的任一程序就返回“映像名 (PID)”。
/// 无法打开的进程（权限不足或已退出）跳过；枚举本身失败则拒绝写入。
pub fn running_foreign_writer() -> Result<Option<String>, AcpiError> {
    let mut pids = vec![0u32; 4096];
    let mut needed = 0u32;
    let ok = unsafe {
        K32EnumProcesses(
            pids.as_mut_ptr(),
            (pids.len() * size_of::<u32>()) as u32,
            &mut needed,
        )
    };
    if ok == 0 {
        return Err(AcpiError::WriteLockUnavailable(format!(
            "process enumeration failed: {}",
            last_error_message()
        )));
    }
    pids.truncate(needed as usize / size_of::<u32>());
    for pid in pids.into_iter().filter(|pid| *pid != 0) {
        let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if process.is_null() {
            continue;
        }
        let mut buffer = [0u16; 1024];
        let mut length = buffer.len() as u32;
        let ok =
            unsafe { QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut length) };
        unsafe {
            let _ = CloseHandle(process);
        }
        if ok == 0 {
            continue;
        }
        let path = String::from_utf16_lossy(&buffer[..length as usize]);
        if let Some(image) = crate::foreign_writer_image(&path) {
            return Ok(Some(format!("{image} (PID {pid})")));
        }
    }
    Ok(None)
}

impl Drop for WindowsAcpiWriter {
    fn drop(&mut self) {
        if self.handle != 0 && self.handle != -1 {
            unsafe {
                let _ = CloseHandle(self.handle());
            }
        }
    }
}

impl AcpiWriteIo for WindowsAcpiWriter {
    fn read_dsts(&mut self, device: DeviceId) -> Result<Vec<u8>, AcpiError> {
        let input = dsts_request(device, 0);
        self.call(device, &input)
    }

    fn execute(&mut self, request: &AcpiWriteRequest) -> Result<Vec<u8>, AcpiError> {
        self.call(request_device(request)?, &request.envelope())
    }
}

impl AcpiTransport for WindowsAcpiWriter {
    fn control(&mut self, request: &AcpiControlRequest) -> Result<Vec<u8>, AcpiError> {
        if request.input.len() < 12 {
            return Err(AcpiError::DriverUnavailable(
                "ACPI control input is shorter than a method envelope".to_owned(),
            ));
        }
        let device = DeviceId::new(u32::from_le_bytes(
            request.input[8..12]
                .try_into()
                .expect("checked four-byte device id"),
        ));
        self.call_with_output(device, &request.input, request.output_size)
    }
}

impl WindowsAcpiWriter {
    fn call(&self, device: DeviceId, input: &[u8]) -> Result<Vec<u8>, AcpiError> {
        self.call_with_output(device, input, DSTS_OUTPUT_SIZE)
    }

    fn call_with_output(
        &self,
        device: DeviceId,
        input: &[u8],
        output_size: usize,
    ) -> Result<Vec<u8>, AcpiError> {
        let mut output = vec![0u8; output_size];
        let mut returned = 0u32;
        let ok = unsafe {
            DeviceIoControl(
                self.handle(),
                ACPI_CONTROL_CODE,
                input.as_ptr() as *const c_void,
                input.len() as u32,
                output.as_mut_ptr() as *mut c_void,
                output.len() as u32,
                &mut returned,
                null_mut(),
            )
        };
        if ok == 0 {
            return Err(AcpiError::DriverUnavailable(format!(
                "ACPI 0x{:08X}: {}",
                device.raw(),
                last_error_message()
            )));
        }
        let _ = returned;
        Ok(output)
    }
}

fn request_device(request: &AcpiWriteRequest) -> Result<DeviceId, AcpiError> {
    // `INIT` carries eight zero bytes, so it reports device 0.
    let known = [crate::DEVS_METHOD_ID, crate::INIT_METHOD_ID].contains(&request.method_id);
    if !known || request.args.len() < 4 {
        return Err(AcpiError::DriverUnavailable(
            "write request is not a DEVS or INIT request".to_owned(),
        ));
    }
    Ok(DeviceId::new(u32::from_le_bytes(
        request.args[..4]
            .try_into()
            .expect("validated four-byte device id"),
    )))
}

impl Drop for WindowsAcpi {
    fn drop(&mut self) {
        if self.handle != 0 && self.handle != -1 {
            unsafe {
                let _ = CloseHandle(self.handle());
            }
        }
    }
}

impl ReadOnlyAcpi for WindowsAcpi {
    fn probe(&self) -> Result<AcpiProbe, AcpiError> {
        Ok(AcpiProbe {
            device_path: ATKACPI_PATH,
            available: true,
            write_enabled: false,
            notes: vec![String::from(
                "Opened ATKACPI with GENERIC_READ; only DSTS reads are enabled",
            )],
        })
    }

    fn read_dsts(&self, device: DeviceId) -> Result<Vec<u8>, AcpiError> {
        self.read_dsts_with_status(device, 0)
    }

    fn read_dsts_with_status(&self, device: DeviceId, status: u32) -> Result<Vec<u8>, AcpiError> {
        // The C# baseline sends an 8-byte little-endian argument containing the
        // device id and status, wrapped in the DSTS method envelope.
        let input = dsts_request(device, status);
        self.call_read(device, &input, DSTS_OUTPUT_SIZE)
    }

    fn read_dsts_large(
        &self,
        device: DeviceId,
        extra_input_len: usize,
        output_size: usize,
    ) -> Result<Vec<u8>, AcpiError> {
        // Port of upstream DeviceGetLarge(DeviceID, extraIn=8, outSize=64).
        let input = dsts_large_request(device, extra_input_len);
        self.call_read(device, &input, output_size)
    }
}

impl AcpiTransport for WindowsAcpi {
    fn control(&mut self, request: &AcpiControlRequest) -> Result<Vec<u8>, AcpiError> {
        if !matches!(
            request.control_code,
            ACPI_CONTROL_CODE | crate::LISTENER_REGISTER_CODE | crate::LISTENER_POLL_CODE
        ) {
            return Err(AcpiError::DriverUnavailable(
                "read-only transport rejected an unsupported control code".to_owned(),
            ));
        }
        let device = if request.input.len() >= 12 {
            DeviceId::new(u32::from_le_bytes(
                request.input[8..12]
                    .try_into()
                    .expect("checked four-byte device id"),
            ))
        } else {
            DeviceId::new(0)
        };
        self.call_control_read(
            request.control_code,
            device,
            &request.input,
            request.output_size,
        )
    }
}

impl WindowsAcpi {
    fn call_read(
        &self,
        device: DeviceId,
        input: &[u8],
        output_size: usize,
    ) -> Result<Vec<u8>, AcpiError> {
        self.call_control_read(ACPI_CONTROL_CODE, device, input, output_size)
    }

    fn call_control_read(
        &self,
        control_code: u32,
        device: DeviceId,
        input: &[u8],
        output_size: usize,
    ) -> Result<Vec<u8>, AcpiError> {
        let mut output = vec![0u8; output_size];
        let mut returned = 0u32;

        let ok = unsafe {
            DeviceIoControl(
                self.handle(),
                control_code,
                input.as_ptr() as *const c_void,
                input.len() as u32,
                output.as_mut_ptr() as *mut c_void,
                output_size as u32,
                &mut returned,
                null_mut(),
            )
        };

        if ok == 0 {
            return Err(AcpiError::DriverUnavailable(format!(
                "ACPI control 0x{control_code:08X} for 0x{:08X}: {}",
                device.raw(),
                last_error_message()
            )));
        }

        // Keep the fixed 16-byte shape used by the C# baseline's out buffer so
        // byte-for-byte traces remain comparable.
        let _ = returned;
        Ok(output)
    }
}

fn last_error_message() -> String {
    let code = unsafe { GetLastError() } as i32;
    std::io::Error::from_raw_os_error(code).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dsts_request_matches_csharp_envelope() {
        let request = dsts_request(DeviceId::new(0x0012_0075), 0x0000_0002);
        assert_eq!(&request[..4], &DSTS_METHOD_ID.to_le_bytes());
        assert_eq!(&request[4..8], &8u32.to_le_bytes());
        assert_eq!(&request[8..12], &0x0012_0075u32.to_le_bytes());
        assert_eq!(&request[12..], &2u32.to_le_bytes());
    }

    #[test]
    fn dsts_large_request_matches_csharp_device_get_large() {
        let request = dsts_large_request(DeviceId::new(0x0006_00C4), 8);
        assert_eq!(request.len(), 20);
        assert_eq!(&request[..4], &DSTS_METHOD_ID.to_le_bytes());
        assert_eq!(&request[4..8], &12u32.to_le_bytes());
        assert_eq!(&request[8..12], &0x0006_00C4u32.to_le_bytes());
        assert_eq!(&request[12..], &[0u8; 8]);
    }
}
