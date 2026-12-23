//! NVIDIA 遥测与时脉设置：NVAPI（状态、使用率、时脉、温度）和 NVML（功耗、显存）。
//!
//! 对应固定源码 `app/Gpu/NVidia/NvidiaGpuControl.cs` 的 GetInternalDiscreteGpu、
//! GetGpuState、GetGpuUse、GetGpuClock、GetGpuPower、GetVramInfo、ReadCurrentTemperature，以及
//! `app/Gpu/NVidia/NvmlHelper.cs` 的 Init、GetGpuPower、GetMemoryInfo、Shutdown。
//! 决策逻辑都来自 `asus_planner::silicon::{nvidia, nvapi}`，这里只做动态加载和调用。
//!
//! 温度只在 Active 时读取。源码在 Asleep 时先沿用上一次的温度，到了 ShouldRefresh 给的
//! 时间再读一次，可能唤醒独显；这里到时间不再读，由调用方回退到 ACPI 温度。
//! 写入只有 `NvidiaClocks` 的时脉偏移和时脉上限；不实现 KillGPUApps。
//! 独显不处于 Active 时，除 GetCurrentPstate 外不调用任何 NVAPI / NVML 读数接口。

use crate::t;
use asus_planner::hardware_control::gpu_lifecycle::unload_nvapi;
use asus_planner::silicon::nvapi::{
    self, CLOCK_TYPE_CURRENT, MAX_PHYSICAL_GPUS, PHYSICAL_GPUS, SHORT_STRING_LENGTH, STATUS_OK,
    SYSTEM_TYPE_LAPTOP, THERMAL_TARGET_ALL, function_id,
};
use asus_planner::silicon::nvidia::{
    ClockBounds, ClockLimitChange, GpuState, MemoryRead, NVML_GPU_INDEX, OffsetConfig, PowerRead,
    StateRead, VramMiB, asleep_refresh_due, classify_gpu_state, decode_clock_limit,
    decode_clock_offsets, decode_nvml_memory, first_laptop_gpu, gpu_clock_mhz, gpu_power_read,
    gpu_power_value, gpu_state_read, gpu_use, max_gpu_power, nvml_interval_ms, plan_clock_limit,
    plan_clock_offsets, vram_read,
};
use std::ffi::c_void;
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::ptr::null_mut;
use std::sync::OnceLock;
use std::sync::{Mutex, MutexGuard, PoisonError};
use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::SystemInformation::GetTickCount64;

type NvHandle = *mut c_void;
type QueryInterfaceFn = unsafe extern "C" fn(u32) -> *mut c_void;
type NoArgFn = unsafe extern "C" fn() -> i32;
type GetErrorMessageFn = unsafe extern "C" fn(i32, *mut u8) -> i32;
type EnumPhysicalGpusFn = unsafe extern "C" fn(*mut NvHandle, *mut u32) -> i32;
type GetSystemTypeFn = unsafe extern "C" fn(NvHandle, *mut i32) -> i32;
type GetCurrentPstateFn = unsafe extern "C" fn(NvHandle, *mut u32) -> i32;
type GetThermalFn = unsafe extern "C" fn(NvHandle, u32, *mut u32) -> i32;
type GetStructFn = unsafe extern "C" fn(NvHandle, *mut u32) -> i32;

type NvmlInitFn = unsafe extern "C" fn() -> i32;
type NvmlHandleByIndexFn = unsafe extern "C" fn(u32, *mut *mut c_void) -> i32;
type NvmlPowerUsageFn = unsafe extern "C" fn(*mut c_void, *mut u32) -> i32;
type NvmlMemoryInfoFn = unsafe extern "C" fn(*mut c_void, *mut [u64; 3]) -> i32;

const NVML_SUCCESS: i32 = 0;
/// NvAPIWrapper `DelegateFactory.GetDelegate` 找不到函数时抛出的异常信息。
const NOT_SUPPORTED_MESSAGE: &str = "Function identification number is invalid or not supported.";

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

/// `Environment.TickCount64`。
fn tick() -> i64 {
    unsafe { GetTickCount64() as i64 }
}

/// `LoadLibraryW` 按默认搜索顺序加载，与 .NET `DllImport("nvapi64")`、
/// `DllImport("nvml.dll")` 一样不带路径。
pub(crate) fn load_library(name: &str) -> Option<HMODULE> {
    let name = wide(name);
    let module = unsafe { LoadLibraryW(name.as_ptr()) };
    (!module.is_null()).then_some(module)
}

/// 取导出函数并转成指定的函数指针类型。`F` 必须是与导出签名一致的函数指针。
pub(crate) unsafe fn proc_address<F: Copy>(module: HMODULE, name: &[u8]) -> Option<F> {
    debug_assert_eq!(name.last(), Some(&0));
    debug_assert_eq!(size_of::<F>(), size_of::<usize>());
    let proc = unsafe { GetProcAddress(module, name.as_ptr()) }?;
    Some(unsafe { std::mem::transmute_copy::<unsafe extern "system" fn() -> isize, F>(&proc) })
}

/// nvapi64.dll 和按函数 ID 取得的入口（NvAPIWrapper `DelegateFactory`）。
#[derive(Clone, Copy)]
struct NvApi {
    query: QueryInterfaceFn,
}

/// `IsClockOffsetSupported` 为假：驱动给的范围最大值不高于最小值。
pub const NO_OFFSETS: &str = "the driver reports no adjustable P0 offsets";

/// 正在使用的 NVAPI。.NET 不卸载 P/Invoke 加载的 DLL；这里没有人用时就卸载。
struct Loaded {
    module: HMODULE,
    nvapi: NvApi,
    gpu: NvHandle,
    users: usize,
}

// SAFETY: NVAPI 允许从任意线程调用；`Loaded` 只在 `LOADED` 的锁内读写。
unsafe impl Send for Loaded {}

/// 加载和卸载都在锁内进行，不会卸掉别人刚加载的。
static LOADED: Mutex<Option<Loaded>> = Mutex::new(None);

fn loaded() -> MutexGuard<'static, Option<Loaded>> {
    LOADED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// NVAPI 和笔记本独显的句柄；最后一份丢弃时卸载。
struct Driver {
    nvapi: NvApi,
    gpu: NvHandle,
}

impl Driver {
    /// `fresh` 重新找一次显卡：别处还在用时只重新初始化，旧句柄的调用只返回错误码。
    fn open(fresh: bool) -> Option<Self> {
        let mut loaded = loaded();
        if let Some(loaded) = loaded.as_mut() {
            if fresh {
                loaded.nvapi.unload_all();
                loaded.gpu = loaded.nvapi.internal_discrete_gpu()?;
            }
            loaded.users += 1;
            return Some(Self {
                nvapi: loaded.nvapi,
                gpu: loaded.gpu,
            });
        }
        let module = load_library("nvapi64.dll")?;
        let query = unsafe { proc_address::<QueryInterfaceFn>(module, b"nvapi_QueryInterface\0") };
        let nvapi = query.map(|query| NvApi { query });
        let Some((nvapi, gpu)) = nvapi.and_then(|api| Some((api, api.internal_discrete_gpu()?)))
        else {
            if let Some(nvapi) = nvapi {
                nvapi.unload_all();
            }
            unsafe { FreeLibrary(module) };
            return None;
        };
        *loaded = Some(Loaded {
            module,
            nvapi,
            gpu,
            users: 1,
        });
        Some(Self { nvapi, gpu })
    }
}

impl Clone for Driver {
    fn clone(&self) -> Self {
        if let Some(loaded) = loaded().as_mut() {
            loaded.users += 1;
        }
        Self {
            nvapi: self.nvapi,
            gpu: self.gpu,
        }
    }
}

impl Drop for Driver {
    /// `HardwareControl.DisposeGpuControl`（NVIDIA 分支）。
    fn drop(&mut self) {
        let mut loaded = loaded();
        let Some(current) = loaded.as_mut() else {
            return;
        };
        current.users -= 1;
        if current.users == 0 {
            current.nvapi.unload_all();
            unsafe { FreeLibrary(current.module) };
            *loaded = None;
        }
    }
}

impl NvApi {
    /// `nvapi_QueryInterface(id)`；返回空指针时 NvAPIWrapper 抛 NotSupported。
    fn function<F: Copy>(&self, id: u32) -> Option<F> {
        debug_assert_eq!(size_of::<F>(), size_of::<usize>());
        let ptr = unsafe { (self.query)(id) };
        (!ptr.is_null()).then(|| unsafe { std::mem::transmute_copy::<*mut c_void, F>(&ptr) })
    }

    /// `NVIDIAApiException.Message`：先问驱动 `NvAPI_GetErrorMessage`，失败时用状态码。
    fn error_message(&self, status: i32) -> String {
        let Some(get) = self.function::<GetErrorMessageFn>(function_id::GET_ERROR_MESSAGE) else {
            // C# 会在 catch 块内再抛 NotSupported；这里按非 NOT_POWERED 处理（Off）。
            return NOT_SUPPORTED_MESSAGE.to_owned();
        };
        let mut buffer = [0u8; SHORT_STRING_LENGTH];
        let driver = (unsafe { get(status, buffer.as_mut_ptr()) } == STATUS_OK)
            .then(|| nvapi::decode_short_string(&buffer));
        nvapi::exception_message(driver, status)
    }

    /// `HardwareControl.UnloadNvAPI`：最多 32 次，失败即停。
    fn unload_all(&self) {
        let Some(unload) = self.function::<NoArgFn>(function_id::UNLOAD) else {
            return;
        };
        unload_nvapi(|| unsafe { unload() } == STATUS_OK);
    }

    /// `PhysicalGPU.GetPhysicalGPUs().FirstOrDefault(gpu => gpu.SystemType == Laptop)`。
    /// 任一步抛异常时整体返回 null；FirstOrDefault 找到后不再查询后面的 GPU。
    fn internal_discrete_gpu(&self) -> Option<NvHandle> {
        let enumerate = self.function::<EnumPhysicalGpusFn>(function_id::ENUM_PHYSICAL_GPUS)?;
        // 委托声明的 SizeConst 是 64，缓冲按 64 分配；结果按 `Take(count)` 截到 32。
        let mut handles: [NvHandle; MAX_PHYSICAL_GPUS] = [null_mut(); MAX_PHYSICAL_GPUS];
        let mut count = 0u32;
        if unsafe { enumerate(handles.as_mut_ptr(), &mut count) } != STATUS_OK {
            return None;
        }
        let handles = &handles[..(count as usize).min(PHYSICAL_GPUS)];

        let system_type = self.function::<GetSystemTypeFn>(function_id::GPU_GET_SYSTEM_TYPE);
        let mut laptop = Vec::with_capacity(handles.len());
        for &handle in handles {
            let get = system_type?;
            let mut value = 0i32;
            if unsafe { get(handle, &mut value) } != STATUS_OK {
                return None;
            }
            laptop.push(value == SYSTEM_TYPE_LAPTOP);
            if value == SYSTEM_TYPE_LAPTOP {
                break;
            }
        }
        first_laptop_gpu(Some(&laptop)).map(|index| handles[index])
    }

    /// `GPUApi.GetCurrentPerformanceState`：成功为 Ok，失败带异常信息。
    fn current_pstate(&self, gpu: NvHandle) -> Result<(), String> {
        let get = self
            .function::<GetCurrentPstateFn>(function_id::GPU_GET_CURRENT_PSTATE)
            .ok_or_else(|| NOT_SUPPORTED_MESSAGE.to_owned())?;
        let mut pstate = 0u32;
        match unsafe { get(gpu, &mut pstate) } {
            STATUS_OK => Ok(()),
            status => Err(self.error_message(status)),
        }
    }

    /// `GPUApi.GetUsages(handle).GPU.Percentage`（NvAPI_GPU_GetUsages）。
    fn gpu_usage_percent(&self, gpu: NvHandle) -> Option<u32> {
        let get = self.function::<GetStructFn>(function_id::GPU_GET_USAGES)?;
        let mut words = nvapi::usages_v1_request();
        (unsafe { get(gpu, words.as_mut_ptr()) } == STATUS_OK)
            .then(|| nvapi::gpu_usage_percent(&words))
    }

    /// `GPUApi.GetAllClockFrequencies(handle, new ClockFrequenciesV2(CurrentClock)).GraphicsClock`。
    fn graphics_clock_khz(&self, gpu: NvHandle) -> Option<u32> {
        let get = self.function::<GetStructFn>(function_id::GPU_GET_ALL_CLOCK_FREQUENCIES)?;
        let mut words = nvapi::clock_frequencies_v2_request(CLOCK_TYPE_CURRENT);
        if unsafe { get(gpu, words.as_mut_ptr()) } != STATUS_OK {
            return None;
        }
        nvapi::graphics_clock_khz(&words)
    }

    /// `GPUApi.GetThermalSettings(handle)`，只用 V2 结构。
    fn gpu_temperature(&self, gpu: NvHandle) -> Option<i32> {
        let get = self.function::<GetThermalFn>(function_id::GPU_GET_THERMAL_SETTINGS)?;
        let mut words = nvapi::thermal_settings_v2_request();
        (unsafe { get(gpu, THERMAL_TARGET_ALL, words.as_mut_ptr()) } == STATUS_OK)
            .then(|| nvapi::gpu_temperature(&words))?
    }
}

/// `NvmlHelper`：静态类，`_init` 标记，调用前 Init、读后 Shutdown。
/// .NET 在第一次 P/Invoke 时才加载 nvml.dll，加载失败时下次调用会重试。
///
/// 在 GA401QM 上，nvmlInit 之后约多占 12 MB，nvmlShutdown 加 FreeLibrary 也收不回来：
/// 驱动自己留住了这个 DLL。所以只在要显示功耗或显存时才读。
#[derive(Default)]
struct Nvml {
    module: Option<HMODULE>,
    init: bool,
}

impl Nvml {
    fn symbol<F: Copy>(&mut self, name: &[u8]) -> Option<F> {
        if self.module.is_none() {
            self.module = load_library("nvml.dll");
        }
        unsafe { proc_address::<F>(self.module?, name) }
    }

    /// `NvmlHelper.Init`。
    fn init(&mut self) {
        if self.init {
            return;
        }
        if let Some(init) = self.symbol::<NvmlInitFn>(b"nvmlInit_v2\0") {
            self.init = unsafe { init() } == NVML_SUCCESS;
        }
    }

    /// `NvmlHelper.Shutdown`：无论 nvmlShutdown 结果如何都清除 `_init`。
    fn shutdown(&mut self) {
        if !self.init {
            return;
        }
        if let Some(shutdown) = self.symbol::<NvmlInitFn>(b"nvmlShutdown\0") {
            unsafe { shutdown() };
        }
        self.init = false;
    }

    fn device(&mut self) -> Option<*mut c_void> {
        let get = self.symbol::<NvmlHandleByIndexFn>(b"nvmlDeviceGetHandleByIndex_v2\0")?;
        let mut device = null_mut();
        (unsafe { get(NVML_GPU_INDEX, &mut device) } == NVML_SUCCESS).then_some(device)
    }

    /// `NvmlHelper.GetGpuPower` 的原始毫瓦值。Init 失败时直接返回、不 Shutdown；
    /// 进入 try 之后由 finally 保证 Shutdown。
    fn power_mw(&mut self) -> Option<u32> {
        self.init();
        if !self.init {
            return None;
        }
        let raw = self.device().and_then(|device| {
            let get = self.symbol::<NvmlPowerUsageFn>(b"nvmlDeviceGetPowerUsage\0")?;
            let mut mw = 0u32;
            (unsafe { get(device, &mut mw) } == NVML_SUCCESS).then_some(mw)
        });
        self.shutdown();
        raw
    }

    /// `NvmlHelper.GetMemoryInfo`，Init/Shutdown 规则同上。
    fn memory(&mut self) -> Option<VramMiB> {
        self.init();
        if !self.init {
            return None;
        }
        let vram = self.device().and_then(|device| {
            let get = self.symbol::<NvmlMemoryInfoFn>(b"nvmlDeviceGetMemoryInfo\0")?;
            let mut memory = [0u64; 3];
            if unsafe { get(device, &mut memory) } != NVML_SUCCESS {
                return None;
            }
            let bytes: Vec<u8> = memory
                .iter()
                .flat_map(|value| value.to_le_bytes())
                .collect();
            decode_nvml_memory(&bytes)
        });
        self.shutdown();
        vram
    }
}

impl Drop for Nvml {
    fn drop(&mut self) {
        self.shutdown();
        if let Some(module) = self.module.take() {
            unsafe { FreeLibrary(module) };
        }
    }
}

/// `ScreenELMB.NvAux`：经 DisplayPort 辅助通道读写面板；负数为读取，失败时返回 -1。
pub fn dpcd_aux(value: i32) -> i32 {
    use asus_planner::display::elmb::{
        NVIDIA_CALL_FLAGS, NVIDIA_QUERY_ID, aux_result, nvidia_aux_args,
    };
    const ENUM_DISPLAYS: u32 = 0x9ABD_D40D;
    const DISPLAY_NAME: u32 = 0x22A7_8B05;
    const DISPLAY_ID: u32 = 0xAE45_7190;
    type EnumDisplays = unsafe extern "C" fn(u32, *mut NvHandle) -> i32;
    type DisplayName = unsafe extern "C" fn(NvHandle, *mut u8) -> i32;
    type DisplayId = unsafe extern "C" fn(*const u8, *mut u32) -> i32;
    type Aux = unsafe extern "C" fn(NvHandle, *mut u32, u32) -> i32;
    let found = || -> Option<i32> {
        let nvapi = Driver::open(false)?;
        let nvapi = &nvapi.nvapi;
        let next: EnumDisplays = nvapi.function(ENUM_DISPLAYS)?;
        let name_of: DisplayName = nvapi.function(DISPLAY_NAME)?;
        let id_of: DisplayId = nvapi.function(DISPLAY_ID)?;
        let aux: Aux = nvapi.function(NVIDIA_QUERY_ID)?;
        let access = |display, id, value| {
            let bytes = nvidia_aux_args(id, value);
            let mut words = [0u32; 0x70 / 4];
            for (word, chunk) in words.iter_mut().zip(bytes.as_chunks::<4>().0) {
                *word = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
            }
            let status = unsafe { aux(display, words.as_mut_ptr(), NVIDIA_CALL_FLAGS) };
            aux_result(status, words[4].to_le_bytes()[0])
        };
        (0..)
            .map_while(|index| {
                let mut display = null_mut();
                (unsafe { next(index, &mut display) } == STATUS_OK).then_some(display)
            })
            .find_map(|display| {
                let mut name = [0u8; SHORT_STRING_LENGTH];
                let mut id = 0;
                let named = unsafe {
                    name_of(display, name.as_mut_ptr()) == STATUS_OK
                        && id_of(name.as_ptr(), &mut id) == STATUS_OK
                };
                let read = named
                    .then(|| access(display, id, -1))
                    .filter(|read| *read >= 0)?;
                Some(if value < 0 {
                    read
                } else {
                    access(display, id, value)
                })
            })
    };
    found().unwrap_or(-1)
}

/// 正在用独显绘图的进程号（NVML）。源码用 NVAPI 的 `GetActiveApplications`。
pub fn graphics_processes() -> Vec<u32> {
    /// `nvmlProcessInfo_v2_t`。
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct ProcessInfo {
        pid: u32,
        used_memory: u64,
        gpu_instance: u32,
        compute_instance: u32,
    }
    type ProcessesFn = unsafe extern "C" fn(*mut c_void, *mut u32, *mut ProcessInfo) -> i32;

    let mut nvml = Nvml::default();
    nvml.init();
    if !nvml.init {
        return Vec::new();
    }
    let found = nvml.device().and_then(|device| {
        let get = nvml.symbol::<ProcessesFn>(b"nvmlDeviceGetGraphicsRunningProcesses_v3\0")?;
        let mut processes = vec![ProcessInfo::default(); 256];
        let mut count = processes.len() as u32;
        (unsafe { get(device, &mut count, processes.as_mut_ptr()) } == NVML_SUCCESS).then(|| {
            processes.truncate(count as usize);
            processes.iter().map(|process| process.pid).collect()
        })
    });
    nvml.shutdown();
    found.unwrap_or_default()
}

/// 一次 `read` 的结果；字段为 None 时与 C# 返回 null 对应。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NvidiaReading {
    pub state: GpuState,
    pub usage_percent: Option<i32>,
    pub clock_mhz: Option<i32>,
    pub power_w: Option<f32>,
    pub vram_mib: Option<VramMiB>,
    pub temperature_c: Option<i32>,
}

/// `NvidiaGpuControl` 的只读部分。`open` 返回 None 等同 `IsValid == false`。
pub struct NvidiaReader {
    driver: Driver,
    nvml: Nvml,
    last_state: GpuState,
    last_state_tick: i64,
    nvml_interval: i64,
    power_tick: i64,
    power: Option<f32>,
    vram_tick: i64,
    vram: Option<VramMiB>,
    /// 上一次 Active 时的温度和读到它的时间。
    temperature: (Option<i32>, i32),
}

/// `SetClocks`、`SetMaxGPUClock` 及其读回。只在独显 Active 时访问，
/// 不像源码那样先读温度唤醒它。用完就丢弃，不要长期保存。
pub struct NvidiaClocks {
    driver: Driver,
}

const WAKE_TRIES: u32 = 20;
const WAKE_POLL: std::time::Duration = std::time::Duration::from_millis(100);
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 源码的默认范围：核心 ±250 MHz、显存 ±500 MHz、上限不低于 400 MHz；
/// 几种新显卡放宽，用户也可以在设置文件里改。启动时算一次。
static CLOCK_BOUNDS: OnceLock<ClockBounds> = OnceLock::new();

pub fn set_clock_limits(gpu: &str, option: impl Fn(&str) -> Option<i32>) {
    let config = OffsetConfig {
        min_core: option("min_gpu_core"),
        max_core: option("max_gpu_core"),
        min_memory: option("min_gpu_memory"),
        max_memory: option("max_gpu_memory"),
        min_clock: option("min_gpu_clock"),
    };
    let _ = CLOCK_BOUNDS.set(ClockBounds::from_config(config).for_gpu(Some(gpu), config));
}

pub fn clock_bounds() -> ClockBounds {
    *CLOCK_BOUNDS.get_or_init(|| {
        ClockBounds::from_config(OffsetConfig {
            min_core: None,
            max_core: None,
            min_memory: None,
            max_memory: None,
            min_clock: None,
        })
    })
}

impl NvidiaClocks {
    /// 需要时才加载；找不到独显时返回 None。
    pub fn open() -> Option<Self> {
        Driver::open(false).map(|driver| Self { driver })
    }

    /// `ReadCurrentTemperature(true)`：读一次温度会唤醒独显，驱动随后才接受频率设置。
    pub fn wake(&self) {
        for _ in 0..WAKE_TRIES {
            self.driver.nvapi.gpu_temperature(self.driver.gpu);
            if self.driver.nvapi.current_pstate(self.driver.gpu).is_ok() {
                return;
            }
            std::thread::sleep(WAKE_POLL);
        }
    }

    /// `IsUsedGPU`：相隔一秒两次都超过 10%。休眠时不唤醒。
    pub fn in_use(&self) -> bool {
        let busy = || {
            self.driver.nvapi.current_pstate(self.driver.gpu).is_ok()
                && self
                    .driver
                    .nvapi
                    .gpu_usage_percent(self.driver.gpu)
                    .is_some_and(|percent| percent > 10)
        };
        busy() && {
            std::thread::sleep(std::time::Duration::from_secs(1));
            busy()
        }
    }

    fn require_active(&self) -> Result<(), String> {
        self.driver.nvapi.current_pstate(self.driver.gpu).map_err(|error| {
            t!(
                "The NVIDIA GPU is asleep. Start a program that uses it, then try again. ({error})",
                "NVIDIA 顯示卡正在休眠。請先啟動會用到它的程式，再試一次。（{error}）",
                "NVIDIA 显卡正在休眠。请先启动会用到它的程序，再试一次。（{error}）"
            )
        })
    }

    /// `GetClocks`：P0 的核心、显存偏移（MHz）。
    pub fn offsets(&self) -> Result<(i32, i32), String> {
        self.require_active()?;
        let get = self
            .driver
            .nvapi
            .function::<GetStructFn>(function_id::GPU_GET_PSTATES20)
            .ok_or(NOT_SUPPORTED_MESSAGE)?;
        for mut words in nvapi::pstates20_requests() {
            match unsafe { get(self.driver.gpu, words.as_mut_ptr()) } {
                STATUS_OK => {
                    let p0 = nvapi::p0_offsets(&words);
                    let reading = decode_clock_offsets(
                        false,
                        p0.map(|p0| p0.delta_khz),
                        p0.map(|p0| p0.core_range_khz),
                        true,
                    );
                    return if reading.successful && reading.offset_supported {
                        Ok(reading.offsets_mhz)
                    } else {
                        Err(String::from(NO_OFFSETS))
                    };
                }
                nvapi::STATUS_INCOMPATIBLE_VERSION => {}
                status => return Err(self.driver.nvapi.error_message(status)),
            }
        }
        Err(String::from("no supported P-state structure version"))
    }

    /// `SetClocks`：与当前值都相差不到 5 MHz 时不写。读不到当前值、或驱动不提供偏移时，
    /// 源码当作 0，所以没有设过偏移（-1）也算成功。
    pub fn set_offsets(&self, (core, memory): (i32, i32)) -> Result<(), String> {
        let current = self.offsets().ok();
        let Some(plan) = plan_clock_offsets(clock_bounds(), core, memory, current) else {
            return Ok(());
        };
        let set = self
            .driver
            .nvapi
            .function::<GetStructFn>(function_id::GPU_SET_PSTATES20)
            .ok_or(NOT_SUPPORTED_MESSAGE)?;
        let mut words =
            nvapi::p0_offsets_request(plan.clocks[0].delta_khz, plan.clocks[1].delta_khz);
        match unsafe { set(self.driver.gpu, words.as_mut_ptr()) } {
            STATUS_OK => Ok(()),
            status => {
                let asleep = self.require_active().err();
                Err(asleep.unwrap_or_else(|| self.driver.nvapi.error_message(status)))
            }
        }
    }

    /// `GetMaxGPUCLock`：0 表示没有上限。
    pub fn limit(&self) -> Result<i32, String> {
        self.require_active()?;
        let get = self
            .driver
            .nvapi
            .function::<GetStructFn>(function_id::GPU_GET_CLOCK_BOOST_LOCK)
            .ok_or(NOT_SUPPORTED_MESSAGE)?;
        let mut words = nvapi::clock_boost_lock_request();
        match unsafe { get(self.driver.gpu, words.as_mut_ptr()) } {
            STATUS_OK => match decode_clock_limit(nvapi::first_clock_lock(&words)) {
                -1 => Err(String::from("the driver reports no clock lock entries")),
                limit => Ok(limit),
            },
            status => Err(self.driver.nvapi.error_message(status)),
        }
    }

    /// `GetMaxGPUPower`（瓦）；读不到时是机型的默认值。会唤醒独显。
    pub fn max_power(model: &str) -> i32 {
        let query = [
            "--query-gpu=power.max_limit",
            "--format=csv,noheader,nounits",
        ];
        let output = nvidia_smi(&query).unwrap_or_default();
        max_gpu_power(model, &output, '.', Some(','))
    }

    /// `SetMaxGPUClock`：源码经 PowerShell 执行 `nvidia-smi`，这里直接执行
    /// System32 中的同一程序，它会唤醒独显。读不到现值时照样执行，源码当作 -1。
    pub fn set_limit(&self, requested: i32) -> Result<(), String> {
        let current = self.limit().unwrap_or(-1);
        let args = match plan_clock_limit(clock_bounds(), requested, current) {
            ClockLimitChange::Unchanged => return Ok(()),
            ClockLimitChange::Lock { min_mhz, max_mhz } => {
                vec![String::from("-lgc"), format!("{min_mhz},{max_mhz}")]
            }
            ClockLimitChange::Reset => vec![String::from("-rgc")],
        };
        nvidia_smi(&args).map(drop)
    }
}

fn nvidia_smi<S: AsRef<std::ffi::OsStr>>(args: &[S]) -> Result<String, String> {
    let root = std::env::var_os("SystemRoot").ok_or("SystemRoot is not set")?;
    let output = Command::new(
        std::path::Path::new(&root)
            .join("System32")
            .join("nvidia-smi.exe"),
    )
    .args(args)
    .creation_flags(CREATE_NO_WINDOW)
    .output()
    .map_err(|error| format!("nvidia-smi: {error}"))?;
    let text = crate::text::decode_console(&output.stdout)
        .trim()
        .to_string();
    if output.status.success() {
        Ok(text)
    } else {
        Err(format!("nvidia-smi: {text}"))
    }
}

impl NvidiaReader {
    pub fn clocks(&self) -> NvidiaClocks {
        NvidiaClocks {
            driver: self.driver.clone(),
        }
    }

    /// `new NvidiaGpuControl()` 的 GetInternalDiscreteGpu 部分。FullName 与
    /// 超频上下限只服务写入路径，这里不读。
    /// `nvml_seconds` 是设置 `nv_interval`：两次读功耗和显存之间至少隔几秒。
    pub fn open(fresh: bool, nvml_seconds: i32) -> Option<Self> {
        Some(Self {
            driver: Driver::open(fresh)?,
            nvml: Nvml::default(),
            last_state: GpuState::Off,
            last_state_tick: -asus_planner::silicon::nvidia::STATE_CACHE_MS,
            nvml_interval: nvml_interval_ms(nvml_seconds),
            power_tick: 0,
            power: None,
            vram_tick: 0,
            vram: None,
            temperature: (None, 0),
        })
    }

    /// 按 `HardwareControl.ReadSensorsOverlay` 的顺序：使用率、显存、时脉、功耗。
    /// 每项各自做一次状态检查，500 ms 内复用缓存状态。功耗和显存要用 NVML，只在 `nvml` 为真时读。
    pub fn read(&mut self, nvml: bool, cpu_celsius: f32) -> NvidiaReading {
        let usage_percent = self.gpu_use();
        let vram_mib = nvml.then(|| self.vram_info()).flatten();
        let clock_mhz = self.gpu_clock();
        let power_w = nvml.then(|| self.gpu_power()).flatten();
        let temperature_c = self.gpu_temperature(cpu_celsius);
        NvidiaReading {
            state: self.last_state,
            usage_percent,
            clock_mhz,
            power_w,
            vram_mib,
            temperature_c,
        }
    }

    /// `GetGpuState`。只有这里会在独显非 Active 时调用 NVAPI。
    pub fn gpu_state(&mut self) -> GpuState {
        match gpu_state_read(true, self.last_state, self.last_state_tick, tick()) {
            StateRead::Use(state) => state,
            StateRead::Query => {
                let observation = self.driver.nvapi.current_pstate(self.driver.gpu);
                self.last_state =
                    classify_gpu_state(observation.as_ref().map(|_| ()).map_err(String::as_str));
                self.last_state_tick = tick();
                self.last_state
            }
        }
    }

    /// `GetGpuUse`：非 Active 时不调用 GetUsages。调用失败对应
    /// HardwareControl 捕获异常后的 null。
    pub fn gpu_use(&mut self) -> Option<i32> {
        let state = self.gpu_state();
        if state != GpuState::Active {
            return None;
        }
        gpu_use(
            true,
            state,
            self.driver.nvapi.gpu_usage_percent(self.driver.gpu),
        )
    }

    /// `GetGpuClock`：非 Active 时不调用 GetAllClockFrequencies。
    pub fn gpu_clock(&mut self) -> Option<i32> {
        let state = self.gpu_state();
        if state != GpuState::Active {
            return None;
        }
        gpu_clock_mhz(
            true,
            state,
            self.driver.nvapi.graphics_clock_khz(self.driver.gpu),
        )
    }

    /// `GetCurrentTemperature`：Off 为空；非 Active 时不调用 GetThermalSettings，沿用上一次的值，
    /// 直到源码该重读的时间。0 至 124 以外的值按 `HardwareControl.GetGPUTemp` 丢弃。
    pub fn gpu_temperature(&mut self, cpu_celsius: f32) -> Option<i32> {
        let now = tick() as i32;
        let (last, read_at) = self.temperature;
        match self.gpu_state() {
            GpuState::Off => return None,
            GpuState::Asleep => {
                return last.filter(|_| !asleep_refresh_due(last, read_at, now, cpu_celsius));
            }
            GpuState::Active => {}
        }
        if let Some(value) = self.driver.nvapi.gpu_temperature(self.driver.gpu) {
            self.temperature = (Some(value), now);
        }
        self.temperature.0.filter(|value| (0..125).contains(value))
    }

    /// `GetGpuPower`：Off 时关闭 NVML 并返回 null，Asleep 返回 0，
    /// Active 时按 nv_interval 缓存，NVML 失败记为 0。
    pub fn gpu_power(&mut self) -> Option<f32> {
        let state = self.gpu_state();
        let plan = gpu_power_read(
            true,
            state,
            self.power,
            self.power_tick,
            tick(),
            self.nvml_interval,
        );
        match plan {
            PowerRead::Missing => None,
            PowerRead::ShutdownNvml => {
                self.nvml.shutdown();
                None
            }
            PowerRead::Value(value) => value,
            PowerRead::ReadNvmlThenShutdown => {
                self.power_tick = tick();
                self.power = Some(gpu_power_value(self.nvml.power_mw()));
                self.power
            }
        }
    }

    /// `GetVramInfo`：非 Active 返回 null，Active 时按 nv_interval 缓存。
    pub fn vram_info(&mut self) -> Option<VramMiB> {
        let state = self.gpu_state();
        let plan = vram_read(
            true,
            state,
            self.vram,
            self.vram_tick,
            tick(),
            self.nvml_interval,
        );
        match plan {
            MemoryRead::Value(value) => value,
            MemoryRead::ReadNvmlThenShutdown => {
                self.vram_tick = tick();
                self.vram = self.nvml.memory();
                self.vram
            }
        }
    }
}
