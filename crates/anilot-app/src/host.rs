//! Мост между интерфейсом и платформой-хозяином (Android / iOS).
//!
//! `anilot-app` не зависит от `gpui-mobile`: нативный хост (`platform/mobile`) один раз при
//! старте регистрирует набор функций через [`set_hooks`], а интерфейс спрашивает у него
//! безопасные поля экрана (вырез, статус-бар, кнопки навигации), высоту клавиатуры и т. д.
//! На ПК хуки не заданы — все значения нулевые, а ссылки открывает сам GPUI.

use gpui::App;
use std::sync::atomic::{AtomicBool, Ordering};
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
    /// Системный менеджер паролей (Android Autofill). `None` — платформа его не поддерживает.
    pub credentials: Option<CredentialHooks>,
}

/// Связь с системным менеджером паролей.
#[derive(Clone, Copy)]
pub struct CredentialHooks {
    /// Начать сеанс автозаполнения (вызывается при нажатии «Войти»).
    pub begin: fn(),
    /// Вход удался — предложить системе сохранить логин и пароль.
    pub save: fn(&str, &str),
    /// Показать системный список сохранённых паролей.
    pub request: fn(),
    /// Забрать логин/пароль, которые пользователь выбрал в менеджере паролей.
    pub take: fn() -> Option<(String, String)>,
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

// ───────────── менеджер паролей ─────────────

fn credential_hooks() -> Option<CredentialHooks> {
    HOOKS.get().and_then(|h| h.credentials)
}

/// Есть ли на этой платформе системный менеджер паролей.
pub fn has_password_manager() -> bool {
    credential_hooks().is_some()
}

pub fn credentials_begin() {
    if let Some(c) = credential_hooks() {
        (c.begin)();
    }
}

pub fn credentials_save(login: &str, password: &str) {
    if let Some(c) = credential_hooks() {
        (c.save)(login, password);
    }
}

pub fn credentials_request() {
    if let Some(c) = credential_hooks() {
        (c.request)();
    }
}

pub fn credentials_take() -> Option<(String, String)> {
    credential_hooks().and_then(|c| (c.take)())
}

// ───────────── активный ввод ─────────────

static INPUT_ACTIVE: AtomicBool = AtomicBool::new(false);

/// Поле ввода получило / потеряло фокус. Нужно, чтобы «нажатие мимо поля» и кнопка «Готово»
/// знали, что клавиатуру пора убирать, даже если платформа не сообщила её высоту.
pub fn set_input_active(active: bool) {
    INPUT_ACTIVE.store(active, Ordering::Relaxed);
}

pub fn input_active() -> bool {
    INPUT_ACTIVE.load(Ordering::Relaxed)
}
