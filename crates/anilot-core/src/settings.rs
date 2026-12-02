//! Настройки приложения (раздел «Настройки» оригинала).

use crate::storage::Storage;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Theme {
    #[default]
    Dark,
    Light,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum DefaultPlayer {
    /// mpv (рекомендуется на ПК): метки AniSkip, автопропуск, субтитры, позиция.
    #[default]
    Mpv,
    /// VLC.
    Vlc,
    /// Системный плеер / браузер.
    System,
    /// Outplayer (iOS).
    Outplayer,
    /// nPlayer (iOS).
    NPlayer,
    /// Только скопировать ссылку.
    CopyLink,
}

impl DefaultPlayer {
    pub const ALL: [DefaultPlayer; 6] = [
        DefaultPlayer::Mpv,
        DefaultPlayer::Vlc,
        DefaultPlayer::System,
        DefaultPlayer::Outplayer,
        DefaultPlayer::NPlayer,
        DefaultPlayer::CopyLink,
    ];

    pub fn label(self) -> &'static str {
        match self {
            DefaultPlayer::Mpv => "mpv",
            DefaultPlayer::Vlc => "VLC",
            DefaultPlayer::System => "Системный",
            DefaultPlayer::Outplayer => "Outplayer",
            DefaultPlayer::NPlayer => "nPlayer",
            DefaultPlayer::CopyLink => "Скопировать ссылку",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub theme: Theme,
    /// Акцентный цвет `0xRRGGBB`.
    pub accent: u32,
    pub player: DefaultPlayer,
    /// Предпочитаемое качество: «1080», «720», «auto»…
    pub preferred_quality: String,
    pub playback_speed: f32,
    /// Размер «ручного» пропуска, секунд (по умолчанию 85).
    pub default_skip_secs: u32,
    pub auto_next: bool,
    pub remember_source: bool,
    pub aniskip: bool,
    pub auto_skip: bool,
    pub save_position: bool,
    pub mark_watched: bool,
    pub sync_progress: bool,
    pub notifications: bool,
    pub max_cache_bytes: u64,
    /// Резервный адрес API.
    pub alternative_connection: bool,
    /// Прокси-fallback для обложек, если CDN недоступен.
    pub image_proxy_enabled: bool,
    /// Свой прокси-шаблон для обложек (`https://proxy/?url={url}`); пусто — публичные.
    pub image_proxy: String,
    pub shikimori_client_id: String,
    pub shikimori_client_secret: String,
    pub last_import_nickname: String,
    pub last_update_check: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::Dark,
            accent: 0xFF8A1F, // оранжевый — основной цвет AniLot v7+
            player: DefaultPlayer::Mpv,
            preferred_quality: "1080".into(),
            playback_speed: 1.0,
            default_skip_secs: 85,
            auto_next: true,
            remember_source: true,
            aniskip: true,
            auto_skip: true,
            save_position: true,
            mark_watched: true,
            sync_progress: true,
            notifications: true,
            max_cache_bytes: 512 * 1024 * 1024,
            alternative_connection: false,
            image_proxy_enabled: true,
            image_proxy: String::new(),
            shikimori_client_id: String::new(),
            shikimori_client_secret: String::new(),
            last_import_nickname: String::new(),
            last_update_check: 0.0,
        }
    }
}

const KEY: &str = "settings";

impl Settings {
    pub fn load(storage: &Storage) -> Self {
        storage.get(KEY).unwrap_or_default()
    }

    pub fn save(&self, storage: &Storage) {
        storage.set(KEY, self);
    }
}

/// Запомненный источник релиза («Запоминать источник»).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RememberedSource {
    pub type_id: i64,
    pub type_name: String,
    pub source_id: i64,
    pub source_name: String,
}

pub fn remembered_source(storage: &Storage, release_id: i64) -> Option<RememberedSource> {
    let map: std::collections::HashMap<String, RememberedSource> =
        storage.get("remembered_sources")?;
    map.get(&release_id.to_string()).cloned()
}

pub fn remember_source(storage: &Storage, release_id: i64, source: RememberedSource) {
    storage.update::<std::collections::HashMap<String, RememberedSource>, _>(
        "remembered_sources",
        |m| {
            m.insert(release_id.to_string(), source);
        },
    );
}

/// Позиция просмотра серии в секундах («Запоминание позиции»).
pub fn saved_position(storage: &Storage, release_id: i64, source_id: i64, position: i64) -> f64 {
    let map: std::collections::HashMap<String, f64> =
        storage.get("positions").unwrap_or_default();
    map.get(&format!("{release_id}:{source_id}:{position}")).copied().unwrap_or(0.0)
}

pub fn save_position(storage: &Storage, release_id: i64, source_id: i64, position: i64, secs: f64) {
    storage.update::<std::collections::HashMap<String, f64>, _>("positions", |m| {
        let key = format!("{release_id}:{source_id}:{position}");
        if secs < 5.0 {
            m.remove(&key);
        } else {
            m.insert(key, secs);
        }
    });
}

/// История поиска (максимум 20 записей, новые — первыми).
pub fn search_history(storage: &Storage) -> Vec<String> {
    storage.get("search_history").unwrap_or_default()
}

pub fn add_search_history(storage: &Storage, query: &str) {
    let q = query.trim();
    if q.is_empty() {
        return;
    }
    storage.update::<Vec<String>, _>("search_history", |h| {
        h.retain(|x| x != q);
        h.insert(0, q.to_string());
        h.truncate(20);
    });
}

pub fn clear_search_history(storage: &Storage) {
    storage.remove("search_history");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_is_deduplicated_and_capped() {
        let s = Storage::memory();
        for i in 0..30 {
            add_search_history(&s, &format!("q{i}"));
        }
        add_search_history(&s, "q5");
        let h = search_history(&s);
        assert_eq!(h.len(), 20);
        assert_eq!(h[0], "q5");
    }

    #[test]
    fn positions_roundtrip() {
        let s = Storage::memory();
        save_position(&s, 1, 2, 3, 120.0);
        assert_eq!(saved_position(&s, 1, 2, 3), 120.0);
        save_position(&s, 1, 2, 3, 1.0);
        assert_eq!(saved_position(&s, 1, 2, 3), 0.0);
    }
}
