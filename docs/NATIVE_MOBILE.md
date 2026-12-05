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
* iOS: VLC (`vlc-x-callback://`, запасной вариант `vlc://`), Outplayer, nPlayer, системный плеер, копирование ссылки.
  Схемы открываются напрямую (`UIApplication.open` с обратным вызовом, без `canOpenURL`); если плеер не открылся —
  ссылка копируется в буфер обмена и показывается сообщение. Заголовки (Referer) iOS-плееры через схемы не принимают.

## Идентификаторы и иконка

Возвращены прежние значения (до перехода на Compose / SwiftUI), поэтому обновление ставится поверх старой версии:

| Платформа | Идентификатор         | Иконка                                                              |
| --------- | --------------------- | ------------------------------------------------------------------- |
| Android   | `org.aateam.anilot` (`applicationId`; пакет Kotlin-кода остался `dev.anilot.app`) | адаптивная иконка + PNG `mipmap-*` из `platform/android` |
| iOS       | `org.aateam.AniLot`   | `Assets.xcassets/AppIcon.appiconset` (1024 px) из `platform/ios`      |

Схема `anilot://shikimori` (возврат из OAuth) зарегистрирована в `AndroidManifest.xml` и `project.yml`.

## Что перенесено с desktop

Всё, что есть в `crates/anilot-app`, доступно и на телефонах. Недостающая логика вынесена в мост
(`platform/ffi/src/extra.rs`, `platform/ffi/src/jobs.rs`), интерфейс повторяет desktop по экранам и палитре (`theme.rs`).

| Функция desktop                                            | Мост (`Engine`)                                                                  | Android                    | iOS                         |
| ---------------------------------------------------------- | --------------------------------------------------------------------------------- | -------------------------- | --------------------------- |
| Палитра, светлая/тёмная тема, любой акцент                 | `settings` / `set_setting`                                                        | `Ui.kt` (`Palette`)        | `Theme.swift` (`Palette`)   |
| Главная: «Обзор», рекомендации, онгоинги, сегодня в эфире, обсуждаемое, «сейчас смотрят», кнопки «Все» | `interesting`, `discover_*`, `schedule`, `catalog` | `Screens.kt`               | `SocialViews.swift`         |
| Очередь загрузок (2 параллельно, прогресс, отмена, повтор), список скачанного, удаление, воспроизведение офлайн | `download_*`, `downloads`, `downloaded_path`, `download_remove` | `Downloads.kt` | `DownloadsView.swift`       |
| Встроенный плеер (libmpv)                                  | `PlayerHandle` и методы управления сессией                                       | `PlayerActivity.kt`, `PlayerNative.kt` | `PlayerView.swift` |
| AniSkip                                                    | `aniskip`                                                                         | `ReleaseScreen.kt`, `PlayerActivity.kt` | `ReleaseView.swift`, `PlayerView.swift` |
| Shikimori: OAuth, импорт и экспорт с прогрессом и отчётом   | `shiki_*`                                                                         | `SettingsScreens.kt`       | `SettingsViews.swift`       |
| Друзья, заявки, профиль любого пользователя, оценки, списки | `friends`, `friend_request`, `profile_list`, `profile_votes`                      | `Social.kt`                | `SocialViews.swift`         |
| Каналы: подписки, рекомендации, страница канала, голоса и комментарии статей | `channel*`, `article_vote`, `article_comments`                | `Social.kt`                | `SocialViews.swift`         |
| Трейлеры и видео релиза, «все серии просмотрены»           | `release_videos`, `mark_all_watched`                                              | `Downloads.kt`, `ReleaseScreen.kt` | `DownloadsView.swift` |
| Настройки: аккаунт, внешний вид, плеер, воспроизведение, сеть, данные, обновления, о приложении | `settings`, `check_update`, `image_cache_size` | `SettingsScreens.kt` | `SettingsViews.swift` |

### Различия, которые остаются из-за платформ

* Встроенный плеер на Android и iOS использует общий `anilot-player` через `PlayerHandle`: он получает метки AniSkip и поддерживает автопропуск, сохранение/восстановление позиции, порог отметки «просмотрено» и автоматический переход к следующей серии. Эти возможности не следует путать с ограничениями внешних плееров.
  При выборе внешнего плеера приложение не получает от каждого из них позицию и событие окончания серии; доступность пропуска, автоперехода и отметки просмотра поэтому зависит от конкретного приложения. Desktop mpv дополнительно использует Lua-интеграцию AniLot.
* Телефоны (iOS и Android): в нижней панели помещается пять вкладок, поэтому «Профиль», «Загрузки» и «Настройки»
  собраны во вкладке «Ещё». На desktop (GPUI) — боковая панель со всеми вкладками.
* Разбор источников (`resolve`, Shikimori, AniSkip, проверка обновлений) идёт через отдельный агент `http_slow`
  (8 с на соединение, 45 с на запрос): обычный агент моста ограничен 3/8 с, и Libria/Kodik на мобильной сети обрывались.
  Libria запрашивает API (три зеркала) и страницу плеера Anixart параллельно, побеждает первый удачный ответ.
* iOS: скачанная серия открывается через системное меню «Поделиться» (VLC, Outplayer, nPlayer, «Сохранить в Файлы»),
  Android отдаёт файл через `FileProvider`.
* Проверка обновлений включается переменной `ANILOT_UPDATE_REPO` при сборке моста, как и на desktop.

## Сборка

```
bash scripts/build-android-compose.sh   # APK: platform/android-compose/app/build/outputs/apk/debug/app-debug.apk
bash scripts/build-ios-swiftui.sh       # IPA без подписи: platform/ios-swiftui/AniLot.ipa
```

Минимальная версия iOS — 16.0 (нужна `NavigationStack`).


## Встроенный плеер на Android и iOS

* Один `PlayerHandle` (UniFFI) = один экземпляр mpv на экран плеера. Указатели не проходят через UniFFI: Android — JNI
  (`PlayerNative.nativeAttachSurface(id, Surface)`, глобальная ссылка живёт до `detach`), iOS — C-функции
  `anilot_player_attach_surface(id, CAMetalLayer*)` из заголовка `AniLotPlayer-Bridging-Header.h`.
* Android: `PlayerActivity` (SurfaceView + Compose-контролы, поворот без пересоздания, PiP, жесты). libmpv и FFmpeg лежат в
  `jniLibs/arm64-v8a` (сборка `scripts/build-mpv/android.sh`); `System.loadLibrary("mpv")` → `anilot_ffi` (`JNI_OnLoad` передаёт JavaVM в FFmpeg для MediaCodec).
* iOS: `PlayerView.swift` (UIViewRepresentable с `CAMetalLayer`), MPVKit 0.40.0 (LGPL) собирается `scripts/build-mpv/ios.sh`,
  в Rust-библиотеке включается `static-link`. Рендеринг — Vulkan через MoltenVK (путь MPVKit), аппаратное декодирование — VideoToolbox.
  **PiP на iOS не реализован** (причина — в PLAYER_ARCHITECTURE.md). Идентификаторы `org.aateam.anilot` / `org.aateam.AniLot` не менялись.
* Сложные операции выполняются вне главного потока: Kotlin — `Dispatchers.IO` / отдельные потоки, Swift — `Task.detached`; состояние
  интерфейса обновляется из очереди событий 10 раз в секунду.

## Встроенный плеер: актуальный порядок работы с поверхностью (после аудита)

Описание ниже заменяет любые более ранние утверждения в этом файле о `vo=null`/`vid=no`, глобальной таблице `GlobalRef` и `pause(); play()` при возврате из фона.

* **Android.** `GlobalRef` на `Surface` принадлежит `PlayerHandle` (не глобальной таблице) и освобождается только после подтверждения движком, что VO отпустил поверхность, либо после `mpv_terminate_destroy`.
  `surfaceCreated/Changed` идут в один фоновый поток, `surfaceDestroyed` синхронно ждёт подтверждения (`nativeDetachSurface` → `Boolean`). `PlayerLaunch.take()` отдаёт сессию Activity один раз;
  `onNewIntent` подменяет сессию в живом экране. Состояние PiP хранится в `PlayerHandle` до создания контроллера; кнопка PiP — по `snapshot.pip.supported`.
* **ABI Android — только `arm64-v8a`** (Gradle, `cargo ndk`, libmpv совпадают). Другие ABI не заявляются; `verify_elf_deps` проверяет `DT_NEEDED` упакованных `.so`.
* **iOS.** `PlayerModel` удерживает `CAMetalLayer`; фон → подтверждённый `detach` (звук продолжает играть), возврат → `attach` без `pause/play`; пауза пользователя сохраняется. `close()` освобождает слой после завершения Rust-`close()`.
  `CAMetalLayer.drawableSize` не бывает нулевым, EDR/HDR слоя выключен (MoltenVK рисует в SDR `bgra8`). **iOS PiP не реализован** (нет пути кадров в `AVPictureInPictureController`); это ограничение, а не скрытая функция.
* **Серии/просмотр:** переход принимает номер играющей серии; «просмотрено» берёт номер серии из события; повтор для одной серии не отправляется.
* **Не проверено на устройствах:** всё перечисленное выше (нет Android SDK/JDK/Xcode/устройств в среде аудита). Ручной чек-лист — в `docs/PLAYER_ARCHITECTURE.md`.

## Правки второго аудита (поверхность и сессии)

* **Неподтверждённое отпускание VO больше не оставляет «живую» мёртвую поверхность.** Таймаут, отказ `vo=null`/`vid=no` или ошибка чтения `current-vo` → экземпляр mpv уничтожается (`mpv_terminate_destroy`), затем освобождаются поверхности;
  серия с позицией и паузой перезапускается при следующем `attach`. `nativeDetachSurface` / `anilot_player_detach_surface` возвращают `true` после этого (ранее возвращали `false` и оставляли `GlobalRef`/слой «до close()»).
* Android: `nativeSurfaceSeq` (читается в `surfaceCreated` на главном потоке) + `nativeAttachSurface(id, surface, seq)` закрывают гонку «surfaceDestroyed между проверкой и attach». `PlayerScreen` привязывает `current`, `stepping` к `PlayerLaunch.Session`
  (`remember(ls)`), `onNewIntent` синхронизирует состояние PiP, `WatchedTracker`/`AutoNextGuard` не дублируют отметки и автопереходы.
* iOS: замена `CAMetalLayer` последовательная (`nextLayer`), слои удерживаются задачей `close()`, события с `session_id` защищены от дублей.
* iOS PiP по-прежнему **не реализован**; Android PiP — реализован в коде, на устройстве не проверялся.

### Что нужно проверить вручную

* **Android (физическое устройство):** поворот (10×), «домой» → PiP → возврат, закрытие PiP крестиком, открытие другой серии из PiP (`onNewIntent`), блокировка экрана, быстрый вход-выход из плеера (нет двойного mpv, нет краша в `libmpv`),
  автопереход 3 серии подряд, «просмотрено» именно для проигрываемой серии, время `surfaceDestroyed` (нет ANR), поведение аварийного пересоздания (искусственно: медленный `vo`).
* **iPhone:** фон/блокировка/возврат (пауза пользователя сохраняется), поворот, смена размера `CAMetalLayer`, пересоздание SwiftUI-вью (замена слоя), закрытие экрана во время `close()`,
  смена `wid` на лету в MPVKit (в коде используется `mpv_set_option("wid")` + `vid=auto`; если MPVKit не принимает — будет ошибка attach, а при её повторе — аварийное пересоздание mpv).
