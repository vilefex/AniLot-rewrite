//! Простое хранилище «ключ → JSON» (аналог `NSUserDefaults`).
//! Запись атомарная: сначала временный файл, затем переименование.

use crate::Result;
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub struct Storage {
    inner: Arc<Inner>,
}

struct Inner {
    path: Option<PathBuf>,
    data: Mutex<Map<String, Value>>,
}

impl Storage {
    /// Хранилище в каталоге данных приложения.
    pub fn open(dir: impl AsRef<Path>) -> Result<Self> {
        let dir = dir.as_ref();
        std::fs::create_dir_all(dir)?;
        let path = dir.join("store.json");
        let data = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .and_then(|v| match v {
                Value::Object(map) => Some(map),
                _ => None,
            })
            .unwrap_or_default();
        Ok(Self { inner: Arc::new(Inner { path: Some(path), data: Mutex::new(data) }) })
    }

    /// Хранилище только в памяти (тесты).
    pub fn memory() -> Self {
        Self { inner: Arc::new(Inner { path: None, data: Mutex::new(Map::new()) }) }
    }

    pub fn get<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        let data = self.inner.data.lock().ok()?;
        data.get(key).and_then(|v| serde_json::from_value(v.clone()).ok())
    }

    pub fn get_or<T: DeserializeOwned>(&self, key: &str, default: T) -> T {
        self.get(key).unwrap_or(default)
    }

    pub fn set<T: Serialize>(&self, key: &str, value: &T) {
        if let Ok(v) = serde_json::to_value(value) {
            if let Ok(mut data) = self.inner.data.lock() {
                data.insert(key.to_string(), v);
            }
            let _ = self.flush();
        }
    }

    pub fn remove(&self, key: &str) {
        if let Ok(mut data) = self.inner.data.lock() {
            data.remove(key);
        }
        let _ = self.flush();
    }

    /// Изменяет значение «на месте» (словарь кэша и т.п.).
    pub fn update<T, F>(&self, key: &str, f: F)
    where
        T: DeserializeOwned + Serialize + Default,
        F: FnOnce(&mut T),
    {
        let mut value: T = self.get(key).unwrap_or_default();
        f(&mut value);
        self.set(key, &value);
    }

    fn flush(&self) -> Result<()> {
        let Some(path) = &self.inner.path else { return Ok(()) };
        let bytes = {
            let data = self.inner.data.lock().map_err(|_| crate::Error::msg("storage poisoned"))?;
            serde_json::to_vec_pretty(&*data)?
        };
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, bytes)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }
}

pub fn now_secs() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_in_memory() {
        let s = Storage::memory();
        s.set("a", &vec![1, 2, 3]);
        assert_eq!(s.get::<Vec<i32>>("a"), Some(vec![1, 2, 3]));
        s.update::<Vec<i32>, _>("a", |v| v.push(4));
        assert_eq!(s.get::<Vec<i32>>("a").unwrap().len(), 4);
        s.remove("a");
        assert!(s.get::<Vec<i32>>("a").is_none());
    }
}
