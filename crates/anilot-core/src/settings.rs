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
    pub auto_next: bool,
    pub remember_source: bool,
    pub aniskip: bool,
    pub auto_skip: bool,
    pub save_position: bool,
    pub mark_watched: bool,
    pub sync_progress: bool,
    /// Запоминать логин и пароль Anixart на устройстве, чтобы входить одним нажатием.
    pub remember_password: bool,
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
            auto_next: true,
            remember_source: true,
            aniskip: true,
            auto_skip: true,
            save_position: true,
            mark_watched: true,
            sync_progress: true,
            remember_password: true,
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

// ───────────────────────── Сохранённые аккаунты ─────────────────────────

/// Запомненный вход. Пароль хранится в закрытом каталоге данных приложения и не в открытом виде
/// (лёгкая обфускация, **не** шифрование: защищает от случайного просмотра `store.json`).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SavedAccount {
    /// Логин или e-mail так, как их ввёл пользователь.
    pub login: String,
    /// Имя профиля, которое вернул сервер (для сопоставления с текущей сессией).
    pub profile_login: String,
    pub secret: String,
    pub last_used: f64,
}

impl SavedAccount {
    /// Подпись в списке: имя профиля, иначе введённый логин.
    pub fn display_name(&self) -> &str {
        if self.profile_login.is_empty() {
            &self.login
        } else {
            &self.profile_login
        }
    }

    /// Это тот же аккаунт, что и `name` (логин, e-mail или имя профиля, без учёта регистра).
    pub fn matches(&self, name: &str) -> bool {
        let name = name.trim();
        !name.is_empty()
            && (self.login.eq_ignore_ascii_case(name) || self.profile_login.eq_ignore_ascii_case(name))
    }

    pub fn password(&self) -> Option<String> {
        deobfuscate(&self.secret)
    }
}

const ACCOUNTS_KEY: &str = "saved_accounts";
const MAX_ACCOUNTS: usize = 5;
const OBFUSCATION_KEY: &[u8] = b"AniLot/saved-login/v1";

fn xor(data: &[u8]) -> Vec<u8> {
    data.iter().enumerate().map(|(i, b)| b ^ OBFUSCATION_KEY[i % OBFUSCATION_KEY.len()]).collect()
}

fn obfuscate(plain: &str) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(xor(plain.as_bytes()))
}

fn deobfuscate(text: &str) -> Option<String> {
    use base64::Engine;
    let raw = base64::engine::general_purpose::STANDARD.decode(text).ok()?;
    String::from_utf8(xor(&raw)).ok()
}

/// Сохранённые аккаунты: последние использованные — первыми.
pub fn saved_accounts(storage: &Storage) -> Vec<SavedAccount> {
    let mut list: Vec<SavedAccount> = storage.get(ACCOUNTS_KEY).unwrap_or_default();
    list.retain(|a| !a.login.is_empty() && a.password().is_some());
    list.sort_by(|a, b| b.last_used.partial_cmp(&a.last_used).unwrap_or(std::cmp::Ordering::Equal));
    list
}

/// Запоминает (или обновляет) вход после успешной авторизации.
pub fn remember_account(storage: &Storage, login: &str, profile_login: &str, password: &str) {
    let login = login.trim();
    if login.is_empty() || password.is_empty() {
        return;
    }
    let entry = SavedAccount {
        login: login.to_string(),
        profile_login: profile_login.trim().to_string(),
        secret: obfuscate(password),
        last_used: crate::storage::now_secs(),
    };
    storage.update::<Vec<SavedAccount>, _>(ACCOUNTS_KEY, |list| {
        list.retain(|a| !(a.matches(&entry.login) || (!entry.profile_login.is_empty() && a.matches(&entry.profile_login))));
        list.insert(0, entry);
        list.truncate(MAX_ACCOUNTS);
    });
}

/// Забывает сохранённый пароль аккаунта.
pub fn forget_account(storage: &Storage, login: &str) {
    storage.update::<Vec<SavedAccount>, _>(ACCOUNTS_KEY, |list| list.retain(|a| !a.matches(login)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_accounts_roundtrip() {
        let s = Storage::memory();
        remember_account(&s, "me@mail.ru", "Neko", "p@ss вордЪ");
        remember_account(&s, "other", "", "123");
        let list = saved_accounts(&s);
        assert_eq!(list.len(), 2);
        let me = list.iter().find(|a| a.matches("neko")).unwrap();
        assert_eq!(me.password().as_deref(), Some("p@ss вордЪ"));
        assert_ne!(me.secret, "p@ss вордЪ", "пароль не должен лежать открытым текстом");
        // повторный вход обновляет запись, а не дублирует
        remember_account(&s, "me@mail.ru", "Neko", "new");
        assert_eq!(saved_accounts(&s).len(), 2);
        assert_eq!(saved_accounts(&s)[0].password().as_deref(), Some("new"));
        forget_account(&s, "NEKO");
        assert_eq!(saved_accounts(&s).len(), 1);
    }

    #[test]
    fn old_settings_without_new_fields_still_load() {
        let s = Storage::memory();
        s.set("settings", &serde_json::json!({"theme": "Light", "notifications": true, "default_skip_secs": 85}));
        let loaded = Settings::load(&s);
        assert_eq!(loaded.theme, Theme::Light);
        assert!(loaded.remember_password);
    }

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
