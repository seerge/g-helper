//! `AmbientLight`：键盘灯随环境光变化。打开这项设置时才有一个每两秒读一次的线程。

use crate::control::Control;
use crate::journal;
use asus_planner::input::dispatcher::AmbientBacklight;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::Duration;
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::core::{GUID, HRESULT, IUnknown, IUnknown_Vtbl, interface};

const INTERVAL: Duration = Duration::from_secs(2);
const SENSOR_MANAGER: GUID = GUID::from_u128(0x77a1c827_fcd2_4689_8915_9d613cc5fa3e);
/// 与计划层的 `AMBIENT_LIGHT_SENSOR_TYPE`、`AMBIENT_LIGHT_LUX_KEY` 相同。
const SENSOR_TYPE: GUID = GUID::from_u128(0x97f115c8_599a_4153_8894_d2d12899918a);
const LUX: PropertyKey = PropertyKey(GUID::from_u128(0xe4c77ce2_dcb7_46e9_8439_4fec548833a6), 2);
const VT_R4: u16 = 4;

#[repr(C)]
struct PropertyKey(GUID, u32);

/// PROPVARIANT：前两字节是类型，数值从第 8 字节开始。
#[repr(C)]
#[derive(Default)]
struct Variant([u64; 3]);

#[interface("bd77db67-45a8-42dc-8d00-6dcf15f8377a")]
unsafe trait ISensorManager: IUnknown {
    unsafe fn sensors_by_category(
        &self,
        category: *const GUID,
        found: *mut Option<ISensorCollection>,
    ) -> HRESULT;
    unsafe fn sensors_by_type(
        &self,
        kind: *const GUID,
        found: *mut Option<ISensorCollection>,
    ) -> HRESULT;
}

#[interface("23571e11-e545-4dd8-a337-b89bf44b10df")]
unsafe trait ISensorCollection: IUnknown {
    unsafe fn at(&self, index: u32, sensor: *mut Option<ISensor>) -> HRESULT;
    unsafe fn count(&self, count: *mut u32) -> HRESULT;
}

/// 只用到最后一个方法，前面的只为保持次序。
#[interface("5fa08f80-2657-458e-af75-46f73fa6ac5c")]
unsafe trait ISensor: IUnknown {
    unsafe fn id(&self, id: *mut GUID) -> HRESULT;
    unsafe fn category(&self, category: *mut GUID) -> HRESULT;
    unsafe fn kind(&self, kind: *mut GUID) -> HRESULT;
    unsafe fn name(&self, name: *mut *mut u16) -> HRESULT;
    unsafe fn property(&self, key: *const PropertyKey, value: *mut Variant) -> HRESULT;
    unsafe fn properties(&self, keys: *mut c_void, values: *mut *mut c_void) -> HRESULT;
    unsafe fn fields(&self, keys: *mut *mut c_void) -> HRESULT;
    unsafe fn set_properties(&self, values: *mut c_void, results: *mut *mut c_void) -> HRESULT;
    unsafe fn supports(&self, key: *const PropertyKey, supported: *mut i16) -> HRESULT;
    unsafe fn state(&self, state: *mut i32) -> HRESULT;
    unsafe fn data(&self, report: *mut Option<ISensorDataReport>) -> HRESULT;
}

#[interface("0ab9df9b-c4b5-4796-8898-0470706a2e1d")]
unsafe trait ISensorDataReport: IUnknown {
    unsafe fn timestamp(&self, time: *mut c_void) -> HRESULT;
    unsafe fn value(&self, key: *const PropertyKey, value: *mut Variant) -> HRESULT;
}

/// 合着上盖、翻成帐篷或因闲置关灯时不调整。
pub static BLOCKED: AtomicBool = AtomicBool::new(false);
static RESET: AtomicBool = AtomicBool::new(false);
static RUNNING: Mutex<Option<mpsc::Sender<()>>> = Mutex::new(None);

fn sensors() -> Option<ISensorCollection> {
    unsafe {
        let manager: ISensorManager = CoCreateInstance(&SENSOR_MANAGER, None, CLSCTX_ALL).ok()?;
        let mut found = None;
        manager
            .sensors_by_type(&SENSOR_TYPE, &mut found)
            .ok()
            .ok()?;
        found
    }
}

fn with_com<T>(run: impl FnOnce() -> T) -> T {
    let started = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let result = run();
    if started {
        unsafe { CoUninitialize() };
    }
    result
}

/// `IsSupported`。
pub fn supported() -> bool {
    with_com(|| {
        let mut count = 0;
        sensors().is_some_and(|found| unsafe { found.count(&mut count) }.is_ok() && count > 0)
    })
}

/// `GetLux`；读不到时丢掉传感器，下次重新找。
fn lux(sensor: &mut Option<ISensor>) -> Option<f32> {
    if sensor.is_none() {
        unsafe { sensors()?.at(0, sensor) }.ok().ok()?;
    }
    let mut report = None;
    let read = unsafe { sensor.as_ref()?.data(&mut report) };
    let Some(report) = report.filter(|_| read.is_ok()) else {
        *sensor = None;
        return None;
    };
    let mut value = Variant::default();
    unsafe { report.value(&LUX, &mut value) }.ok().ok()?;
    (value.0[0] as u16 == VT_R4).then(|| f32::from_bits(value.0[1] as u32))
}

/// 键盘灯恢复自动亮度后，重新判断一次。
pub fn reset() {
    RESET.store(true, Ordering::Release);
}

/// `AmbientLight.Init`。
pub fn init(control: &Arc<Control>) {
    let mut running = RUNNING.lock().unwrap_or_else(PoisonError::into_inner);
    if !control.is("backlight_ambient") || !supported() {
        *running = None;
        return;
    }
    if running.is_some() {
        return;
    }
    let (sender, stop) = mpsc::channel();
    *running = Some(sender);
    let control = Arc::clone(control);
    std::thread::spawn(move || {
        with_com(|| {
            let mut sensor = None;
            let mut state = AmbientBacklight::default();
            while stop.recv_timeout(INTERVAL) == Err(mpsc::RecvTimeoutError::Timeout) {
                if RESET.swap(false, Ordering::AcqRel) {
                    state = AmbientBacklight::default();
                }
                if BLOCKED.load(Ordering::Acquire) {
                    continue;
                }
                let threshold = control.option("backlight_ambient_lux");
                let maximum = control.keyboard().0;
                let Some(level) = state.observe(lux(&mut sensor), threshold, maximum, false) else {
                    continue;
                };
                if let Err(error) = control.send_level(level) {
                    journal::write(&format!("ambient light: {error}"));
                }
            }
        });
    });
}
