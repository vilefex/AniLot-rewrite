# Нативные мобильные клиенты

Документ описывает активные мобильные приложения из main: Android на Jetpack Compose и iOS на SwiftUI. Каталоги <code>platform/android</code>, <code>platform/ios</code> и <code>platform/mobile</code> оставлены в репозитории как legacy GPUI Mobile prototype; текущие сборки ими не пользуются.

## Текущая схема

| Платформа | UI | Проект | Доступ к общему Rust |
| --- | --- | --- | --- |
| Windows / Linux / macOS | GPUI | <code>crates/anilot-app</code> | Прямые зависимости <code>anilot-core</code> и <code>anilot-player</code> |
| Android | Kotlin / Jetpack Compose | <code>platform/android-compose</code> | UniFFI → <code>platform/ffi</code> → Rust crates; JNI для native Surface |
| iOS | Swift / SwiftUI | <code>platform/ios-swiftui</code> | UniFFI → <code>platform/ffi</code> → Rust crates; C bridge для CAMetalLayer |

~~~text
Compose / SwiftUI
      │
      │ UniFFI-generated Kotlin / Swift bindings
      ▼
platform/ffi: Engine + PlayerHandle
      ├── anilot-core
      └── anilot-player ── libmpv
             ▲                    ▲
             │                    │
       JSON / models        JNI Surface (Android)
                            CAMetalLayer pointer (iOS, C bridge)
~~~

GPUI используется только в desktop-клиенте. У мобильных приложений собственные навигация, жизненный цикл, компоновка и системные интеграции. Общий Rust core обеспечивает согласованную бизнес-логику, а не идентичную пиксельную вёрстку.

## UniFFI bridge

<code>platform/ffi</code> — отдельный Cargo workspace, чтобы зависимости FFI не включались в корневую desktop-сборку. Библиотека <code>anilot_ffi</code> собирается как cdylib, staticlib и Rust library. Основные файлы:
- <code>lib.rs</code> — UniFFI Engine: сессия, Anixart, поиск, каталог, релизы, списки, оценки, история, аккаунт и базовые настройки;
- <code>extra.rs</code> — загрузки, AniSkip, Shikimori, профили, друзья, каналы, статьи, обновления и дополнительные методы;
- <code>jobs.rs</code> — управление загрузками и синхронизацией;
- <code>player.rs</code> — PlayerHandle, команды libmpv, события и lifecycle native surface;
- <code>native_surface.rs</code> — низкоуровневая JNI/C часть.

Модели передаются через UniFFI как поддерживаемые типы и JSON-сериализацию. Сырые Android/iOS pointers не передаются обычными UniFFI аргументами. Сгенерированные файлы Kotlin и Swift создаются build scripts и не коммитятся.

**Граница FFI синхронная.** Сетевые, файловые и другие длительные методы нельзя вызывать на главном UI-потоке. В Android <code>Api.kt</code> переводит операции на <code>Dispatchers.IO</code>; Swift-клиент использует <code>Task.detached</code> для блокирующих вызовов и возвращает изменения UI state на MainActor. Новый метод следует прокладывать последовательно: Rust Engine → UniFFI export → generated binding → Kotlin/Swift API wrapper → экран и модель UI.

### Экспортируемые области

| Область | Возможности |
| --- | --- |
| Аккаунт | Вход, сохранённые аккаунты, восстановление сессии, выход |
| Каталог | Главная/обзор, интересное, рекомендации, онгоинги, каталог, поиск, история поиска, расписание |
| Релиз | Карточка, комментарии, оценки, избранное, статусы списка, озвучки, источники и серии |
| Социальная часть | Профили, списки и оценки пользователей, друзья/заявки, лента, статьи и каналы |
| Просмотр | Разрешение stream URL, AniSkip, отметка серии просмотренной, переходы между сериями |
| Загрузки | Очередь, отмена, повтор, завершённые задания, локальные файлы и очистка |
| Shikimori | Авторизация, импорт/экспорт списков и синхронизация прогресса |
| Настройки | Тема, акцент, плеер, сеть, кэш и проверка GitHub Release |

Наличие метода в FFI само по себе не означает, что каждая платформа показывает идентичный экран или одинаково использует каждую опцию. Сверяйте таблицу с соответствующим native UI при изменении пользовательского сценария.

## Android: Compose

Активный проект: <code>platform/android-compose</code>.

| Параметр | Значение |
| --- | --- |
| UI | Kotlin + Jetpack Compose |
| applicationId | <code>org.aateam.anilot</code> |
| Kotlin namespace | <code>dev.anilot.app</code> |
| compile / target SDK | 34 / 34 |
| min SDK | 26 |
| ABI APK | Только <code>arm64-v8a</code> |
| Java | 17 |
| Android NDK в CI | 26.1.10909125 |
| Gradle wrapper | 8.9 |
| Результат CI | Debug APK |

Точка входа — <code>MainActivity</code>; API wrapper — <code>Api.kt</code>; настройки — <code>SettingsScreens.kt</code>; социальные экраны — <code>Social.kt</code>; карточка релиза — <code>ReleaseScreen.kt</code>; загрузки — <code>Downloads.kt</code>.

### Android player

<code>PlayerActivity</code> использует <code>SurfaceView</code> и Compose controls. <code>PlayerHandle</code> создаётся для экрана воспроизведения, а native Surface подключается через JNI. На Android libmpv/FFmpeg и транзитивные динамические библиотеки упаковываются в <code>jniLibs/arm64-v8a</code>. ABI и runtime зависимости должны совпадать; build script проверяет ELF dependencies и необходимые libc++ symbols.

PiP реализован в коде Android-клиента: Activity обновляет состояние режима, а Rust PlayerHandle хранит и передаёт состояние контроллера. Это не считается подтверждённым на всех устройствах до проверки на физических телефонах. Поведение зависит от системного PiP, разрешений, версии Android и производителя.

### Сборка Android

Требуются Android SDK, Android NDK, JDK 17, Rust stable, target <code>aarch64-linux-android</code>, <code>cargo-ndk</code>, Gradle 8.9, Meson, Ninja, NASM, pkg-config и инструменты media build scripts.

~~~bash
rustup target add aarch64-linux-android
cargo install cargo-ndk --locked

export ANDROID_SDK_ROOT="$ANDROID_HOME"
export ANDROID_NDK_HOME="$ANDROID_HOME/ndk/26.1.10909125"
bash scripts/build-android-compose.sh
~~~

Результат:

~~~text
platform/android-compose/app/build/outputs/apk/debug/app-debug.apk
~~~

Скрипт генерирует Kotlin UniFFI bindings, подключает Android media dependencies и Anime4K, собирает Rust FFI с JNI, проверяет нативные зависимости и запускает <code>assembleDebug</code>. Для повторного использования уже собранной медиазависимости поддерживается <code>SKIP_MPV_BUILD=1</code>; используйте его только если локальные артефакты соответствуют pinned версиям из <code>scripts/build-mpv/versions.env</code>.

## iOS: SwiftUI

Активный проект: <code>platform/ios-swiftui</code>.

| Параметр | Значение |
| --- | --- |
| UI | Swift + SwiftUI |
| Bundle ID | <code>org.aateam.AniLot</code> |
| Deployment target | iOS 16.0 |
| Swift | 5.9 |
| Архитектура CI IPA | ARM64 |
| Результат CI | Неподписанный IPA |

SwiftUI app и route state находятся в <code>AniLotApp.swift</code>; API wrapper и session recovery — в <code>Api.swift</code> и соседних API файлах; player и CAMetalLayer lifecycle — в <code>PlayerView.swift</code>; настройки — в <code>SettingsViews.swift</code>; релиз — в <code>ReleaseView.swift</code>; социальные экраны — в <code>SocialViews.swift</code>.

### iOS player

SwiftUI video view предоставляет <code>CAMetalLayer</code>; Rust получает его через C bridge. Swift <code>PlayerModel</code> удерживает активный layer сильной ссылкой, пока native video output может его использовать. При уходе в фон видеодорожка отключается; аудио может продолжаться. При возвращении подключение восстанавливается без принудительной смены пользовательского состояния паузы.

MPVKit 0.40.0 используется как локальный Swift Package/XCFramework и статически связывается с FFI для iOS. Рендеринг MPVKit идёт через Vulkan/MoltenVK. iOS PiP не реализован: текущая схема CAMetalLayer не предоставляет кадры в формате CMSampleBuffer, необходимом текущей интеграции с <code>AVPictureInPictureController</code>.

### Сборка iOS

Требуются macOS, Xcode 15+, Xcode Command Line Tools, Rust stable, target <code>aarch64-apple-ios</code>, XcodeGen, CMake, Meson, Ninja, NASM и pkg-config.

~~~bash
rustup target add aarch64-apple-ios
brew install xcodegen cmake meson ninja nasm pkg-config
bash scripts/build-ios-swiftui.sh
~~~

Результат:

~~~text
platform/ios-swiftui/AniLot.ipa
~~~

Скрипт генерирует Swift bindings, собирает Rust static library для устройства и simulator slice в соответствующем сценарии, собирает MPVKit/XCFramework и шейдеры, генерирует Xcode project через XcodeGen и упаковывает приложение. IPA из CI неподписан; для установки на устройство нужны соответствующая подпись и provisioning profile.

## Управление native surface и потоками

- Не освобождайте native Surface/CAMetalLayer, пока libmpv может его использовать.
- Android Surface передаётся через JNI GlobalRef; iOS layer сохраняется на стороне Swift до подтверждённого detach/close.
- Смена поверхности и её освобождение сериализованы в PlayerHandle.
- Подтверждение освобождения основывается на фактическом состоянии видеовыхода <code>current-vo</code>, а не фиксированной задержке.
- Если libmpv не подтверждает освобождение, приложение уничтожает экземпляр mpv до освобождения native object; при следующем attach сессия может быть поднята заново с сохранением позиции и паузы.
- Android sequence counter защищает от гонки, когда <code>surfaceDestroyed</code> пришёл после создания Surface, но до начала attach.
- Для iOS повторные события foreground/background синхронизируются; resize перенастраивает видеовыход на том же CAMetalLayer.

Детальная модель мьютексов, аварийного reset, событий и тестов находится в [PLAYER_ARCHITECTURE.md](PLAYER_ARCHITECTURE.md).

| Возможность | Android | iOS |
| --- | --- | --- |
| Встроенный libmpv | Да, SurfaceView | Да, CAMetalLayer / MPVKit |
| Аппаратное декодирование | MediaCodec при поддержке сборки/устройства | VideoToolbox при поддержке сборки/устройства |
| PiP | Реализован в коде, нужна проверка на устройстве | Не реализован |
| Видео в фоне | Зависит от системного PiP; проверка обязательна | Видеовыход отключается; аудио может продолжаться |
| Внешние плееры | mpv-android, VLC, системный обработчик | VLC, Outplayer, nPlayer, системное меню |
| Скачанные файлы | Открытие через FileProvider | Системный share sheet / Files |

Внешние плееры могут не принимать Referer, не возвращать позицию или событие окончания серии. Поэтому автопропуск, сохранение позиции и переход к следующей серии зависят от выбранного player integration.

## Глубокие ссылки и системные интеграции

- Обе платформы регистрируют схему AniLot для возврата из Shikimori OAuth и обработки кода авторизации.
- Android открывает внешние URL и плееры через Intent; скачанные файлы выдаёт через FileProvider.
- iOS использует UIApplication URL opening и системное меню «Поделиться» для локальных файлов.
- Синхронные FFI вызовы и декодирование JSON выполняются в фоне, UI state обновляется на главном потоке.
- Проверка обновлений открывает подходящий GitHub Release asset; приложение не устанавливает обновления автоматически.

## Legacy-код

Следующие пути не являются активными native-клиентами:
- <code>platform/android</code> — старая GPUI Mobile/NativeActivity интеграция;
- <code>platform/ios</code> — старый XcodeGen/GPUI Mobile host;
- <code>platform/mobile</code> — старый Rust GPUI Mobile crate;
- <code>scripts/build-android.sh</code>, <code>scripts/build-ios.sh</code> — прежние build scripts.

Не добавляйте новые функции в legacy-пути, если задача специально не касается миграции/удаления legacy. Рабочие изменения мобильного интерфейса вносятся в Compose/SwiftUI проекты и <code>platform/ffi</code>.

## Проверка перед выпуском

CI подтверждает сборку APK/IPA, ABI и структурные проверки пакетов, но не заменяет ручной тест:
- Android: запуск на физическом arm64 устройстве, вход/восстановление сессии, HTTPS/HLS, поворот SurfaceView, смена серий, потеря/возврат Surface, PiP вход/выход, скачанный файл, внешние плееры, audio/subtitle и seek gestures.
- iOS: запуск на iPhone, вход/восстановление, playback и subtitle tracks, background/foreground с сохранением позиции и pause state, поворот и новый CAMetalLayer, закрытие player screen, загрузка и share sheet.
- Обе платформы: Shikimori OAuth callback, импорт/экспорт, отказ API mirror, очистка кэша, dark/light theme и accent.

Результаты ручной проверки добавляйте только после фактического выполнения на обозначенном устройстве.
