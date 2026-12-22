//! 附加设置和不走“改动记录”的按键动作：第二屏、调光、方向键锁、触控屏、Mini LED。

use super::*;
use crate::extra::{Options, restart_note};
use crate::screen::{Choice, miniled_name};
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
            "hdr-control" => Choice::HdrControl(i32::from(self.screen_state()?.hdr_control <= 0)),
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
                self.dialog = Dialog {
                    open: true,
                    kind: RESTART,
                    title: t!("Restart Windows now?", "現在重新啟動嗎？", "现在重启吗？").into(),
                    body: restart_note().into(),
                    detail: SharedString::new(),
                };
                self.dialog_view = view.unwrap_or_else(|| self.main_view());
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

    /// `CheckGpuError`，换完显卡再过一会儿看；找不到显卡时一并补救。
    pub(super) fn check_gpu(&self) {
        let control = Arc::clone(&self.control);
        std::thread::spawn(move || {
            while control.gpu_search_wait().is_some() {
                std::thread::sleep(Duration::from_secs(1));
            }
            let problem = crate::care::gpu_problem();
            post(move |core| {
                if core.gpu_error != problem {
                    core.gpu_error = problem;
                    core.push();
                }
            });
            control.fix_standard_half_state();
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
            self.toast(format!("{level}%"));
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
            self.toast(format!("{level}%"));
        }
    }

    /// `SetScreenpad`。
    pub(super) fn step_screenpad(&mut self, delta: i32) {
        let (percent, delay) = self.control.step_screenpad(delta);
        self.toast(if percent < 0 {
            t!("Screen Pad off", "Screen Pad 關閉", "Screen Pad 关闭")
        } else {
            format!("Screen Pad {percent}%")
        });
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
        self.toast(if on {
            t!("Screen Pad on", "Screen Pad 開啟", "Screen Pad 开启")
        } else {
            t!("Screen Pad off", "Screen Pad 關閉", "Screen Pad 关闭")
        });
        self.background("ScreenPad", move |control| control.write_screenpad(percent));
    }

    pub(super) fn toggle_arrow_lock(&mut self) {
        let on = !self.control.is("arrow_lock");
        self.control.set_option("arrow_lock", i32::from(on));
        self.hotkeys
            .set_arrow_lock(on && self.control.model.is_duo());
        self.toast(if on {
            t!("Arrow-Lock on", "方向鍵鎖定開啟", "方向键锁定开启")
        } else {
            t!("Arrow-Lock off", "方向鍵鎖定關閉", "方向键锁定关闭")
        });
        self.push();
    }

    pub(super) fn toggle_touchscreen(&mut self) {
        if !self.control.administrator {
            return self.toast(t!(
                "The touchscreen switch needs administrator",
                "切換觸控螢幕需要系統管理員權限",
                "切换触控屏需要管理员权限"
            ));
        }
        self.background("touchscreen", |control| {
            let Some(on) = control.next_touchscreen() else {
                return Ok(());
            };
            post(move |core| {
                core.toast(if on {
                    t!("Touchscreen on", "觸控螢幕已開啟", "触控屏已开启")
                } else {
                    t!("Touchscreen off", "觸控螢幕已關閉", "触控屏已关闭")
                });
            });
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
                core.toast(miniled_name(state.miniled_level()));
                core.propose(Request::new(None, Action::Option(Choice::Miniled(next))));
            });
        });
    }

    /// `ButtonAmdOled_Click`：关掉 AMD 的 OLED 省电，之后画面设置才有作用。
    pub(super) fn stop_oled_power(&self) {
        self.background("AMD OLED power optimization", |control| {
            if crate::oled_power::disable() {
                control.write_visual()
            } else {
                Err("PowerSettingCapabilities".to_owned())
            }
        });
    }

    /// 环境光线程不能在这些时候改键盘灯。
    pub(super) fn share_backlight(&self) {
        let blocked = self.lid_closed || self.tent || !self.backlight_active;
        ambient::BLOCKED.store(blocked, Ordering::Release);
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
    pub(super) fn install_colors(&mut self, view: View) {
        if !self.control.administrator {
            return self.refuse(
                view,
                t!(
                    "Installing colour profiles needs administrator. Restart this app as administrator and try again.",
                    "安裝色彩設定檔需要系統管理員權限。請以系統管理員身分重新開啟本程式再試。",
                    "安装色彩配置需要管理员权限。请以管理员身份重新打开本程序再试。"
                ),
            );
        }
        let Some(url) = profile_url(&self.short_model()) else {
            return;
        };
        self.toast(t!("Downloading…", "下載中…", "下载中…"));
        self.background("colour profiles", move |control| {
            let result = visual::install_profiles(&url, &control.model);
            post(|core| {
                core.find_gamuts();
                core.push();
            });
            result
        });
    }
}
