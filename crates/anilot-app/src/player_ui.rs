//! Встроенный видеоплеер на libmpv для desktop (GPUI).
//!
//! * Видео **рисуется внутри окна AniLot**: libmpv (render API `sw`) отдаёт готовые кадры BGRA в память,
//!   а область видео ([`paint_video`]) выводит последний кадр обычным GPUI-изображением. Нет нативных
//!   дочерних окон, поэтому нет ни «воздушного пространства» и мерцающих артефактов (D3D11/X11 поверх
//!   swap-chain GPUI), ни отдельного окна libmpv на Wayland и macOS; работает одинаково на всех платформах,
//!   а элементы управления и подписи можно рисовать прямо поверх видео.
//! * Размер буфера кадра совпадает с размером области на экране (не больше 1920×1080) — масштабирование
//!   делает libmpv, GPU интерфейса лишь выводит готовую картинку.
//! * Интерфейс не опрашивает libmpv: события приходят из потока `MpvEventLoop`, GPUI забирает их
//!   из очереди 10 раз в секунду; кадры проверяются ~60 раз в секунду; создание и закрытие mpv
//!   выполняются в фоновых потоках.
//! * Шейдеры Anime4K (GLSL) исполняет GPU-рендерер libmpv: при возможности видео рисуется через OpenGL во внеэкранный
//!   буфер (невидимый контекст), кадр читается в память и показывается тем же путём. Если создать контекст OpenGL
//!   не удалось, плеер работает на программном рендерере, а шейдеры недоступны (панель «Шейдеры» об этом сообщает).
//! * Полный экран: окно переходит в системный полноэкранный режим, а экран видео перестраивается — только картинка
//!   на всё окно и панель управления поверх неё, которая прячется через 3 секунды без движения мыши.

use crate::app::*;
use crate::backend::format_time;
use crate::icons::{self, Icon};
use crate::release::Track;
use crate::theme::{self, pal};
use anilot_core::aniskip::SkipMarkers;
use anilot_core::sources::ResolvedMedia;
use anilot_player::swvideo::VideoOutput;
use anilot_player::{
    CoreStore, EpisodeInfo, ExternalSubtitle, HwDecodeMode, InitOptions, OnError, PlaybackState, PlayerController, PlayerEvent,
    PlayerSession, PlayerSettings, PlayerSnapshot, PositionKey, SeekPrecision, StreamHeaders,
};
use gpui::{canvas, div, prelude::*, px, relative, AnyElement, Bounds, Context, Corners, FocusHandle, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, RenderImage, Window};
use image::{Frame, RgbaImage};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Состояние видео-области: источник кадров, текущая картинка и желаемый размер.
#[derive(Default)]
pub struct VideoSlot {
    /// Появляется после создания плеера.
    video: Option<Arc<VideoOutput>>,
    /// Показываемый сейчас кадр (в атласе GPU живёт, пока не будет заменён или удалён).
    image: Option<Arc<RenderImage>>,
    /// Размер области видео в физических пикселях (из последней отрисовки).
    size: (u32, u32),
    /// Видеоплоскость без копий через CPU (см. `plane_host`).
    plane: Option<crate::plane_host::PlaneUi>,
}

/// Номер встроенного плеера: асинхронные задачи (создание mpv, опрос) привязаны к нему и не трогают чужой плеер, если
/// экран закрыли или открыли заново, пока они работали.
static NEXT_GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

thread_local! {
    /// Картинки закрытых плееров: убрать из атласа GPU можно только внутри отрисовки окна.
    static GRAVEYARD: RefCell<Vec<Arc<RenderImage>>> = const { RefCell::new(Vec::new()) };
}

/// Кадр libmpv (BGRA) → картинка GPUI. GPUI хранит пиксели в порядке BGRA, поэтому байты кладутся как есть.
fn frame_image(f: anilot_player::swvideo::VideoFrame) -> Option<Arc<RenderImage>> {
    let img = RgbaImage::from_raw(f.width, f.height, f.bgra)?;
    Some(Arc::new(RenderImage::new([Frame::new(img)])))
}

/// Рисует видео внутри текущей области: забирает новый кадр (если есть) и выводит его.
fn paint_video(slot: &Rc<RefCell<VideoSlot>>, bounds: Bounds<Pixels>, window: &mut Window) {
    for old in GRAVEYARD.with(|g| std::mem::take(&mut *g.borrow_mut())) {
        let _ = window.drop_image(old);
    }
    let mut s = slot.borrow_mut();
    if let Some(plane) = s.plane.as_mut() {
        plane.paint(bounds, window);
        return;
    }
    if let Some(f) = s.video.as_ref().and_then(|v| v.take_frame()) {
        if let Some(new) = frame_image(f) {
            if let Some(old) = s.image.replace(new) {
                let _ = window.drop_image(old);
            }
        }
    }
    if let Some(img) = s.image.clone() {
        let _ = window.paint_image(bounds, Corners::default(), img, 0, false);
    }
}

/// Запоминает размер области в физических пикселях и сообщает его libmpv.
fn update_video_size(slot: &Rc<RefCell<VideoSlot>>, bounds: Bounds<Pixels>, window: &Window) {
    let scale = window.scale_factor();
    let px_i = |p: Pixels| (f32::from(p) * scale).round().max(1.0) as u32;
    let size = (px_i(bounds.size.width), px_i(bounds.size.height));
    let mut s = slot.borrow_mut();
    s.size = size;
    if let Some(plane) = s.plane.as_mut() {
        plane.layout(bounds, window);
    }
    if let Some(v) = &s.video {
        if v.target_size() != anilot_player::swvideo::clamp_size(size.0, size.1) {
            v.set_target_size(size.0, size.1);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    None,
    Audio,
    Subtitles,
    Quality,
    Shaders,
    Info,
}

/// Параметры запуска — нужны, чтобы открыть серию во внешнем плеере, если libmpv недоступна.
#[derive(Clone)]
struct Fallback {
    media: ResolvedMedia,
    url: String,
    title: String,
    start: f64,
    speed: f32,
    subs: Vec<String>,
    markers: Option<SkipMarkers>,
}

pub struct EmbeddedPlayer {
    /// Уникальный номер (см. `NEXT_GENERATION`).
    generation: u64,
    slot: Rc<RefCell<VideoSlot>>,
    timeline: Rc<Cell<Option<Bounds<Pixels>>>>,
    controller: Option<PlayerController>,
    events: Option<Receiver<PlayerEvent>>,
    session: Option<PlayerSession>,
    snap: PlayerSnapshot,
    error: Option<String>,
    creating: bool,
    /// Конец серии уже передан в `after_playback` (позиция, «просмотрено», автопереход).
    finished: bool,
    focus: FocusHandle,
    panel: Panel,
    track: Track,
    fallback: Fallback,
    title: String,
    /// Окно сейчас в полноэкранном режиме (синхронизируется с окном при каждой отрисовке).
    fullscreen: bool,
    /// Последнее движение мыши / нажатие клавиши (автоскрытие панели в полном экране).
    last_activity: Instant,
    ui_shown: bool,
    /// Где мышь была при последнем событии движения. GPUI (и X11 при смене фокуса/стопки окон) шлёт `MouseMove` и
    /// без реального сдвига: если считать каждое такое событие активностью, панель, спрятанная по таймеру,
    /// тут же появлялась снова и пряталась опять — элементы управления «танцевали».
    last_mouse: Option<gpui::Point<Pixels>>,
    /// Видео рисует GPU-рендерер (OpenGL): шейдеры доступны.
    gpu: bool,
    /// Пауза, с которой серия запускается (запасной вывод после отказа видеоплоскости продолжает серию на паузе). Пока
    /// плеер работает, желание паузы хранит сам движок (`PlayerController::user_paused`): он запоминает его при
    /// обработке команд Play / Pause, а не выводит из состояния, которое во время перемотки — `Seeking`, а не `Paused`.
    paused: bool,
}

/// Итог обработки очереди событий плеера.
#[derive(Default, Debug, PartialEq, Eq)]
struct EventEffects {
    /// Интерфейс нужно перерисовать.
    changed: bool,
    /// Получено `EndReached`.
    ended: bool,
}

/// Применяет событие плеера. Ни одно событие не отбрасывается: снимок обновляет состояние, окончание серии и фатальная
/// ошибка запоминаются и не теряются, даже если за ними (или перед ними) в очереди есть другие события.
fn apply_player_event(snap: &mut PlayerSnapshot, error: &mut Option<String>, ev: PlayerEvent, fx: &mut EventEffects) {
    match ev {
        PlayerEvent::Snapshot(s) => {
            *snap = s;
            fx.changed = true;
        }
        PlayerEvent::PlaybackError { message, will_retry, .. } => {
            if !will_retry {
                *error = Some(message);
            }
            fx.changed = true;
        }
        PlayerEvent::EndReached { .. } => fx.ended = true,
        PlayerEvent::CommandFailed { .. } | PlayerEvent::ShaderError { .. } | PlayerEvent::Skipped { .. } | PlayerEvent::WatchedThreshold { .. } | PlayerEvent::Closed => {}
    }
}

/// Забирает и применяет всю очередь событий (см. [`apply_player_event`]).
fn drain_player_events(rx: &Receiver<PlayerEvent>, snap: &mut PlayerSnapshot, error: &mut Option<String>) -> EventEffects {
    let mut fx = EventEffects::default();
    for ev in rx.try_iter() {
        apply_player_event(snap, error, ev, &mut fx);
    }
    fx
}

impl EmbeddedPlayer {
    /// Забирает всю накопленную очередь событий плеера.
    fn drain_events(&mut self) -> EventEffects {
        match &self.events {
            Some(rx) => drain_player_events(rx, &mut self.snap, &mut self.error),
            None => EventEffects::default(),
        }
    }

    /// Хочет ли пользователь паузу: пока есть контроллер, это его запомненное желание (оно не теряется во время
    /// перемотки и буферизации), иначе — пауза, с которой серия запускалась.
    fn wants_paused(&self) -> bool {
        self.controller.as_ref().map_or(self.paused, |c| c.user_paused())
    }
}

/// Область видео: размер в физических пикселях сообщается libmpv, фокус забирается для клавиатуры, кадр рисуется как картинка.
fn video_canvas(slot: Rc<RefCell<VideoSlot>>, focus: FocusHandle) -> impl IntoElement + gpui::Styled {
    let slot_paint = slot.clone();
    canvas(
        move |bounds, window, _| {
            update_video_size(&slot, bounds, window);
            if !focus.is_focused(window) {
                window.focus(&focus);
            }
            bounds
        },
        move |_, bounds, window, _| paint_video(&slot_paint, bounds, window),
    )
}

impl EmbeddedPlayer {
    /// Синхронизация с окном: при входе в полный экран панель показывается и отсчёт автоскрытия начинается заново.
    pub(crate) fn set_fullscreen(&mut self, on: bool) {
        if self.fullscreen != on {
            self.fullscreen = on;
            self.last_activity = Instant::now();
            self.ui_shown = true;
        }
    }
}

fn shader_dir() -> std::path::PathBuf {
    let exe = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())).unwrap_or_default();
    let beside = exe.join("shaders");
    if beside.is_dir() {
        beside
    } else {
        exe.join("../share/anilot/shaders")
    }
}

impl AniLotApp {
    pub fn player_settings(&self) -> PlayerSettings {
        PlayerSettings::load(&self.backend.storage, &self.settings)
    }

    /// Меняет настройки плеера, сохраняет их и применяет к уже запущенному воспроизведению.
    pub fn update_player_settings(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut PlayerSettings)) {
        let mut s = self.player_settings();
        f(&mut s);
        s.sanitize();
        s.save(&self.backend.storage);
        if let Some(ctl) = self.embedded.as_ref().and_then(|e| e.controller.as_ref()) {
            let _ = ctl.apply_settings(s);
        }
        cx.notify();
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn launch_builtin(&mut self, media: ResolvedMedia, url: String, title: String, start: f64, speed: f32, subs: Vec<String>, markers: Option<SkipMarkers>, track: Track, cx: &mut Context<Self>) {
        self.launch_builtin_inner(media, url, title, start, speed, subs, markers, track, false, cx);
    }

    /// То же, что `launch_builtin`, но с признаком паузы: запасной вывод после отказа видеоплоскости продолжает серию на паузе.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn launch_builtin_inner(&mut self, media: ResolvedMedia, url: String, title: String, start: f64, speed: f32, subs: Vec<String>, markers: Option<SkipMarkers>, track: Track, paused: bool, cx: &mut Context<Self>) {
        // Предыдущая серия (автопереход, смена качества) освобождается раньше, чем создаётся новая.
        self.close_embedded(cx);

        let mut session = PlayerSession::new(url.clone(), title.clone());
        session.headers = StreamHeaders::new(media.headers.clone()).unwrap_or_default();
        session.start = start;
        session.markers = markers.clone();
        session.variants = media.variants.iter().map(|v| anilot_player::QualityVariant { label: v.label.clone(), url: v.url.clone() }).collect();
        session.quality = media.variants.iter().find(|v| v.url == url).map(|v| v.label.clone()).unwrap_or_default();
        session.subtitles = subs
            .iter()
            .map(|u| ExternalSubtitle { url: u.clone(), label: media.subtitles.iter().find(|t| &t.url == u).map(|t| t.label.clone()).unwrap_or_default(), lang: String::new() })
            .collect();
        match (track, &self.player) {
            (Track::Player, Some(pl)) => {
                if let Some(ep) = pl.episodes.get(pl.index) {
                    session.position_key = Some(PositionKey { release_id: pl.release_id, source_id: pl.source_id, position: ep.position as i64 });
                    session.episode = Some(EpisodeInfo {
                        release_id: pl.release_id,
                        source_id: pl.source_id,
                        position: ep.position as i64,
                        index: pl.index,
                        count: pl.episodes.len(),
                        release_title: pl.release_title.clone(),
                        episode_name: ep.display_name(),
                    });
                }
            }
            (Track::Local(rid, sid, pos), _) => session.position_key = Some(PositionKey { release_id: rid, source_id: sid, position: pos as i64 }),
            _ => {}
        }
        let mut settings = self.player_settings();
        settings.speed = speed as f64;
        let _ = settings;

        let generation = NEXT_GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.embedded = Some(EmbeddedPlayer {
            generation,
            slot: Rc::new(RefCell::new(VideoSlot::default())),
            timeline: Rc::new(Cell::new(None)),
            controller: None,
            events: None,
            session: Some(session),
            snap: PlayerSnapshot::default(),
            error: None,
            creating: false,
            finished: false,
            focus: cx.focus_handle(),
            panel: Panel::None,
            track,
            fallback: Fallback { media, url, title: title.clone(), start, speed, subs, markers },
            title,
            fullscreen: false,
            last_activity: Instant::now(),
            ui_shown: true,
            last_mouse: None,
            gpu: false,
            paused,
        });
        if !matches!(self.stack.last(), Some(Screen::Video)) {
            self.stack.push(Screen::Video);
        }
        cx.notify();

        // Раз в 100 мс: создать плеер, когда поверхность готова, и забрать накопленные события.
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(100)).await;
            match this.update(cx, |this, cx| this.embedded_tick(generation, cx)) {
                Ok(true) => {}
                _ => break,
            }
        })
        .detach();

        // ~60 раз в секунду: если libmpv нарисовал новый кадр, просим GPUI перерисовать окно.
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(16)).await;
            let alive = this.update(cx, |this, cx| match &this.embedded {
                Some(emb) if emb.generation == generation => {
                    let sl = emb.slot.borrow();
                    if sl.video.as_ref().is_some_and(|v| v.has_new_frame()) || sl.plane.as_ref().is_some_and(|p| p.wake_if_pending()) {
                        cx.notify();
                    }
                    true
                }
                _ => false,
            });
            if !matches!(alive, Ok(true)) {
                break;
            }
        })
        .detach();
    }

    /// Возвращает `false`, когда плеера больше нет — цикл опроса завершается.
    fn embedded_tick(&mut self, generation: u64, cx: &mut Context<Self>) -> bool {
        let Some(emb) = &mut self.embedded else { return false };
        if emb.generation != generation {
            return false; // этот цикл опроса принадлежит закрытому плееру
        }
        // Нативная подложка (X11): подгоняем под окно приложения, даже если интерфейс давно не перерисовывался.
        if let Ok(mut slot) = emb.slot.try_borrow_mut() {
            if let Some(plane) = slot.plane.as_mut() {
                plane.sync();
            }
        }
        // Вся очередь событий обрабатывается сразу и целиком — в том числе перед запасным выводом: `EndReached`,
        // `PlaybackError` и свежий снимок (позиция, состояние) не должны теряться.
        let EventEffects { mut changed, ended } = emb.drain_events();
        // Видеоплоскость отказала на ходу (повторные сбои EGL/OpenGL/IOSurface): плеер не должен замереть — серия
        // открывается заново с текущей позиции, уже через память.
        let plane_failure = emb.slot.borrow().plane.as_ref().and_then(|p| p.failure());
        if let Some(reason) = plane_failure {
            crate::plane_host::disable(&reason);
            // Серия закончилась или остановилась фатальной ошибкой, пока плоскость отказывала: переоткрывать нечего,
            // конец серии (автопереход, «просмотрено») и ошибка обрабатываются обычным путём ниже.
            if !ended && emb.error.is_none() {
                // Желание паузы берётся у движка, а не из снимка: во время перемотки состояние — `Seeking`.
                let (fb, pos, track, paused) = (emb.fallback.clone(), emb.snap.position, emb.track, emb.wants_paused());
                let start = if pos > 1.0 { pos } else { fb.start };
                self.launch_builtin_inner(fb.media, fb.url, fb.title, start, fb.speed, fb.subs, fb.markers, track, paused, cx);
                return false; // `launch_builtin` запустил новые циклы опроса
            }
        }
        if emb.controller.is_none() && !emb.creating && emb.error.is_none() {
            emb.creating = true;
            let settings = {
                let mut s = PlayerSettings::load(&self.backend.storage, &self.settings);
                s.speed = emb.fallback.speed as f64;
                s
            };
            let store: Arc<dyn anilot_player::PlayerStore> = Arc::new(CoreStore::new(self.backend.storage.clone()));
            // `gpu_video`: libmpv рисует через OpenGL (невидимый контекст) — так работают GLSL-шейдеры Anime4K.
            // Нет OpenGL — остаётся программный рендерер (без шейдеров).
            let memory_init = InitOptions { software_video: true, gpu_video: true, shader_dir: shader_dir(), ..Default::default() };
            let mut init = memory_init.clone();
            // Видеоплоскость без копий через CPU; недоступна (macOS без окна, `ANILOT_SOFTWARE_VIDEO=1`, поверхность не создана) —
            // прежний путь через память.
            if emb.slot.borrow().plane.is_none() {
                let ui = crate::plane_host::prepare(&mut init);
                emb.slot.borrow_mut().plane = ui;
            }
            let wants_plane = init.wid.is_some() || init.plane.is_some();
            // Слот живёт, пока жива фоновая задача: нативную поверхность (окно, `wl_subsurface`) нельзя уничтожать, пока mpv
            // создаётся и использует её, даже если экран плеера уже закрыт (`close_embedded`).
            let slot = emb.slot.clone();
            // dlopen libmpv + mpv_create/initialize могут занять сотни миллисекунд — не в потоке интерфейса.
            let task = cx.background_spawn(async move {
                match PlayerController::with_libmpv(settings.clone(), Some(store.clone()), init) {
                    Ok(ctl) => Ok(ctl),
                    // Плоскость или нативная поверхность не завелись — тот же плеер без неё, через память.
                    Err(e) if wants_plane => {
                        eprintln!("anilot: плеер с видеоплоскостью не создан ({e}); вывод через память");
                        PlayerController::with_libmpv(settings, Some(store), memory_init).map_err(|e2| format!("{e}; вывод через память: {e2}"))
                    }
                    Err(e) => Err(e.to_string()),
                }
            });
            cx.spawn(async move |this, cx| {
                let result = task.await;
                this.update(cx, |this, cx| {
                    let current = this.embedded.as_ref().is_some_and(|e| e.generation == generation);
                    if !current {
                        // Экран закрыт (или открыт заново), пока mpv создавался: результат никому не нужен. Освобождаем
                        // его в фоне, а нативную поверхность — в потоке интерфейса и только ПОСЛЕ `shutdown`.
                        let plane = slot.borrow_mut().plane.take();
                        match result {
                            Ok(ctl) => {
                                let task = cx.background_spawn(async move { ctl.shutdown() });
                                cx.spawn(async move |_, _| {
                                    task.await;
                                    drop(plane);
                                })
                                .detach();
                            }
                            Err(_) => drop(plane),
                        }
                        return;
                    }
                    let Some(emb) = &mut this.embedded else { return };
                    emb.creating = false;
                    match result {
                        Ok(ctl) => {
                            // Поверхность нужна, если кадры идут через `PlaneShared` (macOS, Wayland) ИЛИ mpv рисует прямо в нативное
                            // окно (`wid`, Windows и X11): тогда нет ни плоскости, ни видео в памяти. Освобождать можно, только когда
                            // плеер работает через память, иначе уничтожится поверхность, которой ещё пользуется libmpv.
                            let surface_in_use = ctl.plane().is_some() || ctl.video().is_none();
                            let plane_unused = emb.slot.borrow().plane.is_some() && !surface_in_use;
                            if plane_unused {
                                if let Some(reason) = ctl.plane_fallback() {
                                    eprintln!("anilot: видеоплоскость не создана ({reason}); вывод через память");
                                }
                                // Поверхность не использована ни mpv, ни потоком видео: можно освобождать (в потоке интерфейса).
                                let unused = emb.slot.borrow_mut().plane.take();
                                drop(unused);
                            }
                            if let Some(v) = ctl.video() {
                                let (w, h) = emb.slot.borrow().size;
                                v.set_target_size(w, h);
                                emb.slot.borrow_mut().video = Some(v);
                            }
                            emb.events = Some(ctl.subscribe());
                            emb.gpu = ctl.gpu_video() || emb.slot.borrow().plane.is_some();
                            if !emb.gpu {
                                // Программный рендерер GLSL не исполняет: не оставляем в mpv заведомо неработающие шейдеры.
                                let _ = ctl.clear_shaders();
                            }
                            if let Some(s) = emb.session.take() {
                                if let Err(e) = ctl.open(s) {
                                    emb.error = Some(e.to_string());
                                }
                            }
                            emb.controller = Some(ctl);
                            // `open` в движке завершается командой `pause=no`, поэтому пауза ставится следующей командой очереди,
                            // уже после открытия: серия, прерванная на паузе (отказ видеоплоскости), остаётся на паузе.
                            if emb.paused && emb.error.is_none() {
                                if let Some(c) = &emb.controller {
                                    let _ = c.pause();
                                }
                            }
                        }
                        Err(e) => emb.error = Some(format!("Не удалось запустить встроенный плеер: {e}")),
                    }
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }

        if emb.fullscreen {
            let visible = emb.last_activity.elapsed() < Duration::from_secs(3);
            if visible != emb.ui_shown {
                emb.ui_shown = visible;
                changed = true;
            }
        }
        if ended && !emb.finished {
            emb.finished = true;
            let (track, dur) = (emb.track, emb.snap.duration);
            // Конец серии: сохранение, «просмотрено» и автопереход — тем же кодом, что и для внешнего плеера.
            match track {
                Track::Player => self.after_playback(Some((dur, dur)), cx),
                Track::Local(rid, sid, pos) => self.after_local_playback(rid, sid, pos, Some((dur, dur)), cx),
                Track::None => {}
            }
        }
        if changed {
            cx.notify();
        }
        true
    }

    /// Закрывает плеер: потоки останавливаются и mpv освобождается в фоне.
    pub(crate) fn close_embedded(&mut self, cx: &mut Context<Self>) {
        let Some(emb) = self.embedded.take() else { return };
        let (pos, dur) = (emb.snap.position, emb.snap.duration);
        // Картинку можно убрать из атласа GPU только во время отрисовки окна — она уйдёт в ближайшую.
        if let Some(img) = emb.slot.borrow_mut().image.take() {
            GRAVEYARD.with(|g| g.borrow_mut().push(img));
        }
        // Область видео больше не должна быть прозрачной, даже если сама поверхность ещё жива.
        if let Some(p) = emb.slot.borrow_mut().plane.as_mut() {
            p.set_visible(false);
            p.release_hole();
        }
        // Нативное окно видео нельзя уничтожать, пока mpv его использует, и обязательно в потоке интерфейса:
        // удерживаем плоскость до конца `shutdown`.
        if let Some(ctl) = emb.controller {
            let plane = emb.slot.borrow_mut().plane.take();
            let task = cx.background_spawn(async move { ctl.shutdown() });
            cx.spawn(async move |_, _| {
                task.await;
                drop(plane);
            })
            .detach();
        } else if emb.creating {
            // Плеер ещё создаётся в фоне и использует поверхность (`wid` / `wl_surface`): поверхность остаётся в слоте, на
            // который держит ссылку задача создания. Она сама освободит плоскость после `shutdown` созданного плеера
            // (см. ветку «Экран закрыт» в `embedded_tick`).
        } else {
            drop(emb.slot.borrow_mut().plane.take());
        }
        if !emb.finished && pos > 0.0 {
            match emb.track {
                Track::Player => self.after_playback(Some((pos, dur)), cx),
                Track::Local(rid, sid, p) => self.after_local_playback(rid, sid, p, Some((pos, dur)), cx),
                Track::None => {}
            }
        }
    }

    fn ctl_do(&mut self, f: impl FnOnce(&PlayerController) -> anilot_player::Result<()>) {
        if let Some(ctl) = self.embedded.as_ref().and_then(|e| e.controller.as_ref()) {
            let _ = f(ctl);
        }
    }

    fn step_episode(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Some(pl) = &self.player else { return };
        let idx = pl.index as isize + delta;
        if idx >= 0 && (idx as usize) < pl.episodes.len() {
            self.open_player(idx as usize, true, cx);
        }
    }

    /// Движение мыши / клавиша: панель в полном экране снова видна. `true` — до этого она была скрыта (нужна перерисовка).
    fn touch_player_ui(&mut self) -> bool {
        let Some(e) = &mut self.embedded else { return false };
        e.last_activity = Instant::now();
        !std::mem::replace(&mut e.ui_shown, true)
    }

    /// Мышь действительно сдвинулась (а не пришло повторное событие в той же точке). Запоминает позицию.
    fn pointer_moved(&mut self, pos: gpui::Point<Pixels>) -> bool {
        let Some(e) = &mut self.embedded else { return false };
        let moved = match e.last_mouse {
            Some(prev) => (f32::from(prev.x) - f32::from(pos.x)).abs() >= 1.0 || (f32::from(prev.y) - f32::from(pos.y)).abs() >= 1.0,
            None => true,
        };
        e.last_mouse = Some(pos);
        moved
    }

    fn handle_player_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let shift = ev.keystroke.modifiers.shift;
        self.touch_player_ui();
        match ev.keystroke.key.as_str() {
            "space" => self.ctl_do(|c| c.toggle_pause()),
            "left" => self.ctl_do(|c| c.seek_by(if shift { -1.0 } else { -5.0 }, SeekPrecision::Default)),
            "right" => self.ctl_do(|c| c.seek_by(if shift { 1.0 } else { 5.0 }, SeekPrecision::Default)),
            "," => self.ctl_do(|c| c.frame_back_step()),
            "." => self.ctl_do(|c| c.frame_step()),
            "f" | "f11" => window.toggle_fullscreen(),
            "escape" => {
                if window.is_fullscreen() {
                    window.toggle_fullscreen();
                }
            }
            "m" => {
                let m = self.embedded.as_ref().map(|e| e.snap.muted).unwrap_or(false);
                self.ctl_do(|c| c.set_muted(!m));
            }
            "up" | "down" => {
                let v = self.embedded.as_ref().map(|e| e.snap.volume).unwrap_or(100.0);
                let nv = v + if ev.keystroke.key == "up" { 5.0 } else { -5.0 };
                self.ctl_do(|c| c.set_volume(nv));
            }
            _ => {}
        }
        cx.notify();
    }

    /// Таймлайн: заполненная часть, зона буфера и клик для перемотки.
    fn timeline_bar(&mut self, snap: &PlayerSnapshot, timeline: Rc<Cell<Option<Bounds<Pixels>>>>, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let frac = snap.progress() as f32;
        let buffered = if snap.duration > 0.0 { ((snap.position + snap.buffered_ahead) / snap.duration).clamp(0.0, 1.0) as f32 } else { 0.0 };
        let tl = timeline.clone();
        let tl_probe = canvas(move |b, _, _| tl.set(Some(b)), |_, _, _, _| {}).absolute().size_full();
        let tl_click = timeline;
        div()
            .id("timeline")
            .relative()
            .w_full()
            .h(px(12.))
            .rounded_full()
            .bg(p.surface2)
            .overflow_hidden()
            .child(tl_probe)
            .child(div().absolute().h_full().w(relative(buffered)).bg(p.border))
            .child(div().absolute().h_full().w(relative(frac)).bg(p.accent))
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                let Some(b) = tl_click.get() else { return };
                let w = f32::from(b.size.width);
                if w <= 1.0 {
                    return;
                }
                let f = (f32::from(ev.position.x - b.origin.x) / w).clamp(0.0, 1.0) as f64;
                let dur = this.embedded.as_ref().map(|e| e.snap.duration).unwrap_or(0.0);
                this.ctl_do(|c| c.seek_to(f * dur, SeekPrecision::Default));
                cx.notify();
            }))
            .into_any_element()
    }

    /// Ряд управления: слева время, ровно по центру «серия назад, −10, играть, +10, серия вперёд», справа настройки.
    /// Боковые колонки растянуты поровну (`flex_1`), поэтому центр не сдвигается из-за разной ширины боков.
    fn control_bar(&mut self, snap: &PlayerSnapshot, fullscreen_button: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let playing = snap.state == PlaybackState::Playing;
        let panel = self.embedded.as_ref().map_or(Panel::None, |e| e.panel);
        // В узком окне подписи кнопок серий короче, чтобы ряд не наезжал на время и настройки.
        let compact = self.content_w < 700.0;
        let (prev, next) = if compact { ("‹", "›") } else { ("‹ Серия", "Серия ›") };

        let center = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap_2()
            .child(theme::button("v-prev", prev, &p, false).on_click(cx.listener(|this, _, _, cx| this.step_episode(-1, cx))))
            .child(theme::button("v-back10", "−10с", &p, false).on_click(cx.listener(|this, _, _, _| this.ctl_do(|c| c.seek_by(-10.0, SeekPrecision::Default)))))
            // Ширина фиксирована: «Играть» и «Пауза» не должны двигать соседние кнопки.
            .child(theme::button("v-play", if playing { "❚❚ Пауза" } else { "▶ Играть" }, &p, true).w(px(120.)).on_click(cx.listener(|this, _, _, _| this.ctl_do(|c| c.toggle_pause()))))
            .child(theme::button("v-fwd10", "+10с", &p, false).on_click(cx.listener(|this, _, _, _| this.ctl_do(|c| c.seek_by(10.0, SeekPrecision::Default)))))
            .child(theme::button("v-next", next, &p, false).on_click(cx.listener(|this, _, _, cx| this.step_episode(1, cx))));

        let left = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .text_sm()
            .whitespace_nowrap()
            .child(format!("{} / {}", format_time(snap.position), format_time(snap.duration)));

        let gear_color = if panel != Panel::None { p.on_accent } else { p.text };
        let mut gear = theme::button("v-settings", "", &p, panel != Panel::None).child(icons::icon(Icon::Settings, px(20.), gear_color));
        gear = gear.on_click(cx.listener(|this, _, _, cx| {
            if let Some(e) = &mut this.embedded {
                e.panel = if e.panel == Panel::None { Panel::Audio } else { Panel::None };
            }
            cx.notify();
        }));
        let mut right = div().flex_1().min_w_0().flex().items_center().justify_end().gap_2();
        if fullscreen_button {
            right = right.child(theme::button("v-full", "⛶", &p, false).on_click(cx.listener(|_, _, window, _| window.toggle_fullscreen())));
        }
        right = right.child(gear);

        div().flex().w_full().items_center().gap_2().child(left).child(center).child(right).into_any_element()
    }

    /// Всплывающее меню настроек: аудио, субтитры, качество, шейдеры, инфо и покадровый шаг.
    /// `None`, если меню закрыто. Положение задаёт вызывающий.
    fn settings_menu(&mut self, snap: &PlayerSnapshot, max_h: f32, cx: &mut Context<Self>) -> Option<gpui::Stateful<gpui::Div>> {
        let p = pal(cx);
        let panel = self.embedded.as_ref()?.panel;
        let body = match panel {
            Panel::None => return None,
            Panel::Audio => self.panel_audio(snap, cx),
            Panel::Subtitles => self.panel_subtitles(snap, cx),
            Panel::Quality => self.panel_quality(snap, cx),
            Panel::Shaders => self.panel_shaders(snap, cx),
            Panel::Info => panel_info(snap, &p),
        };
        let mut tabs = div().flex().flex_wrap().gap_2();
        for (i, (label, target)) in [("Аудио", Panel::Audio), ("Субтитры", Panel::Subtitles), ("Качество", Panel::Quality), ("Шейдеры", Panel::Shaders), ("Инфо", Panel::Info)].into_iter().enumerate() {
            tabs = tabs.child(theme::chip(("v-tab", i), label, panel == target, &p).on_click(cx.listener(move |this, _, _, cx| {
                if let Some(e) = &mut this.embedded {
                    e.panel = target;
                }
                cx.notify();
            })));
        }
        let frames = div()
            .flex()
            .items_center()
            .gap_2()
            .child(theme::muted("Покадрово", &p))
            .child(theme::chip("v-frame-back", "◂|", false, &p).on_click(cx.listener(|this, _, _, _| this.ctl_do(|c| c.frame_back_step()))))
            .child(theme::chip("v-frame", "|▸", false, &p).on_click(cx.listener(|this, _, _, _| this.ctl_do(|c| c.frame_step()))));
        Some(
            div()
                .id("v-menu")
                .w(px(420.))
                .max_w_full()
                .max_h(px(max_h))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap_3()
                .p_3()
                .rounded_xl()
                .border_1()
                .border_color(p.border)
                .bg(p.surface)
                .text_color(p.text)
                // Клики по меню не должны доходить до видео (пауза / полный экран).
                .occlude()
                .child(tabs)
                .child(body)
                .child(frames),
        )
    }

    /// Кнопка «Пропустить опенинг / эндинг» поверх видео. Пока открыто меню настроек, она не мешает ему.
    fn skip_button(&mut self, snap: &PlayerSnapshot, cx: &mut Context<Self>) -> Option<gpui::Stateful<gpui::Div>> {
        let p = pal(cx);
        if self.embedded.as_ref()?.panel != Panel::None {
            return None;
        }
        let seg = snap.skip.active.as_ref()?;
        Some(theme::button("v-skip", seg.kind.label(), &p, true).occlude().shadow_lg().on_click(cx.listener(|this, _, _, cx| {
            this.ctl_do(|c| c.skip_current());
            cx.notify();
        })))
    }

    /// Полный экран: видео на всё окно, панель управления поверх (прячется через 3 с без движения мыши).
    fn render_video_fullscreen(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let Some(emb) = &self.embedded else { return self.loading_box(cx) };
        let snap = emb.snap.clone();
        let title = emb.title.clone();
        let (slot, timeline, focus) = (emb.slot.clone(), emb.timeline.clone(), emb.focus.clone());
        let error = emb.error.clone().or_else(|| snap.error.clone());
        let panel = emb.panel;
        let no_controller = emb.controller.is_none();
        // Эта же раскладка используется в обычном окне с видеоплоскостью: там нужна кнопка полного экрана.
        let fullscreen = emb.fullscreen;
        let show = emb.ui_shown || snap.state != PlaybackState::Playing || panel != Panel::None || error.is_some();
        let white = gpui::rgb(0xFFFFFF);

        let overlay = if let Some(e) = &error {
            Some((e.clone(), true))
        } else if snap.state == PlaybackState::Buffering {
            Some((format!("Буферизация… {:.0}%", snap.buffering_percent), false))
        } else if no_controller || matches!(snap.state, PlaybackState::Loading | PlaybackState::Seeking) {
            Some(("Загрузка…".to_string(), false))
        } else if snap.state == PlaybackState::Ended {
            Some(("Серия закончилась".to_string(), false))
        } else {
            None
        };

        // Клик по видео — пауза / продолжить; двойной — выйти из полного экрана.
        let video_layer = div()
            .id("fs-video")
            .absolute()
            .size_full()
            .child(video_canvas(slot, focus.clone()).absolute().size_full())
            .on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                this.ctl_do(|c| c.toggle_pause());
                if ev.click_count >= 2 {
                    window.toggle_fullscreen();
                }
                cx.notify();
            }));

        let mut root = div()
            .id("video-fs")
            .track_focus(&focus)
            .relative()
            .size_full()
            .when(!crate::plane_host::hole_active(), |d| d.bg(gpui::rgb(0x000000)))
            .overflow_hidden()
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| this.handle_player_key(ev, window, cx)))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                // Только реальное движение: повторные события в той же точке панель не возвращают.
                if this.pointer_moved(ev.position) && this.touch_player_ui() {
                    cx.notify();
                }
            }))
            .child(video_layer);

        // Панель спрятана — прячем и курсор: иначе он остаётся висеть на чёрном экране.
        // Любое движение мыши (`on_mouse_move` выше) возвращает и панель, и курсор.
        if !show {
            root.style().mouse_cursor = Some(gpui::CursorStyle::None);
        }

        if let Some((text, is_error)) = overlay {
            root = root.child(
                div().absolute().size_full().flex().items_center().justify_center().child(
                    div().px_4().py_2().rounded_lg().bg(gpui::rgba(0x000000B0)).text_color(if is_error { p.danger } else { white.into() }).child(text),
                ),
            );
        }

        if show && fullscreen {
            root = root.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .px_4()
                    .py_3()
                    .flex()
                    .items_center()
                    .gap_3()
                    .bg(gpui::rgba(0x000000B0))
                    .text_color(white)
                    .occlude()
                    .child(theme::button("fs-exit", "‹ Выйти из полного экрана", &p, false).on_click(cx.listener(|_, _, window, cx| {
                        window.toggle_fullscreen();
                        cx.notify();
                    })))
                    .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().child(title)),
            );

        }

        if show {
            let bar = self.timeline_bar(&snap, timeline, cx);
            let row = self.control_bar(&snap, !fullscreen, cx);
            let bottom = div()
                .absolute()
                .bottom_0()
                .left_0()
                .right_0()
                .px_4()
                .py_3()
                .flex()
                .flex_col()
                .gap_2()
                .bg(gpui::rgba(0x000000C8))
                .text_color(white)
                .occlude()
                .child(bar)
                .child(row);
            root = root.child(bottom);
        }
        // Пропуск опенинга виден всегда, даже когда панель управления спрятана.
        if let Some(skip) = self.skip_button(&snap, cx) {
            root = root.child(div().absolute().right_4().bottom(px(if show { 100. } else { 40. })).child(skip));
        }
        if let Some(menu) = self.settings_menu(&snap, 300., cx) {
            root = root.child(div().absolute().right_4().bottom(px(92.)).flex().justify_end().child(menu));
        }
        root.into_any_element()
    }

    pub fn render_video(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let Some(emb) = &self.embedded else { return self.loading_box(cx) };
        if emb.fullscreen {
            return self.render_video_fullscreen(cx);
        }
        // Видео под прозрачным окном: область видео занимает весь экран контента, а заголовок и элементы управления
        // накладываются поверх (та же раскладка, что в полноэкранном режиме) — «дыра» в интерфейсе одна и сплошная.
        if crate::plane_host::hole_active() {
            let title = emb.title.clone();
            let inner = self.render_video_fullscreen(cx);
            let header = self.back_header(&title, cx);
            return div()
                .size_full()
                .relative()
                .child(inner)
                .child(div().absolute().top_0().left_0().right_0().bg(p.bg).px_2().child(header))
                .into_any_element();
        }
        let snap = emb.snap.clone();
        let title = emb.title.clone();
        let (slot, timeline, focus) = (emb.slot.clone(), emb.timeline.clone(), emb.focus.clone());
        let error = emb.error.clone().or_else(|| snap.error.clone());

        // Высота видео считается от ширины контента и размеров окна, чтобы вместе с элементами управления
        // экран умещался в окно.
        let content_w = self.content_w.max(320.0);
        let video_h = (content_w * 9.0 / 16.0).min((self.view_h - 270.0).max(200.0)).max(200.0);

        let video_canvas = video_canvas(slot.clone(), focus.clone()).absolute().size_full();

        let state_label = match snap.state {
            PlaybackState::Idle => "",
            PlaybackState::Loading => "Загрузка…",
            PlaybackState::Buffering => "Буферизация…",
            PlaybackState::Seeking => "Перемотка…",
            PlaybackState::Ended => "Серия закончилась",
            PlaybackState::Error => "Ошибка воспроизведения",
            PlaybackState::Playing | PlaybackState::Paused => "",
        };
        let overlay = if let Some(e) = &error {
            Some((e.clone(), true))
        } else if snap.state == PlaybackState::Buffering {
            Some((format!("Буферизация… {:.0}%", snap.buffering_percent), false))
        } else if matches!(snap.state, PlaybackState::Loading | PlaybackState::Seeking) || (emb.controller.is_none() && !state_label.is_empty()) {
            Some((state_label.to_string(), false))
        } else if emb.controller.is_none() {
            Some(("Запуск плеера…".to_string(), false))
        } else if snap.state == PlaybackState::Ended {
            Some((state_label.to_string(), false))
        } else {
            None
        };
        let mut video = div()
            .id("video-area")
            .relative()
            .w_full()
            .h(px(video_h))
            .bg(gpui::rgb(0x000000))
            .rounded_lg()
            .overflow_hidden()
            .child(video_canvas)
            // Клик по видео — пауза / продолжить; двойной — ещё и полный экран.
            .on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                this.ctl_do(|c| c.toggle_pause());
                if ev.click_count >= 2 {
                    window.toggle_fullscreen();
                }
                cx.notify();
            }));
        if let Some((text, is_error)) = overlay {
            video = video.child(
                div().absolute().size_full().flex().items_center().justify_center().child(
                    div()
                        .px_4()
                        .py_2()
                        .rounded_lg()
                        .bg(gpui::rgba(0x000000B0))
                        .text_color(if is_error { p.danger } else { gpui::rgb(0xFFFFFF).into() })
                        .child(text),
                ),
            );
        }

        // Поверх видео: пропуск опенинга и меню настроек — справа снизу, над кнопкой настроек.
        if let Some(skip) = self.skip_button(&snap, cx) {
            video = video.child(div().absolute().right_4().bottom_4().child(skip));
        }
        if let Some(menu) = self.settings_menu(&snap, (video_h - 16.0).min(360.0), cx) {
            video = video.child(div().absolute().right_2().bottom_2().flex().justify_end().child(menu));
        }

        let mut col = div()
            .id("video-screen")
            .track_focus(&focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| this.handle_player_key(ev, window, cx)))
            .flex()
            .flex_col()
            .gap_2()
            .child(self.back_header(&title, cx))
            .child(video);

        // Таймлайн: заполненная часть, зона буфера и клик для перемотки.
        let bar = self.timeline_bar(&snap, timeline.clone(), cx);
        col = col.child(bar).child(self.control_bar(&snap, true, cx));

        // Скорость и громкость.
        let mut speeds = div().flex().flex_wrap().items_center().gap_2().child(theme::muted("Скорость", &p));
        for (i, s) in [0.5f64, 0.75, 1.0, 1.25, 1.5, 2.0].into_iter().enumerate() {
            speeds = speeds.child(theme::chip(("v-speed", i), format!("{s}×"), (snap.speed - s).abs() < 0.01, &p).on_click(cx.listener(move |this, _, _, _| this.ctl_do(|c| c.set_speed(s)))));
        }
        speeds = speeds
            .child(theme::muted(format!("Громкость {:.0}%", snap.volume), &p))
            .child(theme::chip("v-vol-", "−", false, &p).on_click(cx.listener(|this, _, _, _| {
                let v = this.embedded.as_ref().map(|e| e.snap.volume).unwrap_or(100.0);
                this.ctl_do(|c| c.set_volume(v - 10.0));
            })))
            .child(theme::chip("v-vol+", "+", false, &p).on_click(cx.listener(|this, _, _, _| {
                let v = this.embedded.as_ref().map(|e| e.snap.volume).unwrap_or(100.0);
                this.ctl_do(|c| c.set_volume(v + 10.0));
            })))
            .child(theme::chip("v-mute", "Без звука", snap.muted, &p).on_click(cx.listener(move |this, _, _, _| {
                let m = this.embedded.as_ref().map(|e| e.snap.muted).unwrap_or(false);
                this.ctl_do(|c| c.set_muted(!m));
            })));
        col = col.child(speeds);

        if let Some(e) = error {
            let mut fail = div().flex().flex_wrap().items_center().gap_2().child(theme::muted(e, &p));
            fail = fail.child(theme::button("v-retry", "Повторить", &p, true).on_click(cx.listener(|this, _, _, _| this.ctl_do(|c| c.retry()))));
            fail = fail.child(theme::button("v-external", "Открыть во внешнем плеере", &p, false).on_click(cx.listener(|this, _, _, cx| this.open_external_fallback(cx))));
            col = col.child(fail);
        }
        col.into_any_element()
    }

    /// Резервный путь: серия открывается во внешнем плеере (системный, если mpv не найден).
    fn open_external_fallback(&mut self, cx: &mut Context<Self>) {
        let Some(emb) = &self.embedded else { return };
        let f = emb.fallback.clone();
        let track = emb.track;
        self.close_embedded(cx);
        if matches!(self.stack.last(), Some(Screen::Video)) {
            self.stack.pop();
        }
        let external = if crate::playback::available_players().contains(&anilot_core::settings::DefaultPlayer::Mpv) { anilot_core::settings::DefaultPlayer::Mpv } else { anilot_core::settings::DefaultPlayer::System };
        self.launch(external, f.media, f.url, f.title, f.start, f.speed, f.subs, f.markers, track, cx);
    }

    fn panel_audio(&mut self, snap: &PlayerSnapshot, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let mut r = div().flex().flex_wrap().items_center().gap_2();
        if snap.audio_tracks.is_empty() {
            r = r.child(theme::muted("Аудиодорожки появятся после загрузки видео", &p));
        }
        for (i, t) in snap.audio_tracks.iter().enumerate() {
            let id = t.id;
            let name = track_name(&t.title, &t.lang, id);
            r = r.child(theme::chip(("v-aud", i), name, snap.active_audio == Some(id), &p).on_click(cx.listener(move |this, _, _, _| this.ctl_do(|c| c.select_audio(Some(id))))));
        }
        let delay = snap.audio_delay;
        r = r
            .child(theme::muted(format!("Задержка {delay:+.2}с"), &p))
            .child(theme::chip("v-ad-", "−0.1", false, &p).on_click(cx.listener(move |this, _, _, _| this.ctl_do(|c| c.set_audio_delay(delay - 0.1)))))
            .child(theme::chip("v-ad+", "+0.1", false, &p).on_click(cx.listener(move |this, _, _, _| this.ctl_do(|c| c.set_audio_delay(delay + 0.1)))));
        r.into_any_element()
    }

    fn panel_subtitles(&mut self, snap: &PlayerSnapshot, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let mut r = div().flex().flex_wrap().items_center().gap_2();
        r = r.child(theme::chip("v-sub-off", "Выкл", snap.active_subtitle.is_none(), &p).on_click(cx.listener(|this, _, _, _| this.ctl_do(|c| c.select_subtitle(None)))));
        for (i, t) in snap.subtitle_tracks.iter().enumerate() {
            let id = t.id;
            let mut name = track_name(&t.title, &t.lang, id);
            if t.codec == "ass" || t.codec == "ssa" {
                name.push_str(" · ASS");
            }
            r = r.child(theme::chip(("v-sub", i), name, snap.active_subtitle == Some(id), &p).on_click(cx.listener(move |this, _, _, _| this.ctl_do(|c| c.select_subtitle(Some(id))))));
        }
        let (delay, scale) = (snap.sub_delay, snap.sub_scale);
        r = r
            .child(theme::muted(format!("Задержка {delay:+.1}с"), &p))
            .child(theme::chip("v-sd-", "−0.5", false, &p).on_click(cx.listener(move |this, _, _, _| this.ctl_do(|c| c.set_subtitle_delay(delay - 0.5)))))
            .child(theme::chip("v-sd+", "+0.5", false, &p).on_click(cx.listener(move |this, _, _, _| this.ctl_do(|c| c.set_subtitle_delay(delay + 0.5)))))
            .child(theme::muted(format!("Размер {:.0}%", scale * 100.0), &p))
            .child(theme::chip("v-ss-", "A−", false, &p).on_click(cx.listener(move |this, _, _, _| this.ctl_do(|c| c.set_subtitle_scale(scale - 0.1)))))
            .child(theme::chip("v-ss+", "A+", false, &p).on_click(cx.listener(move |this, _, _, _| this.ctl_do(|c| c.set_subtitle_scale(scale + 0.1)))));
        r.into_any_element()
    }

    fn panel_quality(&mut self, snap: &PlayerSnapshot, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let mut r = div().flex().flex_wrap().items_center().gap_2();
        // Варианты с отдельными ссылками (Kodik, Sibnet…) и дорожки HLS master-плейлиста.
        for (i, v) in snap.quality_variants.iter().enumerate() {
            let label = v.label.clone();
            let shown = if label.chars().all(|c| c.is_ascii_digit()) { format!("{label}p") } else { label.clone() };
            r = r.child(theme::chip(("v-q", i), shown, snap.active_quality == label, &p).on_click(cx.listener(move |this, _, _, _| {
                let l = label.clone();
                this.ctl_do(|c| c.select_quality(&l));
            })));
        }
        if snap.video_tracks.len() > 1 {
            r = r.child(theme::chip("v-hls-auto", "HLS: авто", false, &p).on_click(cx.listener(|this, _, _, _| this.ctl_do(|c| c.select_video_track(None)))));
            for (i, t) in snap.video_tracks.iter().enumerate() {
                let id = t.id;
                let name = if t.height > 0 { format!("{}p", t.height) } else { format!("Видео {id}") };
                r = r.child(theme::chip(("v-hls", i), name, snap.active_video == Some(id), &p).on_click(cx.listener(move |this, _, _, _| this.ctl_do(|c| c.select_video_track(Some(id))))));
            }
        }
        if snap.quality_variants.is_empty() && snap.video_tracks.len() <= 1 {
            r = r.child(theme::muted("У этого источника одно качество", &p));
        }
        r.into_any_element()
    }

    fn panel_shaders(&mut self, snap: &PlayerSnapshot, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let Some(emb) = &self.embedded else { return div().into_any_element() };
        if !emb.gpu {
            let text = if emb.controller.is_none() {
                "Плеер запускается…"
            } else {
                "Шейдеры недоступны: не удалось создать контекст OpenGL, видео рисуется программно. Обновите драйвер видеокарты или проверьте, что libmpv собрана с OpenGL."
            };
            return div().flex().flex_col().gap_2().child(theme::muted(text, &p)).into_any_element();
        }
        let profiles = emb.controller.as_ref().map(|c| c.shader_profiles()).unwrap_or_default();
        let mut r = div().flex().flex_wrap().items_center().gap_2();
        r = r.child(theme::chip("v-sh-off", "Выкл", snap.shader_profile.is_none(), &p).on_click(cx.listener(|this, _, _, _| this.ctl_do(|c| c.set_shader_profile(None)))));
        for (i, pr) in profiles.iter().enumerate() {
            let id = pr.id.clone();
            let name = pr.name.replace("Anime4K · ", "");
            r = r.child(theme::chip(("v-sh", i), name, snap.shader_profile.as_deref() == Some(pr.id.as_str()), &p).on_click(cx.listener(move |this, _, _, _| {
                let id = id.clone();
                this.ctl_do(|c| c.set_shader_profile(Some(id)));
            })));
        }
        let mut col = div().flex().flex_col().gap_2().child(r);
        if profiles.iter().any(|pr| Some(pr.id.as_str()) == snap.shader_profile.as_deref() && pr.weight == anilot_player::shaders::ShaderWeight::Heavy) {
            col = col.child(theme::muted("Тяжёлый профиль (VL/UL): на слабой видеокарте возможны пропуски кадров — выберите «Fast».", &p));
        }
        if profiles.is_empty() {
            col = col.child(theme::muted("Файлы шейдеров Anime4K не найдены рядом с приложением (каталог shaders).", &p));
        }
        for e in snap.shader_errors.iter().take(3) {
            col = col.child(div().text_sm().text_color(p.danger).child(e.clone()));
        }
        col.into_any_element()
    }

    /// Раздел «Встроенный плеер» на экране настроек. Все переключатели реально меняют `PlayerSettings`.
    pub fn render_builtin_settings(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let s = self.player_settings();
        let mut col = div().flex().flex_col().gap_2().child(theme::section("Встроенный плеер (libmpv)", &p));

        let preferred: Vec<String> = HwDecodeMode::available(anilot_player::Platform::current()).iter().map(|n| n.to_string()).collect();
        let mut modes = vec![HwDecodeMode::Auto, HwDecodeMode::Off];
        let mut labels = vec!["Авто".to_string(), "Выкл (программное)".to_string()];
        for name in preferred {
            labels.push(name.clone());
            modes.push(HwDecodeMode::Prefer(name));
        }
        let selected = modes.iter().position(|m| *m == s.hwdec);
        col = col.child(self.dropdown("bs-hw", "Аппаратное декодирование", labels, selected, cx, move |this, i, cx| {
            let mode = modes[i].clone();
            this.update_player_settings(cx, move |s| s.hwdec = mode);
        }));

        col = col.child(theme::muted("Шейдеры Anime4K выбираются прямо в плеере (вкладка «Шейдеры»): они работают через OpenGL, если контекст удалось создать.", &p));

        const SCALES: [f64; 4] = [0.8, 1.0, 1.2, 1.5];
        let labels = SCALES.iter().map(|v| format!("{:.0}%", v * 100.0)).collect();
        let selected = SCALES.iter().position(|v| (s.sub_scale - v).abs() < 0.01);
        col = col.child(self.dropdown("bs-scale", "Размер субтитров", labels, selected, cx, |this, i, cx| {
            this.update_player_settings(cx, move |s| s.sub_scale = SCALES[i])
        }));
        col = col.child(div().flex().child(theme::chip("bs-ass", "Стили ASS: свои", s.override_ass_style, &p).on_click(cx.listener(|this, _, _, cx| this.update_player_settings(cx, |s| s.override_ass_style = !s.override_ass_style)))));

        const ON_ERROR: [(&str, OnError); 3] = [("Показать ошибку", OnError::Stay), ("Повторить 3 раза", OnError::Retry), ("Закрыть плеер", OnError::Close)];
        let labels = ON_ERROR.iter().map(|(l, _)| l.to_string()).collect();
        let selected = ON_ERROR.iter().position(|(_, m)| *m == s.on_error);
        col = col.child(self.dropdown("bs-err", "При ошибке воспроизведения", labels, selected, cx, |this, i, cx| {
            this.update_player_settings(cx, move |s| s.on_error = ON_ERROR[i].1)
        }));

        col = col.child(theme::muted("Позиция просмотра", &p));
        col = col.child(
            div().flex().flex_wrap().gap_2().child(theme::chip("bs-restore", "Восстанавливать позицию", s.restore_position, &p).on_click(cx.listener(|this, _, _, cx| this.update_player_settings(cx, |s| s.restore_position = !s.restore_position)))),
        );
        col.into_any_element()
    }
}

fn track_name(title: &str, lang: &str, id: i64) -> String {
    match (title.is_empty(), lang.is_empty()) {
        (false, false) => format!("{title} ({lang})"),
        (false, true) => title.to_string(),
        (true, false) => lang.to_string(),
        (true, true) => format!("Дорожка {id}"),
    }
}

fn panel_info(s: &PlayerSnapshot, p: &theme::Palette) -> AnyElement {
    let hw = if s.hwdec.is_hardware {
        format!("аппаратное ({})", s.hwdec.active)
    } else {
        match &s.hwdec.fallback_reason {
            Some(r) => format!("программное — {r}"),
            None => "программное".to_string(),
        }
    };
    let mut c = div().flex().flex_col().gap_1();
    for line in [
        format!("Видео: {}×{} {} {:.2} к/с", s.video.width, s.video.height, s.video.codec, s.video.fps),
        format!("Пиксельный формат: {}", s.video.pixel_format),
        format!("Видеовыход: {} {}", s.video.vo, s.video.gpu_api),
        format!("Декодирование: {hw} (запрошено: {})", s.hwdec.requested),
        format!("В кэше вперёд: {:.0} с", s.buffered_ahead),
    ] {
        c = c.child(theme::muted(line, p));
    }
    c.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    fn snap(position: f64, state: PlaybackState) -> PlayerSnapshot {
        PlayerSnapshot { position, state, ..Default::default() }
    }

    fn end() -> PlayerEvent {
        PlayerEvent::EndReached { session_id: 1, episode: None, next_episode: false }
    }

    fn error(will_retry: bool) -> PlayerEvent {
        PlayerEvent::PlaybackError { session_id: 1, message: "обрыв".into(), will_retry, close: false }
    }

    #[test]
    fn draining_the_queue_keeps_end_reached_even_when_snapshots_follow() {
        // Регрессия: `filter_map(Snapshot).last()` брал все события, но сохранял только снимок — `EndReached` терялся.
        let (tx, rx) = channel();
        tx.send(PlayerEvent::Snapshot(snap(10.0, PlaybackState::Playing))).unwrap();
        tx.send(end()).unwrap();
        tx.send(PlayerEvent::Snapshot(snap(1440.0, PlaybackState::Ended))).unwrap();
        let (mut s, mut e) = (PlayerSnapshot::default(), None);
        let fx = drain_player_events(&rx, &mut s, &mut e);
        assert!(fx.ended, "конец серии не потерян");
        assert!(fx.changed);
        assert_eq!(s.position, 1440.0, "применён самый свежий снимок");
        assert!(rx.try_iter().next().is_none(), "очередь выбрана целиком");
    }

    #[test]
    fn a_fatal_playback_error_survives_later_snapshots_but_a_retried_one_does_not_stick() {
        let (tx, rx) = channel();
        tx.send(error(true)).unwrap();
        tx.send(PlayerEvent::Snapshot(snap(5.0, PlaybackState::Loading))).unwrap();
        let (mut s, mut e) = (PlayerSnapshot::default(), None);
        let fx = drain_player_events(&rx, &mut s, &mut e);
        assert!(fx.changed && e.is_none(), "ошибка с повтором не показывается");

        tx.send(error(false)).unwrap();
        tx.send(PlayerEvent::Snapshot(snap(6.0, PlaybackState::Error))).unwrap();
        drain_player_events(&rx, &mut s, &mut e);
        assert_eq!(e.as_deref(), Some("обрыв"), "фатальная ошибка запомнена, снимок после неё её не стирает");
        assert_eq!(s.position, 6.0);
    }

    #[test]
    fn other_events_are_consumed_without_side_effects() {
        let (tx, rx) = channel();
        tx.send(PlayerEvent::CommandFailed { command: "seek".into(), message: "x".into() }).unwrap();
        tx.send(PlayerEvent::Closed).unwrap();
        let (mut s, mut e) = (PlayerSnapshot::default(), None);
        assert_eq!(drain_player_events(&rx, &mut s, &mut e), EventEffects::default());
    }
}
