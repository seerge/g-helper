//! NvAPIWrapper.Net 0.8.1.101 的 NVAPI 原生布局（G-Helper 的 NuGet 依赖）。
//!
//! 固定源码树只引用该包，函数 ID、结构布局与版本号都不在树内。下列常量取自
//! 上游仓库 falahati/NvAPIWrapper 的 tag `v0.8.1.101`，每项注明来源文件。
//! 这里只含用到的条目：枚举 GPU、系统类型、当前 P-State、
//! 使用率、时脉、温度和错误信息，以及 `SetClocks` 用到的 P-State 2.0 偏移和
//! `GetMaxGPUCLock` 用到的时脉锁定。

/// `NvAPIWrapper/Native/Helpers/FunctionId.cs`
pub mod function_id {
    pub const INITIALIZE: u32 = 0x0150_E828;
    pub const UNLOAD: u32 = 0xD22B_DD7E;
    pub const GET_ERROR_MESSAGE: u32 = 0x6C2D_048C;
    pub const ENUM_PHYSICAL_GPUS: u32 = 0xE5AC_921F;
    pub const GPU_GET_SYSTEM_TYPE: u32 = 0xBAAA_BFCC;
    pub const GPU_GET_CURRENT_PSTATE: u32 = 0x927D_A4F6;
    /// `GPUApi.GetUsages`（`NvAPIWrapper/Native/GPUApi.Usage.cs`）调用的函数。
    pub const GPU_GET_USAGES: u32 = 0x189A_1FDF;
    pub const GPU_GET_ALL_CLOCK_FREQUENCIES: u32 = 0xDCB6_16C3;
    pub const GPU_GET_THERMAL_SETTINGS: u32 = 0xE364_0A56;
    pub const GPU_GET_PSTATES20: u32 = 0x6FF8_1213;
    pub const GPU_SET_PSTATES20: u32 = 0x0F4D_AE6B;
    pub const GPU_GET_CLOCK_BOOST_LOCK: u32 = 0xE440_B867;
}

/// `NvAPIWrapper/Native/General/Status.cs`：`Status.Ok`。
pub const STATUS_OK: i32 = 0;

/// `NvAPIWrapper/Native/GPU/SystemType.cs`：`SystemType.Laptop`。
pub const SYSTEM_TYPE_LAPTOP: i32 = 1;

/// `NvAPIWrapper/Native/GPU/Structures/PhysicalGPUHandle.cs`：
/// `GPUApi.EnumPhysicalGPUs` 准备 `PhysicalGPUs` 个句柄，委托的
/// `SizeConst` 为 `MaxPhysicalGPUs`。传入缓冲按较大的值分配。
pub const PHYSICAL_GPUS: usize = 32;
pub const MAX_PHYSICAL_GPUS: usize = 64;

/// `NvAPIWrapper/Native/General/Structures/ShortString.cs`：`ShortStringLength`。
pub const SHORT_STRING_LENGTH: usize = 64;

/// `NvAPIWrapper/Native/General/Structures/StructureVersion.cs`：
/// `Marshal.SizeOf(type) | (version << 16)`。
pub const fn structure_version(size: usize, version: u32) -> u32 {
    size as u32 | (version << 16)
}

/// `NvAPIWrapper/Native/GPU/ClockType.cs`：`ClockType.CurrentClock`。
pub const CLOCK_TYPE_CURRENT: u32 = 0;

/// `NvAPIWrapper/Native/GPU/PublicClockDomain.cs`：`Graphics = 0`。
pub const CLOCK_DOMAIN_GRAPHICS: usize = 0;

/// `NvAPIWrapper/Native/GPU/Structures/ClockFrequenciesV2.cs`：`MaxClocksPerGpu`。
pub const MAX_CLOCKS_PER_GPU: usize = 32;

/// `ClockFrequenciesV2`：`_Version`、`_ClockTypeAndReserve`，再接 32 个
/// `ClockDomainInfo`（`ClockDomainInfo.cs`：`_IsPresent`、`_Frequency` 两个 uint）。
/// 全部字段都是 uint，`Pack = 8` 不产生填充。
pub const CLOCK_FREQUENCIES_V2_WORDS: usize = 2 + MAX_CLOCKS_PER_GPU * 2;
pub const CLOCK_FREQUENCIES_V2_SIZE: usize = CLOCK_FREQUENCIES_V2_WORDS * 4;
pub const CLOCK_FREQUENCIES_V2_VERSION: u32 = structure_version(CLOCK_FREQUENCIES_V2_SIZE, 2);

/// `new ClockFrequenciesV2(clockType)`：版本字段由 `Instantiate` 填写，
/// `_ClockTypeAndReserve` 的 0..2 位写入时脉类型，其余清零。
pub fn clock_frequencies_v2_request(clock_type: u32) -> [u32; CLOCK_FREQUENCIES_V2_WORDS] {
    let mut words = [0; CLOCK_FREQUENCIES_V2_WORDS];
    words[0] = CLOCK_FREQUENCIES_V2_VERSION;
    words[1] = clock_type & 0b11;
    words
}

/// `ClockFrequenciesV2.GraphicsClock`：`IsPresent` 取 `_IsPresent` 的第 0 位，
/// 存在时返回 `_Frequency`（kHz）。
pub fn graphics_clock_khz(words: &[u32; CLOCK_FREQUENCIES_V2_WORDS]) -> Option<u32> {
    let base = 2 + CLOCK_DOMAIN_GRAPHICS * 2;
    (words[base] & 1 != 0).then_some(words[base + 1])
}

/// `NvAPIWrapper/Native/GPU/Structures/DynamicPerformanceStatesInfoV1.cs`：
/// `MaxGpuUtilizations`，即 `PrivateUsagesInfoV1.MaxNumberOfUsageEntries`。
pub const MAX_USAGE_ENTRIES: usize = 8;

/// `NvAPIWrapper/Native/GPU/UtilizationDomain.cs`：`UtilizationDomain.GPU = 0`。
pub const UTILIZATION_DOMAIN_GPU: usize = 0;

/// `NvAPIWrapper/Native/GPU/Structures/PrivateUsagesInfoV1.cs`：`_Version`、
/// `_Unknown`，再接 8 个 `UsagesInfoEntry`（`_IsPresent`、`_Percentage`、
/// `_Unknown1`、`_Unknown2` 四个 uint）。
pub const USAGES_INFO_V1_WORDS: usize = 2 + MAX_USAGE_ENTRIES * 4;
pub const USAGES_INFO_V1_SIZE: usize = USAGES_INFO_V1_WORDS * 4;
pub const USAGES_INFO_V1_VERSION: u32 = structure_version(USAGES_INFO_V1_SIZE, 1);

/// `typeof(PrivateUsagesInfoV1).Instantiate()`：只填版本字段。
pub fn usages_v1_request() -> [u32; USAGES_INFO_V1_WORDS] {
    let mut words = [0; USAGES_INFO_V1_WORDS];
    words[0] = USAGES_INFO_V1_VERSION;
    words
}

/// `GetUsages(handle).GPU.Percentage`：G-Helper 不检查 `IsPresent`。
pub fn gpu_usage_percent(words: &[u32; USAGES_INFO_V1_WORDS]) -> u32 {
    words[2 + UTILIZATION_DOMAIN_GPU * 4 + 1]
}

/// `NvAPIWrapper/Native/GPU/Structures/ThermalSettingsV1.cs`：`MaxThermalSensorsPerGPU`。
pub const MAX_THERMAL_SENSORS: usize = 3;

/// `NvAPIWrapper/Native/GPU/ThermalSettingsTarget.cs`：`GPU = 1`、`All = 15`。
pub const THERMAL_TARGET_GPU: u32 = 1;
pub const THERMAL_TARGET_ALL: u32 = 15;

/// `ThermalSettingsV2.cs`：`_Version`、`_Count`，再接 3 个 `ThermalSensor`
/// （控制器、默认下限、默认上限、当前温度、目标，都是 32 位）。
pub const THERMAL_SETTINGS_V2_WORDS: usize = 2 + MAX_THERMAL_SENSORS * 5;
pub const THERMAL_SETTINGS_V2_SIZE: usize = THERMAL_SETTINGS_V2_WORDS * 4;
pub const THERMAL_SETTINGS_V2_VERSION: u32 = structure_version(THERMAL_SETTINGS_V2_SIZE, 2);

pub fn thermal_settings_v2_request() -> [u32; THERMAL_SETTINGS_V2_WORDS] {
    let mut words = [0; THERMAL_SETTINGS_V2_WORDS];
    words[0] = THERMAL_SETTINGS_V2_VERSION;
    words
}

/// `ReadCurrentTemperature`：前 `_Count` 个传感器中第一个目标为 GPU 的当前温度。
pub fn gpu_temperature(words: &[u32; THERMAL_SETTINGS_V2_WORDS]) -> Option<i32> {
    words[2..]
        .as_chunks::<5>()
        .0
        .iter()
        .take(words[1] as usize)
        .find(|sensor| sensor[4] == THERMAL_TARGET_GPU)
        .map(|sensor| sensor[3] as i32)
}

/// `Status.IncompatibleStructureVersion`：`GetPerformanceStates20` 据此改试下一版本。
pub const STATUS_INCOMPATIBLE_VERSION: i32 = -9;

/// `PerformanceStates20InfoV1.cs`：5 个头部字段（版本、标志、P-State 数、时脉数、
/// 电压数），再接 16 个 `PerformanceState20`。每个 P-State 为 ID、标志、8 个
/// `ClockEntryV1`（11 个字）和 4 个 `BaseVoltageEntryV1`（6 个字）。
/// V2、V3 在末尾多一个电压数和 4 个电压条目，前面的布局相同。
const PSTATES20_HEADER: usize = 5;
const PSTATES20_STATES: usize = 16;
const PSTATE20_CLOCKS: usize = 8;
const PSTATE20_CLOCK_WORDS: usize = 11;
const PSTATE20_WORDS: usize = 2 + PSTATE20_CLOCKS * PSTATE20_CLOCK_WORDS + 4 * 6;
pub const PSTATES20_V1_WORDS: usize = PSTATES20_HEADER + PSTATES20_STATES * PSTATE20_WORDS;
pub const PSTATES20_V3_WORDS: usize = PSTATES20_V1_WORDS + 1 + 4 * 6;

/// `PublicClockDomain.cs`：`Memory = 4`。
pub const CLOCK_DOMAIN_MEMORY: u32 = 4;

/// `Delegates/GPU.cs` 中 `NvAPI_GPU_GetPStates20` 接受的版本，按尝试顺序排列。
/// 缓冲统一按最长的 V3 分配。
pub fn pstates20_requests() -> [Vec<u32>; 3] {
    [
        (PSTATES20_V3_WORDS, 3),
        (PSTATES20_V3_WORDS, 2),
        (PSTATES20_V1_WORDS, 1),
    ]
    .map(|(length, version)| {
        let mut words = vec![0; PSTATES20_V3_WORDS];
        words[0] = structure_version(length * 4, version);
        words
    })
}

/// P0 的核心、显存偏移（kHz）和核心偏移范围，取 P0 时脉数组的第 0、1 项。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct P0Offsets {
    pub delta_khz: (i32, i32),
    pub core_range_khz: (i32, i32),
}

pub fn p0_offsets(words: &[u32]) -> Option<P0Offsets> {
    if *words.get(3)? < 2 {
        return None;
    }
    let state = words
        .get(PSTATES20_HEADER..)?
        .as_chunks::<PSTATE20_WORDS>()
        .0
        .iter()
        .take((words[2] as usize).min(PSTATES20_STATES))
        .find(|state| state[0] == 0)?;
    let clock = |index: usize| &state[2 + index * PSTATE20_CLOCK_WORDS..];
    let (core, memory) = (clock(0), clock(1));
    Some(P0Offsets {
        delta_khz: (core[3] as i32, memory[3] as i32),
        core_range_khz: (core[4] as i32, core[5] as i32),
    })
}

/// `SetClocks` 构造的 `PerformanceStates20InfoV1`：一个 P0、两个时脉、无电压。
pub fn p0_offsets_request(core_khz: i32, memory_khz: i32) -> Vec<u32> {
    let mut words = vec![0; PSTATES20_V1_WORDS];
    words[0] = structure_version(PSTATES20_V1_WORDS * 4, 1);
    words[2] = 1;
    words[3] = 2;
    let clocks = PSTATES20_HEADER + 2;
    words[clocks] = CLOCK_DOMAIN_GRAPHICS as u32;
    words[clocks + 3] = core_khz as u32;
    words[clocks + PSTATE20_CLOCK_WORDS] = CLOCK_DOMAIN_MEMORY;
    words[clocks + PSTATE20_CLOCK_WORDS + 3] = memory_khz as u32;
    words
}

/// `PrivateClockBoostLockV2.cs`：版本、未知、数量，再接 32 个 6 字的锁定条目。
pub const CLOCK_BOOST_LOCK_V2_WORDS: usize = 3 + MAX_CLOCKS_PER_GPU * 6;

pub fn clock_boost_lock_request() -> [u32; CLOCK_BOOST_LOCK_V2_WORDS] {
    let mut words = [0; CLOCK_BOOST_LOCK_V2_WORDS];
    words[0] = structure_version(CLOCK_BOOST_LOCK_V2_WORDS * 4, 2);
    words
}

/// `ClockBoostLocks[0].VoltageInMicroV`；`nvidia-smi -lgc` 锁定后这里是上限 kHz。
pub fn first_clock_lock(words: &[u32; CLOCK_BOOST_LOCK_V2_WORDS]) -> Option<u32> {
    (words[2] > 0).then_some(words[7])
}

/// `ShortString`：`ByValTStr`、默认 ANSI 字符集，读到第一个 NUL 为止。
pub fn decode_short_string(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

/// `NVIDIAApiException.Message`：`GeneralApi.GetErrorMessage(status) ?? status.ToString()`。
/// 驱动没给出信息时退回状态码文本；`Status` 枚举里没有的值（例如 -228）
/// 在 C# 里同样打印成十进制数字。已定义的名字与 `NVAPI_GPU_NOT_POWERED`
/// 都不相等，所以只保留数字不影响 `classify_gpu_state` 的结果。
pub fn exception_message(driver_message: Option<String>, status: i32) -> String {
    driver_message.unwrap_or_else(|| status.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nvapi_upstream_constants() {
        assert_eq!(function_id::INITIALIZE, 0x150E828);
        assert_eq!(function_id::UNLOAD, 0xD22BDD7E);
        assert_eq!(function_id::GET_ERROR_MESSAGE, 0x6C2D048C);
        assert_eq!(function_id::ENUM_PHYSICAL_GPUS, 0xE5AC921F);
        assert_eq!(function_id::GPU_GET_SYSTEM_TYPE, 0xBAAABFCC);
        assert_eq!(function_id::GPU_GET_CURRENT_PSTATE, 0x927DA4F6);
        assert_eq!(function_id::GPU_GET_USAGES, 0x189a1fdf);
        assert_eq!(function_id::GPU_GET_ALL_CLOCK_FREQUENCIES, 0xDCB616C3);
        assert_eq!(SYSTEM_TYPE_LAPTOP, 1);
        assert_eq!((PHYSICAL_GPUS, MAX_PHYSICAL_GPUS), (32, 64));
    }

    #[test]
    fn nvapi_structure_sizes_and_versions() {
        assert_eq!(CLOCK_FREQUENCIES_V2_SIZE, 264);
        assert_eq!(CLOCK_FREQUENCIES_V2_VERSION, 0x0002_0108);
        assert_eq!(USAGES_INFO_V1_SIZE, 136);
        assert_eq!(USAGES_INFO_V1_VERSION, 0x0001_0088);
        assert_eq!(structure_version(264, 2) >> 16, 2);
        assert_eq!(structure_version(264, 2) & 0xFFFF, 264);
    }

    #[test]
    fn nvapi_clock_request_and_decode() {
        let request = clock_frequencies_v2_request(CLOCK_TYPE_CURRENT);
        assert_eq!(request[0], 0x0002_0108);
        assert!(request[1..].iter().all(|&w| w == 0));
        assert_eq!(clock_frequencies_v2_request(2)[1], 2);
        assert_eq!(clock_frequencies_v2_request(7)[1], 3);

        let mut words = request;
        words[3] = 1_395_000;
        assert_eq!(graphics_clock_khz(&words), None);
        words[2] = 0b10;
        assert_eq!(graphics_clock_khz(&words), None);
        words[2] = 0b11;
        assert_eq!(graphics_clock_khz(&words), Some(1_395_000));
        // 显存域（下标 4）不影响图形时脉。
        words[2 + 4 * 2] = 1;
        words[2 + 4 * 2 + 1] = 7_000_000;
        assert_eq!(graphics_clock_khz(&words), Some(1_395_000));
    }

    #[test]
    fn nvapi_usage_request_and_decode() {
        let request = usages_v1_request();
        assert_eq!(request[0], 0x0001_0088);
        assert!(request[1..].iter().all(|&w| w == 0));
        let mut words = request;
        words[3] = 37;
        // 不检查 IsPresent（words[2]）。
        assert_eq!(gpu_usage_percent(&words), 37);
        words[2 + 4 + 1] = 99;
        assert_eq!(gpu_usage_percent(&words), 37);
    }

    #[test]
    fn nvapi_thermal_request_and_decode() {
        assert_eq!(function_id::GPU_GET_THERMAL_SETTINGS, 0xE3640A56);
        assert_eq!(THERMAL_SETTINGS_V2_SIZE, 68);
        let mut words = thermal_settings_v2_request();
        assert_eq!(words[0], 0x0002_0044);
        assert_eq!(gpu_temperature(&words), None);
        words[2 + 3] = 40;
        words[2 + 4] = 2;
        words[7 + 3] = 51;
        words[7 + 4] = THERMAL_TARGET_GPU;
        words[1] = 1;
        assert_eq!(gpu_temperature(&words), None);
        words[1] = 2;
        assert_eq!(gpu_temperature(&words), Some(51));
    }

    #[test]
    fn nvapi_error_message_fallback() {
        let mut raw = [0u8; SHORT_STRING_LENGTH];
        raw[..21].copy_from_slice(b"NVAPI_GPU_NOT_POWERED");
        assert_eq!(decode_short_string(&raw), "NVAPI_GPU_NOT_POWERED");
        assert_eq!(decode_short_string(b"ABC"), "ABC");
        assert_eq!(
            exception_message(Some(decode_short_string(&raw)), -228),
            "NVAPI_GPU_NOT_POWERED"
        );
        assert_eq!(exception_message(None, -228), "-228");
    }

    #[test]
    fn pstates20_layout_matches_the_driver_sizes() {
        let versions = pstates20_requests().map(|words| words[0]);
        assert_eq!(versions, [0x3_1CF8, 0x2_1CF8, 0x1_1C94]);
        assert_eq!(clock_boost_lock_request()[0], 0x2_030C);
    }

    /// 数值取自 GA401QM（驱动 511.65）写入 -30/+50 MHz 后的 V3 响应。
    #[test]
    fn p0_offsets_decode_the_ga401_response() {
        let mut words = vec![0u32; PSTATES20_V3_WORDS];
        words[..7].copy_from_slice(&[0x3_1CF8, 1, 4, 3, 0, 0, 1]);
        let clock = |delta: i32, max: i32, domain: u32| {
            [domain, 1, 1, delta as u32, -1_000_000i32 as u32, max as u32]
        };
        words[7..13].copy_from_slice(&clock(-30_000, 1_000_000, 0));
        words[18..24].copy_from_slice(&clock(50_000, 3_000_000, 4));
        assert_eq!(
            p0_offsets(&words),
            Some(P0Offsets {
                delta_khz: (-30_000, 50_000),
                core_range_khz: (-1_000_000, 1_000_000),
            })
        );
        words[3] = 1;
        assert_eq!(p0_offsets(&words), None);
        assert_eq!(p0_offsets(&[]), None);
    }

    #[test]
    fn p0_offsets_request_round_trips() {
        let words = p0_offsets_request(-30_000, 50_000);
        assert_eq!(words[..5], [0x1_1C94, 0, 1, 2, 0]);
        assert_eq!((words[7], words[18]), (0, 4));
        assert_eq!(p0_offsets(&words).unwrap().delta_khz, (-30_000, 50_000));
    }

    #[test]
    fn first_clock_lock_reads_the_lgc_limit() {
        let mut words = clock_boost_lock_request();
        assert_eq!(first_clock_lock(&words), None);
        words[2..8].copy_from_slice(&[7, 0, 0, 2, 0, 1_500_000]);
        assert_eq!(first_clock_lock(&words), Some(1_500_000));
    }
}
