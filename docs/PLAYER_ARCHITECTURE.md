# Встроенный плеер AniLot (libmpv)

## Что сделано и как проверено

| Часть | Статус | Чем проверено |
|---|---|---|
| `crates/anilot-player`: состояние, команды, события, настройки, шейдеры, AniSkip, позиция | реализовано | 29 тестов на программном бэкенде `FakeMpv` с настоящими потоками (`cargo test -p anilot-player --features testing`) |
| Привязка к C API libmpv (`libmpv.rs`) | реализовано | **компилируется**; с настоящей libmpv прогон только в CI (`tests/libmpv_smoke.rs`, `vo=null`) — локально libmpv не было |
| Desktop (GPUI): экран плеера, настройки | реализовано | `cargo check -p anilot-app` проходит; **запуск и вывод видео не проверялись** (нет GPU/дисплея/libmpv) |
| Встроенная поверхность Windows (HWND), X11 | реализовано | только компиляция (X11 — на Linux-хосте) |
| Wayland, macOS | окно libmpv вместо встраивания | см. «Ограничения» |
| UniFFI-мост (`platform/ffi`): `PlayerHandle` | реализовано | `cargo check` (в т. ч. `--features android`), генерация биндингов в CI |
| Android: `PlayerActivity`, SurfaceView, JNI, PiP, жесты | реализовано | **не компилировалось** (нет Android SDK) — первый запуск CI |
| iOS: SwiftUI + `CAMetalLayer`, MPVKit | реализовано | **не компилировалось** (нет Xcode) — первый запуск CI |
| iOS PiP | **не реализовано** | см. «Ограничения» |
| Сборка libmpv, CI | написано | не запускалось локально |

## Компоненты

```
 UI (GPUI / Compose / SwiftUI)
        │  методы PlayerController — неблокирующие (ставят Cmd в очередь)
        ▼
 PlayerController ──Cmd──▶ MpvCommandQueue (поток «anilot-mpv-commands»)
        ▲                          │ mpv_command / mpv_set_property (последовательно)
        │ PlayerSnapshot/Event     ▼
 Engine (core.rs: Mutex<Core>) ◀── MpvEventLoop (поток «anilot-mpv-events»: mpv_wait_event)
        │                                         ▲
        ▼                                         │ события
 MpvBackend (trait) ── LibMpv (dlopen / static) ── mpv_handle ── VO-поток mpv ── GPU
```

* **PlayerController** (`controller.rs`) — публичный API; `Clone`; `shutdown()` идемпотентен и вызывается из `Drop`.
* **MpvInstance** — `LibMpv` (`libmpv.rs`): дескриптор под `RwLock<Option<_>>`; после `shutdown` вызовы возвращают `Closed`.
  Библиотека ищется сначала рядом с приложением (`lib/`, `../lib`, `../Frameworks`, `ANILOT_LIBMPV_DIR`), затем в системных путях.
* **MpvEventLoop** (`events.rs`) — единственный потребитель `mpv_wait_event`; наблюдает свойства (`mpv_observe_property`),
  собирает события пакетом и публикует снимок **не чаще 10 раз в секунду**; AniSkip, порог «просмотрено», запись позиции
  (раз в 10 с воспроизведения, при паузе и закрытии), повтор после ошибки — тоже здесь.
* **MpvCommandQueue** (`queue.rs`, `commands.rs`) — все блокирующие вызовы (`loadfile`, точная перемотка по сети).
* **VideoRenderer** — поток рендеринга принадлежит VO mpv; GPU-контекст создаёт mpv в нативной поверхности (`wid`):
  Windows D3D11, Linux OpenGL/Vulkan (X11), Android `gpu-context=android` (GLES + MediaCodec), iOS Vulkan→MoltenVK→`CAMetalLayer`.
  Render API с обратным вызовом `mpv_render_context_set_update_callback` **не используется** — отдельного render-потока в нашем коде нет.
  Для GPUI это единственный честный вариант без копирования кадров через CPU (см. ниже).
* **PlayerSettings** — одна модель на все платформы; хранится в `Storage` (`player_settings`), общие поля — из `Settings`
  (скорость, автопропуск, автопереход, сохранение позиции), так что значения совпадают везде.
* **PlayerSnapshot / PlayerEvent** — сериализуются serde; мобильные клиенты получают JSON (как и весь мост).

Состояния: `Idle, Loading, Buffering, Playing, Paused, Seeking, Ended, Error` выводятся из флагов свойств mpv
(`core.rs::Core::recompute`), а не хранятся отдельно, поэтому расхождение с движком невозможно.

## Интеграция с AniLot

* Заголовки (`Referer`, `User-Agent`, остальные) берутся из `ResolvedMedia.headers`; передаются как `referrer`, `user-agent`
  и список `http-header-fields` через `mpv_node` (без экранирования). `StreamHeaders::Debug` не печатает значения;
  значения с `\r`/`\n` отвергаются; сообщения лога mpv перед показом очищаются от URL (`redact`).
* AniSkip: метки `anilot_core::aniskip::SkipMarkers` → сегменты; попадание в интервал считает `SkipMarkers::skip_target`.
  Автопропуск срабатывает один раз на сегмент (возврат в опенинг после пропуска не пропускается повторно).
* Позиция: `anilot_core::settings::{saved_position, save_position}` через `CoreStore`; восстановление при открытии (`start=`).
* «Просмотрено» и автопереход: desktop использует прежние `after_playback` / `after_local_playback`
  (Anixart `mark_watched`, `open_player(index+1)`); Android/iOS — callbacks `onWatched`/`step`.
* Загрузки: локальный путь открывается так же (`PlayerSession::local`), downloader не затронут.
* Внешние плееры сохранены: `DefaultPlayer::Builtin` — новый вариант enum (старые значения читаются как раньше; для новых
  установок по умолчанию — встроенный). Если libmpv не запустилась, экран плеера предлагает «Открыть во внешнем плеере».

## Шейдеры и Anime4K

Профили Anime4K v4.0.1 (Mode A/B/C × Fast/HQ) — цепочки из `GLSL_Instructions.md` релиза; файлы скачиваются
`scripts/build-mpv/fetch-anime4k.sh` с проверкой SHA-256 и кладутся в `shaders/`. Применение — `change-list glsl-shaders clr/append`.
Перед применением файл проверяется (существование, расширение, размер, наличие `//!HOOK`); несовместимые файлы
пропускаются, остальные применяются, ошибки показываются. Ошибки компиляции приходят из лога mpv (`vo/gpu*`, `libplacebo`).
Таблица совместимости (`shaders.rs::ShaderProfile::compat`): Fast-профили — везде; HQ (VL) на OpenGL ES и MoltenVK —
«тяжёлый» (предупреждение), D3D11/Vulkan/OpenGL — поддерживаются. Это таблица ожиданий, а не результат измерений на устройствах.

## Ограничения (честно)

* **GPUI и внешние текстуры.** GPUI не импортирует внешние GL/D3D-текстуры, поэтому desktop встраивает libmpv через
  нативное дочернее окно (`--wid`). Следствия: (1) элементы управления стоят **под** видео, а не поверх него
  («проблема воздушного пространства»); (2) клики по видео достаются нативному окну, а не GPUI; (3) экран плеера не прокручивается;
  (4) **Wayland и macOS**: встроенной поверхности нет (mpv на Wayland не поддерживает `wid`; на macOS не реализован NSView-адаптер),
  libmpv открывает собственное окно под управлением того же контроллера. Авто-скрытие контролов на desktop не реализовано.
* **Поток рендеринга.** Отдельного render-потока в коде AniLot нет: рендерит VO-поток самого mpv.
* **iOS.** MPVKit сам пишет, что «подходит для изучения и обновляется нечасто»; рендеринг — Vulkan через MoltenVK с патчем mpv,
  не штатный Metal-бэкенд. Версия зафиксирована (0.40.0), но стабильность на устройствах не проверена.
  **PiP на iOS не реализован**: `AVPictureInPictureController` с mpv требует кадры в виде `CMSampleBuffer`, а путь
  `vo=gpu-next → CAMetalLayer` их не создаёт. Возможный путь — переключать `vo=libmpv` (render API, `MPV_RENDER_API_TYPE_SW`
  с малым размером кадра) на время PiP; это отдельная задача. Фон: при уходе в фон видео отключается (`vid=no`), звук идёт.
* **Android PiP** реализован (`supportsPictureInPicture`, `onUserLeaveHint`, `onPictureInPictureModeChanged`); на устройствах не проверялся.
* **Настройки на мобильных:** общий раздел — аппаратное декодирование (авто/выкл), размер субтитров, поведение при ошибке;
  профили шейдеров выбираются в самом плеере. Остальные поля `PlayerSettings` доступны только через JSON (`player_save_settings`).
  На iOS отдельного раздела настроек нет — только выбор «Встроенный (libmpv)».
* **Яркость/громкость жестами**: реализованы в Compose и SwiftUI (не проверялись на устройствах).

## Как это проверить самому

```bash
cargo test -p anilot-player --features testing                 # логика плеера (без libmpv)
bash scripts/build-mpv/desktop.sh linux                        # собрать libmpv (LGPL)
ANILOT_LIBMPV_DIR=build/mpv/linux/lib ANILOT_LIBMPV_TEST=1 \
  cargo test -p anilot-player --test libmpv_smoke -- --ignored # настоящая libmpv: воспроизведение/перемотка/ошибка
bash scripts/build-mpv/fetch-anime4k.sh target/release/shaders
cargo run --release -p anilot-app                              # положить libmpv в lib/ рядом с exe
```
