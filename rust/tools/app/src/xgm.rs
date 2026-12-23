//! XG Mobile 外接显卡：`USB/XGM.cs` 的灯和风扇，以及 `ToggleXGM` 的开关。
//! 没有接着时，除了启动和有 HID 设备变化时找一次，不做别的事。

use crate::control::{Control, Proposal, SMART_DISPLAY, Undo, accepted_proof, ghelper_int};
use crate::peripherals::canned::Canned;
use crate::peripherals::manager::HidPort;
use crate::peripherals::{Kind, Port, bus};
use crate::services;
use crate::text::on_or_off;
use crate::{journal, t};
use asus_acpi::DeviceId;
use asus_acpi::write::Button;
use asus_hid::WindowsHidProvider;
use asus_planner::fan::default_curve;
use asus_planner::xgm::{BEFORE_DISABLE, Device, Feature, Interface, PRODUCTS, Step, toggle};
use std::sync::atomic::Ordering;
use std::time::Duration;

const ASUS_ID: u16 = 0x0b05;
const REPORT: usize = 300;
/// 上次打开风扇窗口时有没有 XG Mobile。
const XGM_FAN: &str = "xgm_fan";

impl Control {
    pub fn xgm_test(&self) -> bool {
        self.devices()
            .is_some_and(|devices| devices.store.is("xgm_test"))
    }

    /// HID 接口在不在（`XGM.IsConnected`），最近一次查找的结果。
    pub fn xgm_found(&self) -> bool {
        self.xgm.load(Ordering::Acquire)
    }

    /// 固件说接着 XG Mobile 时，返回它有没有启用。
    pub fn xgm_state(&self) -> Option<bool> {
        if self.xgm_test() {
            return Some(false);
        }
        (self.read_scalar(DeviceId::GPU_XG_CONNECTED) == Some(1))
            .then(|| self.read_scalar(DeviceId::GPU_XG) == Some(1))
    }

    fn xgm_port(&self) -> Option<(Device, Box<dyn Port>)> {
        let (length, port): (_, Box<dyn Port>) = if self.xgm_test() {
            (REPORT, Box::new(Canned::new(Kind::Dock, "XG Mobile")))
        } else {
            let found =
                WindowsHidProvider::open_by_feature_report_length(ASUS_ID, &PRODUCTS, REPORT)
                    .ok()?;
            (found.feature_length(), Box::new(HidPort::new(found)))
        };
        // 各产品的报文相同，编号不影响内容。
        let device = Device::first(&[Interface {
            vendor: ASUS_ID,
            product: PRODUCTS[0],
            can_open: true,
            max_feature: length,
        }])?;
        Some((device, port))
    }

    /// 找到设备才写；返回有没有找到。
    fn write_xgm(&self, plan: impl FnOnce(Device) -> Vec<Feature>) -> Result<bool, String> {
        self.gate()?;
        let Some((device, mut port)) = self.xgm_port() else {
            return Ok(false);
        };
        let _bus = bus();
        for feature in plan(device) {
            port.set_feature(&feature)
                .map_err(|_| String::from("XG Mobile did not accept a report"))?;
        }
        Ok(true)
    }

    /// 已经知道接着时才去找。
    fn write_found_xgm(&self, plan: impl FnOnce(Device) -> Vec<Feature>) -> Result<(), String> {
        if !self.xgm_found() {
            return Ok(());
        }
        self.write_xgm(plan).map(drop)
    }

    /// `XGM.Init`：启动、唤醒、换电源和设备变化时。没有设过灯的开关时源码按关处理。
    pub fn init_xgm(&self) -> Result<(), String> {
        let light = self.memory().xgm_light.or_else(saved_light) == Some(true);
        let found = self.write_xgm(|device| device.init(light).to_vec())?;
        self.xgm.store(found, Ordering::Release);
        Ok(())
    }

    /// 设置窗口里的勾选框：没有设过时显示为开（`!(xmg_light == 0)`）。
    pub fn xgm_light(&self) -> bool {
        self.memory().xgm_light.or_else(saved_light) != Some(false)
    }

    pub fn set_xgm_light(&self, on: bool) -> Result<(), String> {
        self.write_found_xgm(|device| device.light(on).to_vec())
    }

    /// `XGM.LightMode`：跟随键盘的灯效。
    pub fn share_xgm_look(&self, message: [u8; 17]) -> Result<(), String> {
        self.write_found_xgm(|device| device.light_mode(message).to_vec())
    }

    /// `XGM.NotifyShutdown`：关机、睡眠、关屏幕和退出时。
    pub fn shut_down_xgm(&self) -> Result<(), String> {
        self.write_found_xgm(|device| vec![device.shutdown()])
    }

    pub fn reset_xgm(&self) -> Result<(), String> {
        self.write_found_xgm(|device| vec![device.reset()])
    }

    /// 没有保存过时用当前模式的 CPU 曲线，与源码相同。
    pub fn xgm_curve(&self, cpu: Option<[u8; 16]>) -> [u8; 16] {
        self.settings()
            .xgm_fan
            .or(cpu)
            .unwrap_or_else(|| default_curve(self.base(), false))
    }

    /// `InitFans`：风扇窗口开着时记下有没有 XG Mobile，并存下窗口里的曲线，不等用户改。
    /// 窗口可能比第一次查找先打开，所以要记成没有时，与源码一样当场再查一次。
    pub fn remember_xgm_fan(&self, shown: Option<[u8; 16]>) {
        let found = i32::from(shown.is_some());
        let connected = || self.xgm_state().is_some() || self.xgm_port().is_some();
        if self.kept_xgm_fan() != Some(found) && (found == 1 || !connected()) {
            self.set_option(XGM_FAN, found);
        }
        let mode = self.mode();
        if shown.is_some() && self.settings_of(mode).xgm_fan.is_none() {
            self.edit_mode(mode, |settings| settings.xgm_fan = shown);
        }
    }

    /// 本程序自己记下的，不看 G-Helper 的配置。
    fn kept_xgm_fan(&self) -> Option<i32> {
        self.memory().options.get(XGM_FAN).copied()
    }

    /// `AppConfig.Is("xgm_fan")`。0.295.2 存曲线时没有记下它，所以没有记过时，存过曲线就算有。
    pub fn has_xgm_fan(&self) -> bool {
        match self.kept_xgm_fan() {
            Some(found) => found == 1,
            None => self.settings().xgm_fan.is_some() || self.is(XGM_FAN),
        }
    }

    /// 套用曲线、记着有 XG Mobile，并且固件说它接着：`AutoFans` 随后要补写功耗。
    pub fn xgm_fan_active(&self) -> bool {
        self.settings().apply_fans && self.has_xgm_fan() && self.xgm_state().is_some()
    }

    /// `AutoFans` 中的 XG Mobile：套用自己的曲线，或还原。
    pub fn write_xgm_fan(&self) -> Result<(), String> {
        if !self.settings().apply_fans {
            self.reset_xgm()
        } else if self.has_xgm_fan() {
            self.send_xgm_curve()
        } else {
            Ok(())
        }
    }

    /// `XGM.SetFan`：这个模式没有存过曲线时不写。
    fn send_xgm_curve(&self) -> Result<(), String> {
        let Some(curve) = self.settings().xgm_fan else {
            return Ok(());
        };
        self.write_found_xgm(|device| device.fan(&curve).into_iter().collect())
    }

    /// `ToggleXGM`。停用前先还原风扇、关掉占用显卡的程序，再问用户。
    pub fn prepare_xgm_stop(&self) {
        for step in BEFORE_DISABLE {
            self.run_xgm_step(step);
        }
    }

    pub(crate) fn toggle_xgm(&self, enable: bool) -> Result<Proposal, String> {
        let active = self.xgm_state().ok_or_else(|| {
            t!(
                "XG Mobile is not connected.",
                "沒有接上 XG Mobile。",
                "没有接上 XG Mobile。"
            )
        })?;
        if active == enable {
            return Err(String::new());
        }
        Ok(Proposal {
            what: String::from("XG Mobile"),
            before: on_or_off(active),
            after: on_or_off(enable),
            undo: Undo::Never,
            run: Box::new(move |control| {
                let special = control.is("xgm_special");
                let settings = control.settings();
                for step in toggle(i32::from(active), special, settings.apply_fans) {
                    if let Step::Acpi(request) = &step {
                        control.switch_xgm(i32::from_le_bytes([
                            request.args[4],
                            request.args[5],
                            request.args[6],
                            request.args[7],
                        ]))?;
                    } else {
                        control.run_xgm_step(step);
                    }
                }
                Ok(accepted_proof())
            }),
        })
    }

    fn switch_xgm(&self, value: i32) -> Result<(), String> {
        if self.xgm_test() {
            journal::write(&format!("XG Mobile (Test): {value}"));
            return Ok(());
        }
        self.press_button(Button::XgMobile(value))
    }

    /// `ToggleXGM` 中不问用户、也不写固件的一步。
    fn run_xgm_step(&self, step: Step) {
        let result = match step {
            Step::ResetIfConnected => self.reset_xgm(),
            Step::StopGpuApps => {
                services::stop_named(&["EADesktop", "epicgameslauncher", SMART_DISPLAY]);
                if self.stop_gpu_apps.load(Ordering::Relaxed) {
                    services::stop_programs(&self.gpu_programs());
                }
                Ok(())
            }
            Step::InitIfConnected => self.init_xgm(),
            Step::WaitMs(time) => {
                std::thread::sleep(Duration::from_millis(time.into()));
                Ok(())
            }
            Step::FanIfConnected => {
                // 接通时 HID 接口可能晚几秒才出现。
                self.init_missing_xgm();
                self.send_xgm_curve()
            }
            Step::Recreate => {
                self.search_gpu(&[0]);
                Ok(())
            }
            Step::Retry {
                attempts,
                delay_seconds,
            } => {
                self.search_gpu(&vec![delay_seconds.into(); attempts.into()]);
                Ok(())
            }
            // 分别由 `switch_xgm` 和写完后的刷新处理。
            Step::Acpi(_) | Step::RefreshGpuMode => Ok(()),
        };
        if let Err(error) = result {
            journal::write(&format!("XG Mobile: {error}"));
        }
    }

    fn init_missing_xgm(&self) {
        if !self.xgm_found() {
            let found = self.xgm_port().is_some();
            self.xgm.store(found, Ordering::Release);
        }
    }
}

fn saved_light() -> Option<bool> {
    ghelper_int("xmg_light").map(|value| value == 1)
}
