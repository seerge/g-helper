//! `RyzenSmu.cs` 的 `SetAllLimits`、`SetCo*`、`SetThm` 和 `GetPowerLimits`：经 PawnIO 驱动访问 CPU 的 SMU。
//! 请求内容来自 `asus_planner::silicon`；这里只执行。
//! 只有实测过的功耗表用来读回温度上限，其他 CPU 同源码一样只看 SMU 是否接受。
//!
//! `RyzenSMU.bin` 是 PawnIO 项目的签名模块，取自固定版本 G-Helper 的 `app/Pawn/`。

use crate::snapshot::wide;
use crate::{t, tuning};
use asus_planner::silicon::pawn::{ConnectResult, ExecuteRequest, LOAD_CONTROL_CODE, load_payload};
use asus_planner::silicon::smu::{
    CommandPlan, CpuFamily, MailboxLayout, PmTableStep, PollBackoff, PollDecision, PowerLimits,
    SmuCommand, SmuStatus, cpu_family, decode_identity, decode_power_limits, identity_requests,
    mailbox_poll, plan_curve_all, plan_curve_gfx, plan_curve_per_core, plan_power_limits,
    plan_thermal_limit, pm_table_steps, poll_backoff,
};
use std::ptr::{null, null_mut};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    CloseHandle, GENERIC_READ, GENERIC_WRITE, GetLastError, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::DeviceIoControl;

static MODULE: &[u8] = include_bytes!("../assets/RyzenSMU.bin");

/// SMU 信箱同一时间只能有一个请求；定时写入和用户的写入在不同线程上。
static MAILBOX: Mutex<()> = Mutex::new(());

pub struct Smu {
    device: HANDLE,
    family: CpuFamily,
    table_version: u32,
    _turn: MutexGuard<'static, ()>,
}

pub(crate) fn connect() -> Result<HANDLE, ConnectResult> {
    let path = wide(r"\\?\GLOBALROOT\Device\PawnIO");
    let device = unsafe {
        CreateFileW(
            path.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            null(),
            OPEN_EXISTING,
            0,
            null_mut(),
        )
    };
    if device.is_null() || device == INVALID_HANDLE_VALUE {
        return Err(ConnectResult::from_open_failure(unsafe { GetLastError() }));
    }
    Ok(device)
}

/// 向 PawnIO 发一个请求；失败时为 None。
pub(crate) fn device_control(
    device: HANDLE,
    code: u32,
    input: &[u8],
    output_bytes: usize,
) -> Option<Vec<u8>> {
    let mut output = vec![0u8; output_bytes];
    let mut returned = 0;
    let ok = unsafe {
        DeviceIoControl(
            device,
            code,
            input.as_ptr().cast(),
            u32::try_from(input.len()).ok()?,
            output.as_mut_ptr().cast(),
            u32::try_from(output_bytes).ok()?,
            &mut returned,
            null_mut(),
        )
    };
    output.truncate(returned as usize);
    (ok != 0).then_some(output)
}

/// `IsPawnInstalled`：只尝试打开设备，不载入模块。
pub fn installed() -> bool {
    match connect() {
        Ok(device) => {
            unsafe { CloseHandle(device) };
            true
        }
        Err(result) => result.is_pawn_installed(),
    }
}

pub fn not_installed() -> String {
    t!(
        "The PawnIO driver is not installed.",
        "沒有安裝 PawnIO 驅動。",
        "没有安装 PawnIO 驱动。"
    )
}

pub fn needs_administrator() -> String {
    t!(
        "The PawnIO driver accepts only an administrator. Quit this app and start it with Run as administrator.",
        "PawnIO 驅動只接受系統管理員。請結束本程式，再以系統管理員身分執行。",
        "PawnIO 驱动只接受管理员。请退出本程序，再以管理员身份运行。"
    )
}

fn no_answer() -> String {
    t!(
        "The CPU did not answer through the PawnIO driver.",
        "CPU 沒有透過 PawnIO 驅動回應。",
        "CPU 没有通过 PawnIO 驱动响应。"
    )
}

impl Smu {
    pub fn open() -> Result<Self, String> {
        let turn = MAILBOX.lock().unwrap_or_else(PoisonError::into_inner);
        let device = connect().map_err(|result| match result {
            ConnectResult::NotInstalled => not_installed(),
            ConnectResult::AccessDenied => needs_administrator(),
            ConnectResult::Ok | ConnectResult::OtherError => no_answer(),
        })?;
        let mut smu = Self {
            device,
            family: CpuFamily::Unknown,
            table_version: 0,
            _turn: turn,
        };
        let module = load_payload(true, MODULE).ok_or_else(no_answer)?;
        smu.control(LOAD_CONTROL_CODE, module, 0)
            .ok_or_else(no_answer)?;
        let word = |request: &ExecuteRequest| smu.execute(request).and_then(|bytes| first(&bytes));
        let [cpu, version] = identity_requests();
        let (code, _) = decode_identity(word(&cpu), word(&version));
        let table = pm_table_steps().into_iter().find_map(|step| match step {
            PmTableStep::Resolve(request) => word(&request),
            _ => None,
        });
        smu.table_version = table.unwrap_or_default() as u32;
        smu.family = cpu_family(code);
        Ok(smu)
    }

    pub fn family(&self) -> CpuFamily {
        self.family
    }

    fn control(&self, code: u32, input: &[u8], output_bytes: usize) -> Option<Vec<u8>> {
        device_control(self.device, code, input, output_bytes)
    }

    fn execute(&self, request: &ExecuteRequest) -> Option<Vec<u8>> {
        self.control(request.control_code, &request.input, request.output_bytes)
    }

    /// `MailboxRaw`：等邮箱空闲，写参数和命令，再等结果。
    fn send(&self, plan: &CommandPlan) -> Result<(), String> {
        let first = match plan {
            CommandPlan::Unsupported => {
                return Err(t!(
                    "This CPU does not support the change.",
                    "這款 CPU 不支援這項改動。",
                    "这款 CPU 不支持这项改动。"
                ));
            }
            CommandPlan::Single(first)
            | CommandPlan::OnFailure { first, .. }
            | CommandPlan::KeepFirstStatus { first, .. } => first,
        };
        let status = self.run(*first)?;
        let mut last = status;
        for command in plan.next_after_first(status) {
            last = self.run(*command)?;
        }
        let status = plan.status(status, last);
        if status == SmuStatus::OK {
            return Ok(());
        }
        let code = status.0;
        Err(t!(
            "The CPU refused the change (code {code:02X}).",
            "CPU 拒絕了這項改動（代碼 {code:02X}）。",
            "CPU 拒绝了这项改动（代码 {code:02X}）。"
        ))
    }

    fn run(&self, command: SmuCommand) -> Result<SmuStatus, String> {
        let layout = MailboxLayout::for_command(self.family, command).ok_or_else(no_answer)?;
        let wait = |before_command| {
            let started = Instant::now();
            for spins in 1.. {
                let read = self
                    .execute(&layout.status_request())
                    .and_then(|bytes| first(&bytes))
                    .map(|word| word as u32);
                let elapsed = started.elapsed().as_millis() as u64;
                match mailbox_poll(elapsed, read, before_command) {
                    PollDecision::Ready(status) | PollDecision::Stop(status) => return status,
                    PollDecision::Continue => {}
                }
                match poll_backoff(spins) {
                    PollBackoff::Immediate => {}
                    PollBackoff::Yield => std::thread::yield_now(),
                    PollBackoff::DelayMs(ms) => std::thread::sleep(Duration::from_millis(ms)),
                }
            }
            SmuStatus::FAILED
        };
        let mut status = wait(true);
        if status == SmuStatus::OK {
            for write in layout.writes() {
                self.execute(&write).ok_or_else(no_answer)?;
            }
            status = wait(false);
        }
        Ok(status)
    }

    fn table(&self) -> Result<Vec<u8>, String> {
        for step in pm_table_steps() {
            match step {
                PmTableStep::Resolve(_) => {}
                PmTableStep::Update {
                    request,
                    require_success,
                } => {
                    if self.execute(&request).is_none() && require_success {
                        return Err(no_answer());
                    }
                }
                PmTableStep::DelayMs(ms) => std::thread::sleep(Duration::from_millis(ms)),
                PmTableStep::Read(request) => return self.execute(&request).ok_or_else(no_answer),
            }
        }
        Err(no_answer())
    }

    /// 没有实测过功耗表布局的 CPU 为 None。
    pub fn temperature_limit(&self) -> Result<Option<i32>, String> {
        if self.table_version != tuning::TABLE_VERSION {
            return Ok(None);
        }
        self.power_limits()
            .map(|limits| Some(limits.tctl_c.round() as i32))
    }

    /// `GetPowerLimits`。
    pub fn power_limits(&self) -> Result<PowerLimits, String> {
        decode_power_limits(self.table_version, &self.table()?).ok_or_else(no_answer)
    }

    /// `SetAllLimits`，次序为 STAPM、fast、slow（瓦）。三项都写，返回第一个错误。
    pub fn set_power_limits(&self, [stapm, fast, slow]: [i32; 3]) -> Result<(), String> {
        let mut result = Ok(());
        for plan in plan_power_limits(self.family, stapm, fast, slow) {
            let sent = self.send(&plan);
            result = result.and(sent);
        }
        result
    }

    pub fn set_temperature_limit(&self, celsius: i32) -> Result<(), String> {
        self.send(&plan_thermal_limit(self.family, celsius))
    }

    pub fn set_undervolt(&self, steps: i32) -> Result<(), String> {
        self.send(&plan_curve_all(self.family, steps))
    }

    pub fn set_core_undervolt(&self, core: i32, steps: i32) -> Result<(), String> {
        self.send(&plan_curve_per_core(self.family, core, steps))
    }

    pub fn set_igpu_undervolt(&self, steps: i32) -> Result<(), String> {
        self.send(&plan_curve_gfx(self.family, steps))
    }
}

impl Drop for Smu {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.device) };
    }
}

fn first(bytes: &[u8]) -> Option<u64> {
    Some(u64::from_le_bytes(bytes.get(..8)?.try_into().ok()?))
}
