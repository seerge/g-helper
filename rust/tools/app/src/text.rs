//! 由 Rust 生成的界面文字：英文、繁体中文、简体中文。`.slint` 里的文字走
//! `lang/` 下的翻译文件。
#![cfg_attr(not(windows), allow(dead_code))]

use std::sync::atomic::{AtomicU8, Ordering};

static LANGUAGE: AtomicU8 = AtomicU8::new(0);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Language {
    English,
    Traditional,
    Simplified,
}

impl Language {
    /// Windows 的区域名称，例如 `zh-TW`、`zh-Hant-HK`、`en-US`。
    pub fn from_locale(locale: &str) -> Self {
        let locale = locale.to_ascii_lowercase();
        if !locale.starts_with("zh") {
            return Self::English;
        }
        if ["hant", "tw", "hk", "mo"]
            .iter()
            .any(|s| locale.contains(s))
        {
            Self::Traditional
        } else {
            Self::Simplified
        }
    }

    pub fn current() -> Self {
        match LANGUAGE.load(Ordering::Relaxed) {
            1 => Self::Traditional,
            2 => Self::Simplified,
            _ => Self::English,
        }
    }

    pub fn select(self) {
        LANGUAGE.store(self as u8, Ordering::Relaxed);
    }
}

/// 汉字的替代字体，按优先次序。界面字体缺字时（例如英文界面里的中文路径）用它们。
/// 不指定时 DirectWrite 只给一种，可能是日文字体：字形不对，缺的字显示为空白。
/// 界面不是中日韩语言时，按 Windows 的地区设置决定先用哪一种。
pub fn han_fonts(locale: &str, region: &str) -> [&'static str; 4] {
    const TW: &str = "Microsoft JhengHei UI";
    const CN: &str = "Microsoft YaHei UI";
    const JA: &str = "Yu Gothic UI";
    const KO: &str = "Malgun Gothic";
    for name in [locale, region] {
        match (Language::from_locale(name), name.get(..2)) {
            (Language::Traditional, _) => return [TW, CN, JA, KO],
            (Language::Simplified, _) => return [CN, TW, JA, KO],
            (_, Some("ja")) => return [JA, CN, TW, KO],
            (_, Some("ko")) => return [KO, CN, TW, JA],
            _ => {}
        }
    }
    [CN, TW, JA, KO]
}

/// 命令行程序的输出。自带程序多用 UTF-8，Windows 自己的工具用控制台代码页
/// （繁体中文 950、简体中文 936、日文 932），按 UTF-8 解会变成乱码。
#[cfg(windows)]
pub fn decode_console(bytes: &[u8]) -> String {
    use windows_sys::Win32::Globalization::GetOEMCP;
    decode(bytes, unsafe { GetOEMCP() })
}

#[cfg(windows)]
fn decode(bytes: &[u8], code_page: u32) -> String {
    use windows_sys::Win32::Globalization::MultiByteToWideChar;
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_owned();
    }
    // 双字节代码页的每个字符至少占一个字节，所以字节数就是足够的长度。
    let mut wide = vec![0u16; bytes.len()];
    let length = i32::try_from(bytes.len()).map_or(0, |length| unsafe {
        MultiByteToWideChar(
            code_page,
            0,
            bytes.as_ptr(),
            length,
            wide.as_mut_ptr(),
            length,
        )
    });
    if length <= 0 {
        return String::from_utf8_lossy(bytes).into_owned();
    }
    String::from_utf16_lossy(&wide[..length as usize])
}

/// `t!("English {x}", "繁體 {x}", "简体 {x}")`，变量用捕获形式。
#[macro_export]
macro_rules! t {
    ($en:literal, $tw:literal, $cn:literal) => {
        match $crate::text::Language::current() {
            $crate::text::Language::English => format!($en),
            $crate::text::Language::Traditional => format!($tw),
            $crate::text::Language::Simplified => format!($cn),
        }
    };
}

#[cfg(test)]
mod tests {
    use super::Language::{self, *};

    #[test]
    fn locale_selects_the_script() {
        for (locale, language) in [
            ("en-US", English),
            ("ja-JP", English),
            ("zh-TW", Traditional),
            ("zh-Hant-HK", Traditional),
            ("zh-CN", Simplified),
            ("zh-Hans-SG", Simplified),
        ] {
            assert_eq!(Language::from_locale(locale), language, "{locale}");
        }
    }

    #[test]
    fn han_fonts_follow_the_language_then_the_region() {
        use super::han_fonts;
        let first = |locale, region| han_fonts(locale, region)[0];
        assert_eq!(first("zh-TW", "zh-CN"), "Microsoft JhengHei UI");
        assert_eq!(first("zh-CN", "ja-JP"), "Microsoft YaHei UI");
        assert_eq!(first("ja-JP", "zh-CN"), "Yu Gothic UI");
        assert_eq!(first("en-US", "zh-HK"), "Microsoft JhengHei UI");
        assert_eq!(first("de-DE", "ja-JP"), "Yu Gothic UI");
        assert_eq!(first("en-US", "en-MY"), "Microsoft YaHei UI");
    }

    #[cfg(windows)]
    #[test]
    fn console_output_uses_the_code_page() {
        use super::decode;
        assert_eq!(decode("拒绝访问".as_bytes(), 936), "拒绝访问");
        assert_eq!(decode(&[0xBE, 0xDC, 0xBE, 0xF8], 936), "拒绝");
        assert_eq!(decode(&[0xA9, 0xDA, 0xB5, 0xB4], 950), "拒絕");
        assert_eq!(decode(&[0x8B, 0x91, 0x94, 0xDB], 932), "拒否");
        assert_eq!(decode(b"Access is denied", 950), "Access is denied");
    }
}
