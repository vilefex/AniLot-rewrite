//! Встроенный плеер (libmpv) для Kotlin/Swift: `PlayerHandle` — UniFFI-обёртка над
//! `anilot_player::PlayerController`.
//!
//! * Вход — типизированные записи (`PlayerSessionRequest`), выход — JSON (как и во всём мосте:
//!   `PlayerSnapshot`, `PlayerEvent`, `ShaderProfile`… сериализуются serde из `anilot-player`).
//! * Указатели на Surface / CAMetalLayer через UniFFI **не передаются**: нативные адаптеры
//!   (`native_surface.rs`: JNI на Android, C-функция на iOS) находят `PlayerHandle` по числовому id.
//! * Один `PlayerHandle` — один экземпляр mpv. Блокирующие методы (`open`, `close`) вызывайте
//!   из фонового потока; остальные только ставят команду в очередь и возвращаются сразу.

use crate::{err, js, Engine, FfiResult};
use anilot_core::aniskip::SkipMarkers;
use anilot_core::storage::Storage;
use anilot_player::{
    CoreStore, EpisodeInfo, ExternalSubtitle, HwDecodeMode, InitOptions, PlayerController, PlayerEvent, PlayerSession, PlayerSettings,
    PlayerStore, PositionKey, QualityVariant, SeekPrecision, StreamHeaders,
};
use serde_json::json;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(uniffi::Record)]
pub struct PlayerHeader {
    pub name: String,
    pub value: String,
}

#[derive(uniffi::Record)]
pub struct PlayerSubtitleSource {
    pub url: String,
    pub label: String,
    pub lang: String,
}

#[derive(uniffi::Record)]
pub struct PlayerQualitySource {
    pub label: String,
    pub url: String,
}

#[derive(uniffi::Record)]
pub struct PlayerSkipSpan {
    pub start: f64,
    pub end: f64,
}

/// Всё, что нужно плееру для одной серии. Заголовки (Referer, User-Agent, …) идут вместе с запросом
/// и не попадают в логи.
#[derive(uniffi::Record)]
pub struct PlayerSessionRequest {
    pub url: String,
    pub title: String,
    pub headers: Vec<PlayerHeader>,
    pub start_secs: f64,
    pub subtitles: Vec<PlayerSubtitleSource>,
    pub variants: Vec<PlayerQualitySource>,
    pub quality: String,
    pub opening: Option<PlayerSkipSpan>,
    pub ending: Option<PlayerSkipSpan>,
    pub recap: Option<PlayerSkipSpan>,
    pub release_id: i64,
    pub source_id: i64,
    pub position: i64,
    pub index: u32,
    pub count: u32,
    pub release_title: String,
    pub episode_name: String,
}

impl PlayerSessionRequest {
    fn into_session(self) -> FfiResultInner<PlayerSession> {
        let mut s = PlayerSession::new(self.url, self.title);
        s.headers = StreamHeaders::new(self.headers.into_iter().map(|h| (h.name, h.value))).map_err(|e| e.to_string())?;
        s.start = self.start_secs.max(0.0);
        s.subtitles = self.subtitles.into_iter().map(|t| ExternalSubtitle { url: t.url, label: t.label, lang: t.lang }).collect();
        s.variants = self.variants.into_iter().map(|v| QualityVariant { label: v.label, url: v.url }).collect();
        s.quality = self.quality;
        let span = |x: Option<PlayerSkipSpan>| x.map(|x| (x.start, x.end));
        let markers = SkipMarkers { opening: span(self.opening), ending: span(self.ending), recap: span(self.recap) };
        s.markers = (!markers.is_empty()).then_some(markers);
        if self.release_id != 0 {
            s.position_key = Some(PositionKey { release_id: self.release_id, source_id: self.source_id, position: self.position });
            s.episode = Some(EpisodeInfo {
                release_id: self.release_id,
                source_id: self.source_id,
                position: self.position,
                index: self.index as usize,
                count: self.count as usize,
                release_title: self.release_title,
                episode_name: self.episode_name,
            });
        }
        Ok(s)
    }
}

type FfiResultInner<T> = Result<T, String>;

struct Slot {
    controller: Option<PlayerController>,
    events: Option<Receiver<PlayerEvent>>,
    pending: Option<PlayerSession>,
    closed: bool,
}

#[derive(uniffi::Object)]
pub struct PlayerHandle {
    id: u64,
    storage: Storage,
    shader_dir: PathBuf,
    slot: Mutex<Slot>,
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

fn registry() -> &'static Mutex<HashMap<u64, Weak<PlayerHandle>>> {
    static R: OnceLock<Mutex<HashMap<u64, Weak<PlayerHandle>>>> = OnceLock::new();
    R.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Поиск плеера нативными адаптерами по id.
pub(crate) fn lookup(id: u64) -> Option<Arc<PlayerHandle>> {
    lock(registry()).get(&id).and_then(|w| w.upgrade())
}

#[uniffi::export]
impl Engine {
    /// Создаёт плеер. Экземпляр mpv появляется, когда нативная поверхность готова (`attach_surface`),
    /// а сессия, открытая раньше, запускается автоматически.
    pub fn player_create(&self, shader_dir: String) -> Arc<PlayerHandle> {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let h = Arc::new(PlayerHandle {
            id,
            storage: self.storage.clone(),
            shader_dir: PathBuf::from(shader_dir),
            slot: Mutex::new(Slot { controller: None, events: None, pending: None, closed: false }),
        });
        lock(registry()).insert(id, Arc::downgrade(&h));
        h
    }

    /// Настройки плеера (JSON `PlayerSettings`); общие поля берутся из настроек приложения.
    pub fn player_settings(&self) -> FfiResult<String> {
        let app = self.st().settings.clone();
        js(&PlayerSettings::load(&self.storage, &app))
    }

    /// Сохраняет настройки плеера (JSON `PlayerSettings`).
    pub fn player_save_settings(&self, json: String) -> FfiResult<()> {
        let mut s: PlayerSettings = serde_json::from_str(&json).map_err(err)?;
        s.sanitize();
        s.save(&self.storage);
        Ok(())
    }
}

impl PlayerHandle {
    pub(crate) fn id(&self) -> u64 {
        self.id
    }

    fn settings(&self) -> PlayerSettings {
        let app = anilot_core::settings::Settings::load(&self.storage);
        PlayerSettings::load(&self.storage, &app)
    }

    fn with_ctl<R>(&self, f: impl FnOnce(&PlayerController) -> anilot_player::Result<R>) -> FfiResult<R> {
        let slot = lock(&self.slot);
        match &slot.controller {
            Some(c) => f(c).map_err(err),
            None => Err(err("плеер ещё не готов: нет видеоповерхности")),
        }
    }

    /// Нативная поверхность готова. На iOS `wid` — `CAMetalLayer*` и нужен до инициализации mpv;
    /// на Android — глобальная ссылка на `Surface`, mpv получает её после создания.
    pub(crate) fn attach_surface(&self, wid: i64) -> Result<(), String> {
        let mut slot = lock(&self.slot);
        if slot.closed {
            return Err("плеер закрыт".into());
        }
        if let Some(c) = &slot.controller {
            return attach_to_backend(c, wid);
        }
        let store: Arc<dyn PlayerStore> = Arc::new(CoreStore::new(self.storage.clone()));
        let mut init = InitOptions { shader_dir: self.shader_dir.clone(), ..Default::default() };
        if cfg!(target_os = "android") {
            // Видеовыход включается при attach: пока поверхности нет, mpv работает без видео.
            init.extra.push(("vo".into(), "null".into()));
        } else {
            init.wid = Some(wid);
        }
        let c = PlayerController::with_libmpv(self.settings(), Some(store), init).map_err(|e| e.to_string())?;
        if cfg!(target_os = "android") {
            attach_to_backend(&c, wid)?;
        }
        slot.events = Some(c.subscribe());
        if let Some(s) = slot.pending.take() {
            c.open(s).map_err(|e| e.to_string())?;
        }
        slot.controller = Some(c);
        Ok(())
    }

    /// Поверхность уничтожена (Android: `surfaceDestroyed`). Воспроизведение продолжается без видео.
    pub(crate) fn detach_surface(&self) {
        let slot = lock(&self.slot);
        if let Some(c) = &slot.controller {
            let be = c.backend();
            if cfg!(target_os = "android") {
                let _ = be.set_property("vo", "null");
                let _ = be.set_property("force-window", "no");
                let _ = be.set_option_i64("wid", 0);
            } else {
                // iOS: GPU недоступен в фоне — отключаем видеодорожку, звук продолжает играть.
                let _ = be.set_property("vid", "no");
            }
        }
    }

    pub(crate) fn surface_resized(&self, w: i32, h: i32) {
        if let Some(c) = &lock(&self.slot).controller {
            let _ = c.backend().set_property("android-surface-size", &format!("{w}x{h}"));
        }
    }
}

fn attach_to_backend(c: &PlayerController, wid: i64) -> Result<(), String> {
    if cfg!(target_os = "android") {
        let be = c.backend();
        be.set_option_i64("wid", wid).map_err(|e| e.to_string())?;
        be.set_property("vo", "gpu").map_err(|e| e.to_string())?;
        be.set_property("force-window", "yes").map_err(|e| e.to_string())?;
    } else {
        // iOS: тот же слой после возврата в приложение — возобновляем видео.
        c.backend().set_property("vid", "auto").map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn precision(s: &str) -> SeekPrecision {
    match s {
        "exact" => SeekPrecision::Exact,
        "fast" => SeekPrecision::Fast,
        _ => SeekPrecision::Default,
    }
}

fn event_json(e: &PlayerEvent) -> serde_json::Value {
    match e {
        PlayerEvent::Snapshot(s) => json!({"type": "snapshot", "snapshot": s}),
        PlayerEvent::PlaybackError { message, will_retry, close } => json!({"type": "error", "message": message, "will_retry": will_retry, "close": close}),
        PlayerEvent::CommandFailed { command, message } => json!({"type": "command_failed", "command": command, "message": message}),
        PlayerEvent::ShaderError { message } => json!({"type": "shader_error", "message": message}),
        PlayerEvent::Skipped { kind, to } => json!({"type": "skipped", "kind": kind, "to": to}),
        PlayerEvent::WatchedThreshold { episode, position, duration } => {
            json!({"type": "watched", "episode": episode, "position": position, "duration": duration})
        }
        PlayerEvent::EndReached { episode, next_episode } => json!({"type": "ended", "episode": episode, "next_episode": next_episode}),
        PlayerEvent::Closed => json!({"type": "closed"}),
    }
}

#[uniffi::export]
impl PlayerHandle {
    /// Числовой id для нативных адаптеров поверхности.
    pub fn id_value(&self) -> u64 {
        self.id
    }

    /// Открывает серию. Если поверхность ещё не создана, сессия запомнится и стартует при `attach`.
    pub fn open(&self, request: PlayerSessionRequest) -> FfiResult<()> {
        let session = request.into_session().map_err(err)?;
        session.validate().map_err(err)?;
        let mut slot = lock(&self.slot);
        match &slot.controller {
            Some(c) => c.open(session).map_err(err),
            None => {
                slot.pending = Some(session);
                Ok(())
            }
        }
    }

    pub fn play(&self) -> FfiResult<()> {
        self.with_ctl(|c| c.play())
    }
    pub fn pause(&self) -> FfiResult<()> {
        self.with_ctl(|c| c.pause())
    }
    pub fn toggle_pause(&self) -> FfiResult<()> {
        self.with_ctl(|c| c.toggle_pause())
    }
    pub fn stop(&self) -> FfiResult<()> {
        self.with_ctl(|c| c.stop())
    }
    /// `mode`: `default`, `exact`, `fast`.
    pub fn seek(&self, secs: f64, mode: String) -> FfiResult<()> {
        self.with_ctl(|c| c.seek_to(secs, precision(&mode)))
    }
    pub fn seek_relative(&self, delta: f64, mode: String) -> FfiResult<()> {
        self.with_ctl(|c| c.seek_by(delta, precision(&mode)))
    }
    pub fn frame_step(&self, forward: bool) -> FfiResult<()> {
        self.with_ctl(|c| if forward { c.frame_step() } else { c.frame_back_step() })
    }
    pub fn set_speed(&self, v: f64) -> FfiResult<()> {
        self.with_ctl(|c| c.set_speed(v))
    }
    pub fn set_volume(&self, v: f64) -> FfiResult<()> {
        self.with_ctl(|c| c.set_volume(v))
    }
    pub fn set_muted(&self, m: bool) -> FfiResult<()> {
        self.with_ctl(|c| c.set_muted(m))
    }
    pub fn select_audio(&self, id: Option<i64>) -> FfiResult<()> {
        self.with_ctl(|c| c.select_audio(id))
    }
    pub fn select_subtitle(&self, id: Option<i64>) -> FfiResult<()> {
        self.with_ctl(|c| c.select_subtitle(id))
    }
    pub fn select_video_track(&self, id: Option<i64>) -> FfiResult<()> {
        self.with_ctl(|c| c.select_video_track(id))
    }
    pub fn select_quality(&self, label: String) -> FfiResult<()> {
        self.with_ctl(|c| c.select_quality(&label))
    }
    pub fn set_audio_delay(&self, secs: f64) -> FfiResult<()> {
        self.with_ctl(|c| c.set_audio_delay(secs))
    }
    pub fn set_subtitle_delay(&self, secs: f64) -> FfiResult<()> {
        self.with_ctl(|c| c.set_subtitle_delay(secs))
    }
    pub fn set_subtitle_scale(&self, v: f64) -> FfiResult<()> {
        self.with_ctl(|c| c.set_subtitle_scale(v))
    }
    pub fn add_subtitle(&self, url: String, label: String, lang: String) -> FfiResult<()> {
        self.with_ctl(|c| c.add_subtitle(ExternalSubtitle { url, label, lang }))
    }
    pub fn skip_current(&self) -> FfiResult<()> {
        self.with_ctl(|c| c.skip_current())
    }
    pub fn retry(&self) -> FfiResult<()> {
        self.with_ctl(|c| c.retry())
    }

    /// Профили шейдеров (JSON `[ShaderProfile]`): встроенные Anime4K и пользовательские.
    pub fn shader_profiles(&self) -> FfiResult<String> {
        js(&self.settings().all_profiles())
    }
    /// Совместимость профиля с текущим GPU-бэкендом (JSON `Compat`).
    pub fn shader_compat(&self, id: String) -> FfiResult<String> {
        self.with_ctl(|c| Ok(c.shader_compat(&id))).and_then(|v| js(&v))
    }
    pub fn set_shader_profile(&self, id: Option<String>) -> FfiResult<()> {
        self.with_ctl(|c| c.set_shader_profile(id))
    }
    pub fn set_shaders(&self, files: Vec<String>) -> FfiResult<()> {
        self.with_ctl(|c| c.set_shaders(files))
    }

    /// `auto`, `off` или имя механизма (`mediacodec`, `videotoolbox`…).
    pub fn set_hwdec(&self, mode: String) -> FfiResult<()> {
        let m = match mode.as_str() {
            "auto" => HwDecodeMode::Auto,
            "off" | "no" => HwDecodeMode::Off,
            other => HwDecodeMode::Prefer(other.to_string()),
        };
        self.with_ctl(|c| c.set_hwdec(m))
    }
    pub fn apply_settings(&self, json: String) -> FfiResult<()> {
        let s: PlayerSettings = serde_json::from_str(&json).map_err(err)?;
        self.with_ctl(|c| c.apply_settings(s))
    }

    pub fn set_pip_supported(&self, supported: bool) {
        if let Some(c) = &lock(&self.slot).controller {
            c.set_pip_supported(supported);
        }
    }
    pub fn set_pip_active(&self, active: bool) {
        if let Some(c) = &lock(&self.slot).controller {
            c.set_pip_active(active);
        }
    }

    /// Текущий снимок (JSON `PlayerSnapshot`). Дёшево: клон небольшой структуры под коротким мьютексом.
    pub fn snapshot(&self) -> FfiResult<String> {
        match &lock(&self.slot).controller {
            Some(c) => js(&c.snapshot()),
            None => js(&anilot_player::PlayerSnapshot::default()),
        }
    }

    /// Накопленные события (JSON-массив). Снимки объединены: в пакете не больше одного, последний.
    pub fn poll_events(&self) -> FfiResult<String> {
        let slot = lock(&self.slot);
        let Some(rx) = &slot.events else { return Ok("[]".into()) };
        let mut out = Vec::new();
        let mut last_snapshot = None;
        for ev in rx.try_iter() {
            match ev {
                PlayerEvent::Snapshot(_) => last_snapshot = Some(event_json(&ev)),
                other => out.push(event_json(&other)),
            }
        }
        out.extend(last_snapshot);
        js(&out)
    }

    /// Останавливает потоки и освобождает mpv (блокирующий — вызывать из фонового потока).
    pub fn close(&self) {
        let controller = {
            let mut slot = lock(&self.slot);
            slot.closed = true;
            slot.pending = None;
            slot.events = None;
            slot.controller.take()
        };
        if let Some(c) = controller {
            c.shutdown();
        }
        lock(registry()).remove(&self.id);
    }
}

impl Drop for PlayerHandle {
    fn drop(&mut self) {
        let c = lock(&self.slot).controller.take();
        if let Some(c) = c {
            c.shutdown();
        }
    }
}
