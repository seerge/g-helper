//! 只读系统传感器：PDH 性能计数器（CPU 时脉、功耗和温度）和 WMI（电池设计容量、PZ13 的温度）。
//!
//! 决策逻辑都来自 `asus_planner::hardware_control`，这里只做 Win32 / COM 调用。
//! windows-sys 不提供 COM 接口方法，所以 WMI 按 vtable 下标手动调用。

use crate::amd_gpu::{AmdGpu, AmdSource};
use crate::intel_msr::IntelMsr;
use asus_planner::hardware_control::cpu_power::{
    AMD_APU_CHANNEL_INSTANCE, AmdApuPowerState, CORE_INSTANCE_SUFFIX, CpuPowerInitState,
    ENERGY_METER_CATEGORY, ENERGY_METER_POWER_COUNTER, EnergyMeterProbe, IntelMsrPowerState,
    cores_power, init_cpu_power,
};
use asus_planner::hardware_control::cpu_sensors::{
    CpuClockPoll, CpuClockState, PROCESSOR_FREQUENCY_COUNTER, PROCESSOR_INFORMATION_CATEGORY,
    PROCESSOR_PERFORMANCE_COUNTER, PROCESSOR_TOTAL_INSTANCE,
};
use asus_planner::hardware_control::wmi::{
    CpuTempThrottle, DESIGN_CAPACITY_PROPERTY, DESIGN_CAPACITY_QUERY, PZ13_THERMAL_PROPERTY,
    PZ13_THERMAL_QUERY, THERMAL_ZONE_CATEGORY, THERMAL_ZONE_COUNTER, THERMAL_ZONE_INSTANCE,
    WMI_NAMESPACE, apply_design_capacity_rows, design_capacity_read_due,
};
use asus_planner::telemetry::{
    AmdPowerSplitCandidates, CpuPowerCandidates, CpuPowerFailureStep, EnergyChannelState,
    cpu_power_failure_plan, retain_cpu_power, select_cpu_power, select_cpu_temperature,
    split_amd_power,
};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{SysAllocString, SysFreeString};
use windows_sys::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoSetProxyBlanket, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows_sys::Win32::System::Performance::{
    PDH_FMT_COUNTERVALUE, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA, PDH_RAW_COUNTER,
    PERF_DETAIL_WIZARD, PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData,
    PdhEnumObjectItemsW, PdhGetFormattedCounterValue, PdhGetRawCounterValue, PdhOpenQueryW,
};
use windows_sys::Win32::System::Wmi::{
    WBEM_FLAG_FORWARD_ONLY, WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_INFINITE, WbemLocator,
};
use windows_sys::core::GUID;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

fn counter_path(counter: &str) -> String {
    format!("\\{PROCESSOR_INFORMATION_CATEGORY}({PROCESSOR_TOTAL_INSTANCE})\\{counter}")
}

/// 一个只含单个计数器的 PDH 查询。
struct PdhCounter {
    query: PDH_HQUERY,
    counter: PDH_HCOUNTER,
}

impl PdhCounter {
    /// `new PerformanceCounter(...)` 加首次 `NextValue()`：打开并采集一次。
    fn open(counter: &str) -> Option<Self> {
        Self::open_path(&counter_path(counter))
    }

    fn open_path(path: &str) -> Option<Self> {
        let path = wide(path);
        let mut query: PDH_HQUERY = null_mut();
        if unsafe { PdhOpenQueryW(null(), 0, &mut query) } != 0 {
            return None;
        }
        // 先包装查询句柄，后续任一步失败时由 Drop 关闭。
        let mut this = Self {
            query,
            counter: null_mut(),
        };
        if unsafe { PdhAddEnglishCounterW(this.query, path.as_ptr(), 0, &mut this.counter) } != 0 {
            return None;
        }
        (unsafe { PdhCollectQueryData(this.query) } == 0).then_some(this)
    }

    /// `NextValue()`：再采集一次并取格式化值。
    fn next_value(&self) -> Option<f32> {
        if unsafe { PdhCollectQueryData(self.query) } != 0 {
            return None;
        }
        let mut value = PDH_FMT_COUNTERVALUE::default();
        let status = unsafe {
            PdhGetFormattedCounterValue(self.counter, PDH_FMT_DOUBLE, null_mut(), &mut value)
        };
        (status == 0).then_some(unsafe { value.Anonymous.doubleValue } as f32)
    }

    /// 首次采集后的瞬时值（`Processor Frequency` 是瞬时计数器）。
    fn current_value(&self) -> Option<f32> {
        let mut value = PDH_FMT_COUNTERVALUE::default();
        let status = unsafe {
            PdhGetFormattedCounterValue(self.counter, PDH_FMT_DOUBLE, null_mut(), &mut value)
        };
        (status == 0).then_some(unsafe { value.Anonymous.doubleValue } as f32)
    }

    /// `NextSample()` 的 `RawValue` 和 `BaseValue`。
    fn raw(&self) -> Option<(i64, u32)> {
        let mut value = PDH_RAW_COUNTER::default();
        let status = unsafe { PdhGetRawCounterValue(self.counter, null_mut(), &mut value) };
        (status == 0).then_some((value.FirstValue, value.SecondValue as u32))
    }

    fn next_raw(&self) -> Option<(i64, u32)> {
        (unsafe { PdhCollectQueryData(self.query) } == 0).then(|| self.raw())?
    }
}

impl Drop for PdhCounter {
    fn drop(&mut self) {
        unsafe { PdhCloseQuery(self.query) };
    }
}

/// `HardwareControl.GetCPUClock` 与 `InitCPUClock`。源码在后台任务里初始化，
/// 本应用在第一次轮询时同步初始化，下一次轮询才读数，与源码“本次返回 null”一致。
pub struct CpuClockReader {
    state: CpuClockState,
    performance: Option<PdhCounter>,
}

impl CpuClockReader {
    pub fn new() -> Self {
        Self {
            state: CpuClockState::new(),
            performance: None,
        }
    }

    pub fn read(&mut self) -> Option<i32> {
        match self.state.poll() {
            CpuClockPoll::Failed | CpuClockPoll::InitPending => None,
            CpuClockPoll::StartInit => {
                let base = PdhCounter::open(PROCESSOR_FREQUENCY_COUNTER)
                    .and_then(|frequency| frequency.current_value());
                self.performance =
                    base.and_then(|_| PdhCounter::open(PROCESSOR_PERFORMANCE_COUNTER));
                let ready = base.filter(|_| self.performance.is_some());
                self.state.finish_init(ready);
                None
            }
            CpuClockPoll::ReadCounter => {
                let percent = self.performance.as_ref().and_then(PdhCounter::next_value);
                self.state.finish_read(percent)
            }
        }
    }
}

#[repr(C)]
struct RawVariant {
    vt: u16,
    reserved: [u16; 3],
    data: [u64; 2],
}

const VT_NULL: u16 = 1;
const VT_I4: u16 = 3;
const VT_UI4: u16 = 19;
const RPC_C_AUTHN_WINNT: u32 = 10;
const RPC_C_AUTHZ_NONE: u32 = 0;
const EOAC_NONE: u32 = 0;
const IID_IWBEM_LOCATOR: GUID = GUID::from_u128(0xdc12a687_737f_11cf_884d_00aa004b2e24);

#[link(name = "oleaut32")]
unsafe extern "system" {
    fn VariantClear(variant: *mut RawVariant) -> i32;
}

type Vtbl = *const *const c_void;

unsafe fn method<T: Copy>(object: *mut c_void, index: usize) -> T {
    let vtable = unsafe { *(object as *const Vtbl) };
    unsafe { std::mem::transmute_copy(&*vtable.add(index)) }
}

unsafe fn release(object: *mut c_void) {
    if !object.is_null() {
        let release: unsafe extern "system" fn(*mut c_void) -> u32 = unsafe { method(object, 2) };
        unsafe { release(object) };
    }
}

struct Bstr(*const u16);

impl Bstr {
    fn new(text: &str) -> Self {
        let text = wide(text);
        Self(unsafe { SysAllocString(text.as_ptr()) })
    }
}

impl Drop for Bstr {
    fn drop(&mut self) {
        unsafe { SysFreeString(self.0) };
    }
}

/// 在 `root\WMI` 执行只读查询，返回每一行的一个属性值。
/// 任何 COM 失败都返回 `None`，对应源码被吞掉的异常。
fn query_rows(query: &str, property: &str) -> Option<Vec<Option<u32>>> {
    unsafe {
        // 已初始化（S_FALSE）或线程模型不同（RPC_E_CHANGED_MODE）都可以继续使用 COM。
        let _ = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
        let mut locator: *mut c_void = null_mut();
        if CoCreateInstance(
            &WbemLocator,
            null_mut(),
            CLSCTX_INPROC_SERVER,
            &IID_IWBEM_LOCATOR,
            &mut locator,
        ) < 0
        {
            return None;
        }
        let rows = query_with_locator(locator, query, property);
        release(locator);
        rows
    }
}

unsafe fn query_with_locator(
    locator: *mut c_void,
    query: &str,
    property: &str,
) -> Option<Vec<Option<u32>>> {
    type ConnectServer = unsafe extern "system" fn(
        *mut c_void,
        *const u16,
        *const u16,
        *const u16,
        *const u16,
        i32,
        *const u16,
        *mut c_void,
        *mut *mut c_void,
    ) -> i32;
    let namespace = Bstr::new(WMI_NAMESPACE);
    let mut services: *mut c_void = null_mut();
    let connect: ConnectServer = unsafe { method(locator, 3) };
    if unsafe {
        connect(
            locator,
            namespace.0,
            null(),
            null(),
            null(),
            0,
            null(),
            null_mut(),
            &mut services,
        )
    } < 0
    {
        return None;
    }
    let rows = unsafe { query_with_services(services, query, property) };
    unsafe { release(services) };
    rows
}

unsafe fn query_with_services(
    services: *mut c_void,
    query: &str,
    property: &str,
) -> Option<Vec<Option<u32>>> {
    if unsafe {
        CoSetProxyBlanket(
            services,
            RPC_C_AUTHN_WINNT,
            RPC_C_AUTHZ_NONE,
            null(),
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            null(),
            EOAC_NONE,
        )
    } < 0
    {
        return None;
    }
    type ExecQuery = unsafe extern "system" fn(
        *mut c_void,
        *const u16,
        *const u16,
        i32,
        *mut c_void,
        *mut *mut c_void,
    ) -> i32;
    let language = Bstr::new("WQL");
    let query = Bstr::new(query);
    let mut enumerator: *mut c_void = null_mut();
    let exec: ExecQuery = unsafe { method(services, 20) };
    if unsafe {
        exec(
            services,
            language.0,
            query.0,
            WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
            null_mut(),
            &mut enumerator,
        )
    } < 0
    {
        return None;
    }
    let rows = unsafe { collect_rows(enumerator, property) };
    unsafe { release(enumerator) };
    rows
}

unsafe fn collect_rows(enumerator: *mut c_void, property: &str) -> Option<Vec<Option<u32>>> {
    type Next = unsafe extern "system" fn(*mut c_void, i32, u32, *mut *mut c_void, *mut u32) -> i32;
    type Get = unsafe extern "system" fn(
        *mut c_void,
        *const u16,
        i32,
        *mut RawVariant,
        *mut i32,
        *mut i32,
    ) -> i32;
    let property = wide(property);
    let next: Next = unsafe { method(enumerator, 4) };
    let mut rows = Vec::new();
    loop {
        let mut object: *mut c_void = null_mut();
        let mut returned = 0;
        let status = unsafe { next(enumerator, WBEM_INFINITE, 1, &mut object, &mut returned) };
        if status < 0 {
            return None;
        }
        if returned == 0 {
            break;
        }
        let get: Get = unsafe { method(object, 4) };
        let mut value = RawVariant {
            vt: 0,
            reserved: [0; 3],
            data: [0; 2],
        };
        let status = unsafe {
            get(
                object,
                property.as_ptr(),
                0,
                &mut value,
                null_mut(),
                null_mut(),
            )
        };
        let row = match (status >= 0, value.vt) {
            (true, VT_I4 | VT_UI4) => Some(value.data[0] as u32),
            (true, VT_NULL) => None,
            _ => {
                unsafe {
                    VariantClear(&mut value);
                    release(object);
                }
                return None;
            }
        };
        unsafe {
            VariantClear(&mut value);
            release(object);
        }
        rows.push(row);
    }
    Some(rows)
}

/// `HardwareControl.ReadDesignCapacity`：设计容量大于 0 后不再查询。
pub fn read_design_capacity(current: Option<u32>) -> Option<u32> {
    if !design_capacity_read_due(current) {
        return current;
    }
    let rows = query_rows(DESIGN_CAPACITY_QUERY, DESIGN_CAPACITY_PROPERTY);
    apply_design_capacity_rows(current, rows.as_deref())
}

/// `GetCPUTempWMI`：PZ13 的 CPU 温度，单位为十分之一开尔文。
pub fn read_pz13_temperature() -> Option<f64> {
    let rows = query_rows(PZ13_THERMAL_QUERY, PZ13_THERMAL_PROPERTY)?;
    Some(f64::from((*rows.first()?).unwrap_or(0)))
}

/// 固件不报告 CPU 温度时用的性能计数器，单位为开尔文。计数器留着重用。
pub fn read_thermal_zone() -> Option<f32> {
    thread_local! {
        static COUNTER: RefCell<Option<PdhCounter>> = const { RefCell::new(None) };
    }
    COUNTER.with_borrow_mut(|counter| {
        if counter.is_none() {
            *counter = PdhCounter::open_path(&format!(
                "\\{THERMAL_ZONE_CATEGORY}({THERMAL_ZONE_INSTANCE})\\{THERMAL_ZONE_COUNTER}"
            ));
        }
        counter.as_ref()?.next_value()
    })
}

/// `PerformanceCounterCategory(category).GetInstanceNames()`，经 PDH 两次调用取多字符串。
fn instance_names(category: &str) -> Option<Vec<String>> {
    let object = wide(category);
    let mut counters_len = 0u32;
    let mut instances_len = 0u32;
    let status = unsafe {
        PdhEnumObjectItemsW(
            null(),
            null(),
            object.as_ptr(),
            null_mut(),
            &mut counters_len,
            null_mut(),
            &mut instances_len,
            PERF_DETAIL_WIZARD,
            0,
        )
    };
    if status != PDH_MORE_DATA && status != 0 {
        return None;
    }
    let mut counters = vec![0u16; counters_len as usize];
    let mut instances = vec![0u16; instances_len as usize];
    let status = unsafe {
        PdhEnumObjectItemsW(
            null(),
            null(),
            object.as_ptr(),
            counters.as_mut_ptr(),
            &mut counters_len,
            instances.as_mut_ptr(),
            &mut instances_len,
            PERF_DETAIL_WIZARD,
            0,
        )
    };
    if status != 0 {
        return None;
    }
    Some(
        String::from_utf16_lossy(&instances)
            .split('\0')
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .collect(),
    )
}

fn energy_meter_path(instance: &str) -> String {
    format!("\\{ENERGY_METER_CATEGORY}({instance})\\{ENERGY_METER_POWER_COUNTER}")
}

/// `HardwareControl.GetCPUTemp`：固件没有温度时用 Windows 的热区计数器，PZ13 只问 WMI。
pub struct CpuTemperatureReader {
    pz13: bool,
    thermal_zone: Option<PdhCounter>,
    throttle: CpuTempThrottle,
    last: Option<i32>,
}

impl CpuTemperatureReader {
    pub fn new(pz13: bool) -> Self {
        Self {
            pz13,
            thermal_zone: None,
            throttle: CpuTempThrottle::new(),
            last: None,
        }
    }

    /// `acpi` 为负表示固件没有这项读数。后备来源最多每两秒读一次。
    pub fn read(&mut self, acpi: Option<i32>) -> Option<i32> {
        let acpi = acpi.map(|value| value as f32);
        let missing = acpi.is_none_or(|value| value < 0.);
        if self.pz13 || missing {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |time| time.as_secs() as i64);
            if !self.throttle.should_read(now) {
                return self.last;
            }
        }
        let wmi = self
            .pz13
            .then(|| query_rows(PZ13_THERMAL_QUERY, PZ13_THERMAL_PROPERTY))
            .flatten()
            .and_then(|rows| rows.first().map(|row| f64::from(row.unwrap_or(0))));
        let thermal = (!self.pz13 && missing)
            .then(|| self.thermal_zone())
            .flatten();
        let reading = select_cpu_temperature(self.pz13, wmi, acpi, thermal);
        self.last = (reading.celsius >= 0.).then_some(reading.celsius.round() as i32);
        self.last
    }

    /// 单位是开尔文。
    fn thermal_zone(&mut self) -> Option<f32> {
        if self.thermal_zone.is_none() {
            self.thermal_zone = PdhCounter::open_path(&format!(
                "\\{THERMAL_ZONE_CATEGORY}({THERMAL_ZONE_INSTANCE})\\{THERMAL_ZONE_COUNTER}"
            ));
        }
        let value = self.thermal_zone.as_ref()?.next_value();
        if value.is_none() {
            self.thermal_zone = None;
        }
        value
    }
}

/// `EnergyChannel`：从累计能量算功率。
struct EnergyChannel {
    counter: PdhCounter,
    state: EnergyChannelState,
}

impl EnergyChannel {
    fn open(instance: &str) -> Option<Self> {
        let counter = PdhCounter::open_path(&energy_meter_path(instance))?;
        let (energy, time) = counter.raw()?;
        Some(Self {
            counter,
            state: EnergyChannelState::new(energy, time),
        })
    }

    fn sample(&mut self) -> Option<f64> {
        let (energy, time) = self.counter.next_raw()?;
        self.state.sample(energy, time)
    }
}

/// `InitCPUPowerAsync` 的 PDH 实现。
#[derive(Default)]
struct PdhEnergyMeter {
    /// 选中的 `Energy Meter\Power` 计数器。
    counter: Option<PdhCounter>,
    /// 每个核心一个，只有 AMD 内显机型用。
    cores: BTreeMap<String, PdhCounter>,
    apu: Option<EnergyChannel>,
    cpu: Option<EnergyChannel>,
}

impl EnergyMeterProbe for PdhEnergyMeter {
    fn open_channel(&mut self, instance: &str) -> bool {
        let channel = EnergyChannel::open(instance);
        let opened = channel.is_some();
        if instance == AMD_APU_CHANNEL_INSTANCE {
            self.apu = channel;
        } else {
            self.cpu = channel;
        }
        opened
    }

    fn instance_names(&mut self) -> Option<Vec<String>> {
        instance_names(ENERGY_METER_CATEGORY)
    }

    fn open_power_counter(&mut self, instance: &str) -> bool {
        let Some(counter) = PdhCounter::open_path(&energy_meter_path(instance)) else {
            return false;
        };
        if instance.ends_with(CORE_INSTANCE_SUFFIX) {
            self.cores.insert(instance.to_owned(), counter);
        } else {
            self.counter = Some(counter);
        }
        true
    }
}

/// 读功耗时已经知道的情况。
pub struct PowerSources<'a> {
    pub amd_cpu: bool,
    pub amd_igpu: bool,
    /// 找到了独显；这时不拆分内显的功耗。
    pub gpu_control: bool,
    /// 上次选中的计数器（`cpu_power_counter`）。
    pub cached: Option<String>,
    /// 计数器没有读数时，允许问 PawnIO 或 AMD 驱动。
    pub fallbacks: bool,
    pub amd: &'a mut AmdSource,
}

/// `ReadSensorsOverlay` 的 CPU 功耗：能量计数器、Intel MSR、AMD APU 依次尝试，
/// 只有内显的 AMD 机型再拆成 CPU 和内显两份；五次空读之前保留上一次的值。
pub struct CpuPowerReader {
    state: CpuPowerInitState,
    meter: PdhEnergyMeter,
    read_errors: u8,
    null_ticks: u32,
    watts: Option<f64>,
    intel: (IntelMsrPowerState, IntelMsr),
    amd_apu: AmdApuPowerState,
}

impl CpuPowerReader {
    pub fn new() -> Self {
        Self {
            state: CpuPowerInitState::default(),
            meter: PdhEnergyMeter::default(),
            read_errors: 0,
            null_ticks: 0,
            watts: None,
            intel: (IntelMsrPowerState::new(), IntelMsr::default()),
            amd_apu: AmdApuPowerState::new(),
        }
    }

    /// `ResetCPUPowerCounter`，打开浮层时执行。与源码一样只清这两项，不重建已丢弃的计数器。
    pub fn reset(&mut self) {
        self.read_errors = 0;
        self.state.power_counter_failed = false;
    }

    /// CPU 和内显的功耗（瓦），以及要写进 `cpu_power_counter` 的值。
    pub fn read(&mut self, sources: PowerSources) -> (Option<f64>, Option<f64>, Vec<String>) {
        let writes = init_cpu_power(
            &mut self.state,
            sources.amd_igpu,
            sources.cached.as_deref(),
            &mut self.meter,
        );
        let energy_meter_mw = self.sample();
        let mut candidates = CpuPowerCandidates {
            energy_meter_mw,
            intel_msr_w: None,
            amd_apu_w: None,
        };
        let mut reading = select_cpu_power(candidates);
        if reading.is_none() && sources.fallbacks {
            let (state, port) = &mut self.intel;
            candidates.intel_msr_w = state.read(sources.amd_cpu, port).map(f64::from);
            candidates.amd_apu_w = self
                .amd_apu
                .read(sources.amd_cpu, || {
                    Some(sources.amd.get().map_or(0, AmdGpu::apu_power))
                })
                .map(f64::from);
            reading = select_cpu_power(candidates);
        }
        let mut cpu = reading.map(|reading| reading.watts);
        let mut igpu = None;
        if sources.amd_igpu && !sources.gpu_control {
            let cpu_channel_w = self.meter.cpu.as_mut().and_then(EnergyChannel::sample);
            let mut split = AmdPowerSplitCandidates {
                initial_cpu_w: cpu,
                apu_channel_w: self.meter.apu.as_mut().and_then(EnergyChannel::sample),
                cpu_channel_w,
                core_counter_w: None,
                gfx_power_w: None,
                core_power_w: None,
                asic_power_w: None,
            };
            if cpu_channel_w.is_none() {
                split.core_counter_w = self.cores_power();
            }
            let mut result = split_amd_power(split);
            if result.igpu_w.is_none()
                && sources.fallbacks
                && let Some(gpu) = sources.amd.get()
            {
                let sensors = gpu.integrated();
                split.gfx_power_w = sensors.graphics_power_w.map(f64::from);
                split.core_power_w = sensors.cpu_power_w.map(f64::from);
                split.asic_power_w = sensors.asic_power_w.map(f64::from);
                result = split_amd_power(split);
            }
            (cpu, igpu) = (result.cpu_w, result.igpu_w);
        }
        let (watts, ticks) = retain_cpu_power(self.watts, cpu, self.null_ticks);
        self.watts = watts;
        self.null_ticks = ticks;
        (watts, igpu, writes)
    }

    fn cores_power(&mut self) -> Option<f64> {
        let cores = &self.meter.cores;
        let watts = cores_power(&mut self.state.core_counters, |name| {
            cores.get(name)?.next_value()
        });
        if self.state.core_counters.is_none() {
            self.meter.cores.clear();
        }
        watts.map(f64::from)
    }

    fn sample(&mut self) -> Option<f64> {
        if self.state.power_counter_failed {
            return None;
        }
        let counter = self.meter.counter.as_ref()?;
        if let Some(value) = counter.next_value() {
            return Some(f64::from(value));
        }
        for step in cpu_power_failure_plan(self.read_errors) {
            match step {
                CpuPowerFailureStep::DisposeCounter => {
                    self.meter.counter = None;
                    self.state.power_counter = None;
                }
                CpuPowerFailureStep::RetryInitialization => {
                    self.state.power_counter_failed = false;
                    self.state.init_started = false;
                }
                CpuPowerFailureStep::DisableSource => self.state.power_counter_failed = true,
            }
        }
        self.read_errors = self.read_errors.saturating_add(1);
        None
    }
}
