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
use std::any::Any;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};
use std::time::Duration;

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

/// Владелец нативного объекта поверхности (Android: `GlobalRef` на `Surface`). Объект живёт, пока mpv может им пользоваться:
/// освобождается только после подтверждённого отпускания видеовыхода (`wait_video_output_released`) либо после `shutdown` mpv.
pub(crate) type SurfaceToken = Box<dyn Any + Send>;

/// Как нативная поверхность передаётся в mpv.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SurfaceKind {
    /// Android: `wid` — `jobject Surface`, видеовыход включается при attach и выключается (`vo=null`) при detach.
    AndroidSurface,
    /// iOS: `wid` — `CAMetalLayer*`, нужен уже при инициализации mpv; фон отключает видеодорожку (`vid=no`).
    MetalLayer,
}

impl SurfaceKind {
    fn current() -> Self {
        if cfg!(target_os = "android") {
            SurfaceKind::AndroidSurface
        } else {
            SurfaceKind::MetalLayer
        }
    }
}

/// Сколько ждём подтверждения отпускания поверхности. Таймаут — защита от зависания UI-потока, а не замена подтверждению:
/// при истечении поверхность остаётся живой (`retired`) до `close()`.
const VO_RELEASE_TIMEOUT: Duration = Duration::from_secs(2);

pub(crate) type Factory = Box<
    dyn Fn(
            PlayerSettings,
            Option<Arc<dyn PlayerStore>>,
            InitOptions,
        ) -> anilot_player::Result<PlayerController>
        + Send
        + Sync,
>;

/// Короткоживущее состояние (блокировка держится только на время чтения/записи полей, без вызовов mpv).
struct Slot {
    controller: Option<PlayerController>,
    events: Option<Receiver<PlayerEvent>>,
    pending: Option<PlayerSession>,
    closed: bool,
    /// Состояние PiP хранится здесь, а не только в контроллере: Activity сообщает его до появления поверхности.
    pip_supported: bool,
    pip_active: bool,
    last_surface_error: Option<String>,
}

struct Attached {
    token: SurfaceToken,
}

/// Состояние жизненного цикла поверхности. Мьютекс над ним — «блокировка жизненного цикла»: attach, detach, resize и close
/// выполняются строго по очереди и могут держать его на время вызовов mpv. Порядок блокировок: `surface` → `slot` (никогда наоборот).
#[derive(Default)]
struct Surface {
    attached: Option<Attached>,
    /// Поверхности, отпускание которых не подтверждено: остаются живыми до `close()`.
    retired: Vec<SurfaceToken>,
    size: Option<(i32, i32)>,
    /// iOS: последний переданный слой (тот же указатель повторно не устанавливается).
    last_wid: Option<i64>,
}

#[derive(uniffi::Object)]
pub struct PlayerHandle {
    id: u64,
    storage: Storage,
    shader_dir: PathBuf,
    kind: SurfaceKind,
    factory: Factory,
    slot: Mutex<Slot>,
    surface: Mutex<Surface>,
    /// Растёт при каждом detach/close: attach, начатый раньше, прерывается на ближайшей контрольной точке.
    detach_seq: AtomicU64,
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
        let factory: Factory =
            Box::new(|settings, store, init| PlayerController::with_libmpv(settings, store, init));
        PlayerHandle::create(
            self.storage.clone(),
            PathBuf::from(shader_dir),
            SurfaceKind::current(),
            factory,
        )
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
    pub(crate) fn create(
        storage: Storage,
        shader_dir: PathBuf,
        kind: SurfaceKind,
        factory: Factory,
    ) -> Arc<PlayerHandle> {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let h = Arc::new(PlayerHandle {
            id,
            storage,
            shader_dir,
            kind,
            factory,
            slot: Mutex::new(Slot {
                controller: None,
                events: None,
                pending: None,
                closed: false,
                pip_supported: false,
                pip_active: false,
                last_surface_error: None,
            }),
            surface: Mutex::new(Surface::default()),
            detach_seq: AtomicU64::new(0),
        });
        lock(registry()).insert(id, Arc::downgrade(&h));
        h
    }

    pub(crate) fn id(&self) -> u64 {
        self.id
    }

    fn settings(&self) -> PlayerSettings {
        let app = anilot_core::settings::Settings::load(&self.storage);
        PlayerSettings::load(&self.storage, &app)
    }

    /// Клон контроллера: блокировка `slot` не удерживается во время вызовов mpv.
    fn controller(&self) -> Option<PlayerController> {
        lock(&self.slot).controller.clone()
    }

    fn is_closed(&self) -> bool {
        lock(&self.slot).closed
    }

    fn with_ctl<R>(
        &self,
        f: impl FnOnce(&PlayerController) -> anilot_player::Result<R>,
    ) -> FfiResult<R> {
        match self.controller() {
            Some(c) => f(&c).map_err(err),
            None => Err(err("плеер ещё не готов: нет видеоповерхности")),
        }
    }

    fn fail_surface(&self, message: String) -> String {
        lock(&self.slot).last_surface_error = Some(message.clone());
        message
    }

    /// Нативная поверхность готова. `token` владеет нативным объектом (Android: `GlobalRef`); при любой ошибке он
    /// освобождается только когда mpv заведомо перестал им пользоваться.
    ///
    /// Android: `wid` — `jobject Surface`; mpv создаётся с `vo=null`, видеовыход включается здесь.
    /// iOS: `wid` — `CAMetalLayer*`; нужен до инициализации mpv. Вызывающая сторона держит слой живым до подтверждённого
    /// `detach_surface` / `close`.
    pub(crate) fn attach_surface(&self, wid: i64, token: SurfaceToken) -> Result<(), String> {
        let seq = self.detach_seq.load(Ordering::Acquire);
        let mut sf = lock(&self.surface);
        let result = self.attach_locked(&mut sf, wid, token, seq);
        if let Err(e) = &result {
            self.fail_surface(e.clone());
        }
        result
    }

    fn attach_locked(
        &self,
        sf: &mut Surface,
        wid: i64,
        token: SurfaceToken,
        seq: u64,
    ) -> Result<(), String> {
        if self.is_closed() {
            return Err("плеер закрыт".into());
        }
        // 1. Прежняя поверхность (поворот, пересоздание SurfaceView) отпускается ДО использования новой.
        if !self.release_locked(sf) {
            return Err("предыдущая поверхность ещё используется видеовыходом".into());
        }
        let aborted = || self.detach_seq.load(Ordering::Acquire) != seq;
        match self.controller() {
            Some(c) => {
                if aborted() {
                    return Err("поверхность уничтожена до завершения подключения".into());
                }
                self.bind_existing(sf, &c, wid, token)?;
                self.apply_size(sf, &c);
                Ok(())
            }
            None => {
                let c = self.create_controller(wid)?;
                if aborted() || self.is_closed() {
                    c.shutdown();
                    return Err("поверхность уничтожена до завершения подключения".into());
                }
                // Новый экземпляр mpv: при любой ошибке он уничтожается целиком (после этого VO заведомо не существует).
                if self.kind == SurfaceKind::AndroidSurface {
                    if let Err(e) = bind_android(&c, wid) {
                        c.shutdown();
                        return Err(e);
                    }
                }
                {
                    let mut slot = lock(&self.slot);
                    if slot.closed {
                        drop(slot);
                        c.shutdown();
                        return Err("плеер закрыт".into());
                    }
                    slot.events = Some(c.subscribe());
                    // Состояние, сообщённое до появления контроллера (PiP), применяется при инициализации.
                    c.set_pip_supported(slot.pip_supported);
                    c.set_pip_active(slot.pip_active);
                    if let Some(s) = slot.pending.take() {
                        if let Err(e) = c.open(s) {
                            slot.events = None;
                            drop(slot);
                            c.shutdown();
                            return Err(e.to_string());
                        }
                    }
                    slot.controller = Some(c.clone());
                }
                sf.attached = Some(Attached { token });
                sf.last_wid = Some(wid);
                self.apply_size(sf, &c);
                Ok(())
            }
        }
    }

    fn create_controller(&self, wid: i64) -> Result<PlayerController, String> {
        let store: Arc<dyn PlayerStore> = Arc::new(CoreStore::new(self.storage.clone()));
        let mut init = InitOptions {
            shader_dir: self.shader_dir.clone(),
            ..Default::default()
        };
        match self.kind {
            // Видеовыход включается при attach: пока поверхности нет, mpv работает без видео.
            SurfaceKind::AndroidSurface => init.extra.push(("vo".into(), "null".into())),
            SurfaceKind::MetalLayer => init.wid = Some(wid),
        }
        (self.factory)(self.settings(), Some(store), init).map_err(|e| e.to_string())
    }

    /// Повторное подключение к уже существующему mpv (поворот, возврат из фона).
    fn bind_existing(
        &self,
        sf: &mut Surface,
        c: &PlayerController,
        wid: i64,
        token: SurfaceToken,
    ) -> Result<(), String> {
        match self.kind {
            SurfaceKind::AndroidSurface => {
                // Запись до первого изменения mpv: любой сбой ниже освобождает поверхность через `release_locked`.
                sf.attached = Some(Attached { token });
                if let Err(e) = bind_android(c, wid) {
                    self.release_locked(sf);
                    return Err(e);
                }
            }
            SurfaceKind::MetalLayer => {
                let be = c.backend();
                if sf.last_wid != Some(wid) {
                    // Новый CAMetalLayer (View пересоздан): без смены `wid` mpv продолжил бы рисовать в старый слой.
                    be.set_option_i64("wid", wid)
                        .map_err(|e| format!("не удалось передать новый CAMetalLayer: {e}"))?;
                }
                be.set_property("vid", "auto").map_err(|e| e.to_string())?;
                sf.attached = Some(Attached { token });
                sf.last_wid = Some(wid);
            }
        }
        Ok(())
    }

    fn apply_size(&self, sf: &Surface, c: &PlayerController) {
        if self.kind == SurfaceKind::AndroidSurface && sf.attached.is_some() {
            if let Some((w, h)) = sf.size {
                let _ = c
                    .backend()
                    .set_property("android-surface-size", &format!("{w}x{h}"));
            }
        }
    }

    /// Отключает видеовыход и освобождает поверхность **только после подтверждения** движка. `true` — поверхность свободна.
    fn release_locked(&self, sf: &mut Surface) -> bool {
        let Some(att) = sf.attached.take() else {
            return sf.retired.is_empty() || self.confirm_retired(sf);
        };
        let confirmed = match self.controller() {
            None => true, // mpv не создан или уже уничтожен — поверхность никто не использовал
            Some(c) => self.disable_output(&c),
        };
        if confirmed {
            drop(att.token);
            sf.retired.clear();
        } else {
            sf.retired.push(att.token);
        }
        confirmed
    }

    /// Повторная попытка подтвердить освобождение ранее не подтверждённых поверхностей.
    fn confirm_retired(&self, sf: &mut Surface) -> bool {
        let confirmed = match self.controller() {
            None => true,
            Some(c) => self.disable_output(&c),
        };
        if confirmed {
            sf.retired.clear();
        }
        confirmed
    }

    fn disable_output(&self, c: &PlayerController) -> bool {
        let be = c.backend();
        match self.kind {
            SurfaceKind::AndroidSurface => {
                let _ = be.set_property("vo", "null");
                let _ = be.set_property("force-window", "no");
            }
            SurfaceKind::MetalLayer => {
                // GPU недоступен в фоне: видеодорожка выключается, звук продолжает играть.
                let _ = be.set_property("vid", "no");
                let _ = be.set_property("force-window", "no");
            }
        }
        c.wait_video_output_released(VO_RELEASE_TIMEOUT)
            .unwrap_or(false)
    }

    /// Поверхность уничтожена (Android: `surfaceDestroyed`, iOS: уход в фон / закрытие View). Воспроизведение звука продолжается.
    /// Возвращает `true`, если движок подтвердил, что поверхность больше не используется. До этого момента вызывающая
    /// сторона обязана держать нативный объект живым (на Android — до возврата из `surfaceDestroyed`; Rust хранит `GlobalRef` сам).
    pub(crate) fn detach_surface(&self) -> bool {
        self.detach_seq.fetch_add(1, Ordering::AcqRel);
        let mut sf = lock(&self.surface);
        self.release_locked(&mut sf)
    }

    pub(crate) fn surface_resized(&self, w: i32, h: i32) {
        let mut sf = lock(&self.surface);
        sf.size = Some((w, h));
        if let Some(c) = self.controller() {
            self.apply_size(&sf, &c);
        }
    }
}

/// Android: `wid` задаётся до включения видеовыхода (mpv читает его при создании VO).
fn bind_android(c: &PlayerController, wid: i64) -> Result<(), String> {
    let be = c.backend();
    be.set_option_i64("wid", wid).map_err(|e| e.to_string())?;
    be.set_property("vo", "gpu").map_err(|e| e.to_string())?;
    be.set_property("force-window", "yes")
        .map_err(|e| e.to_string())?;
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
        if slot.closed {
            return Err(err("плеер закрыт"));
        }
        match slot.controller.clone() {
            Some(c) => {
                drop(slot);
                c.open(session).map_err(err)
            }
            // Поверхности ещё нет: серия запомнится и стартует при attach (последняя открытая заменяет предыдущую).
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

    /// Android: поддержка PiP известна уже в `onCreate`, до создания контроллера — значение сохраняется здесь
    /// и применяется при инициализации.
    pub fn set_pip_supported(&self, supported: bool) {
        let c = {
            let mut slot = lock(&self.slot);
            slot.pip_supported = supported;
            slot.controller.clone()
        };
        if let Some(c) = c {
            c.set_pip_supported(supported);
        }
    }
    pub fn set_pip_active(&self, active: bool) {
        let c = {
            let mut slot = lock(&self.slot);
            slot.pip_active = active;
            slot.controller.clone()
        };
        if let Some(c) = c {
            c.set_pip_active(active);
        }
    }

    /// Причина последнего отказа подключения поверхности (для сообщения пользователю), если была.
    pub fn surface_error(&self) -> Option<String> {
        lock(&self.slot).last_surface_error.clone()
    }

    /// Текущий снимок (JSON `PlayerSnapshot`). Дёшево: клон небольшой структуры под коротким мьютексом.
    pub fn snapshot(&self) -> FfiResult<String> {
        match self.controller() {
            Some(c) => js(&c.snapshot()),
            None => {
                // До появления поверхности снимок отражает уже известное состояние PiP.
                let slot = lock(&self.slot);
                let mut snap = anilot_player::PlayerSnapshot::default();
                snap.pip.supported = slot.pip_supported;
                snap.pip.active = slot.pip_active;
                js(&snap)
            }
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

    /// Останавливает потоки и освобождает mpv (блокирующий — вызывать из фонового потока). Идемпотентен.
    ///
    /// Порядок: запрет новых attach → ожидание уже выполняющихся attach/detach/resize (блокировка жизненного цикла) →
    /// `mpv_terminate_destroy` (после него VO заведомо не существует) → только теперь освобождаются нативные поверхности.
    pub fn close(&self) {
        {
            let mut slot = lock(&self.slot);
            slot.closed = true;
            slot.pending = None;
            slot.events = None;
        }
        self.detach_seq.fetch_add(1, Ordering::AcqRel);
        let mut sf = lock(&self.surface);
        let controller = lock(&self.slot).controller.take();
        if let Some(c) = controller {
            c.shutdown();
        }
        sf.attached = None;
        sf.retired.clear();
        drop(sf);
        lock(registry()).remove(&self.id);
    }
}

impl Drop for PlayerHandle {
    fn drop(&mut self) {
        let c = self
            .slot
            .get_mut()
            .unwrap_or_else(|e| e.into_inner())
            .controller
            .take();
        if let Some(c) = c {
            c.shutdown();
        }
        // Нативные поверхности (`Surface`) освобождаются после этого вместе с полем `surface`.
        lock(registry()).remove(&self.id);
    }
}

#[cfg(test)]
#[path = "player_tests.rs"]
mod tests;
