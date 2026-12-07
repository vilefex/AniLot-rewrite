//! `PlayerController` — единый публичный API плеера. Все методы неблокирующие: они ставят
//! команду в очередь `MpvCommandQueue`, результат приходит через [`PlayerEvent`] / [`PlayerSnapshot`].

use crate::backend::MpvBackend;
use crate::commands::{self, Cmd, SeekPrecision};
use crate::core::{lock, Engine, PlayerStore};
use crate::error::{PlayerError, Result};
use crate::events;
use crate::queue::CommandQueue;
use crate::session::{ExternalSubtitle, PlayerSession};
use crate::settings::{HwDecodeMode, Platform, PlayerSettings};
use crate::shaders::{Compat, ShaderProfile};
use crate::state::*;
use crate::plane::{self, PlaneShared};
use crate::swvideo::{self, VideoOutput};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

/// Параметры создания экземпляра mpv.
#[derive(Clone, Debug, Default)]
pub struct InitOptions {
    /// Нативная поверхность (`wid`): HWND, X11 Window, `Surface` (Android) или `CAMetalLayer*` (iOS).
    pub wid: Option<i64>,
    /// Нет встроенной поверхности: libmpv открывает собственное окно. Остался только для отладки —
    /// desktop-приложение использует [`InitOptions::software_video`].
    pub detached_window: bool,
    /// Видео рисуется libmpv в память (`vo=libmpv`, render API `sw`) и показывается самим интерфейсом внутри
    /// окна приложения ([`PlayerController::video`]). Никаких нативных окон и поверхностей, поэтому нет
    /// «воздушного пространства» и артефактов, а Wayland и macOS работают так же, как Windows и X11.
    /// Шейдеры Anime4K (GLSL) работают только при [`InitOptions::gpu_video`] (и успешном создании контекста OpenGL).
    pub software_video: bool,
    /// В режиме [`InitOptions::software_video`] пробовать GPU-рендерер: libmpv рисует через OpenGL во внеэкранный буфер
    /// (невидимый контекст, см. [`crate::glctx`]), кадр читается в память. Это единственный путь, на котором работают
    /// GLSL-шейдеры Anime4K. Не удалось создать контекст — тихо остаётся программный рендерер (шейдеры недоступны).
    /// Переменная окружения `ANILOT_SOFTWARE_VIDEO=1` отключает GPU-путь.
    pub gpu_video: bool,
    /// Видеоплоскость без копий через CPU ([`crate::plane`], render API): libmpv рисует кадры прямо в приёмник на GPU
    /// (IOSurface на macOS, `wl_subsurface` на Wayland), а ритм задаёт интерфейс тиками «после отрисовки»
    /// ([`crate::plane::after_render`]). Взаимоисключимо с [`InitOptions::software_video`]. Для Windows и X11
    /// плоскость нативная: создайте окно ([`crate::surface::create`]) и передайте его в [`InitOptions::wid`].
    pub plane: Option<Arc<PlaneShared>>,
    /// Каталог с GLSL-шейдерами Anime4K (ресурсы приложения).
    pub shader_dir: PathBuf,
    /// Дополнительные опции mpv (перекрывают базовые).
    pub extra: Vec<(String, String)>,
    pub platform: Option<Platform>,
}

struct Inner {
    engine: Arc<Engine>,
    video: Option<Arc<VideoOutput>>,
    plane: Option<Arc<PlaneShared>>,
    /// Видеоплоскость запрашивалась, но создать её не удалось: причина. Плеер работает через память ([`PlayerController::video`]).
    plane_fallback: Option<String>,
    stop: Arc<AtomicBool>,
    closed: AtomicBool,
    threads: Mutex<Vec<JoinHandle<()>>>,
    /// `true`, когда `shutdown` полностью завершён (mpv уничтожен). Параллельные вызовы `shutdown` ждут его, а не возвращаются раньше.
    done: (Mutex<bool>, Condvar),
}

/// `hwdec` → варианты `*-copy` (кадр копируется в память): единственный аппаратный декодер, пригодный там, где нет
/// интеропа с GPU видеовыхода.
fn to_copy_hwdec(v: &str) -> String {
    v.split(',').map(|h| if h == "no" || h.ends_with("-copy") { h.to_string() } else { format!("{h}-copy") }).collect::<Vec<_>>().join(",")
}

/// Видеовыход «через память»: поток, из которого интерфейс забирает кадры BGRA.
struct MemoryVideo {
    out: Arc<VideoOutput>,
    handle: JoinHandle<()>,
    /// Рисует GPU-рендерер (OpenGL во внеэкранный буфер, шейдеры доступны), а не программный.
    gl: bool,
}

/// Запускает вывод через память: сначала GPU-рендерер (если `prefer_gpu`), при неудаче — программный.
fn start_memory_video(backend: &Arc<dyn MpvBackend>, stop: &Arc<AtomicBool>, prefer_gpu: bool) -> Result<MemoryVideo> {
    let out = VideoOutput::new();
    let wake_out = out.clone();
    let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || wake_out.signal());
    if prefer_gpu {
        // GPU-путь: контекст OpenGL привязывается к потоку отрисовки, поэтому рендерер создаётся ВНУТРИ потока.
        let (tx, rx) = std::sync::mpsc::channel::<bool>();
        let (b, w, o, st) = (backend.clone(), wake.clone(), out.clone(), stop.clone());
        let spawned = std::thread::Builder::new().name("anilot-mpv-video".into()).spawn(move || match b.create_gl_renderer(w) {
            Ok(renderer) => {
                let _ = tx.send(true);
                swvideo::run(renderer, o, st);
            }
            Err(_) => {
                let _ = tx.send(false);
            }
        });
        if let Ok(handle) = spawned {
            if rx.recv().unwrap_or(false) {
                return Ok(MemoryVideo { out, handle, gl: true });
            }
            let _ = handle.join(); // поток уже завершился: GPU-путь недоступен
        }
    }
    // Программный путь: кадры BGRA рисует сам libmpv на CPU.
    let renderer = backend.create_sw_renderer(wake)?;
    let (o, st) = (out.clone(), stop.clone());
    let handle = std::thread::Builder::new()
        .name("anilot-mpv-video".into())
        .spawn(move || swvideo::run(renderer, o, st))
        .map_err(|e| PlayerError::Io(e.to_string()))?;
    Ok(MemoryVideo { out, handle, gl: false })
}

/// Запускает поток видеоплоскости: приёмник (EGL/IOSurface) и рендерер создаются в нём. `Err` — причина отказа; поток к
/// этому моменту уже завершён и все созданные им объекты (EGL, `wl_subsurface`) освобождены.
fn start_plane(backend: &Arc<dyn MpvBackend>, stop: &Arc<AtomicBool>, shared: &Arc<PlaneShared>) -> std::result::Result<JoinHandle<()>, String> {
    let (tx, rx) = std::sync::mpsc::channel::<std::result::Result<(), String>>();
    let (b, st, sh) = (backend.clone(), stop.clone(), shared.clone());
    let spawned = std::thread::Builder::new().name("anilot-mpv-plane".into()).spawn(move || {
        let wake_shared = sh.clone();
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || wake_shared.pacer.mpv_wake());
        let made = plane::create_sink(&sh).and_then(|sink| b.create_plane_renderer(sink, wake));
        match made {
            Ok(renderer) => {
                let _ = tx.send(Ok(()));
                let be = b.clone();
                plane::run(renderer, sh, st, move |fps| {
                    // mpv не видит цепочку показа интерфейса: частоту дисплея сообщаем сами.
                    let _ = be.set_property("display-fps-override", &format!("{fps:.3}"));
                });
            }
            Err(e) => {
                let _ = tx.send(Err(e.to_string()));
            }
        }
    });
    match spawned {
        Ok(handle) => match rx.recv() {
            Ok(Ok(())) => Ok(handle),
            Ok(Err(msg)) => {
                let _ = handle.join();
                Err(msg)
            }
            Err(_) => {
                let _ = handle.join();
                Err("поток видеоплоскости завершился при создании".into())
            }
        },
        Err(e) => Err(e.to_string()),
    }
}

#[derive(Clone)]
pub struct PlayerController {
    inner: Arc<Inner>,
}

impl PlayerController {
    /// Создаёт плеер на готовом бэкенде (экземпляр mpv ещё не инициализирован).
    pub fn new(
        backend: Arc<dyn MpvBackend>,
        mut settings: PlayerSettings,
        store: Option<Arc<dyn PlayerStore>>,
        init: InitOptions,
    ) -> Result<Self> {
        settings.sanitize();
        let platform = init.platform.unwrap_or(Platform::current());
        let mut options: Vec<(String, String)> = settings
            .init_options(platform)
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect();
        if init.software_video {
            // GPU-видеовыходы здесь не нужны: libmpv отдаёт кадры в память.
            options.retain(|(k, _)| !matches!(k.as_str(), "vo" | "gpu-api" | "gpu-context" | "opengl-es"));
            options.push(("vo".into(), "libmpv".into()));
            // Кадры уходят в память, GPU-интеропа нет: аппаратный декодер работает только в варианте `*-copy`
            // (запасной путь; основной — видеоплоскость без копий, см. `InitOptions::plane`).
            for (_, v) in options.iter_mut().filter(|(k, _)| k == "hwdec") {
                *v = to_copy_hwdec(v);
            }
            // Свой экранный вывод mpv не нужен — окно создаёт интерфейс.
            options.push(("force-window".into(), "no".into()));
        } else if init.plane.is_some() {
            // Кадры рисует render API в приёмник на GPU; своего окна у mpv нет.
            options.retain(|(k, _)| !matches!(k.as_str(), "vo" | "gpu-api" | "gpu-context" | "opengl-es"));
            options.push(("vo".into(), "libmpv".into()));
            options.push(("force-window".into(), "no".into()));
        } else if init.detached_window {
            options.push(("force-window".into(), "yes".into()));
            options.push(("title".into(), "AniLot".into()));
            options.push(("border".into(), "yes".into()));
        }
        options.extend(init.extra.iter().cloned());
        for (k, v) in &options {
            // Часть опций зависит от сборки mpv (gpu-next, opengl-es…) — неизвестные не фатальны.
            let _ = backend.set_option(k, v);
        }
        if let Some(wid) = init.wid.filter(|_| !init.software_video && init.plane.is_none()) {
            backend.set_option_i64("wid", wid)?;
        }
        backend.initialize()?;
        events::register(backend.as_ref())?;

        // Видеовыход создаётся сразу после initialize и до открытия файла.
        let stop = Arc::new(AtomicBool::new(false));
        let mut gl_video = false;
        let mut video_thread: Option<JoinHandle<()>> = None;
        let mut plane_shared: Option<Arc<PlaneShared>> = None;
        let mut plane_fallback: Option<String> = None;
        let prefer_gpu = init.gpu_video && std::env::var_os("ANILOT_SOFTWARE_VIDEO").is_none();
        let mut video: Option<Arc<VideoOutput>> = None;
        if init.software_video {
            match start_memory_video(&backend, &stop, prefer_gpu) {
                Ok(mv) => {
                    gl_video = mv.gl;
                    video_thread = Some(mv.handle);
                    video = Some(mv.out);
                }
                Err(e) => {
                    backend.shutdown();
                    return Err(e);
                }
            }
        }

        // Видеоплоскость без CPU-копий: приёмник и рендерер создаются в потоке отрисовки (контекст OpenGL привязан к нему).
        if let Some(shared) = init.plane.clone().filter(|_| video.is_none()) {
            match start_plane(&backend, &stop, &shared) {
                Ok(handle) => {
                    gl_video = true;
                    video_thread = Some(handle);
                    plane_shared = Some(shared);
                }
                // Нет подповерхности, EGL, нужной версии OpenGL или потока — плеер не останавливается, а возвращается
                // к прежнему выводу через память (тот же путь, что `InitOptions::software_video`).
                Err(reason) => {
                    eprintln!("anilot-player: видеоплоскость недоступна ({reason}); вывод через память");
                    // Без интеропа с GPU аппаратный декодер отдаёт кадры в память только в варианте `*-copy`.
                    if let Some((_, v)) = options.iter().rev().find(|(k, _)| k == "hwdec") {
                        let _ = backend.set_property("hwdec", &to_copy_hwdec(v));
                    }
                    match start_memory_video(&backend, &stop, prefer_gpu) {
                        Ok(mv) => {
                            gl_video = mv.gl;
                            video_thread = Some(mv.handle);
                            video = Some(mv.out);
                            plane_fallback = Some(reason);
                        }
                        Err(e) => {
                            backend.shutdown();
                            return Err(PlayerError::Mpv(format!("видеоплоскость: {reason}; вывод через память: {e}")));
                        }
                    }
                }
            }
        }

        let engine = Engine::new(backend, settings, store, platform, init.shader_dir.clone());
        engine.gl_video.store(gl_video, Ordering::Release);
        // Каждое открытие серии начинает новое поколение воспроизведения на плоскости (см. `PlaneShared::begin_playback`).
        *lock(&engine.plane) = plane_shared.clone();

        let e2 = engine.clone();
        let queue = CommandQueue::spawn("anilot-mpv-commands", move |cmd| commands::run(&e2, cmd))
            .map_err(|e| PlayerError::Io(e.to_string()))?;
        *lock(&engine.queue) = Some(queue.tx.clone());

        let (e3, s3) = (engine.clone(), stop.clone());
        let ev = std::thread::Builder::new()
            .name("anilot-mpv-events".into())
            .spawn(move || events::run(e3, s3))
            .map_err(|e| PlayerError::Io(e.to_string()))?;

        let mut threads = vec![queue.handle, ev];
        threads.extend(video_thread);
        let video_out = video;

        Ok(Self {
            inner: Arc::new(Inner {
                engine,
                video: video_out,
                plane: plane_shared,
                plane_fallback,
                stop,
                closed: AtomicBool::new(false),
                threads: Mutex::new(threads),
                done: (Mutex::new(false), Condvar::new()),
            }),
        })
    }

    /// Загружает libmpv (рядом с приложением) и создаёт плеер.
    #[cfg(any(feature = "dynamic", feature = "static-link"))]
    pub fn with_libmpv(
        settings: PlayerSettings,
        store: Option<Arc<dyn PlayerStore>>,
        init: InitOptions,
    ) -> Result<Self> {
        let backend: Arc<dyn MpvBackend> = Arc::new(crate::libmpv::LibMpv::create()?);
        Self::new(backend, settings, store, init)
    }

    fn send(&self, cmd: Cmd) -> Result<()> {
        if self.inner.closed.load(Ordering::Acquire) {
            return Err(PlayerError::Closed);
        }
        if self.inner.engine.send(cmd) {
            Ok(())
        } else {
            Err(PlayerError::Closed)
        }
    }

    /// `true` — видео рисует GPU-рендерер (OpenGL, шейдеры доступны); `false` — программный рендерер или нативная поверхность.
    pub fn gpu_video(&self) -> bool {
        self.inner.engine.gl_video.load(Ordering::Acquire)
    }

    /// Видео для интерфейса (только при [`InitOptions::software_video`]): размер области и готовые кадры.
    pub fn video(&self) -> Option<Arc<VideoOutput>> {
        self.inner.video.clone()
    }

    /// Видеоплоскость без копий (только при [`InitOptions::plane`]): прямоугольник видео, тик «после отрисовки», кадры.
    pub fn plane(&self) -> Option<Arc<PlaneShared>> {
        self.inner.plane.clone()
    }

    /// Причина, по которой запрошенная видеоплоскость не создана и плеер перешёл на вывод через память
    /// ([`PlayerController::video`] вернёт `Some`). `None` — плоскость работает или не запрашивалась.
    pub fn plane_fallback(&self) -> Option<String> {
        self.inner.plane_fallback.clone()
    }

    /// Доступ к бэкенду платформенным адаптерам (смена `wid` при пересоздании поверхности Android).
    pub fn backend(&self) -> Arc<dyn MpvBackend> {
        self.inner.engine.backend.clone()
    }

    /// Ждёт подтверждения, что mpv перестал использовать нативную поверхность.
    ///
    /// Вызывается **после** того, как платформенный адаптер отправил `vo=null` / `vid=no`. Подтверждение — свойство
    /// `current-vo`: пусто (видеовыхода нет) или `null`. Свойство перечитывается при каждом событии
    /// `video-reconfig`/`file-loaded`/`start-file`/`end-file` из потока событий и не реже, чем раз в 20 мс (страховка от
    /// потерянного пробуждения — это интервал опроса условия, а не пауза вместо проверки).
    /// `Ok(true)` — подтверждено или mpv уже закрыт (поверхность не используется); `Ok(false)` — не дождались за `timeout`:
    /// вызывающий обязан **оставить поверхность живой** до `shutdown`.
    pub fn wait_video_output_released(&self, timeout: std::time::Duration) -> Result<bool> {
        let e = &self.inner.engine;
        let deadline = std::time::Instant::now() + timeout;
        loop {
            let seen = *lock(&e.vo_signal.0);
            match e.backend.get_property_strict("current-vo") {
                Ok(None) => return Ok(true),
                Ok(Some(v)) if v.is_empty() || v == "null" => return Ok(true),
                Ok(Some(_)) => {}
                Err(PlayerError::Closed) => return Ok(true),
                Err(err) => return Err(err),
            }
            if self.inner.closed.load(Ordering::Acquire) {
                return Ok(true);
            }
            let now = std::time::Instant::now();
            if now >= deadline {
                return Ok(false);
            }
            let slice = (deadline - now).min(std::time::Duration::from_millis(20));
            let guard = lock(&e.vo_signal.0);
            let _ = e
                .vo_signal
                .1
                .wait_timeout_while(guard, slice, |g| *g == seen);
        }
    }

    // ── Состояние ────────────────────────────────────────────────────────────
    pub fn snapshot(&self) -> PlayerSnapshot {
        self.inner.engine.snapshot()
    }
    /// Первое событие подписчика — текущий снимок.
    pub fn subscribe(&self) -> Receiver<PlayerEvent> {
        self.inner.engine.subscribe()
    }
    pub fn settings(&self) -> PlayerSettings {
        self.inner.engine.settings()
    }

    // ── Воспроизведение ──────────────────────────────────────────────────────
    pub fn open(&self, session: PlayerSession) -> Result<()> {
        session.validate()?;
        self.send(Cmd::Open(Box::new(session)))
    }
    pub fn play(&self) -> Result<()> {
        self.send(Cmd::Play)
    }
    pub fn pause(&self) -> Result<()> {
        self.send(Cmd::Pause)
    }
    pub fn toggle_pause(&self) -> Result<()> {
        self.send(Cmd::TogglePause)
    }
    /// Пауза, которую запросил пользователь: запоминается при обработке команд `play` / `pause` / `toggle_pause`
    /// и поэтому не теряется во время перемотки и буферизации (в снимке в это время `Seeking` / `Buffering`).
    pub fn user_paused(&self) -> bool {
        self.inner.engine.user_paused()
    }
    pub fn stop(&self) -> Result<()> {
        self.send(Cmd::Stop)
    }
    pub fn seek_to(&self, secs: f64, precision: SeekPrecision) -> Result<()> {
        self.send(Cmd::Seek {
            value: secs,
            relative: false,
            precision,
        })
    }
    pub fn seek_by(&self, delta: f64, precision: SeekPrecision) -> Result<()> {
        self.send(Cmd::Seek {
            value: delta,
            relative: true,
            precision,
        })
    }
    pub fn frame_step(&self) -> Result<()> {
        self.send(Cmd::FrameStep)
    }
    pub fn frame_back_step(&self) -> Result<()> {
        self.send(Cmd::FrameBackStep)
    }
    pub fn set_speed(&self, v: f64) -> Result<()> {
        self.send(Cmd::Speed(v))
    }
    pub fn set_volume(&self, v: f64) -> Result<()> {
        self.send(Cmd::Volume(v))
    }
    pub fn set_muted(&self, m: bool) -> Result<()> {
        self.send(Cmd::Mute(m))
    }
    pub fn skip_current(&self) -> Result<()> {
        self.send(Cmd::SkipCurrent)
    }
    pub fn retry(&self) -> Result<()> {
        self.send(Cmd::Retry)
    }

    // ── Дорожки и качество ───────────────────────────────────────────────────
    pub fn select_audio(&self, id: Option<i64>) -> Result<()> {
        self.send(Cmd::Audio(id))
    }
    pub fn select_subtitle(&self, id: Option<i64>) -> Result<()> {
        self.send(Cmd::Subtitle(id))
    }
    /// HLS: выбор варианта качества (дорожки `VideoTrack`); `None` — автоматически.
    pub fn select_video_track(&self, id: Option<i64>) -> Result<()> {
        self.send(Cmd::Video(id))
    }
    /// Вариант качества с отдельной ссылкой: серия открывается заново с той же позиции.
    pub fn select_quality(&self, label: &str) -> Result<()> {
        self.send(Cmd::Quality(label.to_string()))
    }
    pub fn set_audio_delay(&self, secs: f64) -> Result<()> {
        self.send(Cmd::AudioDelay(secs))
    }
    pub fn set_subtitle_delay(&self, secs: f64) -> Result<()> {
        self.send(Cmd::SubDelay(secs))
    }
    pub fn set_subtitle_scale(&self, v: f64) -> Result<()> {
        self.send(Cmd::SubScale(v))
    }
    pub fn set_subtitle_position(&self, v: i64) -> Result<()> {
        self.send(Cmd::SubPos(v))
    }
    pub fn add_subtitle(&self, s: ExternalSubtitle) -> Result<()> {
        self.send(Cmd::AddSubtitle(s))
    }

    // ── Шейдеры ──────────────────────────────────────────────────────────────
    /// Применяет список `.glsl` в заданном порядке (пустой — выключить).
    pub fn set_shaders(&self, files: Vec<String>) -> Result<()> {
        self.send(Cmd::Shaders(files))
    }
    pub fn set_shader_profile(&self, id: Option<String>) -> Result<()> {
        self.send(Cmd::ShaderProfile(id))
    }
    pub fn clear_shaders(&self) -> Result<()> {
        self.send(Cmd::ClearShaders)
    }
    pub fn shader_profiles(&self) -> Vec<ShaderProfile> {
        self.settings().all_profiles()
    }
    /// Совместимость профиля с GPU-бэкендом, на котором сейчас работает видеовыход.
    pub fn shader_compat(&self, profile_id: &str) -> Option<Compat> {
        let p = self.settings().find_profile(profile_id)?;
        Some(p.compat(events::gpu_backend(&self.inner.engine)))
    }

    // ── Настройки / платформа ────────────────────────────────────────────────
    pub fn set_hwdec(&self, mode: HwDecodeMode) -> Result<()> {
        self.send(Cmd::Hwdec(mode))
    }
    pub fn apply_settings(&self, s: PlayerSettings) -> Result<()> {
        self.send(Cmd::ApplySettings(Box::new(s)))
    }
    pub fn set_pip_supported(&self, supported: bool) {
        self.inner
            .engine
            .update(|c| c.snap.pip.supported = supported);
        self.inner.engine.publish(true);
    }
    pub fn set_pip_active(&self, active: bool) {
        self.inner.engine.update(|c| c.snap.pip.active = active);
        self.inner.engine.publish(true);
    }

    /// Текущая серия для повторного запуска на новом экземпляре mpv (аварийное пересоздание плеера после того, как
    /// видеовыход не удалось безопасно отключить). `start` — последняя известная позиция (если ≥ 5 с).
    /// `None` — серия не открыта. Возвращает также признак паузы пользователя.
    pub fn resume_point(&self) -> Option<(PlayerSession, bool)> {
        let e = &self.inner.engine;
        let c = lock(&e.core);
        let mut s = c.session.clone()?;
        if c.snap.position >= 5.0 {
            s.start = c.snap.position;
        }
        // Желание пользователя, а не состояние: во время перемотки состояние — `Seeking`, а не `Paused`.
        Some((s, c.user_paused))
    }

    /// Останавливает потоки и освобождает mpv. Идемпотентно; вызывается и из `Drop`.
    pub fn shutdown(&self) {
        self.inner.shutdown();
    }
}

impl Inner {
    fn shutdown(&self) {
        let i = self;
        if i.closed.swap(true, Ordering::AcqRel) {
            // Другой поток уже закрывает плеер: возвращаемся только когда mpv действительно уничтожен —
            // вызывающий (например, освобождение Surface) полагается на это.
            let mut done = lock(&i.done.0);
            while !*done {
                done = i.done.1.wait(done).unwrap_or_else(|e| e.into_inner());
            }
            return;
        }
        let _done = DoneGuard(i);
        let e = &i.engine;
        e.save_position_if_due(true);
        // `stop` прерывает загрузку/перемотку, чтобы поток команд не держал нас на сетевом вызове.
        let _ = e.backend.command(&["stop"]);
        i.stop.store(true, Ordering::Release);
        e.backend.wakeup();
        if let Some(v) = &i.video {
            v.signal();
        }
        if let Some(p) = &i.plane {
            p.pacer.close();
        }
        if let Some(tx) = lock(&e.queue).take() {
            let _ = tx.send(Cmd::Shutdown);
        }
        let handles: Vec<_> = lock(&i.threads).drain(..).collect();
        for h in handles {
            let _ = h.join();
        }
        e.backend.shutdown();
        e.update(|c| {
            c.session = None;
            c.snap.state = PlaybackState::Idle;
        });
        e.emit(PlayerEvent::Closed);
        lock(&e.subs).clear();
    }
}

/// Помечает `shutdown` завершённым даже при панике внутри него — ожидающие не должны зависать навсегда.
struct DoneGuard<'a>(&'a Inner);

impl Drop for DoneGuard<'_> {
    fn drop(&mut self) {
        *lock(&self.0.done.0) = true;
        self.0.done.1.notify_all();
    }
}
impl Drop for Inner {
    fn drop(&mut self) {
        self.shutdown();
    }
}
