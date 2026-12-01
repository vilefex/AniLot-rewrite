// На Windows не показываем консольное окно в release-сборке.
#![cfg_attr(all(not(debug_assertions), target_os = "windows"), windows_subsystem = "windows")]

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn main() {
    anilot_app::run();
}

// На телефонах точка входа — нативный хост (см. platform/mobile); этот бинарник не используется.
#[cfg(any(target_os = "android", target_os = "ios"))]
fn main() {}
