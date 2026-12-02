# Архитектура и известные ограничения

## Слои

```
anilot-core   чистый Rust, без UI: HTTP (ureq+rustls), модели, клиенты, парсеры, кэш. 31 юнит-тест + живые проверки (tests/live.rs)
anilot-app    GPUI: вкладки, экраны, виджеты, запуск внешнего плеера
platform/     Android (NativeActivity + Gradle), iOS (XcodeGen), mobile — cdylib/staticlib с точками входа
```

Блокирующие сетевые вызовы выполняются в фоновом пуле GPUI (`cx.background_spawn`), результат применяется
в потоке интерфейса (`AniLotApp::bg`). Хранилище — один JSON-файл с атомарной записью (аналог `NSUserDefaults`).

## Соответствие модулей оригинала

| Objective-C / C++ | Rust |
| --- | --- |
| `Main/*`, `Profiles/*`, `Common/*` | `anilot-app/src/{views,release,settings_ui}.rs` |
| `Releases/PlayerViewController.mm` | `anilot-core::{sources,aniskip,subtitles}` + `anilot-app::{release,playback}` |
| `Misc/ShikimoriSync.mm` | `anilot-core::shikimori` + `titlematch` |
| `Misc/AniLotSubtitles.mm` | `anilot-core::subtitles` |
| `Misc/AniLotVersion.mm` | `anilot-core::update` |
| `Misc/AppDataController.mm` | `anilot-core::{storage,settings}` |
| `libanixart` (закрытая сборка) | `anilot-core::anixart` (пути из открытых исследований API) |

## Что проверено, а что нет

Проверено при подготовке патча:

* `cargo test -p anilot-core` — 31 тест проходит (Linux).
* Живые запросы: поиск, карточка релиза, озвучки/источники, ссылка на серию Anixart; Shikimori → MAL ID; AniSkip; **разбор Kodik до прямых HLS-ссылок 360/480/720**.
* `cargo check -p anilot-app` для `x86_64-pc-windows-msvc` и `aarch64-linux-android` (типы и заимствования; линковка не проверялась).

Не проверено (нет устройств / нужны macOS и Xcode):

* Запуск GUI на всех платформах, iOS-сборка, итоговая сборка APK/IPA, работа `gpui-mobile` с этим приложением.
  Мобильные задания CI помечены `continue-on-error` — настольные релизы они не блокируют.

## Известные ограничения

* **Нет встроенного видеоплеера** (GPUI без декодера) → внешние плееры; PiP отсутствует.
* **Kodik** периодически меняет схему подписи. Сейчас: `urlParams` → POST `/ftor` → шифр Цезаря (подбор сдвига) + base64.
  Если ссылка с `?d=&s=&ip=` отклонена, запрос повторяется без этих параметров.
* **Загрузка HLS** — только без шифрования; результат — `.ts`, который открывают mpv/VLC.
* **Поле ввода** — однострочное: курсор, выделение, вставка и IME-композиция (через `EntityInputHandler`), без мышиного позиционирования курсора внутри строки.
* **API Anixart** — неофициальный; сервер может изменить поведение. Адрес API определяется по общему списку зеркал,
  есть «Альтернативное подключение».
* Торрент-модуль оригинала (`libtorrentrepo`) не переносился: в README оригинала он не заявлен как функция.
* Уведомления: переключатель сохраняется, push-уведомления не реализованы.

## Телефоны: хост, клавиатура и отступы

* **Android-хост — не «голая» NativeActivity.** `MainActivity` (`platform/android/.../MainActivity.java`) наследует
  `dev.gpui.mobile.GpuiInputActivity` из gpui-mobile. Без неё (`android:hasCode="false"`) экранная клавиатура
  не открывалась — `gpuiShowKeyboard` просто не существовал. В манифесте теперь `hasCode` по умолчанию, тема без `Fullscreen`.
* **Системные панели.** Окно рисуется edge-to-edge, `MainActivity` слушает `WindowInsets` и передаёт в Rust
  (`nativeInsets`) отступы статус-бара/выреза, панели навигации и высоту клавиатуры. Интерфейс берёт их через
  `anilot_app::host` — вместо прежних «зашитых» 36 px сверху и 14 px снизу.
* **`anilot_app::host`** — тонкий мост: `safe_area`, `keyboard_height`, `show/hide_keyboard`, `open_url`, `copy_text`,
  цвет значков статус-бара. Нативный хост (`platform/mobile`) регистрирует их в `set_hooks`; на ПК хуков нет.
* **Ссылки и внешние плееры.** `Platform::open_url` в gpui-mobile на Android не реализован (только лог),
  поэтому «Открыть в плеере», OAuth Shikimori и «Скачать обновление» идут через `MainActivity.anilotOpenUrl`.
* **Сеть.** `AnixartClient` пробует зеркала `api-s`, `api-s2`, `api` по очереди и запоминает рабочее; подключение
  к недоступному адресу прерывается через 8 с. На главной при ошибке есть кнопка «Повторить».
