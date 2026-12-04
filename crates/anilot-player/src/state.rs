//! Единая модель состояния плеера: [`PlayerSnapshot`] и [`PlayerEvent`].

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum PlaybackState {
    #[default]
    Idle,
    Loading,
    Buffering,
    Playing,
    Paused,
    Seeking,
    Ended,
    Error,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AudioTrack {
    pub id: i64,
    pub title: String,
    pub lang: String,
    pub codec: String,
    pub channels: Option<i64>,
    pub default: bool,
    pub selected: bool,
    pub external: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SubtitleTrack {
    pub id: i64,
    pub title: String,
    pub lang: String,
    /// `ass`, `subrip`, `webvtt`, `mov_text`, …
    pub codec: String,
    pub default: bool,
    pub forced: bool,
    pub selected: bool,
    pub external: bool,
}

/// Видеодорожка. У HLS master-плейлиста каждый вариант качества — отдельная дорожка.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct VideoTrack {
    pub id: i64,
    pub title: String,
    pub codec: String,
    pub width: i64,
    pub height: i64,
    pub bitrate: Option<i64>,
    pub fps: Option<f64>,
    pub selected: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct VideoInfo {
    pub width: i64,
    pub height: i64,
    pub pixel_format: String,
    pub codec: String,
    pub fps: f64,
    /// Видеовыход mpv (`gpu`, `gpu-next`, …) и графический API (`d3d11`, `opengl`, `vulkan`).
    pub vo: String,
    pub gpu_api: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct HwDecodeInfo {
    /// Что запрошено в настройках (`auto-safe`, `d3d11va`, `no`…).
    pub requested: String,
    /// Что реально работает (`videotoolbox`, `vaapi`, … или `no`).
    pub active: String,
    pub is_hardware: bool,
    /// Причина перехода на программное декодирование (из сообщений mpv, без URL).
    pub fallback_reason: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SkipKind {
    Recap,
    Opening,
    Ending,
}

impl SkipKind {
    pub fn label(self) -> &'static str {
        match self {
            SkipKind::Recap => "Пропустить рекап",
            SkipKind::Opening => "Пропустить опенинг",
            SkipKind::Ending => "Пропустить эндинг",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SkipSegment {
    pub kind: SkipKind,
    pub start: f64,
    pub end: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SkipStatus {
    pub segments: Vec<SkipSegment>,
    /// Сегмент, внутри которого сейчас находится позиция (показываем кнопку «Пропустить»).
    pub active: Option<SkipSegment>,
    pub auto_skip: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct EpisodeInfo {
    pub release_id: i64,
    pub source_id: i64,
    /// Номер серии в источнике (`position` Anixart) — ключ сохранённой позиции.
    pub position: i64,
    /// Индекс в текущем списке серий и их количество (для «следующая/предыдущая»).
    pub index: usize,
    pub count: usize,
    pub release_title: String,
    pub episode_name: String,
}

impl EpisodeInfo {
    pub fn has_next(&self) -> bool {
        self.index + 1 < self.count
    }
    pub fn has_prev(&self) -> bool {
        self.index > 0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PipState {
    /// Платформа и текущий видеовыход умеют PiP.
    pub supported: bool,
    pub active: bool,
}

/// Вариант качества (отдельная ссылка у провайдера, не HLS-дорожка).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QualityVariant {
    pub label: String,
    pub url: String,
}

/// Неизменяемый снимок состояния для интерфейсов (GPUI / Compose / SwiftUI).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PlayerSnapshot {
    /// Растёт при каждом изменении — интерфейс может не перерисовываться без смены ревизии.
    pub revision: u64,
    /// Идентификатор поколения воспроизведения: растёт при каждом `open` / повторе / смене качества.
    /// `0` — сессии ещё не было. События несут тот же номер, поэтому запоздавшее событие старой серии
    /// можно отличить от событий новой.
    pub session_id: u64,
    pub state: PlaybackState,
    pub title: String,
    pub position: f64,
    pub duration: f64,
    /// 0..=100: заполненность кэша при буферизации (`cache-buffering-state`).
    pub buffering_percent: f64,
    /// Сколько секунд вперёд уже в кэше демультиплексора.
    pub buffered_ahead: f64,
    pub speed: f64,
    pub volume: f64,
    pub muted: bool,
    pub audio_tracks: Vec<AudioTrack>,
    pub active_audio: Option<i64>,
    pub subtitle_tracks: Vec<SubtitleTrack>,
    pub active_subtitle: Option<i64>,
    pub video_tracks: Vec<VideoTrack>,
    pub active_video: Option<i64>,
    pub quality_variants: Vec<QualityVariant>,
    pub active_quality: String,
    pub video: VideoInfo,
    pub hwdec: HwDecodeInfo,
    pub audio_delay: f64,
    pub sub_delay: f64,
    pub sub_scale: f64,
    pub sub_pos: i64,
    /// Применённые GLSL-шейдеры в порядке применения.
    pub shaders: Vec<String>,
    pub shader_profile: Option<String>,
    pub shader_errors: Vec<String>,
    pub skip: SkipStatus,
    pub episode: Option<EpisodeInfo>,
    pub pip: PipState,
    pub error: Option<String>,
}

impl PlayerSnapshot {
    pub fn progress(&self) -> f64 {
        if self.duration > 0.0 {
            (self.position / self.duration).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }
}

/// События для интерфейса. Снимки объединяются (не чаще ~10 раз в секунду), остальные — сразу.
#[derive(Clone, Debug, PartialEq)]
pub enum PlayerEvent {
    Snapshot(PlayerSnapshot),
    /// Ошибка воспроизведения (файл не открылся, поток оборвался).
    PlaybackError {
        session_id: u64,
        message: String,
        will_retry: bool,
        close: bool,
    },
    /// Ошибка отдельной команды (например, дорожки с таким id нет).
    CommandFailed {
        command: String,
        message: String,
    },
    /// Ошибка компиляции/загрузки шейдера (текст из лога mpv).
    ShaderError {
        message: String,
    },
    /// Автопропуск сработал.
    Skipped {
        session_id: u64,
        kind: SkipKind,
        to: f64,
    },
    /// Просмотрено нужное количество серии: пора отметить её просмотренной.
    WatchedThreshold {
        session_id: u64,
        episode: Option<EpisodeInfo>,
        position: f64,
        duration: f64,
    },
    /// Серия закончилась; `next_episode` — нужно открыть следующую (настройка «автопереход»).
    EndReached {
        session_id: u64,
        episode: Option<EpisodeInfo>,
        next_episode: bool,
    },
    /// Плеер закрыт, потоки остановлены.
    Closed,
}
