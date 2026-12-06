# Видеоисточники

AniLot получает серии из двух мест:

1. **Anixart** — официальные озвучки и источники (Kodik, Libria/AniLiberty, Sibnet, Collaps, TSM…).
2. **Внешние каталоги** (`crates/anilot-core/src/external.rs`) — AnimeLib, AnimeVost, SameBand и YummyAnime
   (плееры CVH и Aksor). Они подмешиваются к списку Anixart автоматически.

За превращение ссылки на плеер в прямые потоки отвечают `sources.rs` (Kodik, Libria, Sibnet, универсальный разбор)
и `providers.rs` (всё остальное).

## Хосты, которые умеет разбирать `sources::resolve`

| Источник | Хост / признак ссылки | Как получаем поток | Файл |
|---|---|---|---|
| Kodik | `kodik*`, `aniqit`, `anixis`, `aniqart` | `ftor` + расшифровка ссылок | `sources.rs` |
| Libria / AniLiberty | `libria`, `liberty` | API (3 зеркала) + страница плеера, метки OP/ED | `sources.rs` |
| Sibnet | `sibnet.ru` | `shell.php` → `/v/….mp4` | `sources.rs` |
| Studio MIR (TSM) | `studiomir.club` | публичный API, выбор серии `TV` вместо `TR` | `providers.rs` |
| Rutube | `rutube.ru` | `play/options` → HLS-балансер | `providers.rs` |
| VK Видео | `vk.com`, `vkvideo.ru`, `vk.ru` | анонимный токен + `video.get`; запасной путь — страница `video_ext.php` | `providers.rs` |
| OK.ru | `ok.ru` | `data-options`: MP4 по качествам, HLS-манифест; прямые эфиры отклоняются | `providers.rs` |
| Mail.ru Видео | `my.mail.ru` | `video/meta/{id}` + cookies (передаются плееру) | `providers.rs` |
| Myvi | `myvi.top`, `myvi.tv` | `CreatePlayer("v=…")` | `providers.rs` |
| AllVideo | `secvideo1.online`, `csst.online`, `sstrge.online` | `file:"[720p]…,[480p]…"` | `providers.rs` |
| SovetRomantica | `sovetromantica.com` | `"file"` — мастер-плейлист HLS | `providers.rs` |
| Collaps | `collaps.*`, `bhcesh`, `delivembed` | `hls` / `dash` / `seasons` из конфигурации плеера | `providers.rs` |
| Kinescope | `kinescope.io` | `hls_link` со страницы embed, запасной `…/master.m3u8` | `providers.rs` |
| Aksor | `player.aksor.tv` | `api/video/{id}` → `tut-video.net` (только этот домен) | `providers.rs` |
| CVH (CDNVideoHub) | `ru.yummyani.me`, `cdnvideohub` | `plapi.cdnvideohub.com`; нужны `Origin`/`Referer` `ru.yummyani.me` | `providers.rs` |
| AnimeLib | `api.cdnlibs.org`, `api.imglib.info` (`/api/episodes/{id}`) | прямые файлы `video*.cdnlibs.org`, нужны заголовки `Site-Id`/`Origin`/`Referer` | `providers.rs` |
| AnimeVost, SameBand | внутренняя схема `anilot-ext://` | несколько файлов (480/720/1080), проверка «битого» варианта по сигнатуре | `providers.rs` |
| Прямые ссылки | `.m3u8`, `.mp4`, `.mkv`, `.webm`, `.mov` | как есть, мастер-плейлисты раскрываются в качества | `sources.rs` |
| Любая другая страница | — | поиск ссылок на видео (PlayerJS, JSON, `m3u8`/`mp4`) | `sources.rs` |

**Alloha (`alloha.yani.tv`) не поддерживается**: плеер отдаёт поток только внутри браузера (JS + iframe с
подставленным `Referer`), а в нативном клиенте без WebView это недоступно. Вместо тихого сбоя AniLot показывает
понятное сообщение. Aksor из того же YummyAnime работает.

## Внешние каталоги

| Провайдер | Как ищем тайтл | Что получаем |
|---|---|---|
| **AnimeLib** | поиск `api.cdnlibs.org` (зеркало `api.imglib.info`) по оригинальному и русскому названию; оценка совпадения, штраф спин-оффов, бонус за год | все команды озвучки / субтитров с их сериями и качествами до 2160p |
| **AnimeVost** | `api.animevost.org`, ровно одно совпадение названия и года | 480p + 720p, 720p проверяется на «битые» файлы |
| **SameBand** | поиск по сайту → страница тайтла → iframe → плейлист `v/list` | HLS 480/720/1080 |
| **YummyAnime** | Shikimori ID по названию → `api.yani.tv` | серии плееров CVH и Aksor по озвучкам |

Тайтл ищется по названию из карточки Anixart. Неоднозначные совпадения **не выбираются** (как и в сопоставлении с
Shikimori): лучше показать меньше источников, чем подсунуть другой сезон.

### Как источники попадают в интерфейс

Все три клиента (GPUI, Compose, SwiftUI) и загрузчик берут серии через четыре метода `AnixartClient`:
`episode_types`, `episode_sources`, `episodes`, `episode_target`. Именно там внешние каталоги объединяются с
официальными, поэтому **интерфейс менять не нужно**:

* Если команда озвучки уже есть в Anixart (сравнение по `translation_key`: «AniLibria.TV» = «AniLiberty»,
  «Studio Band» = «SameBand», префиксы «Озвучка:» и «Субтитры» отбрасываются), новый источник добавляется к ней.
* Иначе появляется отдельная озвучка с идентификатором `1_000_000_000 + hash(ключ) % 1_000_000_000`.
* Идентификатор источника: `100_000_000 + id_озвучки * 10 + индекс_провайдера`
  (Aksor 0, CVH 2, AnimeLib 4, AnimeVost 5, SameBand 6; индекс 1 зарезервирован под Alloha).
* Каталог запрашивается параллельно с официальным списком, кэшируется на 10 минут (пустой результат — на минуту)
  и ограничен 12 секундами. Сбой провайдера не ломает официальный список; если недоступен сам Anixart, а внешние
  источники нашлись, показываются они.
* Отметки «просмотрено» и история для внешних источников не отправляются на сервер Anixart (там нет таких
  идентификаторов). Позиция воспроизведения по-прежнему сохраняется локально.

Отключить подмешивание: переменная окружения `ANILOT_EXTERNAL_SOURCES=0` или `anilot_core::external::set_enabled(false)`.

## Проверка

```bash
cargo test -p anilot-core                      # разбор всех провайдеров на фикстурах, без сети
cargo test -p anilot-core --lib live_discover -- --ignored --nocapture   # живой опрос AnimeLib/AnimeVost/SameBand/YummyAnime
```

Живой тест находит «Провожающую в последний путь Фрирен», перечисляет источники и пробует разобрать первую серию
каждого из них. Он зависит от доступности сторонних сервисов из вашей сети.

## Происхождение

Набор источников и общая идея (подмешивание внешних каталогов к списку Anixart, ключ озвучки, схема идентификаторов)
взяты из проекта [AnixApp](https://github.com/Anixapp-Community/anixapp) (PolyForm Noncommercial 1.0.0). Код на Rust
написан заново по наблюдаемому поведению публичных API и **не копирует** исходный JavaScript, поэтому лицензия AniLot
(MIT) не затрагивается. Часть логики пришлось переделать: вёрстка SameBand изменилась (карточки теперь `<article>`),
у CVH эндпоинт видео требует `Origin`/`Referer`, а MP4 AnimeVost проверяется потоково по сигнатуре файла, а не по
заголовку `Content-Type`. Публичные ключи и идентификаторы приложений (Studio MIR, анонимный клиент VK) — те же, что
использует официальный клиент Anixart.
