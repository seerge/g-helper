//! `HardwareControl.ReadBatteryState`：充放电功率直接问电池驱动；ROG Ally 先问固件。
//! 请求的内容和次序来自 `asus_planner::hardware_control::battery_device`。

use crate::snapshot::wide;
use asus_acpi::{DeviceId, ReadOnlyAcpi, ReadOnlyBackend, dsts_battery_discharge_centi};
use asus_planner::battery::ally_battery_rate_centi;
use asus_planner::hardware_control::battery_device::{
    BatteryDeviceEnumerator, BatteryDevicePathCache, BatteryIoctl, CreateFileRequest, Guid,
    PointerWidth, query_battery_status,
};
use asus_planner::telemetry::{NativeBatteryState, battery_read_due};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    HDEVINFO, SP_DEVICE_INTERFACE_DATA, SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces,
    SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW,
};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::CreateFileW;
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::core::GUID;

struct Interfaces {
    set: HDEVINFO,
    data: SP_DEVICE_INTERFACE_DATA,
}

fn guid(guid: Guid) -> GUID {
    GUID {
        data1: guid.data1,
        data2: guid.data2,
        data3: guid.data3,
        data4: guid.data4,
    }
}

impl BatteryDeviceEnumerator for Interfaces {
    fn get_class_devs(&mut self, interface_guid: Guid, flags: u32) -> bool {
        let class = guid(interface_guid);
        self.set = unsafe { SetupDiGetClassDevsW(&class, null(), null_mut(), flags) };
        self.set != INVALID_HANDLE_VALUE as HDEVINFO
    }

    fn enum_device_interface(&mut self, interface_guid: Guid, index: u32, cb_size: u32) -> bool {
        self.data.cbSize = cb_size;
        let class = guid(interface_guid);
        unsafe { SetupDiEnumDeviceInterfaces(self.set, null(), &class, index, &mut self.data) != 0 }
    }

    fn query_detail_size(&mut self) -> u32 {
        let mut size = 0;
        unsafe {
            SetupDiGetDeviceInterfaceDetailW(
                self.set,
                &self.data,
                null_mut(),
                0,
                &mut size,
                null_mut(),
            )
        };
        size
    }

    fn get_detail(&mut self, buffer: &mut [u8]) -> bool {
        // 结构要求 4 字节对齐，字节数组没有保证，所以经过一个 u32 数组。
        let mut words = vec![0u32; buffer.len().div_ceil(4)];
        let bytes = unsafe {
            std::slice::from_raw_parts_mut(words.as_mut_ptr().cast::<u8>(), buffer.len())
        };
        bytes.copy_from_slice(buffer);
        let done = unsafe {
            SetupDiGetDeviceInterfaceDetailW(
                self.set,
                &self.data,
                bytes.as_mut_ptr().cast(),
                buffer.len() as u32,
                null_mut(),
                null_mut(),
            )
        } != 0;
        buffer.copy_from_slice(bytes);
        done
    }

    fn destroy_info_list(&mut self) {
        unsafe { SetupDiDestroyDeviceInfoList(self.set) };
    }
}

struct Device(HANDLE);

impl BatteryIoctl for Device {
    fn create_file(&mut self, path: &str, request: CreateFileRequest) -> bool {
        let path = wide(path);
        self.0 = unsafe {
            CreateFileW(
                path.as_ptr(),
                request.desired_access,
                request.share_mode,
                null(),
                request.creation_disposition,
                request.flags_and_attributes,
                null_mut(),
            )
        };
        self.0 != INVALID_HANDLE_VALUE
    }

    fn device_io_control(&mut self, code: u32, input: &[u8], output: &mut [u8]) -> bool {
        let mut returned = 0;
        unsafe {
            DeviceIoControl(
                self.0,
                code,
                input.as_ptr().cast(),
                input.len() as u32,
                output.as_mut_ptr().cast(),
                output.len() as u32,
                &mut returned,
                null_mut(),
            ) != 0
        }
    }

    fn close_handle(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

#[derive(Default)]
pub struct BatteryRate {
    path: BatteryDevicePathCache,
    last: Option<u64>,
    rate_mw: i32,
    /// 驱动报的剩余电量；没读到时为 None。
    capacity_mwh: Option<u32>,
}

impl BatteryRate {
    /// 用更准的功率和剩余电量替换 Windows 汇总出来的。电池驱动每 5 秒问一次。
    ///
    /// 源码另开任务并最多等 1 秒；这里本来就在读取线程上，而且请求里的等待时间是 0。
    pub fn apply(
        &mut self,
        state: Option<NativeBatteryState>,
        ally: bool,
        acpi: Option<&ReadOnlyBackend>,
    ) -> Option<NativeBatteryState> {
        let mut state = state?;
        if ally
            && let Some(discharge) = acpi
                .and_then(|acpi| acpi.read_dsts(DeviceId::BATTERY_DISCHARGE).ok())
                .and_then(|bytes| dsts_battery_discharge_centi(&bytes).ok()?)
        {
            state.rate_mw = i32::from(ally_battery_rate_centi(discharge)) * 10;
            return Some(state);
        }
        let now = unsafe { GetTickCount64() };
        if self
            .last
            .is_none_or(|last| battery_read_due(false, now, last))
        {
            self.last = Some(now);
            let mut interfaces = Interfaces {
                set: 0,
                data: unsafe { std::mem::zeroed() },
            };
            let path = self.path.resolve(PointerWidth::Bits64, &mut interfaces);
            let status = query_battery_status(path.as_deref(), &mut Device(null_mut()));
            // `BATTERY_UNKNOWN_RATE` 不是读数。
            self.rate_mw = status
                .map(|status| status.rate_mw)
                .filter(|rate| *rate != i32::MIN)
                .unwrap_or(0);
            self.capacity_mwh = status
                .map(|status| status.capacity_mwh)
                .filter(|capacity| !matches!(*capacity, 0 | u32::MAX));
        }
        state.rate_mw = self.rate_mw;
        state.remaining_capacity_mwh = self.capacity_mwh.unwrap_or(state.remaining_capacity_mwh);
        Some(state)
    }
}
