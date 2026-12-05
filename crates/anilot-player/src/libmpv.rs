//! Привязка к официальному C API libmpv (`mpv/client.h`, клиентский API 2.x).
//!
//! * `dynamic` (по умолчанию): библиотека загружается в рантайме и ищется **сначала рядом с
//!   приложением** (каталог exe, `lib/`, `../lib`, `../Frameworks`), затем в системных путях.
//! * `static-link`: символы `mpv_*` разрешает линкер (iOS).
//!
//! Все вызовы проходят через `RwLock<Option<handle>>`: после `shutdown` дескриптор исчезает,
//! и поздний вызов вернёт [`PlayerError::Closed`], а не обратится к освобождённой памяти.

use crate::backend::{EndReason, MpvBackend, PropKind, PropValue, RawEvent, SwRenderer};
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
