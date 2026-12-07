# Встроенный плеер AniLot: архитектура и проверка

Документ описывает реализацию в <code>crates/anilot-player</code>, desktop UI, FFI и мобильных клиентах. Код сверялся с source snapshot <code>b436745012de80a53f48620343f60f9db8210ec5</code> от 7 декабря 2026 года. Наличие реализации, прохождение CI и проверка на физическом устройстве — разные уровни доказательств.

## Матрица реализации и проверок

| Компонент | Реализация | Автоматическая проверка | Не доказывает |
| --- | --- | --- | --- |
| Player state, команды, события, позиции, settings, AniSkip | Реализовано | FakeMpv/unit/integration tests | Совместимость со всеми реальными потоками |
| C API backend libmpv | Реализовано | Compile checks и ignored smoke tests с настоящей libmpv | Вывод на каждом GPU/мониторе |
| Windows native underlay | Реализовано | Compile/CI; hardware plan | D3D11/D3D11VA на всех драйверах |
| Linux X11 native underlay | Реализовано | Логические тесты/compile | X11 stacking, PRIME и EGL на каждом DE |
| Linux Wayland EGL sink | Реализовано | Renderer/pacer tests и compile | Каждый compositor и GPU |
| macOS IOSurface sink | Реализовано в коде | Ring/fence tests и macOS-target compile | Metal hook на каждом Mac и под каждым capture utility |
| Memory video fallback | Реализовано | FakeMpv и real-libmpv smoke | Производительность на конкретном CPU/GPU |
| Android PlayerHandle/JNI/SurfaceView | Реализовано | FFI lifecycle tests; APK structural checks | Реальный playback/rotation/PiP на телефоне |
| iOS PlayerHandle/C bridge/CAMetalLayer | Реализовано | FFI lifecycle tests; unsigned IPA checks | MoltenVK на каждом iPhone/iPad |
| Android PiP | Реализовано в коде | Логика состояния | UX на всех версиях Android |
| iOS PiP | Не реализовано | — | Не заявляется |

На момент обновления документа run [#47908597426](https://github.com/vilefex/AniLot-rewrite/actions/runs/47908597426) для <code>main</code> / source SHA <code>b436745012de80a53f48620343f60f9db8210ec5</code> завершил core, Windows, Linux, macOS, Android и iOS jobs с success. Release job skipped (push, не tag). В workflow Android и iOS помечены <code>continue-on-error: true</code>, поэтому успех одного общего workflow в будущем не гарантирует успех каждого mobile job.

## Слои и потоки

~~~text
Desktop GPUI ───────────────┐
Android / iOS → FFI ────────┤
                            ▼
                     PlayerController
                            │
                    serial command queue
                            │
                         MpvBackend
                       /           \
                  libmpv          FakeMpv
                     │
              mpv event thread
                     │
         PlayerSnapshot / PlayerEvent
                     │
        native video output / memory fallback
~~~

Ключевые файлы:
- <code>backend.rs</code> — backend trait, event/property types и render interfaces;
- <code>commands.rs</code>, <code>queue.rs</code> — последовательная очередь команд;
- <code>controller.rs</code> — API, конфигурация libmpv, video threads и shutdown;
- <code>core.rs</code> — engine state, snapshot, позиция, retry и user pause;
- <code>events.rs</code> — единственный consumer <code>mpv_wait_event</code>;
- <code>libmpv.rs</code> — C API binding и dynamic/static linking;
- <code>session.rs</code> — URL, HTTP headers, subtitles, quality и episode identity;
- <code>settings.rs</code> — hwdec, subtitles, retry и platform options;
- <code>state.rs</code> — playback states, snapshot, tracks и event models;
- <code>shaders.rs</code> — Anime4K profiles и shader compatibility;
- <code>plane/</code> — desktop GPU sinks, ring buffer и pacing;
- <code>surface.rs</code> — Win32/X11 native surface adapters;
- <code>swvideo.rs</code> — BGRA memory output для fallback.

Методы <code>PlayerController</code> не должны вызывать длительную работу в UI callback: они ставят команды в очередь. Управление включает open/play/pause/stop/retry, seek/frame stepping, speed/volume/mute, audio/video/subtitle tracks, качество, subtitle delay/scale/position, shaders, hwdec, AniSkip и shutdown.

Отдельный event thread читает mpv events и свойства, формируя <code>PlayerSnapshot</code> и <code>PlayerEvent</code>. Snapshot может кратковременно отставать от внутренних свойств mpv.

### Пауза, события и смена серии

- <code>PlayerController::user_paused()</code> запоминает намерение пользователя при обработке Play/Pause/TogglePause и frame-step команд. Пауза не выводится только из snapshot: <code>Seeking</code> или <code>Buffering</code> может временно заменить обычное <code>Paused</code>.
- Desktop <code>drain_player_events</code> обрабатывает всю накопленную очередь за проход. События <code>EndReached</code> и фатальная <code>PlaybackError</code> не теряются рядом с более поздними snapshot events.
- Каждое новое открытие серии/смена качества вызывает <code>PlaneShared::begin_playback()</code>; старый frame state сбрасывается, до первого кадра новой серии изображение предыдущей серии не должно показываться.
- События связываются с session/episode identity. Мобильные модели защищают watched/auto-next от повторной обработки и событий прежней серии.
- Позиция сохраняется локально; точность внешнего плеера зависит от того, отдаёт ли он состояние AniLot.

## Desktop: native video planes

| Платформа | Реализация | Режим |
| --- | --- | --- |
| Windows | Win32 <code>WS_POPUP</code> окно-подложка под GPUI; HWND передаётся в libmpv через <code>wid</code> | <code>PlaneKind::Underlay</code>, mpv управляет D3D11 output |
| Linux X11 | X11 <code>override_redirect</code> окно ниже GPUI; XID передаётся через <code>wid</code> | <code>PlaneKind::Underlay</code>, mpv управляет X11/EGL output |
| Linux Wayland | <code>wl_subsurface</code> и EGL window/context | <code>PlaneKind::Sink</code>, render API mpv; GPUI задаёт pacing |
| macOS | OpenGL sink пишет NV12 в IOSurface/CVPixelBuffer; GPUI отображает surface в своей сцене | <code>PlaneKind::Sink</code>, render API mpv и host pacing |

На Windows/X11/Wayland native video находится под прозрачным окном приложения; controls и панели рисуются поверх. macOS передаёт <code>CVPixelBuffer</code> в сцену GPUI через <code>paint_surface</code>.

### Wayland/EGL pacing

Wayland sink создаёт <code>wl_subsurface</code>, <code>wl_egl_window</code> и EGL context в render thread. Версия OpenGL запрашивается несколькими вариантами и проверяется по фактическому <code>GL_VERSION</code>. Ресурсы уничтожаются в согласованном порядке: EGL context → EGL surface → wl_egl_window → wl_subsurface → wl_surface.

Для host-paced sink <code>Window::on_next_frame</code> запускает один проход render API: update → render → report_swap. Pacer оценивает частоту дисплея по host frame intervals и передаёт <code>display-fps-override</code> в mpv. На паузе поток засыпает; он просыпается от события mpv или нового опубликованного кадра.

### macOS: IOSurface и Metal completion

На macOS OpenGL render API записывает NV12 в IOSurface/CVPixelBuffer. Кольцо содержит шесть слотов. <code>glFinish</code> завершает запись OpenGL до передачи буфера, но не подтверждает завершение чтения Metal.

<code>plane/macos/completion.rs</code> перехватывает <code>-[MTLCommandBuffer commit]</code> для класса command buffer, используемого устройством. Перед commit на тот же buffer добавляется <code>addCompletedHandler</code>; handler по завершении GPU подтверждает показанные sequence numbers через <code>Fences::complete_through</code>. Буфер переиспользуется только после такого подтверждения. Если свободного буфера нет, кадр пропускается; принудительного освобождения по таймеру больше нет.

Хук проверяется пустым Metal command buffer при установке. Если перехват не установился/не вызывается, plane не запускается. Если подтверждения останавливаются во время работы, после <code>STALL_TICKS = 240</code> plane отказывает и происходит memory fallback. <code>IOSurfaceIsInUse</code> — диагностическая информация, не GPU fence. Реальную работу под Metal HUD/frame capture следует проверить отдельно: такие утилиты могут использовать другой класс command buffer.

### Fullscreen и прозрачное окно

Видеоплоскость располагается под прозрачным окном. В fullscreen корневой GPUI view не должен заливать окно чёрным, иначе он перекроет изображение. <code>app.rs</code> проверяет <code>plane_host::hole_active()</code> и не рисует этот фон, пока underlay/sink требует прозрачную область.

## Memory fallback

<code>ANILOT_SOFTWARE_VIDEO=1</code> принудительно отключает desktop native planes и запускает memory output. Для memory route libmpv использует <code>vo=libmpv</code>, отдаёт BGRA кадры в <code>VideoOutput</code>, а GPUI показывает их как RenderImage.

Порядок попыток memory renderer:
1. Если разрешён GPU renderer, создаётся offscreen OpenGL context и libmpv render API рисует в буфер; этот путь позволяет GLSL shaders.
2. Если контекст или GPU renderer недоступен, остаётся software renderer; GLSL shaders недоступны.

Memory route требует передачи кадров в память, поэтому для аппаратного декодера используется подходящий <code>*-copy</code> mode. При сбое создания Wayland/macOS sink контроллер сообщает причину через <code>plane_fallback()</code> и пробует memory output. При отказе активной PlaneShared (30 последовательных sink failures) desktop host отключает native planes до конца запуска и открывает текущую серию заново с последней позицией и user pause. Windows/X11 underlay создаётся через <code>wid</code>; если native surface или запуск mpv не удались, desktop UI может повторить открытие без неё.

Отказ видеовыхода внутри уже работающей Windows/X11 <code>wid</code> цепочки не равен отказу PlaneShared; автоматическое переключение на memory output в этой ситуации не гарантируется.

## Android: JNI и SurfaceView

Android <code>PlayerActivity</code> показывает видео через <code>SurfaceView</code>. <code>PlayerNative</code> загружает <code>libmpv</code> до <code>anilot_ffi</code>; JNI держит <code>GlobalRef</code> на Surface. <code>surfaceCreated</code> фиксирует sequence counter, который не позволяет позднему attach использовать объект, уже уничтоженный callback-ом. При attach mpv подключает Surface; при detach выставляет <code>vo=null</code> и ждёт подтверждения через <code>current-vo</code>.

Таймаут — 1500 мс и не считается подтверждением освобождения. Если mpv не отпустил surface, FFI выполняет hard reset, уничтожает mpv и только затем освобождает native token. При следующем attach сессия может восстановиться с сохранённой точкой и pause state.

Android native setup также:
- передаёт application context для FFmpeg/MediaCodec/AudioTrack;
- создаёт PEM CA bundle из AndroidCAStore и указывает его через <code>ANILOT_CA_FILE</code>, поскольку bundled Mbed TLS не подхватывает system trust store автоматически;
- использует arm64-v8a native libraries в текущем APK.

Android PiP реализован в коде, но требует проверки на физических устройствах. iOS PiP не реализован.

## iOS: CAMetalLayer / MPVKit

SwiftUI player предоставляет <code>CAMetalLayer</code>, передаваемый в Rust через C bridge. <code>PlayerModel</code> удерживает слой сильной ссылкой; новый слой подключается только после подтверждённого detach предыдущего. Если отпускание не подтверждено, старый слой удерживается до завершения mpv shutdown.

При rotation/resize выполняется reconfigure на том же layer, чтобы MoltenVK перечитал drawable size без полной смены playback session. При background видеодорожка отключается через <code>vid=no</code>, звук может продолжаться; при foreground видео подключается обратно. MPVKit 0.40.0 статически связывается для iOS и использует Vulkan через MoltenVK, а не native Metal VO mpv. CI IPA неподписан.

## Настройки

Настройки player включают hwdec mode, поведение при ошибке/retry, скорость и громкость, аудио/субтитровые дорожки, subtitle delay/scale/position, ASS style/font directory, shader profiles и custom GLSL files. Параметр hwdec не гарантирует hardware decode: результат зависит от кодека, потока, сборки libmpv, GPU и драйвера. <code>*-copy</code> означает копирование кадров в память и не эквивалентен zero-copy пути.

## Автоматические проверки

~~~bash
cargo test -p anilot-player --features testing
cargo test --manifest-path platform/ffi/Cargo.toml
ANILOT_LIBMPV_TEST=1 cargo test -p anilot-player --test libmpv_smoke -- --ignored --nocapture --test-threads=1
~~~

FakeMpv покрывает state machine и команды без настоящего libmpv. Ring/fence tests моделируют GPU completion, пропуск кадров, out-of-order completions и смену playback generation. FFI tests проверяют surface attach/detach/resize/close и аварийный hard-reset contract. Ignored <code>libmpv_smoke</code> запускается в CI на Linux core и в desktop Windows/Linux/macOS jobs. Smoke test проверяет реальный libmpv и memory output; он не проверяет native plane на мониторе.

## Что не подтверждено без ручного теста

- Windows D3D11/native underlay на разных GPU и гибридных ноутбуках.
- X11 stacking/transparent window, VA-API/NVDEC, PRIME и несколько мониторов.
- Wayland sub-surface/EGL на разных compositor, включая fractional scaling и fullscreen.
- macOS IOSurface completion fences на реальном Mac, включая Metal HUD/frame capture.
- Frame pacing, tearing, latency и производительность на каждом декодере.
- Android Surface recreation, PiP, audio focus и playback на каждой прошивке.
- iOS CAMetalLayer/MoltenVK на всех моделях iPhone/iPad.

Пошаговый чек-лист: [HARDWARE_TEST_PLAN.md](HARDWARE_TEST_PLAN.md). Заполняйте таблицу результатов только после фактической проверки на конкретном устройстве и конфигурации.
