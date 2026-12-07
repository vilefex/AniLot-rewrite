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
    /// Готовый буфер для `gpui::surface` (macOS). Содержимое — IOSurface, в котором GPU уже закончил запись.
    #[cfg(target_os = "macos")]
    PixelBuffer(macos::SharedPixelBuffer),
}

/// Приёмник кадров libmpv на GPU. Живёт в потоке отрисовки: контекст OpenGL привязан к нему.
pub trait GlSink: Send {
    fn proc_address(&self, name: &CStr) -> *mut c_void;
    /// Делает контекст текущим в вызывающем потоке.
    fn make_current(&mut self) -> Result<()>;
    /// Готовит цель размером `w × h` (создаёт/пересоздаёт буферы) и привязывает её.
    fn begin(&mut self, w: u32, h: u32) -> Result<SinkTarget>;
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
    fn render(&mut self, w: u32, h: u32) -> Result<PlaneFrame>;
    /// `mpv_render_context_report_swap`: кадр отдан на показ.
    fn report_swap(&self);
}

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

    /// Забирает последний опубликованный кадр (macOS: `CVPixelBuffer` для `gpui::surface`).
    #[cfg(target_os = "macos")]
    pub fn latest_pixel_buffer(&self) -> Option<core_video::pixel_buffer::CVPixelBuffer> {
        match self.latest.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            Some(PlaneFrame::PixelBuffer(b)) => Some(b.0.clone()),
            _ => None,
        }
    }

    fn publish(&self, frame: PlaneFrame) {
        *self.latest.lock().unwrap_or_else(|e| e.into_inner()) = Some(frame);
        self.serial.fetch_add(1, Ordering::AcqRel);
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
        let flags = renderer.update();
        let pending = shared.pacer.take_update();
        let rect = shared.rect();
        if rect.w == 0 || rect.h == 0 || !shared.visible() {
            continue;
        }
        if flags & RENDER_UPDATE_FRAME == 0 && !pending && !forced {
            shared.pacer.note_rendered(false);
            continue;
        }
        match renderer.render(rect.w, rect.h) {
            Ok(frame) => {
                shared.publish(frame);
                renderer.report_swap();
                shared.pacer.note_rendered(true);
            }
            // Кадра может ещё не быть (файл не открыт): сообщаем об ошибке один раз, чтобы не засорять журнал.
            Err(e) if !reported_error => {
                reported_error = true;
                eprintln!("anilot-player: кадр не нарисован: {e}");
            }
            Err(_) => {}
        }
    }
    shared.pacer.close();
}

/// Тик «после отрисовки» от интерфейса (удобная обёртка для хоста).
pub fn after_render(shared: &PlaneShared) {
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
        fn render(&mut self, _w: u32, _h: u32) -> Result<PlaneFrame> {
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
        let (renders, swaps, flag) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)), Arc::new(AtomicBool::new(false)));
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
}
