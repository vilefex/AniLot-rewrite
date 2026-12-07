//! Wayland: видео в `wl_subsurface` **под** окном GPUI.
//!
//! Окно GPUI (прозрачное в месте видео) остаётся родителем; наша подповерхность стоит ниже родителя
//! (`place_below`) и независима от его коммитов (`set_desync`). Кадры рисует libmpv через render API в окно EGL
//! (`wl_egl_window`) — буфер уходит композитору как есть, декодер VA-API/NVDEC отдаёт кадры EGL-текстурами без
//! копии в память: libmpv получает `wl_display` ([`NativeDisplay::Wayland`]) и импортирует `dmabuf` сам.
//!
//! Соединение с композитором — то же, что у GPUI (`wl_display*` из `raw-window-handle`, подключение «чужого»
//! дисплея), но со своей очередью событий: GPUI наших событий не видит, мы — его.
//!
//! Положение подповерхности — в логических координатах родителя. При дробном масштабе (1.25, 1.5) буфер
//! рисуется с целым `buffer_scale = ceil(scale)` и размером `логический × buffer_scale`, поэтому его логический
//! размер в точности совпадает с прямоугольником видео, а композитор лишь слегка уменьшает картинку.

use super::{GlSink, NativeDisplay, PlaneFrame, PlaneShared, SinkTarget};
use crate::error::{PlayerError, Result};
use crate::glversion::{self, Attempt};
use crate::surface::NativeParent;
use std::ffi::{c_char, c_int, c_uint, c_void, CStr};
use std::mem::ManuallyDrop;
use std::ptr::null_mut;
use std::sync::Arc;
use wayland_backend::client::{Backend, ObjectId};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{wl_compositor, wl_region, wl_registry, wl_subcompositor, wl_subsurface, wl_surface};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle};

fn err(msg: impl Into<String>) -> PlayerError {
    PlayerError::Mpv(format!("Wayland: {}", msg.into()))
}

/// Состояние очереди событий: ни один из наших объектов не требует реакции.
struct State;

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<wl_compositor::WlCompositor, ()> for State {
    fn event(_: &mut Self, _: &wl_compositor::WlCompositor, _: wl_compositor::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<wl_subcompositor::WlSubcompositor, ()> for State {
    fn event(_: &mut Self, _: &wl_subcompositor::WlSubcompositor, _: wl_subcompositor::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<wl_region::WlRegion, ()> for State {
    fn event(_: &mut Self, _: &wl_region::WlRegion, _: wl_region::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<wl_surface::WlSurface, ()> for State {
    fn event(_: &mut Self, _: &wl_surface::WlSurface, _: wl_surface::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<wl_subsurface::WlSubsurface, ()> for State {
    fn event(_: &mut Self, _: &wl_subsurface::WlSubsurface, _: wl_subsurface::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

type EglDisplay = *mut c_void;
type EglConfig = *mut c_void;
type EglSurface = *mut c_void;
type EglContext = *mut c_void;

const EGL_NONE: c_int = 0x3038;
const EGL_SURFACE_TYPE: c_int = 0x3033;
const EGL_WINDOW_BIT: c_int = 0x0004;
const EGL_RENDERABLE_TYPE: c_int = 0x3040;
const EGL_OPENGL_BIT: c_int = 0x0008;
const EGL_RED_SIZE: c_int = 0x3024;
const EGL_GREEN_SIZE: c_int = 0x3023;
const EGL_BLUE_SIZE: c_int = 0x3022;
const EGL_OPENGL_API: c_uint = 0x30A2;
const EGL_PLATFORM_WAYLAND_KHR: c_uint = 0x31D8;
const EGL_VERSION: c_int = 0x3054;
const EGL_EXTENSIONS: c_int = 0x3055;
const GL_VERSION: c_uint = 0x1F02;

/// `const char*` от EGL/GL → строка (`null` — пустая).
unsafe fn c_string(p: *const c_char) -> String {
    if p.is_null() {
        String::new()
    } else {
        CStr::from_ptr(p).to_string_lossy().into_owned()
    }
}

/// `glGetString(GL_VERSION)` текущего контекста.
unsafe fn gl_version_string(get_proc: unsafe extern "C" fn(*const c_char) -> *mut c_void) -> std::result::Result<String, String> {
    let p = get_proc(c"glGetString".as_ptr());
    if p.is_null() {
        return Err("нет glGetString".into());
    }
    let f: unsafe extern "C" fn(c_uint) -> *const u8 = std::mem::transmute(p);
    let s = c_string(f(GL_VERSION) as *const c_char);
    if s.is_empty() {
        Err("glGetString(GL_VERSION) вернул пустую строку".into())
    } else {
        Ok(s)
    }
}

struct Egl {
    _egl: libloading::Library,
    _wl_egl: libloading::Library,
    display: EglDisplay,
    context: EglContext,
    surface: EglSurface,
    window: *mut c_void,
    /// Версия OpenGL, которую реально дал драйвер (проверена на соответствие `glversion::MIN_GL`).
    #[allow(dead_code)]
    version: glversion::GlVersion,
    get_proc: unsafe extern "C" fn(*const c_char) -> *mut c_void,
    make_current: unsafe extern "C" fn(EglDisplay, EglSurface, EglSurface, EglContext) -> c_uint,
    swap: unsafe extern "C" fn(EglDisplay, EglSurface) -> c_uint,
    destroy_context: unsafe extern "C" fn(EglDisplay, EglContext) -> c_uint,
    destroy_surface: unsafe extern "C" fn(EglDisplay, EglSurface) -> c_uint,
    window_resize: unsafe extern "C" fn(*mut c_void, c_int, c_int, c_int, c_int),
    window_destroy: unsafe extern "C" fn(*mut c_void),
}

pub struct WaylandSink {
    shared: Arc<PlaneShared>,
    conn: Connection,
    queue: EventQueue<State>,
    parent: wl_surface::WlSurface,
    child: wl_surface::WlSurface,
    sub: wl_subsurface::WlSubsurface,
    /// `ManuallyDrop`: порядок освобождения задаёт `Drop for WaylandSink` (сначала GL/EGL, потом объекты Wayland).
    egl: ManuallyDrop<Egl>,
    /// Размер буфера (пиксели), масштаб буфера и положение в логических координатах — для сравнения с новыми.
    buf: (u32, u32),
    buffer_scale: i32,
    pos: (i32, i32),
}

// Приёмник создаётся в потоке отрисовки и в нём же используется; `Send` нужен, чтобы владеть им внутри рендерера.
unsafe impl Send for WaylandSink {}

impl WaylandSink {
    pub fn new(shared: Arc<PlaneShared>) -> Result<WaylandSink> {
        let NativeParent::Wayland { display, surface } = shared.parent() else {
            return Err(err("родитель не Wayland"));
        };
        if display == 0 || surface == 0 {
            return Err(err("нет wl_display / wl_surface окна"));
        }
        // 1. То же соединение, что у GPUI, со своей очередью событий.
        let backend = unsafe { Backend::from_foreign_display(display as *mut _) };
        let conn = Connection::from_backend(backend);
        let parent_id = unsafe { ObjectId::from_ptr(wl_surface::WlSurface::interface(), surface as *mut _) }
            .map_err(|e| err(format!("wl_surface окна: {e}")))?;
        let parent = <wl_surface::WlSurface as Proxy>::from_id(&conn, parent_id).map_err(|e| err(e.to_string()))?;

        // 2. Глобальные объекты и подповерхность под родителем.
        let (globals, queue) = registry_queue_init::<State>(&conn).map_err(|e| err(e.to_string()))?;
        let qh = queue.handle();
        let compositor: wl_compositor::WlCompositor = globals.bind(&qh, 1..=4, ()).map_err(|e| err(format!("wl_compositor: {e}")))?;
        let subcompositor: wl_subcompositor::WlSubcompositor =
            globals.bind(&qh, 1..=1, ()).map_err(|e| err(format!("wl_subcompositor: {e}")))?;
        let child = compositor.create_surface(&qh, ());
        let sub = subcompositor.get_subsurface(&child, &parent, &qh, ());
        sub.set_desync();
        sub.place_below(&parent);
        // Видео не принимает ввод: события мыши и клавиатуры достаются окну GPUI.
        let empty = compositor.create_region(&qh, ());
        child.set_input_region(Some(&empty));
        empty.destroy();
        let r = shared.rect();
        let scale = shared.scale().max(1.0);
        let bs = scale.ceil() as i32;
        child.set_buffer_scale(bs);
        let pos = ((r.x as f32 / scale).round() as i32, (r.y as f32 / scale).round() as i32);
        sub.set_position(pos.0, pos.1);

        // 3. EGL на `wl_egl_window` подповерхности.
        let (w, h) = buffer_size(r.w, r.h, scale, bs);
        let egl = match unsafe { Egl::new(display, &child, w, h) } {
            Ok(e) => e,
            Err(e) => {
                // Подповерхность уже создана на сервере: без явного `destroy` она осталась бы жить до конца соединения.
                sub.destroy();
                child.destroy();
                let _ = conn.flush();
                return Err(e);
            }
        };
        let _ = conn.flush();
        Ok(WaylandSink { shared, conn, queue, parent, child, sub, egl: ManuallyDrop::new(egl), buf: (w, h), buffer_scale: bs, pos })
    }
}

/// Размер буфера: логический размер видео × целый масштаб буфера.
fn buffer_size(w_phys: u32, h_phys: u32, scale: f32, bs: i32) -> (u32, u32) {
    let k = bs as f32 / scale;
    (((w_phys as f32 * k).round() as u32).max(1), ((h_phys as f32 * k).round() as u32).max(1))
}

impl Egl {
    unsafe fn new(wl_display: usize, child: &wl_surface::WlSurface, w: u32, h: u32) -> Result<Egl> {
        let egl = libloading::Library::new("libEGL.so.1")
            .or_else(|_| libloading::Library::new("libEGL.so"))
            .map_err(|e| err(format!("не найдена libEGL: {e}")))?;
        let wl_egl = libloading::Library::new("libwayland-egl.so.1")
            .or_else(|_| libloading::Library::new("libwayland-egl.so"))
            .map_err(|e| err(format!("не найдена libwayland-egl: {e}")))?;
        macro_rules! sym {
            ($lib:expr, $name:literal, $ty:ty) => {
                *$lib.get::<$ty>(concat!($name, "\0").as_bytes()).map_err(|e| err(format!("{}: {e}", $name)))?
            };
        }
        let get_proc: unsafe extern "C" fn(*const c_char) -> *mut c_void = sym!(egl, "eglGetProcAddress", unsafe extern "C" fn(*const c_char) -> *mut c_void);
        let initialize: unsafe extern "C" fn(EglDisplay, *mut c_int, *mut c_int) -> c_uint =
            sym!(egl, "eglInitialize", unsafe extern "C" fn(EglDisplay, *mut c_int, *mut c_int) -> c_uint);
        let bind_api: unsafe extern "C" fn(c_uint) -> c_uint = sym!(egl, "eglBindAPI", unsafe extern "C" fn(c_uint) -> c_uint);
        let choose_config: unsafe extern "C" fn(EglDisplay, *const c_int, *mut EglConfig, c_int, *mut c_int) -> c_uint =
            sym!(egl, "eglChooseConfig", unsafe extern "C" fn(EglDisplay, *const c_int, *mut EglConfig, c_int, *mut c_int) -> c_uint);
        let create_window_surface: unsafe extern "C" fn(EglDisplay, EglConfig, *mut c_void, *const c_int) -> EglSurface =
            sym!(egl, "eglCreateWindowSurface", unsafe extern "C" fn(EglDisplay, EglConfig, *mut c_void, *const c_int) -> EglSurface);
        let create_context: unsafe extern "C" fn(EglDisplay, EglConfig, EglContext, *const c_int) -> EglContext =
            sym!(egl, "eglCreateContext", unsafe extern "C" fn(EglDisplay, EglConfig, EglContext, *const c_int) -> EglContext);
        let make_current: unsafe extern "C" fn(EglDisplay, EglSurface, EglSurface, EglContext) -> c_uint =
            sym!(egl, "eglMakeCurrent", unsafe extern "C" fn(EglDisplay, EglSurface, EglSurface, EglContext) -> c_uint);
        let swap: unsafe extern "C" fn(EglDisplay, EglSurface) -> c_uint =
            sym!(egl, "eglSwapBuffers", unsafe extern "C" fn(EglDisplay, EglSurface) -> c_uint);
        let swap_interval: unsafe extern "C" fn(EglDisplay, c_int) -> c_uint =
            sym!(egl, "eglSwapInterval", unsafe extern "C" fn(EglDisplay, c_int) -> c_uint);
        let destroy_context: unsafe extern "C" fn(EglDisplay, EglContext) -> c_uint =
            sym!(egl, "eglDestroyContext", unsafe extern "C" fn(EglDisplay, EglContext) -> c_uint);
        let destroy_surface: unsafe extern "C" fn(EglDisplay, EglSurface) -> c_uint =
            sym!(egl, "eglDestroySurface", unsafe extern "C" fn(EglDisplay, EglSurface) -> c_uint);
        let get_error: unsafe extern "C" fn() -> c_int = sym!(egl, "eglGetError", unsafe extern "C" fn() -> c_int);
        let query_string: unsafe extern "C" fn(EglDisplay, c_int) -> *const c_char =
            sym!(egl, "eglQueryString", unsafe extern "C" fn(EglDisplay, c_int) -> *const c_char);
        let window_create: unsafe extern "C" fn(*mut c_void, c_int, c_int) -> *mut c_void =
            sym!(wl_egl, "wl_egl_window_create", unsafe extern "C" fn(*mut c_void, c_int, c_int) -> *mut c_void);
        let window_resize: unsafe extern "C" fn(*mut c_void, c_int, c_int, c_int, c_int) =
            sym!(wl_egl, "wl_egl_window_resize", unsafe extern "C" fn(*mut c_void, c_int, c_int, c_int, c_int));
        let window_destroy: unsafe extern "C" fn(*mut c_void) = sym!(wl_egl, "wl_egl_window_destroy", unsafe extern "C" fn(*mut c_void));

        // Дисплей EGL на wl_display.
        let p = get_proc(c"eglGetPlatformDisplayEXT".as_ptr());
        if p.is_null() {
            return Err(err("нет eglGetPlatformDisplayEXT (EGL_EXT_platform_wayland)"));
        }
        let get_platform_display: unsafe extern "C" fn(c_uint, *mut c_void, *const c_int) -> EglDisplay = std::mem::transmute(p);
        let display = get_platform_display(EGL_PLATFORM_WAYLAND_KHR, wl_display as *mut c_void, std::ptr::null());
        let (mut major, mut minor) = (0, 0);
        if display.is_null() || initialize(display, &mut major, &mut minor) == 0 {
            return Err(err("eglInitialize не удался"));
        }
        if bind_api(EGL_OPENGL_API) == 0 {
            return Err(err("eglBindAPI(OpenGL) не удался — доступен только OpenGL ES"));
        }
        let attrs = [
            EGL_SURFACE_TYPE, EGL_WINDOW_BIT, EGL_RENDERABLE_TYPE, EGL_OPENGL_BIT, EGL_RED_SIZE, 8, EGL_GREEN_SIZE, 8, EGL_BLUE_SIZE, 8,
            EGL_NONE,
        ];
        let mut config: EglConfig = null_mut();
        let mut n: c_int = 0;
        if choose_config(display, attrs.as_ptr(), &mut config, 1, &mut n) == 0 || n < 1 {
            return Err(err("нет подходящей конфигурации EGL"));
        }
        let surface_ptr = child.id().as_ptr() as *mut c_void;
        let window = window_create(surface_ptr, w as c_int, h as c_int);
        if window.is_null() {
            return Err(err("wl_egl_window_create не удался"));
        }
        let surface = create_window_surface(display, config, window, std::ptr::null());
        if surface.is_null() {
            window_destroy(window);
            return Err(err("eglCreateWindowSurface не удался"));
        }
        // Контекст: версия запрашивается явно (core 4.6 → 4.3 → 3.3, затем compatibility), а настоящая версия проверяется
        // через `glGetString(GL_VERSION)`: libmpv нужен настольный OpenGL не ниже `glversion::MIN_GL`.
        let egl_ext = c_string(query_string(display, EGL_EXTENSIONS));
        let egl_ver = glversion::parse_egl_version(&c_string(query_string(display, EGL_VERSION)));
        let attempts = glversion::plan(glversion::can_request_version(egl_ver, &egl_ext));
        let mut tried: Vec<String> = Vec::new();
        let mut found: Option<(EglContext, glversion::GlVersion)> = None;
        for attempt in attempts {
            let context = match attempt {
                Attempt::Versioned(major, minor, profile) => {
                    let at = glversion::context_attribs(major, minor, profile);
                    create_context(display, config, null_mut(), at.as_ptr())
                }
                Attempt::DriverDefault => {
                    let none = [EGL_NONE];
                    create_context(display, config, null_mut(), none.as_ptr())
                }
            };
            if context.is_null() {
                tried.push(format!("{}: eglCreateContext 0x{:X}", attempt.describe(), get_error()));
                continue;
            }
            if make_current(display, surface, surface, context) == 0 {
                tried.push(format!("{}: eglMakeCurrent 0x{:X}", attempt.describe(), get_error()));
                destroy_context(display, context);
                continue;
            }
            match gl_version_string(get_proc).and_then(|s| glversion::check(&s).map_err(|e| format!("{e} («{s}»)"))) {
                Ok(v) => {
                    found = Some((context, v));
                    break;
                }
                Err(e) => {
                    tried.push(format!("{}: {e}", attempt.describe()));
                    make_current(display, null_mut(), null_mut(), null_mut());
                    destroy_context(display, context);
                }
            }
        }
        let Some((context, version)) = found else {
            // Порядок: поверхность EGL, затем `wl_egl_window`; контекста уже нет.
            destroy_surface(display, surface);
            window_destroy(window);
            return Err(err(format!(
                "не удалось получить контекст OpenGL {}.{}+ ({})",
                glversion::MIN_GL.0,
                glversion::MIN_GL.1,
                tried.join("; ")
            )));
        };
        // Показ не привязываем к кадровым колбэкам композитора: свёрнутое окно не должно подвешивать поток
        // отрисовки (Wayland не рвёт кадр — композитор берёт последний буфер целиком).
        swap_interval(display, 0);
        Ok(Egl {
            _egl: egl,
            _wl_egl: wl_egl,
            display,
            context,
            surface,
            window,
            version,
            get_proc,
            make_current,
            swap,
            destroy_context,
            destroy_surface,
            window_resize,
            window_destroy,
        })
    }
}

/// Порядок освобождения: контекст → поверхность EGL → `wl_egl_window`. `eglTerminate` не вызываем: дисплей EGL общий
/// для процесса (им пользуются libmpv и GPUI), его завершение сломало бы остальных.
impl Drop for Egl {
    fn drop(&mut self) {
        unsafe {
            (self.make_current)(self.display, null_mut(), null_mut(), null_mut());
            (self.destroy_context)(self.display, self.context);
            (self.destroy_surface)(self.display, self.surface);
            (self.window_destroy)(self.window);
        }
    }
}

impl GlSink for WaylandSink {
    fn proc_address(&self, name: &CStr) -> *mut c_void {
        unsafe { (self.egl.get_proc)(name.as_ptr()) }
    }

    fn make_current(&mut self) -> Result<()> {
        let ok = unsafe { (self.egl.make_current)(self.egl.display, self.egl.surface, self.egl.surface, self.egl.context) };
        if ok == 0 {
            return Err(err("eglMakeCurrent не удался"));
        }
        Ok(())
    }

    fn begin(&mut self, w: u32, h: u32) -> Result<Option<SinkTarget>> {
        // События нашей очереди (enter/leave подповерхности) не нужны, но и копиться не должны.
        let _ = self.queue.dispatch_pending(&mut State);

        let r = self.shared.rect();
        let scale = self.shared.scale().max(1.0);
        let bs = scale.ceil() as i32;
        let (bw, bh) = buffer_size(w.min(r.w.max(1)), h.min(r.h.max(1)), scale, bs);
        if bs != self.buffer_scale {
            self.child.set_buffer_scale(bs);
            self.buffer_scale = bs;
        }
        if (bw, bh) != self.buf {
            unsafe { (self.egl.window_resize)(self.egl.window, bw as c_int, bh as c_int, 0, 0) };
            self.buf = (bw, bh);
        }
        let pos = ((r.x as f32 / scale).round() as i32, (r.y as f32 / scale).round() as i32);
        if pos != self.pos {
            self.sub.set_position(pos.0, pos.1);
            self.pos = pos;
            // Новое положение вступает в силу вместе со следующим коммитом родителя — его делает GPUI при перерисовке.
        }
        // Родитель нужен только для `place_below`; держим ссылку, чтобы прокси жил, пока жива подповерхность.
        let _ = &self.parent;
        Ok(Some(SinkTarget { fbo: 0, w: bw, h: bh, flip_y: true, internal_format: 0 }))
    }

    fn end(&mut self) -> Result<PlaneFrame> {
        let ok = unsafe { (self.egl.swap)(self.egl.display, self.egl.surface) };
        let _ = self.conn.flush();
        if ok == 0 {
            return Err(err("eglSwapBuffers не удался"));
        }
        Ok(PlaneFrame::Presented)
    }

    fn native_display(&self) -> NativeDisplay {
        match self.shared.parent() {
            NativeParent::Wayland { display, .. } => NativeDisplay::Wayland(display),
            _ => NativeDisplay::None,
        }
    }
}

impl Drop for WaylandSink {
    fn drop(&mut self) {
        // Порядок важен. Поля структуры освобождаются ПОСЛЕ тела `drop`, поэтому «сначала EGL» нельзя оставить на
        // автоматическое освобождение полей — иначе `wl_subsurface` и `wl_surface` уничтожались бы раньше, а
        // `eglDestroySurface` / `wl_egl_window_destroy` работали бы с уже мёртвой поверхностью.
        // 1. EGL-контекст, EGL-поверхность и `wl_egl_window` (см. `Drop for Egl`).
        // SAFETY: `egl` не используется после этой строки и больше нигде не освобождается.
        unsafe { ManuallyDrop::drop(&mut self.egl) };
        // 2. Объекты Wayland: подповерхность, затем её `wl_surface`.
        self.sub.destroy();
        self.child.destroy();
        let _ = self.conn.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::buffer_size;

    #[test]
    fn integer_scale_is_physical_size() {
        assert_eq!(buffer_size(1920, 1080, 2.0, 2), (1920, 1080));
        assert_eq!(buffer_size(640, 360, 1.0, 1), (640, 360));
    }

    #[test]
    fn fractional_scale_keeps_logical_size() {
        // 1.5 → buffer_scale 2: логический размер 1280×720 → буфер 2560×1440.
        assert_eq!(buffer_size(1920, 1080, 1.5, 2), (2560, 1440));
        // 1.25 → 2: 1000/1.25 = 800 логических → 1600.
        assert_eq!(buffer_size(1000, 500, 1.25, 2), (1600, 800));
        assert_eq!(buffer_size(0, 0, 1.0, 1), (1, 1));
    }
}
