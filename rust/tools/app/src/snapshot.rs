//! 定时读取的硬件和系统状态。全部只读，在读取线程上执行。
#![allow(unsafe_op_in_unsafe_fn)]

use crate::amd_gpu::{AmdSource, adapter_name};
use crate::battery_rate::BatteryRate;
use crate::control::Control;
use crate::curve_edit::Curves;
use crate::machine::Cpu;
use crate::nvidia_reader::{NvidiaClocks, NvidiaReader, NvidiaReading};
use crate::screen::ScreenState;
use crate::status_format::{charging_name, degrees, gpu_mode, percent, rpm};
use crate::t;
use crate::text::on_or_off;
use crate::windows_sensors::{
    CpuClockReader, CpuPowerReader, CpuTemperatureReader, PowerSources, read_design_capacity,
};
use crate::windows_settings::{
    PlanSetting, PowerMode, read_plan_setting, read_power_mode, read_refresh_rates,
};
use asus_acpi::{
    DeviceId, FanDevice, ReadOnlyAcpi, ReadOnlyBackend, dsts_device_value, dsts_fan_hysteresis,
    dsts_fan_value, gpu_eco_device, is_empty_fan_curve, running_foreign_writer,
};
use asus_hid::enumerate as enumerate_hid_devices;
use asus_model::ModelIdentity;
use asus_planner::hardware_control::battery_device::{
    native_battery_state_from_call, native_battery_state_request,
};
use asus_planner::hardware_control::cpu_power::CPU_POWER_COUNTER_CONFIG_KEY;
use asus_planner::hardware_control::cpu_sensors::{
    MEMORYSTATUSEX_BYTES, SystemTimes, cpu_usage_from_system_times, memory_status_request,
    ram_info_from_call,
};
use asus_planner::hardware_control::wmi::{
    BatteryHealthRead, battery_health_refresh_reads, battery_health_value,
};
use asus_planner::peripherals::classify_hid_product_ids;
use asus_planner::silicon::amd::{DiscreteSensors, IntegratedSensors, should_load_adl};
use asus_planner::silicon::nvidia::GpuState;
use asus_planner::telemetry::{
    BatteryChargeState, CpuUsageSampler, GpuTemperatureCandidates, NativeBatteryState, RamUsage,
    battery_percentage, battery_rate_watts, select_gpu_temperature,
};
use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, SystemTime};
use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows_sys::Win32::System::Power::CallNtPowerInformation;
use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows_sys::Win32::System::Registry::{
    HKEY_LOCAL_MACHINE, RRF_RT_REG_BINARY, RRF_RT_REG_SZ, RegGetValueW,
};
use windows_sys::Win32::System::SystemInformation::{
    GetLocalTime, GetTickCount64, GlobalMemoryStatusEx,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetSystemTimes};

/// 当前显卡的读数，不分厂商：先看独显，AMD 内显机型再看内显。
#[derive(Clone, Copy, Debug, Default)]
pub struct GpuReading {
    pub usage_percent: Option<i32>,
    pub clock_mhz: Option<i32>,
    pub power_w: Option<f64>,
    /// 已用和总量（MB）。
    pub vram_mib: Option<(i64, i64)>,
    /// 独显驱动给的温度。
    pub temperature_c: Option<i32>,
    /// AMD 内显的温度。
    pub integrated_c: Option<i32>,
}

/// 每次快速刷新都读的传感器。
#[derive(Clone, Debug, Default)]
pub struct Sensors {
    pub cpu_usage: Option<u8>,
    pub cpu_clock: Option<i32>,
    pub cpu_power: Option<f64>,
    pub cpu_temperature: Option<i32>,
    pub gpu_temperature: Option<i32>,
    pub nvidia: Option<NvidiaReading>,
    pub gpu: GpuReading,
    pub cpu_fan: Option<i32>,
    pub gpu_fan: Option<i32>,
    pub mid_fan: Option<i32>,
    pub battery: Option<NativeBatteryState>,
    pub battery_health: f64,
    pub ram: Option<RamUsage>,
    pub app_memory: Option<u64>,
}

/// 变化较慢、读取较贵的设置。
#[derive(Clone, Debug, Default)]
pub struct Settings {
    pub gpu_eco: Option<i32>,
    pub gpu_mux: Option<i32>,
    /// 接着 XG Mobile 时，有没有启用。
    pub xgm: Option<bool>,
    pub boot_sound: Option<i32>,
    pub power_mode: Option<PowerMode>,
    pub boost: Option<(u32, u32)>,
    pub pcie: Option<(u32, u32)>,
    pub standby_network: Option<(u32, u32)>,
    pub hibernate_after: Option<(u32, u32)>,
    pub refresh: Option<(u32, u32)>,
    pub screen: ScreenState,
    /// 核心偏移、显存偏移、上限；独显不在 Active 时为 None，避免唤醒它。
    pub clocks: Option<(i32, i32, i32)>,
    /// 读它们之前写过几次（`Control::clock_writes`）。
    pub clock_writes: u64,
    /// `IsClockOffsetSupported` 为假。
    pub no_offsets: bool,
    pub firmware_curves: [Option<Curves>; 3],
    /// CPU、GPU 和中间风扇在 30 至 100 °C 的最低百分比。
    pub fan_floors: [Option<[u8; 8]>; 3],
    /// 独显基础功耗、现在增加的瓦数，以及显卡允许的最高总功耗（独显使用中才读一次）。
    pub gpu_base: Option<i32>,
    pub gpu_extra: Option<i32>,
    pub gpu_max: Option<i32>,
    pub hysteresis: Option<(i32, i32)>,
    /// 正在运行、会写同样端点的其他 ASUS 控制程序。
    pub foreign_writer: Option<String>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Peripherals {
    pub count: Option<usize>,
    pub kinds: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Snapshot {
    pub model: ModelIdentity,
    /// 独显的全名；没有独显时为空。
    pub gpu_name: String,
    pub sensors: Sensors,
    pub settings: Settings,
    pub peripherals: Peripherals,
    pub updated: String,
}

/// 只在读取线程上使用。
pub struct Reader {
    control: Arc<Control>,
    backend: Result<ReadOnlyBackend, String>,
    cpu_sampler: CpuUsageSampler,
    system: SystemSensors,
    pub snapshot: Snapshot,
}

impl Reader {
    pub fn new(control: Arc<Control>) -> Self {
        let model = control.model.clone();
        let mut system = SystemSensors::new(&control);
        let gpu_name = system.gpu_name();
        Self {
            control,
            backend: asus_acpi::open_read_only().map_err(|error| error.to_string()),
            cpu_sampler: CpuUsageSampler::new(),
            system,
            snapshot: Snapshot {
                model,
                gpu_name,
                sensors: Sensors::default(),
                settings: Settings::default(),
                peripherals: Peripherals::default(),
                updated: timestamp(),
            },
        }
    }

    /// 已经加载显卡厂商的程序库。
    pub fn gpu_loaded(&self) -> bool {
        self.system.nvidia.is_some() || self.system.amd.loaded()
    }

    pub fn nvidia_loaded(&self) -> bool {
        self.system.nvidia.is_some()
    }

    /// 已经加载的 AMD 独显的名称。
    pub fn amd_name(&mut self) -> Option<String> {
        (self.system.amd.discrete()).map(|gpu| gpu.name.clone())
    }

    pub fn load_gpu(&mut self) {
        self.system.open_gpu(false);
    }

    /// 切到节能期间不加载显卡的程序库。
    pub fn hold_gpu(&mut self, held: bool) {
        if held && !self.system.amd.held {
            self.release_gpu();
        }
        self.system.amd.held = held;
    }

    /// `DisposeGpuControl`。
    pub fn release_gpu(&mut self) {
        self.system.nvidia = None;
        self.system.amd.release();
    }

    /// `RecreateGpuControl`：显卡刚接通，重新找一次。
    pub fn reopen_gpu(&mut self) -> bool {
        // 先卸载再加载，与源码相同。
        self.release_gpu();
        self.system.open_gpu(true);
        let found = self.nvidia_loaded() || self.system.amd.discrete().is_some();
        if found {
            self.snapshot.gpu_name = self.system.gpu_name();
        }
        found
    }

    /// `HardwareControl.GetCPUUsage`：`GetSystemTimes` 失败时保留上一次读数。
    pub fn sample_cpu(&mut self) {
        let tick = unsafe { GetTickCount64() };
        if let Some(value) =
            cpu_usage_from_system_times(&mut self.cpu_sampler, system_times(), tick)
        {
            self.snapshot.sensors.cpu_usage = Some(value);
        }
    }

    fn device(&self, device: DeviceId) -> Option<i32> {
        dsts_device_value(&self.backend.as_ref().ok()?.read_dsts(device).ok()?).ok()
    }

    fn fan(&self, device: DeviceId) -> Option<i32> {
        dsts_fan_value(&self.backend.as_ref().ok()?.read_dsts(device).ok()?).ok()
    }

    /// `gpu_power`：有画面要显示独显的功耗和显存。
    pub fn read_sensors(&mut self, gpu_power: bool) {
        let battery = self.system.battery_rate.apply(
            native_battery_state(),
            self.snapshot.model.is_ally(),
            self.backend.as_ref().ok(),
        );
        let acpi = self.device(DeviceId::TEMP_CPU);
        let cpu_temperature = self.system.cpu_temperature.read(acpi);
        let gpu_temperature = self.device(DeviceId::TEMP_GPU);
        let nvidia = (self.system.nvidia.as_mut())
            .map(|nvidia| nvidia.read(gpu_power, cpu_temperature.unwrap_or(-1) as f32));
        let mut gpu = self.system.gpu(nvidia, gpu_temperature, gpu_power);
        let (cpu_power, igpu_power) = self.system.power(&self.control, gpu_power);
        gpu.power_w = igpu_power.or(gpu.power_w);
        self.snapshot.sensors = Sensors {
            cpu_usage: self.snapshot.sensors.cpu_usage,
            cpu_clock: self.system.cpu_clock.read(),
            cpu_power,
            cpu_temperature,
            gpu_temperature,
            nvidia,
            gpu,
            cpu_fan: self.fan(DeviceId::CPU_FAN),
            gpu_fan: self.fan(DeviceId::GPU_FAN),
            mid_fan: self.fan(DeviceId::MID_FAN),
            battery,
            battery_health: self.system.battery_health(battery),
            ram: ram_usage_now(),
            app_memory: app_memory(),
        };
        self.snapshot.updated = timestamp();
    }

    pub fn read_settings(&mut self) {
        let model = &self.snapshot.model;
        let mux = if model.is_vivo_zen_pro() {
            DeviceId::GPU_MUX_VIVO
        } else {
            DeviceId::GPU_MUX_ROG
        };
        let eco = gpu_eco_device(model.is_vivo_zen_pro());
        let active =
            (self.snapshot.sensors.nvidia).is_some_and(|reading| reading.state == GpuState::Active);
        let mut no_offsets = self.snapshot.settings.no_offsets;
        // 先看写过几次再读：读的时候又写了，读到的就不算数。
        let clock_writes = self.control.clock_writes.load(Ordering::Acquire);
        let clocks = match &self.system.nvidia {
            // 没有加载时保留上一次的结果，除非后来写过。
            None if clock_writes == self.snapshot.settings.clock_writes => {
                self.snapshot.settings.clocks
            }
            None => None,
            Some(nvidia) if active => {
                let clocks = nvidia.clocks();
                let mut offsets = clocks.offsets();
                no_offsets =
                    matches!(&offsets, Err(error) if error == crate::nvidia_reader::NO_OFFSETS);
                if no_offsets {
                    offsets = Ok((0, 0));
                }
                let offsets = offsets.ok();
                offsets.and_then(|(core, memory)| Some((core, memory, clocks.limit().ok()?)))
            }
            Some(_) => None,
        };
        let mut firmware_curves = self.snapshot.settings.firmware_curves;
        if let Ok(backend) = &self.backend {
            for (mode, curves) in firmware_curves.iter_mut().enumerate() {
                if curves.is_none() {
                    *curves = self::firmware_curves(backend, mode as u32);
                }
            }
        }
        let gpu_base = self.device(DeviceId::GPU_BASE).filter(|base| *base > 0);
        let gpu_eco = self.device(eco);
        // `InitGPUPower`：每次打开风扇窗口都读，会唤醒独显；没有打开过时等它使用中再读。
        let asked = self.control.asks_gpu_total.swap(false, Ordering::AcqRel);
        let known = self.snapshot.settings.gpu_max;
        let reads = asked && gpu_eco != Some(1) || active && known.is_none();
        let gpu_max = if reads && gpu_base.is_some() {
            Some(NvidiaClocks::max_power(&self.snapshot.model.model))
        } else {
            known
        };
        self.snapshot.settings = Settings {
            gpu_base,
            gpu_extra: gpu_base.and_then(|_| self.device(DeviceId::GPU_POWER)),
            gpu_max,
            hysteresis: self.backend.as_ref().ok().and_then(|backend| {
                dsts_fan_hysteresis(&backend.read_dsts(DeviceId::FAN_HYSTERESIS).ok()?).ok()?
            }),
            gpu_eco,
            gpu_mux: self.device(mux),
            xgm: (self.device(DeviceId::GPU_XG_CONNECTED) == Some(1))
                .then(|| self.device(DeviceId::GPU_XG) == Some(1)),
            screen: ScreenState::read(&self.control.model, |device| self.device(device)),
            boot_sound: self.device(DeviceId::BOOT_SOUND),
            power_mode: read_power_mode().ok(),
            boost: read_plan_setting(PlanSetting::Boost).ok(),
            pcie: read_plan_setting(PlanSetting::PcieLinkState).ok(),
            standby_network: read_plan_setting(PlanSetting::StandbyNetwork).ok(),
            hibernate_after: read_plan_setting(PlanSetting::HibernateAfter).ok(),
            refresh: read_refresh_rates(),
            clocks,
            clock_writes,
            no_offsets,
            firmware_curves,
            fan_floors: [FanDevice::Cpu, FanDevice::Gpu, FanDevice::Mid].map(|fan| {
                let bytes = self.backend.as_ref().ok()?.read_fan_floor(fan).ok()?;
                bytes.get(..8)?.try_into().ok()
            }),
            foreign_writer: match running_foreign_writer() {
                Ok(found) => found.map(|found| found.to_string()),
                Err(error) => Some(error.to_string()),
            },
            error: self.backend.as_ref().err().cloned(),
        };
    }

    /// 列出 ASUS 的 HID 设备，单独低频执行。
    pub fn read_peripherals(&mut self) {
        self.snapshot.peripherals = match enumerate_hid_devices(Some(0x0b05)) {
            Ok(devices) => Peripherals {
                count: Some(devices.len()),
                kinds: Some(hid_peripheral_summary(&devices)).filter(|kinds| !kinds.is_empty()),
            },
            Err(_) => Peripherals::default(),
        };
    }
}

/// 固件在切换到某个模式后载入的默认曲线（`GetFanCurve`）。
pub fn firmware_curves(backend: &ReadOnlyBackend, mode: u32) -> Option<Curves> {
    let curve = |fan| -> Option<[u8; 16]> {
        backend
            .read_fan_curve(fan, mode)
            .ok()?
            .get(..16)?
            .try_into()
            .ok()
    };
    Some(Curves {
        main: [curve(FanDevice::Cpu)?, curve(FanDevice::Gpu)?],
        mid: firmware_curve(backend, FanDevice::Mid, mode),
        xgm: None,
    })
}

/// 全为 0 表示固件没有这个风扇的曲线。
pub fn firmware_curve(backend: &ReadOnlyBackend, fan: FanDevice, mode: u32) -> Option<[u8; 16]> {
    let bytes = backend.read_fan_curve(fan, mode).ok()?;
    let curve: [u8; 16] = bytes.get(..16)?.try_into().ok()?;
    (!is_empty_fan_curve(&curve)).then_some(curve)
}

impl Snapshot {
    /// `GetGPUTemp`：先用独显驱动的温度，再用固件的，最后是 AMD 内显的。
    pub fn gpu_temperature(&self) -> Option<i32> {
        select_gpu_temperature(GpuTemperatureCandidates {
            gpu_control_celsius: self.sensors.gpu.temperature_c.map(|value| value as f32),
            acpi_celsius: self.sensors.gpu_temperature,
            amd_igpu_celsius: self.sensors.gpu.integrated_c.map(|value| value as f32),
        })
        .map(|value| value as i32)
        .filter(|value| *value > 0)
    }

    pub fn charge_percent(&self) -> Option<f64> {
        let battery = self.sensors.battery?;
        battery_percentage(battery.remaining_capacity_mwh, battery.max_capacity_mwh)
    }

    /// “所有读数”页。
    pub fn readings(&self, batteries: &str) -> Vec<(String, String)> {
        let sensors = &self.sensors;
        let settings = &self.settings;
        let peripherals = &self.peripherals;
        let text = |value: &Option<String>| value.clone().unwrap_or_else(|| String::from("—"));
        let mut rows = vec![
            (t!("Model", "型號", "型号"), self.model.short().to_owned()),
            (String::from("BIOS"), self.model.bios.clone()),
            (
                t!("ACPI driver", "ACPI 驅動", "ACPI 驱动"),
                settings
                    .error
                    .clone()
                    .unwrap_or_else(|| t!("ready", "可用", "可用")),
            ),
            (
                t!("CPU load", "CPU 負載", "CPU 负载"),
                cpu_usage_label(sensors.cpu_usage),
            ),
            (
                t!("CPU clock", "CPU 時脈", "CPU 频率"),
                cpu_clock_label(sensors.cpu_clock),
            ),
            (
                t!("CPU power", "CPU 功耗", "CPU 功耗"),
                cpu_power_label(sensors.cpu_power),
            ),
            (
                t!("CPU temperature", "CPU 溫度", "CPU 温度"),
                degrees(sensors.cpu_temperature),
            ),
            (t!("CPU fan", "CPU 風扇", "CPU 风扇"), rpm(sensors.cpu_fan)),
            (
                t!("GPU temperature", "GPU 溫度", "GPU 温度"),
                gpu_temperature_label(self.gpu_temperature(), sensors),
            ),
            (t!("GPU fan", "GPU 風扇", "GPU 风扇"), rpm(sensors.gpu_fan)),
            (
                t!("NVIDIA GPU", "NVIDIA 顯示卡", "NVIDIA 显卡"),
                nvidia_activity_label(sensors.nvidia),
            ),
            (
                t!("NVIDIA power", "NVIDIA 功耗", "NVIDIA 功耗"),
                nvidia_power_label(sensors.nvidia),
            ),
            (
                t!("GPU load", "GPU 負載", "GPU 负载"),
                gpu_label(sensors.gpu),
            ),
            (
                t!("Graphics mode", "顯示模式", "显卡模式"),
                match gpu_mode(settings.gpu_eco, settings.gpu_mux) {
                    "Eco" => t!("Eco", "節能模式", "集显模式"),
                    "Standard" => t!("Standard", "標準模式", "标准模式"),
                    "Ultimate" => t!("Ultimate", "獨顯輸出", "独显直连"),
                    other => other.to_owned(),
                },
            ),
            (t!("Memory", "記憶體", "内存"), ram_label(sensors.ram)),
            (String::from("VRAM"), vram_label(sensors.gpu.vram_mib)),
            (
                t!("Battery", "電池", "电池"),
                percent(self.charge_percent().map(|value| (value * 100.0) as i16)),
            ),
            (
                t!("Charging", "充電狀態", "充电状态"),
                battery_power_label(sensors.battery),
            ),
            (
                t!("Battery Health", "電池健康度", "电池健康度"),
                battery_health_label(sensors.battery_health),
            ),
            (
                t!("ASUS devices", "ASUS 裝置", "ASUS 设备"),
                hid_count_label(peripherals.count),
            ),
            (
                t!("Device types", "裝置類型", "设备类型"),
                text(&peripherals.kinds),
            ),
            (
                t!("Device batteries", "裝置電量", "设备电量"),
                batteries.to_owned(),
            ),
            (
                t!(
                    "Other ASUS tools",
                    "其他 ASUS 控制程式",
                    "其他 ASUS 控制程序"
                ),
                settings
                    .foreign_writer
                    .clone()
                    .unwrap_or_else(|| t!("none running", "沒有執行", "没有运行")),
            ),
            (
                t!("This app's memory", "本程式記憶體", "本程序内存"),
                sensors.app_memory.map_or_else(
                    || String::from("—"),
                    |bytes| format!("{:.1} MB", bytes as f64 / 1_048_576.0),
                ),
            ),
            (
                t!("Last read", "最近讀取", "最近读取"),
                self.updated.clone(),
            ),
        ];
        // 只有带第三个风扇的机型才有这一行。
        if let Some(raw) = sensors.mid_fan.filter(|raw| *raw >= 0) {
            let after = rows
                .iter()
                .position(|(name, _)| *name == t!("GPU fan", "GPU 風扇", "GPU 风扇"));
            rows.insert(
                after.map_or(0, |row| row + 1),
                (t!("Middle fan", "中間風扇", "中间风扇"), rpm(Some(raw))),
            );
        }
        rows
    }
}

/// 本进程的工作集字节数。
fn app_memory() -> Option<u64> {
    let mut counters = PROCESS_MEMORY_COUNTERS {
        cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        ..PROCESS_MEMORY_COUNTERS::default()
    };
    let ok = unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) };
    (ok != 0).then_some(counters.WorkingSetSize as u64)
}

pub fn detected_identity() -> ModelIdentity {
    let bios = r"HARDWARE\DESCRIPTION\System\BIOS";
    let value = |name| registry_string(bios, name).unwrap_or_else(|| String::from("unknown"));
    ModelIdentity::new(value("SystemProductName"), value("BIOSVersion"))
}

pub fn detected_cpu() -> Cpu {
    let value = |name| {
        let key = r"HARDWARE\DESCRIPTION\System\CentralProcessor\0";
        registry_string(key, name).unwrap_or_default()
    };
    Cpu {
        name: value("ProcessorNameString"),
        amd: value("VendorIdentifier") == "AuthenticAMD",
    }
}

/// 本次开机的时间，和 Windows 上次正常关机的时间。
pub fn boot_times() -> (SystemTime, Option<SystemTime>) {
    let up = Duration::from_millis(unsafe { GetTickCount64() });
    let mut ticks = 0u64;
    let mut size = 8u32;
    let (key, name) = (
        wide(r"SYSTEM\CurrentControlSet\Control\Windows"),
        wide("ShutdownTime"),
    );
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_BINARY,
            null_mut(),
            (&raw mut ticks).cast(),
            &mut size,
        )
    };
    // FILETIME 从 1601 年算起，单位 100 纳秒。
    let since_1970 = ticks
        .checked_sub(116_444_736_000_000_000)
        .map(|ticks| Duration::from_micros(ticks / 10));
    let shut_down = since_1970
        .filter(|_| status == 0 && size == 8)
        .map(|since| SystemTime::UNIX_EPOCH + since);
    (SystemTime::now() - up, shut_down)
}

pub fn registry_string(subkey: &str, value_name: &str) -> Option<String> {
    let subkey = wide(subkey);
    let value_name = wide(value_name);
    let mut buffer = [0u16; 512];
    let mut byte_count = (buffer.len() * size_of::<u16>()) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            subkey.as_ptr(),
            value_name.as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            buffer.as_mut_ptr() as *mut c_void,
            &mut byte_count,
        )
    };
    if status != 0 || byte_count < size_of::<u16>() as u32 {
        return None;
    }
    let units = (byte_count as usize / size_of::<u16>()).min(buffer.len());
    let value = String::from_utf16_lossy(&buffer[..units]);
    let value = value.trim_matches('\0').trim();
    (!value.is_empty()).then(|| value.to_owned())
}

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// 本地时间，时:分:秒。
pub fn timestamp() -> String {
    let mut now = SYSTEMTIME::default();
    unsafe { GetLocalTime(&mut now) };
    format!("{:02}:{:02}:{:02}", now.wHour, now.wMinute, now.wSecond)
}

/// 日志用的本地日期和时间。
pub fn date_and_time() -> String {
    let mut now = SYSTEMTIME::default();
    unsafe { GetLocalTime(&mut now) };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        now.wYear, now.wMonth, now.wDay, now.wHour, now.wMinute, now.wSecond
    )
}

fn hid_count_label(value: Option<usize>) -> String {
    value.map_or_else(
        || t!("unavailable", "無法讀取", "无法读取"),
        |count| count.to_string(),
    )
}

fn hid_peripheral_summary(devices: &[asus_hid::HidDeviceSummary]) -> String {
    let product_ids = devices
        .iter()
        .map(|device| device.product_id)
        .collect::<Vec<_>>();
    let counts = classify_hid_product_ids(&product_ids);
    let kinds = [
        (counts.keyboards, t!("keyboard", "鍵盤", "键盘")),
        (counts.headsets, t!("headset", "耳機", "耳机")),
        (counts.mice, t!("mouse", "滑鼠", "鼠标")),
        (counts.other, t!("other", "其他", "其他")),
    ];
    let found = kinds.iter().filter(|(count, _)| *count > 0);
    let named: Vec<_> = found
        .map(|(count, name)| format!("{name} {count}"))
        .collect();
    named.join(", ")
}

fn filetime_ticks(time: FILETIME) -> i64 {
    (i64::from(time.dwHighDateTime) << 32) | i64::from(time.dwLowDateTime)
}

fn system_times() -> Option<SystemTimes> {
    let mut idle = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    let ok = unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) };
    (ok != 0).then(|| SystemTimes {
        idle: filetime_ticks(idle),
        kernel: filetime_ticks(kernel),
        user: filetime_ticks(user),
    })
}

/// `HardwareControl.GetRAMInfo`：按移植的 `MEMORYSTATUSEX` 布局调用。
fn ram_usage_now() -> Option<RamUsage> {
    // 8 字节对齐的缓冲区，避免把 `u8` 数组当作结构体时未对齐。
    let mut words = [0u64; MEMORYSTATUSEX_BYTES / 8];
    let request = memory_status_request();
    let bytes = unsafe {
        std::slice::from_raw_parts_mut(words.as_mut_ptr().cast::<u8>(), MEMORYSTATUSEX_BYTES)
    };
    bytes.copy_from_slice(&request);
    let ok = unsafe { GlobalMemoryStatusEx(words.as_mut_ptr().cast()) } != 0;
    let bytes =
        unsafe { std::slice::from_raw_parts(words.as_ptr().cast::<u8>(), MEMORYSTATUSEX_BYTES) };
    ram_info_from_call(ok, bytes)
}

/// `HardwareControl.GetNativeBatteryState`：`CallNtPowerInformation(SystemBatteryState)`。
pub fn native_battery_state() -> Option<NativeBatteryState> {
    let request = native_battery_state_request();
    let mut words = [0u32; 8];
    let status = unsafe {
        CallNtPowerInformation(
            request.information_level,
            null(),
            request.input_length,
            words.as_mut_ptr().cast(),
            request.output_length,
        )
    };
    let bytes = unsafe { std::slice::from_raw_parts(words.as_ptr().cast::<u8>(), 32) };
    native_battery_state_from_call(status as u32, bytes)
}

fn battery_power_label(state: Option<NativeBatteryState>) -> String {
    let Some(state) = state else {
        return String::from("—");
    };
    let label = match state.charge_state() {
        BatteryChargeState::Unknown => return t!("no battery", "沒有電池", "没有电池"),
        BatteryChargeState::Charging => charging_name(true),
        BatteryChargeState::Discharging => charging_name(false),
        BatteryChargeState::Idle => t!("idle", "未充電", "未充电"),
    };
    match battery_rate_watts(state.rate_mw) {
        Some(watts) => format!("{label}, {watts:.1} W"),
        None => label,
    }
}

/// 状态、使用率和时脉；非 Active 时源码不读后两项。
fn nvidia_activity_label(reading: Option<NvidiaReading>) -> String {
    let Some(reading) = reading else {
        return t!("not found", "找不到", "找不到");
    };
    let state = match reading.state {
        GpuState::Active => t!("active", "運作中", "运行中"),
        GpuState::Asleep => t!("asleep", "休眠", "休眠"),
        GpuState::Off => on_or_off(false),
    };
    let mut parts = vec![state];
    if let Some(usage) = reading.usage_percent {
        parts.push(format!("{usage}%"));
    }
    if let Some(clock) = reading.clock_mhz {
        parts.push(format!("{clock} MHz"));
    }
    parts.join(", ")
}

/// 显卡温度和它的来源。
fn gpu_temperature_label(shown: Option<i32>, sensors: &Sensors) -> String {
    let source = if shown.is_none() {
        return degrees(None);
    } else if shown == sensors.gpu.temperature_c {
        if sensors.nvidia.is_some() {
            "NVIDIA"
        } else {
            "AMD"
        }
    } else if shown == sensors.gpu_temperature {
        "ACPI"
    } else {
        "AMD"
    };
    format!("{} ({source})", degrees(shown))
}

fn vram_label(value: Option<(i64, i64)>) -> String {
    value.map_or_else(
        || String::from("—"),
        |(used, total)| format!("{used}/{total} MiB"),
    )
}

/// 当前显卡的使用率、频率和功耗；内显也算。
fn gpu_label(gpu: GpuReading) -> String {
    let parts: Vec<String> = [
        gpu.usage_percent.map(|value| format!("{value}%")),
        gpu.clock_mhz.map(|value| format!("{value} MHz")),
        gpu.power_w.map(|value| format!("{value:.1} W")),
    ]
    .into_iter()
    .flatten()
    .collect();
    if parts.is_empty() {
        String::from("—")
    } else {
        parts.join(", ")
    }
}

fn nvidia_power_label(reading: Option<NvidiaReading>) -> String {
    reading
        .and_then(|reading| reading.power_w)
        .map_or_else(|| String::from("—"), |watts| format!("{watts:.1} W"))
}

fn cpu_power_label(value: Option<f64>) -> String {
    value.map_or_else(|| String::from("—"), |value| format!("{value:.1} W"))
}

fn cpu_clock_label(value: Option<i32>) -> String {
    value.map_or_else(|| String::from("—"), |value| format!("{value} MHz"))
}

fn cpu_usage_label(value: Option<u8>) -> String {
    value.map_or_else(|| String::from("—"), |value| format!("{value}%"))
}

fn ram_label(value: Option<RamUsage>) -> String {
    value.map_or_else(
        || String::from("—"),
        |ram| format!("{}%, {:.1} GB", ram.percent, ram.used_mib as f64 / 1024.0),
    )
}

fn battery_health_label(value: f64) -> String {
    if value < 0.0 {
        String::from("—")
    } else {
        format!("{value:.1}%")
    }
}

struct SystemSensors {
    cpu_clock: CpuClockReader,
    cpu_power: CpuPowerReader,
    cpu_temperature: CpuTemperatureReader,
    battery_rate: BatteryRate,
    nvidia: Option<NvidiaReader>,
    amd: AmdSource,
    /// `NoGpu`：不找独显。
    no_gpu: bool,
    amd_igpu: bool,
    nvml_seconds: i32,
    design_capacity: Option<u32>,
}

impl SystemSensors {
    fn new(control: &Control) -> Self {
        let model = &control.model;
        let (no_gpu, amd_igpu) = (control.no_gpu(), model.is_amd_igpu());
        let mut system = Self {
            cpu_clock: CpuClockReader::new(),
            cpu_power: CpuPowerReader::new(),
            cpu_temperature: CpuTemperatureReader::new(model.contains_model("PZ13")),
            battery_rate: BatteryRate::default(),
            nvidia: None,
            amd: AmdSource::new(should_load_adl(no_gpu, amd_igpu)),
            no_gpu,
            amd_igpu,
            nvml_seconds: control.option("nv_interval").unwrap_or(0),
            design_capacity: None,
        };
        system.open_gpu(false);
        system
    }

    /// `RecreateGpuControl`：先找 NVIDIA，再找 AMD 独显。
    fn open_gpu(&mut self, fresh: bool) {
        if self.no_gpu || self.amd.held || self.nvidia.is_some() {
            return;
        }
        self.nvidia = NvidiaReader::open(fresh, self.nvml_seconds);
        if self.nvidia.is_none() {
            self.amd.get();
            if self.amd.discrete().is_none() {
                self.amd.release();
            }
        }
    }

    fn gpu_name(&mut self) -> String {
        if self.nvidia.is_some() {
            adapter_name(&["NVIDIA"])
        } else {
            (self.amd.discrete()).map_or_else(String::new, |gpu| gpu.name.clone())
        }
    }

    /// `ReadSensorsOverlay` 里显卡的部分；`detail` 为假时不读功耗和显存。
    fn gpu(
        &mut self,
        nvidia: Option<NvidiaReading>,
        acpi: Option<i32>,
        detail: bool,
    ) -> GpuReading {
        let mut gpu = GpuReading::default();
        if let Some(reading) = nvidia {
            gpu = GpuReading {
                usage_percent: reading.usage_percent,
                clock_mhz: reading.clock_mhz,
                power_w: reading.power_w.map(f64::from),
                vram_mib: reading.vram_mib,
                temperature_c: reading.temperature_c,
                integrated_c: None,
            };
        } else if let Some(amd) = self.amd.discrete() {
            let DiscreteSensors {
                temperature_c,
                utilization_percent,
                clock_mhz,
                power_w,
            } = amd.discrete();
            gpu = GpuReading {
                usage_percent: utilization_percent,
                clock_mhz,
                power_w: power_w.map(f64::from),
                vram_mib: detail.then(|| amd.vram()).flatten(),
                temperature_c,
                integrated_c: None,
            };
        }
        // 只有内显的 AMD 机型：独显没有给的读数由内显补上。
        let cold = !matches!(gpu.temperature_c, Some(0..125)) && !matches!(acpi, Some(1..125));
        if self.amd_igpu
            && (cold || detail)
            && let Some(amd) = self.amd.get()
        {
            let sensors: IntegratedSensors = amd.integrated();
            gpu.integrated_c = sensors.temperature_c;
            gpu.usage_percent = gpu.usage_percent.or(sensors.utilization_percent);
            gpu.clock_mhz = gpu.clock_mhz.or(sensors.clock_mhz);
            if detail && gpu.vram_mib.is_none() {
                gpu.vram_mib = amd.vram();
            }
        }
        gpu
    }

    /// CPU 和内显的功耗。`detail` 为假时只看 Windows 的计数器。
    fn power(&mut self, control: &Control, detail: bool) -> (Option<f64>, Option<f64>) {
        if control.reset_cpu_power.swap(false, Ordering::AcqRel) {
            self.cpu_power.reset();
        }
        let gpu_control = self.nvidia.is_some() || self.amd.discrete().is_some();
        let (cpu, igpu, writes) = self.cpu_power.read(PowerSources {
            amd_cpu: control.cpu.amd,
            amd_igpu: self.amd_igpu,
            gpu_control,
            cached: control.text(CPU_POWER_COUNTER_CONFIG_KEY),
            fallbacks: detail,
            amd: &mut self.amd,
        });
        for name in writes {
            control.set_text(CPU_POWER_COUNTER_CONFIG_KEY, &name);
        }
        (cpu, igpu)
    }

    /// `HardwareControl.RefreshBatteryHealth`：满充容量来自 `SystemBatteryState`。
    fn battery_health(&mut self, state: Option<NativeBatteryState>) -> f64 {
        let full = state.map(|state| state.max_capacity_mwh);
        let reads = battery_health_refresh_reads(self.design_capacity, full);
        if reads.contains(&BatteryHealthRead::ReadDesignCapacity) {
            self.design_capacity = read_design_capacity(self.design_capacity);
        }
        battery_health_value(self.design_capacity, full)
    }
}
