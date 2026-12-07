# Видео без копий через CPU в GPUI

Цель: кадр от декодера до экрана не попадает в оперативную память. Раньше desktop читал кадр из FBO (`glReadPixels`),
превращал его в `RenderImage` и загружал в атлас GPUI — две копии на каждый кадр. Теперь путь зависит от платформы.

| Платформа | Поверхность видео | Кто рисует | Декодер |
| --- | --- | --- | --- |
| Windows | окно `WS_POPUP` под окном приложения (`surface.rs`) | mpv, `gpu-context=d3d11` | `d3d11va` (все производители) |
| Linux X11 | окно `override_redirect` под рамкой окна (`surface.rs`) | mpv, `gpu-context=x11egl` | AMD/Intel — `vaapi`; NVIDIA — `nvdec`, затем `vaapi` |
| Linux Wayland | `wl_subsurface` под окном GPUI (`plane/wayland.rs`) | render API mpv → EGL → `wl_egl_window`, mpv получает `wl_display` | то же |
| macOS | `gpui::surface(CVPixelBuffer)` в сцене GPUI (`plane/macos.rs`) | render API mpv → OpenGL → IOSurface NV12 | `videotoolbox` |

GPUI не умеет принимать чужие GPU-текстуры (кроме `CVPixelBuffer` на macOS), поэтому на Windows и Linux видео лежит
**под** окном, а окно приложения прозрачно (`WindowBackgroundAppearance::Transparent`) в месте видео. Элементы управления
рисуются над видео с обычным альфа-смешиванием: «воздушного пространства» нет. Оболочка не закрашивает область видео
(`plane_host::hole_active`), экран плеера использует раскладку «видео на весь экран контента + панели поверх».

## Пейсинг «после отрисовки»

В режиме render API (macOS) ритм задаёт интерфейс, а не таймер: колбэк `Window::on_next_frame` («сразу после того, как
кадр отрисован») вызывает `plane::after_render`, поток видео отвечает одним проходом «`mpv_render_context_update` →
рендер → `report_swap`». Из интервалов между тиками (`pacing.rs`) выводится частота дисплея — медиана последних 24
интервалов с отсечением выбросов, прилипание к стандартным частотам и гистерезис 1.5 % — и передаётся в
`display-fps-override`, потому что при render API mpv не видит цепочку показа. На паузе цепочка тиков засыпает и
просыпается по сигналу libmpv. Wayland и нативные поверхности показывают кадры сами (у них своя цепочка показа).

## Выбор декодера и GPU

`gpu.rs`: DXGI на Windows (`dxgi.dll`, программные адаптеры отбрасываются), `/sys/class/drm` на Linux (вендор, драйвер,
`boot_vga`, render-узел), Apple на macOS. `hwdec.rs`: таблица выше + на гибридных системах `--vaapi-device` указывает на
render-узел основной карты. Режим «Авто» никогда не выбирает `*-copy` (это копия кадра в память); явный выбор
пользователя уважается как есть. `ANILOT_SOFTWARE_VIDEO=1` возвращает старый путь через память.

## Субтитры

`subs.rs`: ASS рисует libass внутри mpv. Папка шрифтов фансаба (`sub-fonts-dir`): по умолчанию `<данные>/fonts` или путь
из настроек; для локальной серии соседняя папка `Fonts/` важнее. Режимы `sub-ass-override` (`no`/`yes`/`scale`/`force`/
`strip`), собственный стиль поверх стилей ASS (`sub-ass-style-overrides`: шрифт, размер, жирность, контур, тень, отступ,
цвет) и задержка `sub-delay` (±60 с).

## API

`anixart/routes.rs`: таблица из 285 маршрутов (166 GET, 119 POST), вызов любого — `AnixartClient::call`. Тесты
`tests/routes_parity.rs`: таблица совпадает со списком `tests/routes_parity.txt`; каждый маршрут уходит на локальный
сервер с тем же методом и путём, токеном и телом JSON; пути в `client.rs` — подмножество таблицы. Типизированные
методы и модели есть не для всех 285 маршрутов.

## Что проверено

| Проверка | Результат |
| --- | --- |
| `cargo test -p anilot-player --features testing` (определение GPU, выбор декодера, пейсинг, цикл плоскости, субтитры) | проходит на Linux |
| `cargo test -p anilot-core --test routes_parity` (285 маршрутов против локального сервера) | проходит на Linux |
| `cargo check -p anilot-app` | проходит на Linux (X11/Wayland) |
| Модули `plane/macos.rs`, `surface.rs` (Win32), `gpu.rs` (DXGI) | компилируются под `aarch64-apple-darwin` и `x86_64-pc-windows-msvc` (отдельная проверка модулей, без линковки) |
| Вывод на реальном экране, VA-API/NVDEC/D3D11VA/VideoToolbox на железе, прозрачность окна без композитора, дробный масштаб Wayland | **не проверялись** — нужна проверка на устройствах |
