//! AniLot core — общая бизнес-логика и сетевой слой, не зависящие от UI-фреймворка.
//!
//! Основные области:
//! * [`anixart`] — клиент, таблица маршрутов, авторизация и модели Anixart;
//! * [`http`] — HTTP-профили для API, изображений и загрузок;
//! * [`sources`] / [`providers`] — разрешение страниц плееров и прямых видеопотоков;
//! * [`external`] — поиск внешних каталогов серий и объединение результатов с Anixart;
//! * [`hls`] / [`subtitles`] — HLS playlist, варианты качества и текстовые субтитры;
//! * [`download`] — загрузка файлов и HLS, включая AES-128 HLS; DRM и SAMPLE-AES не поддерживаются;
//! * [`images`] — нормализация URL изображений, HTTPS, proxy/fallback и кэширование;
//! * [`shikimori`] / [`titlematch`] — OAuth, синхронизация и сопоставление релизов;
//! * [`aniskip`] — получение и кэширование интервалов пропуска через Shikimori/MAL;
//! * [`settings`] / [`storage`] — настройки и локальное хранилище;
//! * [`crypto`] — AES-256-GCM для сохранённых паролей;
//! * [`torrent`] — торрент-источники (AniLibria, Rutor, Nyaa, Prowlarr, RuTracker, Kinozal) и TorrServer;
//! * [`update`] — проверка GitHub Releases без автоматической установки обновлений.

pub mod aniskip;
pub mod anixart;
pub mod crypto;
pub mod download;
pub mod error;
pub mod external;
pub mod hls;
pub mod http;
pub mod images;
pub mod providers;
pub mod settings;
pub mod shikimori;
pub mod sources;
pub mod storage;
pub mod subtitles;
pub mod titlematch;
pub mod torrent;
pub mod torrent_checksum;
pub mod update;

pub use error::{Error, Result};

/// Номер версии исходного кода (в iOS-оригинале — `v10`).
pub const APP_NAME: &str = "AniLot";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
