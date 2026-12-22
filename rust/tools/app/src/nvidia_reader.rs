//! NVIDIA 遥测与时脉设置：NVAPI（状态、使用率、时脉、温度）和 NVML（功耗、显存）。
//!
//! 对应固定源码 `app/Gpu/NVidia/NvidiaGpuControl.cs` 的 GetInternalDiscreteGpu、
//! GetGpuState、GetGpuUse、GetGpuClock、GetGpuPower、GetVramInfo、ReadCurrentTemperature，以及
//! `app/Gpu/NVidia/NvmlHelper.cs` 的 Init、GetGpuPower、GetMemoryInfo、Shutdown。
//! 决策逻辑都来自 `asus_planner::silicon::{nvidia, nvapi}`，这里只做动态加载和调用。
//!
//! 温度只在 Active 时读取。源码的 ShouldRefresh 在 Asleep 时也会定期读温度，
//! 可能唤醒独显，这里不实现，由调用方回退到 ACPI 温度。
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
    StateRead, VramMiB, classify_gpu_state, decode_clock_limit, decode_clock_offsets,
    decode_nvml_memory, first_laptop_gpu, gpu_clock_mhz, gpu_power_read, gpu_power_value,
    gpu_state_read, gpu_use, max_gpu_power, nvml_interval_ms, plan_clock_limit, plan_clock_offsets,
    vram_read,
};
use std::ffi::c_void;
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::HMODULE;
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
/// .NET 不卸载 P/Invoke 加载的 DLL，这里同样不调用 FreeLibrary。
#[derive(Clone, Copy)]
struct NvApi {
    query: QueryInterfaceFn,
}

impl NvApi {
    fn load() -> Option<Self> {
        let module = load_library("nvapi64.dll")?;
        let query = unsafe { proc_address::<QueryInterfaceFn>(module, b"nvapi_QueryInterface\0") }?;
        Some(Self { query })
    }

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
    nvapi: NvApi,
    gpu: NvHandle,
    nvml: Nvml,
    last_state: GpuState,
    last_state_tick: i64,
    nvml_interval: i64,
    power_tick: i64,
    power: Option<f32>,
    vram_tick: i64,
    vram: Option<VramMiB>,
}

/// `SetClocks`、`SetMaxGPUClock` 及其读回。只在独显 Active 时访问，
/// 不像源码那样先读温度唤醒它。句柄与 `NvidiaReader` 共用，不单独卸载 NVAPI。
#[derive(Clone, Copy)]
pub struct NvidiaClocks {
    nvapi: NvApi,
    gpu: NvHandle,
}

// SAFETY: NVAPI 允许从任意线程调用。换显卡时读取线程会重新初始化 NVAPI，DLL 不卸载；
// 此时旧句柄的调用只返回错误码。
unsafe impl Send for NvidiaClocks {}
unsafe impl Sync for NvidiaClocks {}

const WAKE_TRIES: u32 = 20;
const WAKE_POLL: std::time::Duration = std::time::Duration::from_millis(100);
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 源码的默认范围：核心 ±250 MHz、显存 ±500 MHz、上限不低于 400 MHz。
pub fn clock_bounds() -> ClockBounds {
    ClockBounds::from_config(OffsetConfig {
        min_core: None,
        max_core: None,
        min_memory: None,
        max_memory: None,
        min_clock: None,
    })
}

impl NvidiaClocks {
    /// `ReadCurrentTemperature(true)`：读一次温度会唤醒独显，驱动随后才接受频率设置。
    pub fn wake(&self) {
        for _ in 0..WAKE_TRIES {
            self.nvapi.gpu_temperature(self.gpu);
            if self.nvapi.current_pstate(self.gpu).is_ok() {
                return;
            }
            std::thread::sleep(WAKE_POLL);
        }
    }

    /// `IsUsedGPU`：相隔一秒两次都超过 10%。休眠时不唤醒。
    pub fn in_use(&self) -> bool {
        let busy = || {
            self.nvapi.current_pstate(self.gpu).is_ok()
                && self
                    .nvapi
                    .gpu_usage_percent(self.gpu)
                    .is_some_and(|percent| percent > 10)
        };
        busy() && {
            std::thread::sleep(std::time::Duration::from_secs(1));
            busy()
        }
    }

    fn require_active(&self) -> Result<(), String> {
        self.nvapi.current_pstate(self.gpu).map_err(|error| {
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
            .nvapi
            .function::<GetStructFn>(function_id::GPU_GET_PSTATES20)
            .ok_or(NOT_SUPPORTED_MESSAGE)?;
        for mut words in nvapi::pstates20_requests() {
            match unsafe { get(self.gpu, words.as_mut_ptr()) } {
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
                        Err(String::from("the driver reports no adjustable P0 offsets"))
                    };
                }
                nvapi::STATUS_INCOMPATIBLE_VERSION => {}
                status => return Err(self.nvapi.error_message(status)),
            }
        }
        Err(String::from("no supported P-state structure version"))
    }

    /// `SetClocks`：与当前值都相差不到 5 MHz 时源码不写。
    pub fn set_offsets(&self, (core, memory): (i32, i32)) -> Result<(), String> {
        let current = self.offsets()?;
        let Some(plan) = plan_clock_offsets(clock_bounds(), core, memory, Some(current)) else {
            return Ok(());
        };
        let set = self
            .nvapi
            .function::<GetStructFn>(function_id::GPU_SET_PSTATES20)
            .ok_or(NOT_SUPPORTED_MESSAGE)?;
        let mut words =
            nvapi::p0_offsets_request(plan.clocks[0].delta_khz, plan.clocks[1].delta_khz);
        match unsafe { set(self.gpu, words.as_mut_ptr()) } {
            STATUS_OK => Ok(()),
            status => Err(self.nvapi.error_message(status)),
        }
    }

    /// `GetMaxGPUCLock`：0 表示没有上限。
    pub fn limit(&self) -> Result<i32, String> {
        self.require_active()?;
        let get = self
            .nvapi
            .function::<GetStructFn>(function_id::GPU_GET_CLOCK_BOOST_LOCK)
            .ok_or(NOT_SUPPORTED_MESSAGE)?;
        let mut words = nvapi::clock_boost_lock_request();
        match unsafe { get(self.gpu, words.as_mut_ptr()) } {
            STATUS_OK => match decode_clock_limit(nvapi::first_clock_lock(&words)) {
                -1 => Err(String::from("the driver reports no clock lock entries")),
                limit => Ok(limit),
            },
            status => Err(self.nvapi.error_message(status)),
        }
    }

    /// `GetMaxGPUPower`（瓦）；读不到时是机型的默认值。会唤醒独显，只在它使用中时调用。
    pub fn max_power(model: &str) -> i32 {
        let query = [
            "--query-gpu=power.max_limit",
            "--format=csv,noheader,nounits",
        ];
        let output = nvidia_smi(&query).unwrap_or_default();
        max_gpu_power(model, &output, '.', Some(','))
    }

    /// `SetMaxGPUClock`：源码经 PowerShell 执行 `nvidia-smi`，这里直接执行
    /// System32 中的同一程序。
    pub fn set_limit(&self, requested: i32) -> Result<(), String> {
        let args = match plan_clock_limit(clock_bounds(), requested, self.limit()?) {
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
            nvapi: self.nvapi,
            gpu: self.gpu,
        }
    }

    /// `new NvidiaGpuControl()` 的 GetInternalDiscreteGpu 部分。FullName 与
    /// 超频上下限只服务写入路径，这里不读。
    pub fn open() -> Option<Self> {
        let nvapi = NvApi::load()?;
        let gpu = nvapi.internal_discrete_gpu()?;
        Some(Self {
            nvapi,
            gpu,
            nvml: Nvml::default(),
            last_state: GpuState::Off,
            last_state_tick: -asus_planner::silicon::nvidia::STATE_CACHE_MS,
            // `AppConfig.Get("nv_interval", 0) * 1000`。
            nvml_interval: nvml_interval_ms(0),
            power_tick: 0,
            power: None,
            vram_tick: 0,
            vram: None,
        })
    }

    /// 按 `HardwareControl.ReadSensorsOverlay` 的顺序：使用率、显存、时脉、功耗。
    /// 每项各自做一次状态检查，500 ms 内复用缓存状态。
    pub fn read(&mut self) -> NvidiaReading {
        let usage_percent = self.gpu_use();
        let vram_mib = self.vram_info();
        let clock_mhz = self.gpu_clock();
        let power_w = self.gpu_power();
        let temperature_c = self.gpu_temperature();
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
                let observation = self.nvapi.current_pstate(self.gpu);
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
        gpu_use(true, state, self.nvapi.gpu_usage_percent(self.gpu))
    }

    /// `GetGpuClock`：非 Active 时不调用 GetAllClockFrequencies。
    pub fn gpu_clock(&mut self) -> Option<i32> {
        let state = self.gpu_state();
        if state != GpuState::Active {
            return None;
        }
        gpu_clock_mhz(true, state, self.nvapi.graphics_clock_khz(self.gpu))
    }

    /// `ReadCurrentTemperature`：非 Active 时不调用 GetThermalSettings。
    /// 0 至 124 以外的值按 `HardwareControl.GetGPUTemp` 丢弃。
    pub fn gpu_temperature(&mut self) -> Option<i32> {
        if self.gpu_state() != GpuState::Active {
            return None;
        }
        self.nvapi
            .gpu_temperature(self.gpu)
            .filter(|value| (0..125).contains(value))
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

impl Drop for NvidiaReader {
    /// `HardwareControl.DisposeGpuControl`（NVIDIA 分支）：NVML Shutdown 后卸载 NVAPI。
    fn drop(&mut self) {
        self.nvml.shutdown();
        self.nvapi.unload_all();
    }
}
