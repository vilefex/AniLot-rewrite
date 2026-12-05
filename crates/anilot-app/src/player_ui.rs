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
//! * Шейдеры Anime4K (GLSL) исполняет только GPU-видеовыход libmpv, а встроенное видео — программное,
//!   поэтому они здесь недоступны.

use crate::app::*;
use crate::backend::format_time;
use crate::release::Track;
use crate::theme::{self, pal};
use anilot_core::aniskip::SkipMarkers;
use anilot_core::sources::ResolvedMedia;
use anilot_player::swvideo::VideoOutput;
use anilot_player::{
    CoreStore, EpisodeInfo, ExternalSubtitle, HwDecodeMode, InitOptions, OnError, PlaybackState, PlayerController, PlayerEvent,
    PlayerSession, PlayerSettings, PlayerSnapshot, PositionKey, SeekPrecision, StreamHeaders,
};
use gpui::{canvas, div, prelude::*, px, relative, AnyElement, Bounds, Context, Corners, FocusHandle, KeyDownEvent, MouseButton, MouseDownEvent, Pixels, RenderImage, Window};
use image::{Frame, RgbaImage};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::Duration;

/// Состояние видео-области: источник кадров, текущая картинка и желаемый размер.
#[derive(Default)]
pub struct VideoSlot {
    /// Появляется после создания плеера.
    video: Option<Arc<VideoOutput>>,
    /// Показываемый сейчас кадр (в атласе GPU живёт, пока не будет заменён или удалён).
    image: Option<Arc<RenderImage>>,
    /// Размер области видео в физических пикселях (из последней отрисовки).
    size: (u32, u32),
}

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

        self.embedded = Some(EmbeddedPlayer {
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
        });
        if !matches!(self.stack.last(), Some(Screen::Video)) {
            self.stack.push(Screen::Video);
        }
        cx.notify();

        // Раз в 100 мс: создать плеер, когда поверхность готова, и забрать накопленные события.
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(100)).await;
            match this.update(cx, |this, cx| this.embedded_tick(cx)) {
                Ok(true) => {}
                _ => break,
            }
        })
        .detach();

        // ~60 раз в секунду: если libmpv нарисовал новый кадр, просим GPUI перерисовать окно.
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(16)).await;
            let alive = this.update(cx, |this, cx| match &this.embedded {
                Some(emb) => {
                    if emb.slot.borrow().video.as_ref().is_some_and(|v| v.has_new_frame()) {
                        cx.notify();
                    }
                    true
                }
                None => false,
            });
            if !matches!(alive, Ok(true)) {
                break;
            }
        })
        .detach();
    }

    /// Возвращает `false`, когда плеера больше нет — цикл опроса завершается.
    fn embedded_tick(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(emb) = &mut self.embedded else { return false };
        if emb.controller.is_none() && !emb.creating && emb.error.is_none() {
            emb.creating = true;
            let settings = {
                let mut s = PlayerSettings::load(&self.backend.storage, &self.settings);
                s.speed = emb.fallback.speed as f64;
                // GLSL-шейдеры исполняет только GPU-видеовыход; встроенное видео программное.
                s.shaders_enabled = false;
                s.shader_profile = None;
                s.custom_shaders.clear();
                s
            };
            let store: Arc<dyn anilot_player::PlayerStore> = Arc::new(CoreStore::new(self.backend.storage.clone()));
            let init = InitOptions { software_video: true, shader_dir: shader_dir(), ..Default::default() };
            // dlopen libmpv + mpv_create/initialize могут занять сотни миллисекунд — не в потоке интерфейса.
            let task = cx.background_spawn(async move { PlayerController::with_libmpv(settings, Some(store), init) });
            cx.spawn(async move |this, cx| {
                let result = task.await;
                this.update(cx, |this, cx| {
                    let Some(emb) = &mut this.embedded else {
                        // Экран закрыт, пока mpv создавался.
                        if let Ok(ctl) = result {
                            cx.background_spawn(async move { ctl.shutdown() }).detach();
                        }
                        return;
                    };
                    emb.creating = false;
                    match result {
                        Ok(ctl) => {
                            if let Some(v) = ctl.video() {
                                let (w, h) = emb.slot.borrow().size;
                                v.set_target_size(w, h);
                                emb.slot.borrow_mut().video = Some(v);
                            }
                            emb.events = Some(ctl.subscribe());
                            if let Some(s) = emb.session.take() {
                                if let Err(e) = ctl.open(s) {
                                    emb.error = Some(e.to_string());
                                }
                            }
                            emb.controller = Some(ctl);
                        }
                        Err(e) => emb.error = Some(format!("Не удалось запустить встроенный плеер: {e}")),
                    }
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }

        let mut changed = false;
        let mut ended = false;
        if let Some(rx) = &emb.events {
            for ev in rx.try_iter() {
                match ev {
                    PlayerEvent::Snapshot(s) => {
                        emb.snap = s;
                        changed = true;
                    }
                    PlayerEvent::PlaybackError { message, will_retry, .. } => {
                        if !will_retry {
                            emb.error = Some(message);
                        }
                        changed = true;
                    }
                    PlayerEvent::EndReached { .. } => ended = true,
                    PlayerEvent::CommandFailed { .. } | PlayerEvent::ShaderError { .. } | PlayerEvent::Skipped { .. } | PlayerEvent::WatchedThreshold { .. } | PlayerEvent::Closed => {}
                }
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
        if let Some(ctl) = emb.controller {
            cx.background_spawn(async move { ctl.shutdown() }).detach();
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

    pub fn render_video(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let Some(emb) = &self.embedded else { return self.loading_box(cx) };
        let snap = emb.snap.clone();
        let title = emb.title.clone();
        let (slot, timeline, focus) = (emb.slot.clone(), emb.timeline.clone(), emb.focus.clone());
        let error = emb.error.clone().or_else(|| snap.error.clone());
        let panel = emb.panel;

        // Высота видео считается от ширины контента и размеров окна, чтобы вместе с элементами управления
        // экран умещался в окно.
        let content_w = self.content_w.max(320.0);
        let video_h = (content_w * 9.0 / 16.0).min((self.view_h - 330.0).max(200.0)).max(200.0);

        let slot_prepaint = slot.clone();
        let slot_paint = slot.clone();
        let focus_for_canvas = focus.clone();
        let video_canvas = canvas(
            move |bounds, window, _| {
                update_video_size(&slot_prepaint, bounds, window);
                if !focus_for_canvas.is_focused(window) {
                    window.focus(&focus_for_canvas);
                }
                bounds
            },
            move |_, bounds, window, _| paint_video(&slot_paint, bounds, window),
        )
        .absolute()
        .size_full();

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

        let mut col = div()
            .id("video-screen")
            .track_focus(&focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                let shift = ev.keystroke.modifiers.shift;
                match ev.keystroke.key.as_str() {
                    "space" => this.ctl_do(|c| c.toggle_pause()),
                    "left" => this.ctl_do(|c| c.seek_by(if shift { -1.0 } else { -5.0 }, SeekPrecision::Default)),
                    "right" => this.ctl_do(|c| c.seek_by(if shift { 1.0 } else { 5.0 }, SeekPrecision::Default)),
                    "," => this.ctl_do(|c| c.frame_back_step()),
                    "." => this.ctl_do(|c| c.frame_step()),
                    "f" => window.toggle_fullscreen(),
                    "m" => {
                        let m = this.embedded.as_ref().map(|e| e.snap.muted).unwrap_or(false);
                        this.ctl_do(|c| c.set_muted(!m));
                    }
                    "up" | "down" => {
                        let v = this.embedded.as_ref().map(|e| e.snap.volume).unwrap_or(100.0);
                        let nv = v + if ev.keystroke.key == "up" { 5.0 } else { -5.0 };
                        this.ctl_do(|c| c.set_volume(nv));
                    }
                    _ => {}
                }
                cx.notify();
            }))
            .flex()
            .flex_col()
            .gap_2()
            .child(self.back_header(&title, cx))
            .child(video);

        // Таймлайн: заполненная часть, зона буфера и клик/перетаскивание для перемотки.
        let frac = snap.progress() as f32;
        let buffered = if snap.duration > 0.0 { ((snap.position + snap.buffered_ahead) / snap.duration).clamp(0.0, 1.0) as f32 } else { 0.0 };
        let tl = timeline.clone();
        let tl_probe = canvas(move |b, _, _| tl.set(Some(b)), |_, _, _, _| {}).absolute().size_full();
        let tl_click = timeline.clone();
        let bar = div()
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
            }));
        let status = if let Some(e) = &error { e.clone() } else if snap.state == PlaybackState::Buffering { format!("Буферизация… {:.0}%", snap.buffering_percent) } else { state_label.to_string() };
        col = col.child(bar).child(
            div().flex().justify_between().text_sm().text_color(p.muted)
                .child(format!("{} / {}", format_time(snap.position), format_time(snap.duration)))
                .child(div().text_color(if error.is_some() { p.danger } else { p.muted }).child(status)),
        );

        // Основные кнопки.
        let playing = snap.state == PlaybackState::Playing;
        let ep = snap.episode.clone();
        let mut row = div().flex().flex_wrap().items_center().gap_2();
        row = row
            .child(theme::button("v-prev", "‹ Серия", &p, false).on_click(cx.listener(|this, _, _, cx| this.step_episode(-1, cx))))
            .child(theme::button("v-frame-back", "◂|", &p, false).on_click(cx.listener(|this, _, _, _| this.ctl_do(|c| c.frame_back_step()))))
            .child(theme::button("v-back10", "−10с", &p, false).on_click(cx.listener(|this, _, _, _| this.ctl_do(|c| c.seek_by(-10.0, SeekPrecision::Default)))))
            .child(theme::button("v-play", if playing { "❚❚ Пауза" } else { "▶ Играть" }, &p, true).on_click(cx.listener(|this, _, _, _| this.ctl_do(|c| c.toggle_pause()))))
            .child(theme::button("v-fwd10", "+10с", &p, false).on_click(cx.listener(|this, _, _, _| this.ctl_do(|c| c.seek_by(10.0, SeekPrecision::Default)))))
            .child(theme::button("v-frame", "|▸", &p, false).on_click(cx.listener(|this, _, _, _| this.ctl_do(|c| c.frame_step()))))
            .child(theme::button("v-next", "Серия ›", &p, false).on_click(cx.listener(|this, _, _, cx| this.step_episode(1, cx))))
            .child(theme::button("v-full", "⛶", &p, false).on_click(cx.listener(|_, _, window, _| window.toggle_fullscreen())));
        let _ = ep;
        if let Some(seg) = &snap.skip.active {
            row = row.child(theme::button("v-skip", seg.kind.label(), &p, true).on_click(cx.listener(|this, _, _, _| this.ctl_do(|c| c.skip_current()))));
        }
        col = col.child(row);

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

        // Вкладки настроек плеера.
        let mut tabs = div().flex().flex_wrap().gap_2();
        for (i, (label, target)) in [("Аудио", Panel::Audio), ("Субтитры", Panel::Subtitles), ("Качество", Panel::Quality), ("Шейдеры", Panel::Shaders), ("Информация", Panel::Info)].into_iter().enumerate() {
            tabs = tabs.child(theme::chip(("v-tab", i), label, panel == target, &p).on_click(cx.listener(move |this, _, _, cx| {
                if let Some(e) = &mut this.embedded {
                    e.panel = if e.panel == target { Panel::None } else { target };
                }
                cx.notify();
            })));
        }
        col = col.child(tabs);
        col = match panel {
            Panel::None => col,
            Panel::Audio => col.child(self.panel_audio(&snap, cx)),
            Panel::Subtitles => col.child(self.panel_subtitles(&snap, cx)),
            Panel::Quality => col.child(self.panel_quality(&snap, cx)),
            Panel::Shaders => col.child(self.panel_shaders(&snap, cx)),
            Panel::Info => col.child(panel_info(&snap, &p)),
        };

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

    fn panel_shaders(&mut self, _snap: &PlayerSnapshot, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(theme::muted("Шейдеры (Anime4K) недоступны во встроенном плеере: видео рисуется программно прямо в окне приложения, а GLSL исполняет только GPU-видеовыход libmpv.", &p))
            .into_any_element()
    }

    /// Раздел «Встроенный плеер» на экране настроек. Все переключатели реально меняют `PlayerSettings`.
    pub fn render_builtin_settings(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let s = self.player_settings();
        let mut col = div().flex().flex_col().gap_2().child(theme::section("Встроенный плеер (libmpv)", &p));

        col = col.child(theme::muted("Аппаратное декодирование", &p));
        let mut hw = div().flex().flex_wrap().gap_2();
        hw = hw.child(theme::chip("bs-hw-auto", "Авто", s.hwdec == HwDecodeMode::Auto, &p).on_click(cx.listener(|this, _, _, cx| this.update_player_settings(cx, |s| s.hwdec = HwDecodeMode::Auto))));
        hw = hw.child(theme::chip("bs-hw-off", "Выкл (программное)", s.hwdec == HwDecodeMode::Off, &p).on_click(cx.listener(|this, _, _, cx| this.update_player_settings(cx, |s| s.hwdec = HwDecodeMode::Off))));
        for (i, name) in HwDecodeMode::available(anilot_player::Platform::current()).iter().enumerate() {
            let n = name.to_string();
            hw = hw.child(theme::chip(("bs-hw", i), *name, s.hwdec == HwDecodeMode::Prefer(n.clone()), &p).on_click(cx.listener(move |this, _, _, cx| {
                let n = n.clone();
                this.update_player_settings(cx, move |s| s.hwdec = HwDecodeMode::Prefer(n));
            })));
        }
        col = col.child(hw);

        col = col.child(theme::muted("Шейдеры Anime4K во встроенном плеере недоступны: видео рисуется программно внутри окна приложения.", &p));

        col = col.child(theme::muted("Размер субтитров", &p));
        let mut sub = div().flex().flex_wrap().gap_2();
        for (i, v) in [0.8f64, 1.0, 1.2, 1.5].into_iter().enumerate() {
            sub = sub.child(theme::chip(("bs-ss", i), format!("{:.0}%", v * 100.0), (s.sub_scale - v).abs() < 0.01, &p).on_click(cx.listener(move |this, _, _, cx| this.update_player_settings(cx, move |s| s.sub_scale = v))));
        }
        sub = sub.child(theme::chip("bs-ass", "Стили ASS: свои", s.override_ass_style, &p).on_click(cx.listener(|this, _, _, cx| this.update_player_settings(cx, |s| s.override_ass_style = !s.override_ass_style))));
        col = col.child(sub);

        col = col.child(theme::muted("При ошибке воспроизведения", &p));
        let mut err = div().flex().flex_wrap().gap_2();
        for (i, (label, mode)) in [("Показать ошибку", OnError::Stay), ("Повторить 3 раза", OnError::Retry), ("Закрыть плеер", OnError::Close)].into_iter().enumerate() {
            err = err.child(theme::chip(("bs-err", i), label, s.on_error == mode, &p).on_click(cx.listener(move |this, _, _, cx| this.update_player_settings(cx, move |s| s.on_error = mode))));
        }
        col = col.child(err);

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
