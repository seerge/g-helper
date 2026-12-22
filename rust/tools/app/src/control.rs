//! 写入的入口：先检查并生成提案，再在工作线程上执行。与源码一样按下就写，
//! 能读回的核对读回值，其余看固件或设备是否接受。

use crate::curve_edit::{self, Curves};
use crate::gpu_control::GpuControl;
use crate::keyboard_light::{
    Aura, KeyboardLight, Look, POWER_ALL, POWER_AWAKE, POWER_BATTERY, POWER_BOOT, POWER_SLEEP,
    REAR_MODES, imported_color, imported_power,
};
use crate::machine::{self, Cpu};
use crate::nvidia_reader::{NvidiaClocks, clock_bounds};
use crate::options::MKeys;
use crate::performance::power_source;
use crate::prefs::Memory;
use crate::screen::Choice;
use crate::setting_write::SettingError;
use crate::snapshot::{Reader, boot_times, detected_cpu};
use crate::tuning::{Past, past};
use crate::windows_settings::{
    PlanSetting, PowerMode, on_ac_power, read_plan_setting, read_power_mode, read_refresh_rates,
    set_plan_setting, set_refresh_rate, switch_power_mode,
};
use crate::{elevate, journal, services, startup, t, visual};
use asus_acpi::write::{
    BATTERY_LIMIT_MAX, BATTERY_LIMIT_MIN, Extra, ReadEvidence, WriteAuthority, WriteCoordinator,
    WriteError,
};
use asus_acpi::{
    DeviceId, FanDevice, Firmware, ReadOnlyAcpi, WindowsAcpiWriter, dsts_device_value,
    dsts_fan_hysteresis, gpu_eco_device, normalize_battery_charge_limit, open_read_only,
    open_write_coordinator, parse_devs_test, running_foreign_writer, set_battery_charge_limit_wmi,
};
use asus_model::ModelIdentity;
use asus_planner::silicon::nvidia::MAX_CLOCK_MHZ;
use asus_planner::silicon::smu::CpuFamily;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};
use windows_sys::Win32::UI::Shell::IsUserAnAdmin;

/// `nv_delay`：独显打开后等驱动就绪再启动服务。
/// `SetGPUMode`：打开独显后隔半秒再写 MUX。
const AFTER_ECO: Duration = Duration::from_millis(500);
const FAN_MAXIMUM_POLL: Duration = Duration::from_secs(1);
/// `KillSmartDisplayControl`。
pub const SMART_DISPLAY: &str = "ASUSSmartDisplayControl";
const BOOT_TRIES: u32 = 20;

/// 用户可以要求的改动。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    /// 0 Standard，1 Eco。
    GpuEco(i32),
    /// 0 独显直连，1 混合输出；写入后立刻重启电脑。
    GpuMux(i32),
    BootSound(bool),
    ChargeLimit(i32),
    Fans(Curves),
    /// 显卡功耗、Cross Loading、fPPT 和风扇迟滞。
    Extra(Extra, i32),
    /// 只用于撤销：选回这个模式。
    PerformanceMode(i32),
    /// SPL 和 sPPT（瓦）。
    PowerLimit(i32, i32),
    /// 写入已选好的降压和温度上限（`SetRyzen`）。
    ApplyTuning,
    /// 降压和温度上限随模式自动写入（`auto_uv`）。
    AutoTuning(bool),
    /// 当前模式恢复出厂设置。
    FactoryDefaults,
    /// 打开或取消一次充满。
    ChargeFull(bool),
    ClockOffsets(i32, i32),
    /// 0 为不限制。
    ClockLimit(i32),
    PowerMode(PowerMode),
    Plan(PlanSetting, (u32, u32)),
    Refresh(u32),
    Keyboard(KeyboardLight),
    /// 界面列表中的模式和色温序号。
    Visual(usize, usize),
    Startup(bool),
    /// 启动或停止全部 ASUS 服务。
    AsusServices(bool),
    /// 测量风扇最高转速。
    CalibrateFans,
    /// 接通或断开 XG Mobile。
    XgMobile(bool),
    /// 只有部分机型有的附加设置。
    Option(Choice),
}

/// 成功时返回确认依据。
type Run = Box<dyn FnOnce(&Control) -> Result<String, String> + Send>;

/// 准备好的写入。与源码一样，多数改动按下就写，不询问。
pub struct Proposal {
    pub what: String,
    pub before: String,
    pub after: String,
    pub title: String,
    pub body: String,
    pub detail: String,
    /// 撤销时重新提出的改动。
    pub undo: Option<Action>,
    pub run: Run,
}

/// 本进程写入并被接受的设置。
#[derive(Clone, Copy, Default)]
pub struct Known {
    pub charge: bool,
    pub mode: bool,
    /// 上一次写入的模式，以及之后有没有写过功耗上限（`customPower`）。
    pub written_mode: Option<i32>,
    pub custom_power: bool,
    /// 降压和温度上限的实际值。
    pub undervolt: i32,
    pub igpu_undervolt: i32,
    pub temperature_limit: i32,
    /// 上一次 CPU 降压是逐核写的。
    pub cores_applied: bool,
    /// 经 SMU 写过功耗上限（`_ryzenPower`）。
    pub ryzen_power: bool,
    /// 定时重新套用（`reapplyTimer.Enabled`）。
    pub reapply: bool,
    /// 打开过 SMU 之后才知道。
    pub family: Option<CpuFamily>,
    pub keyboard: bool,
    /// 刚测到、还没保存的风扇最高转速。
    fan_max: Option<[i32; 3]>,
}

/// 写入状态。本进程确认过的值留在这里，界面只读取。
pub struct Control {
    pub model: ModelIdentity,
    pub cpu: Cpu,
    pub administrator: bool,
    firmware: OnceLock<Firmware>,
    known: Mutex<Known>,
    pub(crate) memory: Mutex<Memory>,
    /// 最近一次模式写入的编号，以及正在写的那一次持有的锁。
    pub(crate) ticket: AtomicU64,
    pub(crate) applying: Mutex<()>,
    /// 切到节能模式时关闭正在使用独显的程序。
    pub stop_gpu_apps: AtomicBool,
    /// 随独显开关停止和启动 NVIDIA 服务。
    pub nvidia_services: AtomicBool,
    /// 找到过 NVIDIA 独显；程序库只在用到时加载。
    pub(crate) nvidia: AtomicBool,
    pub(crate) gpu: GpuControl,
    /// 浮层刚打开，重新试一次失败过的功耗计数器。
    pub reset_cpu_power: AtomicBool,
    /// 有画面要显示独显的功耗和显存。
    pub shows_gpu_power: AtomicBool,
    /// 重新找显卡：下一次的时间，和每次没找到时再等多久。
    gpu_search: Mutex<Option<(Instant, VecDeque<Duration>)>>,
    /// `nvRestartPending`。
    pub nvidia_pending: AtomicBool,
    /// 有 XG Mobile 的 HID 接口。
    pub(crate) xgm: AtomicBool,
    pub aura: Aura,
    pub fn_lock: OnceLock<bool>,
    /// `forceVisual`：用户点开了 HDR 时隐藏的色彩设置。
    pub force_visual: AtomicBool,
    pub(crate) mkeys: Mutex<MKeys>,
    /// 任一回滚失败后置位，直到重启应用都不再允许写入。协调器每次写入新建，
    /// 它自己的锁定状态不会跨越两次写入。
    faulted: AtomicBool,
}

/// 轮到本线程写入；先放开全局锁，再让下一个线程进来。
pub(crate) struct Writer {
    coordinator: WriteCoordinator<WindowsAcpiWriter>,
    _turn: MutexGuard<'static, ()>,
}

impl std::ops::Deref for Writer {
    type Target = WriteCoordinator<WindowsAcpiWriter>;

    fn deref(&self) -> &Self::Target {
        &self.coordinator
    }
}

impl Control {
    pub fn new(model: ModelIdentity, memory: Memory) -> Self {
        let cpu = detected_cpu();
        let control = Self {
            model,
            cpu,
            administrator: unsafe { IsUserAnAdmin() } != 0,
            firmware: OnceLock::new(),
            known: Mutex::default(),
            memory: Mutex::new(memory),
            ticket: AtomicU64::new(0),
            applying: Mutex::new(()),
            stop_gpu_apps: AtomicBool::new(false),
            nvidia_services: AtomicBool::new(false),
            nvidia: AtomicBool::new(false),
            gpu: GpuControl::default(),
            reset_cpu_power: AtomicBool::new(false),
            shows_gpu_power: AtomicBool::new(false),
            gpu_search: Mutex::new(None),
            nvidia_pending: AtomicBool::new(false),
            xgm: AtomicBool::new(false),
            aura: Aura::default(),
            fn_lock: OnceLock::new(),
            force_visual: AtomicBool::new(false),
            mkeys: Mutex::default(),
            faulted: AtomicBool::new(false),
        };
        let limits = control.tuning_limits();
        control.known().temperature_limit = limits.default_temp;
        // 降压在重新启动本程序后仍然有效。
        if control.undervolt_past() == Some(Past::InEffect) {
            let [cpu, igpu] = journal::undervolt_record().map_or([0; 2], |(steps, _)| steps);
            let mut known = control.known();
            if (limits.min_cpu_uv..=limits.max_cpu_uv).contains(&cpu) {
                known.undervolt = cpu;
            }
            if (limits.min_igpu_uv..=limits.max_igpu_uv).contains(&igpu) {
                known.igpu_undervolt = igpu;
            }
        }
        control
    }

    fn clocks(&self) -> Option<NvidiaClocks> {
        self.has_clocks().then(NvidiaClocks::open)?
    }

    fn gpu_search(&self) -> MutexGuard<'_, Option<(Instant, VecDeque<Duration>)>> {
        self.gpu_search
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// `RecreateGpuControlWithRetry`：由读取线程执行，`waits` 是每次没找到时等的秒数。
    pub fn search_gpu(&self, waits: &[u64]) {
        let waits = waits.iter().copied().map(Duration::from_secs).collect();
        *self.gpu_search() = Some((Instant::now(), waits));
    }

    /// 还没有找到显卡，也没有正在找时，再找一次。
    pub fn find_gpu(&self) -> bool {
        let wanted = !self.gpu_found() && self.gpu_search().is_none();
        if wanted {
            self.search_gpu(&[]);
        }
        wanted
    }

    /// 离下一次找显卡还有多久；不用找时为 None。
    pub fn gpu_search_wait(&self) -> Option<Duration> {
        let (next, _) = self.gpu_search().as_ref()?.clone();
        Some(next.saturating_duration_since(Instant::now()))
    }

    /// 到时间就重新找一次显卡。
    pub fn try_gpu_search(&self, reader: &mut Reader) {
        if self.gpu_search_wait() != Some(Duration::ZERO) {
            return;
        }
        let found = reader.reopen_gpu();
        self.note_gpu(reader);
        let mut search = self.gpu_search();
        let wait = search
            .as_mut()
            .filter(|_| !found)
            .and_then(|(_, waits)| waits.pop_front());
        match (wait, search.as_mut()) {
            (Some(wait), Some((next, waits))) if !waits.is_empty() => *next = Instant::now() + wait,
            _ => *search = None,
        }
    }

    pub fn known(&self) -> MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(|error| error.into_inner())
    }

    /// 固件支持的功能，第一次用到时探测。找不到 ASUS 的 ACPI 驱动时为 None，下次再试。
    pub fn firmware(&self) -> Option<Firmware> {
        if let Some(firmware) = self.firmware.get() {
            return Some(*firmware);
        }
        let backend = open_read_only().ok()?;
        // 开机时驱动可能还没有准备好：一个端点都读不出来就不算数。
        let answered = std::cell::Cell::new(false);
        let read = |device| {
            let reply = backend.read_dsts(device);
            answered.set(answered.get() || reply.is_ok());
            dsts_device_value(&reply.ok()?).ok()
        };
        let mid = crate::snapshot::firmware_curve(&backend, FanDevice::Mid, self.base() as u32);
        let firmware = machine::firmware(&self.model, self.cpu.amd, mid.is_some(), read);
        if !answered.get() {
            return None;
        }
        Some(*self.firmware.get_or_init(|| firmware))
    }

    pub(crate) fn accepted_authority(&self) -> Result<WriteAuthority, String> {
        let firmware = self.firmware().ok_or_else(no_firmware)?;
        WriteAuthority::authorize_saved_settings(
            &self.model.model,
            &self.model.bios,
            firmware,
            true,
        )
        .map_err(|error| error.to_string())
    }

    /// 没有保存过时的两个功耗值。
    pub fn default_power(&self) -> (i32, i32) {
        let firmware = self.firmware().unwrap_or_default();
        machine::default_power(&self.model, &firmware)
    }

    pub fn locked(&self) -> bool {
        self.faulted.load(Ordering::Acquire)
    }

    pub fn writable(&self) -> bool {
        !self.locked() && self.firmware().is_some()
    }

    /// 记录写入错误；回滚失败会锁定后续所有写入。
    pub(crate) fn write_error(&self, error: &WriteError) -> String {
        if matches!(error, WriteError::RollbackFailed(_) | WriteError::Faulted) {
            self.faulted.store(true, Ordering::Release);
        }
        match error {
            WriteError::IndirectReadbackFailed { .. } => t!(
                "The laptop did not respond as expected. The previous value was written back.",
                "筆電沒有出現預期的反應，已寫回先前的值。",
                "笔记本没有出现预期的反应，已写回先前的值。"
            ),
            WriteError::IndirectReadbackUnobservable(reason) => t!(
                "Nothing was written, because the result could not be checked: {reason}",
                "沒有寫入，因為無法判斷結果：{reason}",
                "没有写入，因为无法判断结果：{reason}"
            ),
            WriteError::FanCurvesUnsupported => t!(
                "This model does not accept custom fan curves.",
                "這個型號不接受自訂風扇曲線。",
                "这个型号不接受自定义风扇曲线。"
            ),
            WriteError::RollbackFailed(reason) => t!(
                "The previous value could not be written back ({reason}). Writing stays locked until this app restarts.",
                "無法寫回先前的值（{reason}）。在重新啟動本程式之前，不能再寫入。",
                "无法写回先前的值（{reason}）。在重新启动本程序之前，不能再写入。"
            ),
            _ => error.to_string(),
        }
    }

    fn setting_error(&self, error: SettingError) -> String {
        match error {
            SettingError::Failed(text) => text,
            SettingError::RollbackFailed(text) => {
                self.faulted.store(true, Ordering::Release);
                text
            }
        }
    }

    /// 当前电源下的键盘亮度（0 至 3，`GetBacklight`）和灯效；
    /// 没设过时沿用 G-Helper 配置，再否则为源码默认的亮度 1 和 Static。
    pub fn keyboard(&self) -> (i32, i32) {
        let memory = self.memory();
        let source = power_source();
        // 源码把电池的亮度存在 `keyboard_brightness_ac`。
        let key = ["keyboard_brightness_ac", "keyboard_brightness"][source];
        (
            memory.key_level[source]
                .or_else(|| ghelper_int(key))
                .unwrap_or(1)
                .clamp(0, 3),
            memory
                .key_mode
                .or_else(|| ghelper_int("aura_mode"))
                .filter(|mode| self.light_modes().contains(mode))
                .unwrap_or(0),
        )
    }

    /// 灯效、速度和颜色，都读不回来。
    pub fn look(&self) -> Look {
        let memory = self.memory();
        let keys = ["aura_color", "aura_color2", "rear_color"];
        Look {
            mode: self.keyboard().1,
            speed: memory
                .key_speed
                .or_else(|| ghelper_int("aura_speed"))
                .filter(|speed| (0..=2).contains(speed))
                .unwrap_or(1),
            colors: std::array::from_fn(|slot| {
                memory.key_colors[slot].unwrap_or_else(|| imported_color(keys[slot]))
            }),
            rear: memory
                .rear_mode
                .or_else(|| ghelper_int("rear_mode"))
                .filter(|mode| REAR_MODES.contains(mode))
                .unwrap_or(0),
        }
    }

    /// 哪些状态下亮灯，见 `KeyboardLight::Power`。
    pub fn light_power(&self) -> i32 {
        let memory = self.memory();
        let imported = imported_power();
        let keyboard = memory.key_power.unwrap_or(imported & 7);
        let zones = memory.key_zones.unwrap_or_else(|| {
            // 没有单独设过电池时，键盘跟随“使用中”。
            let battery = if keyboard & POWER_AWAKE == 0 {
                imported & !POWER_BATTERY
            } else {
                imported
            };
            battery >> 3
        });
        (keyboard & 7) | zones << 3
    }

    /// 显示模式和色温的列表序号；默认是源码的 Default 和 50。
    pub fn visual(&self) -> (usize, usize) {
        if let Some(visual) = self.memory().visual {
            return visual;
        }
        let find = |key, list: &[i32]| {
            let value = ghelper_int(key)?;
            list.iter().position(|item| *item == value)
        };
        (
            find("visual", &visual::modes(&self.model)).unwrap_or(0),
            find("color_temp", &visual::TEMPERATURES).unwrap_or(3),
        )
    }

    /// 每次写入前的检查：没有锁定、找得到 ASUS 固件、没有别的程序在写。
    pub(crate) fn gate(&self) -> Result<(), String> {
        if self.locked() {
            return Err(t!(
                "A previous value could not be restored. Restart the app before changing anything else.",
                "先前有一個值沒有恢復成功。請重新啟動程式後再做改動。",
                "先前有一个值没有恢复成功。请重新启动程序后再做改动。"
            ));
        }
        if self.firmware().is_none() {
            return Err(no_firmware());
        }
        foreign_writer_block().map_or(Ok(()), Err)
    }

    /// 检查一项改动能否执行。返回的文字说明不能执行的原因；空文字表示已经是这个值。
    pub fn prepare(&self, action: Action) -> Result<Proposal, String> {
        self.gate()?;
        match action {
            Action::GpuEco(eco) => self.gpu_eco(eco),
            Action::GpuMux(mux) => self.gpu_mux(mux),
            Action::BootSound(enabled) => self.boot_sound(enabled),
            Action::ChargeLimit(limit) => self.charge(limit),
            Action::Fans(curves) => self.fan_curves(curves),
            Action::Extra(extra, value) => self.extra(extra, value),
            // 模式由 `Control::apply_mode` 写入。
            Action::PerformanceMode(_) => Err(String::new()),
            Action::PowerLimit(sustained, slow) => self.cpu_power_limit((sustained, slow)),
            Action::ApplyTuning => Ok(apply_tuning()),
            Action::AutoTuning(enabled) => Ok(auto_tuning(enabled)),
            Action::FactoryDefaults => Ok(self.factory_proposal()),
            Action::ChargeFull(enabled) => Ok(charge_full(enabled)),
            Action::ClockOffsets(core, memory) => self.clock_offsets((core, memory)),
            Action::ClockLimit(limit) => self.clock_limit(limit),
            Action::PowerMode(mode) => self.windows_power_mode(mode),
            Action::Plan(setting, value) => {
                let mut proposal = plan_setting(setting, value)?;
                let write = proposal.run;
                proposal.run = Box::new(move |control| {
                    let proof = write(control)?;
                    control.keep_plan(setting, value);
                    Ok(proof)
                });
                Ok(proposal)
            }
            Action::Refresh(rate) => refresh_rate(rate),
            Action::Keyboard(light) => self.keyboard_light(light),
            Action::Visual(mode, temperature) => self.visual_mode(mode, temperature),
            Action::Startup(enabled) => self.run_on_startup(enabled),
            Action::CalibrateFans => self.calibrate_fans(),
            Action::AsusServices(run) => self.asus_services(run),
            Action::XgMobile(enable) => self.toggle_xgm(enable),
            Action::Option(choice) => self.option_choice(choice),
        }
    }

    /// 记下用户选的计划设置，否则下次套用模式又写回默认的。键名与 G-Helper 相同。
    pub fn keep_plan(&self, setting: PlanSetting, (ac, dc): (u32, u32)) {
        match setting {
            PlanSetting::Boost => self.edit_mode(|settings| settings.boost = Some(ac)),
            PlanSetting::PcieLinkState => self.set_option("aspm", i32::from(ac == 0)),
            PlanSetting::StandbyNetwork => {
                self.set_option("standby_networking", i32::from((ac, dc) == (0, 0)));
            }
            PlanSetting::LidAction | PlanSetting::HibernateAfter => {}
        }
    }

    /// 本程序各线程的写入依次进行；同一时间只有一个能拿到全局写入锁。
    /// 等待期间不要留着它，否则别的设置写不进去。
    pub(crate) fn coordinator(authority: WriteAuthority) -> Result<Writer, String> {
        static TURN: Mutex<()> = Mutex::new(());
        let turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(Writer {
            coordinator: open_write_coordinator(authority).map_err(|error| error.to_string())?,
            _turn: turn,
        })
    }

    /// `ButtonACPISend_Click`：固件返回什么都算完成，由面板显示。只有配置里有
    /// `debug=1` 时可用；与其他写入一样先过检查、再拿写入锁。
    pub fn send_acpi_test(&self, command: &str, value: &str) -> Result<i32, String> {
        if !self.is("debug") {
            return Err("debug is not set".to_owned());
        }
        let (device, status) = parse_devs_test(command, value)?;
        self.gate()?;
        let name = format!("TestACPI {:08X} {status:04X}", device.raw());
        let writer = Self::coordinator(self.accepted_authority()?)?;
        let result = match writer.send_devs_test(device, status) {
            Ok(result) => result,
            // 源码不看 `DeviceIoControl` 是否成功，失败时结果是 0；这里另外记下原因。
            Err(WriteError::Io(error)) => {
                journal::write(&format!("{name}: {error}"));
                0
            }
            Err(error) => return Err(format!("{name}: {}", self.write_error(&error))),
        };
        journal::write(&format!("{name} = {status} : {}", devs_status(result)));
        Ok(result)
    }

    fn mux_device(&self) -> DeviceId {
        if self.model.is_vivo_zen_pro() {
            DeviceId::GPU_MUX_VIVO
        } else {
            DeviceId::GPU_MUX_ROG
        }
    }

    /// 屏幕是否由 MUX 直连独显。
    pub fn gpu_direct(&self) -> bool {
        self.read_scalar(self.mux_device()) == Some(0)
    }

    /// `SetGPUMode`：选 Ultimate，或从 Ultimate 换到别的模式。
    fn gpu_mux(&self, requested: i32) -> Result<Proposal, String> {
        let vivo = self.model.is_vivo_zen_pro();
        let current = read_switch(self.mux_device())?;
        differs(&current, &requested)?;
        let name = |mux| {
            if mux == 0 {
                t!("Ultimate", "獨顯輸出", "独显直连")
            } else {
                t!("Standard", "標準", "标准")
            }
        };
        let authority = WriteAuthority::authorize_gpu_mux(
            &self.model.model,
            &self.model.bios,
            ReadEvidence::gpu_mux(vivo, current),
            true,
        )
        .map_err(|error| error.to_string())?;
        Ok(Proposal {
            what: t!("GPU mode", "顯示卡模式", "显卡模式"),
            before: name(current),
            after: name(requested),
            title: t!("Reboot now?", "立即重新啟動？", "现在重启吗？"),
            body: if requested == 0 {
                t!(
                    "Ultimate Mode requires restart",
                    "獨顯輸出需要重新啟動",
                    "切换到独显直连需要重启"
                )
            } else {
                t!(
                    "Switching off Ultimate Mode requires restart",
                    "關閉獨顯輸出需要重新啟動",
                    "关闭独显直连需要重启"
                )
            },
            detail: t!(
                "Open programs are closed without saving.",
                "開著的程式會直接關閉，不會存檔。",
                "打开的程序会直接关闭，不会保存。"
            ),
            undo: None,
            run: Box::new(move |control| {
                control.wait_for_mode();
                if requested == 0 {
                    control.leave_eco()?;
                }
                Self::coordinator(authority)?
                    .set_gpu_mux(requested)
                    .map(|_| {
                        t!(
                            "Accepted by the firmware; the PC restarts",
                            "韌體已接受，電腦將重新啟動",
                            "固件已接受，电脑将重启"
                        )
                    })
                    .map_err(|error| control.write_error(&error))
            }),
        })
    }

    /// 恢复组合键的写入：固件回报 MUX 才写，已经是混合输出也照写。
    pub fn recover_mux(&self) -> Result<(), String> {
        self.gate()?;
        let current = read_switch(self.mux_device())?;
        let authority = WriteAuthority::authorize_gpu_mux(
            &self.model.model,
            &self.model.bios,
            ReadEvidence::gpu_mux(self.model.is_vivo_zen_pro(), current),
            true,
        )
        .map_err(|error| error.to_string())?;
        Self::coordinator(authority)?
            .recover_gpu_mux()
            .map(drop)
            .map_err(|error| self.write_error(&error))
    }

    /// 换到独显直连之前独显必须开着；半秒后再读一次，仍是 Eco 就不继续。
    fn leave_eco(&self) -> Result<(), String> {
        let vivo = self.model.is_vivo_zen_pro();
        let device = gpu_eco_device(vivo);
        if self.read_scalar(device) == Some(1) {
            let authority = WriteAuthority::authorize_gpu_eco(
                &self.model.model,
                &self.model.bios,
                ReadEvidence::gpu_eco(vivo, 1),
                true,
            )
            .map_err(|error| error.to_string())?;
            Self::coordinator(authority)?
                .set_gpu_eco(0)
                .map_err(|error| self.write_error(&error))?;
        }
        std::thread::sleep(AFTER_ECO);
        if self.read_scalar(device) == Some(1) {
            return Err(t!(
                "The dGPU is still off.",
                "獨立顯示卡仍然關閉。",
                "独显仍然关闭。"
            ));
        }
        Ok(())
    }

    fn gpu_eco(&self, requested: i32) -> Result<Proposal, String> {
        let vivo = self.model.is_vivo_zen_pro();
        let current = read_switch(gpu_eco_device(vivo))?;
        differs(&current, &requested)?;
        let name = |eco| {
            if eco == 1 {
                t!("Eco", "節能", "节能")
            } else {
                t!("Standard", "標準", "标准")
            }
        };
        let (before, after) = (name(current), name(requested));
        let programs = if requested == 1 && self.stop_gpu_apps.load(Ordering::Relaxed) {
            self.gpu_programs()
        } else {
            Vec::new()
        };
        let nvidia = self.administrator && self.nvidia_services.load(Ordering::Relaxed);
        let effect = if !programs.is_empty() {
            let mut names: Vec<&str> = programs.iter().map(|(_, name)| name.as_str()).collect();
            names.sort_unstable();
            names.dedup();
            let names = names.join(", ");
            t!(
                "The dGPU is switched off. These programs use it and are closed without saving: {names}.",
                "獨立顯示卡會關閉。以下程式正在使用它，會直接關閉且不存檔：{names}。",
                "独显会关闭。以下程序正在使用它，会直接关闭且不保存：{names}。"
            )
        } else if requested == 1 {
            t!(
                "The dGPU is switched off. Close programs that use it first.",
                "獨立顯示卡會關閉。請先關閉正在使用它的程式。",
                "独显会关闭。请先关闭正在使用它的程序。"
            )
        } else {
            t!(
                "The dGPU is switched on.",
                "獨立顯示卡會開啟。",
                "独显会开启。"
            )
        };
        let authority = WriteAuthority::authorize_gpu_eco(
            &self.model.model,
            &self.model.bios,
            ReadEvidence::gpu_eco(vivo, current),
            true,
        )
        .map_err(|error| error.to_string())?;
        Ok(Proposal {
            what: t!("GPU mode", "顯示卡模式", "显卡模式"),
            title: t!(
                "Switch the GPU mode from {before} to {after}",
                "顯示卡模式由{before}改為{after}",
                "显卡模式由{before}改为{after}"
            ),
            body: effect,
            detail: exact_detail(&before),
            before,
            after,
            undo: Some(Action::GpuEco(current)),
            run: Box::new(move |control| {
                control.wait_for_mode();
                let coordinator = Self::coordinator(authority)?;
                if requested == 1 {
                    services::stop_named(&["EADesktop", "epicgameslauncher", SMART_DISPLAY]);
                    services::stop_programs(&programs);
                    control.hold_gpu();
                    // `StopNVService`：停不掉也继续，与源码相同。
                    if nvidia && let Err(error) = services::set_nvidia(false) {
                        crate::journal::write(&format!("NVIDIA services: {error}"));
                    }
                }
                let result = coordinator.set_gpu_eco(requested);
                if requested == 1 {
                    control.free_gpu();
                }
                // 独显开着就要有服务：刚打开，或没能关掉。
                if requested == 0 || nvidia && result.is_err() {
                    control.restart_nvidia(nvidia);
                }
                if requested == 0 && result.is_ok() {
                    control.search_gpu(&[2, 2, 2, 5, 5, 5]);
                } else if result.is_err() {
                    control.search_gpu(&[0]);
                }
                result
                    .map(|_| firmware_proof())
                    .map_err(|error| control.write_error(&error))
            }),
        })
    }

    fn boot_sound(&self, requested: bool) -> Result<Proposal, String> {
        let current = read_switch(DeviceId::BOOT_SOUND)?;
        differs(&current, &i32::from(requested))?;
        let (before, after) = (on_off(current == 1), on_off(requested));
        let authority = WriteAuthority::authorize_boot_sound(
            &self.model.model,
            &self.model.bios,
            ReadEvidence::boot_sound(current),
            true,
        )
        .map_err(|error| error.to_string())?;
        Ok(Proposal {
            what: t!("Boot sound", "開機音效", "开机音效"),
            title: t!(
                "Turn the boot sound {after}",
                "開機音效改為{after}",
                "开机音效改为{after}"
            ),
            body: t!(
                "You hear the difference the next time the laptop starts.",
                "下次開機時生效。",
                "下次开机时生效。"
            ),
            detail: exact_detail(&before),
            before,
            after,
            undo: Some(Action::BootSound(!requested)),
            run: Box::new(move |control| {
                Self::coordinator(authority)?
                    .set_boot_sound(requested)
                    .map(|_| firmware_proof())
                    .map_err(|error| control.write_error(&error))
            }),
        })
    }

    /// `SetBatteryChargeLimit`：同时取消一次充满。
    fn charge(&self, requested: i32) -> Result<Proposal, String> {
        if !(BATTERY_LIMIT_MIN..=BATTERY_LIMIT_MAX).contains(&requested) {
            return Err(range_error(BATTERY_LIMIT_MIN, BATTERY_LIMIT_MAX));
        }
        // 只有三档的机型换成最接近的一档。
        let stepped = self.firmware().is_some_and(|found| found.charge_6080);
        let requested =
            normalize_battery_charge_limit(requested, requested, stepped).unwrap_or(requested);
        let known = self.charge_limit();
        Ok(immediate(
            t!("Charge limit", "充電上限", "充电上限"),
            format!("{known}%"),
            format!("{requested}%"),
            Some(Action::ChargeLimit(known)),
            move |control| {
                control.remember(|memory| {
                    (memory.charge_limit, memory.charge_full) = (Some(requested), false);
                });
                control.share_charge_limit(requested);
                control.write_charge()?;
                Ok(accepted_proof())
            },
        ))
    }

    /// `Chart_Save`：记下曲线；打开了套用才写入。
    fn fan_curves(&self, requested: Curves) -> Result<Proposal, String> {
        let settings = self.settings();
        let saved = settings.fans.map(|main| Curves {
            main,
            mid: settings.mid_fan,
            xgm: settings.xgm_fan,
        });
        if saved == Some(requested) {
            return Err(String::new());
        }
        // 没有改动的一条和固件自带的曲线照原样写；固件曲线不一定满足本应用的限制。
        let firmware = self.firmware_fan_curves(self.base());
        for (fan, name) in ["CPU", "GPU", "Mid", "XG Mobile"].into_iter().enumerate() {
            let Some(curve) = requested.get(fan) else {
                continue;
            };
            // XG Mobile 默认用 CPU 的曲线。
            let same = |curves: &Curves| {
                curves.get(fan) == Some(curve) || fan == 3 && curves.main[0] == *curve
            };
            if ![saved, firmware].iter().flatten().any(same) {
                curve_edit::check(curve).map_err(|reason| format!("{name}: {reason}"))?;
            }
        }
        Ok(immediate(
            t!("Fan curves", "風扇曲線", "风扇曲线"),
            t!("previous curves", "先前的曲線", "先前的曲线"),
            t!("new curves", "新曲線", "新曲线"),
            saved.or(firmware).map(Action::Fans),
            move |control| {
                control.edit_mode(|settings| {
                    settings.fans = Some(requested.main);
                    settings.mid_fan = requested.mid;
                    settings.xgm_fan = requested.xgm.or(settings.xgm_fan);
                });
                control.write_fans()?;
                Ok(custom_proof(settings.apply_fans))
            },
        ))
    }

    /// `SavePower` 加 `AutoPower`：记下数值；打开了套用才写入。
    fn cpu_power_limit(&self, requested: (i32, i32)) -> Result<Proposal, String> {
        let firmware = self.firmware().ok_or_else(no_firmware)?;
        let ranges = [firmware.total_range, firmware.second_range()];
        for (watts, (minimum, maximum)) in [requested.0, requested.1].into_iter().zip(ranges) {
            if !(minimum..=maximum).contains(&watts) {
                return Err(range_error(minimum, maximum));
            }
        }
        let settings = self.settings();
        if settings.power == Some(requested) {
            return Err(String::new());
        }
        let name = |(sustained, slow)| format!("{sustained} W / {slow} W");
        Ok(immediate(
            t!("CPU power limit", "CPU 功耗上限", "CPU 功耗上限"),
            settings
                .power
                .map_or_else(|| t!("mode default", "模式預設", "模式默认"), name),
            name(requested),
            settings
                .power
                .map(|(sustained, slow)| Action::PowerLimit(sustained, slow)),
            move |control| {
                control.edit_mode(|settings| {
                    control.push_hidden_fast(settings, requested.0, requested.1);
                    settings.power = Some(requested);
                });
                control.ask_for_smu();
                control.write_power()?;
                Ok(if settings.apply_power && control.smu_power() {
                    t!("Accepted by the CPU", "CPU 已接受", "CPU 已接受")
                } else {
                    custom_proof(settings.apply_power)
                })
            },
        ))
    }

    /// 没有设过时滑杆的位置：显卡功耗和迟滞是固件现在的值，fPPT 是另外两个值中较大的，
    /// 其余是范围的上限。`stored` 是固件现在的值。
    pub fn extra_value(&self, extra: Extra, stored: Option<i32>) -> i32 {
        let settings = self.settings();
        let (low, high) = self
            .firmware()
            .and_then(|found| found.extra(extra))
            .unwrap_or_default();
        let saved = settings.extras[extra as usize];
        let value = match extra {
            Extra::FastPower => {
                let (total, slow) = settings.power.unwrap_or_else(|| self.default_power());
                total.max(slow).max(saved.unwrap_or(0))
            }
            Extra::GpuPower => saved.or(stored.filter(|now| *now >= 0)).unwrap_or(high),
            // `InitHysteresis`：固件给 0 时用中间档。
            Extra::HysteresisUp | Extra::HysteresisDown => {
                saved.or(stored.filter(|now| *now > 0)).unwrap_or(3)
            }
            _ => saved.unwrap_or(high),
        };
        value.clamp(low, high)
    }

    fn read_extra(&self, extra: Extra) -> Option<i32> {
        match extra {
            Extra::GpuPower => self.read_scalar(DeviceId::GPU_POWER),
            Extra::HysteresisUp | Extra::HysteresisDown => {
                let bytes = open_read_only().ok()?.read_dsts(DeviceId::FAN_HYSTERESIS);
                let (up, down) = dsts_fan_hysteresis(&bytes.ok()?).ok()??;
                Some(if extra == Extra::HysteresisUp {
                    up
                } else {
                    down
                })
            }
            _ => None,
        }
    }

    /// 松开滑杆：记在当前模式里，再写该写的部分。
    fn extra(&self, extra: Extra, requested: i32) -> Result<Proposal, String> {
        let firmware = self.firmware().ok_or_else(no_firmware)?;
        let (low, high) = firmware.extra(extra).ok_or_else(not_reported)?;
        if !(low..=high).contains(&requested) {
            return Err(range_error(low, high));
        }
        let current = |extra| self.extra_value(extra, self.read_extra(extra));
        let previous = current(extra);
        if self.settings().extras[extra as usize] == Some(requested) {
            return Err(String::new());
        }
        // 两个迟滞一起保存和写入。
        let other = match extra {
            Extra::HysteresisUp => Some(Extra::HysteresisDown),
            Extra::HysteresisDown => Some(Extra::HysteresisUp),
            _ => None,
        }
        .map(|other| (other, current(other)));
        let name = move |value| extra_text(extra, value);
        Ok(immediate(
            extra_name(extra),
            name(previous),
            name(requested),
            Some(Action::Extra(extra, previous)),
            move |control| {
                control.edit_mode(|settings| {
                    settings.extras[extra as usize] = Some(requested);
                    if let Some((other, value)) = other {
                        settings.extras[other as usize] = Some(value);
                    }
                    // `TrackFast_Scroll`：另外两个值不高于 fPPT。
                    if let (Extra::FastPower, Some((total, slow))) = (extra, settings.power) {
                        settings.power = Some((total.min(requested), slow.min(requested)));
                    }
                });
                let applied = control.settings().apply_power;
                // 这几个滑杆都是 `TrackPower_MouseUp`。
                if extra == Extra::FastPower || Extra::CROSS.contains(&extra) {
                    control.ask_for_smu();
                }
                if extra.is_hysteresis() {
                    control.write_hysteresis()?;
                } else if extra == Extra::FastPower {
                    control.write_power()?;
                    return Ok(custom_proof(applied));
                } else if Extra::GPU.contains(&extra) {
                    control.write_extras(&Extra::GPU)?;
                } else {
                    if applied {
                        control.write_extras(&Extra::CROSS)?;
                    }
                    return Ok(custom_proof(applied));
                }
                Ok(accepted_proof())
            },
        ))
    }

    /// `IsClampFanDots`。
    pub fn clamps_fans(&self) -> bool {
        self.option("fan_clamp") != Some(0)
    }

    /// 固件在切换模式后载入的默认曲线，已经修正。
    fn firmware_fan_curves(&self, base: i32) -> Option<Curves> {
        let curves = crate::snapshot::firmware_curves(&open_read_only().ok()?, base as u32)?;
        Some(curves.normalized(base, self.clamps_fans()))
    }

    fn factory_proposal(&self) -> Proposal {
        let base = self.base();
        immediate(
            t!("Factory defaults", "恢復預設值", "恢复默认值"),
            self.mode_name(self.mode()),
            t!("firmware default", "韌體預設", "固件默认"),
            None,
            move |control| {
                control.factory_defaults(control.firmware_fan_curves(base))?;
                Ok(accepted_proof())
            },
        )
    }

    /// `ComboPowerMode_Changed`：与该模式的默认值不同才记住。
    fn windows_power_mode(&self, requested: PowerMode) -> Result<Proposal, String> {
        let current = read_power_mode()?;
        differs(&current, &requested)?;
        let name = |mode| match mode {
            PowerMode::Efficiency => t!("best power efficiency", "最佳電源效率", "最佳能效"),
            PowerMode::Balanced => t!("balanced", "平衡", "平衡"),
            PowerMode::Performance => t!("best performance", "最佳效能", "最佳性能"),
            PowerMode::HighPerformancePlan => {
                t!("high performance plan", "高效能計畫", "高性能计划")
            }
            PowerMode::Other => t!("other", "其他", "其他"),
        };
        Ok(immediate(
            t!("Windows power mode", "Windows 電源模式", "Windows 电源模式"),
            name(current),
            name(requested),
            Some(Action::PowerMode(current)),
            move |control| {
                switch_power_mode(requested, control.power_plan())?;
                let custom = requested != PowerMode::default_for(control.base());
                control.edit_mode(|settings| {
                    settings.power_mode = custom.then_some(requested.index());
                });
                Ok(windows_proof())
            },
        ))
    }

    /// 失败时写回旧值；写不回就锁定后续写入。
    pub(crate) fn restore_on_error<T>(
        &self,
        result: Result<T, String>,
        restore: impl FnOnce() -> Result<(), String>,
    ) -> Result<T, String> {
        result.map_err(|reason| match restore() {
            Ok(()) => t!(
                "{reason} The previous value was written back.",
                "{reason}已寫回先前的值。",
                "{reason}已写回先前的值。"
            ),
            Err(error) => self.write_error(&WriteError::RollbackFailed(error)),
        })
    }

    /// 上次写入的降压是否还在生效，或者曾让电脑意外停止。
    pub(crate) fn undervolt_past(&self) -> Option<Past> {
        let (_, applied) = journal::undervolt_record()?;
        let (booted, shut_down) = boot_times();
        Some(past(applied, booted, shut_down))
    }

    pub(crate) fn nvidia_clocks(&self) -> Result<NvidiaClocks, String> {
        self.clocks().ok_or_else(|| {
            t!(
                "No NVIDIA laptop GPU was found.",
                "找不到 NVIDIA 筆電顯示卡。",
                "找不到 NVIDIA 笔记本显卡。"
            )
        })
    }

    /// `trackGPU_Scroll` 加 `SetGPUClocks`：记在当前模式里，再写入驱动。
    fn clock_offsets(&self, requested: (i32, i32)) -> Result<Proposal, String> {
        let bounds = clock_bounds();
        if !(bounds.min_core..=bounds.max_core).contains(&requested.0) {
            return Err(range_error(bounds.min_core, bounds.max_core));
        }
        if !(bounds.min_memory..=bounds.max_memory).contains(&requested.1) {
            return Err(range_error(bounds.min_memory, bounds.max_memory));
        }
        let current = self.settings().clocks;
        differs(&current, &Some(requested))?;
        self.nvidia_clocks()?;
        let current = current.unwrap_or_default();
        let name = |(core, memory): (i32, i32)| format!("{core:+} / {memory:+} MHz");
        Ok(immediate(
            t!("GPU clock offset", "GPU 時脈偏移", "GPU 频率偏移"),
            name(current),
            name(requested),
            Some(Action::ClockOffsets(current.0, current.1)),
            move |control| {
                control.edit_mode(|settings| settings.clocks = Some(requested));
                control.write_clocks(&control.settings(), true)?;
                Ok(driver_proof())
            },
        ))
    }

    fn clock_limit(&self, requested: i32) -> Result<Proposal, String> {
        let minimum = clock_bounds().min_clock;
        if requested != 0 && !(minimum..MAX_CLOCK_MHZ).contains(&requested) {
            return Err(range_error(minimum, MAX_CLOCK_MHZ - 1));
        }
        let current = self.settings().clock_limit;
        differs(&current, &Some(requested))?;
        self.nvidia_clocks()?;
        let current = current.unwrap_or(0);
        let name = |limit: i32| {
            if limit == 0 {
                t!("no limit", "不限制", "不限制")
            } else {
                format!("{limit} MHz")
            }
        };
        Ok(immediate(
            t!("GPU clock limit", "GPU 時脈上限", "GPU 频率上限"),
            name(current),
            name(requested),
            Some(Action::ClockLimit(current)),
            move |control| {
                control.edit_mode(|settings| settings.clock_limit = Some(requested));
                control.write_clocks(&control.settings(), true)?;
                Ok(driver_proof())
            },
        ))
    }

    pub fn has_clocks(&self) -> bool {
        self.nvidia.load(Ordering::Acquire)
    }

    /// `IsUsedGPU`。
    pub fn gpu_in_use(&self) -> bool {
        if self.has_clocks() {
            return self.clocks().is_some_and(|clocks| clocks.in_use());
        }
        self.gpu_found() && crate::amd_gpu::in_use()
    }

    /// `AutoGPUMode`：要不要切换，以及切到 0 Standard 还是 1 Eco。
    pub fn gpu_auto_target(&self, usbc_eco: bool) -> (bool, i32) {
        self.gpu_target(
            if on_ac_power() == Some(true) && !(usbc_eco && self.on_usbc_charger()) {
                0
            } else {
                1
            },
        )
    }

    /// `AutoGPUMode` 里自动和强制两种情况共同的条件。
    pub fn gpu_target(&self, target: i32) -> (bool, i32) {
        if self.gpu.suspended.load(Ordering::Acquire) {
            crate::journal::write("GPU mode not switched: the laptop is going to sleep");
            return (false, target);
        }
        let vivo = self.model.is_vivo_zen_pro();
        let eco = self.read_scalar(gpu_eco_device(vivo));
        // MUX 直连独显时不切换。
        // 接着 XG Mobile 时不自动切到节能。
        let kept = target == 1 && self.xgm_state().is_some();
        (
            !self.gpu_direct() && eco == Some(1 - target) && !kept,
            target,
        )
    }

    /// `AutoKeyboard`：探测键盘，再写亮灯时机、当前电源的亮度和灯效。
    pub fn write_keyboard(&self) -> Result<(), String> {
        self.gate()?;
        self.init_light();
        if self.is("skip_aura") {
            self.known().keyboard = true;
            return Ok(());
        }
        // 与源码一样，前一步不成功也继续：有的机型没有亮灯时机，灯效仍然能写。
        let power = self.send_power(self.light_power());
        let level = self.light_level(None);
        self.light_effect().and(power).and(level)?;
        self.known().keyboard = true;
        Ok(())
    }

    /// 临时改亮度，不改记住的值；None 为恢复记住的亮度。
    pub fn light_level(&self, level: Option<i32>) -> Result<(), String> {
        self.gate()?;
        self.send_level(level.unwrap_or(self.keyboard().0))
    }

    /// `ApplyAura`。
    pub fn light_effect(&self) -> Result<(), String> {
        self.gate()?;
        self.send_look(self.look())
    }

    /// `InitVisual`：恢复用户选过的画面模式。
    pub fn write_visual(&self) -> Result<(), String> {
        // 源码在这两种情况下不初始化画面设置。
        if self.is("hide_visual") || visual::gamuts(&self.model).is_empty() {
            return Ok(());
        }
        self.gate()?;
        let (mode, temperature) = self.visual();
        let modes = visual::modes(&self.model);
        let (Some(mode), Some(temperature)) = (
            modes.get(mode).copied(),
            visual::TEMPERATURES.get(temperature),
        ) else {
            return Ok(());
        };
        self.set_visual(mode, *temperature, true)
    }

    /// `ReadPowerSource`：接着电源但不是圆口充电器。读不到时当作圆口。
    pub fn on_usbc_charger(&self) -> bool {
        const BARREL: i32 = 1;
        self.read_scalar(DeviceId::CHARGER_MODE)
            .is_some_and(|mode| mode > 0 && mode & BARREL == 0)
    }

    pub(crate) fn read_scalar(&self, device: DeviceId) -> Option<i32> {
        let bytes = open_read_only().ok()?.read_dsts(device).ok()?;
        dsts_device_value(&bytes).ok()
    }

    /// 睡眠和开关机时的灯光当场看不到，只能确认键盘收到了设置。
    fn keyboard_power(&self, requested: i32) -> Result<Proposal, String> {
        if !(0..=POWER_ALL).contains(&requested) {
            return Err(range_error(0, POWER_ALL));
        }
        let previous = self.light_power();
        differs(&previous, &requested)?;
        // 界面上改的是哪个灯区。
        let shown = |states: i32| {
            let zone = (0..4).find(|zone| (previous ^ requested) >> (zone * 3) & 7 != 0);
            match zone {
                Some(zone) => light_name(KeyboardLight::Power(states >> (zone * 3) & 7)),
                None => on_off(states & (previous ^ requested) != 0),
            }
        };
        Ok(immediate(
            t!("Keyboard light is on", "鍵盤亮燈時機", "键盘亮灯时机"),
            shown(previous),
            shown(requested),
            Some(Action::Keyboard(KeyboardLight::Power(previous))),
            move |control| {
                control.send_power(requested)?;
                control.remember(|memory| {
                    memory.key_power = Some(requested & 7);
                    if requested >> 3 != previous >> 3 {
                        memory.key_zones = Some(requested >> 3);
                    }
                });
                // 旧款 Strix 改了亮灯时机后要重发灯效。
                if control
                    .aura
                    .detection()
                    .is_some_and(|found| found.old_strix)
                {
                    control.light_effect()?;
                }
                Ok(sent_proof())
            },
        ))
    }

    pub fn take_fan_max(&self) -> Option<[i32; 3]> {
        self.known().fan_max.take()
    }

    /// `FanSensorControl`：极速模式加全速曲线，测完写回原来的设置。
    fn calibrate_fans(&self) -> Result<Proposal, String> {
        let saved = self.firmware_settings(&self.settings());
        let authority = self.accepted_authority()?;
        let mode = self.mode_name(self.mode());
        Ok(Proposal {
            what: t!("Fan top speed", "風扇最高轉速", "风扇最高转速"),
            before: t!("not measured", "未測量", "未测量"),
            after: t!("measured", "已測量", "已测量"),
            title: t!(
                "Measure the fans' top speed",
                "測量風扇最高轉速",
                "测量风扇最高转速"
            ),
            body: t!(
                "Both fans run at full speed for up to two minutes. It is loud.",
                "兩個風扇會全速運轉，最長兩分鐘，聲音很大。",
                "两个风扇会全速运转，最长两分钟，声音很大。"
            ),
            detail: t!(
                "{mode}, your fan curves and your CPU power limit are written back afterwards. The result only changes the speed scale of the curves.",
                "測完會寫回{mode}模式、你的風扇曲線和 CPU 功耗上限。結果只影響曲線圖的轉速刻度。",
                "测完会写回{mode}、你的风扇曲线和 CPU 功耗上限。结果只影响曲线图的转速刻度。"
            ),
            undo: None,
            run: Box::new(move |control| {
                control.wait_for_mode();
                let measured = Self::coordinator(authority)?
                    .measure_fan_maximum(&saved, &mut || {
                        std::thread::sleep(FAN_MAXIMUM_POLL);
                    })
                    .map_err(|error| control.write_error(&error))?;
                control.known().fan_max = Some(measured);
                // `FinishCalibration`：只列出测到的风扇。
                let fans = ["CPU", "GPU", "Mid"].into_iter().zip(measured);
                let fans: Vec<_> = fans
                    .filter(|(_, top)| *top > 0)
                    .map(|(name, top)| format!("{name} {} RPM", top * 100))
                    .collect();
                Ok(fans.join(&t!(", ", "，", "，")))
            }),
        })
    }

    fn asus_services(&self, run: bool) -> Result<Proposal, String> {
        if !self.administrator {
            elevate::ask(elevate::SERVICES);
            return Err(String::new());
        }
        let (installed, running) = services::asus_count();
        differs(&running, &if run { installed } else { 0 })?;
        let state = |run| {
            if run {
                t!("running", "執行中", "运行中")
            } else {
                t!("stopped", "已停止", "已停止")
            }
        };
        let mut proposal = setting(
            t!("ASUS services", "ASUS 服務", "ASUS 服务"),
            format!("{running}/{installed}"),
            state(run),
            Action::AsusServices(!run),
            windows_proof(),
            move || services::set_asus(run).map_err(SettingError::Failed),
        );
        proposal.detail = if run {
            t!(
                "They also start with Windows again.",
                "之後也會隨 Windows 啟動。",
                "之后也会随 Windows 启动。"
            )
        } else {
            t!(
                "They are also kept from starting with Windows. Armoury Crate and MyASUS stop working.",
                "之後不再隨 Windows 啟動。Armoury Crate 和 MyASUS 會無法使用。",
                "之后不再随 Windows 启动。Armoury Crate 和 MyASUS 会无法使用。"
            )
        };
        Ok(proposal)
    }

    fn keyboard_light(&self, requested: KeyboardLight) -> Result<Proposal, String> {
        let look = self.look();
        let level = self.keyboard().0;
        let previous = match requested {
            KeyboardLight::Power(states) => return self.keyboard_power(states),
            KeyboardLight::Level(value @ 0..=3) => {
                let previous = KeyboardLight::Level(level);
                return Ok(light_change(previous, requested, move |control| {
                    control.restore_on_error(control.send_level(value), || {
                        control.send_level(level)
                    })?;
                    control.remember(|memory| memory.key_level[power_source()] = Some(value));
                    Ok(())
                }));
            }
            KeyboardLight::Mode(mode) if self.light_modes().contains(&mode) => {
                KeyboardLight::Mode(look.mode)
            }
            KeyboardLight::Speed(0..=2) => KeyboardLight::Speed(look.speed),
            KeyboardLight::Color(slot @ 0..=2, 0..=0xff_ffff) => {
                KeyboardLight::Color(slot, look.colors[slot])
            }
            KeyboardLight::Rear(mode) if self.model.is_z13() && REAR_MODES.contains(&mode) => {
                KeyboardLight::Rear(look.rear)
            }
            _ => return Err(not_reported()),
        };
        let name = |light| match light {
            KeyboardLight::Mode(mode) => light_mode_name(self.shown_light_mode(mode)),
            light => light_name(light),
        };
        let (before, after) = (name(previous), name(requested));
        let mut proposal = light_change(previous, requested, move |control| {
            control.restore_on_error(control.send_look(look.with(requested)), || {
                control.send_look(look)
            })?;
            control.remember(|memory| match requested {
                KeyboardLight::Mode(mode) => memory.key_mode = Some(mode),
                KeyboardLight::Speed(speed) => memory.key_speed = Some(speed),
                KeyboardLight::Color(slot, color) => memory.key_colors[slot] = Some(color),
                KeyboardLight::Rear(mode) => memory.rear_mode = Some(mode),
                KeyboardLight::Level(_) | KeyboardLight::Power(_) => {}
            });
            Ok(())
        });
        (proposal.before, proposal.after) = (before, after);
        Ok(proposal)
    }

    /// AsusSplendid.exe 只报告是否接受命令，同样由用户目视确认。
    fn visual_mode(&self, mode: usize, temperature: usize) -> Result<Proposal, String> {
        let modes = visual::modes(&self.model);
        if mode >= modes.len() || temperature >= visual::TEMPERATURES.len() {
            return Err(range_error(0, modes.len() as i32 - 1));
        }
        let previous = self.visual();
        differs(&previous, &(mode, temperature))?;
        let value = move |(mode, temperature): (usize, usize)| {
            let mode = modes.get(mode).copied().unwrap_or(modes[0]);
            let temperature = visual::TEMPERATURES.get(temperature);
            (mode, temperature.copied().unwrap_or(50))
        };
        let name = |setting| {
            let (mode, temperature) = value(setting);
            format!("{} {temperature}", visual::name(mode))
        };
        let (before, after) = (name(previous), name((mode, temperature)));
        let (old, new) = (value(previous), value((mode, temperature)));
        Ok(Proposal {
            what: t!("Screen colours", "螢幕色彩", "屏幕色彩"),
            title: String::new(),
            body: String::new(),
            detail: String::new(),
            before,
            after,
            undo: Some(Action::Visual(previous.0, previous.1)),
            run: Box::new(move |control| {
                // 源码没有单色配置时先要求管理员权限，再执行。
                if control.visual_needs_admin(new.0, new.1) {
                    // 先记下来，重新启动后就会套用。
                    control.remember(|memory| memory.visual = Some((mode, temperature)));
                    if elevate::run_as_admin(elevate::PLAIN) {
                        return Ok(sent_proof());
                    }
                    control.remember(|memory| memory.visual = Some(previous));
                }
                control.restore_on_error(control.set_visual(new.0, new.1, false), || {
                    control.set_visual(old.0, old.1, false)
                })?;
                control.remember(|memory| memory.visual = Some((mode, temperature)));
                Ok(sent_proof())
            }),
        })
    }

    fn run_on_startup(&self, requested: bool) -> Result<Proposal, String> {
        let current = startup::scheduled()?;
        differs(&current, &requested)?;
        let administrator = self.administrator;
        // 任务改不了时，源码以管理员身份重开自己，由用户再点一次。
        let needs_administrator = move |error| {
            if !administrator {
                elevate::ask(elevate::PLAIN);
            }
            error
        };
        Ok(setting(
            t!("Run on startup", "開機時執行", "开机时运行"),
            on_off(current),
            on_off(requested),
            Action::Startup(current),
            windows_proof(),
            move || {
                startup::set(requested, administrator)
                    .map(drop)
                    .map_err(needs_administrator)
            },
        ))
    }
}

pub(crate) fn immediate(
    what: String,
    before: String,
    after: String,
    undo: Option<Action>,
    run: impl FnOnce(&Control) -> Result<String, String> + Send + 'static,
) -> Proposal {
    Proposal {
        what,
        before,
        after,
        title: String::new(),
        body: String::new(),
        detail: String::new(),
        undo,
        run: Box::new(run),
    }
}

/// `ButtonApplyAdvanced_Click`。
fn apply_tuning() -> Proposal {
    immediate(
        t!("CPU tuning", "CPU 調校", "CPU 调校"),
        t!("previous values", "先前的值", "先前的值"),
        t!("selected values", "選好的值", "选好的值"),
        None,
        |control| {
            control.write_tuning()?;
            Ok(tuning_proof(control))
        },
    )
}

/// `CheckApplyUV_Click`。
fn auto_tuning(enabled: bool) -> Proposal {
    immediate(
        t!(
            "Automatic CPU tuning",
            "自動套用 CPU 調校",
            "自动套用 CPU 调校"
        ),
        on_off(!enabled),
        on_off(enabled),
        Some(Action::AutoTuning(!enabled)),
        move |control| {
            control.edit_mode(|settings| settings.apply_tuning = enabled);
            control.auto_tuning()?;
            Ok(tuning_proof(control))
        },
    )
}

fn tuning_proof(control: &Control) -> String {
    let known = *control.known();
    let (steps, limit) = (known.undervolt, known.temperature_limit);
    t!(
        "Undervolt {steps}, limit {limit} °C",
        "降壓 {steps}，上限 {limit} °C",
        "降压 {steps}，上限 {limit} °C"
    )
}

/// `ToggleBatteryLimitFull`：这一次充到 100%，用户的上限不变。
fn charge_full(enabled: bool) -> Proposal {
    immediate(
        t!("Charge to 100% once", "這次充到 100%", "这次充到 100%"),
        on_off(!enabled),
        on_off(enabled),
        Some(Action::ChargeFull(!enabled)),
        move |control| {
            control.remember(|memory| memory.charge_full = enabled);
            control.write_charge()?;
            Ok(accepted_proof())
        },
    )
}

/// 没有打开套用时只记下数值。
fn custom_proof(applied: bool) -> String {
    if applied {
        accepted_proof()
    } else {
        t!(
            "Saved; not applied while Apply is off",
            "已儲存；未勾選套用時不寫入",
            "已保存；未勾选套用时不写入"
        )
    }
}

/// 键盘灯和屏幕色彩读不回来。
pub(crate) fn sent_proof() -> String {
    t!(
        "Sent; the device cannot report it",
        "已送出，裝置無法回報結果",
        "已发送，设备无法报告结果"
    )
}

pub fn no_firmware() -> String {
    t!(
        "Only reading works here, because the ASUS System Control Interface driver was not found.",
        "找不到 ASUS System Control Interface 驅動，因此只能讀取。",
        "找不到 ASUS System Control Interface 驱动，因此只能读取。"
    )
}

pub(crate) fn accepted_proof() -> String {
    t!("Accepted by the firmware", "韌體已接受", "固件已接受")
}

/// 能直接读回的设置：写入、读回，不符则写回原值。
fn setting(
    what: String,
    before: String,
    after: String,
    undo: Action,
    proof: String,
    write: impl FnOnce() -> Result<(), SettingError> + Send + 'static,
) -> Proposal {
    Proposal {
        title: t!(
            "{what}: from {before} to {after}",
            "{what}由{before}改為{after}",
            "{what}由{before}改为{after}"
        ),
        body: t!(
            "The value is read back right after the write.",
            "寫入後立即讀回核對。",
            "写入后立即读回核对。"
        ),
        detail: exact_detail(&before),
        what,
        before,
        after,
        undo: Some(undo),
        run: Box::new(move |control| {
            if let Some(reason) = foreign_writer_block() {
                return Err(reason);
            }
            write().map_err(|error| control.setting_error(error))?;
            Ok(proof)
        }),
    }
}

fn plan_setting(plan: PlanSetting, requested: (u32, u32)) -> Result<Proposal, String> {
    let current = read_plan_setting(plan)?;
    differs(&current, &requested)?;
    let what = match plan {
        PlanSetting::Boost => t!("CPU boost", "CPU 睿頻", "CPU 睿频"),
        PlanSetting::PcieLinkState => {
            t!("PCIe power saving", "PCIe 省電", "PCIe 省电")
        }
        PlanSetting::StandbyNetwork => {
            t!("Network in standby", "待機時連網", "待机时联网")
        }
        PlanSetting::LidAction => t!("Closing the lid", "闔上螢幕", "合上屏幕"),
        PlanSetting::HibernateAfter => {
            t!("Hibernate on battery", "電池下休眠", "电池下休眠")
        }
    };
    let value = |value: u32| match (plan, value) {
        (PlanSetting::HibernateAfter, 0) => t!("never", "從不", "从不"),
        (PlanSetting::HibernateAfter, seconds) => {
            let minutes = seconds / 60;
            t!(
                "after {minutes} min",
                "{minutes} 分鐘後",
                "{minutes} 分钟后"
            )
        }
        (PlanSetting::LidAction, 0) => t!("does nothing", "不動作", "不动作"),
        (PlanSetting::LidAction, 1) => t!("sleeps", "睡眠", "睡眠"),
        (PlanSetting::LidAction, 2) => t!("hibernates", "休眠", "休眠"),
        (PlanSetting::LidAction, 3) => t!("shuts down", "關機", "关机"),
        (PlanSetting::Boost, 2) => t!("aggressive", "積極", "积极"),
        (PlanSetting::PcieLinkState, 1) => t!("moderate", "中等", "中等"),
        (PlanSetting::PcieLinkState, 2) => t!("maximum", "最大", "最大"),
        (PlanSetting::StandbyNetwork, 2) => {
            t!("managed by Windows", "由 Windows 管理", "由 Windows 管理")
        }
        (_, 0) => on_off(false),
        (_, 1) => on_off(true),
        (_, other) => other.to_string(),
    };
    let name = |(ac, dc): (u32, u32)| match plan {
        PlanSetting::HibernateAfter => value(dc),
        PlanSetting::PcieLinkState | PlanSetting::LidAction => value(ac),
        _ if ac == dc => value(ac),
        _ => {
            let (ac, dc) = (value(ac), value(dc));
            t!(
                "{ac} plugged in, {dc} on battery",
                "接電源{ac}，電池{dc}",
                "接电源{ac}，电池{dc}"
            )
        }
    };
    Ok(setting(
        what,
        name(current),
        name(requested),
        Action::Plan(plan, current),
        windows_proof(),
        move || set_plan_setting(plan, requested).map(drop),
    ))
}

fn refresh_rate(requested: u32) -> Result<Proposal, String> {
    let (current, _) = read_refresh_rates().ok_or_else(|| {
        t!(
            "The built-in screen is off or its refresh rate is unreadable.",
            "內建螢幕已關閉，或讀不到更新率。",
            "内置屏幕已关闭，或读不到刷新率。"
        )
    })?;
    differs(&current, &requested)?;
    Ok(setting(
        t!("Screen refresh rate", "螢幕更新率", "屏幕刷新率"),
        format!("{current} Hz"),
        format!("{requested} Hz"),
        Action::Refresh(current),
        windows_proof(),
        move || set_refresh_rate(requested).map(drop),
    ))
}

/// 已经是这个值时与源码一样什么也不做；空文字表示不用提示。
pub(crate) fn differs<T: PartialEq>(current: &T, requested: &T) -> Result<(), String> {
    if current == requested {
        return Err(String::new());
    }
    Ok(())
}

fn range_error(minimum: i32, maximum: i32) -> String {
    t!(
        "Enter a value from {minimum} to {maximum}.",
        "請輸入 {minimum} 至 {maximum} 之間的值。",
        "请输入 {minimum} 至 {maximum} 之间的值。"
    )
}

fn exact_detail(before: &str) -> String {
    t!(
        "If the readback differs, {before} is restored.",
        "讀回不符時恢復為{before}。",
        "读回不符时恢复为{before}。"
    )
}

fn firmware_proof() -> String {
    t!(
        "Read back from the firmware",
        "已由韌體讀回",
        "已由固件读回"
    )
}

fn driver_proof() -> String {
    t!(
        "Accepted by the NVIDIA driver",
        "NVIDIA 驅動已接受",
        "NVIDIA 驱动已接受"
    )
}

pub(crate) fn windows_proof() -> String {
    t!(
        "Read back from Windows",
        "已由 Windows 讀回",
        "已由 Windows 读回"
    )
}

/// `DeviceSet` 写日志时的结果。
fn devs_status(result: i32) -> String {
    if result == 1 {
        "OK".to_owned()
    } else {
        result.to_string()
    }
}

/// `DeviceSetWmi`：ACPI 驱动打不开时经 WMI 写一次充电上限，失败只记日志。
fn write_charge_wmi(limit: i32) -> bool {
    match set_battery_charge_limit_wmi(limit) {
        Ok(result) => {
            journal::write(&format!("WMI DEVS = {limit} : {}", devs_status(result)));
            result == 1
        }
        Err(error) => {
            journal::write(&format!("WMI DEVS: {error}"));
            false
        }
    }
}

/// `Charge`：登录之前以 SYSTEM 身份写入充电上限，再点亮键盘，然后退出。
pub fn apply_at_boot(model: ModelIdentity, memory: Memory) -> Result<(), String> {
    let control = Control::new(
        model,
        Memory {
            charge_full: false,
            ..memory
        },
    );
    if control.model.is_z13() && foreign_writer_block().is_none() {
        control.wake_keyboard();
    }
    let mut result = Ok(());
    let limit = control
        .saved_charge_limit()
        .filter(|limit| *limit < BATTERY_LIMIT_MAX);
    // 与源码一样，打不开驱动就立刻改经 WMI 写。没有写成时才等驱动就绪。
    if let Some(limit) = limit
        && !(open_read_only().is_err() && write_charge_wmi(limit))
    {
        for _ in 0..BOOT_TRIES {
            result = control.write_charge();
            if result.is_ok() || control.locked() {
                break;
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    }
    // `StartupBacklight`。
    let backlight = foreign_writer_block().map_or_else(|| control.startup_backlight(), Err);
    result.and(backlight)
}

pub(crate) fn clocks_need_administrator() -> String {
    t!(
        "The NVIDIA driver accepts clock changes only from an administrator. Quit this app and start it with Run as administrator.",
        "NVIDIA 驅動只接受系統管理員變更時脈。請結束本程式，再以系統管理員身分執行。",
        "NVIDIA 驱动只接受管理员更改频率。请退出本程序，再以管理员身份运行。"
    )
}

pub(crate) fn on_off(on: bool) -> String {
    if on {
        t!("on", "開啟", "开启")
    } else {
        t!("off", "關閉", "关闭")
    }
}

/// 内置模式的名称；自定义模式见 `Control::mode_name`。
pub fn mode_name(mode: i32) -> String {
    match mode {
        0 => t!("Balanced", "效能", "平衡模式"),
        1 => t!("Turbo", "極速", "增强模式"),
        _ => t!("Silent", "靜音", "静音模式"),
    }
}

fn light_change(
    previous: KeyboardLight,
    requested: KeyboardLight,
    run: impl FnOnce(&Control) -> Result<(), String> + Send + 'static,
) -> Proposal {
    let what = match requested {
        KeyboardLight::Level(_) => t!("Keyboard brightness", "鍵盤亮度", "键盘亮度"),
        KeyboardLight::Speed(_) => t!("Keyboard animation speed", "鍵盤動畫速度", "键盘动画速度"),
        KeyboardLight::Color(2, _) | KeyboardLight::Rear(_) => {
            t!("Rear light", "背面燈光", "背面灯光")
        }
        KeyboardLight::Color(..) => t!("Keyboard colour", "鍵盤顏色", "键盘颜色"),
        _ => t!("Keyboard effect", "鍵盤燈效", "键盘灯效"),
    };
    let undo = Some(Action::Keyboard(previous));
    let (before, after) = (light_name(previous), light_name(requested));
    immediate(what, before, after, undo, move |control| {
        run(control)?;
        control.known().keyboard = true;
        Ok(sent_proof())
    })
}

/// `GetModes` 的名称。
pub fn light_mode_name(mode: i32) -> String {
    match mode {
        1 => t!("Breathe", "呼吸", "呼吸"),
        2 => t!("Color Cycle", "色彩循環", "彩色循环"),
        3 => t!("Rainbow", "彩虹", "彩虹"),
        4 => t!("Star", "星光", "星光"),
        5 => t!("Rain", "雨滴", "雨滴"),
        6 => t!("Highlight", "按鍵高亮", "按键高亮"),
        7 => t!("Laser", "雷射", "激光"),
        8 => t!("Ripple", "漣漪", "涟漪"),
        10 => t!("Strobe", "頻閃", "频闪"),
        11 => t!("Comet", "彗星", "彗星"),
        12 => t!("Flash", "閃光", "闪光"),
        20 => t!("Heatmap", "溫度顏色", "温度颜色"),
        21 => t!("GPU Mode", "顯示卡模式", "显卡模式"),
        22 => t!("Ambient", "跟隨螢幕", "跟随屏幕"),
        23 => t!("Battery", "電池電量", "电池电量"),
        24 => t!("Gradient", "漸層", "渐变"),
        25 => t!("Zone Test", "燈區測試", "灯区测试"),
        26 => t!("Audio Spectrum", "音樂頻譜", "音乐频谱"),
        27 => t!("Audio Pulse", "音樂律動", "音乐律动"),
        28 => t!("Custom", "自訂", "自定义"),
        _ => t!("Static", "恆亮", "常亮"),
    }
}

pub fn light_name(light: KeyboardLight) -> String {
    match light {
        KeyboardLight::Level(0) => on_off(false),
        KeyboardLight::Level(1) => t!("low", "低", "低"),
        KeyboardLight::Level(2) => t!("medium", "中", "中"),
        KeyboardLight::Level(_) => t!("high", "高", "高"),
        KeyboardLight::Speed(0) => t!("slow", "慢", "慢"),
        KeyboardLight::Speed(2) => t!("fast", "快", "快"),
        KeyboardLight::Speed(_) => t!("normal", "正常", "正常"),
        KeyboardLight::Power(0) => t!("never", "從不", "从不"),
        KeyboardLight::Power(states) => {
            let mut names = Vec::new();
            for (bit, name) in [
                (POWER_AWAKE, t!("awake", "使用中", "使用中")),
                (POWER_SLEEP, t!("asleep", "睡眠時", "睡眠时")),
                (
                    POWER_BOOT,
                    t!("starting and shutting down", "開關機時", "开关机时"),
                ),
            ] {
                if states & bit != 0 {
                    names.push(name);
                }
            }
            names.join(&t!(", ", "、", "、"))
        }
        KeyboardLight::Color(_, color) => format!("#{color:06X}"),
        KeyboardLight::Mode(mode) | KeyboardLight::Rear(mode) => light_mode_name(mode),
    }
}

fn foreign_writer_block() -> Option<String> {
    match running_foreign_writer() {
        Ok(None) => None,
        Ok(Some(found)) => Some(t!(
            "{found} is running and changes the same settings. Close it first.",
            "{found} 正在執行，會變更相同的設定。請先關閉它。",
            "{found} 正在运行，会更改相同的设置。请先关闭它。"
        )),
        Err(error) => Some(error.to_string()),
    }
}

/// 只有 0 和 1 两个值的端点，写前必须读到其中之一。
fn read_switch(device: DeviceId) -> Result<i32, String> {
    let backend = open_read_only().map_err(|error| error.to_string())?;
    let bytes = backend
        .read_dsts(device)
        .map_err(|error| error.to_string())?;
    match dsts_device_value(&bytes) {
        Ok(value @ (0 | 1)) => Ok(value),
        _ => Err(not_reported()),
    }
}

pub(crate) fn not_reported() -> String {
    t!(
        "The firmware does not report this setting.",
        "韌體沒有回報這項設定。",
        "固件没有报告这项设置。"
    )
}

fn extra_name(extra: Extra) -> String {
    match extra {
        Extra::GpuPower => t!("GPU power", "顯示卡功耗", "显卡功耗"),
        Extra::GpuBoost => t!("Dynamic Boost", "動態加速", "动态加速"),
        Extra::GpuTemperature => t!("GPU temperature target", "GPU 溫度目標", "GPU 温度目标"),
        Extra::CrossLoad => String::from("Cross Loading"),
        Extra::GpuToCpu => String::from("GPU to CPU"),
        Extra::CpuTemperature => t!("CPU temperature limit", "CPU 溫度上限", "CPU 温度上限"),
        Extra::FastPower => String::from("fPPT"),
        Extra::HysteresisUp | Extra::HysteresisDown => {
            t!("Fan hysteresis", "風扇遲滯", "风扇迟滞")
        }
    }
}

fn extra_text(extra: Extra, value: i32) -> String {
    match extra {
        Extra::GpuTemperature | Extra::CpuTemperature => format!("{value} °C"),
        Extra::HysteresisUp => format!("↑ {value}"),
        Extra::HysteresisDown => format!("↓ {value}"),
        // 显示的是在基础功耗之上增加的部分。
        Extra::GpuPower => format!("+{value} W"),
        _ => format!("{value} W"),
    }
}

/// G-Helper 配置中指定模式的 `fan_profile_cpu_N`、`fan_profile_gpu_N`，
/// `fan_profile_mid_N`，格式为 `1E-2D-…` 的 16 个十六进制字节。
pub fn ghelper_fan_curves(mode: i32) -> Option<Curves> {
    let parse = |key: String| -> Option<[u8; 16]> {
        let text = ghelper_value(&key)?;
        let bytes: Vec<u8> = text
            .as_str()?
            .split('-')
            .map(|part| u8::from_str_radix(part, 16).ok())
            .collect::<Option<_>>()?;
        bytes.try_into().ok()
    };
    Some(Curves {
        main: [
            parse(format!("fan_profile_cpu_{mode}"))?,
            parse(format!("fan_profile_gpu_{mode}"))?,
        ],
        mid: parse(format!("fan_profile_mid_{mode}")),
        xgm: parse(format!("fan_profile_xgm_{mode}")),
    })
}

pub fn ghelper_value(key: &str) -> Option<serde_json::Value> {
    crate::import::config()?.get(key).cloned()
}

pub fn ghelper_int(key: &str) -> Option<i32> {
    crate::import::config()?.int(key)
}

pub fn ghelper_text(key: &str) -> Option<String> {
    crate::import::config()?.text(key)
}
