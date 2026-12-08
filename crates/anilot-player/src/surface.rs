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
//! * Linux/X11 — окно на корне экрана (`libX11` загружается динамически), в стопке окон стоит под рамкой окна
//!   приложения. Режим зависит от менеджера окон (`ANILOT_X11_UNDERLAY=managed|override`): `override_redirect` с
//!   собственным Z-порядком — по умолчанию; обычное окно без рамки — для Mutter/Muffin (GNOME, Cinnamon, Budgie,
//!   Pantheon), который рисует override-redirect окна выше всех остальных: оно стоит в обычном слое сразу под окном
//!   приложения (не в слое «снизу» — тогда оно оказалось бы под всеми окнами), порядок держит `sync`;
//! * Wayland и macOS — окна нет: кадры идут через render API в [`crate::plane`].
//!
//! Подложка не принимает мышь: на X11 у неё пустая область ввода (XShape, `libXext`), так что клик по видео всегда
//! доходит до окна приложения, даже если менеджер окон на миг поднял подложку над ним.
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
    /// Периодическая подгонка подложки под окно приложения (X11: окно передвинули, сменили рабочий стол, сбили стопку).
    fn sync(&mut self) {}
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
    use std::time::{Duration, Instant};

    type Display = *mut c_void;

    const CW_OVERRIDE_REDIRECT: c_ulong = 1 << 9;
    const CW_SIBLING: c_uint = 1 << 5;
    const CW_STACK_MODE: c_uint = 1 << 6;
    const STACK_BELOW: c_int = 1;

    /// Не чаще этого интервала подложку возвращают на место (см. `X11Surface::keep_under_app`).
    const RESTACK_RETRY: Duration = Duration::from_millis(400);
    /// Сколько попыток подряд без результата, прежде чем признать, что менеджер окон порядок окон не меняет.
    /// Шесть попыток (≈2,4 с): Muffin/Mutter после выхода из полноэкранного режима и смены рабочего стола применяют
    /// запрос порядка не с первого раза, а три попытки слишком быстро отправляли подложку в слой «снизу».
    const RESTACK_ATTEMPTS: u32 = 6;
    /// Маска событий подложки: нажатие кнопки мыши (`ButtonPressMask`) и тип события `ButtonPress`.
    const BUTTON_PRESS_MASK: c_long = 1 << 2;
    const BUTTON_PRESS: c_int = 4;
    /// Сколько раз подряд подгоняется окно, которое менеджер окон упорно ставит не туда, прежде чем перейти на
    /// редкие повторы (раз в `DRIFT_RETRY`): иначе менеджер окон и мы бесконечно перетягивали бы окно друг у друга.
    const DRIFT_FIXES: u32 = 5;
    const DRIFT_RETRY: Duration = Duration::from_millis(1000);
    /// Минимальная пауза между двумя подгонками подряд: менеджер окон отвечает на `XMoveResizeWindow` не мгновенно, и
    /// повтор до его ответа даёт лишний `ConfigureNotify` (а mpv на каждый перестраивает вывод — видео дёргается).
    const DRIFT_SETTLE: Duration = Duration::from_millis(300);
    /// Сколько ждём ответа менеджера окон на запрос «снять состояние» (`clear_wm_states`), прежде чем повторить его.
    /// Запрос асинхронный: пока WM не ответил, повторная отправка и принудительное `XMoveResizeWindow` только
    /// перебивают друг друга (WM применяет состояние позже и снова растягивает окно — подложка «пляшет»).
    const WM_REPLY_WAIT: Duration = Duration::from_millis(400);
    /// Сколько запросов подряд отправляем с ожиданием ответа; дальше WM считается глухим к ним и запрос
    /// повторяется редко (`WM_CLEAR_RETRY`), не блокируя размещение окна.
    const WM_CLEAR_TRIES: u32 = 4;
    const WM_CLEAR_RETRY: Duration = Duration::from_millis(2000);
    /// XShape: область ввода окна (`ShapeInput`) и операция «заменить» (`ShapeSet`).
    const SHAPE_INPUT: c_int = 2;
    const SHAPE_SET: c_int = 0;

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

    /// `XClientMessageEvent` (формат 32); `XEvent` — объединение размером 24 `long`.
    #[allow(dead_code)]
    #[repr(C)]
    struct ClientMessageEvent {
        kind: c_int,
        serial: c_ulong,
        send_event: c_int,
        display: Display,
        window: c_ulong,
        message_type: c_ulong,
        format: c_int,
        data: [c_long; 5],
    }

    /// Атомы EWMH для слежения за стопкой окон (заполняются только в `Mode::Managed`).
    #[derive(Clone, Copy, Default)]
    struct Atoms {
        client_list_stacking: c_ulong,
        active_window: c_ulong,
        current_desktop: c_ulong,
        wm_state: c_ulong,
        wm_state_hidden: c_ulong,
        wm_state_below: c_ulong,
        wm_state_fullscreen: c_ulong,
        wm_state_max_vert: c_ulong,
        wm_state_max_horz: c_ulong,
    }

    /// Результат `clear_wm_states`.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum WmStates {
        /// Снимать нечего.
        Clean,
        /// Запрос отправлен (или ещё не истёк срок ожидания ответа): окно пока не трогаем.
        Pending,
        /// Менеджер окон ответил — состояния сняты, положение нужно применить заново.
        Cleared,
        /// Окно приложения во весь экран, и менеджер окон сам сделал подложку полноэкранной: геометрией владеет он.
        /// Состояние не снимается и положение не навязывается — иначе WM и мы бесконечно перебиваем друг друга.
        Fullscreen,
    }

    /// Что делать при `VideoSurface::resize`.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum ResizeStep {
        /// Ничего: прямоугольник тот же, окно уже стоит. Положение и стопку сверяет `sync` раз в 100 мс.
        Skip,
        /// Запомнить прямоугольник, но окну его не навязывать (геометрией владеет менеджер окон).
        Remember,
        /// Применить положение.
        Place,
    }

    /// `resize` зовут при каждой раскладке интерфейса, а в полном экране кадры идут ~60 раз в секунду. Каждый
    /// `XMoveResizeWindow` обычного окна — это `ConfigureRequest` менеджеру окон (Muffin/Mutter), и тот отвечает
    /// синтетическим `ConfigureNotify`, даже когда ничего не изменилось: mpv на каждый такой ответ перестраивает
    /// поверхность вывода, и видео дёргается. Поэтому повторять нужно только реальные изменения.
    fn resize_step(prev: Rect, next: Rect, placed: bool, wm_fullscreen: bool) -> ResizeStep {
        if prev == next && placed {
            ResizeStep::Skip
        } else if wm_fullscreen {
            ResizeStep::Remember
        } else {
            ResizeStep::Place
        }
    }

    /// Можно ли ещё раз подогнать окно, которое менеджер окон поставил не туда, куда просили.
    ///
    /// Muffin/Mutter в полном экране могут сами ограничить окно (рабочая область, «почти полноэкранное» окно) и
    /// держать его чуть иным, чем мы просим. Раньше подгонка при этом повторялась раз в секунду бесконечно — каждый
    /// повтор это `ConfigureNotify` и перестройка вывода mpv, то есть регулярный рывок. Теперь: между подгонками
    /// выдерживается пауза `DRIFT_SETTLE`, а когда бюджет `DRIFT_FIXES` исчерпан, в полном экране подложку больше
    /// не трогаем (геометрия снова проверяется, как только изменится прямоугольник видео).
    fn drift_fix_allowed(fixes: u32, since_last: Option<Duration>, app_fullscreen: bool) -> bool {
        if since_last.is_some_and(|el| el < DRIFT_SETTLE) {
            return false;
        }
        if fixes < DRIFT_FIXES {
            return true;
        }
        !app_fullscreen && since_last.map_or(true, |el| el >= DRIFT_RETRY)
    }

    /// Какие окна активировать, чтобы вернуть подложку под окно приложения.
    /// `(поднять подложку, поднять приложение)`. В полном экране окно приложения закрывает весь экран, и порядок
    /// остальных окон не виден: поднимать подложку «на мгновение наверх» нельзя — она закрыла бы интерфейс (вспышка
    /// кадра без элементов управления) и дёрнула фокус. Достаточно поднять приложение над подложкой.
    fn restack_plan(app_fullscreen: bool) -> (bool, bool) {
        (!app_fullscreen, true)
    }

    /// Какие состояния подложки нужно снять: `(весь экран, развёрнуто)`. Пока приложение само на весь экран, полноэкранная
    /// подложка нормальна — снимать её нельзя (иначе менеджер окон тут же вернёт состояние, а окно будет «плясать»).
    fn states_to_clear(app_fullscreen: bool, video_fullscreen: bool, video_maximized: bool) -> (bool, bool) {
        (video_fullscreen && !app_fullscreen, video_maximized)
    }

    /// Что делать с запросом на снятие состояний при очередном тике.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum ClearStep {
        /// Ждём ответа WM.
        Wait,
        /// WM не отвечает, повтор ещё рано: размещение окна не блокируем.
        Skip,
        /// Отправить (повторить) запрос.
        Send,
    }

    fn clear_exhausted(tries: u32) -> bool {
        tries > WM_CLEAR_TRIES
    }

    fn clear_step(tries: u32, since_last: Option<Duration>) -> ClearStep {
        match since_last {
            Some(el) if !clear_exhausted(tries) && el < WM_REPLY_WAIT => ClearStep::Wait,
            Some(el) if clear_exhausted(tries) && el < WM_CLEAR_RETRY => ClearStep::Skip,
            _ => ClearStep::Send,
        }
    }

    /// XShape из `libXext`: пустая область ввода делает подложку «прозрачной» для мыши.
    struct Shape {
        _lib: libloading::Library,
        query: unsafe extern "C" fn(Display, *mut c_int, *mut c_int) -> c_int,
        combine: unsafe extern "C" fn(Display, c_ulong, c_int, c_int, c_int, *mut c_void, c_int, c_int, c_int),
    }

    fn load_shape() -> Option<Shape> {
        let lib = unsafe { libloading::Library::new("libXext.so.6") }.ok()?;
        let query = *unsafe { lib.get::<unsafe extern "C" fn(Display, *mut c_int, *mut c_int) -> c_int>(b"XShapeQueryExtension\0") }.ok()?;
        let combine = *unsafe {
            lib.get::<unsafe extern "C" fn(Display, c_ulong, c_int, c_int, c_int, *mut c_void, c_int, c_int, c_int)>(b"XShapeCombineRectangles\0")
        }
        .ok()?;
        Some(Shape { _lib: lib, query, combine })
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
        intern: unsafe extern "C" fn(Display, *const c_char, c_int) -> c_ulong,
        change_prop: unsafe extern "C" fn(Display, c_ulong, c_ulong, c_ulong, c_int, c_int, *const u8, c_int) -> c_int,
        send_event: unsafe extern "C" fn(Display, c_ulong, c_int, c_long, *mut c_void) -> c_int,
        get_prop: GetPropFn,
        get_geometry: unsafe extern "C" fn(Display, c_ulong, *mut c_ulong, *mut c_int, *mut c_int, *mut c_uint, *mut c_uint, *mut c_uint, *mut c_uint) -> c_int,
        select_input: unsafe extern "C" fn(Display, c_ulong, c_long) -> c_int,
        pending: unsafe extern "C" fn(Display) -> c_int,
        next_event: unsafe extern "C" fn(Display, *mut c_long) -> c_int,
    }

    /// Окно видео вписывается в клиентскую область родителя: после выхода из полноэкранного режима прямоугольник
    /// интерфейса может на момент раскладки оставаться «полноэкранным», а окно приложения уже стало меньше.
    fn clamp_to_parent(r: Rect, parent_w: u32, parent_h: u32) -> (u32, u32) {
        let fit = |size: u32, origin: i32, limit: u32| -> u32 {
            let room = (limit as i64 - origin as i64).max(1) as u64;
            (size.max(1) as u64).min(room) as u32
        };
        (fit(r.w, r.x, parent_w), fit(r.h, r.y, parent_h))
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

    /// Как именно окно видео оказывается под окном приложения.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Mode {
        /// `override_redirect` на корне, Z-порядок задаём сами (`XConfigureWindow` «ниже рамки приложения»).
        /// Работает там, где композитор уважает порядок окон X-сервера (KWin, xfwm4, Openbox, i3, без композитора).
        Override,
        /// Обычное окно под управлением менеджера окон: без рамки, вне панели задач, в обычном слое. Стоит сразу под
        /// окном приложения: порядок держит `X11Surface::keep_under_app` (слой «снизу» спрятал бы видео под ВСЕ окна,
        /// и в прозрачной «дыре» интерфейса были бы видны чужие окна). Нужен для Mutter/Muffin (GNOME, Cinnamon,
        /// Budgie, Pantheon): они рисуют ВСЕ override-redirect окна выше любых обычных окон независимо от порядка
        /// в X-сервере — видео закрывало бы интерфейс целиком.
        Managed,
    }

    /// Режим по имени менеджера окон; `ANILOT_X11_UNDERLAY=managed|override` переопределяет выбор.
    fn pick_mode(wm: Option<&str>) -> Mode {
        match std::env::var("ANILOT_X11_UNDERLAY").ok().as_deref() {
            Some("managed") => return Mode::Managed,
            Some("override") => return Mode::Override,
            _ => {}
        }
        let name = wm.unwrap_or("").to_lowercase();
        const HOISTS_OVERRIDE_REDIRECT: [&str; 6] = ["mutter", "gnome shell", "muffin", "gala", "budgie", "cinnamon"];
        if HOISTS_OVERRIDE_REDIRECT.iter().any(|k| name.contains(k)) {
            Mode::Managed
        } else {
            Mode::Override
        }
    }

    type GetPropFn = unsafe extern "C" fn(
        Display, c_ulong, c_ulong, c_long, c_long, c_int, c_ulong, *mut c_ulong, *mut c_int, *mut c_ulong, *mut c_ulong, *mut *mut u8,
    ) -> c_int;

    /// Читает свойство окна: (формат, байты). Для формата 32 данные лежат как `c_long`.
    fn read_prop(f: &Fns, display: Display, w: c_ulong, atom: c_ulong, ty: c_ulong) -> Option<(c_int, Vec<u8>)> {
        let (mut actual, mut fmt, mut n, mut after) = (0 as c_ulong, 0 as c_int, 0 as c_ulong, 0 as c_ulong);
        let mut data: *mut u8 = std::ptr::null_mut();
        let rc = unsafe { (f.get_prop)(display, w, atom, 0, 256, 0, ty, &mut actual, &mut fmt, &mut n, &mut after, &mut data) };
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
        unsafe { (f.free)(data as *mut c_void) };
        out
    }

    fn first_long(bytes: &[u8]) -> Option<c_long> {
        let n = std::mem::size_of::<c_long>();
        if bytes.len() < n {
            return None;
        }
        let mut raw = [0u8; std::mem::size_of::<c_long>()];
        raw.copy_from_slice(&bytes[..n]);
        Some(c_long::from_ne_bytes(raw))
    }

    /// Читает массив `c_long` (свойство формата 32), например список окон `_NET_CLIENT_LIST_STACKING`.
    fn read_longs(f: &Fns, display: Display, w: c_ulong, atom: c_ulong, ty: c_ulong) -> Option<Vec<c_long>> {
        let (fmt, bytes) = read_prop(f, display, w, atom, ty)?;
        if fmt != 32 {
            return None;
        }
        let n = std::mem::size_of::<c_long>();
        Some(
            bytes
                .chunks_exact(n)
                .map(|chunk| {
                    let mut raw = [0u8; std::mem::size_of::<c_long>()];
                    raw.copy_from_slice(chunk);
                    c_long::from_ne_bytes(raw)
                })
                .collect(),
        )
    }

    /// Имя менеджера окон (`_NET_SUPPORTING_WM_CHECK` → `_NET_WM_NAME`). `None` — менеджера окон нет или он не EWMH.
    fn wm_name(f: &Fns, display: Display, root: c_ulong) -> Option<String> {
        let atom = |name: &[u8], only_if_exists: c_int| unsafe { (f.intern)(display, name.as_ptr() as *const c_char, only_if_exists) };
        let check = atom(b"_NET_SUPPORTING_WM_CHECK\0", 1);
        if check == 0 {
            return None;
        }
        let (fmt, bytes) = read_prop(f, display, root, check, 33 /* XA_WINDOW */)?;
        let wm_window = if fmt == 32 { first_long(&bytes)? as c_ulong } else { return None };
        let (name, utf8) = (atom(b"_NET_WM_NAME\0", 1), atom(b"UTF8_STRING\0", 1));
        if name == 0 || utf8 == 0 {
            return None;
        }
        let (_, raw) = read_prop(f, display, wm_window, name, utf8)?;
        Some(String::from_utf8_lossy(&raw).into_owned())
    }

    pub struct X11Surface {
        _lib: libloading::Library,
        display: Display,
        window: c_ulong,
        root: c_ulong,
        parent: c_ulong,
        f: Fns,
        visible: bool,
        mode: Mode,
        /// Последний запрошенный прямоугольник (в координатах клиентской области родителя).
        rect: Rect,
        /// Последнее применённое положение на экране: x, y, ширина, высота.
        placed: Option<(i32, i32, u32, u32)>,
        /// Рабочий стол, на котором мы поставили окно видео (только `Mode::Managed`).
        desktop: Option<c_long>,
        /// Атомы EWMH для слежения за стопкой окон (`Mode::Managed`).
        atoms: Atoms,
        /// Окно приложения свёрнуто, подложка снята с экрана (`Mode::Managed`).
        minimized: bool,
        /// Время последней попытки вернуть подложку под окно приложения и число попыток подряд без результата.
        restack_at: Option<Instant>,
        restack_attempts: u32,
        /// Запасной вариант: менеджер окон не меняет порядок окон — подложка уходит в слой «снизу».
        below_layer: bool,
        /// Сколько раз подряд окно подгонялось из-за расхождения с запрошенным положением и когда в последний раз.
        drift_fixes: u32,
        drift_at: Option<Instant>,
        /// Менеджер окон держит подложку в полном экране вместе с приложением и сам задаёт её геометрию (`Mode::Managed`).
        wm_fullscreen: bool,
        /// Запрос `clear_wm_states` ждёт ответа WM: время последней отправки и число отправок подряд.
        wm_clear_at: Option<Instant>,
        wm_clear_tries: u32,
        /// XShape: у подложки пустая область ввода — мышь проходит сквозь неё к окну приложения (клик не «проглатывается»).
        shape: Option<Shape>,
        passthrough: bool,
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
                intern: sym!(b"XInternAtom\0"),
                change_prop: sym!(b"XChangeProperty\0"),
                send_event: sym!(b"XSendEvent\0"),
                get_prop: sym!(b"XGetWindowProperty\0"),
                get_geometry: sym!(b"XGetGeometry\0"),
                select_input: sym!(b"XSelectInput\0"),
                pending: sym!(b"XPending\0"),
                next_event: sym!(b"XNextEvent\0"),
            };
            let display = unsafe { open(std::ptr::null()) };
            if display.is_null() {
                return Err(PlayerError::Io("XOpenDisplay: нет подключения к X-серверу".into()));
            }
            let root = unsafe { default_root(display) };
            let wm = wm_name(&f, display, root);
            let mode = pick_mode(wm.as_deref());
            eprintln!("anilot: X11-подложка видео, режим {mode:?} (менеджер окон: {})", wm.as_deref().unwrap_or("не определён"));
            let window = unsafe { create(display, root, r.x, r.y, r.w.max(1), r.h.max(1), 0, 0, 0) };
            if mode == Mode::Override {
                // Окно вне власти менеджера окон: он не рисует рамку и не переставляет его в стопке.
                let mut attrs: SetWindowAttributes = unsafe { std::mem::zeroed() };
                attrs.override_redirect = 1;
                unsafe { change_attrs(display, window, CW_OVERRIDE_REDIRECT, &mut attrs) };
            }
            let mut s = Self {
                _lib: lib,
                display,
                window,
                root,
                parent: parent as c_ulong,
                f,
                visible: true,
                mode,
                rect: r,
                placed: None,
                desktop: None,
                atoms: Atoms::default(),
                minimized: false,
                restack_at: None,
                restack_attempts: 0,
                below_layer: false,
                drift_fixes: 0,
                drift_at: None,
                wm_fullscreen: false,
                wm_clear_at: None,
                wm_clear_tries: 0,
                shape: load_shape(),
                passthrough: false,
            };
            // Атомы нужны в обоих режимах: по ним снимаются состояния «весь экран» и возвращается фокус приложению.
            s.atoms = s.intern_atoms();
            if mode == Mode::Managed {
                s.desktop = s.app_desktop();
                unsafe { s.setup_managed(r) };
            } else {
                unsafe { s.forbid_focus() };
            }
            // Подложка не должна «съедать» клики: пустая область ввода (XShape) отдаёт их окну под ней, то есть
            // приложению, даже если менеджер окон на миг поднял подложку над ним.
            s.passthrough = s.make_input_transparent();
            if s.passthrough {
                eprintln!("anilot: X11-подложка пропускает мышь сквозь себя (XShape)");
            } else {
                // Без XShape остаётся запасной путь: нажатие по подложке возвращает активность приложению (`on_click`).
                unsafe { (s.f.select_input)(display, window, BUTTON_PRESS_MASK) };
            }
            unsafe { (s.f.map)(display, window) };
            s.place(true);
            Ok(s)
        }

        /// Пустая область ввода (`ShapeInput`): окно не получает ни нажатий, ни движений мыши — они уходят окну ниже в
        /// стопке. Раньше клик по видео, попавший на поднятую менеджером окон подложку, пропадал: подложка его
        /// получала, а приложение — нет. `false` — XShape недоступен.
        fn make_input_transparent(&self) -> bool {
            let Some(shape) = &self.shape else { return false };
            let (mut event_base, mut error_base) = (0, 0);
            unsafe {
                if (shape.query)(self.display, &mut event_base, &mut error_base) == 0 {
                    return false;
                }
                // Ноль прямоугольников = пустая область; указатель не нулевой на всякий случай.
                let mut none = [0i16; 4];
                (shape.combine)(self.display, self.window, SHAPE_INPUT, 0, 0, none.as_mut_ptr() as *mut c_void, 0, SHAPE_SET, 0);
                (self.f.flush)(self.display);
            }
            true
        }

        unsafe fn atom(&self, name: &[u8]) -> c_ulong {
            (self.f.intern)(self.display, name.as_ptr() as *const c_char, 0)
        }

        unsafe fn set32(&self, prop: c_ulong, ty: c_ulong, vals: &[c_long]) {
            (self.f.change_prop)(self.display, self.window, prop, ty, 32, 0, vals.as_ptr() as *const u8, vals.len() as c_int);
        }

        unsafe fn set8(&self, prop: c_ulong, ty: c_ulong, bytes: &[u8]) {
            (self.f.change_prop)(self.display, self.window, prop, ty, 8, 0, bytes.as_ptr(), bytes.len() as c_int);
        }

        /// Запрещает окну видео принимать фокус ввода (ICCCM 4.1.7, «No Input»): `WM_HINTS.input = False` и нет
        /// `WM_TAKE_FOCUS` в `WM_PROTOCOLS`, а `_NET_WM_USER_TIME = 0` просит не активировать окно при показе. Ввод идёт
        /// только в окно приложения, иначе пропадает клавиатура плеера. Свойства стираются при каждом скрытии окна
        /// менеджером, поэтому вызывается и при повторном показе.
        unsafe fn forbid_focus(&self) {
            const XA_ATOM: c_ulong = 4;
            const XA_CARDINAL: c_ulong = 6;
            const XA_WM_HINTS: c_ulong = 35;
            const INPUT_HINT: c_long = 1;
            const STATE_HINT: c_long = 2;
            const NORMAL_STATE: c_long = 1;
            // `XWMHints`: flags, input, initial_state, icon_pixmap, icon_window, icon_x, icon_y, icon_mask, window_group.
            let mut wm_hints = [0 as c_long; 9];
            wm_hints[0] = INPUT_HINT | STATE_HINT;
            wm_hints[1] = 0; // input = False
            wm_hints[2] = NORMAL_STATE;
            self.set32(XA_WM_HINTS, XA_WM_HINTS, &wm_hints);
            // Пустой список протоколов: ни `WM_TAKE_FOCUS`, ни `WM_DELETE_WINDOW`.
            self.set32(self.atom(b"WM_PROTOCOLS\0"), XA_ATOM, &[]);
            self.set32(self.atom(b"_NET_WM_USER_TIME\0"), XA_CARDINAL, &[0]);
        }

        /// Свойства окна до `XMapWindow`: менеджер окон читает их при показе.
        unsafe fn setup_managed(&self, r: Rect) {
            const XA_ATOM: c_ulong = 4;
            const XA_CARDINAL: c_ulong = 6;
            const XA_STRING: c_ulong = 31;
            const XA_WM_NAME: c_ulong = 39;
            const XA_WM_NORMAL_HINTS: c_ulong = 40;
            const XA_WM_SIZE_HINTS: c_ulong = 41;
            const XA_WM_CLASS: c_ulong = 67;

            // Обычный тип окна в обычном слое: окно видео должно стоять в стопке сразу под окном приложения. Слой
            // «снизу» (`_NET_WM_STATE_BELOW`) спрятал бы его под ВСЕ окна, и в прозрачной «дыре» интерфейса были бы
            // видны чужие окна вместо видео. Порядок держит `keep_under_app`; слой «снизу» — только запасной вариант
            // (`below_layer`). Вне панели задач, переключателя окон и обзора.
            self.set32(self.atom(b"_NET_WM_WINDOW_TYPE\0"), XA_ATOM, &[self.atom(b"_NET_WM_WINDOW_TYPE_NORMAL\0") as c_long]);
            let mut state = vec![
                self.atom(b"_NET_WM_STATE_SKIP_TASKBAR\0") as c_long,
                self.atom(b"_NET_WM_STATE_SKIP_PAGER\0") as c_long,
            ];
            if self.below_layer {
                state.push(self.atom(b"_NET_WM_STATE_BELOW\0") as c_long);
            }
            self.set32(self.atom(b"_NET_WM_STATE\0"), XA_ATOM, &state);
            // Без рамки и заголовка (`_MOTIF_WM_HINTS`: flags = MWM_HINTS_DECORATIONS, decorations = 0).
            let motif = self.atom(b"_MOTIF_WM_HINTS\0");
            self.set32(motif, motif, &[2, 0, 0, 0, 0]);
            // Фокус не берёт: ввод идёт только в окно приложения (иначе пропадёт клавиатура плеера).
            self.forbid_focus();
            // Положение и размер задаёт программа (USPosition | USSize | PPosition | PSize).
            let mut hints = [0 as c_long; 18];
            hints[0] = 1 | 2 | 4 | 8;
            hints[3] = r.w.max(1) as c_long;
            hints[4] = r.h.max(1) as c_long;
            self.set32(XA_WM_NORMAL_HINTS, XA_WM_SIZE_HINTS, &hints);
            // Имя и класс — для правил в тайловых менеджерах окон. `_NET_WM_PID` намеренно не ставится:
            // `find_window` ищет окно приложения по PID и не должен принять за него подложку.
            self.set8(self.atom(b"_NET_WM_NAME\0"), self.atom(b"UTF8_STRING\0"), b"AniLot video");
            self.set8(XA_WM_NAME, XA_STRING, b"AniLot video");
            self.set8(XA_WM_CLASS, XA_STRING, b"anilot-video\0AniLot\0");
            if let Some(d) = self.desktop {
                self.set32(self.atom(b"_NET_WM_DESKTOP\0"), XA_CARDINAL, &[d]);
            }
        }

        /// Рабочий стол окна приложения (`_NET_WM_DESKTOP`).
        fn app_desktop(&self) -> Option<c_long> {
            let atom = unsafe { self.atom(b"_NET_WM_DESKTOP\0") };
            let (fmt, bytes) = read_prop(&self.f, self.display, self.parent, atom, 6 /* XA_CARDINAL */)?;
            if fmt == 32 {
                first_long(&bytes)
            } else {
                None
            }
        }

        /// Просит менеджер окон перенести окно видео на рабочий стол `desktop` (EWMH `_NET_WM_DESKTOP`).
        fn move_to_desktop(&self, desktop: c_long) {
            #[repr(C)]
            struct ClientMessage {
                kind: c_int,
                serial: c_ulong,
                send_event: c_int,
                display: Display,
                window: c_ulong,
                message_type: c_ulong,
                format: c_int,
                data: [c_long; 5],
            }
            const CLIENT_MESSAGE: c_int = 33;
            const SUBSTRUCTURE_NOTIFY_REDIRECT: c_long = (1 << 19) | (1 << 20);
            unsafe {
                // `XEvent` — объединение размером 24 `long`.
                let mut event = [0 as c_long; 24];
                std::ptr::write(
                    event.as_mut_ptr() as *mut ClientMessage,
                    ClientMessage {
                        kind: CLIENT_MESSAGE,
                        serial: 0,
                        send_event: 1,
                        display: self.display,
                        window: self.window,
                        message_type: self.atom(b"_NET_WM_DESKTOP\0"),
                        format: 32,
                        data: [desktop, 1, 0, 0, 0],
                    },
                );
                (self.f.send_event)(self.display, self.root, 0, SUBSTRUCTURE_NOTIFY_REDIRECT, event.as_mut_ptr() as *mut c_void);
                (self.f.flush)(self.display);
            }
        }

        /// Запрос менеджеру окон от имени панели: сообщение корню (EWMH), как у переключателей окон.
        unsafe fn root_message(&self, window: c_ulong, message_type: c_ulong, data: [c_long; 5]) {
            const CLIENT_MESSAGE: c_int = 33;
            const SUBSTRUCTURE_NOTIFY_REDIRECT: c_long = (1 << 19) | (1 << 20);
            // `XEvent` — объединение размером 24 `long`.
            let mut event = [0 as c_long; 24];
            std::ptr::write(
                event.as_mut_ptr() as *mut ClientMessageEvent,
                ClientMessageEvent { kind: CLIENT_MESSAGE, serial: 0, send_event: 1, display: self.display, window, message_type, format: 32, data },
            );
            (self.f.send_event)(self.display, self.root, 0, SUBSTRUCTURE_NOTIFY_REDIRECT, event.as_mut_ptr() as *mut c_void);
        }

        /// Атомы EWMH, нужные для слежения за стопкой окон.
        fn intern_atoms(&self) -> Atoms {
            unsafe {
                Atoms {
                    client_list_stacking: self.atom(b"_NET_CLIENT_LIST_STACKING\0"),
                    active_window: self.atom(b"_NET_ACTIVE_WINDOW\0"),
                    current_desktop: self.atom(b"_NET_CURRENT_DESKTOP\0"),
                    wm_state: self.atom(b"_NET_WM_STATE\0"),
                    wm_state_hidden: self.atom(b"_NET_WM_STATE_HIDDEN\0"),
                    wm_state_below: self.atom(b"_NET_WM_STATE_BELOW\0"),
                    wm_state_fullscreen: self.atom(b"_NET_WM_STATE_FULLSCREEN\0"),
                    wm_state_max_vert: self.atom(b"_NET_WM_STATE_MAXIMIZED_VERT\0"),
                    wm_state_max_horz: self.atom(b"_NET_WM_STATE_MAXIMIZED_HORZ\0"),
                }
            }
        }

        /// Забирает накопленные события окна видео; `true` — по нему кликнули. Очередь событий соединения нужно
        /// разбирать в любом случае, иначе она росла бы без конца.
        fn pump_events(&mut self) -> bool {
            let mut clicked = false;
            unsafe {
                while (self.f.pending)(self.display) > 0 {
                    // `XEvent` — объединение размером 24 `long`; первое поле — `int type`.
                    let mut event = [0 as c_long; 24];
                    (self.f.next_event)(self.display, event.as_mut_ptr());
                    if std::ptr::read_unaligned(event.as_ptr() as *const c_int) == BUTTON_PRESS {
                        clicked = true;
                    }
                }
            }
            clicked
        }

        /// Клик по подложке: интерфейс приложения лежит над ней, поэтому клик попал мимо него. Менеджер окон мог
        /// при этом поднять подложку над окном приложения или отдать ей активность — возвращаем активность окну
        /// приложения сразу (запрос от панели, защита от кражи фокуса его не отклоняет) и сбрасываем счётчик попыток
        /// вернуть порядок окон, чтобы ближайшая синхронизация поправила стопку без задержки.
        fn on_click(&mut self) {
            self.restack_at = None;
            self.restack_attempts = 0;
            unsafe {
                self.activate(self.parent);
                (self.f.flush)(self.display);
            }
        }

        /// Менеджер окон мог перевести подложку на весь экран или развернуть (так бывает, когда окно приложения
        /// уходит в полноэкранный режим и возвращается обратно): подложка перестаёт слушаться `XMoveResizeWindow` и
        /// остаётся большой. Просит снять эти состояния и **ждёт ответа менеджера окон**: запрос асинхронный, WM
        /// применяет его позже. Пока ответа нет, запрос не повторяется на каждом тике, а окно не трогается — иначе
        /// наш `XMoveResizeWindow` и запоздалая реакция WM перебивают друг друга. Ответом считается исчезновение
        /// состояния из `_NET_WM_STATE`.
        fn clear_wm_states(&mut self, app_fullscreen: bool) -> WmStates {
            // Свойства нет совсем — состояний тоже нет.
            let states = read_longs(&self.f, self.display, self.window, self.atoms.wm_state, 4 /* XA_ATOM */).unwrap_or_default();
            let has = |a: c_ulong| a != 0 && states.iter().any(|s| *s as c_ulong == a);
            let (full, vert, horz) = (self.atoms.wm_state_fullscreen, self.atoms.wm_state_max_vert, self.atoms.wm_state_max_horz);
            let video_full = has(full);
            let (full_on, max_on) = states_to_clear(app_fullscreen, video_full, has(vert) || has(horz));
            if !full_on && !max_on {
                // Приложение на весь экран, и подложка тоже: это нормально, геометрию ведёт менеджер окон.
                if app_fullscreen && video_full {
                    self.wm_clear_at = None;
                    self.wm_clear_tries = 0;
                    return WmStates::Fullscreen;
                }
                // Либо снимать нечего, либо WM только что ответил на наш запрос.
                let answered = self.wm_clear_at.take().is_some();
                self.wm_clear_tries = 0;
                return if answered { WmStates::Cleared } else { WmStates::Clean };
            }
            match clear_step(self.wm_clear_tries, self.wm_clear_at.map(|t| t.elapsed())) {
                ClearStep::Wait => return WmStates::Pending,
                ClearStep::Skip => return WmStates::Clean,
                ClearStep::Send => {}
            }
            self.wm_clear_tries = self.wm_clear_tries.saturating_add(1);
            self.wm_clear_at = Some(Instant::now());
            unsafe {
                // `_NET_WM_STATE`: [действие (0 — убрать), свойство, второе свойство, источник (1 — приложение), 0].
                if full_on {
                    self.root_message(self.window, self.atoms.wm_state, [0, full as c_long, 0, 1, 0]);
                }
                if max_on {
                    self.root_message(self.window, self.atoms.wm_state, [0, vert as c_long, horz as c_long, 1, 0]);
                }
                (self.f.flush)(self.display);
            }
            // Исчерпав попытки, WM считаем глухим к запросу: размещение окна больше не блокируем.
            if clear_exhausted(self.wm_clear_tries) {
                WmStates::Clean
            } else {
                WmStates::Pending
            }
        }

        /// Размер клиентской области родителя; `None` — узнать не удалось.
        fn parent_size(&self) -> Option<(u32, u32)> {
            let (mut root, mut x, mut y, mut w, mut h, mut border, mut depth) = (0, 0, 0, 0, 0, 0, 0);
            let ok = unsafe { (self.f.get_geometry)(self.display, self.parent, &mut root, &mut x, &mut y, &mut w, &mut h, &mut border, &mut depth) };
            (ok != 0).then_some((w, h))
        }

        /// Фактическое положение и размер окна видео на экране (то, что сделал менеджер окон, а не то, что мы просили).
        fn actual_geometry(&self) -> Option<(i32, i32, u32, u32)> {
            let (mut root, mut x, mut y, mut w, mut h, mut border, mut depth) = (0, 0, 0, 0, 0, 0, 0);
            let ok = unsafe { (self.f.get_geometry)(self.display, self.window, &mut root, &mut x, &mut y, &mut w, &mut h, &mut border, &mut depth) };
            if ok == 0 {
                return None;
            }
            // Для окна в рамке менеджера окон (x, y) — внутри рамки: на экран переводим сами.
            let (mut sx, mut sy, mut child) = (0, 0, 0);
            let ok = unsafe { (self.f.translate)(self.display, self.window, self.root, 0, 0, &mut sx, &mut sy, &mut child) };
            (ok != 0).then_some((sx, sy, w, h))
        }

        /// Окна под управлением менеджера в порядке стопки снизу вверх (`_NET_CLIENT_LIST_STACKING`).
        fn client_stack(&self) -> Option<Vec<c_ulong>> {
            let list = read_longs(&self.f, self.display, self.root, self.atoms.client_list_stacking, 33 /* XA_WINDOW */)?;
            Some(list.into_iter().map(|w| w as c_ulong).collect())
        }

        /// Активное окно (`_NET_ACTIVE_WINDOW`).
        fn active_window(&self) -> Option<c_ulong> {
            let list = read_longs(&self.f, self.display, self.root, self.atoms.active_window, 33 /* XA_WINDOW */)?;
            list.first().map(|w| *w as c_ulong)
        }

        /// Текущий рабочий стол (`_NET_CURRENT_DESKTOP`).
        fn current_desktop(&self) -> Option<c_long> {
            read_longs(&self.f, self.display, self.root, self.atoms.current_desktop, 6 /* XA_CARDINAL */)?.first().copied()
        }

        /// Окно приложения свёрнуто (`_NET_WM_STATE_HIDDEN`).
        fn app_minimized(&self) -> bool {
            read_longs(&self.f, self.display, self.parent, self.atoms.wm_state, 4 /* XA_ATOM */)
                .is_some_and(|states| states.iter().any(|s| *s as c_ulong == self.atoms.wm_state_hidden))
        }

        /// Окно приложения в полноэкранном режиме (`_NET_WM_STATE_FULLSCREEN`).
        fn app_fullscreen(&self) -> bool {
            read_longs(&self.f, self.display, self.parent, self.atoms.wm_state, 4 /* XA_ATOM */)
                .is_some_and(|states| states.iter().any(|s| *s as c_ulong == self.atoms.wm_state_fullscreen))
        }

        /// Активирует окно (EWMH `_NET_ACTIVE_WINDOW`, источник — панель). Такой запрос менеджер окон не отклоняет, в отличие
        /// от `XRaiseWindow`, который защита от кражи фокуса игнорирует; окно поднимается наверх стопки.
        unsafe fn activate(&self, window: c_ulong) {
            self.root_message(window, self.atoms.active_window, [2, 0, 0, 0, 0]);
        }

        /// Managed: держит окно видео в стопке сразу под окном приложения.
        ///
        /// Слой «снизу» не подходит: видео оказалось бы под ВСЕМИ окнами, и в прозрачной «дыре» интерфейса были бы
        /// видны окна других программ. Поэтому окно видео стоит в обычном слое, а порядок восстанавливается здесь.
        /// Mutter/Muffin не поддерживают `_NET_RESTACK_WINDOW` и игнорируют `sibling` в запросах конфигурации,
        /// поэтому подложка поднимается наверх стопки, а следом наверх поднимается окно приложения — и подложка
        /// оказывается ровно под ним. Это нужно, когда окно приложения вышло наверх поверх других окон (активация), а
        /// подложка осталась ниже них.
        fn keep_under_app(&mut self) {
            let minimized = self.app_minimized();
            // Окно приложения свёрнуто: подложку снимаем с экрана (иначе она осталась бы на рабочем столе), а поднимать
            // ничего нельзя — активация развернула бы приложение.
            if minimized != self.minimized {
                self.minimized = minimized;
                unsafe {
                    if minimized {
                        (self.f.unmap)(self.display, self.window);
                    } else {
                        // Скрывая окно, менеджер окон стирает его `_NET_WM_STATE`: свойства ставятся заново.
                        self.setup_managed(self.rect);
                        (self.f.map)(self.display, self.window);
                    }
                    (self.f.flush)(self.display);
                }
                if !minimized {
                    self.place(true);
                }
            }
            if minimized || self.below_layer {
                return;
            }
            let Some(stack) = self.client_stack() else { return };
            let position = |w: c_ulong| stack.iter().position(|x| *x == w);
            let (Some(video), Some(app)) = (position(self.window), position(self.parent)) else { return };
            if video + 1 == app {
                self.restack_attempts = 0;
                return;
            }
            if self.restack_at.is_some_and(|t| t.elapsed() < RESTACK_RETRY) {
                return;
            }
            // Подложка ниже приложения, но между ними чужие окна: приложение подняли поверх них. Чинить стоит, только если
            // приложение активно: иначе подъём приложения изменил бы порядок окон, который выбрал пользователь.
            // В полном экране окно приложения закрывает весь экран, чужие окна между ним и подложкой не видны, а
            // активации (`activate` окна видео и приложения) только дёргают фокус и подсветку под курсором: элементы
            // управления начинали мигать. Чиним лишь тогда, когда подложка оказалась ВЫШЕ приложения и закрыла интерфейс.
            if video < app && (self.active_window() != Some(self.parent) || self.app_fullscreen()) {
                return;
            }
            // Окно приложения на другом рабочем столе: активация переключила бы рабочий стол пользователя.
            if let (Some(d), Some(now)) = (self.desktop, self.current_desktop()) {
                if d as u32 != u32::MAX && d as u32 != now as u32 {
                    return;
                }
            }
            if self.restack_attempts >= RESTACK_ATTEMPTS {
                self.fall_back_to_below_layer();
                return;
            }
            self.restack_attempts += 1;
            self.restack_at = Some(Instant::now());
            let (raise_video, raise_app) = restack_plan(self.app_fullscreen());
            unsafe {
                if raise_video {
                    self.activate(self.window);
                }
                if raise_app {
                    self.activate(self.parent);
                }
                (self.f.flush)(self.display);
            }
        }

        /// Менеджер окон не подчиняется запросам порядка: подложка уходит в слой «снизу» (прежнее поведение) — интерфейс
        /// хотя бы не пропадает под видео.
        fn fall_back_to_below_layer(&mut self) {
            self.below_layer = true;
            eprintln!("anilot: менеджер окон не ставит подложку видео под окно приложения; подложка уходит в слой «снизу»");
            unsafe {
                // `_NET_WM_STATE`: [действие (1 — добавить), свойство, 0, источник (1 — приложение), 0].
                self.root_message(self.window, self.atoms.wm_state, [1, self.atoms.wm_state_below as c_long, 0, 1, 0]);
                (self.f.flush)(self.display);
            }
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

        /// Окно видео стоит в стопке X-сервера ниже рамки приложения (дети корня перечислены снизу вверх).
        fn stacked_below_frame(&self) -> bool {
            let (mut root, mut par, mut kids, mut n) = (0, 0, std::ptr::null_mut(), 0);
            let ok = unsafe { (self.f.query_tree)(self.display, self.root, &mut root, &mut par, &mut kids, &mut n) };
            if ok == 0 || kids.is_null() {
                return true;
            }
            let list: Vec<c_ulong> = unsafe { std::slice::from_raw_parts(kids, n as usize) }.to_vec();
            unsafe { (self.f.free)(kids as *mut c_void) };
            let frame = self.frame();
            match (list.iter().position(|w| *w == self.window), list.iter().position(|w| *w == frame)) {
                (Some(video), Some(app)) => video < app,
                _ => true,
            }
        }

        /// Ставит окно на место. `force` — применить, даже если положение не менялось.
        fn place(&mut self, force: bool) {
            let r = self.rect;
            unsafe {
                // Координаты клиентской области родителя → корень экрана.
                let (mut x, mut y, mut child) = (0, 0, 0);
                (self.f.translate)(self.display, self.parent, self.root, r.x, r.y, &mut x, &mut y, &mut child);
                let (w, h) = match self.parent_size() {
                    Some((pw, ph)) => clamp_to_parent(r, pw, ph),
                    None => (r.w.max(1), r.h.max(1)),
                };
                let target = (x, y, w, h);
                let mut apply = force || self.placed != Some(target);
                if apply {
                    self.drift_fixes = 0;
                } else if let Some(actual) = self.actual_geometry() {
                    // Положение «как просили» ещё не значит «как есть»: менеджер окон мог сам изменить окно (выход из
                    // полноэкранного режима, смена рабочего стола), и окно осталось бы на весь экран.
                    if actual == target {
                        self.drift_fixes = 0;
                    } else if drift_fix_allowed(
                        self.drift_fixes,
                        self.drift_at.map(|t| t.elapsed()),
                        // Окно приложения опрашивается только когда бюджет подгонок исчерпан (лишний запрос к X-серверу).
                        self.drift_fixes >= DRIFT_FIXES && self.app_fullscreen(),
                    ) {
                        self.drift_fixes += 1;
                        self.drift_at = Some(Instant::now());
                        apply = true;
                    }
                }
                if apply {
                    (self.f.move_resize)(self.display, self.window, target.0, target.1, target.2, target.3);
                    self.placed = Some(target);
                }
                // Своё место в стопке есть только у override-redirect окна; обычным окном распоряжается менеджер окон.
                if self.mode == Mode::Override && (force || !self.stacked_below_frame()) {
                    let mut ch = WindowChanges { x: 0, y: 0, width: 0, height: 0, border_width: 0, sibling: self.frame(), stack_mode: STACK_BELOW };
                    (self.f.configure)(self.display, self.window, CW_SIBLING | CW_STACK_MODE, &mut ch);
                }
                (self.f.flush)(self.display);
            }
        }
    }

    impl VideoSurface for X11Surface {
        fn wid(&self) -> i64 {
            self.window as i64
        }

        fn resize(&mut self, r: Rect) {
            let step = resize_step(self.rect, r, self.placed.is_some(), self.wm_fullscreen);
            self.rect = r;
            if step == ResizeStep::Place {
                self.place(true);
            }
        }

        /// Окно приложения могли передвинуть, перенести на другой рабочий стол или перестроить стопку без перерисовки
        /// интерфейса — подгоняем подложку.
        fn sync(&mut self) {
            if !self.visible {
                return;
            }
            if self.pump_events() {
                self.on_click();
            }
            if self.mode == Mode::Managed {
                let app_fullscreen = self.app_fullscreen();
                let was_fullscreen = self.wm_fullscreen;
                let states = self.clear_wm_states(app_fullscreen);
                self.wm_fullscreen = states == WmStates::Fullscreen;
                match states {
                    // Ждём ответа менеджера окон: любое размещение сейчас он перетрёт собственным.
                    WmStates::Pending => return,
                    WmStates::Cleared => self.placed = None, // положение применить заново
                    WmStates::Clean => {
                        // Подложка вышла из «полного экрана» сама: положение применить заново.
                        if was_fullscreen {
                            self.placed = None;
                        }
                    }
                    WmStates::Fullscreen => {}
                }
            }
            // В полном экране геометрию подложки ведёт менеджер окон: `XMoveResizeWindow` здесь только дёргает видео.
            if !self.wm_fullscreen {
                self.place(false);
            }
            if self.mode == Mode::Managed {
                // Подложка не должна оставаться активным окном: клавиатура плеера работает только в окне приложения.
                if self.active_window() == Some(self.window) {
                    unsafe {
                        self.activate(self.parent);
                        (self.f.flush)(self.display);
                    }
                }
                let now = self.app_desktop();
                if now != self.desktop {
                    self.desktop = now;
                    if let Some(d) = now {
                        self.move_to_desktop(d);
                    }
                }
                self.keep_under_app();
            }
        }

        fn set_visible(&mut self, visible: bool) {
            self.visible = visible;
            unsafe {
                if visible {
                    if self.mode == Mode::Managed {
                        // Скрывая окно, менеджер окон стирает его `_NET_WM_STATE` (вне панели задач): ставим заново.
                        self.setup_managed(self.rect);
                    } else {
                        self.forbid_focus();
                    }
                    (self.f.map)(self.display, self.window)
                } else {
                    (self.f.unmap)(self.display, self.window)
                };
                (self.f.flush)(self.display);
            }
            if visible {
                self.place(true);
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

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn video_never_exceeds_the_parent_window() {
            // Обычный случай: прямоугольник внутри окна — без изменений.
            assert_eq!(clamp_to_parent(Rect { x: 0, y: 40, w: 800, h: 450 }, 1280, 720), (800, 450));
            // Окно вышло из полноэкранного режима, а раскладка ещё «полноэкранная»: размер урезается до окна.
            assert_eq!(clamp_to_parent(Rect { x: 0, y: 0, w: 1920, h: 1080 }, 1280, 720), (1280, 720));
            // Со смещением: остаётся только место от угла прямоугольника до края окна.
            assert_eq!(clamp_to_parent(Rect { x: 200, y: 100, w: 1920, h: 1080 }, 1280, 720), (1080, 620));
            // Вырожденные случаи не дают нулевого размера (X-сервер отвергает окно 0×0).
            assert_eq!(clamp_to_parent(Rect { x: 2000, y: 0, w: 100, h: 0 }, 1280, 720), (1, 1));
        }

        #[test]
        fn wm_state_request_waits_for_the_reply() {
            use std::time::Duration as D;
            // Запроса ещё не было — отправляем.
            assert_eq!(clear_step(0, None), ClearStep::Send);
            // Только что отправили — ждём ответа, а не шлём заново на каждом тике.
            assert_eq!(clear_step(1, Some(D::from_millis(16))), ClearStep::Wait);
            assert_eq!(clear_step(1, Some(WM_REPLY_WAIT - D::from_millis(1))), ClearStep::Wait);
            // Ответа нет дольше срока — повторяем.
            assert_eq!(clear_step(1, Some(WM_REPLY_WAIT)), ClearStep::Send);
            // Попытки исчерпаны: WM глухой, размещение не блокируем, повторяем редко.
            let tries = WM_CLEAR_TRIES + 1;
            assert!(clear_exhausted(tries));
            assert_eq!(clear_step(tries, Some(D::from_millis(500))), ClearStep::Skip);
            assert_eq!(clear_step(tries, Some(WM_CLEAR_RETRY)), ClearStep::Send);
            // Последняя попытка с ожиданием ещё не считается исчерпанной.
            assert!(!clear_exhausted(WM_CLEAR_TRIES));
        }

        #[test]
        fn repeated_layout_does_not_touch_the_window() {
            let r = Rect { x: 0, y: 0, w: 1920, h: 1080 };
            // Тот же прямоугольник при каждой раскладке: окну ничего не отправляется.
            assert_eq!(resize_step(r, r, true, false), ResizeStep::Skip);
            assert_eq!(resize_step(r, r, true, true), ResizeStep::Skip);
            // Окно ещё ни разу не ставили — ставим, даже если прямоугольник совпал.
            assert_eq!(resize_step(r, r, false, false), ResizeStep::Place);
            // Прямоугольник изменился.
            let smaller = Rect { x: 0, y: 40, w: 1280, h: 720 };
            assert_eq!(resize_step(r, smaller, true, false), ResizeStep::Place);
            // Менеджер окон держит подложку в полном экране: размер только запоминаем.
            assert_eq!(resize_step(r, smaller, true, true), ResizeStep::Remember);
        }

        #[test]
        fn fullscreen_underlay_is_kept_while_app_is_fullscreen() {
            // Приложение на весь экран: полноэкранную подложку не трогаем, развёрнутую — снимаем.
            assert_eq!(states_to_clear(true, true, false), (false, false));
            assert_eq!(states_to_clear(true, true, true), (false, true));
            // Приложение вышло из полного экрана: подложка обязана вернуться к обычному размеру.
            assert_eq!(states_to_clear(false, true, false), (true, false));
            assert_eq!(states_to_clear(false, false, false), (false, false));
        }

        #[test]
        fn drift_fixes_are_spaced_and_stop_in_fullscreen() {
            use std::time::Duration as D;
            // Первая подгонка — сразу; следующая — не раньше паузы `DRIFT_SETTLE`.
            assert!(drift_fix_allowed(0, None, false));
            assert!(!drift_fix_allowed(1, Some(D::from_millis(100)), false));
            assert!(drift_fix_allowed(1, Some(DRIFT_SETTLE), true));
            // Бюджет исчерпан: в окне — редкие повторы, в полном экране — больше не трогаем.
            assert!(!drift_fix_allowed(DRIFT_FIXES, Some(D::from_millis(500)), false));
            assert!(drift_fix_allowed(DRIFT_FIXES, Some(DRIFT_RETRY), false));
            assert!(!drift_fix_allowed(DRIFT_FIXES, Some(DRIFT_RETRY * 10), true));
        }

        #[test]
        fn fullscreen_restack_never_raises_the_underlay() {
            assert_eq!(restack_plan(true), (false, true));
            assert_eq!(restack_plan(false), (true, true));
        }

        #[test]
        fn restack_budget_is_five_to_six_attempts() {
            assert!((5..=6).contains(&RESTACK_ATTEMPTS));
        }
    }
}
