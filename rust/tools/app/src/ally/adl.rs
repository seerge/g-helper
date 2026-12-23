//! AMD 内显的帧率、功耗、使用率和 FPS 上限（`AmdAdl2.cs`、`AmdGpuControl.cs`）。

use crate::journal;
use crate::nvidia_reader::{load_library, proc_address};
use asus_planner::ally::FpsLimitRequest;
use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::null_mut;

const OK: i32 = 0;
const MAX_PATH: usize = 256;
const MAX_ADAPTERS: usize = 40;
const MAX_SENSORS: usize = 256;
const AMD: i32 = 1002;
const INTEGRATED: i32 = 1 << 1;
const ACTIVITY_GFX: usize = 19;
const ASIC_POWER: usize = 23;

type Context = *mut c_void;
type Allocate = unsafe extern "system" fn(i32) -> *mut c_void;
type Create = unsafe extern "system" fn(Allocate, i32, *mut Context) -> i32;
type Count = unsafe extern "system" fn(Context, *mut i32) -> i32;
type Adapters = unsafe extern "system" fn(Context, *mut Adapter, i32) -> i32;
type Family = unsafe extern "system" fn(Context, i32, *mut i32, *mut i32) -> i32;
type Query = unsafe extern "system" fn(Context, i32, *mut Log) -> i32;
type Metrics = unsafe extern "system" fn(Context, i32, i32) -> i32;
type Frames = unsafe extern "system" fn(Context, i32, i32, *mut f32) -> i32;
type GetLimit = unsafe extern "system" fn(Context, i32, *mut LimitOutput) -> i32;
type SetLimit = unsafe extern "system" fn(Context, i32, LimitInput) -> i32;
type Displays = unsafe extern "system" fn(Context, i32, *mut i32, *mut *mut Display, i32) -> i32;
type GetSce = unsafe extern "system" fn(Context, i32, i32, *mut i32, *mut i32) -> i32;
type SetSce = unsafe extern "system" fn(Context, i32, i32, i32) -> i32;

/// `ADLDisplayInfo`。
#[repr(C)]
struct Display {
    /// 逻辑序号、物理序号，以及所属显卡的这两个序号。
    id: [i32; 4],
    controller: i32,
    name: [u8; MAX_PATH],
    manufacturer: [u8; MAX_PATH],
    kind: i32,
    output: i32,
    connector: i32,
    mask: i32,
    value: i32,
}

/// `ADLAdapterInfo`。
#[repr(C)]
#[derive(Clone, Copy)]
struct Adapter {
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

/// `ADLPMLogDataOutput`：每个读数是“是否支持”和数值。
#[repr(C)]
struct Log {
    size: i32,
    sensors: [[i32; 2]; MAX_SENSORS],
}

/// `ADLFPSSettingsOutput`。
#[repr(C)]
#[derive(Default)]
struct LimitOutput {
    size: i32,
    ac_enabled: i32,
    dc_enabled: i32,
    ac: i32,
    dc: i32,
    bounds: [i32; 4],
}

/// `ADLFPSSettingsInput`，按值传入。
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct LimitInput {
    size: i32,
    global: i32,
    ac: i32,
    dc: i32,
    reserved: [i32; 6],
}

const _: () = assert!(size_of::<Adapter>() == 9 * 4 + 6 * MAX_PATH);

// `ADL_Main_Memory_Alloc`：源码也用 `Marshal.AllocCoTaskMem`。
unsafe extern "system" fn allocate(size: i32) -> *mut c_void {
    unsafe { windows_sys::Win32::System::Com::CoTaskMemAlloc(size.max(0) as usize) }
}

/// 显示器省电的读取、写入和所在的显示器；旧驱动没有。
struct Sce {
    get: GetSce,
    set: SetSce,
    displays: Displays,
}

pub struct Adl {
    sce: Option<Sce>,
    context: Context,
    adapter: i32,
    query: Query,
    start: Metrics,
    stop: Metrics,
    frames: Frames,
    get_limit: GetLimit,
    set_limit: SetLimit,
}

// SAFETY: 只由手柄线程使用，创建之后不再换线程。
unsafe impl Send for Adl {}

impl Adl {
    /// 没有 AMD 驱动或没有内显时返回 None。
    pub fn open() -> Option<Self> {
        let library = load_library("atiadlxx.dll")?;
        unsafe {
            let create: Create = proc_address(library, b"ADL2_Main_Control_Create\0")?;
            let count: Count = proc_address(library, b"ADL2_Adapter_NumberOfAdapters_Get\0")?;
            let adapters: Adapters = proc_address(library, b"ADL2_Adapter_AdapterInfo_Get\0")?;
            let family: Family = proc_address(library, b"ADL2_Adapter_ASICFamilyType_Get\0")?;
            let mut context = null_mut();
            if create(allocate, 1, &mut context) != OK || context.is_null() {
                return None;
            }
            let mut number = 0;
            count(context, &mut number);
            if number <= 0 {
                return None;
            }
            let mut list: Vec<Adapter> = vec![std::mem::zeroed(); MAX_ADAPTERS];
            let size = (MAX_ADAPTERS * size_of::<Adapter>()) as i32;
            if adapters(context, list.as_mut_ptr(), size) != OK {
                return None;
            }
            let found = list.iter().find(|adapter| {
                let (mut kind, mut valid) = (0, 0);
                adapter.exist != 0
                    && adapter.present != 0
                    && adapter.vendor == AMD
                    && family(context, adapter.index, &mut kind, &mut valid) == OK
                    && kind & valid & INTEGRATED != 0
            })?;
            Some(Self {
                sce: (|| {
                    Some(Sce {
                        get: proc_address(library, b"ADL2_Display_SCE_State_Get\0")?,
                        set: proc_address(library, b"ADL2_Display_SCE_State_Set\0")?,
                        displays: proc_address(library, b"ADL2_Display_DisplayInfo_Get\0")?,
                    })
                })(),
                context,
                adapter: found.index,
                query: proc_address(library, b"ADL2_New_QueryPMLogData_Get\0")?,
                start: proc_address(library, b"ADL2_Adapter_FrameMetrics_Start\0")?,
                stop: proc_address(library, b"ADL2_Adapter_FrameMetrics_Stop\0")?,
                frames: proc_address(library, b"ADL2_Adapter_FrameMetrics_Get\0")?,
                get_limit: proc_address(library, b"ADL2_FPS_Settings_Get\0")?,
                set_limit: proc_address(library, b"ADL2_FPS_Settings_Set\0")?,
            })
        }
    }

    /// `FindSceDisplay`。
    fn sce_display(&self) -> Option<(&Sce, i32)> {
        let sce = self.sce.as_ref()?;
        let (mut count, mut buffer) = (0, null_mut());
        let status =
            unsafe { (sce.displays)(self.context, self.adapter, &mut count, &mut buffer, 0) };
        if status != OK || buffer.is_null() {
            return None;
        }
        let list = unsafe { std::slice::from_raw_parts(buffer, count.max(0) as usize) };
        let found = list
            .iter()
            .filter(|display| display.value & 1 != 0)
            .map(|display| display.id[0])
            .find(|index| self.sce_state(sce, *index).is_some());
        unsafe { windows_sys::Win32::System::Com::CoTaskMemFree(buffer.cast()) };
        found.map(|index| (sce, index))
    }

    fn sce_state(&self, sce: &Sce, display: i32) -> Option<i32> {
        let (mut state, mut default) = (0, 0);
        let status = unsafe {
            (sce.get)(
                self.context,
                self.adapter,
                display,
                &mut state,
                &mut default,
            )
        };
        (status == OK).then_some(state)
    }

    pub fn oled_optimization(&self) -> bool {
        let state = self
            .sce_display()
            .and_then(|(sce, display)| self.sce_state(sce, display));
        asus_planner::silicon::amd::oled_optimization_enabled(state)
    }

    pub fn disable_oled_optimization(&self) -> bool {
        self.sce_display().is_some_and(|(sce, display)| unsafe {
            (sce.set)(self.context, self.adapter, display, 1) == OK
        })
    }

    pub fn start(&self) {
        unsafe { (self.start)(self.context, self.adapter, 0) };
    }

    pub fn stop(&self) {
        unsafe { (self.stop)(self.context, self.adapter, 0) };
    }

    pub fn fps(&self) -> f32 {
        let mut fps = 0.;
        let status = unsafe { (self.frames)(self.context, self.adapter, 0, &mut fps) };
        if status == OK { fps } else { 0. }
    }

    fn sensor(&self, index: usize) -> Option<i32> {
        let mut log = Log {
            size: 0,
            sensors: [[0; 2]; MAX_SENSORS],
        };
        let status = unsafe { (self.query)(self.context, self.adapter, &mut log) };
        let [supported, value] = log.sensors[index];
        (status == OK && supported != 0).then_some(value)
    }

    pub fn power(&self) -> i32 {
        self.sensor(ASIC_POWER).unwrap_or(0)
    }

    pub fn usage(&self) -> Option<i32> {
        self.sensor(ACTIVITY_GFX)
    }

    pub fn limit(&self) -> Option<i32> {
        let mut limit = LimitOutput::default();
        let status = unsafe { (self.get_limit)(self.context, self.adapter, &mut limit) };
        (status == OK).then_some(limit.ac)
    }

    pub fn set_limit(&self, request: FpsLimitRequest) {
        let input = LimitInput {
            global: request.global_settings,
            ac: request.ac_fps,
            dc: request.dc_fps,
            ..LimitInput::default()
        };
        let status = unsafe { (self.set_limit)(self.context, self.adapter, input) };
        journal::write(&format!("FPS Limit: {} ({status})", request.ac_fps));
    }
}
