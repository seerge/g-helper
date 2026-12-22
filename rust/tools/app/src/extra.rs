//! `Extra` 窗口里按机型出现的设置：状态灯、数字键盘、开合提示音、环境光、CPU 核心数和
//! 核显显存（`Extra.cs`、`NumberPad.cs`、`Keystone.cs`、`IntelVram.cs`）。

use crate::control::{Action, Control, Proposal, accepted_proof, differs, immediate, not_reported};
use crate::registry::{self, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
use crate::screen::Choice;
use crate::snapshot::wide;
use crate::{ambient, elevate, t};
use asus_acpi::{DeviceId, dsts_apu_memory, dsts_cores, dsts_vram_memory, dsts_vram_options};
use asus_acpi::{ReadOnlyAcpi, open_read_only};
use asus_planner::extra::{
    AcpiApplyStep, CoreLimits, CoreObservation, VramMenu, VramMenuSource, acpi_apu_apply_plan,
    core_apply_plan, normalize_core_limits, status_led_checkbox, vram_menu,
};
use asus_planner::input::numberpad::{self, Request};
use asus_planner::orchestration::{KEYSTONE_REGISTRY_PATH, keystone_enabled, keystone_value};
use asus_planner::silicon::intel::{
    DEDICATED_SEGMENT_SIZE, DISPLAY_CLASS, SegmentChange, VramSettings, find_vram_key,
    vram_segment_change, vram_settings,
};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::SystemInformation::GetPhysicallyInstalledSystemMemory;

/// 每项读到的值；机型没有的是 None。只在打开设置时读取。
#[derive(Clone, Debug, Default)]
pub struct Options {
    pub no_overdrive: Option<bool>,
    pub elmb: Option<bool>,
    pub status_led: Option<bool>,
    pub number_pad: Option<bool>,
    pub keystone: Option<bool>,
    pub ambient: Option<bool>,
    pub optimal_brightness: Option<i32>,
    /// 允许的范围，以及现在的能效核和性能核数量。
    pub cores: Option<(CoreLimits, (i32, i32))>,
    pub vram: Option<VramMenu>,
}

/// `NumberPad.Ioctl`。
fn number_pad(request: &Request) -> Option<[u8; 0x800]> {
    let mut buffer = request.buffer;
    unsafe {
        let device = CreateFileW(
            wide(r"\\.\AsusTPPC").as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            null(),
            OPEN_EXISTING,
            0,
            null_mut(),
        );
        if device.is_null() || device as isize == -1 {
            return None;
        }
        let mut returned = 0;
        let size = buffer.len() as u32;
        let data = buffer.as_mut_ptr().cast();
        let done = DeviceIoControl(
            device,
            request.code,
            data,
            size,
            data,
            size,
            &mut returned,
            null_mut(),
        );
        CloseHandle(device);
        (done != 0).then_some(buffer)
    }
}

/// `IntelVram.Init`：Intel 显卡的注册表键和可选的大小。
fn intel_vram() -> Option<(String, VramSettings)> {
    let names = registry::subkeys(HKEY_LOCAL_MACHINE, DISPLAY_CLASS);
    let adapters: Vec<_> = names
        .iter()
        .map(|name| {
            let key = format!(r"{DISPLAY_CLASS}\{name}");
            (
                name.as_str(),
                registry::text(HKEY_LOCAL_MACHINE, &key, "DriverDesc"),
            )
        })
        .collect();
    let adapters = adapters.iter().map(|(name, text)| (*name, text.as_deref()));
    let key = find_vram_key(adapters)?;
    let mut installed = 0;
    let known = unsafe { GetPhysicallyInstalledSystemMemory(&mut installed) } != 0;
    let dedicated = registry::dword(HKEY_LOCAL_MACHINE, &key, DEDICATED_SEGMENT_SIZE);
    let settings = vram_settings(
        true,
        known.then_some(installed as i64),
        dedicated.map(|value| value as i32),
    )?;
    Some((key, settings))
}

fn keystone() -> bool {
    keystone_enabled(registry::text(HKEY_CURRENT_USER, KEYSTONE_REGISTRY_PATH, "").as_deref())
}

impl Control {
    fn dsts(&self, device: DeviceId) -> Option<Vec<u8>> {
        open_read_only().ok()?.read_dsts(device).ok()
    }

    fn cores(&self) -> Option<(CoreLimits, (i32, i32))> {
        let read = |device| dsts_cores(&self.dsts(device)?).ok();
        let (current_e, current_p) = read(DeviceId::CORES_CPU)??;
        // 最大值是 0 时源码用默认的 8 和 6，只有负数才算不支持。
        let raw = |device| {
            let value = self.read_scalar(device).filter(|value| *value >= 0)?;
            Some(((value >> 8) & 0xff, value & 0xff))
        };
        let (max_e, max_p) = raw(DeviceId::CORES_MAX)?;
        let (observed_min_e, observed_min_p) = raw(DeviceId::CORES_MIN).unwrap_or((-1, -1));
        normalize_core_limits(CoreObservation {
            current_e,
            current_p,
            max_e,
            max_p,
            observed_min_e,
            observed_min_p,
            default_min_e: 0,
            default_min_p: 4,
            force_eight_e_cores: self.model.has_8_e_cores(),
        })
    }

    /// `GetVramOptions`：AMD 机型可选的显存大小。
    fn acpi_vram(&self) -> (i32, Vec<i32>, Vec<u8>) {
        let bytes = self
            .cpu
            .amd
            .then(|| {
                open_read_only()
                    .ok()?
                    .read_dsts_large(DeviceId::VRAM_MEM, 8, 64)
                    .ok()
            })
            .flatten()
            .unwrap_or_default();
        let (unit, options) = dsts_vram_options(&bytes).unwrap_or_default();
        let options = options.into_iter().map(i32::from).collect();
        (unit as i32, options, bytes)
    }

    fn vram(&self) -> Option<VramMenu> {
        let (unit_mb, options, bytes) = self.acpi_vram();
        if !options.is_empty() {
            return vram_menu(VramMenuSource::Acpi {
                options,
                unit_mb,
                current: dsts_vram_memory(&bytes).map_or(0, |value| value as i32),
                saved: self.option("vram_mem").unwrap_or(0),
            });
        }
        if let Some((_, settings)) = intel_vram() {
            return vram_menu(VramMenuSource::Intel {
                sizes_gb: settings.sizes_gib,
                selected_index: settings.index,
            });
        }
        if !self.model.is_ally() {
            return None;
        }
        let index = dsts_apu_memory(&self.dsts(DeviceId::APU_MEM)?).ok()??;
        // `comboAPU` 的固定选项。
        let labels = ["Auto", "1G", "2G", "3G", "4G", "5G", "6G", "7G", "8G"];
        Some(VramMenu {
            labels: labels.map(String::from).to_vec(),
            selected_index: usize::from(index),
        })
    }

    /// 打开设置时读一次；有几项要等固件或驱动，不能在界面线程上做。
    pub fn read_options(&self) -> Options {
        let led = self.read_scalar(DeviceId::STATUS_LED).unwrap_or(-1);
        let (led_visible, led_on) = status_led_checkbox(led);
        let number_pad = self
            .model
            .is_number_pad()
            .then(|| number_pad(&numberpad::get()))
            .flatten();
        Options {
            no_overdrive: (self.read_scalar(DeviceId::SCREEN_OVERDRIVE_SUPPORT) == Some(1))
                .then(|| self.is("no_overdrive")),
            elmb: self.elmb_state(),
            status_led: led_visible.then_some(led_on),
            number_pad: number_pad.and_then(|buffer| numberpad::decode_get(true, &buffer)),
            keystone: self.model.is_keystone().then(keystone),
            ambient: ambient::supported().then(|| self.is("backlight_ambient")),
            optimal_brightness: self.optimal_brightness(),
            cores: self.cores(),
            vram: self.vram(),
        }
    }

    /// `NumberPad.Init`：关过数字键盘时再关一次。
    pub fn init_number_pad(&self) {
        if self.model.is_number_pad()
            && let Some(request) = numberpad::init(self.option("numberpad"))
        {
            number_pad(&request);
        }
    }

    /// `InitStatusLed`、`ShutdownStatusLed`。
    pub fn auto_status_led(&self, on: bool) -> Result<(), String> {
        if self.is("auto_status_led") {
            self.write_setting(DeviceId::STATUS_LED, if on { 7 } else { 0 })
        } else {
            Ok(())
        }
    }

    fn write_steps(&self, steps: Vec<AcpiApplyStep>) -> Result<String, String> {
        for step in steps {
            match step {
                AcpiApplyStep::Request(request) => self.write_request(&request)?,
                AcpiApplyStep::SaveConfig { key, value } => self.set_option(key, value),
                // 重启由界面线程接着做。
                AcpiApplyStep::RebootAfterSeconds(_) => {}
            }
        }
        Ok(accepted_proof())
    }

    fn write_vram(&self, index: usize) -> Result<String, String> {
        let (_, options, _) = self.acpi_vram();
        if options.is_empty()
            && let Some((key, settings)) = intel_vram()
        {
            let change = vram_segment_change(true, &settings, index as i32);
            match change.ok_or_else(not_reported)? {
                SegmentChange::DeleteValue => {
                    registry::delete(HKEY_LOCAL_MACHINE, &key, DEDICATED_SEGMENT_SIZE)?;
                }
                SegmentChange::SetDwordMib(size) => registry::set_dword(
                    HKEY_LOCAL_MACHINE,
                    &key,
                    DEDICATED_SEGMENT_SIZE,
                    size as u32,
                )?,
            }
            return Ok(accepted_proof());
        }
        self.write_steps(acpi_apu_apply_plan(index, &options).ok_or_else(not_reported)?)
    }

    pub(crate) fn extra_choice(&self, choice: Choice) -> Result<Proposal, String> {
        let state = |on| {
            if on {
                t!("on", "開啟", "开启")
            } else {
                t!("off", "關閉", "关闭")
            }
        };
        let switch = |what: String, was: Option<bool>, now: bool, undo: Choice, run| {
            let was = was.ok_or_else(not_reported)?;
            differs(&was, &now)?;
            Ok::<_, String>(immediate(
                what,
                state(was),
                state(now),
                Some(Action::Option(undo)),
                run,
            ))
        };
        type Run = Box<dyn FnOnce(&Control) -> Result<String, String> + Send>;
        match choice {
            Choice::StatusLed(on) => {
                let read = self.read_scalar(DeviceId::STATUS_LED).unwrap_or(-1);
                let (visible, was) = status_led_checkbox(read);
                let run: Run = Box::new(move |control| {
                    control.write_setting(DeviceId::STATUS_LED, if on { 7 } else { 0 })?;
                    Ok(accepted_proof())
                });
                let what = t!("Status LED indicators", "狀態指示燈", "状态指示灯");
                switch(
                    what,
                    visible.then_some(was),
                    on,
                    Choice::StatusLed(!on),
                    run,
                )
            }
            Choice::NumberPad(on) => {
                let was = number_pad(&numberpad::get())
                    .and_then(|buffer| numberpad::decode_get(true, &buffer));
                let run: Run = Box::new(move |control| {
                    number_pad(&numberpad::set(on)).ok_or_else(not_reported)?;
                    control.set_option("numberpad", i32::from(on));
                    Ok(accepted_proof())
                });
                let what = t!("Touchpad number pad", "觸控板數字鍵盤", "触控板数字键盘");
                switch(what, was, on, Choice::NumberPad(!on), run)
            }
            Choice::Keystone(on) => {
                let run: Run = Box::new(move |_| {
                    let exists = registry::exists(HKEY_CURRENT_USER, KEYSTONE_REGISTRY_PATH);
                    let value = keystone_value(exists, on).ok_or_else(not_reported)?;
                    registry::set_text(HKEY_CURRENT_USER, KEYSTONE_REGISTRY_PATH, "", value)?;
                    Ok(accepted_proof())
                });
                let what = t!("Keystone sound", "Keystone 音效", "Keystone 音效");
                let was = self.model.is_keystone().then(keystone);
                switch(what, was, on, Choice::Keystone(!on), run)
            }
            Choice::Ambient(on) => {
                let run: Run = Box::new(move |control| {
                    control.set_option("backlight_ambient", i32::from(on));
                    if !on {
                        control.light_level(None)?;
                    }
                    Ok(accepted_proof())
                });
                let what = t!(
                    "Backlight follows ambient light",
                    "鍵盤燈隨環境光調整",
                    "键盘灯随环境光调整"
                );
                let was = Some(self.is("backlight_ambient"));
                switch(what, was, on, Choice::Ambient(!on), run)
            }
            Choice::Cores(e_index, p_index) => {
                let (limits, (e, p)) = self.cores().ok_or_else(not_reported)?;
                let steps = core_apply_plan(limits, e_index as usize, p_index as usize)
                    .ok_or_else(not_reported)?;
                let name = |p: i32, e: i32| format!("{p} P + {e} E");
                let mut proposal = immediate(
                    t!("CPU cores", "CPU 核心數", "CPU 核心数"),
                    name(p, e),
                    name(limits.p_min + p_index, limits.e_min + e_index),
                    None,
                    move |control: &Control| control.write_steps(steps),
                );
                proposal.title = t!("Restart Windows now?", "現在重新啟動嗎？", "现在重启吗？");
                proposal.body = restart_note();
                Ok(proposal)
            }
            Choice::Vram(index) => {
                let menu = self.vram().ok_or_else(not_reported)?;
                differs(&(menu.selected_index as i32), &index)?;
                let label = |index: usize| menu.labels.get(index).cloned();
                let after = label(index as usize).ok_or_else(not_reported)?;
                if self.acpi_vram().1.is_empty() && intel_vram().is_some() && !self.administrator {
                    elevate::ask(elevate::PLAIN);
                    return Err(String::new());
                }
                Ok(immediate(
                    t!("Memory for the integrated GPU", "內顯記憶體", "核显显存"),
                    label(menu.selected_index).unwrap_or_default(),
                    after,
                    Some(Action::Option(Choice::Vram(menu.selected_index as i32))),
                    move |control| control.write_vram(index as usize),
                ))
            }
            _ => Err(not_reported()),
        }
    }
}

pub fn restart_note() -> String {
    t!(
        "This change takes effect after a restart. Unsaved work in open programs is lost.",
        "重新啟動後才會生效。開著的程式中沒有儲存的內容會遺失。",
        "重启后才会生效。打开的程序中没有保存的内容会丢失。"
    )
}
