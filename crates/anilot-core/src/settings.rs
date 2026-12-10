//! Настройки приложения (раздел «Настройки» оригинала).

use crate::storage::Storage;
use crate::torrent::TorrentSettings;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Theme {
    #[default]
    Dark,
    Light,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum DefaultPlayer {
    /// Встроенный плеер на libmpv (`crates/anilot-player`): без внешних приложений.
    /// Новый вариант: ранее сохранённые значения (`Mpv`, `Vlc`…) читаются как раньше.
    #[default]
    Builtin,
    /// Внешний mpv: метки AniSkip, автопропуск, субтитры, позиция.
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
    pub const ALL: [DefaultPlayer; 7] = [
        DefaultPlayer::Builtin,
        DefaultPlayer::Mpv,
        DefaultPlayer::Vlc,
        DefaultPlayer::System,
        DefaultPlayer::Outplayer,
        DefaultPlayer::NPlayer,
        DefaultPlayer::CopyLink,
    ];

    pub fn label(self) -> &'static str {
        match self {
            DefaultPlayer::Builtin => "Встроенный (libmpv)",
            DefaultPlayer::Mpv => "mpv",
            DefaultPlayer::Vlc => "VLC",
            DefaultPlayer::System => "Системный",
            DefaultPlayer::Outplayer => "Outplayer",
            DefaultPlayer::NPlayer => "nPlayer",
            DefaultPlayer::CopyLink => "Скопировать ссылку",
        }
    }
}

/// Значение `download_quality`: выбирать качество при каждой загрузке.
pub const DOWNLOAD_ASK: &str = "ask";

/// Качества, которые можно выбрать в настройках (от лучшего к худшему); «auto» — лучшее из доступных.
pub const QUALITIES: [&str; 7] = ["2160", "1440", "1080", "720", "480", "360", "auto"];

/// Подпись качества: «2160p (4K)», «1080p», «Авто».
pub fn quality_label(q: &str) -> String {
    match q.trim().trim_end_matches('p') {
        "auto" | "" => "Авто".to_string(),
        "ask" => "Спрашивать".to_string(),
        "2160" => "2160p (4K)".to_string(),
        "1440" => "1440p (2K)".to_string(),
        n => format!("{n}p"),
    }
}

/// Цвет текста на акцентной заливке (`0xRRGGBB`): тёмный на светлом акценте, белый на тёмном.
/// Нужен, потому что акцентом может быть абсолютно любой цвет.
pub fn on_accent_color(accent: u32) -> u32 {
    let lin = |c: u32| {
        let v = c as f32 / 255.0;
        if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    let (r, g, b) = ((accent >> 16) & 0xFF, (accent >> 8) & 0xFF, accent & 0xFF);
    let luminance = 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
    if luminance > 0.22 { 0x111111 } else { 0xFFFFFF }
}

/// Качество для загрузки: `None` — нужно спросить пользователя.
pub fn download_quality_choice(s: &Settings) -> Option<String> {
    match s.download_quality.as_str() {
        DOWNLOAD_ASK | "" => None,
        q => Some(q.to_string()),
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub theme: Theme,
    /// Акцентный цвет `0xRRGGBB`.
    pub accent: u32,
    pub player: DefaultPlayer,
    /// Предпочитаемое качество просмотра: «2160», «1440», «1080», «720», «auto»…
    pub preferred_quality: String,
    /// Качество скачиваемых серий: «ask» — спрашивать при каждой загрузке, «auto» — лучшее из доступных
    /// или число («2160», «1080», «720»…).
    pub download_quality: String,
    /// Открывать скачанные серии в плеере, выбранном в системе по умолчанию (а не во встроенном
    /// или выбранном в настройках AniLot).
    pub open_downloads_in_system_player: bool,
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
    /// Торрент-источники и TorrServer.
    pub torrents: TorrentSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::Dark,
            accent: 0xFF8A1F, // оранжевый — основной цвет AniLot v7+
            player: DefaultPlayer::Builtin,
            preferred_quality: "1080".into(),
            download_quality: DOWNLOAD_ASK.into(),
            open_downloads_in_system_player: true,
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
            torrents: TorrentSettings::default(),
        }
    }
}

const KEY: &str = "settings";

impl Settings {
    pub fn load(storage: &Storage) -> Self {
        let s: Self = storage.get(KEY).unwrap_or_default();
        crate::torrent::apply(&s.torrents);
        s
    }

    pub fn save(&self, storage: &Storage) {
        crate::torrent::apply(&self.torrents);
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
    storage.get_in("remembered_sources", &release_id.to_string())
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
    // Вызывается для каждой строки списка серий в каждом кадре — читаем одно поле,
    // а не копируем и не разбираем всю карту позиций.
    storage.get_in("positions", &format!("{release_id}:{source_id}:{position}")).unwrap_or(0.0)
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

/// Запомненный вход. Пароль хранится зашифрованным (AES-256-GCM, см. [`crate::crypto`]); ключ лежит
/// в отдельном файле `secret.key`, а не в `store.json`. Записи старого формата (XOR-обфускация)
/// при первом чтении автоматически перешифровываются.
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

    /// Расшифрованный пароль. `None` — запись повреждена или зашифрована другим ключом.
    pub fn password(&self, storage: &Storage) -> Option<String> {
        if self.secret.starts_with(crate::crypto::PREFIX) {
            crate::crypto::decrypt(&storage.secret_key(), &self.secret)
        } else {
            legacy_deobfuscate(&self.secret)
        }
    }
}

const ACCOUNTS_KEY: &str = "saved_accounts";
const MAX_ACCOUNTS: usize = 5;
/// Ключ старой обфускации — нужен только для чтения записей до перехода на AES-GCM.
const LEGACY_XOR_KEY: &[u8] = b"AniLot/saved-login/v1";

fn legacy_deobfuscate(text: &str) -> Option<String> {
    use base64::Engine;
    let raw = base64::engine::general_purpose::STANDARD.decode(text).ok()?;
    let plain: Vec<u8> = raw.iter().enumerate().map(|(i, b)| b ^ LEGACY_XOR_KEY[i % LEGACY_XOR_KEY.len()]).collect();
    String::from_utf8(plain).ok()
}

/// Сохранённые аккаунты: последние использованные — первыми.
pub fn saved_accounts(storage: &Storage) -> Vec<SavedAccount> {
    let mut list: Vec<SavedAccount> = storage.get(ACCOUNTS_KEY).unwrap_or_default();
    migrate_legacy_secrets(storage, &mut list);
    list.retain(|a| !a.login.is_empty() && a.password(storage).is_some());
    list.sort_by(|a, b| b.last_used.partial_cmp(&a.last_used).unwrap_or(std::cmp::Ordering::Equal));
    list
}

/// Перешифровывает пароли старого формата (XOR) в AES-GCM и сразу сохраняет результат на диск.
fn migrate_legacy_secrets(storage: &Storage, list: &mut [SavedAccount]) {
    let mut changed = false;
    for account in list.iter_mut().filter(|a| !a.secret.starts_with(crate::crypto::PREFIX)) {
        let Some(plain) = legacy_deobfuscate(&account.secret) else { continue };
        if let Some(sealed) = crate::crypto::encrypt(&storage.secret_key(), &plain) {
            account.secret = sealed;
            changed = true;
        }
    }
    if changed {
        storage.set(ACCOUNTS_KEY, &list.to_vec());
        storage.flush();
    }
}

/// Запоминает (или обновляет) вход после успешной авторизации.
pub fn remember_account(storage: &Storage, login: &str, profile_login: &str, password: &str) {
    let login = login.trim();
    if login.is_empty() || password.is_empty() {
        return;
    }
    // Не удалось зашифровать (нет источника случайных чисел) — лучше не запомнить, чем сохранить открыто.
    let Some(secret) = crate::crypto::encrypt(&storage.secret_key(), password) else { return };
    let entry = SavedAccount {
        login: login.to_string(),
        profile_login: profile_login.trim().to_string(),
        secret,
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
        assert_eq!(me.password(&s).as_deref(), Some("p@ss вордЪ"));
        assert_ne!(me.secret, "p@ss вордЪ", "пароль не должен лежать открытым текстом");
        assert!(me.secret.starts_with("v2:"), "пароль шифруется AES-GCM");
        // повторный вход обновляет запись, а не дублирует
        remember_account(&s, "me@mail.ru", "Neko", "new");
        assert_eq!(saved_accounts(&s).len(), 2);
        assert_eq!(saved_accounts(&s)[0].password(&s).as_deref(), Some("new"));
        forget_account(&s, "NEKO");
        assert_eq!(saved_accounts(&s).len(), 1);
    }

    #[test]
    fn legacy_xor_passwords_are_migrated_to_aes_gcm() {
        use base64::Engine;
        let s = Storage::memory();
        let xored: Vec<u8> =
            "старый-пароль".bytes().enumerate().map(|(i, b)| b ^ LEGACY_XOR_KEY[i % LEGACY_XOR_KEY.len()]).collect();
        let legacy = SavedAccount {
            login: "old".into(),
            secret: base64::engine::general_purpose::STANDARD.encode(xored),
            last_used: 1.0,
            ..Default::default()
        };
        s.set(ACCOUNTS_KEY, &vec![legacy]);
        let list = saved_accounts(&s);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].password(&s).as_deref(), Some("старый-пароль"));
        assert!(list[0].secret.starts_with("v2:"));
        // в хранилище лежит уже новый формат
        let stored: Vec<SavedAccount> = s.get(ACCOUNTS_KEY).unwrap();
        assert!(stored[0].secret.starts_with("v2:"));
    }

    #[test]
    fn password_is_unreadable_with_another_key() {
        let a = Storage::memory();
        let b = Storage::memory();
        remember_account(&a, "me", "", "hunter2");
        let acc = saved_accounts(&a).remove(0);
        assert!(acc.password(&b).is_none());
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

#[cfg(test)]
mod quality_tests {
    use super::*;

    #[test]
    fn labels() {
        assert_eq!(quality_label("2160"), "2160p (4K)");
        assert_eq!(quality_label("720"), "720p");
        assert_eq!(quality_label("auto"), "Авто");
    }

    #[test]
    fn on_accent_is_readable() {
        assert_eq!(on_accent_color(0xFFFFFF), 0x111111);
        assert_eq!(on_accent_color(0xFFC107), 0x111111);
        assert_eq!(on_accent_color(0xFF8A1F), 0x111111);
        assert_eq!(on_accent_color(0x000000), 0xFFFFFF);
        assert_eq!(on_accent_color(0x1A237E), 0xFFFFFF);
    }

    #[test]
    fn download_quality_defaults_to_ask() {
        let s = Settings::default();
        assert_eq!(download_quality_choice(&s), None);
        let s = Settings { download_quality: "2160".into(), ..Settings::default() };
        assert_eq!(download_quality_choice(&s).as_deref(), Some("2160"));
    }
}
