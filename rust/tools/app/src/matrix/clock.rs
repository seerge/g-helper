//! 时钟的日期格式：`DateTime.ToString(format)` 的自定义格式。

/// 本地时间；年月日按这个地区的历法，例如泰国用佛历。
#[derive(Clone, Copy, Debug, Default)]
pub struct Now {
    pub year: u32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    pub millisecond: u32,
}

/// 与系统语言有关的部分。
pub trait Culture {
    /// `ddd`、`dddd`、`MMM`、`MMMM`、`t`、`tt`、`g`、`:`、`/` 和各种时区写法 `z`、`zz`、`zzz`、`K`。
    fn part(&self, token: &str) -> String;
    /// 单个字母是预设格式，例如 `d` 是短日期。不认识的返回 None。
    fn standard(&self, letter: char) -> Option<String>;
}

/// 格式不成立时返回 None，与源码捕获 `FormatException` 的情形相同。
pub fn format(pattern: &str, now: &Now, culture: &dyn Culture) -> Option<String> {
    let mut letters = pattern.chars();
    match (letters.next(), letters.next()) {
        (None, _) => return None,
        (Some(letter), None) => {
            let pattern = culture.standard(letter)?;
            return custom(&pattern, now, culture);
        }
        _ => {}
    }
    custom(pattern, now, culture)
}

fn custom(pattern: &str, now: &Now, culture: &dyn Culture) -> Option<String> {
    let letters: Vec<char> = pattern.chars().collect();
    let mut text = String::new();
    let mut at = 0;
    while let Some(&letter) = letters.get(at) {
        let run = letters[at..]
            .iter()
            .take_while(|next| **next == letter)
            .count();
        let two = |value: u32| match run {
            1 => value.to_string(),
            _ => format!("{value:02}"),
        };
        let hour12 = (now.hour + 11) % 12 + 1;
        let mut used = run;
        match letter {
            'd' if run > 2 => text += &culture.part(if run == 3 { "ddd" } else { "dddd" }),
            'd' => text += &two(now.day),
            'M' if run > 2 => text += &culture.part(if run == 3 { "MMM" } else { "MMMM" }),
            'M' => text += &two(now.month),
            'y' if run <= 2 => text += &two(now.year % 100),
            'y' => text += &format!("{:0run$}", now.year),
            'h' => text += &two(hour12),
            'H' => text += &two(now.hour),
            'm' => text += &two(now.minute),
            's' => text += &two(now.second),
            'f' | 'F' => {
                if run > 7 {
                    return None;
                }
                let digits = format!("{:03}0000", now.millisecond);
                let digits = &digits[..run];
                if letter == 'f' {
                    text += digits;
                } else {
                    let digits = digits.trim_end_matches('0');
                    if digits.is_empty() && text.ends_with('.') {
                        text.pop();
                    }
                    text += digits;
                }
            }
            't' => text += &culture.part(if run == 1 { "t" } else { "tt" }),
            'g' => text += &culture.part("g"),
            'z' => text += &culture.part(["z", "zz", "zzz"][run.min(3) - 1]),
            'K' | ':' | '/' => {
                text += &culture.part(letter.encode_utf8(&mut [0; 4]));
                used = 1;
            }
            '\'' | '"' => {
                let mut rest = letters[at + 1..].iter();
                used = 1;
                loop {
                    used += 1;
                    match rest.next()? {
                        '\\' => {
                            text.push(*rest.next()?);
                            used += 1;
                        }
                        end if *end == letter => break,
                        inside => text.push(*inside),
                    }
                }
            }
            '\\' => {
                text.push(*letters.get(at + 1)?);
                used = 2;
            }
            '%' => {
                let next = letters.get(at + 1).filter(|next| **next != '%')?;
                text += &custom(&next.to_string(), now, culture)?;
                used = 2;
            }
            other => {
                text.push(other);
                used = 1;
            }
        }
        at += used;
    }
    Some(text)
}

#[cfg(windows)]
pub use windows_culture::{Windows, now};

#[cfg(windows)]
mod windows_culture {
    use super::{Culture, Now};
    use crate::snapshot::wide;
    use std::ptr::null;
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::Globalization::{
        GetDateFormatEx, GetLocaleInfoEx, GetTimeFormatEx, LOCALE_SDATE, LOCALE_SLONGDATE,
        LOCALE_SMONTHDAY, LOCALE_SSHORTDATE, LOCALE_SSHORTTIME, LOCALE_STIME, LOCALE_STIMEFORMAT,
        LOCALE_SYEARMONTH,
    };
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    use windows_sys::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};

    /// `TIME_ZONE_ID_DAYLIGHT`：正在用夏令时。
    const DAYLIGHT: u32 = 2;

    pub struct Windows;

    pub fn now() -> Now {
        let mut time = SYSTEMTIME::default();
        unsafe { GetLocalTime(&mut time) };
        let [year, month, day] = calendar(null(), &time);
        Now {
            year,
            month,
            day,
            hour: time.wHour.into(),
            minute: time.wMinute.into(),
            second: time.wSecond.into(),
            millisecond: time.wMilliseconds.into(),
        }
    }

    fn text(length: i32, buffer: &[u16]) -> String {
        String::from_utf16_lossy(&buffer[..usize::try_from(length - 1).unwrap_or(0)])
    }

    fn locale(kind: u32) -> String {
        let mut buffer = [0u16; 100];
        let size = buffer.len() as i32;
        let length = unsafe { GetLocaleInfoEx(null(), kind, buffer.as_mut_ptr(), size) };
        text(length, &buffer)
    }

    fn date(locale: *const u16, time: *const SYSTEMTIME, pattern: &str) -> String {
        let (pattern, mut buffer) = (wide(pattern), [0u16; 100]);
        let size = buffer.len() as i32;
        let (output, format) = (buffer.as_mut_ptr(), pattern.as_ptr());
        let length = unsafe { GetDateFormatEx(locale, 0, time, format, output, size, null()) };
        text(length, &buffer)
    }

    fn calendar(locale: *const u16, time: &SYSTEMTIME) -> [u32; 3] {
        let parts = [("yyyy", time.wYear), ("M", time.wMonth), ("d", time.wDay)];
        parts.map(|(pattern, gregorian)| {
            let number = date(locale, time, pattern).parse();
            number.unwrap_or(gregorian.into())
        })
    }

    /// 与 UTC 相差的分钟。
    fn offset() -> i32 {
        let mut zone = TIME_ZONE_INFORMATION::default();
        let kind = unsafe { GetTimeZoneInformation(&mut zone) };
        let season = if kind == DAYLIGHT {
            zone.DaylightBias
        } else {
            zone.StandardBias
        };
        -(zone.Bias + season)
    }

    impl Culture for Windows {
        fn part(&self, token: &str) -> String {
            let zone = |token: &str| {
                let minutes = offset();
                let sign = if minutes < 0 { '-' } else { '+' };
                let (hours, minutes) = (minutes.abs() / 60, minutes.abs() % 60);
                match token {
                    "z" => format!("{sign}{hours}"),
                    "zz" => format!("{sign}{hours:02}"),
                    _ => format!("{sign}{hours:02}:{minutes:02}"),
                }
            };
            match token {
                ":" => locale(LOCALE_STIME),
                "/" => locale(LOCALE_SDATE),
                "g" => date(null(), null(), "gg"),
                "t" | "tt" => {
                    let (pattern, mut buffer) = (wide(token), [0u16; 40]);
                    let size = buffer.len() as i32;
                    let (output, format) = (buffer.as_mut_ptr(), pattern.as_ptr());
                    let length =
                        unsafe { GetTimeFormatEx(null(), 0, null(), format, output, size) };
                    text(length, &buffer)
                }
                "z" | "zz" | "zzz" | "K" => zone(token),
                _ => date(null(), null(), token),
            }
        }

        fn standard(&self, letter: char) -> Option<String> {
            let join = |first, second| format!("{} {}", locale(first), locale(second));
            Some(match letter {
                'd' => locale(LOCALE_SSHORTDATE),
                'D' => locale(LOCALE_SLONGDATE),
                't' => locale(LOCALE_SSHORTTIME),
                'T' => locale(LOCALE_STIMEFORMAT),
                'f' => join(LOCALE_SLONGDATE, LOCALE_SSHORTTIME),
                'F' | 'U' => join(LOCALE_SLONGDATE, LOCALE_STIMEFORMAT),
                'g' => join(LOCALE_SSHORTDATE, LOCALE_SSHORTTIME),
                'G' => join(LOCALE_SSHORTDATE, LOCALE_STIMEFORMAT),
                'm' | 'M' => locale(LOCALE_SMONTHDAY),
                'y' | 'Y' => locale(LOCALE_SYEARMONTH),
                's' => String::from("yyyy'-'MM'-'dd'T'HH':'mm':'ss"),
                'u' => String::from("yyyy'-'MM'-'dd HH':'mm':'ss'Z'"),
                'o' | 'O' => String::from("yyyy'-'MM'-'dd'T'HH':'mm':'ss'.'fffffffK"),
                'r' | 'R' => String::from("ddd, dd MMM yyyy HH':'mm':'ss 'GMT'"),
                _ => return None,
            })
        }
    }

    #[test]
    fn the_date_is_written_in_the_calendar_of_the_region() {
        let time = SYSTEMTIME {
            wYear: 2026,
            wMonth: 12,
            wDay: 23,
            ..Default::default()
        };
        // 与 .NET 的 `ToString("yyyy M d", new CultureInfo(…))` 相同。
        for (region, date) in [
            ("en-US", [2026, 12, 23]),
            ("th-TH", [2569, 12, 23]),
            ("fa-IR", [1405, 10, 2]),
        ] {
            assert_eq!(calendar(wide(region).as_ptr(), &time), date, "{region}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Plain;

    impl Culture for Plain {
        fn part(&self, token: &str) -> String {
            match token {
                ":" | "/" => token.to_owned(),
                "ddd" => String::from("Tue"),
                "tt" => String::from("PM"),
                _ => format!("<{token}>"),
            }
        }
        fn standard(&self, letter: char) -> Option<String> {
            (letter == 'd').then(|| String::from("dd/MM/yyyy"))
        }
    }

    const NOW: Now = Now {
        year: 2026,
        month: 12,
        day: 2,
        hour: 15,
        minute: 4,
        second: 9,
        millisecond: 120,
    };

    fn shown(pattern: &str) -> Option<String> {
        format(pattern, &NOW, &Plain)
    }

    #[test]
    fn clock_formats_follow_the_dotnet_rules() {
        for (pattern, text) in [
            ("HH:mm", "15:04"),
            ("HH  mm", "15  04"),
            ("yy.MM.dd", "26.12.02"),
            ("h:m tt", "3:4 PM"),
            ("ddd d/M", "Tue 2/12"),
            ("yyyy'y' \\d", "2026y d"),
            ("%d", "2"),
            ("ss.ff", "09.12"),
            ("ss.FFF", "09.12"),
            ("d", "02/12/2026"),
            ("Week", "Week"),
        ] {
            assert_eq!(shown(pattern).as_deref(), Some(text), "{pattern}");
        }
    }

    #[test]
    fn formats_that_cannot_be_read_are_refused() {
        for pattern in ["", "H", "'open", "HH\\", "HH%", "ffffffff"] {
            assert_eq!(shown(pattern), None, "{pattern}");
        }
    }
}
