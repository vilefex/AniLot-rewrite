//! AniLot — неофициальный клиент Anixart на Rust + GPUI.
//!
//! Только desktop: Windows, Linux, macOS (бинарник `anilot`).
//! Мобильные клиенты — нативные (Android: Jetpack Compose, iOS: SwiftUI) и лежат в `platform/`.
//! Они используют только `anilot-core` через UniFFI-мост `platform/ffi`.

mod app;
mod community;
mod backend;
mod collections;
mod desktop;
mod downloads;
pub mod host;
mod icons;
mod playback;
mod player_ui;
mod plane_host;
mod release;
mod settings_ui;
mod smooth;
mod social;
mod text_field;
mod theme;
mod views;

use gpui::{px, size, Application, Bounds, WindowBounds};
use gpui::{prelude::*, App, WindowOptions};

/// Открывает главное окно.
pub fn init_app(cx: &mut App) {
    let bounds = Bounds::centered(None, size(px(1000.), px(760.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(gpui::TitlebarOptions { title: Some("AniLot".into()), ..Default::default() }),
        // Видео лежит под окном (Windows, Linux): окно прозрачно, интерфейс закрашивает всё, кроме области видео.
        window_background: if plane_host::wants_transparent_window() { gpui::WindowBackgroundAppearance::Transparent } else { Default::default() },
        ..Default::default()
    };

    cx.open_window(options, |window, cx| cx.new(|cx| app::AniLotApp::new(window, cx)))
        .expect("не удалось открыть окно");
    cx.activate(true);
    // Собственный TorrServer не должен переживать приложение.
    cx.on_app_quit(|_| async {
        anilot_core::torrent::shutdown();
    })
    .detach();
}

/// Точка входа настольных систем (Windows / Linux / macOS).
pub fn run() {
    Application::new().with_assets(icons::Assets).run(init_app);
}
