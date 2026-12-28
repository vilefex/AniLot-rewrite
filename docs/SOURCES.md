# Видеоисточники и разрешение потоков

[← Оглавление](README.md) · [README проекта](../README.ru.md)

Список обработчиков сверен с коммитом <code>f0add20</code>. Это описание обработчиков в исходниках, а не гарантия доступности или работоспособности сторонних сайтов.

Документ относится к реализации <code>crates/anilot-core/src/sources.rs</code>, <code>providers.rs</code>, <code>external.rs</code>, <code>hls.rs</code> и <code>subtitles.rs</code>. URL, доступность зеркал, заголовки и качество зависят от сторонних сайтов и могут меняться независимо от AniLot.

## Два слоя получения серий

1. **Каталог Anixart** возвращает типы озвучки/перевода, источники и серии.
2. **Внешние каталоги** AnimeLib, AnimeVost, SameBand и YummyAnime ищутся по данным релиза и объединяются с каталогом Anixart. YummyAnime предоставляет плееры CVH и Aksor.

Резолвер преобразует страницу плеера или прямую ссылку в <code>ResolvedMedia</code>: URL потока, варианты качества, HTTP-заголовки и внешние субтитры. Desktop GPUI, Android Compose, iOS SwiftUI и менеджер загрузок используют одну core-логику.

## Основные обработчики sources.rs

| Источник | Признак URL | Действие |
| --- | --- | --- |
| Kodik | <code>kodik*</code>, <code>aniqit</code>, <code>anixis</code>, <code>aniqart</code> | Запрос конфигурации/ftor, разбор и декодирование URL потоков |
| Libria / AniLiberty | <code>libria</code>, <code>liberty</code> | API зеркал и страница плеера; извлечение серий, качества и меток OP/ED |
| Sibnet | <code>sibnet.ru</code> | Разбор embed/shell.php до media URL |
| Прямые media URL | <code>.m3u8</code>, <code>.mp4</code>, <code>.mkv</code>, <code>.webm</code>, <code>.mov</code> | Прямое использование; HLS master playlist раскрывается в варианты качества |
| Generic player pages | Другие HTML/JSON страницы | Поиск конфигураций PlayerJS, JSON, HLS и MP4 URL |

## Дополнительные provider handlers в providers.rs

| Источник | Домены / идентификатор | Что извлекается |
| --- | --- | --- |
| Studio MIR / TSM | <code>studiomir.club</code> | Публичный API; выбор TV episode, не trailer |
| Rutube | <code>rutube.ru</code> | Play/options metadata и HLS stream |
| VK Video | <code>vk.com</code>, <code>vkvideo.ru</code>, <code>vk.ru</code> | MP4/HLS через анонимный API token; запасной разбор embed page |
| OK.ru | <code>ok.ru</code> | MP4 качества и HLS из player options; прямые эфиры отдельно не разрешаются |
| Mail.ru Video | <code>my.mail.ru</code> | Metadata и cookies для media request |
| Myvi | <code>myvi.top</code>, <code>myvi.tv</code> | Конфигурация CreatePlayer |
| AllVideo | <code>secvideo1.online</code>, <code>csst.online</code>, <code>sstrge.online</code> | Список файлов/вариантов в конфигурации |
| SovetRomantica | <code>sovetromantica.com</code> | HLS master playlist |
| Collaps | <code>collaps.*</code>, <code>bhcesh</code>, <code>delivembed</code> | HLS/DASH/seasons из конфигурации embed плеера |
| Kinescope | <code>kinescope.io</code> | hls_link из embed metadata с fallback master playlist |
| Aksor | <code>player.aksor.tv</code> | API видео; media redirect принимается только для ожидаемого <code>tut-video.net</code> домена |
| CVH / CDNVideoHub | YummyAnime player / CDNVideoHub | <code>plapi.cdnvideohub.com</code>; API требует Origin/Referer <code>ru.yummyani.me</code>, а сам поток (okcdn) с Origin отвечает 400, поэтому плееру отдаётся только User-Agent |
| AnimeLib | <code>api.cdnlibs.org</code>, <code>api.imglib.info</code> | API episodes и прямые cdnlibs video files с site headers |
| AnimeVost / SameBand | Внутренний <code>anilot-ext://</code> URL | Внешние результаты переводятся в internal source URI |

Таблица описывает handlers в текущем коде, а не гарантирует постоянную доступность сайтов. Провайдер может изменить endpoint, HTML, token, cookie или политику доступа.

## Торренты

AniLibria, Rutor, Nyaa, Prowlarr (RuTracker, Kinozal) и воспроизведение через TorrServer описаны в [TORRENTS.md](TORRENTS.md).
Kodik дополнительно получает скрытые качества 720p/1080p: вариант добавляется после проверки файла (`ANILOT_KODIK_HIDDEN=0` отключает).

## Внешние каталоги

| Каталог | Поиск / matching | Результат |
| --- | --- | --- |
| AnimeLib | API search по оригинальному/локальному названию; scoring точности и года, штраф за spin-off | Озвучки/субтитры, эпизоды и варианты качества (upstream может отдавать до 2160p) |
| AnimeVost | Поиск по названию и году; неоднозначные результаты не выбираются | Варианты 480p/720p, проверка media signature для проблемных файлов |
| SameBand | Поиск сайта → карточка → iframe/player → playlist | HLS варианты качества |
| YummyAnime | Shikimori ID через title matching (запасной путь — единственное совпадение в поиске <code>api.yani.tv</code>) | CVH берётся напрямую из плейлиста <code>plapi.cdnvideohub.com</code> (около 20 КБ, `anime_id` = Shikimori ID); Aksor — из списка видео <code>api.yani.tv</code> (около 1 МБ, грузится отдельным потоком и не задерживает CVH) |

Сопоставление выполняется консервативно. Если найдено несколько кандидатов или признаки сезона/года не подтверждают совпадение, resolver предпочитает не показывать сомнительный внешний вариант.

## Объединение с каталогом Anixart

External discovery выполняется параллельно с официальным списком:
- Если внешняя озвучка соответствует существующей озвучке Anixart, источники присоединяются по нормализованному <code>translation_key</code>.
- Aliases AniLibria/AniLiberty и Studio Band/SameBand могут нормализоваться к одному ключу.
- Если matching dubber не найден, создаётся отдельная озвучка с synthetic ID.
- Внешний источник получает synthetic ID; диапазоны и индексы определяются константами в <code>external.rs</code>. Не используйте эти ID как постоянные идентификаторы Anixart.
- Каталог кэшируется примерно на 10 минут; пустой результат — примерно на 1 минуту. Discovery ограничено примерно 14 секундами.
- Ошибка одного external provider не должна ломать официальный список Anixart. Если Anixart недоступен, но external discovery вернул пригодные результаты, они могут быть показаны отдельно.
- Watched marks и история для synthetic external IDs не отправляются Anixart, поскольку сервер не знает эти идентификаторы. Локальная playback position сохраняется.

Отключение автоматического объединения:
- переменная окружения: <code>ANILOT_EXTERNAL_SOURCES=0</code>;
- программно: <code>anilot_core::external::set_enabled(false)</code>.

## Заголовки и media security

Поток может требовать Referer, Origin, User-Agent, cookie или дополнительные HTTP headers. Core переносит их в <code>ResolvedMedia</code>, а player использует в libmpv options. Заголовки валидируются; CR/LF не допускаются. Не печатайте значения токенов, cookies и headers в debug logs.

Ссылки на media часто временные. При повторном открытии серии core может снова разрешить исходную страницу вместо устаревшего direct stream URL. Внешние приложения могут не принимать все headers, даже если встроенный libmpv player их поддерживает.

## HLS, качество и субтитры

- HLS master playlists раскрываются в варианты качества; player выбирает подходящий вариант либо оставляет auto.
- HLS media playlists анализируются с учётом сегментов, sequence number, encryption key и IV.
- Downloader умеет AES-128 HLS; DRM и HLS SAMPLE-AES не поддерживаются.
- HLS fMP4 сохраняется как MP4; MPEG-TS — как TS.
- Субтитры обнаруживаются в HTML track и распространённых player JSON/PlayerJS настройках.
- Парсер знает SubRip (.srt), WebVTT (.vtt), ASS/SSA (.ass, .ssa). Фактическая дорожка зависит от provider.
- Некоторые провайдеры поддерживают HLS, другие отдают прямые MP4; не предполагайте, что у каждого провайдера есть все варианты качества.

**Alloha (alloha.yani.tv) не поддерживается** текущим native resolver: поток доступен через browser-based player flow, зависящий от JS/iframe и контекста страницы. Aksor и CVH в YummyAnime — отдельные handlers.

## Локальная проверка

Тесты парсеров/fixtures не требуют сетевого доступа:

~~~bash
cargo test -p anilot-core
~~~

Ignored live checks обращаются к реальным сторонним сервисам. Они могут завершиться ошибкой из-за блокировок, региональной доступности, лимитов, изменившегося API или недоступности релиза:

~~~bash
cargo test -p anilot-core --test live -- --ignored --nocapture
~~~

Для live discovery external catalogs в <code>external.rs</code> есть отдельные ignored tests. Запускайте сетевые проверки только намеренно.

## Происхождение реализации

Общая идея объединения внешних каталогов с источниками Anixart и часть схемы synthetic identifiers вдохновлены [AnixApp](https://github.com/Anixapp-Community/anixapp), у которого указана PolyForm Noncommercial 1.0.0. В AniLot заявлена самостоятельная Rust-реализация по наблюдаемому поведению публичных endpoints, а не перенос исходного JavaScript. Сохраняйте эту границу и не переносите исходный код/ресурсы другого проекта без проверки лицензии.
