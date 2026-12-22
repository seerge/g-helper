//! `InitCPUPowerAsync`、`GetCoresPower`、`GetAmdApuPower`、`GetIntelMsrPower`
//! 的计数器发现顺序、缓存失效、持久化与永久失败闩锁。

use crate::telemetry::POWER_COUNTER_INSTANCES;

pub const ENERGY_METER_CATEGORY: &str = "Energy Meter";
pub const ENERGY_METER_POWER_COUNTER: &str = "Power";
/// AMD iGPU 的 RAPL 每核实例名后缀（`EndsWith`，区分大小写）。
pub const CORE_INSTANCE_SUFFIX: &str = "_CORE";
pub const AMD_APU_CHANNEL_INSTANCE: &str = "Apu Power";
pub const AMD_CPU_CHANNEL_INSTANCE: &str = "CPU Power";
/// 缓存已选 Energy Meter 实例名的配置键。
pub const CPU_POWER_COUNTER_CONFIG_KEY: &str = "cpu_power_counter";

/// Energy Meter 性能计数器的注入点。
pub trait EnergyMeterProbe {
    /// `new EnergyChannel(instance)`：创建计数器并取首个样本；异常返回 `false`。
    fn open_channel(&mut self, instance: &str) -> bool;
    /// `PerformanceCounterCategory("Energy Meter").GetInstanceNames()`；异常返回 `None`。
    fn instance_names(&mut self) -> Option<Vec<String>>;
    /// 创建 `Energy Meter\Power` 计数器并预热一次 `NextValue`；任一步异常返回 `false`。
    fn open_power_counter(&mut self, instance: &str) -> bool;
}

/// `InitCPUPowerAsync` 读写的静态字段。
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CpuPowerInitState {
    /// `_cpuPowerInitStarted`。
    pub init_started: bool,
    /// `_apuChannel is not null`。
    pub apu_channel: bool,
    /// `_cpuChannel is not null`。
    pub cpu_channel: bool,
    /// `_coreCounters`：已预热的 `_CORE` 实例名。
    pub core_counters: Option<Vec<String>>,
    /// `_cpuPowerCounter` 的实例名。
    pub power_counter: Option<String>,
    /// `_cpuPowerCounterFailed`。
    pub power_counter_failed: bool,
}

/// 保留名称以 `_CORE` 结尾的实例，顺序不变。
pub fn core_counter_instances(names: &[String]) -> Vec<&str> {
    names
        .iter()
        .map(String::as_str)
        .filter(|name| name.ends_with(CORE_INSTANCE_SUFFIX))
        .collect()
}

/// 复现 `InitCPUPowerAsync` 任务体（同步执行）。
///
/// 返回按顺序写入 `cpu_power_counter` 的值：缓存实例失败时写 `""`，
/// 枚举选中时写入首选列表中的名称。
pub fn init_cpu_power(
    state: &mut CpuPowerInitState,
    is_amd_igpu: bool,
    cached_counter: Option<&str>,
    probe: &mut impl EnergyMeterProbe,
) -> Vec<String> {
    let mut config_writes = Vec::new();
    if state.init_started {
        return config_writes;
    }
    state.init_started = true;

    if is_amd_igpu && !state.cpu_channel && probe.open_channel(AMD_APU_CHANNEL_INSTANCE) {
        // APU 通道先赋值；CPU 通道构造失败时 APU 通道仍保留。
        state.apu_channel = true;
        if probe.open_channel(AMD_CPU_CHANNEL_INSTANCE) {
            state.cpu_channel = true;
        }
    }

    if is_amd_igpu
        && state.core_counters.is_none()
        && let Some(names) = probe.instance_names()
        && let Some(cores) = open_core_counters(&names, probe)
    {
        state.core_counters = Some(cores);
    }

    // 缓存实例直接使用，不先枚举；失败则清空配置再走枚举。
    if let Some(cached) = cached_counter.filter(|name| !name.is_empty()) {
        if probe.open_power_counter(cached) {
            state.power_counter = Some(cached.to_owned());
            return config_writes;
        }
        config_writes.push(String::new());
    }

    let Some(instances) = probe.instance_names() else {
        state.power_counter_failed = true;
        return config_writes;
    };
    let preferred = POWER_COUNTER_INSTANCES.iter().find(|name| {
        instances
            .iter()
            .any(|instance| instance.eq_ignore_ascii_case(name))
    });
    match preferred {
        // 用首选列表中的名称创建计数器；首个匹配项失败不会再试下一个。
        Some(name) if probe.open_power_counter(name) => {
            state.power_counter = Some((*name).to_owned());
            config_writes.push((*name).to_owned());
        }
        _ => state.power_counter_failed = true,
    }
    config_writes
}

/// 任一核心计数器创建或预热失败时整组放弃；为空时也不采用。
fn open_core_counters(names: &[String], probe: &mut impl EnergyMeterProbe) -> Option<Vec<String>> {
    let mut cores = Vec::new();
    for name in core_counter_instances(names) {
        if !probe.open_power_counter(name) {
            return None;
        }
        cores.push(name.to_owned());
    }
    (!cores.is_empty()).then_some(cores)
}

/// 复现 `GetCoresPower`：按顺序累加每个核心计数器的 mW（float），
/// > 0 时换算为 W；任一读数异常（`sample` 返回 `None`）时丢弃整组计数器。
pub fn cores_power(
    core_counters: &mut Option<Vec<String>>,
    mut sample: impl FnMut(&str) -> Option<f32>,
) -> Option<f32> {
    let counters = core_counters.as_ref()?;
    let mut milliwatts = 0.0f32;
    for counter in counters {
        let Some(value) = sample(counter) else {
            *core_counters = None;
            return None;
        };
        milliwatts += value;
    }
    (milliwatts > 0.0).then_some(milliwatts / 1000.0)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AmdApuControlSource {
    /// 当前 `GpuControl` 就是 `AmdGpuControl`。
    CurrentGpuControl,
    /// 复用已懒创建的 `_amdApuControl`。
    CachedApuControl,
    /// 首次懒创建 `AmdGpuControl` 并缓存。
    CreateApuControl,
}

/// `AmdApu() => GpuControl as AmdGpuControl ?? (_amdApuControl ??= new AmdGpuControl())`。
pub const fn amd_apu_control_source(
    gpu_control_is_amd: bool,
    apu_control_cached: bool,
) -> AmdApuControlSource {
    if gpu_control_is_amd {
        AmdApuControlSource::CurrentGpuControl
    } else if apu_control_cached {
        AmdApuControlSource::CachedApuControl
    } else {
        AmdApuControlSource::CreateApuControl
    }
}

/// `_amdApuPowerFailed`。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AmdApuPowerState {
    failed: bool,
}

impl AmdApuPowerState {
    pub const fn new() -> Self {
        Self { failed: false }
    }

    pub const fn failed(&self) -> bool {
        self.failed
    }

    /// 非 AMD CPU 或已失败时不调用 `read`；`read` 返回 `None` 表示异常，永久禁用。
    pub fn read(&mut self, cpu_is_amd: bool, read: impl FnOnce() -> Option<i32>) -> Option<f32> {
        if self.failed || !cpu_is_amd {
            return None;
        }
        match read() {
            Some(power) => (power > 0).then_some(power as f32),
            None => {
                self.failed = true;
                None
            }
        }
    }
}

/// PawnIO `IntelMsr` 调用抛出的异常（源码只记日志，不区分类型）。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MsrException;

/// PawnIO `IntelMsr` 的注入点。
pub trait IntelMsrPort {
    /// `new IntelMsr()` + `Initialize(...)`；`Err` 表示异常，`Ok(false)` 表示模块不可用。
    fn initialize(&mut self) -> Result<bool, MsrException>;
    /// 初始化返回 false 后的 `msr.Dispose()`。
    fn dispose(&mut self);
    /// `GetPackagePower()`；`Err` 表示异常。
    fn package_power(&mut self) -> Result<Option<f32>, MsrException>;
}

/// `_intelMsr` 是否已初始化与 `_intelMsrPowerFailed`。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct IntelMsrPowerState {
    initialized: bool,
    failed: bool,
}

impl IntelMsrPowerState {
    pub const fn new() -> Self {
        Self {
            initialized: false,
            failed: false,
        }
    }

    pub const fn failed(&self) -> bool {
        self.failed
    }

    /// 复现 `GetIntelMsrPower`：AMD 上跳过；懒初始化；初始化失败或任何异常后永久禁用。
    pub fn read(&mut self, cpu_is_amd: bool, port: &mut impl IntelMsrPort) -> Option<f32> {
        if self.failed || cpu_is_amd {
            return None;
        }
        if !self.initialized {
            match port.initialize() {
                Ok(true) => self.initialized = true,
                Ok(false) => {
                    port.dispose();
                    self.failed = true;
                    return None;
                }
                Err(MsrException) => {
                    self.failed = true;
                    return None;
                }
            }
        }
        match port.package_power() {
            Ok(power) => power.filter(|value| *value > 0.0),
            Err(MsrException) => {
                self.failed = true;
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[derive(Default)]
    struct FakeMeter {
        calls: Vec<String>,
        channels_ok: HashSet<&'static str>,
        names: Option<Vec<String>>,
        counters_ok: HashSet<String>,
    }

    impl FakeMeter {
        fn with_names(names: &[&str]) -> Self {
            Self {
                names: Some(names.iter().map(|name| (*name).to_owned()).collect()),
                ..Default::default()
            }
        }
        fn allow(mut self, counters: &[&str]) -> Self {
            self.counters_ok
                .extend(counters.iter().map(|name| (*name).to_owned()));
            self
        }
    }

    impl EnergyMeterProbe for FakeMeter {
        fn open_channel(&mut self, instance: &str) -> bool {
            self.calls.push(format!("channel:{instance}"));
            self.channels_ok.contains(instance)
        }
        fn instance_names(&mut self) -> Option<Vec<String>> {
            self.calls.push("names".into());
            self.names.clone()
        }
        fn open_power_counter(&mut self, instance: &str) -> bool {
            self.calls.push(format!("counter:{instance}"));
            self.counters_ok.contains(instance)
        }
    }

    #[test]
    fn energy_meter_names_match_source() {
        assert_eq!(ENERGY_METER_CATEGORY, "Energy Meter");
        assert_eq!(ENERGY_METER_POWER_COUNTER, "Power");
        assert_eq!(CORE_INSTANCE_SUFFIX, "_CORE");
        assert_eq!(CPU_POWER_COUNTER_CONFIG_KEY, "cpu_power_counter");
        let names = [
            "RAPL_Package0_CORE",
            "x_core",
            "Apu Power",
            "RAPL_Core1_CORE",
        ]
        .map(String::from);
        assert_eq!(
            core_counter_instances(&names),
            ["RAPL_Package0_CORE", "RAPL_Core1_CORE"]
        );
    }

    #[test]
    fn amd_core_counters_adopted_only_when_all_warm_up_and_non_empty() {
        let names = ["A_CORE", "B_CORE", "Apu Power"];
        let mut meter = FakeMeter::with_names(&names).allow(&["A_CORE", "B_CORE", "Apu Power"]);
        let mut state = CpuPowerInitState::default();
        init_cpu_power(&mut state, true, None, &mut meter);
        assert_eq!(
            state.core_counters,
            Some(vec!["A_CORE".to_owned(), "B_CORE".to_owned()])
        );
        assert_eq!(
            meter.calls,
            [
                "channel:Apu Power",
                "names",
                "counter:A_CORE",
                "counter:B_CORE",
                "names",
                "counter:Apu Power"
            ]
        );

        // 任一核心失败：整组放弃，且不再尝试后续核心。
        let mut meter = FakeMeter::with_names(&names).allow(&["B_CORE"]);
        let mut state = CpuPowerInitState::default();
        init_cpu_power(&mut state, true, None, &mut meter);
        assert_eq!(state.core_counters, None);
        assert!(!meter.calls.contains(&"counter:B_CORE".to_owned()));

        // 没有 `_CORE` 实例：不采用空列表。
        let mut meter = FakeMeter::with_names(&["Apu Power"]);
        let mut state = CpuPowerInitState::default();
        init_cpu_power(&mut state, true, None, &mut meter);
        assert_eq!(state.core_counters, None);

        // 非 AMD iGPU 不做通道与核心发现。
        let mut meter = FakeMeter::with_names(&names).allow(&["Apu Power"]);
        let mut state = CpuPowerInitState::default();
        init_cpu_power(&mut state, false, None, &mut meter);
        assert_eq!(meter.calls, ["names", "counter:Apu Power"]);
    }

    #[test]
    fn amd_channels_keep_apu_when_cpu_channel_fails() {
        let mut meter = FakeMeter::with_names(&[]);
        meter.channels_ok.insert(AMD_APU_CHANNEL_INSTANCE);
        let mut state = CpuPowerInitState::default();
        init_cpu_power(&mut state, true, None, &mut meter);
        assert!(state.apu_channel);
        assert!(!state.cpu_channel);
        assert_eq!(
            &meter.calls[..2],
            ["channel:Apu Power", "channel:CPU Power"]
        );
    }

    #[test]
    fn cached_counter_is_used_without_enumeration_and_cleared_on_failure() {
        let mut meter = FakeMeter::with_names(&["CPU Power"]).allow(&["Socket Power"]);
        let mut state = CpuPowerInitState::default();
        let writes = init_cpu_power(&mut state, false, Some("Socket Power"), &mut meter);
        assert!(writes.is_empty());
        assert_eq!(state.power_counter.as_deref(), Some("Socket Power"));
        assert_eq!(meter.calls, ["counter:Socket Power"]);

        // 缓存实例预热失败：写入 ""，再走枚举并持久化新选择。
        let mut meter = FakeMeter::with_names(&["cpu power"]).allow(&["CPU Power"]);
        let mut state = CpuPowerInitState::default();
        let writes = init_cpu_power(&mut state, false, Some("Gone"), &mut meter);
        assert_eq!(writes, ["", "CPU Power"]);
        assert_eq!(state.power_counter.as_deref(), Some("CPU Power"));
        assert_eq!(meter.calls, ["counter:Gone", "names", "counter:CPU Power"]);

        // 空字符串视为未缓存。
        let mut meter = FakeMeter::with_names(&[]);
        let mut state = CpuPowerInitState::default();
        assert!(init_cpu_power(&mut state, false, Some(""), &mut meter).is_empty());
        assert_eq!(meter.calls, ["names"]);
        assert!(state.power_counter_failed);
    }

    #[test]
    fn enumerated_pick_follows_preference_and_persists_name() {
        let mut meter = FakeMeter::with_names(&["Current Socket Power", "RAPL_PACKAGE0_PKG"])
            .allow(&["RAPL_Package0_PKG"]);
        let mut state = CpuPowerInitState::default();
        let writes = init_cpu_power(&mut state, false, None, &mut meter);
        assert_eq!(writes, ["RAPL_Package0_PKG"]);
        assert_eq!(state.power_counter.as_deref(), Some("RAPL_Package0_PKG"));
        assert!(!state.power_counter_failed);

        // 首个匹配项预热失败即失败，不再尝试下一个名称。
        let mut meter = FakeMeter::with_names(&["Apu Power", "CPU Power"]).allow(&["CPU Power"]);
        let mut state = CpuPowerInitState::default();
        assert!(init_cpu_power(&mut state, false, None, &mut meter).is_empty());
        assert!(state.power_counter_failed);
        assert_eq!(meter.calls, ["names", "counter:Apu Power"]);

        // 枚举异常或无匹配都置位失败。
        let mut meter = FakeMeter::default();
        let mut state = CpuPowerInitState::default();
        init_cpu_power(&mut state, false, None, &mut meter);
        assert!(state.power_counter_failed);

        // 已启动时直接返回。
        let mut meter = FakeMeter::with_names(&["Apu Power"]).allow(&["Apu Power"]);
        init_cpu_power(&mut state, false, None, &mut meter);
        assert!(meter.calls.is_empty());
    }

    #[test]
    fn cores_power_sums_milliwatts_and_drops_counters_on_error() {
        let mut counters = Some(vec!["A_CORE".to_owned(), "B_CORE".to_owned()]);
        let mut seen = Vec::new();
        let watts = cores_power(&mut counters, |name| {
            seen.push(name.to_owned());
            Some(if name == "A_CORE" { 1_500.0 } else { 2_500.0 })
        });
        assert_eq!(watts, Some(4.0));
        assert_eq!(seen, ["A_CORE", "B_CORE"]);
        assert!(counters.is_some());

        assert_eq!(cores_power(&mut counters, |_| Some(0.0)), None);
        assert!(counters.is_some());

        assert_eq!(cores_power(&mut counters, |_| None), None);
        assert!(counters.is_none());
        assert_eq!(cores_power(&mut counters, |_| unreachable!()), None);
    }

    #[test]
    fn amd_apu_power_skips_non_amd_and_latches_failure() {
        assert_eq!(
            amd_apu_control_source(true, true),
            AmdApuControlSource::CurrentGpuControl
        );
        assert_eq!(
            amd_apu_control_source(false, true),
            AmdApuControlSource::CachedApuControl
        );
        assert_eq!(
            amd_apu_control_source(false, false),
            AmdApuControlSource::CreateApuControl
        );

        let mut state = AmdApuPowerState::new();
        assert_eq!(state.read(false, || unreachable!()), None);
        assert_eq!(state.read(true, || Some(12)), Some(12.0));
        assert_eq!(state.read(true, || Some(0)), None);
        assert!(!state.failed());
        assert_eq!(state.read(true, || None), None);
        assert!(state.failed());
        assert_eq!(state.read(true, || unreachable!()), None);
    }

    struct FakeMsr {
        calls: Vec<&'static str>,
        init: Result<bool, MsrException>,
        power: Result<Option<f32>, MsrException>,
    }

    impl IntelMsrPort for FakeMsr {
        fn initialize(&mut self) -> Result<bool, MsrException> {
            self.calls.push("init");
            self.init
        }
        fn dispose(&mut self) {
            self.calls.push("dispose");
        }
        fn package_power(&mut self) -> Result<Option<f32>, MsrException> {
            self.calls.push("power");
            self.power
        }
    }

    #[test]
    fn intel_msr_power_lazily_initializes_and_disables_permanently() {
        let mut port = FakeMsr {
            calls: Vec::new(),
            init: Ok(true),
            power: Ok(Some(15.5)),
        };
        let mut state = IntelMsrPowerState::new();
        assert_eq!(state.read(true, &mut port), None);
        assert!(port.calls.is_empty());
        assert_eq!(state.read(false, &mut port), Some(15.5));
        assert_eq!(state.read(false, &mut port), Some(15.5));
        assert_eq!(port.calls, ["init", "power", "power"]);
        port.power = Ok(Some(0.0));
        assert_eq!(state.read(false, &mut port), None);
        port.power = Err(MsrException);
        assert_eq!(state.read(false, &mut port), None);
        assert!(state.failed());

        let mut unavailable = FakeMsr {
            calls: Vec::new(),
            init: Ok(false),
            power: Ok(Some(1.0)),
        };
        let mut state = IntelMsrPowerState::new();
        assert_eq!(state.read(false, &mut unavailable), None);
        assert_eq!(state.read(false, &mut unavailable), None);
        assert_eq!(unavailable.calls, ["init", "dispose"]);

        let mut throws = FakeMsr {
            calls: Vec::new(),
            init: Err(MsrException),
            power: Ok(Some(1.0)),
        };
        let mut state = IntelMsrPowerState::new();
        assert_eq!(state.read(false, &mut throws), None);
        assert_eq!(throws.calls, ["init"]);
        assert!(state.failed());
    }
}
