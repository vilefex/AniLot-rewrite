//! Мост между интерфейсом и платформой-хозяином (Android / iOS).
//!
//! `anilot-app` не зависит от `gpui-mobile`: нативный хост (`platform/mobile`) один раз при
//! старте регистрирует набор функций через [`set_hooks`], а интерфейс спрашивает у него
//! безопасные поля экрана (вырез, статус-бар, кнопки навигации), высоту клавиатуры и т. д.
//! На ПК хуки не заданы — все значения нулевые, а ссылки открывает сам GPUI.

use gpui::App;
use std::sync::OnceLock;

/// Отступы под системные элементы в логических пикселях.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Insets {
    pub top: f32,
    pub bottom: f32,
    pub left: f32,
    pub right: f32,
}

/// Функции, которые предоставляет платформа.
#[derive(Clone, Copy)]
pub struct Hooks {
    /// Вырез / статус-бар / панель навигации.
    pub safe_area: fn() -> Insets,
    /// Высота экранной клавиатуры (0, если скрыта).
    pub keyboard_height: fn() -> f32,
    /// Явно показать клавиатуру (нужно iOS; на Android её открывает фокус поля).
    pub show_keyboard: fn(),
    pub hide_keyboard: fn(),
    /// Открыть ссылку (Android: Intent ACTION_VIEW). `None` — штатный `cx.open_url`.
    pub open_url: Option<fn(&str)>,
    /// Скопировать текст в буфер обмена. `None` — штатный буфер GPUI.
    pub copy_text: Option<fn(&str)>,
    /// Цвет значков статус-бара: `true` — светлые (для тёмной темы).
    pub set_light_status_icons: Option<fn(bool)>,
}

static HOOKS: OnceLock<Hooks> = OnceLock::new();

/// Вызывается нативным хостом до запуска интерфейса.
pub fn set_hooks(hooks: Hooks) {
    let _ = HOOKS.set(hooks);
}

pub fn is_mobile() -> bool {
    cfg!(any(target_os = "android", target_os = "ios"))
}

pub fn safe_area() -> Insets {
    HOOKS.get().map(|h| (h.safe_area)()).unwrap_or_default()
}

pub fn keyboard_height() -> f32 {
    HOOKS.get().map(|h| (h.keyboard_height)()).unwrap_or(0.0)
}

pub fn show_keyboard() {
    if let Some(h) = HOOKS.get() {
        (h.show_keyboard)();
    }
}

pub fn hide_keyboard() {
    if let Some(h) = HOOKS.get() {
        (h.hide_keyboard)();
    }
}

pub fn set_light_status_icons(light: bool) {
    if let Some(f) = HOOKS.get().and_then(|h| h.set_light_status_icons) {
        f(light);
    }
}

/// Открывает ссылку во внешнем приложении / браузере.
pub fn open_url(cx: &App, url: &str) {
    match HOOKS.get().and_then(|h| h.open_url) {
        Some(f) => f(url),
        None => cx.open_url(url),
    }
}

/// Копирует текст в буфер обмена.
pub fn copy_text(cx: &App, text: &str) {
    match HOOKS.get().and_then(|h| h.copy_text) {
        Some(f) => f(text),
        None => cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.to_string())),
    }
}
