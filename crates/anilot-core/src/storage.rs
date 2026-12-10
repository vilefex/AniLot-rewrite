//! Простое хранилище «ключ → JSON» (аналог `NSUserDefaults`).
//!
//! Данные держатся в памяти, а на диск пишутся **в фоне** и пачками: раньше каждый `set` синхронно
//! сериализовал и перезаписывал весь файл прямо в потоке интерфейса, что на телефоне давало заметные
//! подлагивания (позиция просмотра, список загрузок, кэш и т. д.). Запись по-прежнему атомарная:
//! сначала временный файл, затем переименование. Критичные данные (вход) можно сбросить сразу
//! через [`Storage::flush`].

use crate::Result;
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Once, OnceLock};
use std::time::Duration;

/// Сколько ждать перед записью, чтобы объединить серию быстрых изменений в одну запись.
const FLUSH_DELAY: Duration = Duration::from_millis(250);

#[derive(Clone)]
pub struct Storage {
    inner: Arc<Inner>,
}

struct Inner {
    path: Option<PathBuf>,
    data: Mutex<Map<String, Value>>,
    /// Есть изменения, которых ещё нет на диске.
    dirty: AtomicBool,
    /// Сигнал фоновому потоку записи.
    signal: (Mutex<bool>, Condvar),
    writer: Once,
    writer_ok: AtomicBool,
    /// Одновременно пишет только один поток.
    write_lock: Mutex<()>,
    /// Ключ шифрования секретов: читается из `secret.key` (или создаётся) при первом обращении.
    secret_key: OnceLock<crate::crypto::Key>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Inner {
    fn new(path: Option<PathBuf>, data: Map<String, Value>) -> Arc<Self> {
        Arc::new(Self {
            path,
            data: Mutex::new(data),
            dirty: AtomicBool::new(false),
            signal: (Mutex::new(false), Condvar::new()),
            writer: Once::new(),
            writer_ok: AtomicBool::new(false),
            write_lock: Mutex::new(()),
            secret_key: OnceLock::new(),
        })
    }

    /// Пишет файл, если есть несохранённые изменения.
    fn write_now(&self) -> Result<()> {
        let Some(path) = &self.path else { return Ok(()) };
        let _guard = lock(&self.write_lock);
        if !self.dirty.swap(false, Ordering::AcqRel) {
            return Ok(());
        }
        let result = (|| -> Result<()> {
            // Компактный JSON: в разы меньше байт, чем `to_vec_pretty`.
            let bytes = serde_json::to_vec(&*lock(&self.data))?;
            let tmp = path.with_extension("json.tmp");
            std::fs::write(&tmp, bytes)?;
            std::fs::rename(&tmp, path)?;
            Ok(())
        })();
        if result.is_err() {
            self.dirty.store(true, Ordering::Release);
        }
        result
    }
}

impl Storage {
    /// Хранилище в каталоге данных приложения.
    pub fn open(dir: impl AsRef<Path>) -> Result<Self> {
        let dir = dir.as_ref();
        std::fs::create_dir_all(dir)?;
        // Здесь же живёт собственный экземпляр TorrServer (бинарник и база).
        crate::torrent::set_data_dir(dir);
        let path = dir.join("store.json");
        let data = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .and_then(|v| match v {
                Value::Object(map) => Some(map),
                _ => None,
            })
            .unwrap_or_default();
        Ok(Self { inner: Inner::new(Some(path), data) })
    }

    /// Ключ шифрования секретов (см. [`crate::crypto`]).
    ///
    /// Лежит отдельным файлом `secret.key` рядом с `store.json`. Если файла нет — создаётся новый
    /// случайный ключ. Если записать файл не удалось (только чтение, нет места), ключ живёт до
    /// закрытия приложения: сохранённые пароли тогда не переживут перезапуск, но и открытым
    /// текстом нигде не окажутся.
    pub fn secret_key(&self) -> crate::crypto::Key {
        *self.inner.secret_key.get_or_init(|| {
            let Some(path) = self.inner.path.as_ref().map(|p| p.with_file_name("secret.key")) else {
                return crate::crypto::new_key().unwrap_or([0u8; crate::crypto::KEY_LEN]);
            };
            if let Ok(bytes) = std::fs::read(&path) {
                if let Ok(key) = <crate::crypto::Key>::try_from(bytes.as_slice()) {
                    return key;
                }
            }
            let key = crate::crypto::new_key().unwrap_or([0u8; crate::crypto::KEY_LEN]);
            let _ = write_private(&path, &key);
            key
        })
    }

    /// Хранилище только в памяти (тесты).
    pub fn memory() -> Self {
        Self { inner: Inner::new(None, Map::new()) }
    }

    pub fn get<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        let data = self.inner.data.lock().ok()?;
        // Читаем прямо из `&Value`, без копирования всего значения.
        data.get(key).and_then(|v| T::deserialize(v).ok())
    }

    /// Достаёт одно поле словаря, не разбирая и не копируя остальные (для горячих мест отрисовки).
    pub fn get_in<T: DeserializeOwned>(&self, key: &str, field: &str) -> Option<T> {
        let data = self.inner.data.lock().ok()?;
        data.get(key)?.get(field).and_then(|v| T::deserialize(v).ok())
    }

    pub fn get_or<T: DeserializeOwned>(&self, key: &str, default: T) -> T {
        self.get(key).unwrap_or(default)
    }

    pub fn set<T: Serialize>(&self, key: &str, value: &T) {
        if let Ok(v) = serde_json::to_value(value) {
            if let Ok(mut data) = self.inner.data.lock() {
                data.insert(key.to_string(), v);
            }
            self.schedule_flush();
        }
    }

    pub fn remove(&self, key: &str) {
        if let Ok(mut data) = self.inner.data.lock() {
            data.remove(key);
        }
        self.schedule_flush();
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

    /// Немедленно записывает всё на диск (вход, выход из приложения).
    pub fn flush(&self) {
        let _ = self.inner.write_now();
    }

    /// Помечает данные изменёнными и будит поток записи (он создаётся при первом обращении).
    fn schedule_flush(&self) {
        if self.inner.path.is_none() {
            return;
        }
        self.inner.dirty.store(true, Ordering::Release);
        let inner = self.inner.clone();
        self.inner.writer.call_once(|| {
            let worker = inner.clone();
            let spawned = std::thread::Builder::new().name("anilot-store".into()).spawn(move || loop {
                {
                    let (flag, cv) = &worker.signal;
                    let mut pending = lock(flag);
                    while !*pending {
                        pending = cv.wait(pending).unwrap_or_else(|e| e.into_inner());
                    }
                    *pending = false;
                }
                std::thread::sleep(FLUSH_DELAY);
                let _ = worker.write_now();
            });
            inner.writer_ok.store(spawned.is_ok(), Ordering::Release);
        });
        if !self.inner.writer_ok.load(Ordering::Acquire) {
            // Поток записи не запустился — пишем синхронно, как раньше.
            let _ = self.inner.write_now();
            return;
        }
        let (flag, cv) = &self.inner.signal;
        *lock(flag) = true;
        cv.notify_one();
    }
}

/// Пишет файл с правами «только владелец» (`0600`), атомарно: временный файл → переименование.
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let tmp = path.with_extension("key.tmp");
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(&tmp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&tmp, path)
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

    #[test]
    fn secret_key_is_created_once_and_reused() {
        let dir = std::env::temp_dir().join(format!("anilot-key-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let first = Storage::open(&dir).unwrap().secret_key();
        let again = Storage::open(&dir).unwrap().secret_key();
        assert_eq!(first, again, "ключ должен переживать перезапуск");
        assert_ne!(first, [0u8; 32]);
        assert_ne!(Storage::memory().secret_key(), Storage::memory().secret_key());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join("secret.key")).unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0, "ключ не должен быть доступен другим пользователям");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn get_in_reads_single_field() {
        let s = Storage::memory();
        let mut m = std::collections::HashMap::new();
        m.insert("1:2:3".to_string(), 42.5_f64);
        m.insert("9".to_string(), 1.0);
        s.set("positions", &m);
        assert_eq!(s.get_in::<f64>("positions", "1:2:3"), Some(42.5));
        assert_eq!(s.get_in::<f64>("positions", "nope"), None);
        assert_eq!(s.get_in::<f64>("missing", "x"), None);
    }

    #[test]
    fn background_write_is_persisted_and_flush_is_immediate() {
        let dir = std::env::temp_dir().join(format!("anilot-store-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let s = Storage::open(&dir).unwrap();
        s.set("k", &"v");
        s.flush();
        let on_disk: Value = serde_json::from_slice(&std::fs::read(dir.join("store.json")).unwrap()).unwrap();
        assert_eq!(on_disk["k"], "v");
        // фоновая запись без явного flush
        s.set("k2", &1);
        std::thread::sleep(Duration::from_millis(900));
        let reopened = Storage::open(&dir).unwrap();
        assert_eq!(reopened.get::<i32>("k2"), Some(1));
        assert_eq!(reopened.get::<String>("k").as_deref(), Some("v"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
