//! `Pawn/IntelMsr.cs`：经 PawnIO 读 Intel CPU 的 RAPL 计数，算出整颗 CPU 的功耗。只读。
//!
//! `IntelMSR.bin` 是 PawnIO 项目的签名模块，取自固定版本 G-Helper 的 `app/Pawn/`。
//! 没有安装 PawnIO，或不是以管理员身份执行时打不开，读数留空。

use crate::smu::{connect, device_control};
use asus_planner::hardware_control::cpu_power::{IntelMsrPort, MsrException};
use asus_planner::silicon::intel::{
    MSR_PKG_ENERGY_STATUS, MSR_RAPL_POWER_UNIT, PackagePower, read_msr_request,
};
use asus_planner::silicon::pawn::{LOAD_CONTROL_CODE, load_payload};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::SystemInformation::GetTickCount64;

static MODULE: &[u8] = include_bytes!("../assets/IntelMSR.bin");

struct Session {
    device: HANDLE,
    power: PackagePower,
}

#[derive(Default)]
pub struct IntelMsr(Option<Session>);

fn read(device: HANDLE, register: u32) -> Option<u64> {
    let request = read_msr_request(register);
    let output = device_control(
        device,
        request.control_code,
        &request.input,
        request.output_bytes,
    )?;
    Some(u64::from_le_bytes(output.get(..8)?.try_into().ok()?))
}

impl IntelMsrPort for IntelMsr {
    fn initialize(&mut self) -> Result<bool, MsrException> {
        let Ok(device) = connect() else {
            return Ok(false);
        };
        let unit = load_payload(true, MODULE)
            .and_then(|module| device_control(device, LOAD_CONTROL_CODE, module, 0))
            .and_then(|_| read(device, MSR_RAPL_POWER_UNIT));
        let Some(unit) = unit else {
            unsafe { CloseHandle(device) };
            return Ok(false);
        };
        self.0 = Some(Session {
            device,
            power: PackagePower::new(unit),
        });
        Ok(true)
    }

    fn dispose(&mut self) {
        if let Some(session) = self.0.take() {
            unsafe { CloseHandle(session.device) };
        }
    }

    fn package_power(&mut self) -> Result<Option<f32>, MsrException> {
        let session = self.0.as_mut().ok_or(MsrException)?;
        let energy = read(session.device, MSR_PKG_ENERGY_STATUS);
        let now = unsafe { GetTickCount64() } as i64;
        Ok(session.power.sample(energy, now))
    }
}

impl Drop for IntelMsr {
    fn drop(&mut self) {
        self.dispose();
    }
}
