//! Read-only compatibility reader for the upstream `config.json`.

use serde_json::{Map, Value};
use std::path::Path;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("legacy config must contain a JSON object")]
    NotAnObject,
    #[error("invalid legacy config JSON: {0}")]
    InvalidJson(#[from] serde_json::Error),
}

#[derive(Clone, Debug, Default)]
pub struct LegacyConfig {
    values: Map<String, Value>,
}

impl LegacyConfig {
    pub fn parse(input: &str) -> Result<Self, ConfigError> {
        let value: Value = serde_json::from_str(input)?;
        let values = value.as_object().cloned().ok_or(ConfigError::NotAnObject)?;
        Ok(Self { values })
    }

    /// `TryLoadConfig`: comments and trailing commas are allowed.
    pub fn parse_lenient(input: &str) -> Result<Self, ConfigError> {
        Self::parse(&plain_json(input))
    }

    /// `TryRecoverConfig`: every `"key": value` pair that can still be read.
    pub fn recover(input: &str) -> Option<Self> {
        let pairs = key_values(input);
        if pairs.is_empty() {
            return None;
        }
        let pairs: Vec<_> = pairs
            .iter()
            .map(|(key, value)| format!("{key}:{value}"))
            .collect();
        Self::parse_lenient(&format!("{{{}}}", pairs.join(","))).ok()
    }

    /// The static constructor's order: the file, what is left of it, its
    /// backup, then the fallback copy.
    pub fn load(path: &Path, fallback: Option<&Path>) -> Option<Self> {
        let read = |path: &Path| std::fs::read_to_string(path).ok();
        let parse = |text: &str| Self::parse_lenient(text.trim_start_matches('\u{feff}')).ok();
        let text = read(path);
        let mut backup = path.as_os_str().to_owned();
        backup.push(".bak");
        text.as_deref()
            .and_then(|text| parse(text).or_else(|| Self::recover(text)))
            .or_else(|| parse(&read(Path::new(&backup))?))
            .or_else(|| parse(&read(fallback?)?))
    }

    /// `AppConfig.Get`: numbers, and strings that hold one.
    pub fn int(&self, key: &str) -> Option<i32> {
        self.text(key)?.trim().parse().ok()
    }

    /// `AppConfig.GetString`: numbers are returned as text too.
    pub fn text(&self, key: &str) -> Option<String> {
        match self.values.get(key)? {
            Value::Null => None,
            Value::String(text) => Some(text.clone()),
            value => Some(value.to_string()),
        }
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.values.get(key)
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.values.keys().map(String::as_str)
    }

    pub fn unknown_keys<'a>(&'a self, known: &'a [&'a str]) -> impl Iterator<Item = &'a str> {
        self.keys().filter(move |key| !known.contains(key))
    }

    pub fn as_object(&self) -> &Map<String, Value> {
        &self.values
    }
}

/// Length of the JSON string that starts at the opening quote, or None when
/// it never ends.
fn string_length(bytes: &[u8]) -> Option<usize> {
    let mut at = 1;
    while at < bytes.len() {
        match bytes[at] {
            b'"' => return Some(at + 1),
            b'\\' => at += 2,
            _ => at += 1,
        }
    }
    None
}

/// Blanks comments and commas that stand before a closing bracket.
fn plain_json(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let (mut at, mut comma) = (0, None);
    while at < bytes.len() {
        let rest = &bytes[at..];
        let length = if rest[0] == b'"' {
            string_length(rest).unwrap_or(rest.len())
        } else if rest.starts_with(b"//") {
            at += rest.iter().position(|b| *b == b'\n').unwrap_or(rest.len());
            continue;
        } else if rest.starts_with(b"/*") {
            let end = rest[2..].windows(2).position(|pair| pair == b"*/");
            at += end.map_or(rest.len(), |end| end + 4);
            continue;
        } else {
            1
        };
        match rest[0] {
            b',' => comma = Some(out.len()),
            b'}' | b']' => {
                if let Some(comma) = comma.take() {
                    out[comma] = b' ';
                }
            }
            byte if !byte.is_ascii_whitespace() => comma = None,
            _ => {}
        }
        out.extend(&rest[..length]);
        at += length;
    }
    String::from_utf8(out).unwrap_or_else(|_| input.to_owned())
}

/// `KeyValueRegex`; the last value of a key wins.
fn key_values(input: &str) -> Vec<(&str, &str)> {
    let bytes = input.as_bytes();
    let mut found: Vec<(&str, &str)> = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let pair = (bytes[at] == b'"')
            .then(|| key_value(&input[at..]))
            .flatten();
        let Some((key, value, length)) = pair else {
            at += 1;
            continue;
        };
        match found.iter_mut().find(|(known, _)| *known == key) {
            Some(known) => known.1 = value,
            None => found.push((key, value)),
        }
        at += length;
    }
    found
}

fn key_value(input: &str) -> Option<(&str, &str, usize)> {
    let key = string_length(input.as_bytes())?;
    let rest = input[key..].trim_start().strip_prefix(':')?.trim_start();
    let length = match rest.as_bytes().first()? {
        b'"' => string_length(rest.as_bytes())?,
        b'-' | b'0'..=b'9' => number_length(rest.as_bytes())?,
        _ => ["true", "false", "null"]
            .iter()
            .find(|word| rest.starts_with(**word))?
            .len(),
    };
    let end = input.len() - rest.len() + length;
    Some((&input[..key], &rest[..length], end))
}

/// `-?\d+(?:\.\d+)?`
fn number_length(bytes: &[u8]) -> Option<usize> {
    let digits = |from: usize| {
        let rest = bytes.get(from..).unwrap_or_default();
        rest.iter().take_while(|byte| byte.is_ascii_digit()).count()
    };
    let start = usize::from(bytes[0] == b'-');
    let whole = start + Some(digits(start)).filter(|count| *count > 0)?;
    let fraction = if bytes.get(whole) == Some(&b'.') {
        digits(whole + 1)
    } else {
        0
    };
    Some(if fraction > 0 {
        whole + 1 + fraction
    } else {
        whole
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments_and_trailing_commas_are_skipped() {
        let text = "{ // note\n \"a\": 1, /* x, */ \"b\": \"2, }//\", \"c\": [1, 2, ],\n}";
        let config = LegacyConfig::parse_lenient(text).unwrap();
        assert_eq!((config.int("a"), config.int("c")), (Some(1), None));
        assert_eq!(config.text("b").as_deref(), Some("2, }//"));
        assert!(LegacyConfig::parse_lenient("{\"a\": 1").is_err());
        assert!(LegacyConfig::parse_lenient("").is_err());
        // An escaped quote does not end the string, and the text may be cut there.
        assert!(LegacyConfig::parse_lenient("{\"a\\").is_err());
    }

    #[test]
    fn readable_pairs_survive_a_damaged_file() {
        let text = "\0\0\"mode_name_3\": \"Night \\\"1\\\"\", \"charge_limit\" : 80, \"x\": -1.5,\
            \"charge_limit\": 60 \"on\": true, \"bad\": , \"é\": \"雪\", \"cut\": \"half";
        let config = LegacyConfig::recover(text).unwrap();
        assert_eq!(config.int("charge_limit"), Some(60));
        assert_eq!(config.text("mode_name_3").as_deref(), Some("Night \"1\""));
        assert_eq!(config.text("x").as_deref(), Some("-1.5"));
        assert_eq!(config.text("é").as_deref(), Some("雪"));
        assert!(config.get("on").is_some() && config.get("cut").is_none());
        assert!(LegacyConfig::recover("\0\0\0").is_none());
    }

    #[test]
    fn the_backup_and_the_fallback_are_tried_in_order() {
        let folder = std::env::temp_dir().join(format!("config-compat-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let [path, backup, fallback] =
            ["config.json", "config.json.bak", "fallback.json"].map(|name| folder.join(name));
        let read = || LegacyConfig::load(&path, Some(&fallback)).and_then(|found| found.int("a"));
        assert_eq!(read(), None);
        std::fs::write(&fallback, r#"{"a":4}"#).unwrap();
        assert_eq!(read(), Some(4));
        std::fs::write(&backup, r#"{"a":3}"#).unwrap();
        assert_eq!(read(), Some(3));
        std::fs::write(&path, "\0\0").unwrap();
        assert_eq!(read(), Some(3));
        std::fs::write(&path, r#"{"a":2,"b"#).unwrap();
        assert_eq!(read(), Some(2));
        std::fs::write(&path, "\u{feff}{\"a\":\"1\"}").unwrap();
        assert_eq!(read(), Some(1));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn preserves_dynamic_and_unknown_keys() {
        let config = LegacyConfig::parse(
            r#"{"performance_mode":1,"fan_profile_0":{"cpu":[30,40]},"future_key":true}"#,
        )
        .expect("valid config");

        assert_eq!(
            config.get("performance_mode").and_then(Value::as_i64),
            Some(1)
        );
        assert!(config.get("fan_profile_0").is_some());
        assert_eq!(
            config
                .unknown_keys(&["performance_mode"])
                .collect::<Vec<_>>(),
            ["fan_profile_0", "future_key",]
        );
    }

    #[test]
    fn rejects_non_object_config() {
        assert!(matches!(
            LegacyConfig::parse("[]"),
            Err(ConfigError::NotAnObject)
        ));
    }
}
