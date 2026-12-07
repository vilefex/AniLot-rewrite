//! Привязка к официальному C API libmpv (`mpv/client.h`, клиентский API 2.x).
//!
//! * `dynamic` (по умолчанию): библиотека загружается в рантайме и ищется **сначала рядом с
//!   приложением** (каталог exe, `lib/`, `../lib`, `../Frameworks`), затем в системных путях.
//! * `static-link`: символы `mpv_*` разрешает линкер (iOS).
//!
//! Все вызовы проходят через `RwLock<Option<handle>>`: после `shutdown` дескриптор исчезает,
//! и поздний вызов вернёт [`PlayerError::Closed`], а не обратится к освобождённой памяти.

use crate::backend::{EndReason, MpvBackend, PropKind, PropValue, RawEvent, SwRenderer};
use crate::plane::{GlSink, NativeDisplay, PlaneFrame, PlaneRenderer, RenderError};
use crate::glctx::GlContext;
use crate::error::{PlayerError, Result};
use std::ffi::{c_char, c_double, c_int, c_void, CStr, CString};
use std::sync::{Arc, RwLock};

type Handle = *mut c_void;

const FORMAT_STRING: c_int = 1;
const FORMAT_FLAG: c_int = 3;
const FORMAT_INT64: c_int = 4;
const FORMAT_DOUBLE: c_int = 5;
const FORMAT_NODE: c_int = 6;
const FORMAT_NODE_ARRAY: c_int = 7;

/// `MPV_ERROR_PROPERTY_UNAVAILABLE` из `mpv/client.h`: свойство существует, но сейчас значения нет (например, нет видеовыхода).
const ERROR_PROPERTY_UNAVAILABLE: c_int = -10;

const EV_SHUTDOWN: c_int = 1;
const EV_LOG_MESSAGE: c_int = 2;
const EV_START_FILE: c_int = 6;
const EV_END_FILE: c_int = 7;
const EV_FILE_LOADED: c_int = 8;
const EV_VIDEO_RECONFIG: c_int = 17;
const EV_AUDIO_RECONFIG: c_int = 18;
const EV_SEEK: c_int = 20;
const EV_PLAYBACK_RESTART: c_int = 21;
const EV_PROPERTY_CHANGE: c_int = 22;

#[repr(C)]
struct MpvEvent {
    event_id: c_int,
    error: c_int,
    reply_userdata: u64,
    data: *mut c_void,
}

#[repr(C)]
struct EventProperty {
    name: *const c_char,
    format: c_int,
    data: *mut c_void,
}

#[repr(C)]
struct EventLog {
    prefix: *const c_char,
    level: *const c_char,
    text: *const c_char,
    log_level: c_int,
}

#[repr(C)]
struct EventEndFile {
    reason: c_int,
    error: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
union NodeValue {
    string: *mut c_char,
    flag: c_int,
    int64: i64,
    double: c_double,
    list: *mut NodeList,
    ptr: *mut c_void,
}

#[repr(C)]
struct Node {
    u: NodeValue,
    format: c_int,
}

#[repr(C)]
struct NodeList {
    num: c_int,
    values: *mut Node,
    keys: *mut *mut c_char,
}

#[repr(C)]
struct RenderParam {
    kind: c_int,
    data: *mut c_void,
}

const RENDER_PARAM_API_TYPE: c_int = 1;
const RENDER_PARAM_OPENGL_INIT_PARAMS: c_int = 2;
const RENDER_PARAM_OPENGL_FBO: c_int = 3;
const RENDER_PARAM_FLIP_Y: c_int = 4;
const RENDER_PARAM_X11_DISPLAY: c_int = 8;
const RENDER_PARAM_WL_DISPLAY: c_int = 9;
const RENDER_PARAM_ADVANCED_CONTROL: c_int = 10;
const RENDER_PARAM_BLOCK_FOR_TARGET_TIME: c_int = 12;
const RENDER_PARAM_SW_SIZE: c_int = 17;
const RENDER_PARAM_SW_FORMAT: c_int = 18;
const RENDER_PARAM_SW_STRIDE: c_int = 19;
const RENDER_PARAM_SW_POINTER: c_int = 20;

type RenderCtx = *mut c_void;
type UpdateCallback = unsafe extern "C" fn(*mut c_void);

/// Функции `mpv_render_context_*`. Копируются в рендерер: он живёт в своём потоке и не должен ссылаться на `LibMpv`.
#[derive(Clone, Copy)]
struct RenderFns {
    create: unsafe extern "C" fn(*mut RenderCtx, Handle, *mut RenderParam) -> c_int,
    set_update_callback: unsafe extern "C" fn(RenderCtx, Option<UpdateCallback>, *mut c_void),
    update: unsafe extern "C" fn(RenderCtx) -> u64,
    render: unsafe extern "C" fn(RenderCtx, *mut RenderParam) -> c_int,
    free: unsafe extern "C" fn(RenderCtx),
    report_swap: unsafe extern "C" fn(RenderCtx),
}

/// Таблица функций libmpv.
struct Api {
    create: unsafe extern "C" fn() -> Handle,
    initialize: unsafe extern "C" fn(Handle) -> c_int,
    terminate_destroy: unsafe extern "C" fn(Handle),
    set_option_string: unsafe extern "C" fn(Handle, *const c_char, *const c_char) -> c_int,
    set_option: unsafe extern "C" fn(Handle, *const c_char, c_int, *mut c_void) -> c_int,
    set_property_string: unsafe extern "C" fn(Handle, *const c_char, *const c_char) -> c_int,
    set_property: unsafe extern "C" fn(Handle, *const c_char, c_int, *mut c_void) -> c_int,
    get_property_string: unsafe extern "C" fn(Handle, *const c_char) -> *mut c_char,
    get_property: unsafe extern "C" fn(Handle, *const c_char, c_int, *mut c_void) -> c_int,
    free: unsafe extern "C" fn(*mut c_void),
    command: unsafe extern "C" fn(Handle, *const *const c_char) -> c_int,
    observe_property: unsafe extern "C" fn(Handle, u64, *const c_char, c_int) -> c_int,
    request_log_messages: unsafe extern "C" fn(Handle, *const c_char) -> c_int,
    wait_event: unsafe extern "C" fn(Handle, c_double) -> *mut MpvEvent,
    wakeup: unsafe extern "C" fn(Handle),
    error_string: unsafe extern "C" fn(c_int) -> *const c_char,
    /// Render API (`mpv/render.h`): программный видеовыход.
    render: RenderFns,
    /// Не выгружается никогда (`ManuallyDrop`): после `mpv_terminate_destroy` в процессе остаются потоки FFmpeg/аудио/GPU-драйвера
    /// и обработчики `atexit`, которые могут ещё выполнять код libmpv; `dlclose` в этот момент даёт неопределённое поведение.
    /// Повторная загрузка возвращает ту же отображённую копию, поэтому рост памяти не происходит.
    #[cfg(feature = "dynamic")]
    _lib: std::mem::ManuallyDrop<libloading::Library>,
}

// Указатели на функции и `Library` потокобезопасны; сам `mpv_handle` защищён RwLock в `LibMpv`.
unsafe impl Send for Api {}
unsafe impl Sync for Api {}

#[cfg(feature = "static-link")]
mod linked {
    use super::*;
    extern "C" {
        pub fn mpv_client_api_version() -> std::ffi::c_ulong;
        pub fn mpv_create() -> Handle;
        pub fn mpv_initialize(h: Handle) -> c_int;
        pub fn mpv_terminate_destroy(h: Handle);
        pub fn mpv_set_option_string(h: Handle, n: *const c_char, v: *const c_char) -> c_int;
        pub fn mpv_set_option(h: Handle, n: *const c_char, f: c_int, d: *mut c_void) -> c_int;
        pub fn mpv_set_property_string(h: Handle, n: *const c_char, v: *const c_char) -> c_int;
        pub fn mpv_set_property(h: Handle, n: *const c_char, f: c_int, d: *mut c_void) -> c_int;
        pub fn mpv_get_property_string(h: Handle, n: *const c_char) -> *mut c_char;
        pub fn mpv_get_property(h: Handle, n: *const c_char, f: c_int, d: *mut c_void) -> c_int;
        pub fn mpv_free(d: *mut c_void);
        pub fn mpv_command(h: Handle, a: *const *const c_char) -> c_int;
        pub fn mpv_observe_property(h: Handle, id: u64, n: *const c_char, f: c_int) -> c_int;
        pub fn mpv_request_log_messages(h: Handle, l: *const c_char) -> c_int;
        pub fn mpv_wait_event(h: Handle, t: c_double) -> *mut MpvEvent;
        pub fn mpv_wakeup(h: Handle);
        pub fn mpv_error_string(e: c_int) -> *const c_char;
        pub fn mpv_render_context_create(res: *mut RenderCtx, h: Handle, p: *mut RenderParam) -> c_int;
        pub fn mpv_render_context_set_update_callback(c: RenderCtx, cb: Option<UpdateCallback>, d: *mut c_void);
        pub fn mpv_render_context_update(c: RenderCtx) -> u64;
        pub fn mpv_render_context_render(c: RenderCtx, p: *mut RenderParam) -> c_int;
        pub fn mpv_render_context_free(c: RenderCtx);
        pub fn mpv_render_context_report_swap(c: RenderCtx);
    }
}

#[cfg(unix)]
fn force_numeric_c_locale() {
    // mpv требует LC_NUMERIC=C, иначе числа с запятой ломают разбор опций.
    #[cfg(any(target_vendor = "apple", target_os = "windows"))]
    const LC_NUMERIC: c_int = 4;
    #[cfg(not(any(target_vendor = "apple", target_os = "windows")))]
    const LC_NUMERIC: c_int = 1;
    extern "C" {
        fn setlocale(category: c_int, locale: *const c_char) -> *mut c_char;
    }
    unsafe {
        setlocale(LC_NUMERIC, c"C".as_ptr());
    }
}

#[cfg(not(unix))]
fn force_numeric_c_locale() {
    extern "C" {
        fn setlocale(category: c_int, locale: *const c_char) -> *mut c_char;
    }
    unsafe {
        setlocale(4, c"C".as_ptr());
    }
}

impl Api {
    #[cfg(feature = "static-link")]
    fn load() -> Result<Api> {
        use linked::*;
        check_version(unsafe { mpv_client_api_version() } as u64)?;
        Ok(Api {
            create: mpv_create,
            initialize: mpv_initialize,
            terminate_destroy: mpv_terminate_destroy,
            set_option_string: mpv_set_option_string,
            set_option: mpv_set_option,
            set_property_string: mpv_set_property_string,
            set_property: mpv_set_property,
            get_property_string: mpv_get_property_string,
            get_property: mpv_get_property,
            free: mpv_free,
            command: mpv_command,
            observe_property: mpv_observe_property,
            request_log_messages: mpv_request_log_messages,
            wait_event: mpv_wait_event,
            wakeup: mpv_wakeup,
            error_string: mpv_error_string,
            render: RenderFns {
                create: mpv_render_context_create,
                set_update_callback: mpv_render_context_set_update_callback,
                update: mpv_render_context_update,
                render: mpv_render_context_render,
                free: mpv_render_context_free,
                report_swap: mpv_render_context_report_swap,
            },
        })
    }

    #[cfg(all(feature = "dynamic", not(feature = "static-link")))]
    fn load() -> Result<Api> {
        let lib = open_library()?;
        macro_rules! sym {
            ($name:literal) => {
                // SAFETY: тип функции задан полем структуры и соответствует mpv/client.h.
                *unsafe { lib.get($name) }
                    .map_err(|e| PlayerError::IncompatibleLibrary(format!("нет символа {}: {e}", String::from_utf8_lossy(&$name[..$name.len() - 1]))))?
            };
        }
        let version: unsafe extern "C" fn() -> std::ffi::c_ulong =
            sym!(b"mpv_client_api_version\0");
        check_version(unsafe { version() } as u64)?;
        Ok(Api {
            create: sym!(b"mpv_create\0"),
            initialize: sym!(b"mpv_initialize\0"),
            terminate_destroy: sym!(b"mpv_terminate_destroy\0"),
            set_option_string: sym!(b"mpv_set_option_string\0"),
            set_option: sym!(b"mpv_set_option\0"),
            set_property_string: sym!(b"mpv_set_property_string\0"),
            set_property: sym!(b"mpv_set_property\0"),
            get_property_string: sym!(b"mpv_get_property_string\0"),
            get_property: sym!(b"mpv_get_property\0"),
            free: sym!(b"mpv_free\0"),
            command: sym!(b"mpv_command\0"),
            observe_property: sym!(b"mpv_observe_property\0"),
            request_log_messages: sym!(b"mpv_request_log_messages\0"),
            wait_event: sym!(b"mpv_wait_event\0"),
            wakeup: sym!(b"mpv_wakeup\0"),
            error_string: sym!(b"mpv_error_string\0"),
            render: RenderFns {
                create: sym!(b"mpv_render_context_create\0"),
                set_update_callback: sym!(b"mpv_render_context_set_update_callback\0"),
                update: sym!(b"mpv_render_context_update\0"),
                render: sym!(b"mpv_render_context_render\0"),
                free: sym!(b"mpv_render_context_free\0"),
                report_swap: sym!(b"mpv_render_context_report_swap\0"),
            },
            _lib: std::mem::ManuallyDrop::new(lib),
        })
    }

    #[cfg(not(any(feature = "dynamic", feature = "static-link")))]
    fn load() -> Result<Api> {
        Err(PlayerError::LibraryNotFound(
            "включите feature `dynamic` или `static-link`".into(),
        ))
    }
}

fn check_version(v: u64) -> Result<()> {
    // Старшие 16 бит — major; клиентский API 2.x стабилен для всех mpv 0.3x/0.4x.
    let major = v >> 16;
    if major != 2 {
        return Err(PlayerError::IncompatibleLibrary(format!(
            "клиентский API {}.{}, нужен 2.x",
            major,
            v & 0xffff
        )));
    }
    Ok(())
}

/// Имена библиотеки для текущей ОС.
pub fn library_names() -> &'static [&'static str] {
    if cfg!(target_os = "windows") {
        &["libmpv-2.dll", "mpv-2.dll", "libmpv.dll"]
    } else if cfg!(target_vendor = "apple") {
        &["libmpv.2.dylib", "libmpv.dylib"]
    } else if cfg!(target_os = "android") {
        &["libmpv.so"]
    } else {
        &["libmpv.so.2", "libmpv.so"]
    }
}

/// Каталоги, где ищется поставляемая вместе с приложением libmpv (в порядке приоритета).
pub fn search_dirs() -> Vec<std::path::PathBuf> {
    let mut dirs = Vec::new();
    if let Some(p) = std::env::var_os("ANILOT_LIBMPV_DIR") {
        dirs.push(p.into());
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            dirs.push(dir.to_path_buf());
            dirs.push(dir.join("lib"));
            dirs.push(dir.join("../lib"));
            dirs.push(dir.join("../Frameworks"));
            dirs.push(dir.join("../Resources/lib"));
        }
    }
    // macOS: libmpv из Homebrew (`brew install mpv`); `/opt/homebrew/lib` (Apple Silicon) загрузчик dyld сам не просматривает.
    #[cfg(target_vendor = "apple")]
    {
        dirs.push("/opt/homebrew/lib".into());
        dirs.push("/usr/local/lib".into());
    }
    dirs
}

#[cfg(all(feature = "dynamic", not(feature = "static-link")))]
fn open_library() -> Result<libloading::Library> {
    let mut tried = Vec::new();
    for dir in search_dirs() {
        for name in library_names() {
            let path = dir.join(name);
            if path.is_file() {
                match unsafe { libloading::Library::new(&path) } {
                    Ok(l) => return Ok(l),
                    Err(e) => tried.push(format!("{}: {e}", path.display())),
                }
            }
        }
    }
    // Запасной вариант — загрузчик ОС (RPATH, PATH, системные каталоги).
    for name in library_names() {
        match unsafe { libloading::Library::new(name) } {
            Ok(l) => return Ok(l),
            Err(e) => tried.push(format!("{name}: {e}")),
        }
    }
    Err(PlayerError::LibraryNotFound(tried.join("; ")))
}

struct Inner {
    handle: Handle,
}
unsafe impl Send for Inner {}
unsafe impl Sync for Inner {}

pub struct LibMpv {
    api: Api,
    inner: RwLock<Option<Inner>>,
}

fn cstr(s: &str) -> Result<CString> {
    CString::new(s).map_err(|_| PlayerError::InvalidArgument("строка содержит NUL".into()))
}

fn take_string(api: &Api, p: *mut c_char) -> Option<String> {
    if p.is_null() {
        return None;
    }
    let s = unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned();
    unsafe { (api.free)(p as *mut c_void) };
    Some(s)
}

fn borrowed(p: *const c_char) -> String {
    if p.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
    }
}

impl LibMpv {
    /// Загружает libmpv и создаёт (ещё не инициализированный) экземпляр.
    pub fn create() -> Result<LibMpv> {
        let api = Api::load()?;
        force_numeric_c_locale();
        let handle = unsafe { (api.create)() };
        if handle.is_null() {
            return Err(PlayerError::Mpv("mpv_create вернула NULL".into()));
        }
        Ok(LibMpv {
            api,
            inner: RwLock::new(Some(Inner { handle })),
        })
    }

    fn err_text(&self, code: c_int) -> String {
        borrowed(unsafe { (self.api.error_string)(code) })
    }

    fn check(&self, code: c_int) -> Result<()> {
        if code >= 0 {
            Ok(())
        } else {
            Err(PlayerError::Mpv(self.err_text(code)))
        }
    }

    fn with<R>(&self, f: impl FnOnce(Handle) -> Result<R>) -> Result<R> {
        let guard = self.inner.read().unwrap_or_else(|e| e.into_inner());
        match guard.as_ref() {
            Some(i) => f(i.handle),
            None => Err(PlayerError::Closed),
        }
    }
}

impl MpvBackend for LibMpv {
    fn set_option(&self, name: &str, value: &str) -> Result<()> {
        let (n, v) = (cstr(name)?, cstr(value)?);
        self.with(|h| {
            self.check(unsafe { (self.api.set_option_string)(h, n.as_ptr(), v.as_ptr()) })
        })
    }

    fn set_option_i64(&self, name: &str, value: i64) -> Result<()> {
        let n = cstr(name)?;
        let mut v = value;
        self.with(|h| {
            self.check(unsafe {
                (self.api.set_option)(
                    h,
                    n.as_ptr(),
                    FORMAT_INT64,
                    &mut v as *mut i64 as *mut c_void,
                )
            })
        })
    }

    fn initialize(&self) -> Result<()> {
        self.with(|h| self.check(unsafe { (self.api.initialize)(h) }))
    }

    fn set_property(&self, name: &str, value: &str) -> Result<()> {
        let (n, v) = (cstr(name)?, cstr(value)?);
        self.with(|h| {
            self.check(unsafe { (self.api.set_property_string)(h, n.as_ptr(), v.as_ptr()) })
        })
    }

    fn set_property_list(&self, name: &str, values: &[String]) -> Result<()> {
        let n = cstr(name)?;
        let strings: Vec<CString> = values.iter().map(|s| cstr(s)).collect::<Result<_>>()?;
        let mut nodes: Vec<Node> = strings
            .iter()
            .map(|s| Node {
                u: NodeValue {
                    string: s.as_ptr() as *mut c_char,
                },
                format: FORMAT_STRING,
            })
            .collect();
        let mut list = NodeList {
            num: nodes.len() as c_int,
            values: nodes.as_mut_ptr(),
            keys: std::ptr::null_mut(),
        };
        let mut root = Node {
            u: NodeValue { list: &mut list },
            format: FORMAT_NODE_ARRAY,
        };
        // `strings`, `nodes` и `list` живут до конца функции — mpv копирует данные внутри вызова.
        self.with(|h| {
            self.check(unsafe {
                (self.api.set_property)(
                    h,
                    n.as_ptr(),
                    FORMAT_NODE,
                    &mut root as *mut Node as *mut c_void,
                )
            })
        })
    }

    fn get_property(&self, name: &str) -> Result<Option<String>> {
        let n = cstr(name)?;
        self.with(|h| {
            Ok(take_string(&self.api, unsafe {
                (self.api.get_property_string)(h, n.as_ptr())
            }))
        })
    }

    fn get_property_strict(&self, name: &str) -> Result<Option<String>> {
        let n = cstr(name)?;
        self.with(|h| {
            let mut out: *mut c_char = std::ptr::null_mut();
            let code = unsafe {
                (self.api.get_property)(
                    h,
                    n.as_ptr(),
                    FORMAT_STRING,
                    &mut out as *mut *mut c_char as *mut c_void,
                )
            };
            if code == ERROR_PROPERTY_UNAVAILABLE {
                return Ok(None);
            }
            self.check(code)?;
            Ok(take_string(&self.api, out))
        })
    }

    fn command(&self, args: &[&str]) -> Result<()> {
        let owned: Vec<CString> = args.iter().map(|a| cstr(a)).collect::<Result<_>>()?;
        let mut ptrs: Vec<*const c_char> = owned.iter().map(|c| c.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        self.with(|h| self.check(unsafe { (self.api.command)(h, ptrs.as_ptr()) }))
    }

    fn create_sw_renderer(&self, wake: Arc<dyn Fn() + Send + Sync>) -> Result<Box<dyn SwRenderer>> {
        let fns = self.api.render;
        // Сигнал libmpv вызывается из его потоков: `Box<Arc<…>>` живёт, пока жив рендерер (освобождается в Drop после free контекста).
        let wake_ptr = Box::into_raw(Box::new(wake)) as *mut c_void;
        let release_wake = |p: *mut c_void| drop(unsafe { Box::from_raw(p as *mut Arc<dyn Fn() + Send + Sync>) });
        let mut ctx: RenderCtx = std::ptr::null_mut();
        let created = self.with(|h| {
            let api_type = c"sw";
            let mut params = [
                RenderParam { kind: RENDER_PARAM_API_TYPE, data: api_type.as_ptr() as *mut c_void },
                RenderParam { kind: 0, data: std::ptr::null_mut() },
            ];
            let code = unsafe { (fns.create)(&mut ctx, h, params.as_mut_ptr()) };
            self.check(code)
        });
        if let Err(e) = created {
            release_wake(wake_ptr);
            return Err(e);
        }
        unsafe { (fns.set_update_callback)(ctx, Some(on_render_update), wake_ptr) };
        Ok(Box::new(LibSwRenderer { fns, ctx, wake: wake_ptr }))
    }

    fn create_gl_renderer(&self, wake: Arc<dyn Fn() + Send + Sync>) -> Result<Box<dyn SwRenderer>> {
        // Контекст OpenGL привязывается к ЭТОМУ потоку (потоку отрисовки): `mpv_render_context_create/_render/_free`
        // обязаны вызываться с активным контекстом.
        let gl_ctx = Box::new(GlContext::new()?);
        let gl = GlFns::load(&gl_ctx)?;
        let (tex, fbo) = unsafe { gl.make_target(16, 16)? };
        let fns = self.api.render;
        let wake_ptr = Box::into_raw(Box::new(wake)) as *mut c_void;
        let release_wake = |p: *mut c_void| drop(unsafe { Box::from_raw(p as *mut Arc<dyn Fn() + Send + Sync>) });
        let mut ctx: RenderCtx = std::ptr::null_mut();
        let created = self.with(|h| {
            let api_type = c"opengl";
            let mut init = OpenGlInitParams {
                get_proc_address: gl_get_proc_address,
                ctx: &*gl_ctx as *const GlContext as *mut c_void,
            };
            let mut params = [
                RenderParam { kind: RENDER_PARAM_API_TYPE, data: api_type.as_ptr() as *mut c_void },
                RenderParam { kind: RENDER_PARAM_OPENGL_INIT_PARAMS, data: &mut init as *mut OpenGlInitParams as *mut c_void },
                RenderParam { kind: 0, data: std::ptr::null_mut() },
            ];
            let code = unsafe { (fns.create)(&mut ctx, h, params.as_mut_ptr()) };
            self.check(code)
        });
        if let Err(e) = created {
            unsafe { gl.delete_target(tex, fbo) };
            release_wake(wake_ptr);
            return Err(e);
        }
        unsafe { (fns.set_update_callback)(ctx, Some(on_render_update), wake_ptr) };
        Ok(Box::new(LibGlRenderer { fns, ctx, wake: wake_ptr, gl, tex, fbo, size: (16, 16), _gl_ctx: gl_ctx }))
    }

    fn create_plane_renderer(&self, mut sink: Box<dyn GlSink>, wake: Arc<dyn Fn() + Send + Sync>) -> Result<Box<dyn PlaneRenderer>> {
        // Контекст OpenGL приёмника привязывается к ЭТОМУ потоку: `mpv_render_context_create/_render/_free`
        // обязаны вызываться с активным контекстом.
        sink.make_current()?;
        let display = sink.native_display();
        let mut sink: Box<Box<dyn GlSink>> = Box::new(sink);
        let fns = self.api.render;
        let wake_ptr = Box::into_raw(Box::new(wake)) as *mut c_void;
        let release_wake = |p: *mut c_void| drop(unsafe { Box::from_raw(p as *mut Arc<dyn Fn() + Send + Sync>) });
        let mut ctx: RenderCtx = std::ptr::null_mut();
        let created = self.with(|h| {
            let api_type = c"opengl";
            let mut init = OpenGlInitParams {
                get_proc_address: sink_get_proc_address,
                ctx: &mut *sink as *mut Box<dyn GlSink> as *mut c_void,
            };
            let mut advanced: c_int = 1;
            let mut params = vec![
                RenderParam { kind: RENDER_PARAM_API_TYPE, data: api_type.as_ptr() as *mut c_void },
                RenderParam { kind: RENDER_PARAM_OPENGL_INIT_PARAMS, data: &mut init as *mut OpenGlInitParams as *mut c_void },
                // Рендер идёт по тактам интерфейса: libmpv сообщает о новом кадре, а не блокирует поток до «времени показа».
                RenderParam { kind: RENDER_PARAM_ADVANCED_CONTROL, data: &mut advanced as *mut c_int as *mut c_void },
            ];
            // Дисплей нужен libmpv для импорта кадров VA-API / NVDEC в EGL без копии через память.
            match display {
                NativeDisplay::X11(d) => params.push(RenderParam { kind: RENDER_PARAM_X11_DISPLAY, data: d as *mut c_void }),
                NativeDisplay::Wayland(d) => params.push(RenderParam { kind: RENDER_PARAM_WL_DISPLAY, data: d as *mut c_void }),
                NativeDisplay::None => {}
            }
            params.push(RenderParam { kind: 0, data: std::ptr::null_mut() });
            let code = unsafe { (fns.create)(&mut ctx, h, params.as_mut_ptr()) };
            self.check(code)
        });
        if let Err(e) = created {
            release_wake(wake_ptr);
            return Err(e);
        }
        unsafe { (fns.set_update_callback)(ctx, Some(on_render_update), wake_ptr) };
        Ok(Box::new(LibPlaneRenderer { fns, ctx, wake: wake_ptr, sink }))
    }

    fn observe(&self, id: u64, name: &str, kind: PropKind) -> Result<()> {
        let n = cstr(name)?;
        let format = match kind {
            PropKind::Flag => FORMAT_FLAG,
            PropKind::Int => FORMAT_INT64,
            PropKind::Double => FORMAT_DOUBLE,
            PropKind::Str => FORMAT_STRING,
        };
        self.with(|h| self.check(unsafe { (self.api.observe_property)(h, id, n.as_ptr(), format) }))
    }

    fn request_log_messages(&self, min_level: &str) -> Result<()> {
        let l = cstr(min_level)?;
        self.with(|h| self.check(unsafe { (self.api.request_log_messages)(h, l.as_ptr()) }))
    }

    fn wait_event(&self, timeout_secs: f64) -> RawEvent {
        let guard = self.inner.read().unwrap_or_else(|e| e.into_inner());
        let Some(inner) = guard.as_ref() else {
            return RawEvent::Shutdown;
        };
        let ev = unsafe { (self.api.wait_event)(inner.handle, timeout_secs) };
        if ev.is_null() {
            return RawEvent::None;
        }
        // Данные события действительны до следующего вызова wait_event — копируем сразу.
        let ev = unsafe { &*ev };
        match ev.event_id {
            EV_SHUTDOWN => RawEvent::Shutdown,
            EV_START_FILE => RawEvent::StartFile,
            EV_FILE_LOADED => RawEvent::FileLoaded,
            EV_VIDEO_RECONFIG => RawEvent::VideoReconfig,
            EV_AUDIO_RECONFIG => RawEvent::AudioReconfig,
            EV_SEEK => RawEvent::Seek,
            EV_PLAYBACK_RESTART => RawEvent::PlaybackRestart,
            EV_END_FILE if !ev.data.is_null() => {
                let e = unsafe { &*(ev.data as *const EventEndFile) };
                let reason = match e.reason {
                    0 => EndReason::Eof,
                    2 => EndReason::Stop,
                    3 => EndReason::Quit,
                    4 => EndReason::Error,
                    5 => EndReason::Redirect,
                    _ => EndReason::Other,
                };
                let error = (reason == EndReason::Error).then(|| self.err_text(e.error));
                RawEvent::EndFile { reason, error }
            }
            EV_LOG_MESSAGE if !ev.data.is_null() => {
                let l = unsafe { &*(ev.data as *const EventLog) };
                RawEvent::Log {
                    level: borrowed(l.level),
                    prefix: borrowed(l.prefix),
                    text: borrowed(l.text),
                }
            }
            EV_PROPERTY_CHANGE if !ev.data.is_null() => {
                let p = unsafe { &*(ev.data as *const EventProperty) };
                let value = if p.data.is_null() {
                    PropValue::None
                } else {
                    unsafe {
                        match p.format {
                            FORMAT_FLAG => PropValue::Flag(*(p.data as *const c_int) != 0),
                            FORMAT_INT64 => PropValue::Int(*(p.data as *const i64)),
                            FORMAT_DOUBLE => PropValue::Double(*(p.data as *const c_double)),
                            FORMAT_STRING => {
                                PropValue::Str(borrowed(*(p.data as *const *const c_char)))
                            }
                            _ => PropValue::None,
                        }
                    }
                };
                RawEvent::Property {
                    name: borrowed(p.name),
                    value,
                }
            }
            _ => RawEvent::None,
        }
    }

    fn wakeup(&self) {
        let guard = self.inner.read().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = guard.as_ref() {
            unsafe { (self.api.wakeup)(i.handle) };
        }
    }

    fn shutdown(&self) {
        let taken = self.inner.write().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(i) = taken {
            unsafe { (self.api.terminate_destroy)(i.handle) };
        }
    }
}

/// Вызывается libmpv из любого потока при появлении нового кадра. Обращаться к mpv отсюда нельзя.
unsafe extern "C" fn on_render_update(data: *mut c_void) {
    // `Arc<dyn Fn>` внутри `Box` — «тонкий» указатель, который помещается в `*mut c_void`.
    let wake = unsafe { &*(data as *const Arc<dyn Fn() + Send + Sync>) };
    wake();
}

/// Программный видеовыход: владеет `mpv_render_context`. Контекст обязан быть освобождён **до** `mpv_terminate_destroy`
/// — `PlayerController::shutdown` дожидается потока, в котором живёт рендерер, и только потом уничтожает mpv.
struct LibSwRenderer {
    fns: RenderFns,
    ctx: RenderCtx,
    wake: *mut c_void,
}

unsafe impl Send for LibSwRenderer {}

impl SwRenderer for LibSwRenderer {
    fn update(&self) -> u64 {
        unsafe { (self.fns.update)(self.ctx) }
    }

    fn render(&mut self, w: u32, h: u32, buf: &mut [u8]) -> Result<()> {
        let stride = w as usize * 4;
        if w == 0 || h == 0 || buf.len() < stride * h as usize {
            return Err(PlayerError::InvalidArgument("буфер кадра меньше w*h*4".into()));
        }
        let mut size = [w as c_int, h as c_int];
        let mut stride_arg: usize = stride;
        let format = c"bgr0";
        let mut params = [
            RenderParam { kind: RENDER_PARAM_SW_SIZE, data: size.as_mut_ptr() as *mut c_void },
            RenderParam { kind: RENDER_PARAM_SW_FORMAT, data: format.as_ptr() as *mut c_void },
            RenderParam { kind: RENDER_PARAM_SW_STRIDE, data: &mut stride_arg as *mut usize as *mut c_void },
            RenderParam { kind: RENDER_PARAM_SW_POINTER, data: buf.as_mut_ptr() as *mut c_void },
            RenderParam { kind: 0, data: std::ptr::null_mut() },
        ];
        let code = unsafe { (self.fns.render)(self.ctx, params.as_mut_ptr()) };
        if code < 0 {
            return Err(PlayerError::Mpv(format!("mpv_render_context_render: {code}")));
        }
        Ok(())
    }
}

impl Drop for LibSwRenderer {
    fn drop(&mut self) {
        unsafe {
            (self.fns.set_update_callback)(self.ctx, None, std::ptr::null_mut());
            (self.fns.free)(self.ctx);
            drop(Box::from_raw(self.wake as *mut Arc<dyn Fn() + Send + Sync>));
        }
    }
}

impl Drop for LibMpv {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[repr(C)]
struct OpenGlInitParams {
    get_proc_address: unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void,
    ctx: *mut c_void,
}

#[repr(C)]
struct OpenGlFbo {
    fbo: c_int,
    w: c_int,
    h: c_int,
    internal_format: c_int,
}

/// `mpv_opengl_init_params::get_proc_address`: `ctx` — указатель на [`GlContext`] рендерера.
unsafe extern "C" fn gl_get_proc_address(ctx: *mut c_void, name: *const c_char) -> *mut c_void {
    if ctx.is_null() || name.is_null() {
        return std::ptr::null_mut();
    }
    (*(ctx as *const GlContext)).proc_address(CStr::from_ptr(name))
}

const GL_TEXTURE_2D: u32 = 0x0DE1;
const GL_TEXTURE_MIN_FILTER: u32 = 0x2801;
const GL_TEXTURE_MAG_FILTER: u32 = 0x2800;
const GL_LINEAR: i32 = 0x2601;
const GL_RGBA: u32 = 0x1908;
const GL_RGBA8: i32 = 0x8058;
const GL_BGRA: u32 = 0x80E1;
const GL_UNSIGNED_BYTE: u32 = 0x1401;
const GL_FRAMEBUFFER: u32 = 0x8D40;
const GL_COLOR_ATTACHMENT0: u32 = 0x8CE0;
const GL_FRAMEBUFFER_COMPLETE: u32 = 0x8CD5;
const GL_PACK_ALIGNMENT: u32 = 0x0D05;

/// Функции OpenGL, нужные для внеэкранного буфера и чтения пикселей (остальное делает сам libmpv).
struct GlFns {
    gen_textures: unsafe extern "system" fn(i32, *mut u32),
    delete_textures: unsafe extern "system" fn(i32, *const u32),
    bind_texture: unsafe extern "system" fn(u32, u32),
    tex_parameteri: unsafe extern "system" fn(u32, u32, i32),
    tex_image_2d: unsafe extern "system" fn(u32, i32, i32, i32, i32, i32, u32, u32, *const c_void),
    gen_framebuffers: unsafe extern "system" fn(i32, *mut u32),
    delete_framebuffers: unsafe extern "system" fn(i32, *const u32),
    bind_framebuffer: unsafe extern "system" fn(u32, u32),
    framebuffer_texture_2d: unsafe extern "system" fn(u32, u32, u32, u32, i32),
    check_framebuffer_status: unsafe extern "system" fn(u32) -> u32,
    pixel_storei: unsafe extern "system" fn(u32, i32),
    read_pixels: unsafe extern "system" fn(i32, i32, i32, i32, u32, u32, *mut c_void),
}

impl GlFns {
    fn load(ctx: &GlContext) -> Result<GlFns> {
        macro_rules! f {
            ($name:literal) => {{
                let p = ctx.proc_address($name);
                if p.is_null() {
                    return Err(PlayerError::Mpv(format!("OpenGL: нет функции {}", $name.to_string_lossy())));
                }
                unsafe { std::mem::transmute(p) }
            }};
        }
        Ok(GlFns {
            gen_textures: f!(c"glGenTextures"),
            delete_textures: f!(c"glDeleteTextures"),
            bind_texture: f!(c"glBindTexture"),
            tex_parameteri: f!(c"glTexParameteri"),
            tex_image_2d: f!(c"glTexImage2D"),
            gen_framebuffers: f!(c"glGenFramebuffers"),
            delete_framebuffers: f!(c"glDeleteFramebuffers"),
            bind_framebuffer: f!(c"glBindFramebuffer"),
            framebuffer_texture_2d: f!(c"glFramebufferTexture2D"),
            check_framebuffer_status: f!(c"glCheckFramebufferStatus"),
            pixel_storei: f!(c"glPixelStorei"),
            read_pixels: f!(c"glReadPixels"),
        })
    }

    unsafe fn alloc(&self, tex: u32, w: u32, h: u32) {
        (self.bind_texture)(GL_TEXTURE_2D, tex);
        (self.tex_image_2d)(GL_TEXTURE_2D, 0, GL_RGBA8, w as i32, h as i32, 0, GL_RGBA, GL_UNSIGNED_BYTE, std::ptr::null());
    }

    /// Текстура RGBA8 + FBO. Контекст должен быть текущим.
    unsafe fn make_target(&self, w: u32, h: u32) -> Result<(u32, u32)> {
        let (mut tex, mut fbo) = (0u32, 0u32);
        (self.gen_textures)(1, &mut tex);
        (self.bind_texture)(GL_TEXTURE_2D, tex);
        (self.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR);
        (self.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR);
        self.alloc(tex, w, h);
        (self.gen_framebuffers)(1, &mut fbo);
        (self.bind_framebuffer)(GL_FRAMEBUFFER, fbo);
        (self.framebuffer_texture_2d)(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, tex, 0);
        if (self.check_framebuffer_status)(GL_FRAMEBUFFER) != GL_FRAMEBUFFER_COMPLETE {
            self.delete_target(tex, fbo);
            return Err(PlayerError::Mpv("OpenGL: внеэкранный буфер (FBO) не создан".into()));
        }
        Ok((tex, fbo))
    }

    unsafe fn delete_target(&self, tex: u32, fbo: u32) {
        (self.bind_framebuffer)(GL_FRAMEBUFFER, 0);
        (self.delete_framebuffers)(1, &fbo);
        (self.delete_textures)(1, &tex);
    }
}

/// GPU-видеовыход: libmpv рисует через OpenGL (с GLSL-шейдерами) в FBO, кадр читается в память. Живёт в потоке отрисовки;
/// контекст OpenGL (`_gl_ctx`) освобождается последним — после `mpv_render_context_free` и удаления буфера.
struct LibGlRenderer {
    fns: RenderFns,
    ctx: RenderCtx,
    wake: *mut c_void,
    gl: GlFns,
    tex: u32,
    fbo: u32,
    size: (u32, u32),
    _gl_ctx: Box<GlContext>,
}

unsafe impl Send for LibGlRenderer {}

impl SwRenderer for LibGlRenderer {
    fn update(&self) -> u64 {
        unsafe { (self.fns.update)(self.ctx) }
    }

    fn render(&mut self, w: u32, h: u32, buf: &mut [u8]) -> Result<()> {
        let need = w as usize * h as usize * 4;
        if w == 0 || h == 0 || buf.len() < need {
            return Err(PlayerError::InvalidArgument("буфер кадра меньше w*h*4".into()));
        }
        unsafe {
            if self.size != (w, h) {
                self.gl.alloc(self.tex, w, h);
                self.size = (w, h);
            }
            (self.gl.bind_framebuffer)(GL_FRAMEBUFFER, self.fbo);
            let mut fbo = OpenGlFbo { fbo: self.fbo as c_int, w: w as c_int, h: h as c_int, internal_format: GL_RGBA8 };
            // `FLIP_Y` в libmpv нужен только для фреймбуфера окна (у него начало координат снизу). Мы рисуем в текстуру FBO и
            // читаем её `glReadPixels` построчно «как лежит в памяти»: при `flip = 0` libmpv кладёт верх картинки в нулевую
            // строку, то есть кадр уже идёт сверху вниз, как ждёт GPUI. Раньше стояло `1` — отсюда видео вверх ногами.
            let mut flip: c_int = 0;
            let mut params = [
                RenderParam { kind: RENDER_PARAM_OPENGL_FBO, data: &mut fbo as *mut OpenGlFbo as *mut c_void },
                RenderParam { kind: RENDER_PARAM_FLIP_Y, data: &mut flip as *mut c_int as *mut c_void },
                RenderParam { kind: 0, data: std::ptr::null_mut() },
            ];
            let code = (self.fns.render)(self.ctx, params.as_mut_ptr());
            if code < 0 {
                return Err(PlayerError::Mpv(format!("mpv_render_context_render: {code}")));
            }
            (self.gl.bind_framebuffer)(GL_FRAMEBUFFER, self.fbo);
            (self.gl.pixel_storei)(GL_PACK_ALIGNMENT, 1);
            (self.gl.read_pixels)(0, 0, w as i32, h as i32, GL_BGRA, GL_UNSIGNED_BYTE, buf.as_mut_ptr() as *mut c_void);
        }
        Ok(())
    }
}

impl Drop for LibGlRenderer {
    fn drop(&mut self) {
        // Контекст OpenGL ещё текущий в этом потоке: libmpv освобождает свои GL-объекты внутри `free`.
        unsafe {
            (self.fns.set_update_callback)(self.ctx, None, std::ptr::null_mut());
            (self.fns.free)(self.ctx);
            self.gl.delete_target(self.tex, self.fbo);
            drop(Box::from_raw(self.wake as *mut Arc<dyn Fn() + Send + Sync>));
        }
    }
}

/// `mpv_opengl_init_params::get_proc_address` для приёмника: `ctx` — указатель на `Box<dyn GlSink>`.
unsafe extern "C" fn sink_get_proc_address(ctx: *mut c_void, name: *const c_char) -> *mut c_void {
    if ctx.is_null() || name.is_null() {
        return std::ptr::null_mut();
    }
    (*(ctx as *const Box<dyn GlSink>)).proc_address(CStr::from_ptr(name))
}

/// Видеовыход render API в приёмник на GPU ([`GlSink`]): кадр рисуется в цель приёмника, без чтения в память.
struct LibPlaneRenderer {
    fns: RenderFns,
    ctx: RenderCtx,
    wake: *mut c_void,
    sink: Box<Box<dyn GlSink>>,
}

unsafe impl Send for LibPlaneRenderer {}

impl PlaneRenderer for LibPlaneRenderer {
    fn update(&self) -> u64 {
        unsafe { (self.fns.update)(self.ctx) }
    }

    fn render(&mut self, w: u32, h: u32) -> std::result::Result<PlaneFrame, RenderError> {
        // «Кадра ещё нет» определяет `mpv_render_context_update` (флаг кадра в цикле `plane::run`), а не результат рендера:
        // сюда мы попадаем, только когда кадр есть. Поэтому и ошибка приёмника, и отрицательный код libmpv - настоящие сбои.
        self.sink.make_current().map_err(RenderError::Sink)?;
        // `None` — все буферы ещё читает показ: кадр пропускается, libmpv не вызывается (его кадр остаётся в очереди).
        let Some(t) = self.sink.begin(w, h).map_err(RenderError::Sink)? else {
            return Ok(PlaneFrame::Skipped);
        };
        let mut fbo = OpenGlFbo { fbo: t.fbo, w: t.w as c_int, h: t.h as c_int, internal_format: t.internal_format };
        let mut flip: c_int = t.flip_y as c_int;
        let mut block: c_int = 0;
        let mut params = [
            RenderParam { kind: RENDER_PARAM_OPENGL_FBO, data: &mut fbo as *mut OpenGlFbo as *mut c_void },
            RenderParam { kind: RENDER_PARAM_FLIP_Y, data: &mut flip as *mut c_int as *mut c_void },
            RenderParam { kind: RENDER_PARAM_BLOCK_FOR_TARGET_TIME, data: &mut block as *mut c_int as *mut c_void },
            RenderParam { kind: 0, data: std::ptr::null_mut() },
        ];
        let code = unsafe { (self.fns.render)(self.ctx, params.as_mut_ptr()) };
        if code < 0 {
            // Отрицательный код - ошибка рендера, а не «нет кадра»: она считается в серии сбоев плоскости (`plane::run`)
            // и при повторении запускает запасной вывод через память.
            return Err(RenderError::Sink(PlayerError::Mpv(format!("mpv_render_context_render: {code}"))));
        }
        self.sink.end().map_err(RenderError::Sink)
    }

    fn report_swap(&self) {
        unsafe { (self.fns.report_swap)(self.ctx) }
    }
}

impl Drop for LibPlaneRenderer {
    fn drop(&mut self) {
        // libmpv освобождает свои GL-объекты внутри `free`: контекст должен быть текущим.
        let _ = self.sink.make_current();
        unsafe {
            (self.fns.set_update_callback)(self.ctx, None, std::ptr::null_mut());
            (self.fns.free)(self.ctx);
            drop(Box::from_raw(self.wake as *mut Arc<dyn Fn() + Send + Sync>));
        }
    }
}

/// Android: сообщает FFmpeg (libavcodec) `JavaVM`, без чего не работает аппаратный `mediacodec`.
/// Вызывается из `JNI_OnLoad` после `System.loadLibrary("mpv")`.
#[cfg(feature = "dynamic")]
pub fn set_java_vm(vm: *mut c_void) -> Result<()> {
    let lib = unsafe { libloading::Library::new("libavcodec.so") }
        .map_err(|e| PlayerError::LibraryNotFound(e.to_string()))?;
    let f: unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int =
        *unsafe { lib.get(b"av_jni_set_java_vm\0") }
            .map_err(|e| PlayerError::IncompatibleLibrary(e.to_string()))?;
    let code = unsafe { f(vm, std::ptr::null_mut()) };
    // Библиотека должна жить до конца процесса: FFmpeg хранит указатель на VM.
    std::mem::forget(lib);
    if code < 0 {
        return Err(PlayerError::Mpv(format!("av_jni_set_java_vm: {code}")));
    }
    Ok(())
}

/// Android: передаёт FFmpeg `Context` приложения (`av_jni_set_android_app_ctx`) — как `prepare_environment()` в mpv-android.
/// `ctx` — глобальная JNI-ссылка на `android.content.Context`, которая должна жить до конца процесса.
#[cfg(feature = "dynamic")]
pub fn set_android_app_ctx(ctx: *mut c_void) -> Result<()> {
    let lib = unsafe { libloading::Library::new("libavcodec.so") }
        .map_err(|e| PlayerError::LibraryNotFound(e.to_string()))?;
    let f: unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int =
        *unsafe { lib.get(b"av_jni_set_android_app_ctx\0") }
            .map_err(|e| PlayerError::IncompatibleLibrary(e.to_string()))?;
    let code = unsafe { f(ctx, std::ptr::null_mut()) };
    std::mem::forget(lib);
    if code < 0 {
        return Err(PlayerError::Mpv(format!("av_jni_set_android_app_ctx: {code}")));
    }
    Ok(())
}
