//! `VisualControl`：运行 ASUS 驱动自带的 AsusSplendid.exe。
//! 它只报告是否接受命令，不报告屏幕状态，所以结果由用户目视确认。

use crate::control::Control;
use crate::windows_settings::{color_status, external_display, laptop_screen, read_refresh_rates};
use crate::{oled_power, t};
use asus_model::ModelIdentity;
use asus_planner::display::visual::{
    RetryState, SettingKind, SplendidAvailability, SplendidCall, SplendidDispatch, SplendidResult,
    VisualObservation, VisualOptions, VisualSetting, classify_splendid_output, dimming_call,
    dimming_followup, gamut_modes, set_gamut, set_visual, setting_followup, splendid_calls,
    visual_modes,
};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const E_READING: i32 = 212;
/// `GetTemperatures`。
pub const TEMPERATURES: [i32; 7] = [0, 15, 30, 50, 70, 85, 100];

/// `GetVisualModes` 的编号，顺序与界面一致。
pub fn modes(model: &ModelIdentity) -> Vec<i32> {
    visual_modes(model).iter().map(|(mode, _)| *mode).collect()
}

/// 与界面列表用同一译名。
pub fn name(mode: i32) -> String {
    match mode {
        1 | 11 => t!("Default", "預設", "默认"),
        21 => t!("Racing", "競速", "竞速"),
        22 => t!("Scenery", "風景", "风景"),
        23 => "RTS/RPG".into(),
        24 => "FPS".into(),
        25 => t!("Cinema", "電影", "电影"),
        2 | 13 => "Vivid".into(),
        6 => t!("Manual", "手動", "手动"),
        7 | 17 => t!("Eyecare", "護眼", "护眼"),
        E_READING => "E-Reading".into(),
        _ => t!("Disabled", "停用", "停用"),
    }
}

/// `GetGameVisualPath`、`GetVivobookPath`：ASUS 色彩配置所在目录。
pub fn color_folder(model: &ModelIdentity) -> PathBuf {
    program_data(if model.is_vivo_zen_pro() {
        r"ASUS\ASUS System Control Interface\ASUSOptimization\Splendid"
    } else {
        GAME_VISUAL
    })
}

const GAME_VISUAL: &str = r"ASUS\GameVisual";

fn program_data(folder: &str) -> PathBuf {
    let data = std::env::var_os("ProgramData").map(PathBuf::from);
    data.unwrap_or_default().join(folder)
}

/// `GetGamutModes`：可选的色域；没有色彩配置时为空。
pub fn gamuts(model: &ModelIdentity) -> Vec<(i32, &'static str)> {
    let files = std::fs::read_dir(color_folder(model));
    let names: Vec<String> = files
        .into_iter()
        .flatten()
        .filter_map(|file| file.ok()?.file_name().into_string().ok())
        .filter(|name| name.to_ascii_lowercase().ends_with(".icm"))
        .collect();
    gamut_modes(model, &names.iter().map(String::as_str).collect::<Vec<_>>())
}

/// `DownloadAndExtractZip`：任何机型都解压到 `GetGameVisualPath`。
pub fn install_profiles(url: &str) -> Result<(), String> {
    let (server, path) = url
        .strip_prefix("https://")
        .and_then(|rest| rest.split_once('/'))
        .ok_or_else(|| url.to_owned())?;
    let archive = crate::updates::download(server, &format!("/{path}"))?;
    let folder = program_data(GAME_VISUAL);
    let failed = |error: std::io::Error| error.to_string();
    std::fs::create_dir_all(&folder).map_err(failed)?;
    let zip = folder.join("temp.zip");
    std::fs::write(&zip, archive).map_err(failed)?;
    let quoted = |path: &Path| path.to_string_lossy().replace('\'', "''");
    let result = crate::services::powershell(&format!(
        "Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
        quoted(&zip),
        quoted(&folder)
    ));
    std::fs::remove_file(&zip).map_err(failed)?;
    result
}

/// `IsEReading`：E-Reading 需要 ASUS 的单色 ICC 配置。
pub fn available(model: &ModelIdentity, mode: i32) -> bool {
    mode != E_READING || color_folder(model).join("Asus_Monochrome.icm").is_file()
}

/// `GetAsusPath`：ATKWMIACPIIO 驱动所在目录。
pub fn asus_folder() -> Option<PathBuf> {
    let image = crate::snapshot::registry_string(
        r"SYSTEM\CurrentControlSet\Services\ATKWMIACPIIO",
        "ImagePath",
    )?;
    let windows = PathBuf::from(std::env::var_os("SystemRoot")?);
    let image = image.trim_start_matches(r"\SystemRoot\");
    let driver = windows.join(image.trim_start_matches(r"\??\"));
    driver.parent().map(PathBuf::from)
}

pub fn splendid_path() -> Option<PathBuf> {
    static PATH: OnceLock<PathBuf> = OnceLock::new();
    if let Some(path) = PATH.get() {
        return Some(path.clone());
    }
    let path = asus_folder()?.join("AsusSplendid.exe");
    path.is_file().then(|| PATH.get_or_init(|| path).clone())
}

fn run_program(
    path: &Path,
    call: SplendidCall,
    model: &ModelIdentity,
) -> Result<SplendidResult, String> {
    let output = Command::new(path)
        .raw_arg(call.argument_text())
        .current_dir(path.parent().unwrap_or(path))
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|error| format!("AsusSplendid.exe: {error}"))?;
    let text = crate::text::decode_console(&output.stdout);
    let result = classify_splendid_output(text.trim(), model);
    if let Some(status) = result.active_gv_status() {
        let key = r"Software\ASUS\ARMOURY CRATE Service\GameVisual";
        let _ = crate::registry::set_dword(
            crate::registry::HKEY_CURRENT_USER,
            key,
            "ActiveGVStatus",
            status as u32,
        );
    }
    Ok(result)
}

/// 最近一次执行时，AMD 的 OLED 省电挡住了画面设置。
static OLED_OPTIMIZATION: AtomicBool = AtomicBool::new(false);
static RETRY: Mutex<Option<RetryState>> = Mutex::new(None);

/// AMD 的 OLED 省电开着，要先关掉才能调整画面。
pub fn blocked_by_amd() -> bool {
    OLED_OPTIMIZATION.load(Ordering::Acquire)
}

/// `DisableOledPowerOptimization`。
pub fn stop_amd_block() -> Result<(), String> {
    if !oled_power::disable() {
        return Err("PowerSettingCapabilities".to_owned());
    }
    OLED_OPTIMIZATION.store(false, Ordering::Release);
    Ok(())
}

fn retry() -> RetryState {
    let retry = RETRY.lock().unwrap_or_else(PoisonError::into_inner);
    retry.unwrap_or_default()
}

fn keep_retry(state: RetryState) {
    *RETRY.lock().unwrap_or_else(PoisonError::into_inner) = Some(state);
}

impl Control {
    /// `RunSplendid`：双屏机型先送另一块屏的命令，结果以最后一条为准。
    fn splendid(&self, call: SplendidCall) -> Result<SplendidResult, String> {
        let oled = self.is_oled();
        let path = splendid_path();
        let blocked = oled && self.cpu.amd && oled_power::enabled();
        OLED_OPTIMIZATION.store(blocked, Ordering::Release);
        let availability = SplendidAvailability {
            oled,
            amd: self.cpu.amd,
            amd_oled_optimization: blocked,
            internal_display: laptop_screen().is_some(),
            external_display: external_display(),
            splendid_available: path.is_some(),
        };
        let (Some(path), SplendidDispatch::Calls(calls)) =
            (path, splendid_calls(call, availability, &self.model))
        else {
            // 源码在这些情况下什么也不做。
            return Ok(SplendidResult::Done);
        };
        let mut result = SplendidResult::Done;
        for call in calls {
            result = run_program(&path, call, &self.model)?;
        }
        Ok(result)
    }

    /// 被拒绝时改回默认值；第一次要求初始化时先初始化再重试。
    fn splendid_setting(&self, kind: SettingKind, call: SplendidCall) -> Result<(), String> {
        let result = self.splendid(call)?;
        let next = setting_followup(kind, call, result, retry(), self.administrator, &self.model);
        keep_retry(next.state);
        let mut last = result;
        for call in next.calls {
            last = self.splendid(call)?;
        }
        if result == SplendidResult::Refused || last != SplendidResult::Done {
            return Err(format!("AsusSplendid.exe answered {result:?}"));
        }
        Ok(())
    }

    /// `SetVisual`。HDR 开着或内屏关着时不执行，除非用户点开过。
    pub fn set_visual(&self, mode: i32, temperature: i32, init: bool) -> Result<(), String> {
        match self.visual_setting(mode, temperature, init) {
            VisualSetting::Apply { call, .. } => self.splendid_setting(SettingKind::Visual, call),
            _ => Ok(()),
        }
    }

    /// E-Reading 缺少色彩配置，而且现在就能写入（没有 HDR，内屏开着）。
    pub fn visual_needs_admin(&self, mode: i32, temperature: i32) -> bool {
        matches!(
            self.visual_setting(mode, temperature, false),
            VisualSetting::Apply {
                ereading_needs_admin: true,
                ..
            }
        )
    }

    fn visual_setting(&self, mode: i32, temperature: i32, init: bool) -> VisualSetting {
        let options = VisualOptions {
            mode,
            white_balance: temperature,
            init,
            amd: self.cpu.amd,
        };
        let observed = VisualObservation {
            force_visual: self.force_visual.load(Ordering::Acquire),
            color: Ok(color_status()),
            refresh_rate: read_refresh_rates().map(|(current, _)| current as i32),
            administrator: self.administrator,
            ereading_profile_exists: available(&self.model, mode),
        };
        set_visual(options, observed, &self.model)
    }

    /// `SetGamut`。源码的 `InitGamut` 没有调用者，所以启动时不恢复色域。
    pub fn write_gamut(&self, mode: Option<i32>) -> Result<(), String> {
        set_gamut(mode, false, &self.model).map_or(Ok(()), |setting| {
            self.splendid_setting(SettingKind::Gamut, setting.call)
        })
    }

    /// `SetBrightness` 的计时器到时后执行：OLED 调光。
    pub fn write_dimming(&self) -> Result<(), String> {
        self.gate()?;
        let call = dimming_call(self.dimming().get(), &self.model);
        let result = self.splendid(call)?;
        let next = dimming_followup(call, result, retry());
        keep_retry(next.state);
        let mut last = result;
        for call in next.calls {
            last = self.splendid(call)?;
        }
        if last == SplendidResult::Done {
            Ok(())
        } else {
            Err(format!("AsusSplendid.exe answered {last:?}"))
        }
    }
}
