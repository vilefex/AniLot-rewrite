//! Невидимый контекст OpenGL для видеовыхода desktop.
//!
//! Зачем: GLSL-шейдеры (Anime4K) исполняет только GPU-рендерер libmpv. Программный рендерер (`render API sw`) их не умеет,
//! поэтому раньше на desktop шейдеры не работали. Теперь libmpv рисует через OpenGL во внеэкранный буфер (FBO) в этом
//! контексте, кадр читается в память (`glReadPixels`) и уходит в интерфейс тем же путём, что и программный кадр.
//!
//! Контекст создаётся **в потоке отрисовки** и привязывается к нему (`make current`): libmpv требует, чтобы
//! `mpv_render_context_create`, `_render` и `_free` вызывались с активным контекстом.
//!
//! * Linux — EGL (`libEGL.so.1`, загружается во время работы): сначала «surfaceless» Mesa, затем стандартный дисплей;
//! * Windows — WGL на скрытом окне класса `STATIC`;
//! * macOS — CGL (core profile 3.2).
//!
//! Нет контекста (старый драйвер, виртуальная машина без GPU…) — [`GlContext::new`] возвращает ошибку, а плеер
//! продолжает работать на программном рендерере (без шейдеров).

use crate::error::{PlayerError, Result};
use std::ffi::{c_void, CStr};

pub struct GlContext {
    inner: imp::Ctx,
}

impl GlContext {
    /// Создаёт контекст и делает его текущим в **вызывающем** потоке.
    pub fn new() -> Result<GlContext> {
        imp::Ctx::new().map(|inner| GlContext { inner })
    }

    /// Адрес функции OpenGL (для `mpv_opengl_init_params::get_proc_address` и загрузки `gl*`). `null` — функции нет.
    pub fn proc_address(&self, name: &CStr) -> *mut c_void {
        self.inner.proc_address(name)
    }
}

fn err(msg: impl Into<String>) -> PlayerError {
    PlayerError::Mpv(format!("OpenGL: {}", msg.into()))
}

// ───────────────────────────── Linux: EGL ─────────────────────────────
#[cfg(all(unix, not(target_vendor = "apple"), not(target_os = "android"), feature = "dynamic"))]
mod imp {
    use super::*;
    use std::ffi::{c_char, c_int, c_uint};
    use std::ptr::null_mut;

    type Display = *mut c_void;
    type Config = *mut c_void;
    type Surface = *mut c_void;
    type Context = *mut c_void;

    const EGL_NONE: c_int = 0x3038;
    const EGL_SURFACE_TYPE: c_int = 0x3033;
    const EGL_PBUFFER_BIT: c_int = 0x0001;
    const EGL_RENDERABLE_TYPE: c_int = 0x3040;
    const EGL_OPENGL_BIT: c_int = 0x0008;
    const EGL_RED_SIZE: c_int = 0x3024;
    const EGL_GREEN_SIZE: c_int = 0x3023;
    const EGL_BLUE_SIZE: c_int = 0x3022;
    const EGL_WIDTH: c_int = 0x3057;
    const EGL_HEIGHT: c_int = 0x3056;
    const EGL_OPENGL_API: c_uint = 0x30A2;
    const EGL_PLATFORM_SURFACELESS_MESA: c_uint = 0x31DD;

    pub struct Ctx {
        _lib: libloading::Library,
        display: Display,
        surface: Surface,
        context: Context,
        get_proc: unsafe extern "C" fn(*const c_char) -> *mut c_void,
        make_current: unsafe extern "C" fn(Display, Surface, Surface, Context) -> c_uint,
        destroy_context: unsafe extern "C" fn(Display, Context) -> c_uint,
        destroy_surface: unsafe extern "C" fn(Display, Surface) -> c_uint,
    }

    // Контекст создаётся и используется одним потоком отрисовки; `Send` нужен только чтобы владеть им внутри рендерера.
    unsafe impl Send for Ctx {}

    impl Ctx {
        pub fn new() -> Result<Ctx> {
            unsafe {
                let lib = libloading::Library::new("libEGL.so.1")
                    .or_else(|_| libloading::Library::new("libEGL.so"))
                    .map_err(|e| err(format!("не найдена libEGL: {e}")))?;
                macro_rules! sym {
                    ($name:literal, $ty:ty) => {
                        *lib.get::<$ty>(concat!($name, "\0").as_bytes())
                            .map_err(|e| err(format!("{}: {e}", $name)))?
                    };
                }
                let get_proc: unsafe extern "C" fn(*const c_char) -> *mut c_void =
                    sym!("eglGetProcAddress", unsafe extern "C" fn(*const c_char) -> *mut c_void);
                let get_display: unsafe extern "C" fn(*mut c_void) -> Display =
                    sym!("eglGetDisplay", unsafe extern "C" fn(*mut c_void) -> Display);
                let initialize: unsafe extern "C" fn(Display, *mut c_int, *mut c_int) -> c_uint =
                    sym!("eglInitialize", unsafe extern "C" fn(Display, *mut c_int, *mut c_int) -> c_uint);
                let bind_api: unsafe extern "C" fn(c_uint) -> c_uint =
                    sym!("eglBindAPI", unsafe extern "C" fn(c_uint) -> c_uint);
                let choose_config: unsafe extern "C" fn(Display, *const c_int, *mut Config, c_int, *mut c_int) -> c_uint = sym!(
                    "eglChooseConfig",
                    unsafe extern "C" fn(Display, *const c_int, *mut Config, c_int, *mut c_int) -> c_uint
                );
                let create_pbuffer: unsafe extern "C" fn(Display, Config, *const c_int) -> Surface = sym!(
                    "eglCreatePbufferSurface",
                    unsafe extern "C" fn(Display, Config, *const c_int) -> Surface
                );
                let create_context: unsafe extern "C" fn(Display, Config, Context, *const c_int) -> Context = sym!(
                    "eglCreateContext",
                    unsafe extern "C" fn(Display, Config, Context, *const c_int) -> Context
                );
                let make_current: unsafe extern "C" fn(Display, Surface, Surface, Context) -> c_uint = sym!(
                    "eglMakeCurrent",
                    unsafe extern "C" fn(Display, Surface, Surface, Context) -> c_uint
                );
                let destroy_context: unsafe extern "C" fn(Display, Context) -> c_uint =
                    sym!("eglDestroyContext", unsafe extern "C" fn(Display, Context) -> c_uint);
                let destroy_surface: unsafe extern "C" fn(Display, Surface) -> c_uint =
                    sym!("eglDestroySurface", unsafe extern "C" fn(Display, Surface) -> c_uint);

                // 1. Дисплей: «surfaceless» Mesa не требует ни X11, ни Wayland; иначе — дисплей по умолчанию.
                let mut display: Display = null_mut();
                let p = get_proc(c"eglGetPlatformDisplayEXT".as_ptr());
                if !p.is_null() {
                    let f: unsafe extern "C" fn(c_uint, *mut c_void, *const c_int) -> Display = std::mem::transmute(p);
                    display = f(EGL_PLATFORM_SURFACELESS_MESA, null_mut(), std::ptr::null());
                }
                let (mut major, mut minor) = (0, 0);
                if display.is_null() || initialize(display, &mut major, &mut minor) == 0 {
                    display = get_display(null_mut());
                    if display.is_null() || initialize(display, &mut major, &mut minor) == 0 {
                        return Err(err("eglInitialize не удался"));
                    }
                }
                if bind_api(EGL_OPENGL_API) == 0 {
                    return Err(err("eglBindAPI(OpenGL) не удался — доступен только OpenGL ES"));
                }
                // 2. Конфигурация с pbuffer; без него — контекст без поверхности (EGL_KHR_surfaceless_context).
                let attrs = [
                    EGL_SURFACE_TYPE, EGL_PBUFFER_BIT, EGL_RENDERABLE_TYPE, EGL_OPENGL_BIT,
                    EGL_RED_SIZE, 8, EGL_GREEN_SIZE, 8, EGL_BLUE_SIZE, 8, EGL_NONE,
                ];
                let mut config: Config = null_mut();
                let mut n: c_int = 0;
                if choose_config(display, attrs.as_ptr(), &mut config, 1, &mut n) == 0 || n < 1 {
                    return Err(err("нет подходящей конфигурации EGL"));
                }
                let pb = [EGL_WIDTH, 16, EGL_HEIGHT, 16, EGL_NONE];
                let surface = create_pbuffer(display, config, pb.as_ptr());
                let none = [EGL_NONE];
                let context = create_context(display, config, null_mut(), none.as_ptr());
                if context.is_null() {
                    if !surface.is_null() {
                        destroy_surface(display, surface);
                    }
                    return Err(err("eglCreateContext не удался"));
                }
                if make_current(display, surface, surface, context) == 0 {
                    destroy_context(display, context);
                    if !surface.is_null() {
                        destroy_surface(display, surface);
                    }
                    return Err(err("eglMakeCurrent не удался"));
                }
                Ok(Ctx { _lib: lib, display, surface, context, get_proc, make_current, destroy_context, destroy_surface })
            }
        }

        pub fn proc_address(&self, name: &CStr) -> *mut c_void {
            unsafe { (self.get_proc)(name.as_ptr()) }
        }
    }

    impl Drop for Ctx {
        fn drop(&mut self) {
            unsafe {
                (self.make_current)(self.display, null_mut(), null_mut(), null_mut());
                (self.destroy_context)(self.display, self.context);
                if !self.surface.is_null() {
                    (self.destroy_surface)(self.display, self.surface);
                }
            }
        }
    }
}

// ───────────────────────────── Windows: WGL ─────────────────────────────
#[cfg(windows)]
mod imp {
    use super::*;
    use std::ffi::{c_char, c_int};
    use std::ptr::null_mut;

    type Hwnd = *mut c_void;
    type Hdc = *mut c_void;
    type Hglrc = *mut c_void;

    #[repr(C)]
    struct PixelFormatDescriptor {
        n_size: u16,
        n_version: u16,
        dw_flags: u32,
        i_pixel_type: u8,
        c_color_bits: u8,
        c_red_bits: u8,
        c_red_shift: u8,
        c_green_bits: u8,
        c_green_shift: u8,
        c_blue_bits: u8,
        c_blue_shift: u8,
        c_alpha_bits: u8,
        c_alpha_shift: u8,
        c_accum_bits: u8,
        c_accum_red_bits: u8,
        c_accum_green_bits: u8,
        c_accum_blue_bits: u8,
        c_accum_alpha_bits: u8,
        c_depth_bits: u8,
        c_stencil_bits: u8,
        c_aux_buffers: u8,
        i_layer_type: u8,
        b_reserved: u8,
        dw_layer_mask: u32,
        dw_visible_mask: u32,
        dw_damage_mask: u32,
    }

    #[link(name = "user32")]
    extern "system" {
        fn CreateWindowExW(ex: u32, class: *const u16, name: *const u16, style: u32, x: c_int, y: c_int, w: c_int, h: c_int, parent: Hwnd, menu: *mut c_void, inst: *mut c_void, param: *mut c_void) -> Hwnd;
        fn DestroyWindow(h: Hwnd) -> c_int;
        fn GetDC(h: Hwnd) -> Hdc;
        fn ReleaseDC(h: Hwnd, dc: Hdc) -> c_int;
    }
    #[link(name = "gdi32")]
    extern "system" {
        fn ChoosePixelFormat(dc: Hdc, pfd: *const PixelFormatDescriptor) -> c_int;
        fn SetPixelFormat(dc: Hdc, format: c_int, pfd: *const PixelFormatDescriptor) -> c_int;
    }
    #[link(name = "opengl32")]
    extern "system" {
        fn wglCreateContext(dc: Hdc) -> Hglrc;
        fn wglMakeCurrent(dc: Hdc, rc: Hglrc) -> c_int;
        fn wglDeleteContext(rc: Hglrc) -> c_int;
        fn wglGetProcAddress(name: *const c_char) -> *mut c_void;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryA(name: *const c_char) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
    }

    pub struct Ctx {
        hwnd: Hwnd,
        dc: Hdc,
        rc: Hglrc,
        opengl32: *mut c_void,
    }
    unsafe impl Send for Ctx {}

    impl Ctx {
        pub fn new() -> Result<Ctx> {
            unsafe {
                // Системный класс STATIC: не нужно регистрировать свой класс окна и оконную процедуру.
                let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
                let hwnd = CreateWindowExW(0, class.as_ptr(), class.as_ptr(), 0x8000_0000 /* WS_POPUP */, 0, 0, 1, 1, null_mut(), null_mut(), null_mut(), null_mut());
                if hwnd.is_null() {
                    return Err(err("не удалось создать скрытое окно"));
                }
                let dc = GetDC(hwnd);
                let pfd = PixelFormatDescriptor {
                    n_size: std::mem::size_of::<PixelFormatDescriptor>() as u16,
                    n_version: 1,
                    dw_flags: 0x4 /* DRAW_TO_WINDOW */ | 0x20 /* SUPPORT_OPENGL */ | 0x1 /* DOUBLEBUFFER */,
                    i_pixel_type: 0, // RGBA
                    c_color_bits: 32,
                    c_red_bits: 0, c_red_shift: 0, c_green_bits: 0, c_green_shift: 0, c_blue_bits: 0, c_blue_shift: 0,
                    c_alpha_bits: 8, c_alpha_shift: 0,
                    c_accum_bits: 0, c_accum_red_bits: 0, c_accum_green_bits: 0, c_accum_blue_bits: 0, c_accum_alpha_bits: 0,
                    c_depth_bits: 24, c_stencil_bits: 8, c_aux_buffers: 0, i_layer_type: 0, b_reserved: 0,
                    dw_layer_mask: 0, dw_visible_mask: 0, dw_damage_mask: 0,
                };
                let fail = |msg: &str, dc: Hdc, hwnd: Hwnd, rc: Hglrc| {
                    if !rc.is_null() {
                        wglDeleteContext(rc);
                    }
                    ReleaseDC(hwnd, dc);
                    DestroyWindow(hwnd);
                    Err(err(msg))
                };
                let format = ChoosePixelFormat(dc, &pfd);
                if format == 0 || SetPixelFormat(dc, format, &pfd) == 0 {
                    return fail("не удалось выбрать формат пикселей", dc, hwnd, null_mut());
                }
                let rc = wglCreateContext(dc);
                if rc.is_null() {
                    return fail("wglCreateContext не удался", dc, hwnd, null_mut());
                }
                if wglMakeCurrent(dc, rc) == 0 {
                    return fail("wglMakeCurrent не удался", dc, hwnd, rc);
                }
                let opengl32 = LoadLibraryA(c"opengl32.dll".as_ptr());
                Ok(Ctx { hwnd, dc, rc, opengl32 })
            }
        }

        pub fn proc_address(&self, name: &CStr) -> *mut c_void {
            unsafe {
                let p = wglGetProcAddress(name.as_ptr());
                // wglGetProcAddress возвращает 0, 1, 2, 3 или -1 для функций OpenGL 1.1 — их берём из opengl32.dll.
                if (p as usize) <= 3 || p as isize == -1 {
                    GetProcAddress(self.opengl32, name.as_ptr())
                } else {
                    p
                }
            }
        }
    }

    impl Drop for Ctx {
        fn drop(&mut self) {
            unsafe {
                wglMakeCurrent(null_mut(), null_mut());
                wglDeleteContext(self.rc);
                ReleaseDC(self.hwnd, self.dc);
                DestroyWindow(self.hwnd);
            }
        }
    }
}

// ───────────────────────────── macOS: CGL ─────────────────────────────
#[cfg(target_os = "macos")]
mod imp {
    use super::*;
    use std::ffi::{c_char, c_int};
    use std::ptr::null_mut;

    #[link(name = "OpenGL", kind = "framework")]
    extern "C" {
        fn CGLChoosePixelFormat(attribs: *const c_int, pix: *mut *mut c_void, npix: *mut c_int) -> c_int;
        fn CGLCreateContext(pix: *mut c_void, share: *mut c_void, ctx: *mut *mut c_void) -> c_int;
        fn CGLDestroyPixelFormat(pix: *mut c_void) -> c_int;
        fn CGLSetCurrentContext(ctx: *mut c_void) -> c_int;
        fn CGLDestroyContext(ctx: *mut c_void) -> c_int;
    }
    extern "C" {
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    }

    pub struct Ctx {
        ctx: *mut c_void,
    }
    unsafe impl Send for Ctx {}

    impl Ctx {
        pub fn new() -> Result<Ctx> {
            unsafe {
                // kCGLPFAOpenGLProfile = 99, kCGLOGLPVersion_3_2_Core = 0x3200, kCGLPFAColorSize = 8, kCGLPFAAccelerated = 73
                let attrs: [c_int; 7] = [99, 0x3200, 73, 8, 24, 0, 0];
                let mut pix: *mut c_void = null_mut();
                let mut n: c_int = 0;
                if CGLChoosePixelFormat(attrs.as_ptr(), &mut pix, &mut n) != 0 || pix.is_null() {
                    return Err(err("CGLChoosePixelFormat не удался"));
                }
                let mut ctx: *mut c_void = null_mut();
                let code = CGLCreateContext(pix, null_mut(), &mut ctx);
                CGLDestroyPixelFormat(pix);
                if code != 0 || ctx.is_null() {
                    return Err(err("CGLCreateContext не удался"));
                }
                if CGLSetCurrentContext(ctx) != 0 {
                    CGLDestroyContext(ctx);
                    return Err(err("CGLSetCurrentContext не удался"));
                }
                Ok(Ctx { ctx })
            }
        }

        pub fn proc_address(&self, name: &CStr) -> *mut c_void {
            // RTLD_DEFAULT на macOS = (void*)-2; фреймворк OpenGL уже загружен линкером.
            unsafe { dlsym(-2isize as *mut c_void, name.as_ptr()) }
        }
    }

    impl Drop for Ctx {
        fn drop(&mut self) {
            unsafe {
                CGLSetCurrentContext(null_mut());
                CGLDestroyContext(self.ctx);
            }
        }
    }
}

// ───────────────────────────── прочие платформы ─────────────────────────────
#[cfg(not(any(
    all(unix, not(target_vendor = "apple"), not(target_os = "android"), feature = "dynamic"),
    windows,
    target_os = "macos"
)))]
mod imp {
    use super::*;

    pub struct Ctx;

    impl Ctx {
        pub fn new() -> Result<Ctx> {
            Err(err("не поддерживается на этой платформе"))
        }
        pub fn proc_address(&self, _name: &CStr) -> *mut c_void {
            std::ptr::null_mut()
        }
    }
}
