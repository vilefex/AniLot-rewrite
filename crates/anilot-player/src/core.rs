//! Общее состояние плеера и конечный автомат (`Engine`). Им пользуются поток команд,
//! поток событий и публичный `PlayerController`.

use crate::backend::MpvBackend;
use crate::commands::Cmd;
use crate::session::{PlayerSession, PositionKey};
use crate::settings::{Platform, PlayerSettings};
use crate::state::*;
use anilot_core::aniskip::{SkipKind as CoreSkip, SkipMarkers};
use std::collections::HashSet;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Хранилище позиции и настроек. Реализация для приложения — [`crate::store::CoreStore`].
pub trait PlayerStore: Send + Sync {
    fn load_position(&self, key: &PositionKey) -> f64;
    /// `secs < 5` или `0` — удалить запись. Вызывается не чаще раза в ~10 секунд воспроизведения.
    fn save_position(&self, key: &PositionKey, secs: f64);
    fn save_settings(&self, settings: &PlayerSettings);
}

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Минимальный интервал между снимками для интерфейса (объединение событий).
const PUBLISH_INTERVAL: Duration = Duration::from_millis(100);
const SAVE_INTERVAL: Duration = Duration::from_secs(10);

#[derive(Default)]
pub(crate) struct Flags {
    pub loaded: bool,
    pub paused: bool,
    pub seeking: bool,
    pub cache_pause: bool,
    pub eof: bool,
    pub errored: bool,
}

pub(crate) struct Core {
    pub snap: PlayerSnapshot,
    pub flags: Flags,
    pub session: Option<PlayerSession>,
    pub markers: Option<SkipMarkers>,
    pub auto_skipped: HashSet<SkipKind>,
    pub watched_fired: bool,
    pub end_fired: bool,
    pub pending_subs: Vec<crate::session::ExternalSubtitle>,
    pub retries: u32,
    pub retry_at: Option<Instant>,
    pub last_saved_at: Option<Instant>,
    pub dirty: bool,
    pub last_publish: Instant,
    pub revision: u64,
    /// Монотонный счётчик поколений воспроизведения (`PlayerSnapshot::session_id`).
    pub session_seq: u64,
    /// Пауза, которую запросил пользователь, — выставляется прямо при обработке команд `Play` / `Pause` /
    /// `TogglePause`, а не выводится из состояния. `PlaybackState` для этого не годится: `Seeking` и `Buffering`
    /// имеют приоритет над `Paused`, и пауза, поставленная во время перемотки, из снимка не видна.
    pub user_paused: bool,
}

impl Core {
    fn new(settings: &PlayerSettings) -> Self {
        let snap = PlayerSnapshot {
            speed: settings.speed,
            volume: settings.volume,
            muted: settings.muted,
            audio_delay: settings.audio_delay,
            sub_delay: settings.sub_delay,
            sub_scale: settings.sub_scale,
            sub_pos: settings.sub_pos,
            skip: SkipStatus {
                auto_skip: settings.auto_skip,
                ..Default::default()
            },
            hwdec: HwDecodeInfo {
                requested: settings.hwdec.mpv_value(Platform::current()),
                ..Default::default()
            },
            ..Default::default()
        };
        Self {
            snap,
            flags: Flags::default(),
            session: None,
            markers: None,
            auto_skipped: HashSet::new(),
            watched_fired: false,
            end_fired: false,
            pending_subs: Vec::new(),
            retries: 0,
            retry_at: None,
            last_saved_at: None,
            dirty: true,
            last_publish: Instant::now() - PUBLISH_INTERVAL,
            revision: 0,
            session_seq: 0,
            user_paused: false,
        }
    }

    /// Состояние выводится из набора флагов; единственный источник истины — свойства mpv.
    pub fn recompute(&mut self) {
        let f = &self.flags;
        let state = if self.session.is_none() {
            PlaybackState::Idle
        } else if f.errored {
            PlaybackState::Error
        } else if !f.loaded {
            PlaybackState::Loading
        } else if f.eof {
            PlaybackState::Ended
        } else if f.seeking {
            PlaybackState::Seeking
        } else if f.cache_pause {
            PlaybackState::Buffering
        } else if f.paused {
            PlaybackState::Paused
        } else {
            PlaybackState::Playing
        };
        if self.snap.state != state {
            self.snap.state = state;
            self.dirty = true;
        }
    }

    pub fn begin_session(&mut self, s: &PlayerSession, settings: &PlayerSettings) {
        self.flags = Flags::default();
        self.session = Some(s.clone());
        self.markers = s.markers.clone();
        self.auto_skipped.clear();
        self.watched_fired = false;
        self.end_fired = false;
        self.pending_subs = s.subtitles.clone();
        self.last_saved_at = None;
        let keep_pip = self.snap.pip.active;
        let (speed, volume, muted) = (self.snap.speed, self.snap.volume, self.snap.muted);
        self.snap = PlayerSnapshot {
            title: s.title.clone(),
            position: s.start.max(0.0),
            speed,
            volume,
            muted,
            audio_delay: settings.audio_delay,
            sub_delay: settings.sub_delay,
            sub_scale: settings.sub_scale,
            sub_pos: settings.sub_pos,
            quality_variants: s.variants.clone(),
            active_quality: s.quality.clone(),
            episode: s.episode.clone(),
            skip: SkipStatus {
                segments: segments_from(&s.markers),
                active: None,
                auto_skip: settings.auto_skip,
            },
            hwdec: HwDecodeInfo {
                requested: settings.hwdec.mpv_value(Platform::current()),
                ..Default::default()
            },
            pip: PipState {
                active: keep_pip,
                supported: self.snap.pip.supported,
            },
            shaders: self.snap.shaders.clone(),
            shader_profile: self.snap.shader_profile.clone(),
            ..Default::default()
        };
        self.session_seq += 1;
        self.snap.session_id = self.session_seq;
        // Открытие серии заканчивается командой `pause=no`: новая серия начинается без паузы.
        self.user_paused = false;
        self.recompute();
        self.dirty = true;
    }

    /// Должна ли позиция быть записана сейчас. Возвращает ключ и секунды.
    pub fn due_save(
        &mut self,
        now: Instant,
        force: bool,
        save_enabled: bool,
    ) -> Option<(PositionKey, f64)> {
        if !save_enabled {
            return None;
        }
        let key = self.session.as_ref()?.position_key?;
        if !self.flags.loaded || self.flags.eof {
            return None;
        }
        if !force {
            if self.snap.state != PlaybackState::Playing {
                return None;
            }
            if let Some(t) = self.last_saved_at {
                if now.duration_since(t) < SAVE_INTERVAL {
                    return None;
                }
            }
        }
        self.last_saved_at = Some(now);
        Some((key, self.snap.position))
    }
}

pub(crate) fn segments_from(m: &Option<SkipMarkers>) -> Vec<SkipSegment> {
    let Some(m) = m else { return Vec::new() };
    let mut v = Vec::new();
    for (kind, span) in [
        (SkipKind::Recap, m.recap),
        (SkipKind::Opening, m.opening),
        (SkipKind::Ending, m.ending),
    ] {
        if let Some((a, b)) = span {
            if b > a {
                v.push(SkipSegment {
                    kind,
                    start: a,
                    end: b,
                });
            }
        }
    }
    v.sort_by(|x, y| {
        x.start
            .partial_cmp(&y.start)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    v
}

pub(crate) fn map_skip(k: CoreSkip) -> SkipKind {
    match k {
        CoreSkip::Opening => SkipKind::Opening,
        CoreSkip::Ending => SkipKind::Ending,
        CoreSkip::Recap => SkipKind::Recap,
    }
}

/// Убирает ссылки (в них могут быть токены) из текста лога mpv перед показом пользователю.
pub(crate) fn redact(text: &str) -> String {
    let mut out = Vec::new();
    for tok in text.split_whitespace() {
        let lower = tok.to_ascii_lowercase();
        if lower.contains("http://")
            || lower.contains("https://")
            || lower.contains("token")
            || lower.contains("cookie")
        {
            out.push("<скрыто>");
        } else {
            out.push(tok);
        }
    }
    let s = out.join(" ");
    s.chars().take(400).collect()
}

pub(crate) struct Engine {
    pub backend: Arc<dyn MpvBackend>,
    pub core: Mutex<Core>,
    pub settings: Mutex<PlayerSettings>,
    pub subs: Mutex<Vec<Sender<PlayerEvent>>>,
    pub store: Option<Arc<dyn PlayerStore>>,
    pub platform: Platform,
    pub shader_dir: Mutex<std::path::PathBuf>,
    pub queue: Mutex<Option<Sender<Cmd>>>,
    /// Счётчик изменений видеовыхода + условная переменная: будит ожидающего подтверждения `release_video_output`.
    pub vo_signal: (Mutex<u64>, std::sync::Condvar),
    /// Видео рисует GPU-рендерер libmpv через OpenGL (`vo=libmpv`, невидимый контекст): GLSL-шейдеры доступны.
    pub gl_video: std::sync::atomic::AtomicBool,
    /// Видеоплоскость (macOS, Wayland): ей сообщается о начале каждого нового воспроизведения.
    pub plane: Mutex<Option<Arc<crate::plane::PlaneShared>>>,
}

impl Engine {
    pub fn new(
        backend: Arc<dyn MpvBackend>,
        settings: PlayerSettings,
        store: Option<Arc<dyn PlayerStore>>,
        platform: Platform,
        shader_dir: std::path::PathBuf,
    ) -> Arc<Self> {
        Arc::new(Self {
            backend,
            core: Mutex::new(Core::new(&settings)),
            settings: Mutex::new(settings),
            subs: Mutex::new(Vec::new()),
            store,
            platform,
            shader_dir: Mutex::new(shader_dir),
            queue: Mutex::new(None),
            vo_signal: (Mutex::new(0), std::sync::Condvar::new()),
            gl_video: std::sync::atomic::AtomicBool::new(false),
            plane: Mutex::new(None),
        })
    }

    /// Серия открывается заново (новая серия, смена качества, повтор): видеоплоскость начинает новое поколение.
    pub fn begin_playback(&self) {
        if let Some(p) = lock(&self.plane).as_ref() {
            p.begin_playback();
        }
    }

    /// Пауза, которую запросил пользователь (см. [`Core::user_paused`]).
    pub fn user_paused(&self) -> bool {
        lock(&self.core).user_paused
    }

    /// Поток событий сообщает: видеовыход мог измениться (`video-reconfig`, `file-loaded`, `end-file`).
    pub fn notify_vo_changed(&self) {
        *lock(&self.vo_signal.0) += 1;
        self.vo_signal.1.notify_all();
    }

    pub fn settings(&self) -> PlayerSettings {
        lock(&self.settings).clone()
    }

    /// Изменяет состояние под блокировкой (без вызовов libmpv внутри) и помечает снимок «грязным».
    pub fn update<R>(&self, f: impl FnOnce(&mut Core) -> R) -> R {
        let mut c = lock(&self.core);
        let r = f(&mut c);
        c.dirty = true;
        r
    }

    pub fn snapshot(&self) -> PlayerSnapshot {
        let c = lock(&self.core);
        let mut s = c.snap.clone();
        s.revision = c.revision;
        s
    }

    pub fn emit(&self, ev: PlayerEvent) {
        lock(&self.subs).retain(|tx| tx.send(ev.clone()).is_ok());
    }

    pub fn subscribe(&self) -> Receiver<PlayerEvent> {
        let (tx, rx) = std::sync::mpsc::channel();
        let snap = self.snapshot();
        let _ = tx.send(PlayerEvent::Snapshot(snap));
        lock(&self.subs).push(tx);
        rx
    }

    /// Отправляет снимок подписчикам, если он изменился. Не чаще раза в 100 мс, пока `force` не задан.
    pub fn publish(&self, force: bool) {
        let snap = {
            let mut c = lock(&self.core);
            if !c.dirty {
                return;
            }
            let now = Instant::now();
            if !force && now.duration_since(c.last_publish) < PUBLISH_INTERVAL {
                return;
            }
            c.dirty = false;
            c.last_publish = now;
            c.revision += 1;
            let mut s = c.snap.clone();
            s.revision = c.revision;
            s
        };
        self.emit(PlayerEvent::Snapshot(snap));
    }

    pub fn send(&self, cmd: Cmd) -> bool {
        match lock(&self.queue).as_ref() {
            Some(tx) => tx.send(cmd).is_ok(),
            None => false,
        }
    }

    /// Записывает позицию (если пора) — вызывать без удерживаемой блокировки `core`.
    pub fn save_position_if_due(&self, force: bool) {
        let enabled = lock(&self.settings).save_position;
        let due = lock(&self.core).due_save(Instant::now(), force, enabled);
        if let (Some((key, secs)), Some(store)) = (due, &self.store) {
            store.save_position(&key, secs);
        }
    }

    /// Серия досмотрена: запись позиции удаляется (как в `after_playback` приложения).
    pub fn clear_position(&self) {
        let key = lock(&self.core)
            .session
            .as_ref()
            .and_then(|s| s.position_key);
        if let (Some(key), Some(store)) = (key, &self.store) {
            if lock(&self.settings).save_position {
                store.save_position(&key, 0.0);
            }
        }
    }

    pub fn fail(&self, message: String) {
        let settings = self.settings();
        let (session_id, will_retry, close) = {
            let mut c = lock(&self.core);
            c.flags.errored = true;
            c.snap.error = Some(message.clone());
            c.recompute();
            c.dirty = true;
            let retry = settings.on_error == crate::settings::OnError::Retry
                && c.retries < settings.retry_count;
            if retry {
                c.retries += 1;
                let backoff = Duration::from_millis(1000 * (1u64 << (c.retries - 1).min(4)));
                c.retry_at = Some(Instant::now() + backoff);
            }
            (
                c.snap.session_id,
                retry,
                settings.on_error == crate::settings::OnError::Close,
            )
        };
        self.emit(PlayerEvent::PlaybackError {
            session_id,
            message,
            will_retry,
            close,
        });
        self.publish(true);
    }
}
