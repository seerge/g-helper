use asus_acpi::{
    AcpiProbe, DeviceId, FanDevice, ReadOnlyAcpi, dsts_apu_memory, dsts_battery_discharge_centi,
    dsts_cores, dsts_device_value, dsts_external_display_connected, dsts_fan_hysteresis,
    dsts_fan_value, dsts_is_supported, dsts_mid_fan_supported, dsts_overdrive_supported,
    dsts_vram_memory, dsts_vram_options, dsts_xg_connected, fan_curve_status_for_mode,
    is_all_amd_ppt, is_nvidia_gpu, open_read_only,
};
use asus_model::{ModelIdentity, ModelProfile, resolve_profile};
use config_compat::LegacyConfig;
use serde::Serialize;
use std::fmt::Write as _;

fn format_bytes(bytes: &[u8]) -> String {
    let mut formatted = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(&mut formatted, "{byte:02X}").expect("writing to a String cannot fail");
    }
    formatted
}

#[derive(Debug, Serialize)]
struct AcpiReadResult {
    name: String,
    device_id: u32,
    bytes: Option<String>,
    device_value: Option<i32>,
    supported: Option<bool>,
    fan_value: Option<i32>,
    battery_discharge_centi: Option<i16>,
    external_display_connected: Option<bool>,
    overdrive_supported: Option<bool>,
    xg_connected: Option<bool>,
    cores: Option<(i32, i32)>,
    apu_memory: Option<u8>,
    decode_error: Option<String>,
    error: Option<String>,
}

#[derive(Debug, Serialize)]
struct AcpiRawReadResult {
    name: String,
    device_id: u32,
    mode: Option<u32>,
    status: u32,
    bytes: Option<String>,
    decoded_hysteresis: Option<(i32, i32)>,
    error: Option<String>,
}

#[derive(Debug, Serialize)]
struct AcpiVramReadResult {
    device_id: u32,
    extra_input_len: usize,
    output_size: usize,
    bytes: Option<String>,
    unit_mb: Option<u32>,
    options: Option<Vec<u16>>,
    memory: Option<u32>,
    decode_error: Option<String>,
    error: Option<String>,
}

#[derive(Debug, Serialize)]
struct SourceModelFlags {
    ally: bool,
    tuf: bool,
    vivo_zen_pro: bool,
    duo: bool,
    g14_amd: bool,
    no_aura: bool,
    media_keys: bool,
    amd_igpu: bool,
    only_ai_max: bool,
}

#[derive(Debug, Serialize)]
struct SourceHardwareFlags {
    all_amd_ppt: bool,
    nvidia_gpu: bool,
}

#[derive(Debug, Serialize)]
struct ProbeReport {
    identity: ModelIdentity,
    profile: ModelProfile,
    source_model_flags: SourceModelFlags,
    source_hardware_flags: SourceHardwareFlags,
    acpi: AcpiProbe,
    acpi_error: Option<String>,
    acpi_reads: Vec<AcpiReadResult>,
    acpi_curve_reads: Vec<AcpiRawReadResult>,
    acpi_fan_extra_reads: Vec<AcpiRawReadResult>,
    acpi_vram_read: Option<AcpiVramReadResult>,
    config_path: Option<String>,
    config_keys: Option<Vec<String>>,
    config_error: Option<String>,
}

fn argument(name: &str) -> Option<String> {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == name {
            return args.next();
        }
    }
    None
}

fn has_flag(name: &str) -> bool {
    std::env::args().any(|arg| arg == name)
}

fn known_read_results(backend: &impl ReadOnlyAcpi) -> Vec<AcpiReadResult> {
    let known = [
        ("battery_discharge", DeviceId::BATTERY_DISCHARGE),
        ("cpu_fan", DeviceId::CPU_FAN),
        ("gpu_fan", DeviceId::GPU_FAN),
        ("mid_fan", DeviceId::MID_FAN),
        ("performance_mode", DeviceId::PERFORMANCE_MODE),
        ("gpu_eco_rog", DeviceId::GPU_ECO_ROG),
        ("gpu_mux_rog", DeviceId::GPU_MUX_ROG),
        ("gpu_display_connect", DeviceId::GPU_DISPLAY_CONNECT),
        (
            "screen_overdrive_support",
            DeviceId::SCREEN_OVERDRIVE_SUPPORT,
        ),
        ("cores_cpu", DeviceId::CORES_CPU),
        ("cores_max", DeviceId::CORES_MAX),
        ("cores_min", DeviceId::CORES_MIN),
        ("battery_limit", DeviceId::BATTERY_LIMIT),
        ("gpu_xg_connected", DeviceId::GPU_XG_CONNECTED),
        ("gpu_xg", DeviceId::GPU_XG),
        ("gpu_eco_vivo", DeviceId::GPU_ECO_VIVO),
        ("gpu_mux_vivo", DeviceId::GPU_MUX_VIVO),
        ("status_mode", DeviceId::STATUS_MODE),
        ("power_saving_mode", DeviceId::POWER_SAVING_MODE),
        ("vivobook_mode", DeviceId::VIVOBOOK_MODE),
        ("temp_cpu", DeviceId::TEMP_CPU),
        ("temp_gpu", DeviceId::TEMP_GPU),
        ("gpu_power", DeviceId::GPU_POWER),
        ("gpu_base", DeviceId::GPU_BASE),
        ("ppt_total", DeviceId::PPT_TOTAL),
        ("ppt_gpu_cpu", DeviceId::PPT_GPU_CPU),
        ("ppt_temp", DeviceId::PPT_TEMP),
        ("ppt_cross", DeviceId::PPT_CROSS),
        ("ppt_apu_slow", DeviceId::PPT_APU_SLOW),
        ("ppt_edc", DeviceId::PPT_EDC),
        ("ppt_tdc", DeviceId::PPT_TDC),
        ("ppt_apu_sustained", DeviceId::PPT_APU_SUSTAINED),
        ("ppt_cpu", DeviceId::PPT_CPU),
        ("ppt_total_slow", DeviceId::PPT_TOTAL_SLOW),
        ("ppt_gpu_boost", DeviceId::PPT_GPU_BOOST),
        ("ppt_apu_fast", DeviceId::PPT_APU_FAST),
        ("ppt_gpu_temp", DeviceId::PPT_GPU_TEMP),
        ("apu_mem", DeviceId::APU_MEM),
    ];

    known
        .into_iter()
        .map(|(name, device)| match backend.read_dsts(device) {
            Ok(bytes) => {
                let device_value = dsts_device_value(&bytes);
                let supported = match name {
                    "mid_fan" => dsts_mid_fan_supported(&bytes),
                    _ => dsts_is_supported(&bytes),
                };
                let fan_value = match name {
                    "cpu_fan" | "gpu_fan" => dsts_fan_value(&bytes).ok(),
                    _ => None,
                };
                let battery_discharge_centi = match name {
                    "battery_discharge" => dsts_battery_discharge_centi(&bytes).ok().flatten(),
                    _ => None,
                };
                let external_display_connected = match name {
                    "gpu_display_connect" => dsts_external_display_connected(&bytes).ok(),
                    _ => None,
                };
                let overdrive_supported = match name {
                    "screen_overdrive_support" => dsts_overdrive_supported(&bytes).ok(),
                    _ => None,
                };
                let xg_connected = match name {
                    "gpu_xg_connected" => dsts_xg_connected(&bytes).ok(),
                    _ => None,
                };
                let cores = match name {
                    "cores_cpu" | "cores_max" | "cores_min" => dsts_cores(&bytes).ok().flatten(),
                    _ => None,
                };
                let apu_memory = match name {
                    "apu_mem" => dsts_apu_memory(&bytes).ok().flatten(),
                    _ => None,
                };
                let decode_error = device_value
                    .as_ref()
                    .err()
                    .map(ToString::to_string)
                    .or_else(|| supported.as_ref().err().map(ToString::to_string));

                AcpiReadResult {
                    name: String::from(name),
                    device_id: device.raw(),
                    bytes: Some(format_bytes(&bytes)),
                    device_value: device_value.ok(),
                    supported: supported.ok(),
                    fan_value,
                    battery_discharge_centi,
                    external_display_connected,
                    overdrive_supported,
                    xg_connected,
                    cores,
                    apu_memory,
                    decode_error,
                    error: None,
                }
            }
            Err(error) => AcpiReadResult {
                name: String::from(name),
                device_id: device.raw(),
                bytes: None,
                device_value: None,
                supported: None,
                fan_value: None,
                battery_discharge_centi: None,
                external_display_connected: None,
                overdrive_supported: None,
                xg_connected: None,
                cores: None,
                apu_memory: None,
                decode_error: None,
                error: Some(error.to_string()),
            },
        })
        .collect()
}

fn curve_read_results(backend: &impl ReadOnlyAcpi) -> Vec<AcpiRawReadResult> {
    let known = [
        ("cpu_fan_curve", FanDevice::Cpu),
        ("gpu_fan_curve", FanDevice::Gpu),
        ("mid_fan_curve", FanDevice::Mid),
    ];

    [0, 1, 2]
        .into_iter()
        .flat_map(|mode| {
            known
                .into_iter()
                .map(move |(name, fan)| match backend.read_fan_curve(fan, mode) {
                    Ok(bytes) => AcpiRawReadResult {
                        name: format!("{name}_mode{mode}"),
                        device_id: fan.curve_device().raw(),
                        mode: Some(mode),
                        status: fan_curve_status_for_mode(mode),
                        bytes: Some(format_bytes(&bytes)),
                        decoded_hysteresis: None,
                        error: None,
                    },
                    Err(error) => AcpiRawReadResult {
                        name: format!("{name}_mode{mode}"),
                        device_id: fan.curve_device().raw(),
                        mode: Some(mode),
                        status: fan_curve_status_for_mode(mode),
                        bytes: None,
                        decoded_hysteresis: None,
                        error: Some(error.to_string()),
                    },
                })
        })
        .collect()
}

fn fan_extra_read_results(backend: &impl ReadOnlyAcpi) -> Vec<AcpiRawReadResult> {
    let mut results = Vec::new();
    for (name, fan) in [
        ("cpu_fan_floor", FanDevice::Cpu),
        ("gpu_fan_floor", FanDevice::Gpu),
        ("mid_fan_floor", FanDevice::Mid),
    ] {
        let result = match backend.read_fan_floor(fan) {
            Ok(bytes) => AcpiRawReadResult {
                name: String::from(name),
                device_id: fan.floor_device().raw(),
                mode: None,
                status: 0,
                bytes: Some(format_bytes(&bytes)),
                decoded_hysteresis: None,
                error: None,
            },
            Err(error) => AcpiRawReadResult {
                name: String::from(name),
                device_id: fan.floor_device().raw(),
                mode: None,
                status: 0,
                bytes: None,
                decoded_hysteresis: None,
                error: Some(error.to_string()),
            },
        };
        results.push(result);
    }

    let hysteresis = match backend.read_fan_hysteresis() {
        Ok(bytes) => AcpiRawReadResult {
            name: String::from("fan_hysteresis"),
            device_id: DeviceId::FAN_HYSTERESIS.raw(),
            mode: None,
            status: 0,
            decoded_hysteresis: dsts_fan_hysteresis(&bytes).ok().flatten(),
            bytes: Some(format_bytes(&bytes)),
            error: None,
        },
        Err(error) => AcpiRawReadResult {
            name: String::from("fan_hysteresis"),
            device_id: DeviceId::FAN_HYSTERESIS.raw(),
            mode: None,
            status: 0,
            bytes: None,
            decoded_hysteresis: None,
            error: Some(error.to_string()),
        },
    };
    results.push(hysteresis);
    results
}

fn vram_read_result(backend: &impl ReadOnlyAcpi) -> AcpiVramReadResult {
    const EXTRA_INPUT_LEN: usize = 8;
    const OUTPUT_SIZE: usize = 64;

    match backend.read_dsts_large(DeviceId::VRAM_MEM, EXTRA_INPUT_LEN, OUTPUT_SIZE) {
        Ok(bytes) => {
            let options = dsts_vram_options(&bytes);
            let memory = dsts_vram_memory(&bytes);
            let decode_error = options
                .as_ref()
                .err()
                .map(ToString::to_string)
                .or_else(|| memory.as_ref().err().map(ToString::to_string));
            let (unit_mb, options) = options
                .ok()
                .map_or((None, None), |(unit, values)| (Some(unit), Some(values)));

            AcpiVramReadResult {
                device_id: DeviceId::VRAM_MEM.raw(),
                extra_input_len: EXTRA_INPUT_LEN,
                output_size: OUTPUT_SIZE,
                bytes: Some(format_bytes(&bytes)),
                unit_mb,
                options,
                memory: memory.ok(),
                decode_error,
                error: None,
            }
        }
        Err(error) => AcpiVramReadResult {
            device_id: DeviceId::VRAM_MEM.raw(),
            extra_input_len: EXTRA_INPUT_LEN,
            output_size: OUTPUT_SIZE,
            bytes: None,
            unit_mb: None,
            options: None,
            memory: None,
            decode_error: None,
            error: Some(error.to_string()),
        },
    }
}

fn source_model_flags(identity: &ModelIdentity) -> SourceModelFlags {
    SourceModelFlags {
        ally: identity.is_ally(),
        tuf: identity.is_tuf(),
        vivo_zen_pro: identity.is_vivo_zen_pro(),
        duo: identity.is_duo(),
        g14_amd: identity.is_g14_amd(),
        no_aura: identity.no_aura(),
        media_keys: identity.media_keys(),
        amd_igpu: identity.is_amd_igpu(),
        only_ai_max: identity.is_only_ai_max(),
    }
}

fn source_hardware_flags(
    identity: &ModelIdentity,
    reads: &[AcpiReadResult],
) -> SourceHardwareFlags {
    let is_supported = |name: &str| {
        reads
            .iter()
            .find(|read| read.name == name)
            .and_then(|read| read.supported)
            .unwrap_or(false)
    };
    let gpu_eco_name = if identity.is_vivo_zen_pro() {
        "gpu_eco_vivo"
    } else {
        "gpu_eco_rog"
    };
    let all_amd_ppt = is_all_amd_ppt(
        is_supported("ppt_cpu"),
        is_supported("ppt_gpu_boost"),
        identity.is_amd_igpu(),
    );
    SourceHardwareFlags {
        all_amd_ppt,
        nvidia_gpu: is_nvidia_gpu(all_amd_ppt, is_supported(gpu_eco_name), identity.is_ally()),
    }
}

fn main() {
    let identity = ModelIdentity::new(
        argument("--model").unwrap_or_else(|| String::from("unknown")),
        argument("--bios").unwrap_or_else(|| String::from("unknown")),
    );
    let profile = resolve_profile(identity.clone());
    let source_model_flags = source_model_flags(&identity);
    let (acpi, acpi_error, acpi_reads, acpi_curve_reads, acpi_fan_extra_reads, acpi_vram_read) =
        match open_read_only() {
            Ok(backend) => {
                let probe = backend.probe();
                let (acpi, acpi_error) = match probe {
                    Ok(probe) => (probe, None),
                    Err(error) => (AcpiProbe::unsupported(), Some(error.to_string())),
                };
                let reads = if has_flag("--read-known") {
                    known_read_results(&backend)
                } else {
                    Vec::new()
                };
                let curve_reads = if has_flag("--read-curves") {
                    curve_read_results(&backend)
                } else {
                    Vec::new()
                };
                let fan_extra_reads = if has_flag("--read-fan-extras") {
                    fan_extra_read_results(&backend)
                } else {
                    Vec::new()
                };
                let vram_read = if has_flag("--read-vram") {
                    Some(vram_read_result(&backend))
                } else {
                    None
                };
                (
                    acpi,
                    acpi_error,
                    reads,
                    curve_reads,
                    fan_extra_reads,
                    vram_read,
                )
            }
            Err(error) => (
                AcpiProbe::unsupported(),
                Some(error.to_string()),
                Vec::new(),
                Vec::new(),
                Vec::new(),
                None,
            ),
        };

    let config_path = argument("--config");
    let (config_keys, config_error) = match config_path.as_deref() {
        Some(path) => match std::fs::read_to_string(path) {
            Ok(contents) => match LegacyConfig::parse(&contents) {
                Ok(config) => (Some(config.keys().map(String::from).collect()), None),
                Err(error) => (None, Some(error.to_string())),
            },
            Err(error) => (None, Some(error.to_string())),
        },
        None => (None, None),
    };

    let source_hardware_flags = source_hardware_flags(&identity, &acpi_reads);
    let report = ProbeReport {
        identity,
        profile,
        source_model_flags,
        source_hardware_flags,
        acpi,
        acpi_error,
        acpi_reads,
        acpi_curve_reads,
        acpi_fan_extra_reads,
        acpi_vram_read,
        config_path,
        config_keys,
        config_error,
    };

    println!(
        "{}",
        serde_json::to_string_pretty(&report).expect("report must serialize")
    );
}
