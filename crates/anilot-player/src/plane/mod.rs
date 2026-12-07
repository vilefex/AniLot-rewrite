//! Видеоплоскость desktop: кадр от декодера до экрана **не проходит через оперативную память**.
//!
//! GPUI рисует интерфейс собственным GPU-конвейером и не принимает чужие текстуры (исключение — macOS, где
//! `gpui::surface` показывает `CVPixelBuffer`). Поэтому видео живёт на отдельной GPU-поверхности, а интерфейс —
//! поверх неё в окне с прозрачным фоном: в месте видео GPUI оставляет прозрачный прямоугольник, элементы
//! управления рисуются над ним с нормальным альфа-смешиванием (никакого «воздушного пространства»: видео не над
//! интерфейсом, а под ним).
//!
//! | Платформа | Поверхность | Кто рисует видео |
//! | --- | --- | --- |
//! | Windows | отдельное окно ниже окна приложения, [`crate::surface`] | mpv: D3D11VA → D3D11 → цепочка показа |
//! | Linux X11 | окно ниже окна приложения, [`crate::surface`] | mpv: VA-API / NVDEC → EGL → окно |
//! | Linux Wayland | `wl_subsurface` под окном GPUI, `wayland.rs` | render API mpv → EGL → `wl_egl_window` |
//! | macOS | в сцене GPUI: `gpui::surface(CVPixelBuffer)`, `macos.rs` | render API mpv → OpenGL → IOSurface (NV12) |
//!
//! Первые две — «нативный» режим ([`PlaneKind::Underlay`], `wid`): mpv владеет цепочкой показа и сам держит ритм.
//! Остальные — режим render API ([`PlaneKind::Sink`]): кадры рисует libmpv в [`GlSink`], а ритм задаёт
//! интерфейс через [`crate::pacing::Pacer`] (тик «после отрисовки»).

use crate::backend::RENDER_UPDATE_FRAME;
use crate::error::{PlayerError, Result};
use crate::pacing::{PaceMode, Pacer, Turn};
use crate::surface::{NativeParent, Rect};
use std::ffi::{c_void, CStr};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub mod ring;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(all(unix, not(target_vendor = "apple"), not(target_os = "android"), feature = "dynamic"))]
mod wayland;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaneKind {
    /// Нативное окно под окном приложения; mpv владеет цепочкой показа (`wid`).
    Underlay,
    /// libmpv рисует через render API в [`GlSink`]; ритм задаёт интерфейс.
    Sink,
}

/// Какой режим нужен для родительского окна.
pub fn kind_for(parent: &NativeParent) -> PlaneKind {
    match parent {
        NativeParent::Win32(_) | NativeParent::X11(_) => PlaneKind::Underlay,
        NativeParent::Wayland { .. } | NativeParent::AppKit => PlaneKind::Sink,
    }
}

/// Дисплей, который нужно передать mpv, чтобы VA-API / NVDEC могли импортировать кадры (`MPV_RENDER_PARAM_*_DISPLAY`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeDisplay {
    None,
    X11(usize),
    Wayland(usize),
}

/// Цель отрисовки одного кадра.
#[derive(Clone, Copy, Debug)]
pub struct SinkTarget {
    /// Идентификатор FBO OpenGL (`0` — окно/поверхность по умолчанию).
    pub fbo: i32,
    pub w: u32,
    pub h: u32,
    /// Перевернуть по вертикали (FBO окна рисуется «снизу вверх», текстуры — нет).
    pub flip_y: bool,
    /// Внутренний формат буфера (`GL_RGBA8`, `0` — неизвестен).
    pub internal_format: i32,
}

/// Результат кадра, который хост должен забрать (если поверхность не показывает себя сама).
pub enum PlaneFrame {
    /// Поверхность уже показана (Wayland: `eglSwapBuffers`).
    Presented,
    /// Кадр не рисовался: нет свободного буфера (macOS: Metal ещё читает все буферы кольца). Предыдущий кадр остаётся
    /// на экране, попытка повторяется на следующем ходе.
    Skipped,
    /// Готовый буфер для `gpui::surface` (macOS). Содержимое — IOSurface, в котором GPU уже закончил запись.
    #[cfg(target_os = "macos")]
    PixelBuffer(macos::SharedPixelBuffer),
}

/// Приёмник кадров libmpv на GPU. Живёт в потоке отрисовки: контекст OpenGL привязан к нему.
pub trait GlSink: Send {
    fn proc_address(&self, name: &CStr) -> *mut c_void;
    /// Делает контекст текущим в вызывающем потоке.
    fn make_current(&mut self) -> Result<()>;
    /// Готовит цель размером `w × h` (создаёт/пересоздаёт буферы) и привязывает её. `Ok(None)` — свободного буфера нет
    /// (его ещё читает показ): кадр пропускается, ничего не рисуется и не публикуется.
    fn begin(&mut self, w: u32, h: u32) -> Result<Option<SinkTarget>>;
    /// Завершает кадр: преобразование формата, `eglSwapBuffers`, публикация буфера.
    fn end(&mut self) -> Result<PlaneFrame>;
    fn native_display(&self) -> NativeDisplay {
        NativeDisplay::None
    }
}

/// То, что поток отрисовки получает от libmpv: «обновить состояние» и «нарисовать в цель».
pub trait PlaneRenderer: Send {
    /// `mpv_render_context_update` — флаги ([`RENDER_UPDATE_FRAME`]).
    fn update(&self) -> u64;
    fn render(&mut self, w: u32, h: u32) -> std::result::Result<PlaneFrame, RenderError>;
    /// `mpv_render_context_report_swap`: кадр отдан на показ.
    fn report_swap(&self);
}

/// Почему кадр не нарисован. Различие нужно, чтобы не путать «ещё нет кадра» с поломкой приёмника.
#[derive(Debug)]
pub enum RenderError {
    /// Приёмник сообщил, что кадра нет (не ошибка, плоскость исправна). libmpv так больше не классифицируется: «нет кадра»
    /// определяет `mpv_render_context_update`, а отрицательный результат `mpv_render_context_render` - это [`RenderError::Sink`].
    NoFrame(PlayerError),
    /// Сбой отрисовки: EGL/OpenGL/IOSurface либо ошибка `mpv_render_context_render`. Повторяющийся сбой означает, что
    /// плоскость неработоспособна, и хост переходит на вывод через память.
    Sink(PlayerError),
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RenderError::NoFrame(e) | RenderError::Sink(e) => write!(f, "{e}"),
        }
    }
}

/// Сколько подряд сбоев приёмника допускается, прежде чем плоскость объявляется неработоспособной (~0.5 с кадров).
pub const SINK_FAILURE_LIMIT: u32 = 30;

/// Сколько кадров интерфейса подряд можно пропускать из-за занятых буферов, прежде чем плоскость объявляется
/// неработоспособной: см. [`ring::STALL_TICKS`]. Буфер при этом не перезаписывается — хост выводит видео через память.
pub const STALL_TICKS: u64 = ring::STALL_TICKS;

/// Общее состояние плоскости между потоком интерфейса и потоком отрисовки.
pub struct PlaneShared {
    pub pacer: Arc<Pacer>,
    parent: NativeParent,
    rect: Mutex<Rect>,
    scale_milli: AtomicU64,
    visible: AtomicBool,
    serial: AtomicU64,
    latest: Mutex<Option<PlaneFrame>>,
    force: AtomicBool,
    /// Номер поколения воспроизведения: растёт при каждом открытии серии (новая серия, смена качества, повтор после
    /// ошибки). Поток отрисовки по нему сбрасывает «кадр уже был» и не рисует, пока не появится первый кадр новой серии.
    playback: AtomicU64,
    /// Ограда показа буферов (macOS, см. [`ring`]): интерфейс отмечает показ, GPU подтверждает завершение чтения,
    /// рендер спрашивает.
    pub fences: ring::Fences,
    /// Причина, по которой плоскость перестала работать на ходу (повторные сбои приёмника). Хост переключается на вывод
    /// через память.
    failure: Mutex<Option<String>>,
}

impl std::fmt::Debug for PlaneShared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlaneShared").field("parent", &self.parent).field("rect", &self.rect()).finish()
    }
}

impl PlaneShared {
    pub fn new(parent: NativeParent) -> Arc<PlaneShared> {
        let mode = match kind_for(&parent) {
            // Wayland-подповерхность показывает кадр сама (EGL swap по `frame` композитора): ритм даёт сигнал libmpv.
            // Поверхность macOS показывает GPUI — ритм задают его кадры.
            PlaneKind::Sink if matches!(parent, NativeParent::AppKit) => PaceMode::Host,
            _ => PaceMode::Free,
        };
        Arc::new(PlaneShared {
            pacer: Pacer::new(mode),
            parent,
            rect: Mutex::new(Rect::default()),
            scale_milli: AtomicU64::new(1000),
            visible: AtomicBool::new(true),
            serial: AtomicU64::new(0),
            latest: Mutex::new(None),
            force: AtomicBool::new(true),
            playback: AtomicU64::new(0),
            fences: ring::Fences::default(),
            failure: Mutex::new(None),
        })
    }

    pub fn parent(&self) -> NativeParent {
        self.parent
    }

    /// Прямоугольник видео в **физических** пикселях клиентской области окна. Меняется при каждой раскладке.
    pub fn set_rect(&self, rect: Rect, scale: f32) {
        let mut cur = self.rect.lock().unwrap_or_else(|e| e.into_inner());
        if *cur != rect {
            *cur = rect;
            self.force.store(true, Ordering::Release); // новый размер — перерисовать текущий кадр
            self.pacer.mpv_wake();
        }
        self.scale_milli.store((scale.max(0.1) * 1000.0) as u64, Ordering::Release);
    }

    pub fn rect(&self) -> Rect {
        *self.rect.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Коэффициент масштабирования окна (физические пиксели на логический).
    pub fn scale(&self) -> f32 {
        self.scale_milli.load(Ordering::Acquire) as f32 / 1000.0
    }

    pub fn set_visible(&self, v: bool) {
        if self.visible.swap(v, Ordering::AcqRel) != v {
            self.force.store(true, Ordering::Release);
        }
    }

    pub fn visible(&self) -> bool {
        self.visible.load(Ordering::Acquire)
    }

    /// Счётчик опубликованных кадров: хост перерисовывает окно, только если он вырос.
    pub fn serial(&self) -> u64 {
        self.serial.load(Ordering::Acquire)
    }

    /// Забирает последний опубликованный кадр для показа (macOS: `CVPixelBuffer` для `gpui::surface`) вместе с его
    /// номером. Номер и буфер читаются под одной блокировкой, поэтому хост не может «потерять» кадр, опубликованный
    /// между чтением буфера и чтением счётчика. Буфер **отмечается как показанный**: рендер не перепишет его, пока
    /// Metal не закончит чтение (см. [`ring`]).
    #[cfg(target_os = "macos")]
    pub fn present_pixel_buffer(&self) -> Option<(u64, core_video::pixel_buffer::CVPixelBuffer)> {
        let guard = self.latest.lock().unwrap_or_else(|e| e.into_inner());
        match guard.as_ref() {
            Some(PlaneFrame::PixelBuffer(b)) => {
                self.fences.mark_shown(b.generation, b.slot);
                Some((self.serial.load(Ordering::Acquire), b.buffer.clone()))
            }
            _ => None,
        }
    }

    /// Нужно ли разбудить интерфейс: есть кадр, который он ещё не нарисовал (`seen` — номер последнего нарисованного),
    /// или libmpv сообщил о новом кадре, а ритм (цепочка тиков) спит. Второе условие одно не годится: поток видео
    /// забирает сигнал libmpv до рендера, поэтому готовый кадр после остановки цепочки ловится только по номеру.
    pub fn wake_needed(&self, seen: u64) -> bool {
        self.pacer.mode() == PaceMode::Host
            && self.failure().is_none()
            && (self.serial() != seen || self.pacer.has_update() || self.force.load(Ordering::Acquire))
    }

    fn publish(&self, frame: PlaneFrame) {
        let mut slot = self.latest.lock().unwrap_or_else(|e| e.into_inner());
        *slot = Some(frame);
        // Номер растёт под той же блокировкой, под которой лежит кадр (см. `present_pixel_buffer`).
        self.serial.fetch_add(1, Ordering::AcqRel);
    }

    /// Плоскость неработоспособна: поток отрисовки остановлен, хост должен перейти на вывод через память.
    pub fn failure(&self) -> Option<String> {
        self.failure.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn fail(&self, reason: String) {
        *self.failure.lock().unwrap_or_else(|e| e.into_inner()) = Some(reason);
    }

    /// Начинается новое поколение воспроизведения (открыта другая серия или другое качество). До первого кадра
    /// новой серии поток отрисовки ничего не рисует: состояние libmpv от прежнего файла к нему не относится.
    pub fn begin_playback(&self) {
        self.playback.fetch_add(1, Ordering::AcqRel);
        self.pacer.mpv_wake(); // поток отрисовки должен заметить смену поколения, даже если кадров нет
    }

    /// Номер текущего поколения воспроизведения (см. [`PlaneShared::begin_playback`]).
    pub fn playback_generation(&self) -> u64 {
        self.playback.load(Ordering::Acquire)
    }

    fn retry_soon(&self) {
        self.force.store(true, Ordering::Release);
    }

    fn take_force(&self) -> bool {
        self.force.swap(false, Ordering::AcqRel)
    }
}

/// Создаёт приёмник кадров для родительского окна. Вызывать **в потоке отрисовки**.
pub fn create_sink(shared: &Arc<PlaneShared>) -> Result<Box<dyn GlSink>> {
    match shared.parent() {
        #[cfg(target_os = "macos")]
        NativeParent::AppKit => Ok(Box::new(macos::IoSurfaceSink::new(shared.clone())?)),
        #[cfg(all(unix, not(target_vendor = "apple"), not(target_os = "android"), feature = "dynamic"))]
        NativeParent::Wayland { .. } => Ok(Box::new(wayland::WaylandSink::new(shared.clone())?)),
        other => Err(PlayerError::InvalidArgument(format!("для {other:?} нет приёмника render API"))),
    }
}

/// Цикл потока отрисовки: ждёт ход от [`Pacer`], проверяет у libmpv новый кадр, рисует и публикует.
pub fn run(mut renderer: Box<dyn PlaneRenderer>, shared: Arc<PlaneShared>, stop: Arc<AtomicBool>, set_display_fps: impl Fn(f64)) {
    let mut reported_error = false;
    let mut sink_failures = 0u32;
    // До первого кадра libmpv рисовать нечего: `mpv_render_context_render` без видео может вернуть ошибку, а ошибка рендера -
    // сбой плоскости. Принудительные проходы (первый размер, видимость) начинаются только после первого флага кадра.
    let mut frame_seen = false;
    let mut playback = shared.playback_generation();
    // Эпоха интерфейса, с которой подряд пропускаются кадры (нет свободного буфера); `None` — пропусков нет.
    let mut skipping_since: Option<u64> = None;
    while !stop.load(Ordering::Acquire) {
        let turn = shared.pacer.wait_turn(Duration::from_millis(100));
        if turn == Turn::Closed {
            break;
        }
        // Принудительная перерисовка (новый размер, видимость) выполняется даже без нового кадра libmpv.
        let forced = shared.take_force();
        if turn == Turn::Idle && !forced {
            continue;
        }
        if let Some(fps) = shared.pacer.take_display_fps() {
            set_display_fps(fps);
        }
        // Новая серия / новое качество: «кадр уже был» относилось к прежнему файлу. Флаг сбрасывается ДО опроса libmpv,
        // чтобы кадр новой серии, пришедший сразу, засчитался, а принудительные проходы до него — нет.
        let current = shared.playback_generation();
        if current != playback {
            playback = current;
            frame_seen = false;
            skipping_since = None;
        }
        let flags = renderer.update();
        let pending = shared.pacer.take_update();
        frame_seen |= flags & RENDER_UPDATE_FRAME != 0;
        let rect = shared.rect();
        if rect.w == 0 || rect.h == 0 || !shared.visible() {
            continue;
        }
        // Кадра от libmpv ещё не было - рисовать нечего (см. `frame_seen`).
        if !frame_seen {
            shared.pacer.note_rendered(false);
            continue;
        }
        if flags & RENDER_UPDATE_FRAME == 0 && !pending && !forced {
            shared.pacer.note_rendered(false);
            continue;
        }
        match renderer.render(rect.w, rect.h) {
            Ok(PlaneFrame::Skipped) => {
                // Свободного буфера нет (GPU ещё не подтвердил конец чтения): на экране остаётся прошлый кадр, новый
                // рисуем на следующем ходе. Буфер не освобождается ни по таймауту, ни принудительно: если подтверждения
                // не приходят, пока интерфейс продолжает рисовать кадры, плоскость мертва, и хост уходит на память.
                let now = shared.fences.epoch();
                let since = *skipping_since.get_or_insert(now);
                if now.saturating_sub(since) >= STALL_TICKS {
                    let reason = format!("GPU не подтверждает завершение чтения буферов ({} кадров интерфейса подряд)", now - since);
                    shared.fail(reason.clone());
                    eprintln!("anilot-player: видеоплоскость остановлена: {reason}");
                    break;
                }
                shared.retry_soon();
                shared.pacer.note_rendered(false);
            }
            Ok(frame) => {
                sink_failures = 0;
                skipping_since = None;
                shared.publish(frame);
                renderer.report_swap();
                shared.pacer.note_rendered(true);
            }
            // Кадра может ещё не быть (файл не открыт): сообщаем об ошибке один раз, чтобы не засорять журнал.
            Err(RenderError::NoFrame(e)) => {
                if !reported_error {
                    reported_error = true;
                    eprintln!("anilot-player: кадр не нарисован: {e}");
                }
            }
            // Сбой приёмника (EGL/GL/IOSurface). Единичный — пережидаем; повторяющийся — плоскость мертва, и плеер
            // не должен молча замереть: хост получит причину и перейдёт на вывод через память.
            Err(RenderError::Sink(e)) => {
                sink_failures += 1;
                if sink_failures == 1 {
                    eprintln!("anilot-player: сбой видеоплоскости: {e}");
                }
                shared.retry_soon();
                if sink_failures >= SINK_FAILURE_LIMIT {
                    shared.fail(e.to_string());
                    eprintln!("anilot-player: видеоплоскость остановлена после {sink_failures} сбоев подряд: {e}");
                    break;
                }
            }
        }
    }
    shared.pacer.close();
}

/// Тик «после отрисовки» от интерфейса (удобная обёртка для хоста).
pub fn after_render(shared: &PlaneShared) {
    // Сначала тик ограды: к ходу рендера, который запускает `host_tick`, счётчик кадров уже обновлён.
    shared.fences.tick();
    shared.pacer.host_tick(Instant::now());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    struct Mock {
        renders: Arc<AtomicUsize>,
        swaps: Arc<AtomicUsize>,
        frame_flag: Arc<AtomicBool>,
    }

    impl PlaneRenderer for Mock {
        fn update(&self) -> u64 {
            if self.frame_flag.swap(false, Ordering::AcqRel) {
                RENDER_UPDATE_FRAME
            } else {
                0
            }
        }
        fn render(&mut self, _w: u32, _h: u32) -> std::result::Result<PlaneFrame, RenderError> {
            self.renders.fetch_add(1, Ordering::AcqRel);
            Ok(PlaneFrame::Presented)
        }
        fn report_swap(&self) {
            self.swaps.fetch_add(1, Ordering::AcqRel);
        }
    }

    fn parent() -> NativeParent {
        #[cfg(target_os = "macos")]
        return NativeParent::AppKit;
        #[cfg(not(target_os = "macos"))]
        return NativeParent::Wayland { display: 1, surface: 2 };
    }

    fn wait_for(f: impl Fn() -> bool) -> bool {
        for _ in 0..200 {
            if f() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }

    #[test]
    fn kinds_match_platforms() {
        assert_eq!(kind_for(&NativeParent::Win32(1)), PlaneKind::Underlay);
        assert_eq!(kind_for(&NativeParent::X11(1)), PlaneKind::Underlay);
        assert_eq!(kind_for(&NativeParent::Wayland { display: 1, surface: 2 }), PlaneKind::Sink);
        assert_eq!(kind_for(&NativeParent::AppKit), PlaneKind::Sink);
    }

    #[test]
    fn host_ticks_drive_rendering_one_pass_per_tick() {
        let shared = PlaneShared::new(NativeParent::AppKit);
        assert_eq!(shared.pacer.mode(), PaceMode::Host);
        shared.set_rect(Rect { x: 0, y: 0, w: 640, h: 360 }, 1.0);
        // Флаг кадра выставлен сразу: libmpv уже сообщил о кадре, поэтому первый (принудительный) проход рисует.
        let (renders, swaps, flag) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)), Arc::new(AtomicBool::new(true)));
        let mock = Mock { renders: renders.clone(), swaps: swaps.clone(), frame_flag: flag.clone() };
        let stop = Arc::new(AtomicBool::new(false));
        let (sh, st) = (shared.clone(), stop.clone());
        let h = std::thread::spawn(move || run(Box::new(mock), sh, st, |_| {}));

        // Первый проход — принудительный (новый размер): рисуем текущий кадр.
        after_render(&shared);
        assert!(wait_for(|| renders.load(Ordering::Acquire) == 1));
        // Тик без нового кадра не рисует.
        after_render(&shared);
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(renders.load(Ordering::Acquire), 1);
        // Новый кадр libmpv без тика хоста тоже не рисует: ритм — у интерфейса.
        flag.store(true, Ordering::Release);
        shared.pacer.mpv_wake();
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(renders.load(Ordering::Acquire), 1);
        // Тик после появления кадра — ровно одна отрисовка и один report_swap.
        after_render(&shared);
        assert!(wait_for(|| renders.load(Ordering::Acquire) == 2));
        assert_eq!(swaps.load(Ordering::Acquire), 2);
        assert!(shared.serial() >= 2);

        stop.store(true, Ordering::Release);
        shared.pacer.close();
        h.join().unwrap();
    }

    #[test]
    fn hidden_or_empty_plane_is_not_rendered() {
        let shared = PlaneShared::new(parent());
        let renders = Arc::new(AtomicUsize::new(0));
        let mock = Mock { renders: renders.clone(), swaps: Arc::new(AtomicUsize::new(0)), frame_flag: Arc::new(AtomicBool::new(true)) };
        let stop = Arc::new(AtomicBool::new(false));
        let (sh, st) = (shared.clone(), stop.clone());
        let h = std::thread::spawn(move || run(Box::new(mock), sh, st, |_| {}));
        shared.pacer.mpv_wake();
        after_render(&shared);
        std::thread::sleep(Duration::from_millis(40));
        assert_eq!(renders.load(Ordering::Acquire), 0, "размер 0×0");
        stop.store(true, Ordering::Release);
        shared.pacer.close();
        h.join().unwrap();
    }

    /// Приёмник, отвечающий по сценарию.
    struct Scripted {
        script: std::collections::VecDeque<std::result::Result<PlaneFrame, RenderError>>,
        calls: Arc<AtomicUsize>,
    }

    impl PlaneRenderer for Scripted {
        fn update(&self) -> u64 {
            RENDER_UPDATE_FRAME
        }
        fn render(&mut self, _w: u32, _h: u32) -> std::result::Result<PlaneFrame, RenderError> {
            self.calls.fetch_add(1, Ordering::AcqRel);
            self.script.pop_front().unwrap_or(Ok(PlaneFrame::Presented))
        }
        fn report_swap(&self) {}
    }

    fn sink_err() -> std::result::Result<PlaneFrame, RenderError> {
        Err(RenderError::Sink(PlayerError::Mpv("EGL: тест".into())))
    }

    #[test]
    fn published_frame_wakes_a_sleeping_ui_even_without_mpv_signal() {
        // Регрессия: поток видео забирает сигнал libmpv до рендера, поэтому после остановки цепочки тиков готовый кадр
        // ловился только по номеру. Раньше хост проверял один `has_update()` и такой кадр не показывался.
        let shared = PlaneShared::new(NativeParent::AppKit);
        shared.set_rect(Rect { x: 0, y: 0, w: 64, h: 64 }, 1.0);
        let seen = shared.serial();
        let _ = shared.take_force();
        let _ = shared.pacer.take_update(); // `set_rect` будит libmpv: считаем, что поток видео этот сигнал уже забрал
        assert!(!shared.wake_needed(seen), "ничего нового — окно спит");
        shared.publish(PlaneFrame::Presented);
        assert!(!shared.pacer.has_update(), "сигнала libmpv уже нет");
        assert!(shared.wake_needed(seen), "кадр опубликован — окно нужно перерисовать");
        assert!(!shared.wake_needed(shared.serial()), "после показа будить больше не нужно");
    }

    #[test]
    fn wake_covers_pending_resize_and_mpv_signal_and_stops_after_failure() {
        let shared = PlaneShared::new(NativeParent::AppKit);
        let seen = shared.serial();
        let _ = shared.take_force();
        shared.set_rect(Rect { x: 0, y: 0, w: 10, h: 10 }, 1.0); // новый размер → принудительный проход
        assert!(shared.wake_needed(seen));
        let _ = shared.take_force();
        shared.pacer.mpv_wake();
        assert!(shared.wake_needed(seen));
        shared.fail("мертва".into());
        assert!(!shared.wake_needed(seen), "после отказа плоскости перерисовка не нужна — хост переключается на память");
    }

    #[test]
    fn skipped_frame_is_retried_and_not_published() {
        let shared = PlaneShared::new(NativeParent::AppKit);
        shared.set_rect(Rect { x: 0, y: 0, w: 64, h: 64 }, 1.0);
        let calls = Arc::new(AtomicUsize::new(0));
        let script = [Ok(PlaneFrame::Skipped), Ok(PlaneFrame::Skipped), Ok(PlaneFrame::Presented)].into_iter().collect();
        let r = Scripted { script, calls: calls.clone() };
        let stop = Arc::new(AtomicBool::new(false));
        let (sh, st) = (shared.clone(), stop.clone());
        let h = std::thread::spawn(move || run(Box::new(r), sh, st, |_| {}));
        for _ in 0..3 {
            let before = calls.load(Ordering::Acquire);
            after_render(&shared);
            assert!(wait_for(|| calls.load(Ordering::Acquire) > before));
        }
        assert!(wait_for(|| shared.serial() == 1), "опубликован ровно один кадр — тот, что нарисован, а не пропущенные");
        stop.store(true, Ordering::Release);
        shared.pacer.close();
        h.join().unwrap();
    }

    #[test]
    fn repeated_sink_failures_declare_the_plane_dead_but_missing_frames_do_not() {
        // «Кадра ещё нет» — не сбой: сколько бы раз ни повторялось, плоскость остаётся рабочей.
        let shared = PlaneShared::new(parent());
        shared.set_rect(Rect { x: 0, y: 0, w: 64, h: 64 }, 1.0);
        let calls = Arc::new(AtomicUsize::new(0));
        let script = (0..SINK_FAILURE_LIMIT * 2).map(|_| Err(RenderError::NoFrame(PlayerError::Mpv("нет кадра".into())))).collect();
        let stop = Arc::new(AtomicBool::new(false));
        let (sh, st, c) = (shared.clone(), stop.clone(), calls.clone());
        let h = std::thread::spawn(move || run(Box::new(Scripted { script, calls: c }), sh, st, |_| {}));
        for _ in 0..SINK_FAILURE_LIMIT * 2 {
            shared.pacer.mpv_wake();
            after_render(&shared);
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(shared.failure().is_none());
        stop.store(true, Ordering::Release);
        shared.pacer.close();
        h.join().unwrap();

        // Сбои приёмника подряд — плоскость объявляется мёртвой, поток завершается сам, причина доступна хосту.
        let shared = PlaneShared::new(parent());
        shared.set_rect(Rect { x: 0, y: 0, w: 64, h: 64 }, 1.0);
        let script = (0..SINK_FAILURE_LIMIT + 5).map(|_| sink_err()).collect();
        let stop = Arc::new(AtomicBool::new(false));
        let (sh, st) = (shared.clone(), stop.clone());
        let h = std::thread::spawn(move || run(Box::new(Scripted { script, calls: Arc::new(AtomicUsize::new(0)) }), sh, st, |_| {}));
        assert!(wait_for_long(|| {
            shared.pacer.mpv_wake();
            after_render(&shared);
            shared.failure().is_some()
        }));
        h.join().unwrap();
        assert!(shared.failure().unwrap().contains("EGL"));
    }

    #[test]
    fn nothing_is_rendered_before_libmpv_reports_a_frame() {
        // Принудительные проходы (первый размер, видимость) без кадра от libmpv не вызывают `render`: его отрицательный
        // результат считается сбоем плоскости, а до первого кадра он возможен.
        let shared = PlaneShared::new(NativeParent::AppKit);
        shared.set_rect(Rect { x: 0, y: 0, w: 64, h: 64 }, 1.0);
        let (renders, flag) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicBool::new(false)));
        let mock = Mock { renders: renders.clone(), swaps: Arc::new(AtomicUsize::new(0)), frame_flag: flag.clone() };
        let stop = Arc::new(AtomicBool::new(false));
        let (sh, st) = (shared.clone(), stop.clone());
        let h = std::thread::spawn(move || run(Box::new(mock), sh, st, |_| {}));
        for _ in 0..5 {
            after_render(&shared);
            std::thread::sleep(Duration::from_millis(15));
        }
        assert_eq!(renders.load(Ordering::Acquire), 0, "libmpv не сообщал о кадре - render не вызывается");
        flag.store(true, Ordering::Release);
        shared.pacer.mpv_wake();
        after_render(&shared);
        assert!(wait_for(|| renders.load(Ordering::Acquire) >= 1));
        stop.store(true, Ordering::Release);
        shared.pacer.close();
        h.join().unwrap();
    }

    #[test]
    fn a_good_frame_resets_the_failure_streak() {
        let shared = PlaneShared::new(parent());
        shared.set_rect(Rect { x: 0, y: 0, w: 64, h: 64 }, 1.0);
        let mut script: std::collections::VecDeque<_> = (0..SINK_FAILURE_LIMIT - 1).map(|_| sink_err()).collect();
        script.push_back(Ok(PlaneFrame::Presented));
        script.extend((0..SINK_FAILURE_LIMIT - 1).map(|_| sink_err()));
        let calls = Arc::new(AtomicUsize::new(0));
        let total = script.len();
        let stop = Arc::new(AtomicBool::new(false));
        let (sh, st, c) = (shared.clone(), stop.clone(), calls.clone());
        let h = std::thread::spawn(move || run(Box::new(Scripted { script, calls: c }), sh, st, |_| {}));
        assert!(wait_for_long(|| {
            shared.pacer.mpv_wake();
            after_render(&shared);
            calls.load(Ordering::Acquire) >= total
        }));
        assert!(shared.failure().is_none(), "две серии по LIMIT-1 сбоев, разделённые удачным кадром, — не отказ");
        stop.store(true, Ordering::Release);
        shared.pacer.close();
        h.join().unwrap();
    }

    fn wait_for_long(mut f: impl FnMut() -> bool) -> bool {
        for _ in 0..1000 {
            if f() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(3));
        }
        false
    }

    /// Рендерер, который запоминает, с какого поколения воспроизведения его вызвали.
    fn spawn_mock(shared: &Arc<PlaneShared>, flag: &Arc<AtomicBool>) -> (Arc<AtomicUsize>, Arc<AtomicBool>, std::thread::JoinHandle<()>) {
        let renders = Arc::new(AtomicUsize::new(0));
        let mock = Mock { renders: renders.clone(), swaps: Arc::new(AtomicUsize::new(0)), frame_flag: flag.clone() };
        let stop = Arc::new(AtomicBool::new(false));
        let (sh, st) = (shared.clone(), stop.clone());
        let h = std::thread::spawn(move || run(Box::new(mock), sh, st, |_| {}));
        (renders, stop, h)
    }

    #[test]
    fn reopening_a_file_waits_for_the_first_frame_of_the_new_playback() {
        // Регрессия: `frame_seen` устанавливался один раз и оставался истинным до конца потока отрисовки, поэтому после
        // повторного открытия (новая серия, смена качества) принудительный проход рисовал кадр ещё до первого кадра нового файла.
        let shared = PlaneShared::new(NativeParent::AppKit);
        shared.set_rect(Rect { x: 0, y: 0, w: 640, h: 360 }, 1.0);
        let flag = Arc::new(AtomicBool::new(true)); // первый кадр первой серии
        let (renders, stop, h) = spawn_mock(&shared, &flag);
        after_render(&shared);
        assert!(wait_for(|| renders.load(Ordering::Acquire) == 1), "первая серия рисуется");

        // Открыта другая серия. Размер окна меняется (принудительный проход), кадра libmpv ещё нет.
        shared.begin_playback();
        shared.set_rect(Rect { x: 0, y: 0, w: 800, h: 450 }, 1.0);
        for _ in 0..3 {
            after_render(&shared);
            std::thread::sleep(Duration::from_millis(25));
        }
        assert_eq!(renders.load(Ordering::Acquire), 1, "до первого кадра новой серии рисовать нельзя");

        // Первый кадр новой серии — рисуем.
        flag.store(true, Ordering::Release);
        shared.pacer.mpv_wake();
        after_render(&shared);
        assert!(wait_for(|| renders.load(Ordering::Acquire) == 2), "кадр новой серии нарисован");

        // И новая серия снова может перерисовываться принудительно (размер) — кадр уже был.
        shared.set_rect(Rect { x: 0, y: 0, w: 1024, h: 576 }, 1.0);
        after_render(&shared);
        assert!(wait_for(|| renders.load(Ordering::Acquire) == 3));

        stop.store(true, Ordering::Release);
        shared.pacer.close();
        h.join().unwrap();
    }

    #[test]
    fn every_reopen_resets_the_frame_seen_state() {
        let shared = PlaneShared::new(NativeParent::AppKit);
        let before = shared.playback_generation();
        shared.begin_playback();
        shared.begin_playback();
        assert_eq!(shared.playback_generation(), before + 2);
    }

    /// Рендерер, у которого всегда нет свободного буфера.
    struct AlwaysSkipped(Arc<AtomicUsize>);

    impl PlaneRenderer for AlwaysSkipped {
        fn update(&self) -> u64 {
            RENDER_UPDATE_FRAME
        }
        fn render(&mut self, _w: u32, _h: u32) -> std::result::Result<PlaneFrame, RenderError> {
            self.0.fetch_add(1, Ordering::AcqRel);
            Ok(PlaneFrame::Skipped)
        }
        fn report_swap(&self) {}
    }

    #[test]
    fn buffers_that_never_free_up_switch_to_the_memory_fallback_instead_of_being_overwritten() {
        let shared = PlaneShared::new(parent());
        shared.set_rect(Rect { x: 0, y: 0, w: 64, h: 64 }, 1.0);
        let calls = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let (sh, st, c) = (shared.clone(), stop.clone(), calls.clone());
        let h = std::thread::spawn(move || run(Box::new(AlwaysSkipped(c)), sh, st, |_| {}));
        assert!(wait_for_long(|| {
            shared.pacer.mpv_wake();
            after_render(&shared);
            shared.failure().is_some()
        }));
        assert!(shared.failure().unwrap().contains("GPU"), "причина — нет подтверждения от GPU");
        assert_eq!(shared.serial(), 0, "ни один кадр при этом не опубликован");
        shared.pacer.close();
        h.join().unwrap();
    }
}
