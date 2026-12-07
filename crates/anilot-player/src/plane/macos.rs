//! macOS: видео **внутри сцены GPUI** через `gpui::surface(CVPixelBuffer)`, без копий через CPU.
//!
//! Путь кадра:
//!
//! ```text
//! VideoToolbox (IOSurface) ──mpv, OpenGL интероп──▶ RGBA-текстура (FBO libmpv)
//!      └─ проход преобразования (два шейдера, GPU) ──▶ IOSurface NV12 (биплоскостной CVPixelBuffer)
//!                                                       └─▶ gpui::surface → Metal (CVMetalTextureCache)
//! ```
//!
//! GPUI принимает **только** `kCVPixelFormatType_420YpCbCr8BiPlanarFullRange` и раскладывает его матрицей
//! BT.601 full-range, поэтому проход преобразования кодирует RGB именно ею (а не BT.709): иначе цвета в окне
//! разойдутся с исходными. Плоскости IOSurface привязываются к OpenGL как `GL_TEXTURE_RECTANGLE`
//! (`CGLTexImageIOSurface2D`: плоскость 0 — `R8`, плоскость 1 — `RG8`), то есть шейдер пишет прямо в память
//! буфера, который затем читает Metal.
//!
//! Синхронизация OpenGL ↔ Metal (общий IOSurface не синхронизируется неявно) состоит из двух половин:
//!
//! * **запись закончена до чтения** — перед публикацией выполняется `glFinish`: Metal увидит только готовый кадр;
//! * **чтение закончено до новой записи** — `glFinish` этого не обеспечивает (он ждёт GPU-работу OpenGL, а не чтение
//!   Metal). Поэтому буфер переписывается только после того, как показ его гарантированно отпустил: кольцо из
//!   [`RING_SLOTS`] буферов и «ограда показа» ([`super::ring`]) — интерфейс отмечает показ буфера, каждый кадр GPUI
//!   считается тиком, а переписать буфер можно через [`super::ring::HOLD_TICKS`] тиков после показа (не больше трёх
//!   drawable у `CAMetalLayer`). Нет свободного буфера — кадр пропускается, на экране остаётся предыдущий.
//!
//! Тики - лишь нижняя граница. Поверх них буфер проверяется признаком ОС `IOSurfaceIsInUse` (документированный Apple сигнал
//! «поверхность можно переиспользовать»). Что Metal держит use count на время выполнения команд GPUI, документация не
//! гарантирует, поэтому признак откалиброван на месте: если свежий, ни разу не показанный буфер уже «используется», или
//! признак «застревает» (`OVERDUE_LIMIT` просроченных освобождений), он отключается и остаются только тики.
//! Формального доказательства для пути GPUI → Metal нет; проверка - на железе (`docs/HARDWARE_TEST_PLAN.md`).

use super::ring::{Ring, RING_SLOTS};
use super::{GlSink, PlaneFrame, PlaneShared, SinkTarget};
use crate::error::{PlayerError, Result};
use core_foundation::base::{CFType, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::CFDictionary;
use core_foundation::string::CFString;
use core_video::pixel_buffer::{kCVPixelFormatType_420YpCbCr8BiPlanarFullRange, CVPixelBuffer};
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::sync::Arc;

fn err(msg: impl Into<String>) -> PlayerError {
    PlayerError::Mpv(format!("macOS/IOSurface: {}", msg.into()))
}

/// `CVPixelBuffer` можно передавать между потоками: это потокобезопасный объект с подсчётом ссылок.
pub struct SharedPixelBuffer {
    pub buffer: CVPixelBuffer,
    /// Номер буфера в кольце и поколение кольца: по ним интерфейс отмечает показ (`Fences::mark_shown`).
    pub slot: usize,
    pub generation: u64,
}
unsafe impl Send for SharedPixelBuffer {}
unsafe impl Sync for SharedPixelBuffer {}

type CglContext = *mut c_void;
type CglPixelFormat = *mut c_void;

#[link(name = "OpenGL", kind = "framework")]
extern "C" {
    fn CGLChoosePixelFormat(attribs: *const c_int, pix: *mut CglPixelFormat, npix: *mut c_int) -> c_int;
    fn CGLCreateContext(pix: CglPixelFormat, share: CglContext, ctx: *mut CglContext) -> c_int;
    fn CGLDestroyPixelFormat(pix: CglPixelFormat) -> c_int;
    fn CGLDestroyContext(ctx: CglContext) -> c_int;
    fn CGLSetCurrentContext(ctx: CglContext) -> c_int;
    fn CGLTexImageIOSurface2D(
        ctx: CglContext,
        target: u32,
        internal_format: u32,
        w: i32,
        h: i32,
        format: u32,
        ty: u32,
        io_surface: *mut c_void,
        plane: u32,
    ) -> c_int;
}

extern "C" {
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn CVPixelBufferGetIOSurface(pb: *mut c_void) -> *mut c_void;
}

#[link(name = "IOSurface", kind = "framework")]
extern "C" {
    /// `Boolean IOSurfaceIsInUse(IOSurfaceRef)`: истина, если поверхность используется любым процессом (use count, Mach-порт).
    fn IOSurfaceIsInUse(surface: *mut c_void) -> u8;
}
/// `RTLD_DEFAULT`
const RTLD_DEFAULT: *mut c_void = -2isize as *mut c_void;

const GL_TEXTURE_2D: u32 = 0x0DE1;
const GL_TEXTURE_RECTANGLE: u32 = 0x84F5;
const GL_TEXTURE_MIN_FILTER: u32 = 0x2801;
const GL_TEXTURE_MAG_FILTER: u32 = 0x2800;
const GL_TEXTURE_WRAP_S: u32 = 0x2802;
const GL_TEXTURE_WRAP_T: u32 = 0x2803;
const GL_CLAMP_TO_EDGE: i32 = 0x812F;
const GL_LINEAR: i32 = 0x2601;
const GL_RGBA: u32 = 0x1908;
const GL_RGBA8: i32 = 0x8058;
const GL_RED: u32 = 0x1903;
const GL_RG: u32 = 0x8227;
const GL_R8: u32 = 0x8229;
const GL_RG8: u32 = 0x822B;
const GL_UNSIGNED_BYTE: u32 = 0x1401;
const GL_FRAMEBUFFER: u32 = 0x8D40;
const GL_COLOR_ATTACHMENT0: u32 = 0x8CE0;
const GL_FRAMEBUFFER_COMPLETE: u32 = 0x8CD5;
const GL_VERTEX_SHADER: u32 = 0x8B31;
const GL_FRAGMENT_SHADER: u32 = 0x8B30;
const GL_COMPILE_STATUS: u32 = 0x8B81;
const GL_LINK_STATUS: u32 = 0x8B82;
const GL_TRIANGLES: u32 = 4;
const GL_TEXTURE0: u32 = 0x84C0;

type GlBool = u8;

struct Gl {
    gen_textures: unsafe extern "C" fn(i32, *mut u32),
    delete_textures: unsafe extern "C" fn(i32, *const u32),
    bind_texture: unsafe extern "C" fn(u32, u32),
    tex_parameteri: unsafe extern "C" fn(u32, u32, i32),
    tex_image_2d: unsafe extern "C" fn(u32, i32, i32, i32, i32, i32, u32, u32, *const c_void),
    gen_framebuffers: unsafe extern "C" fn(i32, *mut u32),
    delete_framebuffers: unsafe extern "C" fn(i32, *const u32),
    bind_framebuffer: unsafe extern "C" fn(u32, u32),
    framebuffer_texture_2d: unsafe extern "C" fn(u32, u32, u32, u32, i32),
    check_framebuffer_status: unsafe extern "C" fn(u32) -> u32,
    create_shader: unsafe extern "C" fn(u32) -> u32,
    shader_source: unsafe extern "C" fn(u32, i32, *const *const c_char, *const i32),
    compile_shader: unsafe extern "C" fn(u32),
    get_shaderiv: unsafe extern "C" fn(u32, u32, *mut i32),
    create_program: unsafe extern "C" fn() -> u32,
    attach_shader: unsafe extern "C" fn(u32, u32),
    link_program: unsafe extern "C" fn(u32),
    get_programiv: unsafe extern "C" fn(u32, u32, *mut i32),
    use_program: unsafe extern "C" fn(u32),
    delete_program: unsafe extern "C" fn(u32),
    delete_shader: unsafe extern "C" fn(u32),
    get_uniform_location: unsafe extern "C" fn(u32, *const c_char) -> i32,
    uniform1i: unsafe extern "C" fn(i32, i32),
    gen_vertex_arrays: unsafe extern "C" fn(i32, *mut u32),
    delete_vertex_arrays: unsafe extern "C" fn(i32, *const u32),
    bind_vertex_array: unsafe extern "C" fn(u32),
    draw_arrays: unsafe extern "C" fn(u32, i32, i32),
    viewport: unsafe extern "C" fn(i32, i32, i32, i32),
    active_texture: unsafe extern "C" fn(u32),
    finish: unsafe extern "C" fn(),
    #[allow(dead_code)]
    is_texture: unsafe extern "C" fn(u32) -> GlBool,
}

fn gl_proc(name: &CStr) -> *mut c_void {
    unsafe { dlsym(RTLD_DEFAULT, name.as_ptr()) }
}

impl Gl {
    fn load() -> Result<Gl> {
        macro_rules! f {
            ($n:literal) => {{
                let p = gl_proc($n);
                if p.is_null() {
                    return Err(err(format!("нет функции OpenGL {}", $n.to_string_lossy())));
                }
                unsafe { std::mem::transmute(p) }
            }};
        }
        Ok(Gl {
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
            create_shader: f!(c"glCreateShader"),
            shader_source: f!(c"glShaderSource"),
            compile_shader: f!(c"glCompileShader"),
            get_shaderiv: f!(c"glGetShaderiv"),
            create_program: f!(c"glCreateProgram"),
            attach_shader: f!(c"glAttachShader"),
            link_program: f!(c"glLinkProgram"),
            get_programiv: f!(c"glGetProgramiv"),
            use_program: f!(c"glUseProgram"),
            delete_program: f!(c"glDeleteProgram"),
            delete_shader: f!(c"glDeleteShader"),
            get_uniform_location: f!(c"glGetUniformLocation"),
            uniform1i: f!(c"glUniform1i"),
            gen_vertex_arrays: f!(c"glGenVertexArrays"),
            delete_vertex_arrays: f!(c"glDeleteVertexArrays"),
            bind_vertex_array: f!(c"glBindVertexArray"),
            draw_arrays: f!(c"glDrawArrays"),
            viewport: f!(c"glViewport"),
            active_texture: f!(c"glActiveTexture"),
            finish: f!(c"glFinish"),
            is_texture: f!(c"glIsTexture"),
        })
    }

    unsafe fn program(&self, vs: &str, fs: &str) -> Result<u32> {
        let compile = |kind: u32, src: &str| -> Result<u32> {
            let sh = (self.create_shader)(kind);
            let c = CString::new(src).map_err(|_| err("NUL в шейдере"))?;
            let p = c.as_ptr();
            (self.shader_source)(sh, 1, &p, std::ptr::null());
            (self.compile_shader)(sh);
            let mut ok = 0;
            (self.get_shaderiv)(sh, GL_COMPILE_STATUS, &mut ok);
            if ok == 0 {
                return Err(err("шейдер преобразования не скомпилировался"));
            }
            Ok(sh)
        };
        let v = compile(GL_VERTEX_SHADER, vs)?;
        let f = compile(GL_FRAGMENT_SHADER, fs)?;
        let prog = (self.create_program)();
        (self.attach_shader)(prog, v);
        (self.attach_shader)(prog, f);
        (self.link_program)(prog);
        (self.delete_shader)(v);
        (self.delete_shader)(f);
        let mut ok = 0;
        (self.get_programiv)(prog, GL_LINK_STATUS, &mut ok);
        if ok == 0 {
            (self.delete_program)(prog);
            return Err(err("программа преобразования не слинковалась"));
        }
        Ok(prog)
    }
}

const VS: &str = "#version 150\nout vec2 uv;\nvoid main(){ vec2 p = vec2((gl_VertexID << 1) & 2, gl_VertexID & 2); uv = p; gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0); }\n";

/// Проход яркости: Y' = 0.299 R + 0.587 G + 0.114 B (BT.601 full-range — матрица, которой GPUI раскладывает буфер).
/// Верх кадра: текстура mpv лежит «снизу вверх» (как любая текстура OpenGL), а IOSurface читается Metal «сверху вниз»,
/// поэтому по вертикали берётся `1 - uv.y`.
const FS_Y: &str = "#version 150\nuniform sampler2D src;\nin vec2 uv;\nout float o;\nvoid main(){ vec3 c = texture(src, vec2(uv.x, 1.0 - uv.y)).rgb; o = dot(c, vec3(0.299, 0.587, 0.114)); }\n";

/// Проход цветности: Cb = 0.5 + 0.564 (B − Y'), Cr = 0.5 + 0.713 (R − Y'). Выборка в углу между четырьмя
/// пикселями плоскости яркости даёт при линейной фильтрации среднее по блоку 2×2.
const FS_CBCR: &str = "#version 150\nuniform sampler2D src;\nin vec2 uv;\nout vec2 o;\nvoid main(){ vec3 c = texture(src, vec2(uv.x, 1.0 - uv.y)).rgb; float y = dot(c, vec3(0.299, 0.587, 0.114)); o = vec2(0.5 + 0.564 * (c.b - y), 0.5 + 0.713 * (c.r - y)); }\n";

struct Slot {
    buffer: CVPixelBuffer,
    tex_y: u32,
    tex_uv: u32,
}

/// Сколько «застрявших» освобождений (по `MAX_HOLD_TICKS`) допускается, прежде чем признак ОС отключается насовсем.
const OVERDUE_LIMIT: u64 = 3;

/// Использует ли кто-нибудь IOSurface буфера по данным ОС (`IOSurfaceIsInUse`: use count или Mach-порт в любом процессе).
fn surface_in_use(slot: &Slot) -> bool {
    // SAFETY: `slot.buffer` жив, IOSurface принадлежит ему (get-правило); вызов только читает счётчик использования.
    unsafe {
        let surface = CVPixelBufferGetIOSurface(slot.buffer.as_concrete_TypeRef() as *mut c_void);
        !surface.is_null() && IOSurfaceIsInUse(surface) != 0
    }
}

pub struct IoSurfaceSink {
    shared: Arc<PlaneShared>,
    ctx: CglContext,
    gl: Gl,
    prog_y: u32,
    prog_uv: u32,
    vao: u32,
    rgb_tex: u32,
    rgb_fbo: u32,
    conv_fbo: u32,
    slots: Vec<Slot>,
    /// Выбор буфера для записи; свободен ли буфер, решает `shared.fences`.
    ring: Ring,
    generation: u64,
    /// Буфер, выбранный в `begin` для преобразования в `end`.
    pending: Option<usize>,
    size: (u32, u32),
    /// Признак ОС (`IOSurfaceIsInUse`) признан негодным на этом Mac: самокалибровка или «застрявшие» буферы. Решают только тики.
    gate_disabled: bool,
}

unsafe impl Send for IoSurfaceSink {}

fn even(v: u32) -> u32 {
    (v.max(2) + 1) & !1
}

impl IoSurfaceSink {
    pub fn new(shared: Arc<PlaneShared>) -> Result<IoSurfaceSink> {
        unsafe {
            // Core profile 3.2 с аппаратным ускорением (kCGLPFAAccelerated, kCGLPFAOpenGLProfile = kCGLOGLPVersion_3_2_Core).
            let attrs = [73, 99, 0x3200, 0];
            let (mut pix, mut n): (CglPixelFormat, c_int) = (std::ptr::null_mut(), 0);
            if CGLChoosePixelFormat(attrs.as_ptr(), &mut pix, &mut n) != 0 || pix.is_null() {
                return Err(err("CGLChoosePixelFormat не удался"));
            }
            let mut ctx: CglContext = std::ptr::null_mut();
            let code = CGLCreateContext(pix, std::ptr::null_mut(), &mut ctx);
            CGLDestroyPixelFormat(pix);
            if code != 0 || ctx.is_null() {
                return Err(err("CGLCreateContext не удался"));
            }
            if CGLSetCurrentContext(ctx) != 0 {
                CGLDestroyContext(ctx);
                return Err(err("CGLSetCurrentContext не удался"));
            }
            let gl = match Gl::load() {
                Ok(g) => g,
                Err(e) => {
                    CGLSetCurrentContext(std::ptr::null_mut());
                    CGLDestroyContext(ctx);
                    return Err(e);
                }
            };
            let mut s = IoSurfaceSink {
                shared,
                ctx,
                gl,
                prog_y: 0,
                prog_uv: 0,
                vao: 0,
                rgb_tex: 0,
                rgb_fbo: 0,
                conv_fbo: 0,
                slots: Vec::new(),
                ring: Ring::new(RING_SLOTS),
                generation: 0,
                pending: None,
                size: (0, 0),
                gate_disabled: false,
            };
            // При ошибке ниже `Drop` освободит уже созданное.
            s.prog_y = s.gl.program(VS, FS_Y)?;
            s.prog_uv = s.gl.program(VS, FS_CBCR)?;
            (s.gl.gen_vertex_arrays)(1, &mut s.vao);
            (s.gl.gen_textures)(1, &mut s.rgb_tex);
            (s.gl.gen_framebuffers)(1, &mut s.rgb_fbo);
            (s.gl.gen_framebuffers)(1, &mut s.conv_fbo);
            Ok(s)
        }
    }

    fn nv12_buffer(w: u32, h: u32) -> Result<CVPixelBuffer> {
        let key = |s: &str| CFString::new(s);
        let empty: CFDictionary<CFString, CFType> = CFDictionary::from_CFType_pairs(&[]);
        let yes = CFBoolean::true_value();
        let opts: CFDictionary<CFString, CFType> = CFDictionary::from_CFType_pairs(&[
            (key("IOSurfaceProperties"), empty.as_CFType()),
            (key("MetalCompatibility"), yes.as_CFType()),
            (key("OpenGLCompatibility"), yes.as_CFType()),
        ]);
        CVPixelBuffer::new(kCVPixelFormatType_420YpCbCr8BiPlanarFullRange, w as usize, h as usize, Some(&opts))
            .map_err(|code| err(format!("CVPixelBufferCreate: {code}")))
    }

    /// Привязывает плоскость IOSurface к новой текстуре `GL_TEXTURE_RECTANGLE`.
    unsafe fn bind_plane(&self, buf: &CVPixelBuffer, plane: u32) -> Result<u32> {
        let surface = CVPixelBufferGetIOSurface(buf.as_concrete_TypeRef() as *mut c_void);
        if surface.is_null() {
            return Err(err("у CVPixelBuffer нет IOSurface"));
        }
        let (w, h) = (buf.get_width_of_plane(plane as usize) as i32, buf.get_height_of_plane(plane as usize) as i32);
        let (internal, format) = if plane == 0 { (GL_R8, GL_RED) } else { (GL_RG8, GL_RG) };
        let mut tex = 0;
        (self.gl.gen_textures)(1, &mut tex);
        (self.gl.bind_texture)(GL_TEXTURE_RECTANGLE, tex);
        let code = CGLTexImageIOSurface2D(self.ctx, GL_TEXTURE_RECTANGLE, internal, w, h, format, GL_UNSIGNED_BYTE, surface, plane);
        if code != 0 {
            (self.gl.delete_textures)(1, &tex);
            return Err(err(format!("CGLTexImageIOSurface2D(плоскость {plane}): {code}")));
        }
        Ok(tex)
    }

    unsafe fn free_slots(&mut self) {
        for s in self.slots.drain(..) {
            (self.gl.delete_textures)(2, [s.tex_y, s.tex_uv].as_ptr());
        }
    }

    unsafe fn resize(&mut self, w: u32, h: u32) -> Result<()> {
        self.free_slots();
        // Старые буферы (их ещё может читать Metal — `CVPixelBuffer` живёт, пока на него есть ссылки) выходят из оборота:
        // новое поколение делает их отметки недействительными, а новые буферы — другие IOSurface.
        self.pending = None;
        self.generation = self.shared.fences.reset(0);
        self.ring.reset(0);
        let (w, h) = (even(w), even(h));
        (self.gl.bind_texture)(GL_TEXTURE_2D, self.rgb_tex);
        (self.gl.tex_image_2d)(GL_TEXTURE_2D, 0, GL_RGBA8, w as i32, h as i32, 0, GL_RGBA, GL_UNSIGNED_BYTE, std::ptr::null());
        for p in [GL_TEXTURE_MIN_FILTER, GL_TEXTURE_MAG_FILTER] {
            (self.gl.tex_parameteri)(GL_TEXTURE_2D, p, GL_LINEAR);
        }
        for p in [GL_TEXTURE_WRAP_S, GL_TEXTURE_WRAP_T] {
            (self.gl.tex_parameteri)(GL_TEXTURE_2D, p, GL_CLAMP_TO_EDGE);
        }
        (self.gl.bind_framebuffer)(GL_FRAMEBUFFER, self.rgb_fbo);
        (self.gl.framebuffer_texture_2d)(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, self.rgb_tex, 0);
        if (self.gl.check_framebuffer_status)(GL_FRAMEBUFFER) != GL_FRAMEBUFFER_COMPLETE {
            return Err(err("FBO libmpv не завершён"));
        }
        for _ in 0..RING_SLOTS {
            let buffer = Self::nv12_buffer(w, h)?;
            let tex_y = self.bind_plane(&buffer, 0)?;
            let tex_uv = self.bind_plane(&buffer, 1)?;
            self.slots.push(Slot { buffer, tex_y, tex_uv });
        }
        self.generation = self.shared.fences.reset(self.slots.len());
        self.ring.reset(self.slots.len());
        // Самокалибровка признака ОС: у свежесозданной, ни разу не показанной Metal поверхности использования быть не должно.
        // Если оно есть (поверхность держит привязка OpenGL), `IOSurfaceIsInUse` на этом Mac бесполезен - остаются тики.
        if !self.gate_disabled && self.slots.iter().any(surface_in_use) {
            self.gate_disabled = true;
            eprintln!("anilot-player: IOSurfaceIsInUse истинно у нового буфера (его держит привязка OpenGL); синхронизация только по тикам");
        }
        self.size = (w, h);
        Ok(())
    }
}

impl GlSink for IoSurfaceSink {
    fn proc_address(&self, name: &CStr) -> *mut c_void {
        gl_proc(name)
    }

    fn make_current(&mut self) -> Result<()> {
        if unsafe { CGLSetCurrentContext(self.ctx) } != 0 {
            return Err(err("CGLSetCurrentContext не удался"));
        }
        Ok(())
    }

    fn begin(&mut self, w: u32, h: u32) -> Result<Option<SinkTarget>> {
        let (w, h) = (even(w), even(h));
        unsafe {
            if self.size != (w, h) {
                self.resize(w, h)?;
            }
        }
        // Буфер под запись: не последний опубликованный и уже отпущенный показом. Нет такого — пропускаем кадр целиком
        // (не рисуем даже в промежуточную текстуру): лучше повторить предыдущий кадр, чем показать разорванный.
        // Кроме тиков ограды, отпускание подтверждает ОС: `IOSurfaceIsInUse` ложно, когда поверхность никто не использует.
        // Признак отключается самокалибровкой (`resize`) или когда «застревает» (`OVERDUE_LIMIT`); тогда решают только тики.
        let gate = !self.gate_disabled;
        let slots = &self.slots;
        let acquired = self.ring.acquire_with(&self.shared.fences, |i| gate && slots.get(i).is_some_and(surface_in_use));
        if !self.gate_disabled && self.shared.fences.overdue_releases() >= OVERDUE_LIMIT {
            self.gate_disabled = true;
            eprintln!("anilot-player: IOSurfaceIsInUse не отпускает буферы (просрочено освобождений: {OVERDUE_LIMIT}); синхронизация только по тикам");
        }
        let Some(slot) = acquired else {
            return Ok(None);
        };
        self.pending = Some(slot);
        unsafe { (self.gl.bind_framebuffer)(GL_FRAMEBUFFER, self.rgb_fbo) };
        // Текстура OpenGL хранится «снизу вверх» — libmpv рисует в неё без переворота, а переворот делает проход преобразования.
        Ok(Some(SinkTarget { fbo: self.rgb_fbo as i32, w, h, flip_y: false, internal_format: GL_RGBA8 }))
    }

    fn end(&mut self) -> Result<PlaneFrame> {
        let (w, h) = self.size;
        let Some(slot_index) = self.pending.take() else {
            return Err(err("end без begin"));
        };
        let slot = &self.slots[slot_index];
        unsafe {
            let g = &self.gl;
            (g.bind_vertex_array)(self.vao);
            (g.active_texture)(GL_TEXTURE0);
            (g.bind_texture)(GL_TEXTURE_2D, self.rgb_tex);
            (g.bind_framebuffer)(GL_FRAMEBUFFER, self.conv_fbo);

            // Плоскость яркости: w × h.
            (g.framebuffer_texture_2d)(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_RECTANGLE, slot.tex_y, 0);
            if (g.check_framebuffer_status)(GL_FRAMEBUFFER) != GL_FRAMEBUFFER_COMPLETE {
                return Err(err("FBO плоскости Y не завершён"));
            }
            (g.viewport)(0, 0, w as i32, h as i32);
            (g.use_program)(self.prog_y);
            (g.uniform1i)((g.get_uniform_location)(self.prog_y, c"src".as_ptr()), 0);
            (g.draw_arrays)(GL_TRIANGLES, 0, 3);

            // Плоскость цветности: w/2 × h/2.
            (g.framebuffer_texture_2d)(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_RECTANGLE, slot.tex_uv, 0);
            if (g.check_framebuffer_status)(GL_FRAMEBUFFER) != GL_FRAMEBUFFER_COMPLETE {
                return Err(err("FBO плоскости CbCr не завершён"));
            }
            (g.viewport)(0, 0, (w / 2) as i32, (h / 2) as i32);
            (g.use_program)(self.prog_uv);
            (g.uniform1i)((g.get_uniform_location)(self.prog_uv, c"src".as_ptr()), 0);
            (g.draw_arrays)(GL_TRIANGLES, 0, 3);

            // OpenGL и Metal делят IOSurface без неявной синхронизации: дожидаемся конца ЗАПИСИ до публикации. Это только
            // половина дела: что Metal уже закончил ЧТЕНИЕ этого буфера, гарантирует выбор буфера в `begin` (`super::ring`).
            (g.finish)();
            (g.bind_framebuffer)(GL_FRAMEBUFFER, 0);
        }
        let frame = PlaneFrame::PixelBuffer(SharedPixelBuffer { buffer: slot.buffer.clone(), slot: slot_index, generation: self.generation });
        self.ring.published(slot_index);
        Ok(frame)
    }
}

impl Drop for IoSurfaceSink {
    fn drop(&mut self) {
        unsafe {
            if CGLSetCurrentContext(self.ctx) == 0 {
                self.free_slots();
                let g = &self.gl;
                (g.delete_textures)(1, &self.rgb_tex);
                (g.delete_framebuffers)(1, &self.rgb_fbo);
                (g.delete_framebuffers)(1, &self.conv_fbo);
                (g.delete_vertex_arrays)(1, &self.vao);
                if self.prog_y != 0 {
                    (g.delete_program)(self.prog_y);
                }
                if self.prog_uv != 0 {
                    (g.delete_program)(self.prog_uv);
                }
                CGLSetCurrentContext(std::ptr::null_mut());
            }
            CGLDestroyContext(self.ctx);
        }
        let overdue = self.shared.fences.overdue_releases();
        if overdue > 0 {
            eprintln!("anilot-player: IOSurface: {overdue} раз буфер освобождён по MAX_HOLD_TICKS, хотя ОС считала его используемым");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::even;

    #[test]
    fn nv12_needs_even_dimensions() {
        assert_eq!(even(1), 2);
        assert_eq!(even(1919), 1920);
        assert_eq!(even(1080), 1080);
    }
}
