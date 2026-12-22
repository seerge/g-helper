//! `app/Display/ScreenNative.cs` 的屏幕和 GDI 模式选择，
//! `ScreenCCD.cs` 的 HDR/ACM 判定，及 `DisplayNative.cs` 所用参数。
//! 枚举、Win32 互操作以及 GDI/CCD 缓冲区的实际分配由调用方负责。

pub const QDC_ONLY_ACTIVE_PATHS: u32 = 2;
pub const ENUM_CURRENT_SETTINGS: i32 = -1;
pub const DEFAULT_DEVICE: &str = r"\\.\DISPLAY1";
pub const CDS_UPDATEREGISTRY: u32 = 1;
pub const DEVMODE_SIZE: usize = 156;
const FREQUENCY_OFFSET: usize = 120;

pub const OUTPUT_EMBEDDED_DISPLAYPORT: i32 = 11;
pub const OUTPUT_INTERNAL: i32 = i32::MIN;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Target<'a> {
    pub technology: i32,
    pub friendly_name: Option<&'a str>,
}

impl Target<'_> {
    pub fn is_internal(self, saved_internal_name: Option<&str>) -> bool {
        matches!(
            self.technology,
            OUTPUT_INTERNAL | OUTPUT_EMBEDDED_DISPLAYPORT
        ) || self.friendly_name == saved_internal_name
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DisplayPath<'a> {
    /// None means target-name lookup failed.
    pub target: Option<Target<'a>>,
    /// None means source-name lookup failed.
    pub source_name: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LaptopScreen<'a> {
    pub save_internal_name: Option<&'a str>,
    pub device_name: Option<&'a str>,
}

pub fn find_laptop_screen<'a>(
    active_paths: &[DisplayPath<'a>],
    saved_internal_name: Option<&str>,
    primary_screen: Option<&'a str>,
) -> Option<LaptopScreen<'a>> {
    for path in active_paths {
        if let Some(target) = path
            .target
            .filter(|target| target.is_internal(saved_internal_name))
        {
            return Some(LaptopScreen {
                save_internal_name: target.friendly_name,
                device_name: match path.source_name {
                    Some(name) => extract_display(name),
                    None => primary_screen,
                },
            });
        }
    }
    None
}

pub fn extract_display(name: &str) -> Option<&str> {
    // String.IndexOf starts at UTF-16 index 4, after the GDI/UNC prefix.
    let mut utf16_index = 0;
    for (byte, ch) in name.char_indices() {
        if utf16_index >= 4 && ch == '\\' {
            return Some(&name[..byte]);
        }
        utf16_index += ch.len_utf16();
    }
    (utf16_index >= 4).then_some(name)
}

pub fn is_external_display_connected(
    target_modes: &[Option<Target<'_>>],
    saved: Option<&str>,
) -> bool {
    target_modes
        .iter()
        .flatten()
        .any(|target| !target.is_internal(saved))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AdvancedColor {
    pub flags: u32,
    pub bits_per_channel: i32,
}

impl AdvancedColor {
    pub fn status(self) -> ColorStatus {
        let enabled = self.flags & 2 != 0;
        let wide = self.flags & 4 != 0;
        ColorStatus {
            hdr: enabled && !wide,
            acm: enabled && wide && self.bits_per_channel > 8,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ColorStatus {
    pub hdr: bool,
    pub acm: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ColorLookupError {
    BufferSizes,
    TargetName,
    AdvancedColor,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ColorPaths<'a> {
    BufferSizesFailed,
    QueryFailed,
    Active(&'a [ColorPath<'a>]),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ColorPath<'a> {
    pub target: Option<Target<'a>>,
    pub color: Option<AdvancedColor>,
}

pub fn get_hdr_status(
    paths: ColorPaths<'_>,
    saved_internal_name: Option<&str>,
) -> Result<ColorStatus, ColorLookupError> {
    let paths = match paths {
        ColorPaths::BufferSizesFailed => return Err(ColorLookupError::BufferSizes),
        ColorPaths::QueryFailed => return Ok(ColorStatus::default()),
        ColorPaths::Active(paths) => paths,
    };
    for path in paths {
        let target = path.target.ok_or(ColorLookupError::TargetName)?;
        // CCD asks for color info even for an external path.
        let color = path.color.ok_or(ColorLookupError::AdvancedColor)?;
        if target.is_internal(saved_internal_name) {
            return Ok(color.status());
        }
    }
    Ok(ColorStatus::default())
}

pub fn is_hdr(paths: ColorPaths<'_>, saved_internal_name: Option<&str>) -> bool {
    get_hdr_status(paths, saved_internal_name).is_ok_and(|status| status.hdr)
}

/// A CCD device-info header stores LUID low/high halves followed by path ID.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PathId {
    pub adapter_low: u32,
    pub adapter_high: i32,
    pub id: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeviceInfo {
    SourceName,
    TargetName,
    AdvancedColor,
}

impl DeviceInfo {
    pub fn header(self, path: PathId) -> [u8; 20] {
        let (kind, size): (u32, u32) = match self {
            Self::SourceName => (1, 84),
            Self::TargetName => (2, 420),
            Self::AdvancedColor => (9, 32),
        };
        let mut bytes = [0; 20];
        bytes[0..4].copy_from_slice(&kind.to_le_bytes());
        bytes[4..8].copy_from_slice(&size.to_le_bytes());
        bytes[8..12].copy_from_slice(&path.adapter_low.to_le_bytes());
        bytes[12..16].copy_from_slice(&path.adapter_high.to_le_bytes());
        bytes[16..20].copy_from_slice(&path.id.to_le_bytes());
        bytes
    }
}

pub fn create_devmode() -> [u8; DEVMODE_SIZE] {
    let mut bytes = [0; DEVMODE_SIZE];
    bytes[36..38].copy_from_slice(&(DEVMODE_SIZE as u16).to_le_bytes());
    bytes
}

pub fn get_refresh_rate(current_mode: Option<&[u8; DEVMODE_SIZE]>) -> i32 {
    current_mode.map_or(-1, |mode| {
        i32::from_le_bytes(
            mode[FREQUENCY_OFFSET..FREQUENCY_OFFSET + 4]
                .try_into()
                .unwrap(),
        )
    })
}

/// Applies the exact DEVMODE field change after a fresh current-mode lookup.
/// A missing observation or an equal frequency suppresses the change.
pub fn set_refresh_rate(
    current_mode: Option<[u8; DEVMODE_SIZE]>,
    frequency: i32,
) -> Option<[u8; DEVMODE_SIZE]> {
    let mut mode = current_mode?;
    if get_refresh_rate(Some(&mode)) == frequency {
        return None;
    }
    mode[FREQUENCY_OFFSET..FREQUENCY_OFFSET + 4].copy_from_slice(&frequency.to_le_bytes());
    Some(mode)
}
