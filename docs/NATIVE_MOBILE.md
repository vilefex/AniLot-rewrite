# Нативные мобильные клиенты

| Платформа | UI              | Каталог                  | Ядро                                   |
| --------- | --------------- | ------------------------ | -------------------------------------- |
| Windows / Linux / macOS | GPUI | `crates/anilot-app`  | `anilot-core` напрямую               |
| Android   | Jetpack Compose | `platform/android-compose` | `anilot-core` → `platform/ffi` (UniFFI → Kotlin) |
| iOS       | SwiftUI         | `platform/ios-swiftui`   | `anilot-core` → `platform/ffi` (UniFFI → Swift)  |

GPUI используется **только на desktop**. Мобильная обвязка (`gpui-mobile`, `gpui-pre`, `NativeActivity`) убрана.

## Мост `platform/ffi`

Один объект `Engine`. Методы блокирующие и возвращают JSON-строки; модели — это `serde`-структуры из `anilot-core`
(`Release`, `Profile`, `Episode`, …). Ошибки приходят как исключение с текстом из `anilot_core::Error`.
Вызывайте методы из фонового потока: `Dispatchers.IO` на Android, `Task.detached` на iOS.

Новый метод:
1. добавьте функцию в `impl Engine` (`platform/ffi/src/lib.rs`) с `#[uniffi::export]`;
2. добавьте модель в `Models.kt` / `Models.swift`;
3. добавьте обёртку в `Api.kt` / `Api.swift`.

Биндинги (`anilot_ffi.kt`, `anilot_ffi.swift`) генерируются скриптами сборки и в git не хранятся.

## Внешние плееры

* Android: mpv-android (`is.xyz.mpv`, заголовки, субтитры, заголовок окна), VLC, системный выбор, копирование ссылки.
* iOS: VLC (`vlc-x-callback`), Outplayer, nPlayer, системный плеер, копирование ссылки.

## Что пока не перенесено

Очередь загрузок, синхронизация Shikimori, AniSkip, друзья и каналы. Логика для них уже есть в `anilot-core`.
Для этих экранов нужны дополнительные методы в мосте.

## Сборка

```
bash scripts/build-android-compose.sh   # APK: platform/android-compose/app/build/outputs/apk/debug/app-debug.apk
bash scripts/build-ios-swiftui.sh       # IPA без подписи: platform/ios-swiftui/AniLot.ipa
```

Минимальная версия iOS — 16.0 (нужна `NavigationStack`).
