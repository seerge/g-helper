//! 外设的设置，键名与源码的 `AppConfig` 相同，存于 `devices.json`。
//! 没有改过的键沿用 G-Helper 的配置。

use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

type Fallback = fn(&str) -> Option<Value>;

#[derive(Clone)]
pub struct Store {
    values: Arc<Mutex<BTreeMap<String, Value>>>,
    path: Option<PathBuf>,
    fallback: Fallback,
}

impl Store {
    pub fn load(path: Option<PathBuf>, fallback: Fallback) -> Self {
        let values = path
            .as_ref()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        Self {
            values: Arc::new(Mutex::new(values)),
            path,
            fallback,
        }
    }

    fn values(&self) -> MutexGuard<'_, BTreeMap<String, Value>> {
        self.values.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn get(&self, key: &str) -> Option<Value> {
        let own = self.values().get(key).cloned();
        // 空值表示删掉了，不再去看 G-Helper 的配置。
        own.or_else(|| (self.fallback)(key))
            .filter(|value| !value.is_null())
    }

    pub fn int(&self, key: &str) -> Option<i32> {
        i32::try_from(self.get(key)?.as_i64()?).ok()
    }

    pub fn is(&self, key: &str) -> bool {
        self.int(key) == Some(1)
    }

    pub fn text(&self, key: &str) -> Option<String> {
        Some(self.get(key)?.as_str()?.to_owned())
    }

    pub fn set_int(&self, key: &str, value: i32) {
        self.set_all([(key.to_owned(), Value::from(value))]);
    }

    pub fn set_text(&self, key: &str, value: &str) {
        self.set_all([(key.to_owned(), Value::from(value))]);
    }

    pub fn remove(&self, key: &str) {
        self.set_all([(key.to_owned(), Value::Null)]);
    }

    pub fn set_ints(&self, values: Vec<(String, i32)>) {
        self.set_all(values.into_iter().map(|(key, value)| (key, value.into())));
    }

    pub fn set_all(&self, changes: impl IntoIterator<Item = (String, Value)>) {
        let mut values = self.values();
        let mut changed = false;
        for (key, value) in changes {
            changed |= values.get(&key) != Some(&value);
            values.insert(key, value);
        }
        if changed && let Some(path) = &self.path {
            let save = || {
                let text = serde_json::to_string_pretty(&*values).ok()?;
                std::fs::create_dir_all(path.parent()?).ok()?;
                let temporary = path.with_extension("tmp");
                std::fs::write(&temporary, text).ok()?;
                std::fs::rename(&temporary, path).ok()
            };
            let saved = save().is_some();
            #[cfg(windows)]
            if !saved {
                crate::journal::write("devices.json could not be written");
            }
            #[cfg(not(windows))]
            let _ = saved;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Store;

    #[test]
    fn own_values_win_and_removed_ones_stay_removed() {
        let store = Store::load(None, |key| (key == "old").then(|| 7.into()));
        assert_eq!((store.int("old"), store.int("new")), (Some(7), None));
        store.set_int("old", 8);
        assert_eq!(store.int("old"), Some(8));
        store.remove("old");
        assert_eq!(store.int("old"), None);
        store.set_text("name", "a");
        assert_eq!(store.text("name").as_deref(), Some("a"));
    }
}
