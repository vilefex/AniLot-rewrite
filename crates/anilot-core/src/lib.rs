//! AniLot core — всё, что не зависит от интерфейса.
//!
//! Модули повторяют структуру исходного iOS-клиента:
//! * [`anixart`]   — API Anixart (замена `libanixart.xcframework`);
//! * [`sources`]   — разбор видеоисточников (Kodik, Libria, Sibnet, прямые ссылки);
//! * [`providers`] — остальные видеохосты (TSM, Rutube, VK, OK, Mail.ru, Myvi, AllVideo, SovetRomantica,
//!   Collaps, Kinescope, Aksor, CVH, AnimeLib);
//! * [`external`]  — внешние каталоги серий (AnimeLib, AnimeVost, SameBand, YummyAnime) поверх списка Anixart;
//! * [`subtitles`] — WebVTT / SRT / ASS (замена `AniLotSubtitles.mm`);
//! * [`aniskip`]   — метки опенингов и эндингов;
//! * [`shikimori`] — двусторонняя синхронизация (замена `ShikimoriSync.mm`);
//! * [`update`]    — проверка GitHub Releases (замена `AniLotVersion.mm`);
//! * [`images`]    — обложки: HTTPS-апгрейд, альтернативное подключение, прокси-fallback;
//! * [`download`]  — загрузка серий (mp4 и HLS без шифрования);
//! * [`settings`] / [`storage`] — настройки и локальные данные;
//! * [`crypto`]    — AES-256-GCM для запомненных паролей.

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
pub mod update;

pub use error::{Error, Result};

/// Номер версии исходного кода (в iOS-оригинале — `v10`).
pub const APP_NAME: &str = "AniLot";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
