//! `GetCPUUsage` 的 `GetSystemTimes` 失败门、`GetCPUClock` 的懒初始化与失败闩锁，
//! 以及 `GetRAMInfo` 的 `MEMORYSTATUSEX` 请求布局。

use crate::telemetry::{CpuUsageSampler, RamObservation, RamUsage, ram_usage};

/// `GetSystemTimes` 的三个 FILETIME 输出（按 100ns 计）。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SystemTimes {
    pub idle: i64,
    pub kernel: i64,
    pub user: i64,
}

/// `GetSystemTimes` 返回 false（`None`）时直接返回 null，不改变采样基线；
/// 成功时交给已移植的 `CpuUsageSampler`。
pub fn cpu_usage_from_system_times(
    sampler: &mut CpuUsageSampler,
    times: Option<SystemTimes>,
    tick_ms: u64,
) -> Option<u8> {
    let times = times?;
    sampler.sample(times.idle, times.kernel, times.user, tick_ms)
}

pub const PROCESSOR_INFORMATION_CATEGORY: &str = "Processor Information";
pub const PROCESSOR_FREQUENCY_COUNTER: &str = "Processor Frequency";
pub const PROCESSOR_PERFORMANCE_COUNTER: &str = "% Processor Performance";
pub const PROCESSOR_TOTAL_INSTANCE: &str = "_Total";

/// `base * perf / 100` 在 C# 中以 float 计算，再经 `Math.Round(double)`
/// （四舍六入五成双）转 int；结果 > 0 才返回。
/// .NET 10 的浮点转整数是饱和转换，与 Rust `as i32` 一致（NaN 为 0）。
pub fn cpu_clock_from_counters(base_mhz: f32, performance_percent: f32) -> Option<i32> {
    let mhz = (f64::from(base_mhz * performance_percent / 100.0)).round_ties_even() as i32;
    (mhz > 0).then_some(mhz)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CpuClockPoll {
    /// `_cpuClockFailed` 已置位，永久返回 null。
    Failed,
    /// 计数器尚未就绪且未启动初始化：启动一次 `InitCPUClock`，本次返回 null。
    StartInit,
    /// 初始化任务已启动但计数器尚未就绪：返回 null，不重复启动。
    InitPending,
    /// 计数器已就绪：读取 `% Processor Performance`。
    ReadCounter,
}

/// `_cpuPerfCounter`、`_cpuClockInit`、`_cpuBaseMhz`、`_cpuClockFailed` 的状态。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CpuClockState {
    failed: bool,
    init_started: bool,
    base_mhz: Option<f32>,
}

impl CpuClockState {
    pub const fn new() -> Self {
        Self {
            failed: false,
            init_started: false,
            base_mhz: None,
        }
    }

    pub const fn failed(&self) -> bool {
        self.failed
    }

    pub fn poll(&mut self) -> CpuClockPoll {
        if self.failed {
            return CpuClockPoll::Failed;
        }
        if self.base_mhz.is_some() {
            return CpuClockPoll::ReadCounter;
        }
        if self.init_started {
            return CpuClockPoll::InitPending;
        }
        self.init_started = true;
        CpuClockPoll::StartInit
    }

    /// `InitCPUClock` 结束：`Some(base)` 表示频率计数器与性能计数器都已创建并预热；
    /// `None` 表示任一步异常，永久置位失败。
    pub fn finish_init(&mut self, base_mhz: Option<f32>) {
        match base_mhz {
            Some(base) => self.base_mhz = Some(base),
            None => self.failed = true,
        }
    }

    /// 读数结束：`None` 表示 `NextValue` 异常，永久置位失败。
    pub fn finish_read(&mut self, performance_percent: Option<f32>) -> Option<i32> {
        let Some(percent) = performance_percent else {
            self.failed = true;
            return None;
        };
        cpu_clock_from_counters(self.base_mhz?, percent)
    }
}

/// `Marshal.SizeOf<MEMORYSTATUSEX>()`：两个 uint 加七个 ulong。
pub const MEMORYSTATUSEX_BYTES: usize = 64;
const MEMORY_LOAD_OFFSET: usize = 4;
const TOTAL_PHYS_OFFSET: usize = 8;
const AVAIL_PHYS_OFFSET: usize = 16;

/// 调用前的缓冲区：只设置 `dwLength = 64`。
pub fn memory_status_request() -> [u8; MEMORYSTATUSEX_BYTES] {
    let mut bytes = [0; MEMORYSTATUSEX_BYTES];
    bytes[0..4].copy_from_slice(&(MEMORYSTATUSEX_BYTES as u32).to_le_bytes());
    bytes
}

/// `GlobalMemoryStatusEx` 返回 false 时为 null；否则解码 `dwMemoryLoad`、
/// `ullTotalPhys`、`ullAvailPhys` 并复用 `ram_usage` 的 MiB 计算。
pub fn ram_info_from_call(ok: bool, bytes: &[u8]) -> Option<RamUsage> {
    if !ok {
        return None;
    }
    Some(ram_usage(RamObservation {
        memory_load_percent: u32::from_le_bytes(
            bytes
                .get(MEMORY_LOAD_OFFSET..MEMORY_LOAD_OFFSET + 4)?
                .try_into()
                .ok()?,
        ),
        total_physical_bytes: u64_at(bytes, TOTAL_PHYS_OFFSET)?,
        available_physical_bytes: u64_at(bytes, AVAIL_PHYS_OFFSET)?,
    }))
}

fn u64_at(bytes: &[u8], offset: usize) -> Option<u64> {
    Some(u64::from_le_bytes(
        bytes.get(offset..offset + 8)?.try_into().ok()?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn get_system_times_failure_returns_none_without_touching_baseline() {
        let mut sampler = CpuUsageSampler::new();
        assert_eq!(cpu_usage_from_system_times(&mut sampler, None, 0), None);
        assert_eq!(sampler, CpuUsageSampler::new());
        let first = SystemTimes {
            idle: 100,
            kernel: 200,
            user: 100,
        };
        assert_eq!(
            cpu_usage_from_system_times(&mut sampler, Some(first), 1_000),
            None
        );
        assert_eq!(cpu_usage_from_system_times(&mut sampler, None, 1_500), None);
        let second = SystemTimes {
            idle: 150,
            kernel: 300,
            user: 200,
        };
        // 总增量 200，空闲 50，占用 75%。
        assert_eq!(
            cpu_usage_from_system_times(&mut sampler, Some(second), 2_000),
            Some(75)
        );
    }

    #[test]
    fn cpu_clock_counter_names_and_rounding_match_source() {
        assert_eq!(PROCESSOR_INFORMATION_CATEGORY, "Processor Information");
        assert_eq!(PROCESSOR_FREQUENCY_COUNTER, "Processor Frequency");
        assert_eq!(PROCESSOR_PERFORMANCE_COUNTER, "% Processor Performance");
        assert_eq!(PROCESSOR_TOTAL_INSTANCE, "_Total");
        assert_eq!(cpu_clock_from_counters(3_200.0, 125.0), Some(4_000));
        // 2.5 与 3.5 按五成双舍入。
        assert_eq!(cpu_clock_from_counters(5.0, 50.0), Some(2));
        assert_eq!(cpu_clock_from_counters(7.0, 50.0), Some(4));
        assert_eq!(cpu_clock_from_counters(1.0, 40.0), None);
        assert_eq!(cpu_clock_from_counters(f32::NAN, 1.0), None);
        assert_eq!(cpu_clock_from_counters(3_200.0, 0.0), None);
    }

    #[test]
    fn cpu_clock_lazy_init_runs_once_and_latches_failures() {
        let mut state = CpuClockState::new();
        assert_eq!(state.poll(), CpuClockPoll::StartInit);
        assert_eq!(state.poll(), CpuClockPoll::InitPending);
        state.finish_init(Some(3_000.0));
        assert_eq!(state.poll(), CpuClockPoll::ReadCounter);
        assert_eq!(state.finish_read(Some(110.0)), Some(3_300));
        assert_eq!(state.finish_read(None), None);
        assert!(state.failed());
        assert_eq!(state.poll(), CpuClockPoll::Failed);

        let mut init_fail = CpuClockState::new();
        assert_eq!(init_fail.poll(), CpuClockPoll::StartInit);
        init_fail.finish_init(None);
        assert_eq!(init_fail.poll(), CpuClockPoll::Failed);
    }

    #[test]
    fn memory_status_request_and_decode_match_source_layout() {
        let request = memory_status_request();
        assert_eq!(&request[0..4], &[64, 0, 0, 0]);
        assert!(request[4..].iter().all(|b| *b == 0));

        let mut bytes = request;
        bytes[4..8].copy_from_slice(&42u32.to_le_bytes());
        bytes[8..16].copy_from_slice(&(16 * 1_048_576u64).to_le_bytes());
        bytes[16..24].copy_from_slice(&(6 * 1_048_576u64 + 5).to_le_bytes());
        assert_eq!(
            ram_info_from_call(true, &bytes),
            Some(RamUsage {
                percent: 42,
                used_mib: 9,
            })
        );
        assert_eq!(ram_info_from_call(false, &bytes), None);
        assert_eq!(ram_info_from_call(true, &bytes[..23]), None);
    }
}
