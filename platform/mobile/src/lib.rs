//! Нативные точки входа для Android и iOS. Весь интерфейс — в `anilot_app::init_app`.
//! Структура повторяет официальный пример gpui-mobile (example/src/lib.rs).
//!
//! Кроме запуска, этот слой «подключает» приложение к платформе через `anilot_app::host`:
//! безопасные поля экрана, высоту клавиатуры, открытие ссылок и буфер обмена.

#[cfg(target_os = "android")]
use gpui::{App, Application};

// ───────────────────────────── Android ─────────────────────────────

#[cfg(target_os = "android")]
mod android_host {
    use anilot_app::host::{Hooks, Insets};
    use gpui_mobile::android::jni as host_jni;
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicU32, Ordering};

    // Отступы в физических пикселях (биты f32) — приходят из MainActivity.java на UI-потоке.
    static TOP: AtomicU32 = AtomicU32::new(0);
    static BOTTOM: AtomicU32 = AtomicU32::new(0);
    static LEFT: AtomicU32 = AtomicU32::new(0);
    static RIGHT: AtomicU32 = AtomicU32::new(0);
    static IME: AtomicU32 = AtomicU32::new(0);
    static DENSITY: AtomicU32 = AtomicU32::new(0);

    fn load(a: &AtomicU32) -> f32 {
        f32::from_bits(a.load(Ordering::Relaxed))
    }

    fn store(a: &AtomicU32, v: f32) {
        a.store(v.to_bits(), Ordering::Relaxed);
    }

    fn density() -> f32 {
        let d = load(&DENSITY);
        if d >= 1.0 { d } else { 1.0 }
    }

    /// `MainActivity.nativeInsets(int top, int bottom, int left, int right, int ime, float density)`.
    #[no_mangle]
    pub extern "C" fn Java_org_aateam_anilot_MainActivity_nativeInsets(
        _env: *mut c_void,
        _class: *mut c_void,
        top: i32,
        bottom: i32,
        left: i32,
        right: i32,
        ime: i32,
        density: f32,
    ) {
        store(&DENSITY, density);
        store(&TOP, top.max(0) as f32);
        store(&BOTTOM, bottom.max(0) as f32);
        store(&LEFT, left.max(0) as f32);
        store(&RIGHT, right.max(0) as f32);
        store(&IME, ime.max(0) as f32);
        // Просим перерисовать окно: отступы или клавиатура изменились.
        gpui_mobile::set_keyboard_height(ime.max(0) as f32 / self::density());
        gpui_mobile::TEXT_INPUT_DIRTY.store(true, Ordering::Release);
    }

    fn safe_area() -> Insets {
        let d = density();
        Insets { top: load(&TOP) / d, bottom: load(&BOTTOM) / d, left: load(&LEFT) / d, right: load(&RIGHT) / d }
    }

    fn keyboard_height() -> f32 {
        load(&IME) / density()
    }

    fn show_keyboard() {
        gpui_mobile::show_keyboard();
    }

    fn hide_keyboard() {
        gpui_mobile::hide_keyboard();
    }

    fn open_url(url: &str) {
        let r = host_jni::with_env(|env| {
            let activity = host_jni::activity(env)?;
            let arg = env.new_string(url).map_err(|e| e.to_string())?;
            let res = env.call_method(
                &activity,
                jni::jni_str!("anilotOpenUrl"),
                jni::jni_sig!("(Ljava/lang/String;)V"),
                &[jni::objects::JValue::Object(&arg)],
            );
            if res.is_err() {
                env.exception_clear();
            }
            res.map(|_| ()).map_err(|e| e.to_string())
        });
        if let Err(e) = r {
            log::warn!("open_url: {e}");
        }
    }

    fn copy_text(text: &str) {
        let r = host_jni::with_env(|env| {
            let activity = host_jni::activity(env)?;
            let arg = env.new_string(text).map_err(|e| e.to_string())?;
            let res = env.call_method(
                &activity,
                jni::jni_str!("anilotCopyText"),
                jni::jni_sig!("(Ljava/lang/String;)V"),
                &[jni::objects::JValue::Object(&arg)],
            );
            if res.is_err() {
                env.exception_clear();
            }
            res.map(|_| ()).map_err(|e| e.to_string())
        });
        if let Err(e) = r {
            log::warn!("copy_text: {e}");
        }
    }

    fn set_light_status_icons(light: bool) {
        gpui_mobile::set_system_chrome(&gpui_mobile::SystemChromeStyle {
            status_bar_color: None,
            // `Light` — светлые значки (для тёмной темы), `Dark` — тёмные.
            status_bar_style: if light {
                gpui_mobile::StatusBarContentStyle::Light
            } else {
                gpui_mobile::StatusBarContentStyle::Dark
            },
            navigation_bar_color: None,
        });
    }

    pub fn install() {
        anilot_app::host::set_hooks(Hooks {
            safe_area,
            keyboard_height,
            show_keyboard,
            hide_keyboard,
            open_url: Some(open_url),
            copy_text: Some(copy_text),
            set_light_status_icons: Some(set_light_status_icons),
        });
    }
}

/// Android: crate `android-activity` вызывает `android_main` на отдельном потоке.
#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app: android_activity::AndroidApp) {
    use gpui_mobile::android::jni;

    android_logger::init_once(
        android_logger::Config::default().with_max_level(log::LevelFilter::Info).with_tag("AniLot"),
    );
    jni::install_panic_hook();

    // Каталог данных приложения — для настроек, кэша обложек и загрузок.
    if let Some(dir) = app.internal_data_path() {
        std::env::set_var("ANILOT_DATA_DIR", dir);
    }

    android_host::install();

    let _platform = jni::init_platform(&app);
    let Some(shared) = jni::shared_platform() else {
        log::error!("shared_platform() вернул None");
        return;
    };
    Application::with_platform(shared.into_rc()).run(|cx: &mut App| anilot_app::init_app(cx));
}

// ───────────────────────────── iOS ─────────────────────────────

#[cfg(target_os = "ios")]
fn install_ios_hooks() {
    use anilot_app::host::{Hooks, Insets};

    fn safe_area() -> Insets {
        let (top, bottom, left, right) = gpui_mobile::safe_area_insets();
        Insets { top, bottom, left, right }
    }
    anilot_app::host::set_hooks(Hooks {
        safe_area,
        keyboard_height: gpui_mobile::keyboard_height,
        // UIKit не открывает клавиатуру сам по фокусу GPUI — просим явно.
        show_keyboard: gpui_mobile::show_keyboard,
        hide_keyboard: gpui_mobile::hide_keyboard,
        open_url: None,
        copy_text: None,
        set_light_status_icons: None,
    });
}

/// iOS: вызывается из main.m; блокируется до выхода из приложения.
#[cfg(target_os = "ios")]
#[no_mangle]
pub extern "C" fn anilot_ios_main() {
    use gpui::App;

    install_ios_hooks();
    // Каталог данных: Documents приложения (хост выставляет ANILOT_DATA_DIR до вызова).
    gpui_mobile::ios::ffi::set_app_callback(Box::new(|cx: &mut App| anilot_app::init_app(cx)));
    gpui_mobile::ios::ffi::run_app();
}
