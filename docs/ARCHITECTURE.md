# Архитектура AniLot

Документ описывает состояние исходного кода в main, а не раннюю архитектуру прототипов. Активные клиенты: GPUI на desktop, Jetpack Compose на Android и SwiftUI на iOS. Общая бизнес-логика, сеть и плеер находятся в Rust.

## Краткая схема

~~~text
Windows / Linux / macOS
└── crates/anilot-app (GPUI)
    ├── crates/anilot-core   — Anixart, каталог, аккаунт, сеть, источники, загрузки
    └── crates/anilot-player — libmpv, состояние, команды, события, рендеринг

Android
└── platform/android-compose (Kotlin / Jetpack Compose)
    └── platform/ffi (UniFFI / JNI)
        ├── crates/anilot-core
        └── crates/anilot-player (libmpv.so → SurfaceView)

iOS
└── platform/ios-swiftui (Swift / SwiftUI)
    └── platform/ffi (UniFFI / C bridge)
        ├── crates/anilot-core
        └── crates/anilot-player (static libmpv → CAMetalLayer)
~~~

На desktop приложение напрямую использует Rust crates. Мобильные UI — самостоятельные нативные проекты; они не запускают GPUI и не используют старую GPUI Mobile wrapper-обвязку.

## Структура workspace и активные каталоги

| Путь | Назначение | Текущий статус |
| --- | --- | --- |
| <code>crates/anilot-core</code> | Anixart API, модели, HTTP, источники, хранилище, загрузки, Shikimori, AniSkip | Активен |
| <code>crates/anilot-player</code> | Общий движок воспроизведения на libmpv | Активен |
| <code>crates/anilot-app</code> | Desktop-приложение на GPUI | Windows / Linux / macOS |
| <code>platform/ffi</code> | UniFFI Engine, JNI/C интерфейсы и native surface lifecycle | Мобильный мост |
| <code>platform/android-compose</code> | Android UI на Kotlin/Jetpack Compose | Активен |
| <code>platform/ios-swiftui</code> | iOS UI на SwiftUI и XcodeGen | Активен |
| <code>scripts/build-mpv</code> | Получение/сборка libmpv, FFmpeg, MPVKit и Anime4K | Активные build scripts |
| <code>docs</code> | Архитектура, плеер, мобильные клиенты, источники и лицензии | Документация |
| <code>platform/android</code>, <code>platform/ios</code>, <code>platform/mobile</code> | Старый GPUI Mobile prototype | Legacy, текущим CI не собирается |
| <code>scripts/build-android.sh</code>, <code>scripts/build-ios.sh</code> | Старые мобильные build scripts | Legacy |

Корневой Cargo workspace использует resolver 2, Rust edition 2021 и состоит из трёх crates: core, player и desktop app. У <code>platform/ffi</code> отдельный Cargo workspace: мобильный FFI не добавляется к desktop workspace. Legacy <code>platform/mobile</code> также имеет отдельный manifest.

Старые каталоги сохранены в Git, поэтому их наличие в дереве не означает, что они являются актуальным приложением. Текущий workflow собирает <code>platform/android-compose</code> и <code>platform/ios-swiftui</code>, а не legacy каталоги. Скрипт <code>scripts/remove-legacy-mobile.sh</code> — одноразовый вспомогательный сценарий удаления старого слоя; он не является частью обычной сборки.

## Слои Rust

### anilot-core: доменная и сетевая логика

Core не зависит от UI-фреймворка. Ключевые модули:

| Модуль | Ответственность |
| --- | --- |
| <code>anixart/client.rs</code> | Авторизация и восстановление сессии; зеркала API; главная, поиск, каталог, расписание, релизы, серии, списки, избранное, история, профили, друзья, лента, статьи, каналы, оценки и комментарии |
| <code>anixart/models.rs</code> | Модели ответов Anixart и терпимый разбор полей, которые API может отдавать в разных типах |
| <code>http.rs</code> | HTTP-клиенты с раздельными профилями для API, изображений и загрузок; таймауты, повторы, потоковое чтение и Range |
| <code>sources.rs</code> | Разбор Kodik, Libria/AniLiberty, Sibnet, прямых ссылок и общих конфигураций плееров |
| <code>providers.rs</code> | Специализированное извлечение потоков с других видеохостингов |
| <code>external.rs</code> | Поиск AnimeLib, AnimeVost, SameBand и YummyAnime; объединение внешних источников с Anixart |
| <code>hls.rs</code> | Разбор master/media HLS playlist, вариантов качества, ключей и IV |
| <code>subtitles.rs</code> | Поиск субтитров в HTML и конфигурациях плееров; SRT, WebVTT, ASS/SSA |
| <code>download.rs</code> | Файловые загрузки, возобновление HTTP Range, HLS-сегменты и AES-128 |
| <code>images.rs</code> | Нормализация URL, HTTPS, fallback/proxy, проверка изображений и уменьшение постеров |
| <code>shikimori.rs</code> | Выбор доступного зеркала, OAuth, импорт/экспорт списков и прогресса |
| <code>titlematch.rs</code> | Сопоставление релизов с Shikimori по названию, году и числу серий; неоднозначные варианты отклоняются |
| <code>aniskip.rs</code> | Получение MAL ID через Shikimori, запрос интервалов AniSkip и кэширование |
| <code>settings.rs</code> | Настройки, состояние списков, сохранённые аккаунты, источники и позиции воспроизведения |
| <code>storage.rs</code> | Локальное JSON-хранилище, память и пакетная атомарная запись |
| <code>crypto.rs</code> | Шифрование сохранённого пароля AES-256-GCM |
| <code>update.rs</code> | Проверка GitHub Release; автоматическая установка обновлений не реализована |

Клиент Anixart использует неофициальный API и список зеркал. Доступность endpoint и поведение сервера могут измениться независимо от AniLot. Ошибки API/HTTP преобразуются в сообщения для пользователя. Сохранённая сессия может быть восстановлена; при истечении токена используется повторная авторизация сохранённым паролем, если он сохранён и соответствующая настройка включена.

### anilot-app: desktop UI

<code>anilot-app</code> — GPUI-клиент для Windows, Linux и macOS. Основные области:
- <code>app.rs</code> — состояние приложения, навигация, загрузка данных, аккаунт и экраны;
- <code>views.rs</code>, <code>desktop.rs</code> — экраны, адаптивная desktop-оболочка, панели и сетки;
- <code>release.rs</code> — карточка релиза, озвучки/источники/серии, комментарии, видео и переход к просмотру;
- <code>social.rs</code> — лента, статьи, каналы, профили и друзья;
- <code>downloads.rs</code> — очередь загрузок, прогресс, отмена, повторы и локальные файлы;
- <code>player_ui.rs</code>, <code>playback.rs</code> — встроенный libmpv UI и внешние плееры;
- <code>settings_ui.rs</code>, <code>theme.rs</code> — настройки, палитра и акцент;
- <code>backend.rs</code> — backend-клиенты, локальные файлы данных и загрузчик изображений.

Блокирующие операции не должны выполняться в UI-потоке: GPUI использует фоновые задачи, а UI получает результаты отдельно. Загрузка изображений отделена от обычных API-запросов; для миниатюр сохраняются уменьшенные изображения.

### anilot-player: общий playback engine

Это отдельная подсистема, не привязанная к GPUI. Публичный <code>PlayerController</code> принимает команды неблокирующим API и передаёт их в последовательную очередь. Отдельный event loop читает события libmpv, следит за свойствами и публикует <code>PlayerSnapshot</code>/<code>PlayerEvent</code>. Подробности описаны в [PLAYER_ARCHITECTURE.md](PLAYER_ARCHITECTURE.md).

В crate входят:
- абстракция <code>MpvBackend</code> и динамический/статический backend libmpv;
- очередь команд, цикл событий и модель состояния;
- сессии потоков с HTTP-заголовками и внешними субтитрами;
- выбор аудио-, видео- и subtitle-дорожек, качества, скорости и громкости;
- позиция воспроизведения, переход к следующей серии, порог просмотра и AniSkip;
- настройки аппаратного декодирования и восстановления после ошибки;
- Anime4K/GLSL shader profiles;
- desktop-видеовывод в память и опциональный OpenGL renderer.

Для тестов используется FakeMpv; отдельные ignored smoke tests работают с настоящей libmpv. FakeMpv не доказывает, что конкретный видеодрайвер или физическое устройство корректно выводит изображение.

## Мобильный FFI

<code>platform/ffi</code> экспортирует Rust <code>Engine</code> через UniFFI. На границе используются сериализованные модели/JSON и типизированные ошибки. Методы Engine синхронные: Kotlin и Swift вызывают сетевые и длительные операции из фоновых контекстов, а не с главного UI-потока. Kotlin bindings и Swift bindings генерируются build scripts и не хранятся в Git.

Нативные указатели видеоповерхности не передаются как обычные UniFFI-объекты:
- Android передаёт объект <code>Surface</code> в JNI; Rust держит GlobalRef до подтверждённого освобождения видеовыхода.
- iOS передаёт указатель <code>CAMetalLayer</code> через C bridge; Swift удерживает слой, пока libmpv может его использовать.

Управление жизненным циклом поверхности сосредоточено в <code>platform/ffi/src/player.rs</code>. При неподтверждённом освобождении Rust уничтожает экземпляр mpv до освобождения native object; следующая поверхность может восстановить сессию с сохранённой позицией и состоянием паузы.

## Видео и рендеринг

### Desktop

Desktop использует libmpv render API и выдаёт кадры в память. GPUI отображает последний готовый кадр как обычное изображение внутри своего окна. Это позволяет использовать общий слой управления поверх видео и не создавать отдельное дочернее окно mpv в стандартном пути. Размер output ограничен 1920×1080; если UI не успевает отрисовать все кадры, хранится последний кадр.

Встроенный OpenGL путь создаёт невидимый контекст (EGL на Linux, WGL на Windows, CGL на macOS), выводит кадр во внеэкранный буфер и возвращает его в тот же memory output. Он используется для GLSL Anime4K. Если OpenGL context или renderer недоступен, приложение переключается на программный путь: видео продолжает работать, но GLSL-шейдеры недоступны. <code>ANILOT_SOFTWARE_VIDEO=1</code> принудительно отключает дополнительный OpenGL путь.

### Android

Compose UI общается с Rust через UniFFI. PlayerActivity использует SurfaceView; JNI передаёт Surface в PlayerHandle. Плеер создаётся без активного видеовыхода, а при готовности Surface видеовыход подключается. ABI текущего APK — только <code>arm64-v8a</code>. PiP реализован в коде Android-клиента, но требует ручной проверки на физических устройствах и разных оболочках производителя.

### iOS

SwiftUI использует MPVKit/libmpv с <code>CAMetalLayer</code>. MPVKit рендерит через Vulkan/MoltenVK; это не штатный Metal video output mpv. При уходе приложения в фон видеодорожка отключается, звук может продолжаться; при возвращении поверхность подключается заново с сохранением сессии и состояния паузы. iOS PiP не реализован.

## Состояние данных и безопасность

Настройки, список сохранённых аккаунтов, история поиска, выбранные источники, позиции воспроизведения и записи загрузок хранятся локально в каталоге данных приложения. Основное хранилище — <code>store.json</code>; рядом находится отдельный <code>secret.key</code>. Сохранённые пароли Anixart шифруются AES-256-GCM с новым nonce; ключ находится в том же приватном каталоге приложения, а не в системном Keychain/Keystore. Это защита данных в состоянии покоя, а не защита от вредоносного процесса, имеющего доступ ко всему каталогу. Старые записи паролей предыдущего формата мигрируют при чтении.

Приложение обращается к Anixart, выбранным видеопровайдерам/CDN, Shikimori, AniSkip, GitHub при проверке обновлений и прокси изображений, если прокси настроен. Не передавайте другим людям <code>store.json</code>, <code>secret.key</code>, резервную копию каталога данных или логи, которые могут содержать сведения об аккаунте.

## Сборка и проверка

| Область | Фактический путь CI |
| --- | --- |
| Rust core/player/FFI | Тесты crates и FFI; compile check desktop app и FFI, включая Android JNI feature |
| Desktop | Windows x86_64, Linux x86_64, macOS Intel x86_64; настоящий libmpv smoke test и архив |
| Android | <code>platform/android-compose</code>, debug APK, проверка APK/ABI/нативных библиотек/символов/шейдеров |
| iOS | <code>platform/ios-swiftui</code>, unsigned IPA, проверка bundle, arm64, libmpv symbols и шейдеров |

Проверенный снимок на 6 декабря 2026 года: workflow [#47661085067](https://github.com/vilefex/AniLot-rewrite/actions/runs/47661085067) для коммита <code>a9255dba8247</code> завершился успешно; jobs core, Windows, Linux, macOS, Android и iOS имеют conclusion success. Это состояние конкретного запуска, а не гарантия будущих запусков и не замена ручному тестированию физического устройства. Release job в этом запуске был пропущен, поскольку это был push, а не version tag.

### Команды локальной проверки

~~~bash
cargo test -p anilot-core
cargo test -p anilot-player --features testing
cargo test --manifest-path platform/ffi/Cargo.toml

cargo check -p anilot-app --all-targets
cargo check --manifest-path platform/ffi/Cargo.toml
cargo check --manifest-path platform/ffi/Cargo.toml --features android

# Требует совместимую установленную libmpv:
ANILOT_LIBMPV_TEST=1 cargo test -p anilot-player --test libmpv_smoke -- --ignored --nocapture --test-threads=1

# Живые запросы к внешним сервисам:
cargo test -p anilot-core --test live -- --ignored --nocapture
~~~

Android и iOS требуют соответствующих SDK и платформенных инструментов. CI-сборка APK/IPA подтверждает формирование и структурные проверки артефакта, но не проверяет на реальном телефоне поворот, PiP, жесты, видеодекодер и поведение каждого драйвера.

## Связанные документы

- [Нативные мобильные клиенты](NATIVE_MOBILE.md)
- [Встроенный плеер](PLAYER_ARCHITECTURE.md)
- [Страница релиза](RELEASE_PAGE.md)
- [Видеоисточники](SOURCES.md)
- [Сторонние компоненты и лицензии](THIRD_PARTY.md)
