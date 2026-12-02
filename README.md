<p align="center"><img src="repo/app_icon.png" width="128" alt="AniLot"></p>

# AniLot (Rust + GPUI)

Неофициальный клиент **Anixart** с внешним плеером, AniSkip и двусторонней синхронизацией с **Shikimori** —
полный порт iOS-приложения [vilefex/AniLot](https://github.com/vilefex/AniLot) (Objective-C / UIKit) на **Rust + [GPUI](https://gpui.rs)**.
Одна кодовая база для **Windows · Linux · macOS · Android · iOS**.

> AniLot не является официальным приложением Anixart или Shikimori и не связан с их разработчиками.
> Доступность серий, потоков и субтитров зависит от поставщиков контента.

## Что перенесено

| Возможность оригинала | Где в Rust |
| --- | --- |
| API Anixart (`libanixart.xcframework`) | `anilot-core::anixart` — вход, релизы, поиск, фильтр, списки, избранное, история, расписание, комментарии, видео/трейлеры, серии, оценки |
| Источники видео | `anilot-core::sources` — Kodik, Libria/AniLiberty, Sibnet, прямые mp4/m3u8, универсальный разбор страниц; выбор качества, мастер-плейлисты HLS |
| Субтитры WebVTT / SRT / ASS | `anilot-core::subtitles` — парсеры + поиск `<track>`, PlayerJS `subtitle`, JSON `file/label`, дорожки HLS |
| AniSkip | `anilot-core::aniskip` — Shikimori → MAL ID → интервалы OP/ED/recap, кэш меток (в т. ч. офлайн) |
| Синхронизация Shikimori | `anilot-core::shikimori` — OAuth2, импорт по нику без входа, экспорт, прогресс, отчёт, остановка |
| Проверка обновлений | `anilot-core::update` — последний GitHub Release, ссылка на файл под текущую платформу |
| Загрузки | `anilot-core::download` — mp4 и HLS без шифрования, группировка по тайтлу |
| Настройки, тема, акцентный цвет | `anilot-core::settings`, `anilot-app::{theme, settings_ui}` |
| Запоминание источника и позиции | `anilot-core::settings` |
| Галерея кадров, расписание, закладки, поиск с историей | `anilot-app::{views, release}` |

## Важное отличие: плеер

GPUI не содержит видеодекодера, поэтому видео открывается во **внешнем плеере** (как пункт «Внешние плееры» в оригинале):

* **ПК:** `mpv` (рекомендуется) — AniSkip превращается в главы и **автопропуск** (Lua-скрипт), субтитры, скорость, referer,
  позиция просмотра возвращается в приложение; также VLC и системный плеер.
* **Android:** mpv-android (`is.xyz.mpv`, с позицией и субтитрами), VLC, «системный» плеер (любое приложение для видео), «скопировать ссылку».
* **iOS:** VLC, Outplayer, nPlayer, системный плеер, «скопировать ссылку».

Встроенный Picture-in-Picture из оригинала на GPUI не реализован.

## Загрузки в фоне

«⇩» рядом с серией (список серий) или «Скачать серию» на экране воспроизведения только ставит серию в очередь.
Качается она в отдельном потоке, не блокируя интерфейс; одновременно идут 2 загрузки, остальные ждут.
Прогресс (полоска, проценты, «Отмена», «Повторить») — во вкладке **Загрузки**; готовые серии появляются там же.

## Вход и менеджер паролей

* Пароль можно запомнить в самом приложении («Запомнить пароль на этом устройстве»).
* **Android:** после успешного входа система предлагает сохранить пароль (Google / Samsung Pass / Bitwarden и др. — любой
  сервис автозаполнения), а кнопка «🔑 Из менеджера паролей» на экране входа подставляет сохранённый вход и входит сразу.
  Нужно, чтобы автозаполнение было включено в настройках Android.
* **iOS:** системные «Пароли» требуют Associated Domains (подписанное приложение), поэтому для неподписанного IPA доступно только
  запоминание внутри приложения.

## Сборка

```bash
# ядро (без графики) — работает везде
cargo test -p anilot-core

# настольное приложение
cargo run --release -p anilot-app
```

**Linux:** `sudo apt install libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libxcb1-dev libx11-xcb-dev libvulkan-dev libfontconfig-dev libasound2-dev libssl-dev pkg-config clang cmake`.
**macOS:** Xcode Command Line Tools. **Windows:** Visual Studio Build Tools (MSVC) + Windows SDK.

### Android (APK) — экспериментально

```bash
rustup target add aarch64-linux-android && cargo install cargo-ndk
bash scripts/build-android.sh      # Android SDK + NDK r25+, Gradle 8.x, JDK 17
```

### iOS (неподписанный IPA) — экспериментально

```bash
rustup target add aarch64-apple-ios && brew install xcodegen
bash scripts/build-ios.sh          # macOS + Xcode 15+
```

Мобильный слой — сообщественный [gpui-mobile](https://github.com/itsbalamurali/gpui-mobile) (на момент написания — ранняя стадия).
Он собран под `gpui-pre 0.3.12`, поэтому `anilot-app` подключает именно её на `android`/`ios`, а на ПК — `gpui 0.2.2`.
Подробности и известные ограничения — в [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Shikimori

1. Создайте приложение на <https://shikimori.one/oauth/applications>.
2. Redirect URI: `http://127.0.0.1:53682/callback` (ПК) или `anilot://shikimori` (телефоны).
   Если редирект не вернулся сам — вставьте код авторизации вручную.
3. Укажите Client ID / Secret в **Настройки → Shikimori**.

Импорт публичного списка требует только ник. Секреты хранятся локально и не попадают в логи.

## Обновления

Репозиторий для проверки задаётся при сборке: `ANILOT_UPDATE_REPO=owner/name cargo build --release`
(в CI подставляется автоматически). Приложение лишь сообщает о новой версии — ничего не устанавливает.

## Лицензия

MIT — см. [LICENSE](LICENSE). Порт основан на идеях и поведении [vilefex/AniLot](https://github.com/vilefex/AniLot) (MIT).
Пути API Anixart взяты из открытых обратных исследований (AnixartJS, anixart.py); внешние сервисы и библиотеки имеют собственные условия.
