//! Нативные видеоповерхности desktop.
//!
//! GPUI рисует интерфейс собственным GPU-конвейером (Blade) и не умеет импортировать внешние
//! GL/D3D-текстуры, а копировать каждый кадр через CPU нельзя. Поэтому libmpv получает **нативное
//! дочернее окно** внутри окна AniLot (`--wid`): mpv рисует в него напрямую на GPU с аппаратным
//! декодированием, а GPUI размещает элементы управления рядом с прямоугольником видео.
//! (Нативное дочернее окно всегда поверх содержимого GPUI — «проблема воздушного пространства»,
//! поэтому панель управления не накладывается на видео, а стоит под ним.)
//!
//! * Windows — дочерний HWND (`user32`);
//! * Linux/X11 — дочернее окно Xlib (`libX11` загружается динамически);
//! * Linux/Wayland и macOS — встроенной поверхности нет: libmpv открывает собственное окно
//!   под управлением того же `PlayerController` ([`InitOptions::detached_window`]).

use crate::error::{PlayerError, Result};

/// Родительское окно приложения (получается из `raw-window-handle` GPUI).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeParent {
    Win32(isize),
    /// XID окна (из Xlib или XCB).
    X11(u64),
    Wayland,
    AppKit,
}

/// Прямоугольник в физических пикселях внутри клиентской области родителя.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

pub trait VideoSurface {
    /// Значение для `wid` mpv.
    fn wid(&self) -> i64;
    fn resize(&mut self, rect: Rect);
    fn set_visible(&mut self, visible: bool);
}

/// Создаёт дочернюю поверхность. `Err(Unsupported)` — нужно использовать отдельное окно libmpv.
pub fn create(parent: NativeParent, rect: Rect) -> Result<Box<dyn VideoSurface>> {
    match parent {
        #[cfg(windows)]
        NativeParent::Win32(hwnd) => Ok(Box::new(win32::Win32Surface::new(hwnd, rect)?)),
        #[cfg(all(
            unix,
            not(target_vendor = "apple"),
            not(target_os = "android"),
            feature = "dynamic"
        ))]
        NativeParent::X11(window) => Ok(Box::new(x11::X11Surface::new(window, rect)?)),
        other => Err(PlayerError::InvalidArgument(format!(
            "встроенная поверхность для {other:?} не поддерживается — используется окно libmpv"
        ))),
    }
}

#[cfg(windows)]
mod win32 {
    use super::*;
    use std::ffi::c_void;

    #[link(name = "user32")]
    extern "system" {
        fn CreateWindowExW(
            ex: u32,
            class: *const u16,
            name: *const u16,
            style: u32,
            x: i32,
            y: i32,
            w: i32,
            h: i32,
            parent: isize,
            menu: isize,
            inst: isize,
            param: *mut c_void,
        ) -> isize;
        fn SetWindowPos(
            hwnd: isize,
            after: isize,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            flags: u32,
        ) -> i32;
        fn ShowWindow(hwnd: isize, cmd: i32) -> i32;
        fn DestroyWindow(hwnd: isize) -> i32;
    }

    const WS_CHILD: u32 = 0x4000_0000;
    const WS_VISIBLE: u32 = 0x1000_0000;
    const WS_CLIPSIBLINGS: u32 = 0x0400_0000;
    const WS_CLIPCHILDREN: u32 = 0x0200_0000;
    const SWP_NOZORDER: u32 = 0x0004;
    const SWP_NOACTIVATE: u32 = 0x0010;

    pub struct Win32Surface {
        hwnd: isize,
    }

    impl Win32Surface {
        pub fn new(parent: isize, r: Rect) -> Result<Self> {
            let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
            let hwnd = unsafe {
                CreateWindowExW(
                    0,
                    class.as_ptr(),
                    std::ptr::null(),
                    WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | WS_CLIPCHILDREN,
                    r.x,
                    r.y,
                    r.w as i32,
                    r.h as i32,
                    parent,
                    0,
                    0,
                    std::ptr::null_mut(),
                )
            };
            if hwnd == 0 {
                return Err(PlayerError::Io(
                    "CreateWindowExW не создал дочернее окно".into(),
                ));
            }
            Ok(Self { hwnd })
        }
    }

    impl VideoSurface for Win32Surface {
        fn wid(&self) -> i64 {
            self.hwnd as i64
        }
        fn resize(&mut self, r: Rect) {
            unsafe {
                SetWindowPos(
                    self.hwnd,
                    0,
                    r.x,
                    r.y,
                    r.w as i32,
                    r.h as i32,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                )
            };
        }
        fn set_visible(&mut self, visible: bool) {
            unsafe { ShowWindow(self.hwnd, if visible { 5 } else { 0 }) };
        }
    }

    impl Drop for Win32Surface {
        fn drop(&mut self) {
            // Окно нужно уничтожить уже после `PlayerController::shutdown` (mpv освободил свой дочерний HWND).
            unsafe { DestroyWindow(self.hwnd) };
        }
    }
}

#[cfg(all(
    unix,
    not(target_vendor = "apple"),
    not(target_os = "android"),
    feature = "dynamic"
))]
mod x11 {
    use super::*;
    use std::ffi::{c_char, c_int, c_uint, c_ulong, c_void};

    type Display = *mut c_void;

    pub struct X11Surface {
        _lib: libloading::Library,
        display: Display,
        window: c_ulong,
        f: Fns,
    }

    struct Fns {
        map: unsafe extern "C" fn(Display, c_ulong) -> c_int,
        unmap: unsafe extern "C" fn(Display, c_ulong) -> c_int,
        move_resize: unsafe extern "C" fn(Display, c_ulong, c_int, c_int, c_uint, c_uint) -> c_int,
        destroy: unsafe extern "C" fn(Display, c_ulong) -> c_int,
        flush: unsafe extern "C" fn(Display) -> c_int,
        close: unsafe extern "C" fn(Display) -> c_int,
    }

    // Соединение Xlib используется только из потока интерфейса, в котором создано.
    unsafe impl Send for X11Surface {}

    impl X11Surface {
        pub fn new(parent: u64, r: Rect) -> Result<Self> {
            let lib = unsafe { libloading::Library::new("libX11.so.6") }
                .map_err(|e| PlayerError::Io(format!("libX11: {e}")))?;
            macro_rules! sym {
                ($n:literal) => {
                    *unsafe { lib.get($n) }.map_err(|e| PlayerError::Io(format!("libX11: {e}")))?
                };
            }
            let open: unsafe extern "C" fn(*const c_char) -> Display = sym!(b"XOpenDisplay\0");
            let create: unsafe extern "C" fn(
                Display,
                c_ulong,
                c_int,
                c_int,
                c_uint,
                c_uint,
                c_uint,
                c_ulong,
                c_ulong,
            ) -> c_ulong = sym!(b"XCreateSimpleWindow\0");
            let f = Fns {
                map: sym!(b"XMapWindow\0"),
                unmap: sym!(b"XUnmapWindow\0"),
                move_resize: sym!(b"XMoveResizeWindow\0"),
                destroy: sym!(b"XDestroyWindow\0"),
                flush: sym!(b"XFlush\0"),
                close: sym!(b"XCloseDisplay\0"),
            };
            let display = unsafe { open(std::ptr::null()) };
            if display.is_null() {
                return Err(PlayerError::Io(
                    "XOpenDisplay: нет подключения к X-серверу".into(),
                ));
            }
            let window = unsafe {
                create(
                    display,
                    parent as c_ulong,
                    r.x,
                    r.y,
                    r.w.max(1),
                    r.h.max(1),
                    0,
                    0,
                    0,
                )
            };
            unsafe {
                (f.map)(display, window);
                (f.flush)(display);
            }
            Ok(Self {
                _lib: lib,
                display,
                window,
                f,
            })
        }
    }

    impl VideoSurface for X11Surface {
        fn wid(&self) -> i64 {
            self.window as i64
        }
        fn resize(&mut self, r: Rect) {
            unsafe {
                (self.f.move_resize)(self.display, self.window, r.x, r.y, r.w.max(1), r.h.max(1));
                (self.f.flush)(self.display);
            }
        }
        fn set_visible(&mut self, visible: bool) {
            unsafe {
                if visible {
                    (self.f.map)(self.display, self.window)
                } else {
                    (self.f.unmap)(self.display, self.window)
                };
                (self.f.flush)(self.display);
            }
        }
    }

    impl Drop for X11Surface {
        fn drop(&mut self) {
            unsafe {
                (self.f.destroy)(self.display, self.window);
                (self.f.flush)(self.display);
                (self.f.close)(self.display);
            }
        }
    }
}
