//! `GetNativeBatteryState`、`GetBatteryDevicePath`、`QueryBatteryStatus` 的
//! 请求布局、SetupDi 枚举顺序、IOCTL 缓冲区和进程级路径缓存。

use crate::telemetry::{
    BATTERY_STATUS_BYTES, BatteryStatus, NativeBatteryState, SYSTEM_BATTERY_STATE_BYTES,
};

/// `CallNtPowerInformation` 的 `SystemBatteryState` 信息级别。
pub const SYSTEM_BATTERY_STATE_LEVEL: i32 = 5;
/// `CallNtPowerInformation` 成功状态（STATUS_SUCCESS）。
pub const NT_STATUS_SUCCESS: u32 = 0;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PowerInformationRequest {
    pub information_level: i32,
    pub input_length: u32,
    pub output_length: u32,
}

/// 源码传入空输入缓冲区，输出缓冲区大小为 `SYSTEM_BATTERY_STATE` 的 32 字节。
pub const fn native_battery_state_request() -> PowerInformationRequest {
    PowerInformationRequest {
        information_level: SYSTEM_BATTERY_STATE_LEVEL,
        input_length: 0,
        output_length: SYSTEM_BATTERY_STATE_BYTES as u32,
    }
}

/// 仅当返回状态为 0 时才解码输出缓冲区，其余状态返回 `None`。
pub fn native_battery_state_from_call(status: u32, output: &[u8]) -> Option<NativeBatteryState> {
    if status != NT_STATUS_SUCCESS {
        return None;
    }
    NativeBatteryState::decode(output)
}

/// Windows `GUID` 的字段布局（Data1..Data4）。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Guid {
    pub data1: u32,
    pub data2: u16,
    pub data3: u16,
    pub data4: [u8; 8],
}

impl Guid {
    /// 内存中的 16 字节布局：前三个字段小端，Data4 原样。
    pub fn to_bytes(self) -> [u8; 16] {
        let mut bytes = [0; 16];
        bytes[0..4].copy_from_slice(&self.data1.to_le_bytes());
        bytes[4..6].copy_from_slice(&self.data2.to_le_bytes());
        bytes[6..8].copy_from_slice(&self.data3.to_le_bytes());
        bytes[8..16].copy_from_slice(&self.data4);
        bytes
    }
}

/// `GUID_DEVINTERFACE_BATTERY` = `72631E54-78A4-11D0-BCF7-00AA00B7B32A`。
pub const GUID_DEVINTERFACE_BATTERY: Guid = Guid {
    data1: 0x7263_1E54,
    data2: 0x78A4,
    data3: 0x11D0,
    data4: [0xBC, 0xF7, 0x00, 0xAA, 0x00, 0xB7, 0xB3, 0x2A],
};

pub const DIGCF_PRESENT: u32 = 0x02;
pub const DIGCF_DEVICEINTERFACE: u32 = 0x10;
/// `SetupDiGetClassDevs` 使用的标志组合。
pub const BATTERY_CLASS_DEVS_FLAGS: u32 = DIGCF_PRESENT | DIGCF_DEVICEINTERFACE;
/// 源码只枚举第一个电池接口。
pub const FIRST_BATTERY_MEMBER_INDEX: u32 = 0;
/// `SP_DEVICE_INTERFACE_DETAIL_DATA.DevicePath` 在缓冲区中的偏移。
pub const DEVICE_PATH_OFFSET: usize = 4;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PointerWidth {
    Bits32,
    Bits64,
}

/// `Marshal.SizeOf<SP_DEVICE_INTERFACE_DATA>()`：cbSize + GUID + Flags + IntPtr。
/// x64 上 IntPtr 按 8 字节对齐，因此是 32；x86 是 28。
pub const fn sp_device_interface_data_size(width: PointerWidth) -> u32 {
    match width {
        PointerWidth::Bits32 => 28,
        PointerWidth::Bits64 => 32,
    }
}

/// 写入详情缓冲区首个 Int32 的 cbSize：`IntPtr.Size == 8 ? 8 : 6`。
pub const fn device_interface_detail_cb_size(width: PointerWidth) -> u32 {
    match width {
        PointerWidth::Bits32 => 6,
        PointerWidth::Bits64 => 8,
    }
}

/// 按 `requiredSize` 分配详情缓冲区并写入 cbSize。
/// `requiredSize == 0` 时源码直接返回 null。小于 4 字节时源码会越界写入，
/// 这里拒绝而不复现越界。
pub fn device_interface_detail_buffer(required_size: u32, width: PointerWidth) -> Option<Vec<u8>> {
    if required_size < 4 {
        return None;
    }
    let mut buffer = vec![0; required_size as usize];
    buffer[0..4].copy_from_slice(&device_interface_detail_cb_size(width).to_le_bytes());
    Some(buffer)
}

/// `Marshal.PtrToStringAuto(detailData + 4)`：Windows 上按 UTF-16LE 读到 NUL 为止。
/// 缓冲区内没有 NUL 时读到缓冲区末尾。
pub fn decode_device_interface_path(buffer: &[u8]) -> Option<String> {
    let tail = buffer.get(DEVICE_PATH_OFFSET..)?;
    let (pairs, _) = tail.as_chunks::<2>();
    let units: Vec<u16> = pairs
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .take_while(|unit| *unit != 0)
        .collect();
    Some(String::from_utf16_lossy(&units))
}

/// SetupDi 调用的注入点。每个方法对应源码中的一次 Win32 调用。
pub trait BatteryDeviceEnumerator {
    /// `SetupDiGetClassDevs`；返回 `false` 表示 `INVALID_HANDLE_VALUE`。
    fn get_class_devs(&mut self, interface_guid: Guid, flags: u32) -> bool;
    /// `SetupDiEnumDeviceInterfaces`，`cb_size` 为 `SP_DEVICE_INTERFACE_DATA.cbSize`。
    fn enum_device_interface(
        &mut self,
        interface_guid: Guid,
        member_index: u32,
        cb_size: u32,
    ) -> bool;
    /// 以空缓冲区调用 `SetupDiGetDeviceInterfaceDetail`，返回 `requiredSize`。
    fn query_detail_size(&mut self) -> u32;
    /// 第二次 `SetupDiGetDeviceInterfaceDetail`，填充 `buffer`。
    fn get_detail(&mut self, buffer: &mut [u8]) -> bool;
    /// `SetupDiDestroyDeviceInfoList`。
    fn destroy_info_list(&mut self);
}

/// `_batteryDevicePath`：只缓存成功结果，进程生命周期内不失效。
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct BatteryDevicePathCache {
    path: Option<String>,
}

impl BatteryDevicePathCache {
    pub const fn new() -> Self {
        Self { path: None }
    }

    pub fn cached(&self) -> Option<&str> {
        self.path.as_deref()
    }

    /// 复现 `GetBatteryDevicePath`：命中缓存直接返回；否则按源码顺序枚举，
    /// 句柄有效后无论成败都调用 `SetupDiDestroyDeviceInfoList`。
    pub fn resolve(
        &mut self,
        width: PointerWidth,
        ops: &mut impl BatteryDeviceEnumerator,
    ) -> Option<String> {
        if let Some(path) = &self.path {
            return Some(path.clone());
        }
        if !ops.get_class_devs(GUID_DEVINTERFACE_BATTERY, BATTERY_CLASS_DEVS_FLAGS) {
            return None;
        }
        let path = Self::read_first_path(width, ops);
        ops.destroy_info_list();
        if let Some(path) = &path {
            self.path = Some(path.clone());
        }
        path
    }

    fn read_first_path(
        width: PointerWidth,
        ops: &mut impl BatteryDeviceEnumerator,
    ) -> Option<String> {
        if !ops.enum_device_interface(
            GUID_DEVINTERFACE_BATTERY,
            FIRST_BATTERY_MEMBER_INDEX,
            sp_device_interface_data_size(width),
        ) {
            return None;
        }
        let mut buffer = device_interface_detail_buffer(ops.query_detail_size(), width)?;
        if !ops.get_detail(&mut buffer) {
            return None;
        }
        decode_device_interface_path(&buffer)
    }
}

pub const GENERIC_READ: u32 = 0x8000_0000;
pub const GENERIC_WRITE: u32 = 0x4000_0000;
pub const FILE_SHARE_READ: u32 = 0x01;
pub const FILE_SHARE_WRITE: u32 = 0x02;
pub const OPEN_EXISTING: u32 = 3;
pub const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;

pub const IOCTL_BATTERY_QUERY_TAG: u32 = 0x0029_4040;
pub const IOCTL_BATTERY_QUERY_STATUS: u32 = 0x0029_404C;
/// `BATTERY_WAIT_STATUS`：BatteryTag、Timeout、PowerState、LowCapacity、HighCapacity。
pub const BATTERY_WAIT_STATUS_BYTES: usize = 20;
/// 查询电池 tag 时的输入超时值。
pub const BATTERY_TAG_TIMEOUT: u32 = 0;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CreateFileRequest {
    pub desired_access: u32,
    pub share_mode: u32,
    pub creation_disposition: u32,
    pub flags_and_attributes: u32,
}

/// `QueryBatteryStatus` 打开电池设备时的 `CreateFile` 参数。
pub const BATTERY_CREATE_FILE: CreateFileRequest = CreateFileRequest {
    desired_access: GENERIC_READ | GENERIC_WRITE,
    share_mode: FILE_SHARE_READ | FILE_SHARE_WRITE,
    creation_disposition: OPEN_EXISTING,
    flags_and_attributes: FILE_ATTRIBUTE_NORMAL,
};

/// `IOCTL_BATTERY_QUERY_TAG` 的 4 字节输入（超时 0）。
pub const fn battery_tag_request() -> [u8; 4] {
    BATTERY_TAG_TIMEOUT.to_le_bytes()
}

/// `BATTERY_WAIT_STATUS { BatteryTag = tag }`，其余字段为 0。
pub fn battery_wait_status_request(tag: u32) -> [u8; BATTERY_WAIT_STATUS_BYTES] {
    let mut bytes = [0; BATTERY_WAIT_STATUS_BYTES];
    bytes[0..4].copy_from_slice(&tag.to_le_bytes());
    bytes
}

/// 设备句柄上的调用注入点。
pub trait BatteryIoctl {
    /// `CreateFile`；返回 `false` 表示 `INVALID_HANDLE_VALUE`。
    fn create_file(&mut self, path: &str, request: CreateFileRequest) -> bool;
    /// `DeviceIoControl`；输出缓冲区已按源码零初始化。
    fn device_io_control(&mut self, code: u32, input: &[u8], output: &mut [u8]) -> bool;
    /// `CloseHandle`。
    fn close_handle(&mut self);
}

/// 复现 `QueryBatteryStatus`：路径为空或打开失败返回 `None`；tag 查询失败或
/// tag 为 0 返回 `None`；句柄有效后总在返回前关闭。
pub fn query_battery_status(
    path: Option<&str>,
    ops: &mut impl BatteryIoctl,
) -> Option<BatteryStatus> {
    let path = path?;
    if !ops.create_file(path, BATTERY_CREATE_FILE) {
        return None;
    }
    let status = query_with_handle(ops);
    ops.close_handle();
    status
}

fn query_with_handle(ops: &mut impl BatteryIoctl) -> Option<BatteryStatus> {
    let mut tag_bytes = [0; 4];
    if !ops.device_io_control(
        IOCTL_BATTERY_QUERY_TAG,
        &battery_tag_request(),
        &mut tag_bytes,
    ) {
        return None;
    }
    let tag = u32::from_le_bytes(tag_bytes);
    if tag == 0 {
        return None;
    }
    let mut status = [0; BATTERY_STATUS_BYTES];
    if !ops.device_io_control(
        IOCTL_BATTERY_QUERY_STATUS,
        &battery_wait_status_request(tag),
        &mut status,
    ) {
        return None;
    }
    BatteryStatus::decode(&status)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_battery_state_request_uses_level_five_and_32_byte_output() {
        assert_eq!(
            native_battery_state_request(),
            PowerInformationRequest {
                information_level: 5,
                input_length: 0,
                output_length: 32,
            }
        );
        let mut bytes = [0u8; 32];
        bytes[1] = 1;
        bytes[8..12].copy_from_slice(&50_000u32.to_le_bytes());
        assert_eq!(
            native_battery_state_from_call(0, &bytes).map(|s| s.max_capacity_mwh),
            Some(50_000)
        );
        assert!(native_battery_state_from_call(0xC000_0001, &bytes).is_none());
        assert!(native_battery_state_from_call(0, &bytes[..31]).is_none());
    }

    #[test]
    fn battery_interface_guid_and_setupdi_constants_match_source() {
        assert_eq!(
            GUID_DEVINTERFACE_BATTERY.to_bytes(),
            [
                0x54, 0x1E, 0x63, 0x72, 0xA4, 0x78, 0xD0, 0x11, 0xBC, 0xF7, 0x00, 0xAA, 0x00, 0xB7,
                0xB3, 0x2A
            ]
        );
        assert_eq!(BATTERY_CLASS_DEVS_FLAGS, 0x12);
        assert_eq!(FIRST_BATTERY_MEMBER_INDEX, 0);
        assert_eq!(sp_device_interface_data_size(PointerWidth::Bits64), 32);
        assert_eq!(sp_device_interface_data_size(PointerWidth::Bits32), 28);
        assert_eq!(device_interface_detail_cb_size(PointerWidth::Bits64), 8);
        assert_eq!(device_interface_detail_cb_size(PointerWidth::Bits32), 6);
    }

    #[test]
    fn detail_buffer_writes_cb_size_and_path_is_read_at_offset_four() {
        assert!(device_interface_detail_buffer(0, PointerWidth::Bits64).is_none());
        let buffer = device_interface_detail_buffer(12, PointerWidth::Bits64).unwrap();
        assert_eq!(buffer.len(), 12);
        assert_eq!(&buffer[0..4], &[8, 0, 0, 0]);
        let buffer = device_interface_detail_buffer(12, PointerWidth::Bits32).unwrap();
        assert_eq!(&buffer[0..4], &[6, 0, 0, 0]);

        let mut detail = vec![8, 0, 0, 0];
        for unit in r"\\?\acpi#pnp0c0a".encode_utf16().chain([0, 0x41]) {
            detail.extend(unit.to_le_bytes());
        }
        assert_eq!(
            decode_device_interface_path(&detail).as_deref(),
            Some(r"\\?\acpi#pnp0c0a")
        );
        // 无 NUL 时读到缓冲区末尾。
        assert_eq!(
            decode_device_interface_path(&[8, 0, 0, 0, 0x41, 0, 0x42, 0]).as_deref(),
            Some("AB")
        );
        assert!(decode_device_interface_path(&[8, 0, 0]).is_none());
    }

    #[derive(Default)]
    struct FakeSetupDi {
        calls: Vec<String>,
        class_ok: bool,
        enum_ok: bool,
        required: u32,
        detail_ok: bool,
        path: &'static str,
    }

    impl BatteryDeviceEnumerator for FakeSetupDi {
        fn get_class_devs(&mut self, guid: Guid, flags: u32) -> bool {
            assert_eq!(guid, GUID_DEVINTERFACE_BATTERY);
            self.calls.push(format!("class:{flags:#x}"));
            self.class_ok
        }
        fn enum_device_interface(&mut self, guid: Guid, index: u32, cb_size: u32) -> bool {
            assert_eq!(guid, GUID_DEVINTERFACE_BATTERY);
            self.calls.push(format!("enum:{index}:{cb_size}"));
            self.enum_ok
        }
        fn query_detail_size(&mut self) -> u32 {
            self.calls.push("size".into());
            self.required
        }
        fn get_detail(&mut self, buffer: &mut [u8]) -> bool {
            self.calls
                .push(format!("detail:{}:{}", buffer.len(), buffer[0]));
            for (i, unit) in self.path.encode_utf16().enumerate() {
                buffer[4 + i * 2..6 + i * 2].copy_from_slice(&unit.to_le_bytes());
            }
            self.detail_ok
        }
        fn destroy_info_list(&mut self) {
            self.calls.push("destroy".into());
        }
    }

    #[test]
    fn battery_device_path_enumerates_first_interface_and_always_destroys_list() {
        let mut ops = FakeSetupDi {
            class_ok: true,
            enum_ok: true,
            required: 16,
            detail_ok: true,
            path: "BAT0",
            ..Default::default()
        };
        let mut cache = BatteryDevicePathCache::new();
        assert_eq!(
            cache.resolve(PointerWidth::Bits64, &mut ops).as_deref(),
            Some("BAT0")
        );
        assert_eq!(
            ops.calls,
            ["class:0x12", "enum:0:32", "size", "detail:16:8", "destroy"]
        );
        // 进程级缓存：第二次不再调用 SetupDi。
        ops.calls.clear();
        assert_eq!(
            cache.resolve(PointerWidth::Bits64, &mut ops).as_deref(),
            Some("BAT0")
        );
        assert!(ops.calls.is_empty());
    }

    #[test]
    fn battery_device_path_failures_return_none_and_are_not_cached() {
        let mut cache = BatteryDevicePathCache::new();
        let mut invalid = FakeSetupDi::default();
        assert!(cache.resolve(PointerWidth::Bits64, &mut invalid).is_none());
        assert_eq!(invalid.calls, ["class:0x12"]);

        let mut no_interface = FakeSetupDi {
            class_ok: true,
            ..Default::default()
        };
        assert!(
            cache
                .resolve(PointerWidth::Bits32, &mut no_interface)
                .is_none()
        );
        assert_eq!(no_interface.calls, ["class:0x12", "enum:0:28", "destroy"]);

        let mut zero_size = FakeSetupDi {
            class_ok: true,
            enum_ok: true,
            ..Default::default()
        };
        assert!(
            cache
                .resolve(PointerWidth::Bits64, &mut zero_size)
                .is_none()
        );
        assert_eq!(
            zero_size.calls,
            ["class:0x12", "enum:0:32", "size", "destroy"]
        );

        let mut detail_fail = FakeSetupDi {
            class_ok: true,
            enum_ok: true,
            required: 16,
            path: "X",
            ..Default::default()
        };
        assert!(
            cache
                .resolve(PointerWidth::Bits64, &mut detail_fail)
                .is_none()
        );
        assert_eq!(
            detail_fail.calls.last().map(String::as_str),
            Some("destroy")
        );
        assert!(cache.cached().is_none());
    }

    #[derive(Default)]
    struct FakeIoctl {
        calls: Vec<String>,
        open_ok: bool,
        tag_ok: bool,
        tag: u32,
        status_ok: bool,
        status: [u8; 16],
    }

    impl BatteryIoctl for FakeIoctl {
        fn create_file(&mut self, path: &str, request: CreateFileRequest) -> bool {
            assert_eq!(request, BATTERY_CREATE_FILE);
            self.calls.push(format!("open:{path}"));
            self.open_ok
        }
        fn device_io_control(&mut self, code: u32, input: &[u8], output: &mut [u8]) -> bool {
            self.calls
                .push(format!("ioctl:{code:#x}:{}:{}", input.len(), output.len()));
            assert!(output.iter().all(|b| *b == 0));
            match code {
                IOCTL_BATTERY_QUERY_TAG => {
                    assert_eq!(input, [0, 0, 0, 0]);
                    output.copy_from_slice(&self.tag.to_le_bytes());
                    self.tag_ok
                }
                IOCTL_BATTERY_QUERY_STATUS => {
                    assert_eq!(input, battery_wait_status_request(self.tag));
                    output.copy_from_slice(&self.status);
                    self.status_ok
                }
                _ => unreachable!(),
            }
        }
        fn close_handle(&mut self) {
            self.calls.push("close".into());
        }
    }

    #[test]
    fn battery_ioctl_constants_and_wait_status_layout_match_source() {
        assert_eq!(IOCTL_BATTERY_QUERY_TAG, 0x294040);
        assert_eq!(IOCTL_BATTERY_QUERY_STATUS, 0x29404C);
        assert_eq!(BATTERY_CREATE_FILE.desired_access, 0xC000_0000);
        assert_eq!(BATTERY_CREATE_FILE.share_mode, 0x03);
        assert_eq!(BATTERY_CREATE_FILE.creation_disposition, 3);
        assert_eq!(BATTERY_CREATE_FILE.flags_and_attributes, 0x80);
        assert_eq!(battery_tag_request(), [0, 0, 0, 0]);
        assert_eq!(
            battery_wait_status_request(0x0102_0304),
            [4, 3, 2, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
        );
    }

    #[test]
    fn query_battery_status_reads_tag_then_status_and_closes_handle() {
        let mut status = [0u8; 16];
        status[4..8].copy_from_slice(&42_000u32.to_le_bytes());
        status[12..16].copy_from_slice(&(-7_500i32).to_le_bytes());
        let mut ops = FakeIoctl {
            open_ok: true,
            tag_ok: true,
            tag: 9,
            status_ok: true,
            status,
            ..Default::default()
        };
        let decoded = query_battery_status(Some("BAT0"), &mut ops).unwrap();
        assert_eq!((decoded.capacity_mwh, decoded.rate_mw), (42_000, -7_500));
        assert_eq!(
            ops.calls,
            [
                "open:BAT0",
                "ioctl:0x294040:4:4",
                "ioctl:0x29404c:20:16",
                "close"
            ]
        );
    }

    #[test]
    fn query_battery_status_failure_paths_match_source() {
        let mut ops = FakeIoctl::default();
        assert!(query_battery_status(None, &mut ops).is_none());
        assert!(ops.calls.is_empty());

        assert!(query_battery_status(Some("P"), &mut ops).is_none());
        assert_eq!(ops.calls, ["open:P"]);

        let mut zero_tag = FakeIoctl {
            open_ok: true,
            tag_ok: true,
            ..Default::default()
        };
        assert!(query_battery_status(Some("P"), &mut zero_tag).is_none());
        assert_eq!(zero_tag.calls, ["open:P", "ioctl:0x294040:4:4", "close"]);

        let mut tag_fail = FakeIoctl {
            open_ok: true,
            tag: 5,
            ..Default::default()
        };
        assert!(query_battery_status(Some("P"), &mut tag_fail).is_none());
        assert_eq!(tag_fail.calls, ["open:P", "ioctl:0x294040:4:4", "close"]);

        let mut status_fail = FakeIoctl {
            open_ok: true,
            tag_ok: true,
            tag: 5,
            ..Default::default()
        };
        assert!(query_battery_status(Some("P"), &mut status_fail).is_none());
        assert_eq!(status_fail.calls.last().map(String::as_str), Some("close"));
        assert_eq!(status_fail.calls.len(), 4);
    }
}
