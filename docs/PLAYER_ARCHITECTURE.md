# Встроенный плеер AniLot: архитектура и проверка

Документ описывает текущую реализацию в <code>crates/anilot-player</code>, desktop UI, FFI и нативных Android/iOS клиентах. Важно различать наличие реализации в коде, прохождение Rust-тестов, smoke test настоящей libmpv и визуальную проверку на конкретном устройстве.

## Матрица компонентов и доказательств

| Компонент | Состояние кода | Автоматическая проверка | Что это не доказывает |
| --- | --- | --- | --- |
| Core player: состояния, команды, события, позиции, настройки, AniSkip | Реализовано | FakeMpv integration tests и unit tests | Совместимость со всеми потоками и декодерами |
| C API libmpv backend | Реализовано | Компиляция и smoke test настоящей libmpv в CI | Вывод в реальное окно на каждом GPU |
| Desktop GPUI memory video output | Реализовано | Компиляция и проверка реальной libmpv, создающей кадры в памяти | Визуальные артефакты на любой конфигурации дисплея |
| OpenGL offscreen renderer / Anime4K | Реализовано с software fallback | FakeMpv tests, проверки конфигурации/шейдеров | Производительность каждого драйвера |
| Android PlayerHandle + JNI + SurfaceView | Реализовано | FFI Rust tests; APK собирается и структурно проверяется CI | Работу на физическом телефоне и PiP конкретной прошивки |
| iOS PlayerHandle + CAMetalLayer + MPVKit | Реализовано | FFI Rust tests; unsigned IPA собирается/проверяется CI | Работу на физическом iPhone и стабильность MoltenVK на каждом устройстве |
| Android PiP | Реализован в коде | Проверка логики состояния | Фактический UX на каждой версии Android |
| iOS PiP | Не реализован | — | Не заявляется как функция |

На 6 декабря 2026 года GitHub Actions run [#47661085067](https://github.com/vilefex/AniLot-rewrite/actions/runs/47661085067) для main завершился успешно: core, Windows, Linux, macOS, Android и iOS jobs имеют conclusion success. Android и iOS jobs проверяют сборку и содержимое пакета; физическое устройство ими не тестируется. Этот снимок относится к SHA <code>a9255dba8247</code>, а не ко всем будущим коммитам.

## Компоненты crate

~~~text
UI (GPUI / Jetpack Compose / SwiftUI)
       │
       ├── desktop: PlayerController напрямую
       │
       └── mobile: UniFFI PlayerHandle / JNI / C surface bridge
                    │
                    ▼
            PlayerController
                    │ команды в очередь
                    ▼
              MpvCommandQueue
                    │
                    ▼
               MpvBackend
                    │
          ┌─────────┴──────────┐
          ▼                    ▼
       libmpv              FakeMpv
          │               (тестовый backend)
          ▼
    mpv event loop ─────► PlayerSnapshot / PlayerEvent
          │
          └──────────────► VideoOutput / native surface
~~~

Основные модули:
- <code>backend.rs</code> — backend trait, значения свойств/событий и renderer interfaces;
- <code>commands.rs</code>, <code>queue.rs</code> — сериализация управляющих команд;
- <code>controller.rs</code> — публичный неблокирующий API и потоки команд/events/video;
- <code>core.rs</code> — состояние движка, snapshot, события, position store и retry logic;
- <code>events.rs</code> — единственный потребитель <code>mpv_wait_event</code>, наблюдение свойств и публикация состояния;
- <code>libmpv.rs</code> — C API wrapper, динамическая загрузка или статическая линковка;
- <code>session.rs</code> — stream URL, headers, external subtitle tracks и локальные файлы;
- <code>settings.rs</code> — hwdec, subtitle, quality, retry и platform options;
- <code>state.rs</code> — states, tracks, snapshot, episode identity, skip/PiP state;
- <code>shaders.rs</code> — встроенные профили Anime4K и совместимость;
- <code>swvideo.rs</code> — вывод кадра в память;
- <code>glctx.rs</code> — скрытые OpenGL contexts для offscreen renderer;
- <code>surface.rs</code> — platform-native surface adapters.

## Контроллер, очередь и event loop

<code>PlayerController</code> — основной API для UI. Методы управления передают команды в последовательную очередь. Основные группы:
- открыть/закрыть/повторить сессию, play/pause/stop;
- точный и относительный seek, frame step/back-step;
- скорость, громкость, mute;
- выбор аудио-, subtitle- и video track, смена качества;
- subtitle source, delay, scale, position;
- аппаратное декодирование, shaders, AniSkip skip;
- PiP state и shutdown.

Отдельный event thread вызывает <code>mpv_wait_event</code>, наблюдает свойства, собирает изменения и формирует <code>PlayerSnapshot</code> и <code>PlayerEvent</code>. Обычные обновления сгруппированы примерно до 10 публикаций в секунду; важные переходы (смена файла, ошибка, завершение, смена PiP) публикуются сразу. Snapshot — обработанная модель плеера и может кратковременно отставать от внутренних mpv properties.

Позиция сохраняется с ограничением частоты во время воспроизведения, при паузе и закрытии. Player сохраняет session identity; события старой серии фильтруются, чтобы завершение предыдущего файла не отметило просмотренной следующую серию.

### Состояния и события

Текущее состояние выводится из свойств mpv: <code>Idle</code>, <code>Loading</code>, <code>Buffering</code>, <code>Playing</code>, <code>Paused</code>, <code>Seeking</code>, <code>Ended</code>, <code>Error</code>.

События включают изменение snapshot/track list, ошибку и retry, AniSkip skip, порог «просмотрено», окончание файла и возможность перехода к следующей серии.

<code>session_id</code> возрастает при новой playback session, retry или переключении качества. Episode events дополнительно содержат идентичность релиза/источника/позиции серии. Android использует <code>WatchedTracker</code> и <code>AutoNextGuard</code>; iOS применяет аналогичную защиту от повторной обработки. Результат асинхронной загрузки следующей серии игнорируется, если за время запроса открыта другая серия/сессия или экран уже закрыт.

## Desktop: видео внутри окна GPUI

Текущий desktop путь не использует нативное дочернее окно mpv как основной способ отображения. <code>InitOptions::software_video</code> включает libmpv output <code>vo=libmpv</code>; render API возвращает кадры BGRA в память. <code>VideoOutput</code> хранит последний кадр и сигнализирует о новом изображении. GPUI забирает кадр при paint и отображает его обычным изображением внутри того же окна.

~~~text
libmpv render API
      │
      ▼
VideoOutput (последний BGRA frame, ограниченный размер)
      │ take_frame()
      ▼
GPUI paint → RenderImage
~~~

Свойства реализации:
- размер целевого кадра подстраивается под video area и ограничивается 1920×1080;
- масштабирование выполняет libmpv;
- кадры, которые UI не успел показать, могут заменяться более новым кадром, поэтому очередь не накапливает бесконечную задержку;
- альфа-канал приводится к непрозрачному;
- UI не вызывает mpv из render callback: команды и события идут через controller/event channels;
- нет конфликта отдельного native child window с GPUI surface в основном пути; controls могут быть поверх видео;
- стандартный путь не требует передавать HWND/X11 child window; Wayland и macOS используют тот же memory output.

### OpenGL и Anime4K

GLSL-шейдеры исполняются GPU renderer, поэтому контроллер может попробовать дополнительный offscreen OpenGL путь:
1. В отдельном video thread создаётся platform context.
2. libmpv render API выводит кадр во внеэкранный FBO.
3. Кадр читается в память и передаётся в общий <code>VideoOutput</code>.
4. GPUI рисует изображение тем же способом, что и software fallback.

Контексты:
- Linux: EGL surfaceless/pbuffer;
- Windows: WGL;
- macOS: CGL.

Если контекст, FBO или mpv GL renderer недоступен, плеер автоматически остаётся на программном рендерере. Видео остаётся доступно, но GLSL/Anime4K недоступны. <code>ANILOT_SOFTWARE_VIDEO=1</code> отключает попытку GPU renderer; отсутствие этой переменной разрешает её попробовать. Успешное создание контекста не означает, что конкретная видеокарта протестирована.

### Аппаратное декодирование

Опция hwdec зависит от платформы и сборки libmpv. Desktop использует copy-based варианты, потому что кадры переходят между libmpv и GPUI через память; это не zero-copy GPU interop. При отсутствии подходящего декодера mpv может перейти на software decode. Наличие настройки не гарантирует hardware decode на любой машине.

## Android: SurfaceView и JNI

Compose PlayerActivity отображает libmpv в Android <code>SurfaceView</code>. <code>platform/ffi/src/player.rs</code> держит <code>PlayerHandle</code> и объект <code>Surface</code> через JNI GlobalRef. Android mpv instance создаётся с <code>vo=null</code>, пока нет готовой поверхности; после <code>surfaceCreated</code> видеовыход подключается, размер обновляется через <code>android-surface-size</code>.

Жизненный цикл:
1. <code>surfaceCreated</code> фиксирует sequence/generation и передаёт поверхность в attach.
2. Attach сериализован относительно detach/resize/close.
3. При <code>surfaceDestroyed</code> увеличивается sequence; поздний attach устаревшей поверхности отклоняется.
4. Native surface не освобождается, пока mpv не подтвердил выключение VO через <code>current-vo</code>.
5. Если команда отключения отклонена, свойство нельзя прочитать или истёк timeout, применяется hard reset: сначала <code>mpv_terminate_destroy</code>, затем освобождаются все native tokens.
6. При следующем attach ожидающая сессия может перезапуститься с сохранённой точкой и пользовательской паузой.

Это строже, чем «подождать фиксированное время и освободить Surface»: задержка сама по себе не подтверждает, что нативный декодер перестал обращаться к объекту. Цена аварийного сценария — возможный перезапуск сессии.

Android PiP: код проверяет системную возможность, вызывает вход в Picture-in-Picture и передаёт active/supported state в PlayerHandle. UI controls адаптируются к pip mode. Автоматические тесты покрывают логику передачи состояния и часть переходов, но не реальный системный PiP на устройствах.

## iOS: CAMetalLayer и MPVKit

SwiftUI player предоставляет <code>CAMetalLayer</code>; Rust получает его через C ABI. Swift <code>PlayerModel</code> удерживает активный layer сильной ссылкой и не освобождает его, пока libmpv может выполнять render. При уходе в background отключается video track (<code>vid=no</code>), но audio session может продолжать воспроизведение. При возвращении видеовыход подключается обратно и сохраняет состояние pause.

При пересоздании SwiftUI view новый layer подключается только после отсоединения старого. Неподтверждённый layer сохраняется до закрытия mpv. При повороте/изменении размера вызывается reconfigure на том же CAMetalLayer, чтобы MoltenVK/libmpv перечитал drawable size, а не пересоздавать всю playback session.

MPVKit 0.40.0 используется через локальный Swift Package; render path — Vulkan поверх MoltenVK, а не native Metal VO mpv. Статическая линковка имеет отдельные требования к лицензии и распространению (см. <code>THIRD_PARTY.md</code>). iOS PiP не реализован: текущий renderer не выдаёт кадры в CMSampleBuffer pipeline, нужный <code>AVPictureInPictureController</code>.

## Сессии, AniSkip и синхронизация с Anixart

### Сессия потока

<code>PlayerSession</code> содержит URL, заголовки, имя, данные серии, варианты качества и внешние субтитры. HTTP headers передаются libmpv через referrer/user-agent/http-header-fields. Заголовки валидируются, CR/LF отвергаются; debug output не должен раскрывать их значения. Логи mpv редактируются перед показом UI.

Для локальных файлов создаётся локальная сессия без сетевых заголовков. Смена качества может перезапустить поток с прежней позиции. Выбор внешнего плеера не даёт AniLot гарантированно знать текущую позицию или факт окончания серии.

### AniSkip

Core сопоставляет релиз Anixart с записью Shikimori, получает MyAnimeList ID и запрашивает интервалы AniSkip. Неоднозначный match не выбирается наугад. Player переводит интервалы в сегменты и позволяет вручную или автоматически пропустить текущий сегмент, если включена соответствующая настройка. Один и тот же сегмент не должен срабатывать повторно при возврате на прежнюю позицию.

### Прогресс и следующая серия

Player сохраняет позицию локально и посылает события просмотра по идентичности серии. Desktop использует playback callbacks; Android и iOS — native callbacks. Для внешних плееров эти функции ограничены тем, что сообщает внешнее приложение.

## Настройки и шейдеры

Player settings хранятся локально и объединяют общие playback preferences из core Settings с параметрами libmpv:
- hwdec mode и platform-specific fallbacks;
- поведение при ошибке и повтор;
- параметры скорости/громкости;
- subtitle scale, delay, position и связанные defaults;
- профили шейдеров и пользовательские пути.

Anime4K v4.0.1 profiles Mode A/B/C (Fast/HQ) берутся из upstream release script с проверкой SHA-256. Shader files валидируются перед использованием. Таблица совместимости может возвращать Supported, Heavy или Unverified. Unverified не означает «работает»; Supported означает отсутствие известного ограничения в таблице, а не подтверждённый тест на текущем GPU. HQ профили могут быть тяжёлыми на мобильных GPU, OpenGL ES и MoltenVK.

## Тестирование

### Автоматические тесты

~~~bash
cargo test -p anilot-player --features testing
cargo test --manifest-path platform/ffi/Cargo.toml

# Реальная libmpv; требует совместимую библиотеку и настройку окружения
ANILOT_LIBMPV_TEST=1 cargo test -p anilot-player --test libmpv_smoke -- --ignored --nocapture --test-threads=1
~~~

В репозитории есть FakeMpv suite, тесты настроек/шейдеров/video output, FFI lifecycle tests и ignored real-libmpv smoke tests. FakeMpv проверяет поведение контроллера без настоящего C engine. Smoke tests проверяют настоящую libmpv, включая загрузку/seek/shutdown и кадры в памяти, но не оценивают картинку в пользовательском окне на реальной видеокарте.

В актуальном CI real-libmpv smoke test выполняется на Linux core job и в desktop matrix для Windows/Linux/macOS. Android и iOS jobs проверяют сборку/структуру нативных приложений, но не запускают player на физическом телефоне.

### Что не подтверждено

- Визуальный вывод desktop окна на всех DE/compositors, GPU и драйверах.
- Производительность и отсутствие frame drops на всех аппаратных декодерах.
- Anime4K качество/скорость на каждой видеокарте; программный fallback не поддерживает GLSL.
- Android Surface rotation/PiP/audio focus на каждой версии Android и vendor firmware.
- iOS CAMetalLayer/MoltenVK behavior на всех iPhone/iPad и simulator combinations.
- iOS PiP — не реализован.
- Hardware decoding зависит от конкретной сборки libmpv, codec/stream и устройства.

## Ручной чек-лист

### Desktop
- Открыть HTTPS MP4 и HLS stream; проверить play/pause/seek, выбор качества и дорожек.
- Проверить переход на следующую/предыдущую серию и восстановление позиции после закрытия.
- Сравнить software output и OpenGL renderer; убедиться, что fallback продолжает воспроизведение без shaders.
- Проверить Anime4K Fast/HQ, отсутствующие/несовместимые shader files и отключённый OpenGL.
- Проверить fullscreen, controls overlay и resize окна на разных compositor/GPU.

### Android (физическое arm64 устройство)
- Запуск встроенного player, HTTPS/HLS stream и локальной загруженной серии.
- Поворот экрана, resize/recreate Surface, быстрое закрытие и повторное открытие.
- Home → PiP → возврат, закрытие PiP, смена серии из живого Activity.
- Три последовательных автоперехода; отметить просмотренной именно проигранную серию.
- Проверить аппаратное декодирование, audio/subtitle tracks, seek gestures и fallback на внешний плеер.
- Проверить network errors и Android logcat tag <code>AniLot-mpv</code>.

### iOS (физический iPhone/iPad)
- Воспроизведение, смена треков/качества, seek и локальные файлы.
- Background/foreground и блокировка/разблокировка; звук/позиция и пользовательская пауза сохраняются ожидаемым образом.
- Поворот, обновление размера CAMetalLayer, пересоздание SwiftUI view и завершение PlayerModel.
- Последовательное переключение серий, watched threshold, auto-next и AniSkip.
- Проверить внешние VLC/Outplayer/nPlayer и share sheet.

Добавляйте результаты в этот документ только после фактической проверки на обозначенном устройстве и конфигурации.

## Короткая диагностика

- **Библиотека не найдена:** проверить наличие нужной libmpv рядом с приложением или в системном loader path; на Android — ABI и полный набор jniLibs; на iOS — MPVKit/XCFramework и статическую линковку.
- **Android missing symbol / UnsatisfiedLinkError:** проверить, что <code>libc++_shared.so</code> взята из NDK, которым собран mpv-android, а не заменена более старой libc++ из другого NDK. Build script проверяет необходимые symbols.
- **Чёрный кадр на desktop:** проверить real-libmpv smoke test, выбранный output path и OpenGL logs; попробовать <code>ANILOT_SOFTWARE_VIDEO=1</code>, чтобы отключить дополнительный OpenGL shader path.
- **Anime4K недоступен:** проверить, что OpenGL renderer создан и <code>gpu_video()</code> возвращает true; программный fallback не исполняет GLSL.
- **Android Surface приводит к hard reset:** это защитный fallback при неподтверждённом release; исследуйте логи и lifecycle event, не удаляя confirmation checks.
