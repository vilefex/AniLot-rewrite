# Архитектура AniLot

[← Оглавление](README.md) · [README проекта](../README.ru.md)

Документ описывает фактическое дерево <code>main</code>, а не планируемую архитектуру. Обновлено по коммиту <code>f0add20</code>.

## Схема компонентов

~~~text
Windows / Linux / macOS
└── crates/anilot-app (GPUI)
    ├── crates/anilot-core   — Anixart API, каталог, аккаунты, сеть, источники, загрузки
    └── crates/anilot-player — libmpv, команды, события, video output

Android
└── platform/android-compose (Kotlin / Jetpack Compose)
    └── platform/ffi (UniFFI + JNI)
        ├── crates/anilot-core
        └── crates/anilot-player (libmpv.so → SurfaceView)

iOS
└── platform/ios-swiftui (Swift / SwiftUI)
    └── platform/ffi (UniFFI + C bridge)
        ├── crates/anilot-core
        └── crates/anilot-player (static libmpv / MPVKit → CAMetalLayer)
~~~

Desktop вызывает Rust crates напрямую. Android и iOS используют самостоятельные нативные UI и отдельный FFI workspace; GPUI на телефонах не запускается.

## Структура репозитория

| Путь | Назначение |
| --- | --- |
| <code>Cargo.toml</code> / <code>Cargo.lock</code> | Корневой Rust workspace: core, player и desktop app |
| <code>crates/anilot-core</code> | Anixart API, HTTP, модели, источники, загрузки, изображения, Shikimori, AniSkip и storage |
| <code>crates/anilot-player</code> | Общий backend libmpv, controller, события, настройки и video rendering |
| <code>crates/anilot-app</code> | Desktop UI на GPUI |
| <code>platform/ffi</code> | Отдельный Cargo workspace: UniFFI Engine, PlayerHandle, JNI/C surface adapters |
| <code>platform/android-compose</code> | Android-приложение на Kotlin/Jetpack Compose |
| <code>platform/ios-swiftui</code> | iOS-приложение на SwiftUI и XcodeGen |
| <code>scripts/build-android-compose.sh</code> | Генерация Kotlin bindings, Android FFI, media dependencies и APK |
| <code>scripts/build-ios-swiftui.sh</code> | Swift bindings, iOS static library, MPVKit и IPA |
| <code>scripts/build-mpv</code> | Pinned версии и build scripts медиастека |
| <code>docs</code> | Архитектура, player, mobile, sources, routes, release UI, лицензии и hardware tests |
| <code>.github/workflows/ci.yml</code> | CI core, desktop, Android, iOS и release tags |

В корневой workspace входят три Rust crates. <code>platform/ffi</code> собирается отдельно, чтобы JNI/UniFFI-зависимости не попадали в desktop-сборку. Старых каталогов <code>platform/android</code>, <code>platform/ios</code>, <code>platform/mobile</code> и прежних <code>scripts/build-android.sh</code> / <code>scripts/build-ios.sh</code> в текущем дереве нет; не используйте эти пути в инструкциях.

## Rust core: anilot-core

Core не зависит от GPUI, Compose или SwiftUI.

| Модуль | Ответственность |
| --- | --- |
| <code>anixart/client.rs</code> | Клиент Anixart: авторизация, сессия, зеркала API, typed helpers и универсальный call |
| <code>anixart/sign.rs</code> | Заголовки мобильного клиента Anixart 11: <code>User-Agent</code>, одноразовый <code>Sign</code>, <code>API-Version</code> |
| <code>torrent/</code> | Трекеры, разбор названий раздач, TorrServer |
| <code>torrent_checksum.rs</code> | Проверка SHA-256 TorrServer (пока не подключена к установке) |
| <code>anixart/routes.rs</code> | Таблица 285 маршрутов API: 166 GET и 119 POST |
| <code>anixart/models.rs</code> | Модели релизов, серий, аккаунтов, списков, статей и ответов API |
| <code>http.rs</code> | Раздельные HTTP-профили API, изображений и загрузок; timeout/retry, Range и потоковое чтение |
| <code>sources.rs</code> | Kodik, Libria/AniLiberty, Sibnet, прямые URL и generic player pages |
| <code>providers.rs</code> | Специализированные адаптеры видеохостингов |
| <code>external.rs</code> | Поиск AnimeLib, AnimeVost, SameBand и YummyAnime; сопоставление с каталогом Anixart |
| <code>hls.rs</code> | HLS master/media playlists, варианты качества, ключи и IV |
| <code>subtitles.rs</code> | Поиск и разбор SRT, WebVTT и ASS/SSA |
| <code>download.rs</code> | Очередь загрузок, HTTP Range, сборка HLS и AES-128 HLS |
| <code>images.rs</code> | Нормализация URL, HTTPS, fallback/proxy, проверка и thumbnails |
| <code>shikimori.rs</code> | OAuth и синхронизация списков/прогресса |
| <code>titlematch.rs</code> | Консервативное сопоставление релизов с Shikimori |
| <code>aniskip.rs</code> | MAL ID через Shikimori, интервалы AniSkip и кэш |
| <code>settings.rs</code> / <code>storage.rs</code> | Настройки, локальные данные, аккаунты и позиции просмотра |
| <code>crypto.rs</code> | AES-256-GCM для сохранённых паролей |
| <code>update.rs</code> | Проверка GitHub Releases; автоустановка обновлений не реализована |

### Anixart и сеть

Anixart использует неофициальный API и несколько базовых адресов/зеркал. Клиент выбирает доступный адрес, кэширует результат probe и использует ограниченный failover при сетевых сбоях или серверных ошибках. Это не гарантирует доступность API, корректность каждого endpoint или неизменность схемы ответов.

<code>routes.rs</code> — декларативная таблица методов и шаблонов путей. Универсальный <code>AnixartClient::call</code> позволяет вызвать маршрут из таблицы; typed methods и модели реализованы для используемой приложением части API. <code>routes_parity</code> сверяет таблицу с контрольным списком и отправляет запросы на локальный тестовый сервер. Тест не проверяет доступность реального Anixart сервера.

HTTP слой разделяет короткие API-запросы, изображения и потоковые загрузки. Повторы ограничены подходящими сетевыми/server ошибками; обычные API 4xx не следует бесконечно повторять.

### Данные и безопасность

Основное хранилище — JSON в каталоге данных приложения; рядом находится ключ шифрования сохранённых паролей. Пароли шифруются AES-256-GCM с отдельным nonce. Ключ и ciphertext находятся в одном приватном каталоге, поэтому это защита данных в состоянии покоя, а не эквивалент системного Keychain/Keystore. Не публикуйте store, secret key, backups или диагностические файлы с данными аккаунта.

## Desktop UI: anilot-app

<code>crates/anilot-app</code> — GPUI-приложение Windows/Linux/macOS:
- <code>app.rs</code> — состояние приложения, навигация, данные, аккаунт и экраны;
- <code>views.rs</code>, <code>desktop.rs</code> — экраны и desktop layout;
- <code>collections.rs</code> — коллекции;
- <code>community.rs</code> — комментарии, рейтинги и общие социальные блоки;
- <code>release.rs</code> — карточка релиза, комментарии, озвучки, источники и серии;
- <code>social.rs</code> — лента, статьи, каналы, профили и друзья;
- <code>downloads.rs</code> — очередь загрузок и локальные файлы;
- <code>player_ui.rs</code>, <code>playback.rs</code> — встроенный player UI и внешние плееры;
- <code>plane_host.rs</code> — соединение GPUI с native video planes;
- <code>settings_ui.rs</code>, <code>theme.rs</code> — настройки и оформление;
- <code>backend.rs</code> — backend-сервисы, storage paths и изображения.

Сетевые/файловые операции и создание плеера не должны блокировать render callback или UI thread. Desktop подключает Rust crates напрямую, без FFI.

## Общий плеер: anilot-player

<code>PlayerController</code> — неблокирующий API управления libmpv. Команды сериализуются в очередь; отдельный event loop читает события mpv и публикует <code>PlayerSnapshot</code> / <code>PlayerEvent</code>. <code>FakeMpv</code> позволяет тестировать state machine без запуска реальной библиотеки.

Обычный desktop вывод — platform-native video plane:

| Платформа | Вывод |
| --- | --- |
| Windows | Нативное Win32 окно-подложка под GPUI; libmpv получает HWND через <code>wid</code> и владеет D3D11 output |
| Linux X11 | Нативное X11 окно-подложка под GPUI; libmpv получает XID через <code>wid</code> и использует X11/EGL |
| Linux Wayland | <code>wl_subsurface</code> под GPUI; render API libmpv пишет в EGL sink |
| macOS | OpenGL render API пишет NV12 в IOSurface/CVPixelBuffer; GPUI показывает surface в своей сцене |

На Windows/X11/Wayland окно GPUI оставляет прозрачную область над видео, controls рисуются поверх. На macOS кадр включается в сцену GPUI как surface. Если native plane не создаётся или отказывает, player переходит на memory output. <code>ANILOT_SOFTWARE_VIDEO=1</code> принудительно выбирает этот резервный путь. Memory output использует BGRA frames; при наличии OpenGL offscreen renderer доступны GLSL shaders, иначе остаётся software rendering без GLSL.

Подробности GPU sync и ограничения проверок: [PLAYER_ARCHITECTURE.md](PLAYER_ARCHITECTURE.md) и [ZERO_COPY.md](ZERO_COPY.md).

## Native mobile FFI

<code>platform/ffi</code> экспортирует <code>Engine</code> и <code>PlayerHandle</code> через UniFFI. Мост имеет отдельный manifest, generated Kotlin/Swift bindings создаются во время сборки и не хранятся в Git. Модели передаются как records/JSON; сырые <code>Surface</code> и <code>CAMetalLayer</code> управляются JNI/C адаптерами.

Android удерживает <code>Surface</code> через JNI GlobalRef и sequence counter защищает от attach устаревшей поверхности после <code>surfaceDestroyed</code>. Перед освобождением проверяется, что mpv отпустил видеовыход; если подтверждения нет, выполняется hard reset mpv до освобождения объекта.

iOS передаёт <code>CAMetalLayer*</code> через C bridge. Swift <code>PlayerModel</code> удерживает слой до подтверждённого detach/close и перенастраивает видеовыход при изменении размера. MPVKit использует Vulkan/MoltenVK; iOS PiP не реализован.

## Сборка, проверки и доказательства

~~~bash
cargo test -p anilot-core
cargo test -p anilot-player --features testing
cargo test --manifest-path platform/ffi/Cargo.toml
cargo check -p anilot-app --all-targets
cargo check --manifest-path platform/ffi/Cargo.toml
cargo check --manifest-path platform/ffi/Cargo.toml --features android
~~~

Ignored smoke test настоящей libmpv:

~~~bash
ANILOT_LIBMPV_TEST=1 cargo test -p anilot-player --test libmpv_smoke -- --ignored --nocapture --test-threads=1
~~~

Текущий CI проверяет core/player/FFI, compile desktop app, desktop builds для Windows/Linux, macOS .dmg (Apple Silicon и Intel), подписанные Android release APK (arm64-v8a, armeabi-v7a, x86_64, x86) и iOS unsigned IPA. Real-libmpv smoke tests запускаются на Linux core и в desktop и macOS matrix. Эти smoke tests проверяют в том числе memory output, а не полноэкранное отображение native plane в реальном GPU окружении.

Публикация релиза по тегу требует успеха всех заданий (core, desktop, macOS, Android, iOS) и наличия всех девяти артефактов.

## Связанные документы

- [Плеер и статус проверок](PLAYER_ARCHITECTURE.md)
- [Desktop GPU planes](ZERO_COPY.md)
- [Нативные мобильные клиенты](NATIVE_MOBILE.md)
- [План аппаратной проверки](HARDWARE_TEST_PLAN.md)
- [Видеоисточники](SOURCES.md)
- [Маршруты Anixart](ANIXART_ROUTES.md)
- [Страница релиза](RELEASE_PAGE.md)
- [Сторонние компоненты и лицензии](THIRD_PARTY.md)
