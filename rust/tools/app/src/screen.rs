//! 屏幕的附加设置：超速驱动、Mini LED、HDR 控制、双屏机型的分辨率、最佳亮度和 ELMB
//! （`ScreenControl.cs`、`ScreenELMB.cs`）。刷新率在 `windows_settings`，画面色彩在 `visual`。

use crate::control::{
    Action, Control, Proposal, Undo, accepted_proof, differs, immediate, not_reported,
};
use crate::nvidia_reader::{dpcd_aux, load_library, proc_address};
use crate::options::power_line;
use crate::text::on_or_off;
use crate::windows_settings::{color_status, read_refresh_rates};
use crate::{journal, t};
use asus_acpi::{DeviceId, screen_overdrive_request};
use asus_model::ModelIdentity;
use asus_planner::display::elmb::{aux_result, intel_aux_args, intel_init_args, is_elmb_model};
use asus_planner::display::{
    DEFAULT_MIN_RATE, MiniLedInit, ScreenStep, force_miniled, init_miniled,
    init_optimal_brightness, set_hdr_control, set_miniled, set_optimal_brightness,
};
use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::OnceLock;
use std::time::Duration;

/// 用户可以改的附加设置，值与固件相同。后半部分由 `extra` 处理。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Choice {
    NoOverdrive(bool),
    /// 0、1 为单区和多区；另一种固件是 0 多区、1 多区强、2 单区。
    Miniled(i32),
    HdrControl(i32),
    /// 1 为 FHD，0 为 UHD；写入后重启。
    Fhd(i32),
    /// 0 关、1 一直开、2 用电池时开。
    OptimalBrightness(i32),
    Elmb(bool),
    /// 界面列表中的编号由调用方换成色域编号。
    Gamut(i32),
    StatusLed(bool),
    NumberPad(bool),
    Keystone(bool),
    Ambient(bool),
    /// 能效核、性能核在列表中的序号；写入后重启。
    Cores(i32, i32),
    /// 显存大小在列表中的序号；写入后再问要不要重启。
    Vram(i32),
}

/// 主画面要显示的状态；没有这项功能的是负数。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScreenState {
    pub overdrive_supported: bool,
    pub overdrive: i32,
    pub miniled: [i32; 2],
    pub hdr_control: i32,
    pub fhd: i32,
    pub hdr: bool,
    pub acm: bool,
}

impl Default for ScreenState {
    fn default() -> Self {
        Self {
            overdrive_supported: false,
            overdrive: 0,
            miniled: [-1; 2],
            hdr_control: -1,
            fhd: -1,
            hdr: false,
            acm: false,
        }
    }
}

impl ScreenState {
    pub fn read(model: &ModelIdentity, read: impl Fn(DeviceId) -> Option<i32>) -> Self {
        let color = color_status();
        let value = |device| read(device).unwrap_or(-1);
        Self {
            overdrive_supported: value(DeviceId::SCREEN_OVERDRIVE_SUPPORT) == 1,
            overdrive: value(DeviceId::SCREEN_OVERDRIVE),
            miniled: [
                value(DeviceId::SCREEN_MINILED_1),
                value(DeviceId::SCREEN_MINILED_2),
            ],
            hdr_control: value(DeviceId::SCREEN_HDR_CONTROL),
            // 别的机型也可能回答这个端点，源码只在 Duo 上读。
            fhd: if model.is_duo() {
                value(DeviceId::SCREEN_FHD)
            } else {
                -1
            },
            hdr: color.hdr,
            acm: color.acm,
        }
    }

    pub fn has_miniled(&self) -> bool {
        self.miniled.iter().any(|value| *value >= 0)
    }

    /// 0 单区、1 多区、2 多区强；开着 HDR 时按强显示。
    pub fn miniled_level(&self) -> i32 {
        match self.miniled {
            [value, _] if value >= 0 => i32::from(value == 1 || self.hdr),
            [_, _] if self.hdr => 2,
            [_, 0] => 1,
            [_, 1] => 2,
            _ => 0,
        }
    }

    pub fn next_miniled(&self) -> Option<i32> {
        self.has_miniled()
            .then(|| asus_acpi::miniled_toggle_target(self.miniled[0], self.miniled[1]))?
    }
}

pub fn miniled_name(level: i32) -> String {
    match level {
        0 => t!("One Zone", "單區", "单区"),
        1 => t!("Multi Zone", "多區", "多区"),
        _ => t!("Multi Zone Strong", "多區（強）", "多区（强）"),
    }
}

impl Control {
    /// `MIN_RATE`。
    pub fn min_rate(&self) -> u32 {
        let rate = self.option("min_rate").unwrap_or(DEFAULT_MIN_RATE);
        u32::try_from(rate).unwrap_or(DEFAULT_MIN_RATE as u32)
    }

    /// `GetMaxRate`：设了 `max_rate` 时用它。
    pub fn max_rate(&self, found: u32) -> u32 {
        let rate = self.option("max_rate").filter(|rate| *rate > 0);
        rate.map_or(found, |rate| rate as u32)
    }

    fn overdrive_supported(&self) -> bool {
        self.read_scalar(DeviceId::SCREEN_OVERDRIVE_SUPPORT) == Some(1)
    }

    /// `SetScreen` 中超速驱动的部分，最后与源码一样再记一次现值；None 为沿用记住的值。
    pub fn write_overdrive(&self, wanted: Option<i32>) -> Result<(), String> {
        let result = self.set_overdrive(wanted);
        self.init_screen();
        result
    }

    fn set_overdrive(&self, wanted: Option<i32>) -> Result<(), String> {
        if !self.overdrive_supported() {
            return Ok(());
        }
        let Some(wanted) = wanted.or_else(|| self.option("overdrive")) else {
            return Ok(());
        };
        let current = self.read_scalar(DeviceId::SCREEN_OVERDRIVE).unwrap_or(-1);
        let request = screen_overdrive_request(true, current, wanted, self.is("no_overdrive"));
        request.map_or(Ok(()), |request| self.write_request(&request))
    }

    /// `InitScreen`：记下固件现在的值，之后的 `AutoScreen` 和 `InitMiniled` 写回的就是它们。
    pub fn init_screen(&self) {
        self.remember_miniled();
        let on = self.overdrive_supported() && !self.is("no_overdrive");
        let now = on.then(|| self.read_scalar(DeviceId::SCREEN_OVERDRIVE));
        self.set_option("overdrive", now.map_or(0, |now| now.unwrap_or(-1)));
    }

    fn remember_miniled(&self) {
        let miniled = [DeviceId::SCREEN_MINILED_1, DeviceId::SCREEN_MINILED_2]
            .into_iter()
            .filter_map(|device| self.read_scalar(device))
            .find(|value| *value >= 0);
        if let Some(miniled) = miniled {
            self.set_option("miniled", miniled);
        }
    }

    fn screen_steps(&self, steps: impl IntoIterator<Item = ScreenStep>) -> Result<(), String> {
        for step in steps {
            match step {
                ScreenStep::SaveConfig { key, value } => self.set_option(key, value),
                ScreenStep::Acpi(request) => self.write_request(&request)?,
                ScreenStep::WaitMs(wait) => {
                    std::thread::sleep(Duration::from_millis(wait.into()));
                }
                ScreenStep::Elmb(value) => {
                    let result = elmb(value);
                    journal::write(&format!("ELMB: set {value} result {result}"));
                }
            }
        }
        Ok(())
    }

    /// 主画面和按键要用的状态。
    pub fn screen_state(&self) -> ScreenState {
        ScreenState::read(&self.model, |device| self.read_scalar(device))
    }

    fn primary_miniled(&self) -> bool {
        self.read_scalar(DeviceId::SCREEN_MINILED_1)
            .is_some_and(|value| value >= 0)
    }

    pub fn forced_miniled(&self) -> bool {
        force_miniled(&self.model, self.option("force_miniled"))
    }

    /// `InitMiniled`，包括 `InitELMB`。`screened`：源码在此之前执行过 `AutoScreen`，
    /// 它最后的 `InitScreen` 先记下固件的现值，写回的就是现值。找不到内屏时它提前返回，
    /// 写回的是先前记住的。
    pub fn init_miniled(&self, screened: bool) -> Result<(), String> {
        let forced = self.forced_miniled();
        let elmb_supported = is_elmb_model(&self.model);
        if !forced && !elmb_supported {
            return Ok(());
        }
        if screened && read_refresh_rates().is_some() {
            self.remember_miniled();
        }
        let hdr = color_status().hdr;
        self.screen_steps(init_miniled(MiniLedInit {
            forced,
            hdr_for_miniled: hdr,
            hdr_for_elmb: hdr,
            hdr_control: self.option("hdr_control"),
            miniled: self.option("miniled"),
            primary_supported: self.primary_miniled(),
            elmb_supported,
            elmb: self.option("elmb"),
        }))
    }

    /// `InitOptimalBrightness`。
    pub fn init_optimal_brightness(&self) -> Result<(), String> {
        let steps = init_optimal_brightness(self.option("optimal_brightness"), power_line());
        self.screen_steps(steps.into_iter().flatten())
    }

    /// 附加设置里显示的最佳亮度；没有这项功能时为 None。
    pub fn optimal_brightness(&self) -> Option<i32> {
        let read = self.read_scalar(DeviceId::SCREEN_OPTIMAL_BRIGHTNESS);
        let read = read.filter(|value| *value >= 0)?;
        Some(self.option("optimal_brightness").unwrap_or(read))
    }

    /// ELMB 是否开着；机型或面板不支持时为 None。
    pub fn elmb_state(&self) -> Option<bool> {
        if !is_elmb_model(&self.model) {
            return None;
        }
        Some(elmb(-1))
            .filter(|value| *value >= 0)
            .map(|value| value > 0)
    }

    fn known_scalar(&self, device: DeviceId) -> Result<i32, String> {
        let value = self.read_scalar(device).filter(|value| *value >= 0);
        value.ok_or_else(not_reported)
    }

    pub(crate) fn option_choice(&self, choice: Choice) -> Result<Proposal, String> {
        let steps = move |control: &Control, steps: Vec<ScreenStep>| {
            control.screen_steps(steps)?;
            Ok(accepted_proof())
        };
        let undo = |choice| Undo::To(Action::Option(choice));
        Ok(match choice {
            Choice::NoOverdrive(disabled) => {
                if !self.overdrive_supported() {
                    return Err(not_reported());
                }
                let previous = self.is("no_overdrive");
                differs(&previous, &disabled)?;
                immediate(
                    t!(
                        "Screen overdrive disabled",
                        "停用螢幕超速驅動",
                        "停用屏幕超速驱动"
                    ),
                    on_or_off(previous),
                    on_or_off(disabled),
                    undo(Choice::NoOverdrive(previous)),
                    move |control| {
                        // 源码随后以 `AutoScreen(true)` 重新套用，由界面线程接着做。
                        control.set_option("no_overdrive", i32::from(disabled));
                        Ok(accepted_proof())
                    },
                )
            }
            Choice::Miniled(value) => {
                let primary = self.primary_miniled();
                let device = if primary {
                    DeviceId::SCREEN_MINILED_1
                } else {
                    DeviceId::SCREEN_MINILED_2
                };
                let previous = self.known_scalar(device)?;
                differs(&previous, &value)?;
                let name = move |value| {
                    let mut miniled = [-1; 2];
                    miniled[usize::from(!primary)] = value;
                    let state = ScreenState {
                        miniled,
                        ..ScreenState::default()
                    };
                    miniled_name(state.miniled_level())
                };
                immediate(
                    String::from("Mini LED"),
                    name(previous),
                    name(value),
                    undo(Choice::Miniled(previous)),
                    move |control| {
                        control.set_option("miniled", value);
                        steps(control, set_miniled(Some(value), primary))
                    },
                )
            }
            Choice::HdrControl(value) => {
                let previous = self.known_scalar(DeviceId::SCREEN_HDR_CONTROL)?;
                immediate(
                    t!("HDR control", "HDR 控制", "HDR 控制"),
                    // 源码写回的值与读数的关系因固件而异，所以列出数值。
                    previous.to_string(),
                    value.to_string(),
                    Undo::between(previous, value, |value| {
                        Action::Option(Choice::HdrControl(value))
                    }),
                    move |control| {
                        steps(control, set_hdr_control(Some(value)))?;
                        std::thread::sleep(Duration::from_millis(200));
                        Ok(accepted_proof())
                    },
                )
            }
            Choice::Fhd(value) => {
                let previous = self.known_scalar(DeviceId::SCREEN_FHD)?;
                differs(&previous, &value)?;
                let name = |value| if value > 0 { "FHD" } else { "UHD" };
                immediate(
                    t!("Display mode", "顯示解析度", "显示分辨率"),
                    name(previous).into(),
                    name(value).into(),
                    Undo::Never,
                    move |control| {
                        control.write_setting(DeviceId::SCREEN_FHD, value)?;
                        Ok(accepted_proof())
                    },
                )
            }
            Choice::OptimalBrightness(value @ 0..=2) => {
                let previous = self.optimal_brightness().ok_or_else(not_reported)?;
                differs(&previous, &value)?;
                let name = |value| match value {
                    0 => on_or_off(false),
                    1 => t!("On Always", "一直開啟", "一直开启"),
                    _ => t!("On Battery", "用電池時", "用电池时"),
                };
                immediate(
                    t!("Optimal Display Brightness", "最佳亮度", "最佳亮度"),
                    name(previous),
                    name(value),
                    undo(Choice::OptimalBrightness(previous)),
                    move |control| {
                        steps(control, set_optimal_brightness(value, power_line()).into())
                    },
                )
            }
            Choice::OptimalBrightness(_) => return Err(not_reported()),
            Choice::Elmb(on) => {
                let previous = self.elmb_state().ok_or_else(not_reported)?;
                differs(&previous, &on)?;
                immediate(
                    String::from("ELMB"),
                    on_or_off(previous),
                    on_or_off(on),
                    undo(Choice::Elmb(previous)),
                    move |control| {
                        control.set_option("elmb", i32::from(on));
                        steps(control, vec![ScreenStep::Elmb(i32::from(on))])
                    },
                )
            }
            Choice::StatusLed(_)
            | Choice::NumberPad(_)
            | Choice::Keystone(_)
            | Choice::Ambient(_)
            | Choice::Cores(..)
            | Choice::Vram(_) => return self.extra_choice(choice),
            Choice::Gamut(gamut) => {
                let gamuts = crate::visual::gamuts(&self.model);
                let name = |value| {
                    let found = gamuts.iter().find(|(id, _)| *id == value);
                    found.map(|(_, name)| (*name).to_owned())
                };
                let after = name(gamut).ok_or_else(not_reported)?;
                let previous = self.gamut();
                differs(&previous, &gamut)?;
                immediate(
                    t!("Colour gamut", "色域", "色域"),
                    name(previous).unwrap_or_default(),
                    after,
                    undo(Choice::Gamut(previous)),
                    move |control| {
                        control.restore_on_error(control.write_gamut(Some(gamut)), || {
                            control.write_gamut(Some(previous))
                        })?;
                        control.set_option("gamut", gamut);
                        Ok(accepted_proof())
                    },
                )
            }
        })
    }

    pub fn gamut(&self) -> i32 {
        let default = asus_planner::display::visual::default_gamut(&self.model);
        self.option("gamut").unwrap_or(default)
    }
}

type CtlInit = unsafe extern "C" fn(*mut u8, *mut *mut c_void) -> i32;
type CtlEnumerate = unsafe extern "C" fn(*mut c_void, *mut u32, *mut *mut c_void) -> i32;
type CtlAux = unsafe extern "C" fn(*mut c_void, *mut u8) -> i32;

/// 结构体按 8 字节对齐，驱动会按 64 位读写。
#[repr(C, align(8))]
struct Aligned<const N: usize>([u8; N]);

#[derive(Clone, Copy)]
enum Panel {
    Intel(CtlAux, *mut c_void),
    Nvidia,
}

// SAFETY: 句柄由驱动持有，进程结束前一直有效；可以从任何线程使用。
unsafe impl Send for Panel {}
unsafe impl Sync for Panel {}

fn intel_aux(access: CtlAux, output: *mut c_void, value: i32) -> i32 {
    let mut args = Aligned(intel_aux_args(value));
    let status = unsafe { access(output, args.0.as_mut_ptr()) };
    aux_result(status, args.0[40])
}

/// `FindPanelIntel`。
fn intel_panel() -> Option<Panel> {
    let library = load_library("ControlLib.dll")?;
    let list = |enumerate: CtlEnumerate, parent: *mut c_void| unsafe {
        let mut count = 0;
        if enumerate(parent, &mut count, null_mut()) != 0 {
            return Vec::new();
        }
        let mut found = vec![null_mut(); count as usize];
        if count == 0 || enumerate(parent, &mut count, found.as_mut_ptr()) != 0 {
            return Vec::new();
        }
        found
    };
    unsafe {
        let init: CtlInit = proc_address(library, b"ctlInit\0")?;
        let devices: CtlEnumerate = proc_address(library, b"ctlEnumerateDevices\0")?;
        let outputs: CtlEnumerate = proc_address(library, b"ctlEnumerateDisplayOutputs\0")?;
        let access: CtlAux = proc_address(library, b"ctlAUXAccess\0")?;
        let mut args = Aligned(intel_init_args());
        let mut api = null_mut();
        if init(args.0.as_mut_ptr(), &mut api) != 0 {
            return None;
        }
        list(devices, api)
            .into_iter()
            .flat_map(|device| list(outputs, device))
            .find(|output| intel_aux(access, *output, -1) >= 0)
            .map(|output| Panel::Intel(access, output))
    }
}

/// `ScreenELMB.Aux`：负数为读取；没有可用的面板时返回 -1。
fn elmb(value: i32) -> i32 {
    static PANEL: OnceLock<Option<Panel>> = OnceLock::new();
    let panel = PANEL
        .get_or_init(|| intel_panel().or_else(|| (dpcd_aux(-1) >= 0).then_some(Panel::Nvidia)));
    match panel {
        Some(Panel::Intel(access, output)) => intel_aux(*access, *output, value),
        Some(Panel::Nvidia) => dpcd_aux(value),
        None => -1,
    }
}
