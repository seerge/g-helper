//! AMD 独显和内显的只读读数（`AmdGpuControl.cs`、`AmdAdl2.cs`）：温度、使用率、频率、功耗、
//! 显存，以及 `KillGPUApps` 要关的程序名。手柄用的帧率和 FPS 上限在 `ally/adl.rs`。
//! 取值规则来自 `asus_planner::silicon::amd`，这里只做动态加载和调用；没有写入。

use crate::nvidia_reader::{load_library, proc_address};
use crate::snapshot::registry_string;
use asus_planner::hardware_control::gpu_lifecycle::amd_kill_targets;
use asus_planner::silicon::amd::{
    Adapter, AdapterType, DiscreteSensors, IntegratedSensors, LEGACY_POWER_TYPE,
    LEGACY_TEMPERATURE_TYPE, LegacyRead, LegacyResult, LegacySensors, PM_LOG_BYTES, PmLog,
    decode_legacy_readings, decode_total_vram_bytes, discrete_sensors, find_adapter,
    integrated_power, integrated_sensors, legacy_activity_from_status, legacy_read,
    legacy_supported, should_refresh_log, vram_adapter, vram_info,
};
use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::null_mut;
use std::time::Duration;
use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE};
use windows_sys::Win32::System::Com::{CoTaskMemAlloc, CoTaskMemFree};
use windows_sys::Win32::System::SystemInformation::GetTickCount64;

const OK: i32 = 0;
const MAX_PATH: usize = 256;
const MAX_ADAPTERS: usize = 40;

type Context = *mut c_void;
type Allocate = unsafe extern "system" fn(i32) -> *mut c_void;
type Create = unsafe extern "system" fn(Allocate, i32, *mut Context) -> i32;
type Destroy = unsafe extern "system" fn(Context) -> i32;
type Count = unsafe extern "system" fn(Context, *mut i32) -> i32;
type Adapters = unsafe extern "system" fn(Context, *mut AdapterInfo, i32) -> i32;
type Family = unsafe extern "system" fn(Context, i32, *mut i32, *mut i32) -> i32;
type Query = unsafe extern "system" fn(Context, i32, *mut Buffer) -> i32;
/// 输出一个整数或一个结构。
type Read = unsafe extern "system" fn(Context, i32, *mut Buffer) -> i32;
type ReadKind = unsafe extern "system" fn(Context, i32, i32, *mut i32) -> i32;
type ReadInt = unsafe extern "system" fn(Context, i32, *mut i32) -> i32;
type Caps = unsafe extern "system" fn(Context, i32, *mut i32, *mut i32, *mut i32) -> i32;
type Applications = unsafe extern "system" fn(Context, i32, *mut i32, *mut *mut Application) -> i32;

/// `ADLAdapterInfo`。
#[repr(C)]
#[derive(Clone, Copy)]
struct AdapterInfo {
    size: i32,
    index: i32,
    udid: [u8; MAX_PATH],
    bus: i32,
    driver: i32,
    function: i32,
    vendor: i32,
    adapter_name: [u8; MAX_PATH],
    display_name: [u8; MAX_PATH],
    present: i32,
    exist: i32,
    driver_path: [u8; MAX_PATH],
    driver_path_ext: [u8; MAX_PATH],
    pnp: [u8; MAX_PATH],
    display: i32,
}

/// `ADLSGApplicationInfo`。
#[repr(C)]
struct Application {
    file_name: [u16; MAX_PATH],
    file_path: [u16; MAX_PATH],
    version: [u16; MAX_PATH],
    time_stamp: i64,
    profile_exists: u32,
    affinity: u32,
    location: [i32; 3],
}

/// 放得下 `ADLPMLogDataOutput`、`ADLMemoryInfo2` 和 `ADLODNPerformanceStatus`。
#[repr(C, align(8))]
struct Buffer([u8; PM_LOG_BYTES]);

const _: () = assert!(size_of::<AdapterInfo>() == 9 * 4 + 6 * MAX_PATH);
const _: () = assert!(size_of::<Application>() == 6 * MAX_PATH + 32);

unsafe extern "system" fn allocate(size: i32) -> *mut c_void {
    unsafe { CoTaskMemAlloc(size.max(0) as usize) }
}

fn tick() -> i64 {
    unsafe { GetTickCount64() as i64 }
}

/// 一块显卡最近一次的 PMLog，500 毫秒内重复使用。
struct Log {
    adapter: Option<i32>,
    bytes: Box<Buffer>,
    valid: bool,
    tick: Option<i64>,
}

impl Log {
    fn new(adapter: Option<i32>) -> Self {
        Self {
            adapter,
            bytes: Box::new(Buffer([0; PM_LOG_BYTES])),
            valid: false,
            tick: None,
        }
    }

    fn read(&mut self, context: Context, query: Query) -> Option<PmLog<'_>> {
        let adapter = self.adapter?;
        let now = tick();
        if self.tick.is_none_or(|last| should_refresh_log(now, last)) {
            self.valid = unsafe { query(context, adapter, &mut *self.bytes) } == OK;
            self.tick = Some(now);
        }
        self.valid.then(|| PmLog::decode(&self.bytes.0)).flatten()
    }
}

/// ADL 的库和上下文；丢弃时释放。
struct Library(HMODULE);

impl Drop for Library {
    fn drop(&mut self) {
        unsafe { FreeLibrary(self.0) };
    }
}

pub struct AmdGpu {
    /// 独显的名称；没有独显时为空。
    pub name: String,
    context: Context,
    destroy: Destroy,
    query: Query,
    discrete: Log,
    integrated: Log,
    /// 旧驱动没有 PMLog 读数时的另一组接口。
    legacy_supported: Option<bool>,
    legacy: LegacySensors,
    legacy_tick: Option<i64>,
    total_vram: i64,
    library: Library,
}

impl AmdGpu {
    /// 没有 AMD 驱动，或者两种显卡都找不到时返回 None。
    pub fn open() -> Option<Self> {
        let library = Library(load_library("atiadlxx.dll")?);
        let module = library.0;
        unsafe {
            let create: Create = proc_address(module, b"ADL2_Main_Control_Create\0")?;
            let destroy: Destroy = proc_address(module, b"ADL2_Main_Control_Destroy\0")?;
            let count: Count = proc_address(module, b"ADL2_Adapter_NumberOfAdapters_Get\0")?;
            let adapters: Adapters = proc_address(module, b"ADL2_Adapter_AdapterInfo_Get\0")?;
            let family: Family = proc_address(module, b"ADL2_Adapter_ASICFamilyType_Get\0")?;
            let query: Query = proc_address(module, b"ADL2_New_QueryPMLogData_Get\0")?;
            let mut context = null_mut();
            if create(allocate, 1, &mut context) != OK || context.is_null() {
                return None;
            }
            // 之后任何一步失败都由 Drop 释放上下文。
            let mut gpu = Self {
                name: String::new(),
                context,
                destroy,
                query,
                discrete: Log::new(None),
                integrated: Log::new(None),
                legacy_supported: None,
                legacy: LegacySensors::default(),
                legacy_tick: None,
                total_vram: 0,
                library,
            };
            let mut number = 0;
            count(context, &mut number);
            if number <= 0 {
                return None;
            }
            let mut list: Vec<AdapterInfo> = vec![std::mem::zeroed(); MAX_ADAPTERS];
            let size = (MAX_ADAPTERS * size_of::<AdapterInfo>()) as i32;
            if adapters(context, list.as_mut_ptr(), size) != OK {
                return None;
            }
            let found: Vec<Adapter> = list
                .iter()
                .map(|info| {
                    let (mut kind, mut valid) = (0, 0);
                    let known = info.exist != 0
                        && info.present != 0
                        && family(context, info.index, &mut kind, &mut valid) == OK;
                    Adapter {
                        index: info.index,
                        exist: info.exist,
                        present: info.present,
                        vendor_id: info.vendor,
                        asic_flags_and_valids: known.then_some((kind, valid)),
                    }
                })
                .collect();
            let find = |kind| find_adapter(number, Some(&found), kind);
            gpu.discrete.adapter = find(AdapterType::Discrete);
            gpu.integrated.adapter = find(AdapterType::Integrated);
            if let Some(index) = gpu.discrete.adapter
                && let Some(info) = list.iter().find(|info| info.index == index)
            {
                let end = info.adapter_name.iter().position(|byte| *byte == 0);
                let name = &info.adapter_name[..end.unwrap_or(MAX_PATH)];
                gpu.name = String::from_utf8_lossy(name).trim().to_owned();
            }
            (gpu.discrete.adapter.is_some() || gpu.integrated.adapter.is_some()).then_some(gpu)
        }
    }

    /// `IsValid`：有独显。
    pub fn valid(&self) -> bool {
        self.discrete.adapter.is_some()
    }

    fn symbol<F: Copy>(&self, name: &[u8]) -> Option<F> {
        unsafe { proc_address(self.library.0, name) }
    }

    /// `GetLegacy`。
    fn legacy(&mut self) -> LegacySensors {
        let Some(adapter) = self.discrete.adapter else {
            return LegacySensors::default();
        };
        let context = self.context;
        if self.legacy_supported.is_none() {
            let version = self
                .symbol::<Caps>(b"ADL2_Overdrive_Caps\0")
                .and_then(|caps| {
                    let mut out = [0; 3];
                    let [supported, enabled, version] = &mut out;
                    let status = unsafe { caps(context, adapter, supported, enabled, version) };
                    (status == OK).then_some(out[2])
                });
            self.legacy_supported = Some(legacy_supported(version));
        }
        let now = tick();
        let last = self.legacy_tick.unwrap_or(i64::MIN / 2);
        match legacy_read(self.legacy_supported, last, now) {
            LegacyRead::CheckOverdrive | LegacyRead::Missing => return LegacySensors::default(),
            LegacyRead::UseCache => return self.legacy,
            LegacyRead::Query => {}
        }
        let result = |status: i32, value: Option<i32>| match value {
            Some(value) if status == OK => LegacyResult::Value(value),
            _ => LegacyResult::Failed,
        };
        let kind = |name: &[u8], kind: i32| {
            self.symbol::<ReadKind>(name)
                .map_or(LegacyResult::MissingEntryPoint, |read| {
                    let mut value = 0;
                    result(
                        unsafe { read(context, adapter, kind, &mut value) },
                        Some(value),
                    )
                })
        };
        let results = [
            kind(
                b"ADL2_OverdriveN_Temperature_Get\0",
                LEGACY_TEMPERATURE_TYPE,
            ),
            self.symbol::<Read>(b"ADL2_OverdriveN_PerformanceStatus_Get\0")
                .map_or(LegacyResult::MissingEntryPoint, |read| {
                    let mut status = Buffer([0; PM_LOG_BYTES]);
                    let code = unsafe { read(context, adapter, &mut status) };
                    result(code, legacy_activity_from_status(&status.0))
                }),
            kind(b"ADL2_Overdrive6_CurrentPower_Get\0", LEGACY_POWER_TYPE),
        ];
        let (sensors, supported) = decode_legacy_readings(results);
        self.legacy_supported = Some(supported);
        self.legacy_tick = Some(tick());
        self.legacy = sensors;
        sensors
    }

    /// 独显的温度、使用率、频率和功耗。
    pub fn discrete(&mut self) -> DiscreteSensors {
        let valid = self.valid();
        let none = LegacySensors::default();
        let read = discrete_sensors(valid, self.discrete.read(self.context, self.query), none);
        if !valid || !read.legacy_needed() {
            return read;
        }
        let legacy = self.legacy();
        let log = self.discrete.read(self.context, self.query);
        discrete_sensors(valid, log, legacy)
    }

    /// `GetiGpuSensors` 和 `GetiGpuClock`。
    pub fn integrated(&mut self) -> IntegratedSensors {
        integrated_sensors(self.integrated.read(self.context, self.query))
    }

    /// `GetiGpuPower`：整颗 APU 的功耗（瓦），读不到为 0。
    pub fn apu_power(&mut self) -> i32 {
        integrated_power(self.integrated.read(self.context, self.query))
    }

    /// `GetVramInfo`：已用和总量（MB）；有独显时读独显，否则读内显。
    pub fn vram(&mut self) -> Option<(i64, i64)> {
        let adapter = vram_adapter(self.discrete.adapter, self.integrated.adapter);
        let index = adapter?;
        let context = self.context;
        let total = (self.total_vram <= 0)
            .then(|| {
                let read = self.symbol::<Read>(b"ADL2_Adapter_MemoryInfo2_Get\0")?;
                let mut memory = Buffer([0; PM_LOG_BYTES]);
                let status = unsafe { read(context, index, &mut memory) };
                (status == OK).then(|| decode_total_vram_bytes(&memory.0))?
            })
            .flatten();
        let used = self
            .symbol::<ReadInt>(b"ADL2_Adapter_DedicatedVRAMUsage_Get\0")
            .and_then(|read| {
                let mut used = 0;
                (unsafe { read(context, index, &mut used) } == OK).then_some(used)
            });
        let (cached, reading) = vram_info(adapter, self.total_vram, total, used);
        self.total_vram = cached;
        reading
    }

    /// `KillGPUApps` 要关的程序名：驱动记录为在独显上运行的。
    fn programs(&self) -> Vec<String> {
        if !self.valid() {
            return Vec::new();
        }
        let read = self.symbol::<Applications>(b"ADL2_SwitchableGraphics_Applications_Get\0");
        let Some(read) = read else { return Vec::new() };
        let (mut count, mut buffer) = (0, null_mut::<Application>());
        let status = unsafe { read(self.context, 2, &mut count, &mut buffer) };
        if buffer.is_null() {
            return Vec::new();
        }
        let mut names = Vec::new();
        if status == OK {
            let list = unsafe { std::slice::from_raw_parts(buffer, count.max(0) as usize) };
            let apps: Vec<(String, u32)> = list
                .iter()
                .map(|app| {
                    let end = app.file_name.iter().position(|unit| *unit == 0);
                    let name = &app.file_name[..end.unwrap_or(MAX_PATH)];
                    (String::from_utf16_lossy(name), app.affinity)
                })
                .collect();
            let apps: Vec<(&str, u32)> = apps
                .iter()
                .map(|(name, affinity)| (name.as_str(), *affinity))
                .collect();
            names = amd_kill_targets(&apps)
                .into_iter()
                .map(str::to_owned)
                .collect();
        }
        unsafe { CoTaskMemFree(buffer.cast()) };
        names
    }
}

impl Drop for AmdGpu {
    fn drop(&mut self) {
        unsafe { (self.destroy)(self.context) };
    }
}

/// 显示适配器列表中第一块名称符合的显卡；没有时为空。
pub fn adapter_name(brands: &[&str]) -> String {
    const ADAPTERS: &str =
        r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
    // 重装驱动后编号会往后排。
    (0..32)
        .filter_map(|index| registry_string(&format!(r"{ADAPTERS}\{index:04}"), "DriverDesc"))
        .find(|name| brands.iter().any(|brand| name.contains(brand)))
        .unwrap_or_default()
}

/// 装有 AMD 显卡；没有时不去加载它的程序库。
pub fn installed() -> bool {
    !adapter_name(&["AMD", "Radeon"]).is_empty()
}

/// 临时打开一次独显；读取线程可能已经释放了它。
fn discrete() -> Option<AmdGpu> {
    installed()
        .then(AmdGpu::open)
        .flatten()
        .filter(AmdGpu::valid)
}

/// `IsUsedGPU`：相隔一秒两次都超过 10%。
pub fn in_use() -> bool {
    let Some(mut gpu) = discrete() else {
        return false;
    };
    let mut busy = || {
        gpu.discrete()
            .utilization_percent
            .is_some_and(|percent| percent > 10)
    };
    busy() && {
        std::thread::sleep(Duration::from_secs(1));
        busy()
    }
}

pub fn programs() -> Vec<String> {
    discrete().map_or_else(Vec::new, |gpu| gpu.programs())
}

/// 读取线程用的一份：第一次用到才加载，没有 AMD 显卡时永远不加载（`AmdApu()`）。
pub struct AmdSource {
    allowed: bool,
    tried: bool,
    /// 正在切到节能，先不加载。
    pub held: bool,
    gpu: Option<AmdGpu>,
}

impl AmdSource {
    pub fn new(allowed: bool) -> Self {
        Self {
            allowed: allowed && installed(),
            tried: false,
            held: false,
            gpu: None,
        }
    }

    pub fn get(&mut self) -> Option<&mut AmdGpu> {
        if self.gpu.is_none() && self.allowed && !self.tried && !self.held {
            self.tried = true;
            self.gpu = AmdGpu::open();
        }
        self.gpu.as_mut()
    }

    pub fn loaded(&self) -> bool {
        self.gpu.is_some()
    }

    /// 已经加载、而且有独显。
    pub fn discrete(&mut self) -> Option<&mut AmdGpu> {
        self.gpu.as_mut().filter(|gpu| gpu.valid())
    }

    pub fn release(&mut self) {
        self.gpu = None;
        self.tried = false;
    }
}
