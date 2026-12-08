//! Нативная видеоповерхность **под** окном приложения (Windows, X11).
//!
//! GPUI рисует интерфейс собственным GPU-конвейером и не умеет импортировать внешние GL/D3D-текстуры, а
//! копировать каждый кадр через CPU нельзя. Поэтому libmpv получает отдельное окно (`--wid`) и рисует в него
//! напрямую на GPU с аппаратным декодированием, а **окно GPUI стоит над ним и прозрачно в месте видео**.
//! Дочернее окно поверх swap-chain GPUI («воздушное пространство») не используется: видео не перекрывает
//! интерфейс, а элементы управления накладываются на него обычным альфа-смешиванием.
//!
//! * Windows — безрамочное окно `WS_POPUP`, без активации и без кнопки в панели задач; в Z-порядке стоит
//!   непосредственно под окном приложения;
//! * Linux/X11 — окно с `override_redirect` на корне экрана (`libX11` загружается динамически), в стопке окон
//!   стоит под рамкой окна приложения;
//! * Wayland и macOS — окна нет: кадры идут через render API в [`crate::plane`].
//!
//! Положение окна считается относительно клиентской области родителя; [`VideoSurface::resize`] вызывается при
//! каждой раскладке, а заодно возвращает окно на правильное место в Z-порядке (менеджер окон поднимает рамку
//! приложения при активации, а наше окно при этом остаётся позади прочих окон).

use crate::error::{PlayerError, Result};

/// Родительское окно приложения (получается из `raw-window-handle` GPUI).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeParent {
    Win32(isize),
    /// XID окна (из Xlib или XCB).
    X11(u64),
    /// `wl_display*` и `wl_surface*` окна GPUI (числами — чтобы тип оставался `Send`).
    Wayland { display: usize, surface: usize },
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
    /// Положение и размер; заодно восстанавливает Z-порядок «под родителем».
    fn resize(&mut self, rect: Rect);
    fn set_visible(&mut self, visible: bool);
}

/// Находит XID окна этого процесса (по `_NET_WM_PID` и заголовку) на X-сервере.
///
/// GPUI 0.2.x на X11 не реализует `HasWindowHandle` (`unimplemented!()` → паника), поэтому XID родителя
/// приходится искать самим: GPUI выставляет окну `_NET_WM_PID` и `_NET_WM_NAME`. `Ok(None)` — окно пока не найдено.
pub fn find_x11_window(pid: u32, title: &str) -> Result<Option<u64>> {
    #[cfg(all(unix, not(target_vendor = "apple"), not(target_os = "android"), feature = "dynamic"))]
    {
        x11::find_window(pid, title)
    }
    #[cfg(not(all(unix, not(target_vendor = "apple"), not(target_os = "android"), feature = "dynamic")))]
    {
        let _ = (pid, title);
        Ok(None)
    }
}

/// Создаёт нативную поверхность под окном. `Err(InvalidArgument)` — для этого родителя используется render API.
pub fn create(parent: NativeParent, rect: Rect) -> Result<Box<dyn VideoSurface>> {
    match parent {
        #[cfg(windows)]
        NativeParent::Win32(hwnd) => Ok(Box::new(win32::Win32Surface::new(hwnd, rect)?)),
        #[cfg(all(unix, not(target_vendor = "apple"), not(target_os = "android"), feature = "dynamic"))]
        NativeParent::X11(window) => Ok(Box::new(x11::X11Surface::new(window, rect)?)),
        other => Err(PlayerError::InvalidArgument(format!(
            "для {other:?} нет нативной поверхности под окном — кадры идут через render API (plane)"
        ))),
    }
}

#[cfg(windows)]
mod win32 {
    use super::*;
    use std::ffi::c_void;

    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }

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
        fn SetWindowPos(hwnd: isize, after: isize, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
        fn ShowWindow(hwnd: isize, cmd: i32) -> i32;
        fn DestroyWindow(hwnd: isize) -> i32;
        fn ClientToScreen(hwnd: isize, p: *mut Point) -> i32;
    }

    const WS_POPUP: u32 = 0x8000_0000;
    const WS_VISIBLE: u32 = 0x1000_0000;
    const WS_CLIPCHILDREN: u32 = 0x0200_0000;
    const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
    const WS_EX_NOACTIVATE: u32 = 0x0800_0000;
    const WS_EX_TRANSPARENT: u32 = 0x0000_0020;
    const SWP_NOACTIVATE: u32 = 0x0010;
    const SWP_SHOWWINDOW: u32 = 0x0040;

    pub struct Win32Surface {
        hwnd: isize,
        parent: isize,
        shown: bool,
    }

    impl Win32Surface {
        pub fn new(parent: isize, r: Rect) -> Result<Self> {
            let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
            let hwnd = unsafe {
                CreateWindowExW(
                    WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
                    class.as_ptr(),
                    std::ptr::null(),
                    WS_POPUP | WS_VISIBLE | WS_CLIPCHILDREN,
                    0,
                    0,
                    r.w.max(1) as i32,
                    r.h.max(1) as i32,
                    0, // без владельца: у owned-окна Z-порядок всегда выше владельца, а нам нужен ниже
                    0,
                    0,
                    std::ptr::null_mut(),
                )
            };
            if hwnd == 0 {
                return Err(PlayerError::Io("CreateWindowExW не создал окно видео".into()));
            }
            let mut s = Self { hwnd, parent, shown: true };
            s.resize(r);
            Ok(s)
        }
    }

    impl VideoSurface for Win32Surface {
        fn wid(&self) -> i64 {
            self.hwnd as i64
        }

        fn resize(&mut self, r: Rect) {
            let mut origin = Point { x: r.x, y: r.y };
            unsafe {
                ClientToScreen(self.parent, &mut origin);
                // `after = parent`: окно ставится сразу ПОД родителем в Z-порядке.
                SetWindowPos(
                    self.hwnd,
                    self.parent,
                    origin.x,
                    origin.y,
                    r.w.max(1) as i32,
                    r.h.max(1) as i32,
                    SWP_NOACTIVATE | if self.shown { SWP_SHOWWINDOW } else { 0 },
                );
            }
        }

        fn set_visible(&mut self, visible: bool) {
            self.shown = visible;
            unsafe { ShowWindow(self.hwnd, if visible { 4 } else { 0 }) }; // SW_SHOWNOACTIVATE / SW_HIDE
        }
    }

    impl Drop for Win32Surface {
        fn drop(&mut self) {
            // Окно нужно уничтожить уже после `PlayerController::shutdown` (mpv освободил свой дочерний HWND).
            unsafe { DestroyWindow(self.hwnd) };
        }
    }
}

#[cfg(all(unix, not(target_vendor = "apple"), not(target_os = "android"), feature = "dynamic"))]
mod x11 {
    use super::*;
    use std::ffi::{c_char, c_int, c_long, c_uint, c_ulong, c_void};

    type Display = *mut c_void;

    const CW_OVERRIDE_REDIRECT: c_ulong = 1 << 9;
    const CW_SIBLING: c_uint = 1 << 5;
    const CW_STACK_MODE: c_uint = 1 << 6;
    const STACK_BELOW: c_int = 1;

    #[repr(C)]
    struct SetWindowAttributes {
        background_pixmap: c_ulong,
        background_pixel: c_ulong,
        border_pixmap: c_ulong,
        border_pixel: c_ulong,
        bit_gravity: c_int,
        win_gravity: c_int,
        backing_store: c_int,
        backing_planes: c_ulong,
        backing_pixel: c_ulong,
        save_under: c_int,
        event_mask: c_long,
        do_not_propagate_mask: c_long,
        override_redirect: c_int,
        colormap: c_ulong,
        cursor: c_ulong,
    }

    #[repr(C)]
    struct WindowChanges {
        x: c_int,
        y: c_int,
        width: c_int,
        height: c_int,
        border_width: c_int,
        sibling: c_ulong,
        stack_mode: c_int,
    }

    struct Fns {
        map: unsafe extern "C" fn(Display, c_ulong) -> c_int,
        unmap: unsafe extern "C" fn(Display, c_ulong) -> c_int,
        move_resize: unsafe extern "C" fn(Display, c_ulong, c_int, c_int, c_uint, c_uint) -> c_int,
        configure: unsafe extern "C" fn(Display, c_ulong, c_uint, *mut WindowChanges) -> c_int,
        destroy: unsafe extern "C" fn(Display, c_ulong) -> c_int,
        flush: unsafe extern "C" fn(Display) -> c_int,
        close: unsafe extern "C" fn(Display) -> c_int,
        translate: unsafe extern "C" fn(Display, c_ulong, c_ulong, c_int, c_int, *mut c_int, *mut c_int, *mut c_ulong) -> c_int,
        query_tree: unsafe extern "C" fn(Display, c_ulong, *mut c_ulong, *mut c_ulong, *mut *mut c_ulong, *mut c_uint) -> c_int,
        free: unsafe extern "C" fn(*mut c_void) -> c_int,
    }

    /// Поиск окна процесса среди потомков корня (корень → рамка менеджера окон → клиентское окно).
    pub fn find_window(pid: u32, title: &str) -> Result<Option<u64>> {
        type GetProp = unsafe extern "C" fn(
            Display, c_ulong, c_ulong, c_long, c_long, c_int, c_ulong, *mut c_ulong, *mut c_int, *mut c_ulong, *mut c_ulong, *mut *mut u8,
        ) -> c_int;
        let lib = unsafe { libloading::Library::new("libX11.so.6") }.map_err(|e| PlayerError::Io(format!("libX11: {e}")))?;
        macro_rules! sym {
            ($n:literal) => {
                *unsafe { lib.get($n) }.map_err(|e| PlayerError::Io(format!("libX11: {e}")))?
            };
        }
        let open: unsafe extern "C" fn(*const c_char) -> Display = sym!(b"XOpenDisplay\0");
        let close: unsafe extern "C" fn(Display) -> c_int = sym!(b"XCloseDisplay\0");
        let default_root: unsafe extern "C" fn(Display) -> c_ulong = sym!(b"XDefaultRootWindow\0");
        let intern: unsafe extern "C" fn(Display, *const c_char, c_int) -> c_ulong = sym!(b"XInternAtom\0");
        let get_prop: GetProp = sym!(b"XGetWindowProperty\0");
        let query_tree: unsafe extern "C" fn(Display, c_ulong, *mut c_ulong, *mut c_ulong, *mut *mut c_ulong, *mut c_uint) -> c_int =
            sym!(b"XQueryTree\0");
        let free: unsafe extern "C" fn(*mut c_void) -> c_int = sym!(b"XFree\0");

        let display = unsafe { open(std::ptr::null()) };
        if display.is_null() {
            return Err(PlayerError::Io("XOpenDisplay: нет подключения к X-серверу".into()));
        }
        let root = unsafe { default_root(display) };
        let atom_pid = unsafe { intern(display, b"_NET_WM_PID\0".as_ptr() as *const c_char, 0) };
        let atom_name = unsafe { intern(display, b"_NET_WM_NAME\0".as_ptr() as *const c_char, 0) };
        let atom_utf8 = unsafe { intern(display, b"UTF8_STRING\0".as_ptr() as *const c_char, 0) };

        // Читает свойство окна: (формат, байты). Для формата 32 данные лежат как `c_long`.
        let prop = |w: c_ulong, atom: c_ulong, ty: c_ulong| -> Option<(c_int, Vec<u8>)> {
            let (mut actual, mut fmt, mut n, mut after) = (0 as c_ulong, 0 as c_int, 0 as c_ulong, 0 as c_ulong);
            let mut data: *mut u8 = std::ptr::null_mut();
            let rc = unsafe { get_prop(display, w, atom, 0, 256, 0, ty, &mut actual, &mut fmt, &mut n, &mut after, &mut data) };
            if rc != 0 || data.is_null() {
                return None;
            }
            let unit = match fmt {
                8 => 1,
                16 => 2,
                32 => std::mem::size_of::<c_long>(),
                _ => 0,
            };
            let out = if actual == 0 || unit == 0 { None } else { Some((fmt, unsafe { std::slice::from_raw_parts(data, n as usize * unit) }.to_vec())) };
            unsafe { free(data as *mut c_void) };
            out
        };
        let pid_of = |w: c_ulong| -> Option<u32> {
            let (fmt, b) = prop(w, atom_pid, 6 /* XA_CARDINAL */)?;
            if fmt != 32 || b.len() < std::mem::size_of::<c_long>() {
                return None;
            }
            let mut raw = [0u8; std::mem::size_of::<c_long>()];
            raw.copy_from_slice(&b[..std::mem::size_of::<c_long>()]);
            Some(c_long::from_ne_bytes(raw) as u32)
        };
        let name_of = |w: c_ulong| -> Option<String> {
            let (_, b) = prop(w, atom_name, atom_utf8)?;
            Some(String::from_utf8_lossy(&b).into_owned())
        };

        // Обход в ширину, глубина ≤ 4: менеджер окон оборачивает клиента в одну-две рамки.
        let mut level = vec![root];
        let mut any: Option<c_ulong> = None;
        let mut exact: Option<c_ulong> = None;
        'walk: for _ in 0..4 {
            let mut next = Vec::new();
            for w in level {
                let (mut r, mut par, mut kids, mut n) = (0, 0, std::ptr::null_mut(), 0);
                let ok = unsafe { query_tree(display, w, &mut r, &mut par, &mut kids, &mut n) };
                if ok == 0 || kids.is_null() {
                    continue;
                }
                let list: Vec<c_ulong> = unsafe { std::slice::from_raw_parts(kids, n as usize) }.to_vec();
                unsafe { free(kids as *mut c_void) };
                for k in list {
                    if pid_of(k) == Some(pid) {
                        any.get_or_insert(k);
                        if name_of(k).as_deref() == Some(title) {
                            exact = Some(k);
                            break 'walk;
                        }
                    }
                    next.push(k);
                }
            }
            if next.is_empty() {
                break;
            }
            level = next;
        }
        unsafe { close(display) };
        Ok(exact.or(any).map(|w| w as u64))
    }

    pub struct X11Surface {
        _lib: libloading::Library,
        display: Display,
        window: c_ulong,
        root: c_ulong,
        parent: c_ulong,
        f: Fns,
        visible: bool,
    }

    // Соединение Xlib используется только из потока интерфейса, в котором создано.
    unsafe impl Send for X11Surface {}

    impl X11Surface {
        pub fn new(parent: u64, r: Rect) -> Result<Self> {
            let lib = unsafe { libloading::Library::new("libX11.so.6") }.map_err(|e| PlayerError::Io(format!("libX11: {e}")))?;
            macro_rules! sym {
                ($n:literal) => {
                    *unsafe { lib.get($n) }.map_err(|e| PlayerError::Io(format!("libX11: {e}")))?
                };
            }
            let open: unsafe extern "C" fn(*const c_char) -> Display = sym!(b"XOpenDisplay\0");
            let default_root: unsafe extern "C" fn(Display) -> c_ulong = sym!(b"XDefaultRootWindow\0");
            let create: unsafe extern "C" fn(Display, c_ulong, c_int, c_int, c_uint, c_uint, c_uint, c_ulong, c_ulong) -> c_ulong =
                sym!(b"XCreateSimpleWindow\0");
            let change_attrs: unsafe extern "C" fn(Display, c_ulong, c_ulong, *mut SetWindowAttributes) -> c_int =
                sym!(b"XChangeWindowAttributes\0");
            let f = Fns {
                map: sym!(b"XMapWindow\0"),
                unmap: sym!(b"XUnmapWindow\0"),
                move_resize: sym!(b"XMoveResizeWindow\0"),
                configure: sym!(b"XConfigureWindow\0"),
                destroy: sym!(b"XDestroyWindow\0"),
                flush: sym!(b"XFlush\0"),
                close: sym!(b"XCloseDisplay\0"),
                translate: sym!(b"XTranslateCoordinates\0"),
                query_tree: sym!(b"XQueryTree\0"),
                free: sym!(b"XFree\0"),
            };
            let display = unsafe { open(std::ptr::null()) };
            if display.is_null() {
                return Err(PlayerError::Io("XOpenDisplay: нет подключения к X-серверу".into()));
            }
            let root = unsafe { default_root(display) };
            let window = unsafe { create(display, root, r.x, r.y, r.w.max(1), r.h.max(1), 0, 0, 0) };
            // Окно вне власти менеджера окон: он не рисует рамку и не переставляет его в стопке.
            let mut attrs: SetWindowAttributes = unsafe { std::mem::zeroed() };
            attrs.override_redirect = 1;
            unsafe { change_attrs(display, window, CW_OVERRIDE_REDIRECT, &mut attrs) };
            let mut s = Self { _lib: lib, display, window, root, parent: parent as c_ulong, f, visible: true };
            unsafe { (s.f.map)(display, window) };
            s.resize(r);
            Ok(s)
        }

        /// Верхнеуровневая рамка окна приложения (потомок корня): именно с ней сравнивается Z-порядок.
        fn frame(&self) -> c_ulong {
            let mut w = self.parent;
            for _ in 0..16 {
                let (mut root, mut par, mut kids, mut n) = (0, 0, std::ptr::null_mut(), 0);
                let ok = unsafe { (self.f.query_tree)(self.display, w, &mut root, &mut par, &mut kids, &mut n) };
                if !kids.is_null() {
                    unsafe { (self.f.free)(kids as *mut c_void) };
                }
                if ok == 0 || par == 0 || par == self.root {
                    return w;
                }
                w = par;
            }
            w
        }
    }

    impl VideoSurface for X11Surface {
        fn wid(&self) -> i64 {
            self.window as i64
        }

        fn resize(&mut self, r: Rect) {
            unsafe {
                // Координаты клиентской области родителя → корень экрана.
                let (mut x, mut y, mut child) = (0, 0, 0);
                (self.f.translate)(self.display, self.parent, self.root, r.x, r.y, &mut x, &mut y, &mut child);
                (self.f.move_resize)(self.display, self.window, x, y, r.w.max(1), r.h.max(1));
                // Сразу под рамкой приложения.
                let mut ch = WindowChanges { x: 0, y: 0, width: 0, height: 0, border_width: 0, sibling: self.frame(), stack_mode: STACK_BELOW };
                (self.f.configure)(self.display, self.window, CW_SIBLING | CW_STACK_MODE, &mut ch);
                (self.f.flush)(self.display);
            }
        }

        fn set_visible(&mut self, visible: bool) {
            self.visible = visible;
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
