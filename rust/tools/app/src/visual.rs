//! `VisualControl.SetVisual` / `RunSplendid`：运行 ASUS 驱动自带的 AsusSplendid.exe。
//! 它只报告是否接受命令，不报告屏幕状态，所以结果由用户目视确认。

use crate::t;
use asus_model::ModelIdentity;
use asus_planner::display::native::ColorStatus;
use asus_planner::display::visual::{
    SplendidAvailability, SplendidCall, SplendidDispatch, SplendidResult, VisualObservation,
    VisualOptions, VisualSetting, classify_splendid_output, set_visual, splendid_calls,
};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// `GetVisualModes`，顺序与界面一致。
pub const MODES: [i32; 10] = [11, 21, 22, 23, 24, 25, 13, 17, E_READING, 18];
const E_READING: i32 = 212;

/// 确认文字里的名称，与界面列表用同一译名。
pub fn name(mode: usize) -> String {
    match mode {
        0 => t!("Default", "預設", "默认"),
        1 => t!("Racing", "競速", "竞速"),
        2 => t!("Scenery", "風景", "风景"),
        3 => "RTS/RPG".into(),
        4 => "FPS".into(),
        5 => t!("Cinema", "電影", "电影"),
        6 => "Vivid".into(),
        7 => t!("Eyecare", "護眼", "护眼"),
        8 => "E-Reading".into(),
        _ => t!("Disabled", "停用", "停用"),
    }
}
/// `GetTemperatures`。
pub const TEMPERATURES: [i32; 7] = [0, 15, 30, 50, 70, 85, 100];

/// `IsEReading`：E-Reading 需要 ASUS 的单色 ICC 配置。源码缺少时会下载安装，这里只检查。
pub fn available(mode: usize) -> bool {
    MODES[mode] != E_READING
        || std::env::var_os("ProgramData").is_some_and(|data| {
            PathBuf::from(data)
                .join(r"ASUS\GameVisual\Asus_Monochrome.icm")
                .is_file()
        })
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
    let path = asus_folder()?.join("AsusSplendid.exe");
    path.is_file().then_some(path)
}

fn run(
    path: &PathBuf,
    call: SplendidCall,
    model: &ModelIdentity,
) -> Result<SplendidResult, String> {
    let output = Command::new(path)
        .raw_arg(call.argument_text())
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|error| format!("AsusSplendid.exe: {error}"))?;
    let text = crate::text::decode_console(&output.stdout);
    Ok(classify_splendid_output(text.trim(), model))
}

pub fn set(model: &ModelIdentity, mode: usize, temperature: usize) -> Result<(), String> {
    let path = splendid_path().ok_or("AsusSplendid.exe is not installed")?;
    let setting = set_visual(
        VisualOptions {
            mode: MODES[mode],
            white_balance: TEMPERATURES[temperature],
            init: false,
            amd: true,
        },
        VisualObservation {
            // HDR 时驱动会自行拒绝；这里只跑一次用户明确要求的命令。
            force_visual: true,
            color: Ok(ColorStatus::default()),
            refresh_rate: None,
            administrator: false,
            ereading_profile_exists: available(mode),
        },
        model,
    );
    let VisualSetting::Apply { call, .. } = setting else {
        return Err(format!("unexpected plan {setting:?}"));
    };
    let availability = SplendidAvailability {
        oled: false,
        amd: true,
        amd_oled_optimization: false,
        internal_display: true,
        external_display: false,
        splendid_available: true,
    };
    let SplendidDispatch::Calls(calls) = splendid_calls(call, availability, model) else {
        return Err(String::from("the built-in screen is off"));
    };
    let init = SplendidCall {
        command: 10,
        params: [None; 3],
    };
    for call in calls {
        let mut result = run(&path, call, model)?;
        if result == SplendidResult::NeedsInit {
            run(&path, init, model)?;
            result = run(&path, call, model)?;
        }
        if result != SplendidResult::Done {
            return Err(format!("AsusSplendid.exe answered {result:?}"));
        }
    }
    Ok(())
}
