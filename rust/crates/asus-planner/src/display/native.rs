//! `app/Display/ScreenNative.cs` 的屏幕和 GDI 模式选择，
//! `ScreenCCD.cs` 的 HDR/ACM 判定，及 `DisplayNative.cs` 所用参数。
//! 枚举、Win32 互操作以及 GDI/CCD 缓冲区的实际分配由调用方负责。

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
    TargetName,
    AdvancedColor,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ColorPath<'a> {
    pub target: Option<Target<'a>>,
    pub color: Option<AdvancedColor>,
}

pub fn get_hdr_status(
    paths: &[ColorPath<'_>],
    saved_internal_name: Option<&str>,
) -> Result<ColorStatus, ColorLookupError> {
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
