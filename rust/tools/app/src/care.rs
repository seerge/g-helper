//! 显卡没有完全切换时的补救、驱动错误，以及省电模式和电池报告
//! （`GPUModeControl`、`DeviceHelper`、`PowerNative.SetEnergySaver`、`BatteryControl`）。

use crate::control::Control;
use crate::registry::{self, HKEY_LOCAL_MACHINE};
use crate::snapshot::wide;
use crate::{journal, services};
use asus_acpi::write::ReadEvidence;
use asus_acpi::write::WriteAuthority;
use asus_acpi::{DeviceId, gpu_eco_device};
use asus_planner::orchestration::system_helpers::{DisplayDevice, gpu_error, split_device_id_list};
use std::os::windows::process::CommandExt;
use std::sync::atomic::Ordering;
use std::time::Duration;
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    CM_DRP_DEVICEDESC, CM_GETIDLIST_FILTER_CLASS, CM_GETIDLIST_FILTER_PRESENT,
    CM_Get_DevNode_Registry_PropertyW, CM_Get_DevNode_Status, CM_Get_Device_ID_List_SizeW,
    CM_Get_Device_ID_ListW, CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW, CR_SUCCESS,
};
use windows_sys::Win32::System::Power::{
    POWER_PLATFORM_ROLE_V2, PlatformRoleDesktop, PowerDeterminePlatformRoleEx,
};

const DISPLAY_CLASS: &str = "{4d36e968-e325-11ce-bfc1-08002be10318}";
const CHARGING_RATE_KEY: &str =
    r"SOFTWARE\ASUS\ASUS System Control Interface\AsusOptimization\ASUS Keyboard Hotkeys";
const POWER_KEY: &str = r"System\CurrentControlSet\Control\Power";
/// `SetEnergySaver` 发布的 WNF 状态。
const ENERGY_SAVER_STATE: u64 = 0x41C6_013D_A3BC_3075;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[link(name = "ntdll")]
unsafe extern "system" {
    fn RtlPublishWnfStateData(
        name: u64,
        kind: *const std::ffi::c_void,
        data: *const std::ffi::c_void,
        length: i32,
        scope: *const std::ffi::c_void,
    ) -> i32;
}

/// `GetGpuError`：独显的驱动报告了问题时的说明。
pub fn gpu_problem() -> Option<String> {
    let class = wide(DISPLAY_CLASS);
    let flags = CM_GETIDLIST_FILTER_CLASS | CM_GETIDLIST_FILTER_PRESENT;
    let list = unsafe {
        let mut length = 0;
        if CM_Get_Device_ID_List_SizeW(&mut length, class.as_ptr(), flags) != CR_SUCCESS {
            return None;
        }
        let mut buffer = vec![0u16; length as usize];
        if CM_Get_Device_ID_ListW(class.as_ptr(), buffer.as_mut_ptr(), length, flags) != CR_SUCCESS
        {
            return None;
        }
        String::from_utf16_lossy(&buffer)
    };
    let found: Vec<_> = split_device_id_list(&list)
        .map(|id| {
            let (status, name) = device_state(id);
            (id, status, name)
        })
        .collect();
    let devices: Vec<_> = found
        .iter()
        .map(|(id, status, name)| DisplayDevice {
            instance_id: id,
            status: *status,
            description: name.as_deref(),
        })
        .collect();
    gpu_error(&devices)
}

fn device_state(id: &str) -> (Option<(u32, u32)>, Option<String>) {
    unsafe {
        let mut device = 0;
        let id = wide(id);
        if CM_Locate_DevNodeW(&mut device, id.as_ptr(), CM_LOCATE_DEVNODE_NORMAL) != CR_SUCCESS {
            return (None, None);
        }
        let (mut status, mut problem) = (0, 0);
        let read = CM_Get_DevNode_Status(&mut status, &mut problem, device, 0) == CR_SUCCESS;
        let mut name = [0u16; 256];
        let mut size = size_of_val(&name) as u32;
        let named = CM_Get_DevNode_Registry_PropertyW(
            device,
            CM_DRP_DEVICEDESC,
            std::ptr::null_mut(),
            name.as_mut_ptr().cast(),
            &mut size,
            0,
        ) == CR_SUCCESS;
        let text = &name[..(size as usize / 2).min(name.len())];
        (
            read.then_some((status, problem)),
            named.then(|| String::from_utf16_lossy(text)),
        )
    }
}

/// `SetEnergySaver(false)`。
pub fn stop_energy_saver() -> Result<(), String> {
    let off = 2u32;
    let status = unsafe {
        RtlPublishWnfStateData(
            ENERGY_SAVER_STATE,
            std::ptr::null(),
            (&raw const off).cast(),
            size_of_val(&off) as i32,
            std::ptr::null(),
        )
    };
    if status >= 0 {
        Ok(())
    } else {
        Err(format!("RtlPublishWnfStateData returned {status:#x}"))
    }
}

/// `GetBatterySaverStatus` 优先看的值；没有这个值时为 None。
pub fn energy_saver_state() -> Option<bool> {
    registry::dword(HKEY_LOCAL_MACHINE, POWER_KEY, "EnergySaverState").map(|state| state == 1)
}

/// `CheckSystemDarkModeStatus`：任务栏的颜色；没有这个值时是浅色。
pub fn dark_taskbar() -> bool {
    const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
    registry::dword(registry::HKEY_CURRENT_USER, KEY, "SystemUsesLightTheme") == Some(0)
}

/// `BatteryReport`：Windows 自己生成报告，写在用户文件夹里再打开。
pub fn battery_report() -> Result<(), String> {
    let folder = std::env::var("USERPROFILE").map_err(|error| error.to_string())?;
    let root = std::env::var("SystemRoot").map_err(|error| error.to_string())?;
    std::process::Command::new(format!(
        r"{root}\System32\WindowsPowerShell\v1.0\powershell.exe"
    ))
    .args(["-NoProfile", "-Command"])
    .arg("powercfg /batteryreport; explorer battery-report.html")
    .current_dir(folder)
    .creation_flags(CREATE_NO_WINDOW)
    .spawn()
    .map(drop)
    .map_err(|error| format!("powershell.exe: {error}"))
}

/// `IsDesktop`：`PCSystemType` 就是电源平台角色。
pub fn is_desktop() -> bool {
    unsafe { PowerDeterminePlatformRoleEx(POWER_PLATFORM_ROLE_V2) == PlatformRoleDesktop }
}

impl Control {
    /// `Is(name) || (机型 && IsNotFalse(name))`。
    fn asks(&self, name: &str, model: bool) -> bool {
        self.option(name)
            .map_or(model, |value| value == 1 || model && value != 0)
    }

    fn eco_device(&self) -> DeviceId {
        gpu_eco_device(self.model.is_vivo_zen_pro())
    }

    fn nvidia_delay(&self) -> Duration {
        let delay = self.option("nv_delay").unwrap_or(5000);
        Duration::from_millis(delay.max(0) as u64)
    }

    /// `IsNVidiaGPU`；`eco` 为固件有没有节能模式。
    pub fn is_nvidia(&self, eco: bool) -> bool {
        let all_amd = self.firmware().is_some_and(|found| found.cpu_power);
        asus_acpi::is_nvidia_gpu(all_amd, eco, self.model.is_ally())
    }

    /// `CaptureNvBootState`：开机时独显关着，第一次打开后要重启 NVIDIA 的容器服务。
    pub fn capture_nvidia_boot(&self) {
        let eco = self.read_scalar(self.eco_device()).unwrap_or(-1);
        let pending = eco == 1 && self.is_nvidia(true);
        self.nvidia_pending.store(pending, Ordering::Release);
    }

    /// `SetGPUEco(0)` 之后重启 NVIDIA 服务；`always` 为用户打开了这一项。
    pub(crate) fn restart_nvidia(&self, always: bool) {
        let pending = self.nvidia_pending.load(Ordering::Acquire);
        if !self.administrator || !(always || pending) {
            return;
        }
        self.nvidia_restarting.store(true, Ordering::Release);
        std::thread::sleep(self.nvidia_delay());
        let result = if always {
            services::set_nvidia(true)
        } else {
            services::restart_nvidia_container()
        };
        if let Err(error) = result {
            journal::write(&format!("NVIDIA services: {error}"));
        }
        self.nvidia_restarting.store(false, Ordering::Release);
        self.nvidia_pending.store(false, Ordering::Release);
    }

    /// 固件报告的状态和显卡的实际状态不一致时，把同一个值再写一次。
    fn repeat_eco(&self, value: i32) {
        let result = self.accepted_authority().and_then(|authority| {
            Self::coordinator(authority)?
                .repeat_gpu_eco(self.model.is_vivo_zen_pro(), value)
                .map_err(|error| self.write_error(&error))
        });
        journal::write(&format!("GPU state {value} written again: {result:?}"));
    }

    /// `InitGPUMode`：固件说独显已关，显卡却还在。
    pub fn fix_eco_half_state(&self) {
        if !self.model.is_eco_boot_fix() {
            return;
        }
        self.wait_for_gpu();
        if self.gpu_found() && self.read_scalar(self.eco_device()) == Some(1) {
            self.hold_gpu();
            self.repeat_eco(1);
            self.free_gpu();
        }
    }

    /// `CheckStandardHalfState`：固件说独显已开，却找不到显卡。
    pub fn fix_standard_half_state(&self) {
        if !self.model.is_standard_force_fix() || self.option("standard_force_fix") == Some(0) {
            return;
        }
        self.wait_for_gpu();
        let eco = self.read_scalar(self.eco_device());
        if self.gpu_found() || eco != Some(0) || self.gpu_direct() {
            return;
        }
        self.repeat_eco(0);
        std::thread::sleep(self.nvidia_delay());
        self.search_gpu(&[]);
    }

    /// `StandardModeFix`：有些机型关着独显关机后，下次开机会出问题。
    pub fn standard_mode_fix(&self) -> Result<(), String> {
        if !self.asks("shutdown_gpu", self.model.is_standard_mode_fix()) || self.gpu_direct() {
            return Ok(());
        }
        let vivo = self.model.is_vivo_zen_pro();
        if self.read_scalar(self.eco_device()) != Some(1) {
            return Ok(());
        }
        let evidence = ReadEvidence::gpu_eco(vivo, 1);
        let (model, bios) = (&self.model.model, &self.model.bios);
        let authority = WriteAuthority::authorize_gpu_eco(model, bios, evidence, true)
            .map_err(|error| error.to_string())?;
        Self::coordinator(authority)?
            .set_gpu_eco(0)
            .map(drop)
            .map_err(|error| self.write_error(&error))
    }

    /// `IsForceSetGPUMode`：没有自动切换时，换电源后恢复用户选过的显卡模式。
    pub fn forced_gpu_mode(&self) -> Option<i32> {
        self.asks("gpu_mode_force_set", self.model.is_force_set_gpu_mode())
            .then(|| {
                // G-Helper 的编号：0 节能、1 标准；本程序的正好相反。
                let imported = || match self.option("gpu_mode")? {
                    mode @ (0 | 1) => Some(1 - mode),
                    mode => Some(mode),
                };
                self.memory()
                    .options
                    .get("gpu_mode")
                    .copied()
                    .or_else(imported)
            })?
    }

    /// `InitGPUMode`：记下显卡实际的模式，不管是谁切换的。0 标准、1 节能、2 独显直连。
    pub fn keep_gpu_mode(&self) {
        let mode = if self.gpu_direct() {
            2
        } else {
            i32::from(self.read_scalar(self.eco_device()) == Some(1))
        };
        if self.memory().options.get("gpu_mode") != Some(&mode) {
            self.set_option("gpu_mode", mode);
        }
    }

    /// `SetAsusChargeLimit`：让 ASUS 自己的程序看到相同的上限。
    pub(crate) fn share_charge_limit(&self, limit: i32) {
        if self.administrator
            && registry::exists(HKEY_LOCAL_MACHINE, CHARGING_RATE_KEY)
            && let Err(error) = registry::set_dword(
                HKEY_LOCAL_MACHINE,
                CHARGING_RATE_KEY,
                "ChargingRate",
                limit as u32,
            )
        {
            journal::write(&format!("ChargingRate: {error}"));
        }
    }
}
