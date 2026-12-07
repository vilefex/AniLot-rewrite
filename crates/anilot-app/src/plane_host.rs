//! Видео без копий через CPU в окне GPUI: связка интерфейса с `anilot_player::plane`.
//!
//! * **Windows / X11** — под окном приложения создаётся нативная поверхность, mpv рисует в неё сам
//!   (D3D11VA → D3D11, VA-API/NVDEC → EGL);
//! * **Wayland** — `wl_subsurface` под окном, кадры рисует render API mpv;
//! * **macOS** — кадры идут в сцену GPUI как `gpui::surface(CVPixelBuffer)`.
//!
//! На первых трёх окно приложения **прозрачно в месте видео** ([`hole_active`]): оболочка не закрашивает
//! область видео фоном, а элементы управления лежат над ней. Ритм кадров на macOS задаёт GPUI: тик «после
//! отрисовки» (`Window::on_next_frame` — «сразу после того, как текущий кадр отрисован») запускает ровно один
//! проход рендера mpv и `report_swap`; частота дисплея выводится из интервалов между тиками.
//!
//! Переменная окружения `ANILOT_SOFTWARE_VIDEO=1` отключает всё это и возвращает прежний путь через память.

use anilot_player::pacing::PaceMode;
use anilot_player::plane::{self, PlaneKind, PlaneShared};
use anilot_player::surface::{self, NativeParent, Rect, VideoSurface};
use anilot_player::InitOptions;
use gpui::{Bounds, Pixels, Window};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

static PARENT: Mutex<Option<NativeParent>> = Mutex::new(None);
static HOLE: AtomicBool = AtomicBool::new(false);

/// Запоминает родительское окно (вызывается из `render`, где есть `&Window`).
pub fn remember(window: &Window) {
    let mut p = PARENT.lock().unwrap_or_else(|e| e.into_inner());
    if p.is_none() {
        *p = native_parent(window);
    }
}

pub fn native_parent(window: &Window) -> Option<NativeParent> {
    let wh = HasWindowHandle::window_handle(window).ok()?.as_raw();
    let dh = HasDisplayHandle::display_handle(window).ok()?.as_raw();
    match (wh, dh) {
        (RawWindowHandle::Win32(h), _) => Some(NativeParent::Win32(h.hwnd.get())),
        (RawWindowHandle::Xlib(h), _) => Some(NativeParent::X11(h.window as u64)),
        (RawWindowHandle::Xcb(h), _) => Some(NativeParent::X11(h.window.get() as u64)),
        (RawWindowHandle::Wayland(w), RawDisplayHandle::Wayland(d)) => {
            Some(NativeParent::Wayland { display: d.display.as_ptr() as usize, surface: w.surface.as_ptr() as usize })
        }
        (RawWindowHandle::AppKit(_), _) => Some(NativeParent::AppKit),
        _ => None,
    }
}

/// Нужна ли прозрачность окна (все платформы, кроме macOS, где видео — часть сцены GPUI).
pub fn wants_transparent_window() -> bool {
    !cfg!(target_os = "macos") && !cfg!(any(target_os = "android", target_os = "ios")) && std::env::var_os("ANILOT_SOFTWARE_VIDEO").is_none()
}

/// Видеоплоскость сейчас активна и требует «дыры» в интерфейсе (оболочка не должна закрашивать область видео).
pub fn hole_active() -> bool {
    HOLE.load(Ordering::Acquire)
}

/// Состояние плоскости на стороне интерфейса.
pub struct PlaneUi {
    pub shared: Option<Arc<PlaneShared>>,
    surface: Option<Box<dyn VideoSurface>>,
    idle: u32,
    last_serial: u64,
    hole: bool,
}

impl Drop for PlaneUi {
    fn drop(&mut self) {
        if self.hole {
            HOLE.store(false, Ordering::Release);
        }
    }
}

/// Параметры инициализации плеера и состояние интерфейса. `None` — плоскость недоступна, используется путь через память.
pub fn prepare(init: &mut InitOptions) -> Option<PlaneUi> {
    if std::env::var_os("ANILOT_SOFTWARE_VIDEO").is_some() {
        return None;
    }
    let parent = (*PARENT.lock().unwrap_or_else(|e| e.into_inner()))?;
    match plane::kind_for(&parent) {
        PlaneKind::Underlay => {
            let surface = surface::create(parent, Rect { x: 0, y: 0, w: 2, h: 2 }).ok()?;
            init.wid = Some(surface.wid());
            init.software_video = false;
            init.gpu_video = false;
            HOLE.store(true, Ordering::Release);
            Some(PlaneUi { shared: None, surface: Some(surface), idle: 0, last_serial: 0, hole: true })
        }
        PlaneKind::Sink => {
            let shared = PlaneShared::new(parent);
            init.plane = Some(shared.clone());
            init.software_video = false;
            init.gpu_video = false;
            let hole = !matches!(parent, NativeParent::AppKit);
            if hole {
                HOLE.store(true, Ordering::Release);
            }
            Some(PlaneUi { shared: Some(shared), surface: None, idle: 0, last_serial: 0, hole })
        }
    }
}

impl PlaneUi {
    /// Прямоугольник видео в физических пикселях клиентской области окна. Вызывается при каждой раскладке.
    pub fn layout(&mut self, bounds: Bounds<Pixels>, window: &Window) {
        let s = window.scale_factor();
        let px_i = |p: Pixels| (f32::from(p) * s).round() as i32;
        let rect = Rect {
            x: px_i(bounds.origin.x),
            y: px_i(bounds.origin.y),
            w: px_i(bounds.size.width).max(1) as u32,
            h: px_i(bounds.size.height).max(1) as u32,
        };
        if let Some(surface) = &mut self.surface {
            surface.resize(rect); // заодно возвращает окно видео под окно приложения
        }
        if let Some(shared) = &self.shared {
            shared.set_rect(rect, s);
        }
    }

    /// Рисование видео в сцене GPUI и тик «после отрисовки».
    pub fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window) {
        let Some(shared) = self.shared.clone() else { return };
        #[cfg(target_os = "macos")]
        if let Some(buffer) = shared.latest_pixel_buffer() {
            window.paint_surface(bounds, buffer);
        }
        #[cfg(not(target_os = "macos"))]
        let _ = bounds;
        if shared.pacer.mode() != PaceMode::Host {
            return;
        }
        // «После отрисовки»: колбэк выполняется сразу после того, как GPUI закончил этот кадр, — ровно один проход
        // рендера mpv на кадр дисплея. Пока кадры идут, держим цепочку; на паузе она засыпает (см. `wake_if_pending`).
        let tick = shared.clone();
        window.on_next_frame(move |_, _| plane::after_render(&tick));
        let serial = shared.serial();
        if serial != self.last_serial {
            self.last_serial = serial;
            self.idle = 0;
        } else {
            self.idle += 1;
        }
        if self.idle < 6 {
            window.request_animation_frame();
        }
    }

    /// Нужна ли перерисовка окна, чтобы запустить цепочку тиков (новый кадр появился, а окно «спит»).
    pub fn wake_if_pending(&self) -> bool {
        self.shared.as_ref().is_some_and(|s| s.pacer.mode() == PaceMode::Host && s.pacer.has_update())
    }

    pub fn set_visible(&mut self, visible: bool) {
        if let Some(s) = &mut self.surface {
            s.set_visible(visible);
        }
        if let Some(sh) = &self.shared {
            sh.set_visible(visible);
        }
    }
}
