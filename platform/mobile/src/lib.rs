//! Нативные точки входа для Android и iOS. Весь интерфейс — в `anilot_app::init_app`.
//! Структура повторяет официальный пример gpui-mobile (example/src/lib.rs).

#[cfg(target_os = "android")]
use gpui::{App, Application};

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

    let _platform = jni::init_platform(&app);
    let Some(shared) = jni::shared_platform() else {
        log::error!("shared_platform() вернул None");
        return;
    };
    Application::with_platform(shared.into_rc()).run(|cx: &mut App| anilot_app::init_app(cx));
}

/// iOS: вызывается из main.m; блокируется до выхода из приложения.
#[cfg(target_os = "ios")]
#[no_mangle]
pub extern "C" fn anilot_ios_main() {
    use gpui::App;

    // Каталог данных: Documents приложения (хост выставляет ANILOT_DATA_DIR до вызова).
    gpui_mobile::ios::ffi::set_app_callback(Box::new(|cx: &mut App| anilot_app::init_app(cx)));
    gpui_mobile::ios::ffi::run_app();
}
