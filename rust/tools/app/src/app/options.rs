//! 附加设置和不走“改动记录”的按键动作：第二屏、调光、方向键锁、触控屏、Mini LED。

use super::*;
use crate::extra::Options;
use crate::screen::{Choice, miniled_name};
use asus_acpi::DeviceId;
use asus_planner::display::color_profile::{profile_archive, profile_url};

/// 列表里“没有这项功能”以外的行：开关在前，下拉框在后。
fn rows(options: &Options) -> [Vec<OptionRow>; 2] {
    let check = |id: &str, on: Option<bool>| {
        on.map(|on| OptionRow {
            id: id.into(),
            value: i32::from(on),
            ..OptionRow::default()
        })
    };
    let list = |id: &str, value: i32, labels: Vec<String>| OptionRow {
        id: id.into(),
        value,
        options: ModelRc::from(
            labels
                .iter()
                .map(SharedString::from)
                .collect::<Vec<_>>()
                .as_slice(),
        ),
    };
    let checks = [
        check("no-overdrive", options.no_overdrive),
        check("elmb", options.elmb),
        check("status-led", options.status_led),
        check("number-pad", options.number_pad),
        check("keystone", options.keystone),
        check("ambient", options.ambient),
    ];
    let mut lists = Vec::new();
    if let Some(value) = options.optimal_brightness {
        // 名称的译文在界面文件里。
        lists.push(list("optimal-brightness", value, Vec::new()));
    }
    if let Some(menu) = &options.vram {
        lists.push(list(
            "vram",
            menu.selected_index as i32,
            menu.labels.clone(),
        ));
    }
    [checks.into_iter().flatten().collect(), lists]
}

fn range(from: i32, to: i32, unit: &str) -> Vec<SharedString> {
    (from..=to).map(|n| format!("{n} {unit}").into()).collect()
}

impl Core {
    /// 打开设置时和改动后重读；要等固件，放在后台。
    pub(super) fn load_options(&self) {
        let control = Arc::clone(&self.control);
        std::thread::spawn(move || {
            let options = control.read_options();
            post(move |core| core.show_options(&options));
        });
    }

    fn show_options(&mut self, options: &Options) {
        let [checks, lists] = rows(options);
        update(&self.lists.checks, checks);
        update(&self.lists.choices, lists);
        let (e, p, now) = options.cores.map_or_else(
            || (Vec::new(), Vec::new(), (0, 0)),
            |(limits, (e, p))| {
                (
                    range(limits.e_min, limits.e_max, "Ecores"),
                    range(limits.p_min, limits.p_max, "Pcores"),
                    (e - limits.e_min, p - limits.p_min),
                )
            },
        );
        let index = |now: i32, count: usize| now.clamp(0, (count as i32 - 1).max(0));
        self.cores = (index(now.0, e.len()), index(now.1, p.len()));
        update(&self.lists.e_cores, e);
        update(&self.lists.p_cores, p);
        self.push();
    }

    /// 界面上的附加设置；`id` 与 `OptionRow.id` 相同。
    pub(super) fn option_action(&self, id: &str, first: i32, second: i32) -> Option<Choice> {
        let on = first == 1;
        Some(match id {
            "no-overdrive" => Choice::NoOverdrive(on),
            "elmb" => Choice::Elmb(on),
            "status-led" => Choice::StatusLed(on),
            "number-pad" => Choice::NumberPad(on),
            "keystone" => Choice::Keystone(on),
            "ambient" => Choice::Ambient(on),
            "optimal-brightness" => Choice::OptimalBrightness(first),
            "vram" => Choice::Vram(first),
            "cores" => Choice::Cores(first, second),
            "gamut" => Choice::Gamut(self.gamuts.get(first as usize)?.0),
            "miniled" => Choice::Miniled(self.screen_state()?.next_miniled()?),
            // `ToogleHDRControl`：现读一次；与源码一样读到 1 就再写 1，否则写 0。
            "hdr-control" => {
                let read = self.control.read_scalar(DeviceId::SCREEN_HDR_CONTROL);
                Choice::HdrControl(i32::from(read == Some(1)))
            }
            "fhd" => Choice::Fhd(i32::from(self.screen_state()?.fhd == 0)),
            _ => return None,
        })
    }

    pub(super) fn screen_state(&self) -> Option<crate::screen::ScreenState> {
        self.snapshot.as_ref().map(|found| found.settings.screen)
    }

    /// 写入成功后接着做的事。
    pub(super) fn option_done(&mut self, choice: Choice, view: Option<View>) {
        match choice {
            Choice::NoOverdrive(_) => self.apply_screen(true),
            Choice::Ambient(_) => {
                let control = Arc::clone(&self.control);
                std::thread::spawn(move || ambient::init(&control));
            }
            // `ComboAPU_SelectedIndexChanged`：已经写入，再问要不要现在重启。
            Choice::Vram(_) => {
                let view = view.unwrap_or_else(|| self.main_view());
                self.ask(Question::Restart, view, None);
            }
            Choice::Fhd(_) | Choice::Cores(..) => restart_windows(),
            _ => {}
        }
        if self.settings_visible() {
            self.load_options();
        }
    }

    fn settings_visible(&self) -> bool {
        let extra = self.extra.as_ref().map(ComponentHandle::window);
        extra.is_some_and(slint::Window::is_visible) || self.side_page() == 1
    }

    /// `ToggleScreenRate` 以外，换刷新率时一起写的超速驱动。
    pub(super) fn write_overdrive(&self, wanted: Option<i32>) {
        self.background("screen overdrive", move |control| {
            let result = control.write_overdrive(wanted);
            post(|core| {
                let _ = core.reader.send(());
            });
            result
        });
    }

    /// `SetGPUEco` 的后半：选刷新率，检查显卡，再重新套用性能模式。
    /// 固件没有换成时源码也照样做。
    pub(super) fn settle_gpu(&self) {
        self.background("keyboard light", Control::refresh_gpu_color);
        let control = Arc::clone(&self.control);
        std::thread::spawn(move || {
            let settle = control.option("refresh_delay").unwrap_or(500).max(0);
            std::thread::sleep(Duration::from_millis(settle as u64));
            post(|core| core.apply_screen(false));
            check_gpu(&control);
            if control.option("mode_reapply") == Some(0) {
                control.write_mode_clocks();
            } else {
                std::thread::sleep(Duration::from_secs(1));
                post(|core| core.apply_mode(core.control.mode()));
            }
        });
    }

    /// `AutoScreen`：接电源用最高刷新率和超速驱动，电池用最低的并关掉；没有打开自动时
    /// 只恢复记住的超速驱动。
    pub(super) fn apply_screen(&mut self, force: bool) {
        let Some((current, max)) = crate::windows_settings::read_refresh_rates() else {
            return;
        };
        if !force && !self.prefs.screen_auto {
            return self.write_overdrive(None);
        }
        let Some(online) = on_ac_power() else { return };
        let target = if online {
            self.control.max_rate(max)
        } else {
            self.control.min_rate()
        };
        if current != target {
            self.propose(Request::new(None, Action::Refresh(target)));
        }
        self.write_overdrive(Some(i32::from(online)));
    }

    /// 屏幕亮度加减；步长改过时另外提示数值，与源码一样。
    pub(super) fn step_brightness(&mut self, up: bool) {
        let step = self.control.option("brightness_step").unwrap_or(10);
        let level = hotkeys::adjust_brightness(if up { step } else { -step });
        if let (Some(level), true) = (level, step != 10) {
            self.toast_icon(format!("{level}%"), brightness_icon(up));
        }
    }

    /// `SetBrightness`：记下 OLED 调光，稍等再写，连续调整只写最后一次。
    pub(super) fn set_dimming(&mut self, value: Option<i32>, delta: i32) -> Option<i32> {
        let change = self.control.dimming().set(value, delta)?;
        self.control.set_option(change.key, change.brightness);
        let wait = Duration::from_millis(change.restart_timer_ms.into());
        let mode = slint::TimerMode::SingleShot;
        self.dimming_timer.start(mode, wait, || {
            with(|core| core.background("dimming", Control::write_dimming));
        });
        self.push();
        Some(change.brightness)
    }

    pub(super) fn step_dimming(&mut self, delta: i32) {
        let step = self.control.option("brightness_step").unwrap_or(10);
        if let Some(level) = self.set_dimming(None, delta.signum() * step) {
            self.toast_icon(format!("{level}%"), brightness_icon(delta >= 0));
        }
    }

    /// `SetScreenpad`。
    pub(super) fn step_screenpad(&mut self, delta: i32) {
        let (percent, delay) = self.control.step_screenpad(delta);
        let text = if percent < 0 {
            switched("Screen Pad", false)
        } else {
            format!("Screen Pad {percent}%")
        };
        self.toast_icon(text, brightness_icon(delta > 0));
        let write = move |core: &mut Self| {
            core.background("ScreenPad", move |control| control.write_screenpad(percent));
        };
        // 循环切换时先等一下，连按只写最后一次。
        match delay {
            Some(delay) => {
                let wait = Duration::from_millis(delay.into());
                let mode = slint::TimerMode::SingleShot;
                self.screenpad_timer.start(mode, wait, move || {
                    with(write);
                });
            }
            None => write(self),
        }
    }

    pub(super) fn toggle_screenpad(&mut self) {
        let (on, percent) = self.control.flip_screenpad();
        self.toast_icon(switched("Screen Pad", on), brightness_icon(on));
        self.background("ScreenPad", move |control| control.write_screenpad(percent));
    }

    pub(super) fn toggle_arrow_lock(&mut self) {
        let on = !self.control.is("arrow_lock");
        self.control.set_option("arrow_lock", i32::from(on));
        self.hotkeys
            .set_arrow_lock(on && self.control.model.is_duo());
        let name = t!("Arrow-Lock", "方向鍵鎖定", "方向键锁定");
        self.toast_icon(switched(&name, on), ToastIcon::FnLock);
        self.push();
    }

    pub(super) fn toggle_touchscreen(&mut self) {
        self.background("touchscreen", |control| {
            // 与源码一样，查询和切换之前各要一次管理员权限；用户没有同意也继续。
            // 同意后这一份就要退出，不再往下做，免得切到一半。
            if elevate::run_as_admin(elevate::PLAIN) {
                return Ok(());
            }
            let Some(on) = control.next_touchscreen() else {
                return Ok(());
            };
            post(move |core| {
                let name = t!("Touchscreen", "觸控螢幕", "触控屏");
                core.toast_icon(switched(&name, on), ToastIcon::Touchpad);
            });
            if elevate::run_as_admin(elevate::PLAIN) {
                return Ok(());
            }
            control.write_touchscreen(on)
        });
    }

    /// `ToggleMiniled`：界面可能没有打开，所以现读一次；开着 HDR 时没有作用。
    pub(super) fn toggle_miniled(&self) {
        let control = Arc::clone(&self.control);
        std::thread::spawn(move || {
            let mut state = control.screen_state();
            let Some(next) = state.next_miniled().filter(|_| !state.hdr) else {
                return;
            };
            state.miniled[usize::from(state.miniled[0] < 0)] = next;
            post(move |core| {
                let level = state.miniled_level();
                core.toast_icon(miniled_name(level), brightness_icon(level > 0));
                core.propose(Request::new(None, Action::Option(Choice::Miniled(next))));
            });
        });
    }

    /// `ButtonAmdOled_Click`：关掉 AMD 的 OLED 省电，成功后按钮消失。
    pub(super) fn stop_oled_power(&self) {
        self.background("AMD OLED power optimization", |_| visual::stop_amd_block());
    }

    /// `ButtonACPISend_Click`：调试面板的“发送”。出错只记日志，与源码相同。
    pub(super) fn test_acpi(&self, command: String, value: String) {
        // 没有 `debug=1` 时界面上没有这一栏，这里也不接受。
        if !self.control.is("debug") {
            return;
        }
        let control = Arc::clone(&self.control);
        std::thread::spawn(move || match control.send_acpi_test(&command, &value) {
            Ok(result) => post(move |core| {
                core.acpi_result = result.to_string();
                core.push();
            }),
            Err(error) => log("ACPI DEVS Test", Err(error)),
        });
    }

    /// 环境光线程不能在这些时候改键盘灯。
    pub(super) fn share_backlight(&self) {
        let blocked = self.lid_closed || self.tent || !self.backlight_active;
        ambient::BLOCKED.store(blocked, Ordering::Release);
        let idle = !self.backlight_active;
        self.control.aura.idle.store(idle, Ordering::Release);
    }

    /// 界面上的色域列表；安装色彩配置后会变。
    pub(super) fn find_gamuts(&mut self) {
        self.gamuts = visual::gamuts(&self.control.model);
        let names = self.gamuts.iter().map(|(_, name)| (*name).into());
        update(&self.lists.gamuts, names.collect());
        self.color_profiles = self.gamuts.is_empty()
            && !self.control.is("hide_visual")
            && profile_archive(&self.short_model()).is_some();
    }

    /// `GetBiosAndModel` 的机型部分。
    fn short_model(&self) -> String {
        let (_, model) = bios_and_model(&self.control.model.bios);
        model.to_owned()
    }

    /// `InstallProfile`：用户点了按钮才从 ASUS 网站下载这个机型的色彩配置。
    pub(super) fn install_colors(&mut self) {
        let Some(url) = profile_url(&self.short_model()) else {
            return;
        };
        self.background("colour profiles", move |_| {
            // 用户不同意提升权限时，源码仍然接着下载。
            if elevate::run_as_admin(elevate::COLORS) {
                return Ok(());
            }
            post(|core| core.toast(t!("Downloading…", "下載中…", "下载中…")));
            let result = visual::install_profiles(&url);
            post(|core| {
                core.find_gamuts();
                core.push();
            });
            result
        });
    }
}

/// `CheckGpuError`：等显卡找到，或不再找了才看；找不到时一并补救。
pub(super) fn check_gpu(control: &Control) {
    while control.gpu_search_wait().is_some() {
        std::thread::sleep(Duration::from_millis(500));
    }
    let problem = crate::care::gpu_problem();
    post(move |core| {
        if core.gpu_error != problem {
            core.gpu_error = problem;
            core.push();
        }
    });
    control.fix_standard_half_state();
}

fn brightness_icon(up: bool) -> ToastIcon {
    if up {
        ToastIcon::BrightnessUp
    } else {
        ToastIcon::BrightnessDown
    }
}
