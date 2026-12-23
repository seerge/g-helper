//! `ReadSensorsOverlay` 的 AMD 功耗拆分门、`DisposeGpuControl`、`UnloadNvAPI`
//! 与 `KillGPUApps` 的进程选择规则。
/// `UnloadNvAPI` 最多调用 `GeneralApi.Unload` 的次数。
pub const NVAPI_UNLOAD_MAX_ATTEMPTS: u32 = 32;

/// 循环调用 `unload`，首次失败即停；返回成功次数。
pub fn unload_nvapi(mut unload: impl FnMut() -> bool) -> u32 {
    let mut count = 0;
    for _ in 0..NVAPI_UNLOAD_MAX_ATTEMPTS {
        if !unload() {
            break;
        }
        count += 1;
    }
    count
}

/// `AmdGpuControl.KillGPUApps` 不结束的进程名（比较前先转小写）。
pub const AMD_IMMUNE_PROCESS_NAMES: [&str; 7] = [
    "svchost", "system", "ntoskrnl", "csrss", "winlogon", "wininit", "smss",
];

/// `Path.GetFileNameWithoutExtension`：去掉目录（`\` 或 `/`）和最后一个扩展名。
fn file_stem(name: &str) -> &str {
    let file = name.rsplit(['\\', '/']).next().unwrap_or(name);
    match file.rfind('.') {
        Some(dot) => &file[..dot],
        None => file,
    }
}

/// `AmdGpuControl.KillGPUApps`：ADL `SwitchableGraphics_Applications_Get` 返回的
/// (strFileName, iGPUAffinity) 中，只结束亲和性为 1 的程序，按名称结束，跳过系统进程。
/// ADL 调用失败时调用方什么都不做。
pub fn amd_kill_targets<'a>(apps: &[(&'a str, u32)]) -> Vec<&'a str> {
    apps.iter()
        .filter(|(_, affinity)| *affinity == 1)
        .map(|(name, _)| file_stem(name))
        .filter(|name| !AMD_IMMUNE_PROCESS_NAMES.contains(&name.to_lowercase().as_str()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amd_kill_targets_keep_affinity_one_and_skip_immune_names() {
        assert_eq!(
            amd_kill_targets(&[
                ("C:\\Games\\game.exe", 1),
                ("browser.exe", 0),
                ("SvcHost.exe", 1),
                ("tool.v2.exe", 1),
                ("plain", 1),
            ]),
            ["game", "tool.v2", "plain"]
        );
        assert!(amd_kill_targets(&[]).is_empty());
    }

    #[test]
    fn unload_nvapi_stops_at_first_failure_and_caps_at_32() {
        let mut calls = 0;
        assert_eq!(
            unload_nvapi(|| {
                calls += 1;
                true
            }),
            32
        );
        assert_eq!(calls, 32);

        let mut calls = 0;
        assert_eq!(
            unload_nvapi(|| {
                calls += 1;
                calls <= 3
            }),
            3
        );
        assert_eq!(calls, 4);
    }
}
