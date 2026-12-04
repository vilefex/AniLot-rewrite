//! AniLot — неофициальный клиент Anixart на Rust + GPUI.
//!
//! Одна кодовая база для Windows, Linux, macOS (бинарник `anilot`) и Android/iOS
//! (библиотека `anilot_app`, запускается нативным хостом — см. `platform/`).

mod app;
mod backend;
mod downloads;
pub mod host;
mod icons;
mod playback;
mod release;
mod settings_ui;
mod smooth;
mod social;
mod text_field;
mod theme;
mod views;

#[cfg(not(any(target_os = "android", target_os = "ios")))]
use gpui::{px, size, Application, Bounds, WindowBounds};
use gpui::{prelude::*, App, WindowOptions};

/// Открывает главное окно. Вызывается и настольным `run()`, и мобильным хостом
/// (`Application::with_platform(..).run(anilot_app::init_app)`).
pub fn init_app(cx: &mut App) {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    let options = {
        let bounds = Bounds::centered(None, size(px(1000.), px(760.)), cx);
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(gpui::TitlebarOptions { title: Some("AniLot".into()), ..Default::default() }),
            ..Default::default()
        }
    };
    // На телефонах окно всегда полноэкранное.
    #[cfg(any(target_os = "android", target_os = "ios"))]
    let options = WindowOptions::default();

    cx.open_window(options, |window, cx| cx.new(|cx| app::AniLotApp::new(window, cx)))
        .expect("не удалось открыть окно");
    cx.activate(true);
}

/// Точка входа настольных систем (Windows / Linux / macOS).
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub fn run() {
    Application::new().with_assets(icons::Assets).run(init_app);
}
