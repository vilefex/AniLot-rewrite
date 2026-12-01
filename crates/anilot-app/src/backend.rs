//! Общее состояние сервисного слоя: HTTP, хранилище, токен, каталог данных.

use anilot_core::anixart::AnixartClient;
use anilot_core::http::Http;
use anilot_core::settings::Settings;
use anilot_core::storage::Storage;
use std::path::PathBuf;

#[derive(Clone)]
pub struct Backend {
    pub http: Http,
    pub storage: Storage,
    pub data_dir: PathBuf,
    pub token: Option<String>,
    pub alternative: bool,
}

/// Каталог данных приложения. На Android/iOS его выставляет хост через `ANILOT_DATA_DIR`.
pub fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("ANILOT_DATA_DIR") {
        return PathBuf::from(dir);
    }
    let home = || std::env::var_os("HOME").map(PathBuf::from);
    let dir = if cfg!(target_os = "windows") {
        std::env::var_os("APPDATA").map(|p| PathBuf::from(p).join("AniLot"))
    } else if cfg!(target_os = "macos") {
        home().map(|h| h.join("Library/Application Support/AniLot"))
    } else if cfg!(any(target_os = "android", target_os = "ios")) {
        None
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(|p| PathBuf::from(p).join("anilot"))
            .or_else(|| home().map(|h| h.join(".local/share/anilot")))
    };
    dir.unwrap_or_else(|| std::env::temp_dir().join("anilot"))
}

pub const TOKEN_KEY: &str = "anixart_token";
pub const PROFILE_KEY: &str = "anixart_profile_id";
pub const LOGIN_KEY: &str = "anixart_login";

impl Backend {
    pub fn open() -> (Self, Settings) {
        let data_dir = data_dir();
        let storage = Storage::open(&data_dir).unwrap_or_else(|_| Storage::memory());
        let settings = Settings::load(&storage);
        let token: Option<String> = storage.get(TOKEN_KEY);
        let backend = Self {
            http: Http::new(),
            storage,
            data_dir,
            token,
            alternative: settings.alternative_connection,
        };
        (backend, settings)
    }

    pub fn client(&self) -> AnixartClient {
        AnixartClient::new(self.http.clone(), self.alternative).with_token(self.token.clone())
    }

    pub fn image_dir(&self) -> PathBuf {
        self.data_dir.join("images")
    }

    /// Путь файла в кэше изображений для URL.
    pub fn image_path(&self, url: &str) -> PathBuf {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        url.hash(&mut h);
        let ext = url
            .split(['?', '#'])
            .next()
            .and_then(|u| u.rsplit('.').next())
            .filter(|e| matches!(e.to_lowercase().as_str(), "jpg" | "jpeg" | "png" | "webp" | "gif"))
            .unwrap_or("jpg");
        self.image_dir().join(format!("{:016x}.{ext}", h.finish()))
    }

    /// Скачивает изображение в кэш (блокирующий вызов — для фонового потока).
    pub fn fetch_image(&self, url: &str) -> bool {
        let path = self.image_path(url);
        if path.exists() {
            return true;
        }
        let _ = std::fs::create_dir_all(self.image_dir());
        match self.http.get_retry(url, &[("Referer", "https://anixart.tv/")], 2) {
            Ok(r) if r.ok() && !r.body.is_empty() => std::fs::write(&path, &r.body).is_ok(),
            _ => false,
        }
    }

    /// Очистка кэша изображений. Возвращает освобождённый объём.
    pub fn clear_image_cache(&self) -> u64 {
        let mut freed = 0;
        if let Ok(rd) = std::fs::read_dir(self.image_dir()) {
            for e in rd.flatten() {
                freed += e.metadata().map(|m| m.len()).unwrap_or(0);
                let _ = std::fs::remove_file(e.path());
            }
        }
        freed
    }

    /// Если кэш больше лимита — удаляем самые старые файлы.
    pub fn trim_image_cache(&self, max_bytes: u64) {
        let Ok(rd) = std::fs::read_dir(self.image_dir()) else { return };
        let mut files: Vec<(std::time::SystemTime, u64, PathBuf)> = rd
            .flatten()
            .filter_map(|e| {
                let m = e.metadata().ok()?;
                Some((m.modified().ok()?, m.len(), e.path()))
            })
            .collect();
        let mut total: u64 = files.iter().map(|f| f.1).sum();
        files.sort_by_key(|f| f.0);
        for (_, size, path) in files {
            if total <= max_bytes {
                break;
            }
            if std::fs::remove_file(path).is_ok() {
                total = total.saturating_sub(size);
            }
        }
    }
}

pub fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["Б", "КБ", "МБ", "ГБ"];
    let mut v = bytes as f64;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 { format!("{bytes} {}", UNITS[0]) } else { format!("{v:.1} {}", UNITS[i]) }
}

pub fn format_time(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        assert_eq!(format_size(1536), "1.5 КБ");
        assert_eq!(format_time(3725.0), "1:02:05");
        assert_eq!(format_time(65.0), "1:05");
    }
}
