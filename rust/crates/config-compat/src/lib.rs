//! Read-only compatibility reader for the upstream `config.json`.

use serde_json::{Map, Value};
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

#[cfg(test)]
mod tests {
    use super::*;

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
