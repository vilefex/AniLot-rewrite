# Нативные мобильные клиенты

[← Оглавление](README.md) · [README проекта](../README.ru.md)

Документ описывает активные мобильные приложения из <code>main</code>: Android на Jetpack Compose и iOS на SwiftUI. Обновлено по коммиту <code>f0add20</code>. Старые GPUI Mobile каталоги в текущем дереве отсутствуют.

## Схема

| Платформа | UI | Проект | Доступ к Rust |
| --- | --- | --- | --- |
| Android | Kotlin / Jetpack Compose | <code>platform/android-compose</code> | UniFFI Engine/PlayerHandle + JNI для Surface |
| iOS | Swift / SwiftUI | <code>platform/ios-swiftui</code> | UniFFI Engine/PlayerHandle + C bridge для CAMetalLayer |

~~~text
Android Compose / iOS SwiftUI
          │
          │ generated Kotlin / Swift bindings
          ▼
     platform/ffi
       ├── Engine ───── crates/anilot-core
       └── PlayerHandle ─ crates/anilot-player ─ libmpv
             ├── Android JNI: Surface + GlobalRef
             └── iOS C bridge: CAMetalLayer pointer
~~~

Desktop использует <code>crates/anilot-app</code> и подключает core/player напрямую, без FFI. Общий Rust слой унифицирует модели и бизнес-логику, но не обещает pixel-identical UI.

## UniFFI bridge

<code>platform/ffi</code> — отдельный Cargo workspace. Библиотека собирается как cdylib/staticlib/Rust library; Android использует feature <code>android</code> для JNI surface adapter, iOS — статическую библиотеку. Kotlin/Swift bindings генерируются build scripts и не хранятся в Git.

Основные файлы:
- <code>src/lib.rs</code> — Engine: auth, каталог, релизы, списки, оценки, комментарии, история, settings;
- <code>src/extra.rs</code> — downloads, AniSkip, Shikimori, profiles, friends, channels, articles, update check;
- <code>src/jobs.rs</code> — фоновые задания;
- <code>src/player.rs</code> — PlayerHandle, player commands/events и surface lifecycle;
- <code>src/native_surface.rs</code> — JNI/native entry points.

FFI методы синхронны. Сетевые/файловые операции нельзя вызывать на UI thread. Android API wrapper использует <code>Dispatchers.IO</code>; Swift client выполняет blocking calls в background tasks и обновляет view state на <code>MainActor</code>. Новый API нужно прокладывать через Rust → UniFFI export → generated bindings → Kotlin/Swift wrapper → UI model/screen.

Raw native pointers не передаются как обычные UniFFI значения: для Surface/CAMetalLayer предусмотрены JNI/C adapters и явное управление временем жизни объектов.

## Android: Jetpack Compose

Активный проект: <code>platform/android-compose</code>.

| Параметр | Значение |
| --- | --- |
| Application ID | <code>org.aateam.anilot</code> |
| Kotlin namespace | <code>dev.anilot.app</code> |
| compile / target SDK | 34 / 34 |
| min SDK | 26 |
| ABI | <code>arm64-v8a</code>, <code>armeabi-v7a</code>, <code>x86_64</code>, <code>x86</code> — отдельный APK на каждый (<code>ANDROID_ABI</code>) |
| Java | 17 |
| Gradle | 8.9 |
| Rust/CI NDK | 26.1.10909125 |
| CI output | Подписанный release APK на каждый ABI |

Точки входа: <code>MainActivity.kt</code>, API wrapper <code>Api.kt</code>, release <code>ReleaseScreen.kt</code>, downloads <code>Downloads.kt</code>, player <code>PlayerActivity.kt</code>, <code>PlayerControls.kt</code>, native loader <code>PlayerNative.kt</code>.

### Android player / Surface lifecycle

<code>PlayerActivity</code> использует <code>SurfaceView</code>. <code>PlayerNative</code> загружает <code>libmpv</code> до <code>anilot_ffi</code>; JNI_OnLoad передаёт JavaVM нативному медиастеку. <code>setAppContext</code> сообщает application context для MediaCodec/AudioTrack.

Последовательность:
1. <code>surfaceCreated</code> фиксирует sequence через <code>nativeSurfaceSeq</code>.
2. Attach выполняется в фоне с этим sequence; если до attach успел произойти detach/destroy, устаревшая поверхность отклоняется.
3. JNI GlobalRef удерживает Surface, пока mpv может использовать её; resize передаёт новые dimensions.
4. При detach mpv переводится на <code>vo=null</code>, затем FFI ждёт подтверждение через <code>current-vo</code>.
5. Timeout ожидания — 1500 мс. Timeout не считается подтверждением: если mpv не отпустил Surface, выполняется hard reset mpv, и native token освобождается только после shutdown. При следующем attach playback может восстановиться с позиции и пользовательской паузой.

FFmpeg собран с Mbed TLS и не подхватывает системный Android CA store автоматически. <code>PlayerNative.prepareTls</code> экспортирует PEM сертификаты из <code>AndroidCAStore</code> в <code>filesDir/cacert.pem</code> и задаёт путь через <code>ANILOT_CA_FILE</code>. Если файл не создан, HTTPS-потоки могут не открываться.

PiP реализован в коде Activity/PlayerHandle. Требуется ручная проверка на реальном телефоне: поведение зависит от Android версии, разрешений и firmware производителя.

### Сборка Android

Нужны Android SDK, JDK 17, Rust stable, target <code>aarch64-linux-android</code>, cargo-ndk, NDK, Gradle 8.9, Meson, Ninja, NASM и pkg-config.

~~~bash
rustup target add aarch64-linux-android
cargo install cargo-ndk --locked

export ANDROID_SDK_ROOT="$ANDROID_HOME"
export ANDROID_NDK_HOME="$ANDROID_HOME/ndk/26.1.10909125"
bash scripts/build-android-compose.sh
~~~

Результат: <code>platform/android-compose/app/build/outputs/apk/release/app-release.apk</code> (<code>ANDROID_BUILD=debug</code> — <code>apk/debug/app-debug.apk</code>). Подпись — см. [RELEASE_SIGNING.md](RELEASE_SIGNING.md).

Build script генерирует Kotlin bindings, при необходимости собирает media stack и Anime4K, компилирует Rust FFI с JNI feature и запускает Gradle. Важно различать NDK для Rust FFI и NDK, который использует pinned mpv-android build system: это могут быть разные версии. Script сохраняет libc++ из media toolchain и проверяет нужные <code>std::__ndk1</code> symbols, чтобы не упаковать более старую библиотеку, несовместимую с <code>libmpv.so</code>.

<code>SKIP_MPV_BUILD=1</code> позволяет использовать готовые локальные media artifacts. Делайте это только при соответствии pinned versions в <code>scripts/build-mpv/versions.env</code>.

## iOS: SwiftUI

Активный проект: <code>platform/ios-swiftui</code>.

| Параметр | Значение |
| --- | --- |
| Bundle ID | <code>org.aateam.AniLot</code> |
| Deployment target | iOS 16.0 |
| Swift | 5.9 |
| CI architecture | arm64 |
| CI output | Unsigned IPA |

Основные файлы: <code>AniLotApp.swift</code> — app/navigation; <code>Api.swift</code> — API wrapper; <code>ReleaseView.swift</code> — release UI; <code>DownloadsView.swift</code> — downloads; <code>PlayerView.swift</code> — player model/CAMetalLayer lifecycle; <code>SettingsViews.swift</code> — settings; <code>SocialViews.swift</code> — social screens. Xcode project генерируется XcodeGen из <code>project.yml</code>.

### iOS player / CAMetalLayer lifecycle

SwiftUI предоставляет <code>CAMetalLayer</code>, pointer передаётся в Rust через C bridge. <code>PlayerModel</code> удерживает текущий layer сильной ссылкой. Если SwiftUI создаёт новый layer до освобождения старого, новый слой ожидает; предыдущий отсоединяется и подтверждается до замены. Если release не подтверждён, старый layer удерживается до shutdown mpv.

При rotation/resize выполняется reconfigure видеовыхода на том же layer, чтобы MoltenVK обновил drawable size без полной смены playback session. В background видеодорожка отключается через <code>vid=no</code>, звук может продолжать воспроизводиться; при foreground видеовыход подключается обратно. Состояние паузы сохраняется отдельно от промежуточного snapshot.

MPVKit 0.40.0 подключается локальным Swift Package/XCFramework и статически линкуется для iOS. Рендеринг проходит через Vulkan/MoltenVK, а не через штатный Metal video output mpv. iOS PiP не реализован; CI IPA не подписан и не является App Store submission artifact.

### Сборка iOS

Нужны macOS, Xcode/Command Line Tools, Rust stable target <code>aarch64-apple-ios</code>, XcodeGen, CMake, Meson, Ninja, NASM и pkg-config.

~~~bash
rustup target add aarch64-apple-ios
brew install xcodegen cmake meson ninja nasm pkg-config
bash scripts/build-ios-swiftui.sh
~~~

Результат: <code>platform/ios-swiftui/AniLot.ipa</code>.

Script генерирует Swift bindings, собирает Rust static library для iOS device, собирает/подключает MPVKit XCFramework, копирует шейдеры, создаёт Xcode project и пакует unsigned IPA. <code>WITH_SIM=1</code> включает дополнительную сборку simulator slice в поддерживаемом сценарии. Для установки и распространения нужны подпись и provisioning profile.

## Возможности мобильных клиентов

| Возможность | Android | iOS |
| --- | --- | --- |
| Нижняя панель | Главная, Лента, Поиск, Закладки, Ещё | то же |
| Коллекции | <code>Collections.kt</code> | <code>CollectionsViews.swift</code> |
| Друзья и поиск | <code>Friends.kt</code> | <code>FriendsView.swift</code> |
| Комментарии и редактор статей | <code>Community.kt</code>, <code>ArticleComposer.kt</code> | <code>CommunityViews.swift</code>, <code>ArticleComposer.swift</code> |
| Экран серий | <code>WatchScreens.kt</code> | <code>WatchViews.swift</code> |

### Торренты на телефонах

Источники приходят из общего core, но экрана настроек торрентов в мобильных клиентах нет. На iOS нет сборки TorrServer для автозапуска. На Android запуск скачанного бинарника может блокироваться системой (ограничение Android 10+ для каталога данных); на устройствах это не проверялось.

## Правила surface lifecycle и FFI

- Не освобождайте Surface/GlobalRef или CAMetalLayer, пока libmpv может использовать видеовыход.
- Attach/detach/resize/close сериализуются внутри PlayerHandle.
- Android attach должен использовать sequence, полученный при surfaceCreated; нельзя заменять его новым sequence внутри фоновой задачи.
- Timeout — причина hard reset, а не доказательство освобождения native output.
- iOS старый layer держится до подтверждённого detach или полного shutdown.
- Длительные FFI методы выполняйте в background context; UI state меняйте на главном потоке.

## Ручная проверка перед выпуском

| Сценарий | Android | iOS |
| --- | --- | --- |
| Встроенное видео и аудио | Физическое arm64 устройство, MediaCodec/HTTPS/HLS | Физический iPhone/iPad, VideoToolbox/MoltenVK |
| Surface lifecycle | Rotation, recreate, быстрое закрытие и повторное открытие | CAMetalLayer replacement, rotation/reconfigure, dismantle view |
| Background | PiP, audio focus, возврат из PiP | Background/foreground; звук и position |
| Playback | Seek, subtitle/audio tracks, auto-next, watched threshold | Seek, subtitle/audio tracks, auto-next, watched threshold |
| Files / sharing | Downloaded file, FileProvider, external players | Downloaded file, share sheet, external players |
| Account/integration | Login, recovery, Shikimori OAuth/import/export | Login, recovery, Shikimori OAuth/import/export |

CI подтверждает формирование APK/IPA и структурные проверки пакетов; физический запуск обязателен для проверки поведения на конкретных устройствах.

Связанные документы: [PLAYER_ARCHITECTURE.md](PLAYER_ARCHITECTURE.md), [HARDWARE_TEST_PLAN.md](HARDWARE_TEST_PLAN.md), [THIRD_PARTY.md](THIRD_PARTY.md).
