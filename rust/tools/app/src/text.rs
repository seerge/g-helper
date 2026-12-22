//! 由 Rust 生成的界面文字：英文、繁体中文、简体中文；其他语言用 G-Helper 的译文。
//! 译文按英文原文查找，所以源码已有的文字要照抄，改一个字母就查不到。`.slint` 里的文字走
//! `lang/` 下的翻译文件。
#![cfg_attr(not(windows), allow(dead_code))]

use std::sync::atomic::{AtomicU8, Ordering};

static LANGUAGE: AtomicU8 = AtomicU8::new(0);
/// 当前语言在 `WORDS` 里的列；0 是英文原文。
static COLUMN: AtomicU8 = AtomicU8::new(0);
/// 由 `lang/generate.py` 生成：第一行是语言，第一列是英文原文。
const WORDS: &str = include_str!("../lang/words.tsv");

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
}

/// 译文文件夹的名称，按优先次序；空的跳过。
pub fn translations(locale: &str) -> [&str; 3] {
    let language = locale.split('-').next().unwrap_or_default();
    let regional = match (Language::from_locale(locale), language) {
        (Language::Traditional, _) => "zh-TW",
        (Language::Simplified, _) => "zh-CN",
        (_, "cs") => "cs-CZ",
        (_, "pt") if locale != "pt-BR" => "pt-PT",
        _ => "",
    };
    [regional, locale, language]
}

pub fn select(locale: &str) {
    LANGUAGE.store(Language::from_locale(locale) as u8, Ordering::Relaxed);
    COLUMN.store(column(locale), Ordering::Relaxed);
}

fn column(locale: &str) -> u8 {
    let languages = || WORDS.lines().next().unwrap_or_default().split('\t');
    let names = translations(locale);
    let mut names = names.iter().filter(|name| !name.is_empty());
    let found = names.find_map(|name| languages().position(|language| language == *name));
    found.map_or(0, |column| column as u8)
}

/// G-Helper 对这段英文的译文；英文、中文界面和没有译文时为 None。
pub fn translated(english: &str) -> Option<&'static str> {
    look_up(COLUMN.load(Ordering::Relaxed), english)
}

fn look_up(column: u8, english: &str) -> Option<&'static str> {
    if column == 0 {
        return None;
    }
    let mut rows = WORDS.lines().map(|row| row.split('\t'));
    let mut row = rows.find_map(|mut row| (row.next() == Some(english)).then_some(row))?;
    row.nth(usize::from(column) - 1)
        .filter(|text| !text.is_empty())
}

/// 源码的提示写法：名称后面接 `Strings.On` 或 `Strings.Off`。
pub fn switched(name: &str, on: bool) -> String {
    format!("{name} {}", on_or_off(on))
}

pub fn on_or_off(on: bool) -> String {
    if on {
        crate::t!("On", "開啟", "开启")
    } else {
        crate::t!("Off", "關閉", "关闭")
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
            $crate::text::Language::English => {
                $crate::text::translated($en).map_or_else(|| format!($en), String::from)
            }
            $crate::text::Language::Traditional => format!($tw),
            $crate::text::Language::Simplified => format!($cn),
        }
    };
}

#[cfg(test)]
mod tests {
    use super::Language::{self, *};
    use super::{WORDS, column, look_up};

    #[test]
    fn other_languages_use_the_translations_of_the_source() {
        let shown = |locale: &str, text| look_up(column(locale), text);
        assert_eq!(shown("de-DE", "Balanced"), Some("Ausbalanciert"));
        assert_eq!(shown("de-AT", "Unmuted"), Some("Laut"));
        assert!(shown("pt-BR", "Charging").is_some());
        assert_ne!(column("pt-BR"), column("pt-PT"));
        assert_eq!(column("cs"), column("cs-CZ"));
        for locale in ["en-US", "zh-TW", "zh-CN", "sv-SE"] {
            assert_eq!(shown(locale, "Balanced"), None, "{locale}");
        }
        assert_eq!(shown("de-DE", "not in the source"), None);
        let columns = |row: &str| row.split('\t').count();
        let expected = columns(WORDS.lines().next().unwrap());
        assert!(WORDS.lines().all(|row| columns(row) == expected));
    }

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
