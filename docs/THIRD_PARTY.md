# Сторонние компоненты встроенного плеера

Лицензия AniLot — MIT (файл `LICENSE` не менялся). Ниже — всё, что поставляется вместе с бинарными релизами
для воспроизведения видео. Версии зафиксированы в `scripts/build-mpv/versions.env` (коммит проверяется скриптом
`fetch_pinned`: тег должен указывать ровно на зафиксированный коммит).

| Компонент | Версия (коммит) | Лицензия в нашей сборке | Как подключён |
|---|---|---|---|
| [mpv](https://github.com/mpv-player/mpv) (`libmpv`) | v0.40.0 (`e48ac7c`) | LGPL-2.1+ при сборке `-Dgpl=false` (по умолчанию mpv — GPL-2.0+) | динамически (`dlopen`), iOS — статически |
| [FFmpeg](https://github.com/FFmpeg/FFmpeg) | n7.1.1 (`db69d06`) | LGPL-2.1+ (`--disable-gpl --disable-nonfree --disable-version3`) | динамические библиотеки |
| [libass](https://github.com/libass/libass) | 0.17.3 (`e46aede`) | ISC | динамически |
| [libplacebo](https://github.com/haasn/libplacebo) | v7.349.0 (`1fd3c7b`) | LGPL-2.1+ | динамически |
| FreeType / FriBidi / HarfBuzz | версии пакетов сборочной среды (MSYS2 / apt / Homebrew) | FTL или GPL-2 (на выбор: берём FTL) / LGPL-2.1+ / MIT | динамически, копируются в архив |
| [mpv-android](https://github.com/mpv-android/mpv-android) buildscripts | `1d3d90a` | сам скрипт — MIT; результат — см. строки выше (проверяется `assert_lgpl`) | Android arm64 |
| [MPVKit](https://github.com/mpvkit/MPVKit) | 0.40.0 (`3279468`), **LGPL-вариант** (без `enable-gpl`, не `MPVKit-GPL`) с патчем сборки: убран `--enable-nonfree` | LGPL-3.0 (FFmpeg собирается с `--enable-version3`; mpv — `-Dgpl=false`) | iOS, статически |
| GnuTLS (Linux: системный `libgnutls28-dev`; iOS: GnuTLS + nettle + gmp из MPVKit) | версия пакета ОС / MPVKit | LGPL-2.1+ (GnuTLS), LGPL-3.0+/GPL-2.0+ двойная (nettle, gmp; берём LGPL) | TLS для HTTPS/HLS в FFmpeg (`--enable-gnutls`); Linux — динамически, iOS — статически |
| [nv-codec-headers](https://github.com/FFmpeg/nv-codec-headers) | n12.2.72.0 (`c692783`) | MIT | только заголовки при сборке FFmpeg для Linux (NVDEC) |
| [Anime4K](https://github.com/bloc97/Anime4K) GLSL | v4.0.1, SHA-256 `ef6b2b1e…08f88a9` | MIT | файлы `.glsl` в `shaders/`, текст лицензии рядом |
| `libloading`, `jni`, `raw-window-handle` (Rust) | см. `Cargo.lock` | MIT/Apache-2.0 | крейты |

## Обязательства при распространении

* **LGPL (mpv, FFmpeg, libplacebo, MPVKit).** Библиотеки поставляются как отдельные динамические файлы рядом с приложением
  (Windows/Linux/macOS/Android), поэтому пользователь может заменить их собственной сборкой. Исходный код зафиксированных
  версий и скрипты сборки лежат в этом репозитории (`scripts/build-mpv/`) и у апстрима. Текст лицензий должен
  входить в каждый релизный архив (`THIRD_PARTY.md` копируется в архив).
* **iOS.** MPVKit линкуется *статически* — для LGPL-3.0 это требует дать пользователю возможность перелинковать приложение
  со своей версией библиотеки (например, публиковать объектные файлы / проект Xcode) и учитывать ограничения App Store
  (LGPL-3 и DRM/установка на устройство). **До публикации iOS-сборки в App Store нужна юридическая проверка**;
  неподписанный IPA из CI предназначен для самостоятельной подписи.
* **GPL не используется.** GPL-варианты (`MPVKit-GPL`, `--enable-gpl`, `--enable-nonfree`, mpv без `-Dgpl=false`,
  libsmbclient, x264 и т. п.) не подключаются. Проверки: (1) desktop — итоговые `config.h` FFmpeg (`CONFIG_GPL/NONFREE/VERSION3 = 0`) и `meson configure` mpv (`gpl false`);
  (2) `common.sh::assert_lgpl` ищет `--enable-gpl|nonfree|version3` в строке конфигурации собранного libavutil и **падает**, если libavutil или строка не найдены
  (для iOS `version3` разрешён); (3) iOS: `ios.sh` отвергает любой XCFramework с `smb`/`gpl` в имени. Это проверка флагов FFmpeg и состава, но **не юридический аудит**
  лицензий каждой транзитивной зависимости (GnuTLS/nettle/gmp, libplacebo, shaderc, MoltenVK, lcms2 и др. из MPVKit — готовые бинарные артефакты MPVKit, а не собранные нами из исходников).
* **MPVKit 0.40.0 по умолчанию собирает FFmpeg с `--enable-nonfree`** (Sources/BuildScripts/XCFrameworkBuild/main.swift). Такой бинарник нельзя распространять; `ios.sh` убирает флаг и проверяет результат.
  Артефакты MPVKit (OpenSSL/GnuTLS/MoltenVK и др.) скачиваются из релизов `mpvkit/*` — их контрольные суммы и лицензии нужно сверить вручную перед публикацией.
* **Android.** Скрипты mpv-android собирают собственные зависимости со своими версиями (`buildscripts/include/depinfo.sh`).
  Фактическая лицензия результата проверяется `assert_lgpl`; если проверка не пройдёт, релиз не будет опубликован.
* **Двоичные релизы** не следует публиковать, пока не выполнены: (1) проверка полного списка зависимостей, попавших в
  архив (`ldd`/`otool -L`/список DLL), (2) приложение текстов лицензий каждой из них.

* **Инструменты сборки (не поставляются).** meson ≥ 1.3.0 (требование mpv v0.40.0; в Ubuntu 22.04 apt даёт 0.61, поэтому CI ставит его через pip, а `common.sh::require_meson` проверяет версию), `libgnutls28-dev` для Linux-сборки FFmpeg (`desktop.sh` проверяет `gnutls.pc`).
* Коммиты `versions.env` (mpv v0.40.0, FFmpeg n7.1.1, libass 0.17.3, libplacebo v7.349.0, nv-codec-headers n12.2.72.0, MPVKit 0.40.0) сверены с `git ls-remote` апстримов при аудите; в MPVKit 0.40.0 подтверждено наличие `--enable-nonfree` в `ffmpegConfiguers`
  (патч `ios.sh` его убирает) и каталог результата `release/xcframework`. libsmbclient (GPL) входит в сборку MPVKit только при `enableGPL`.

> Состояние: `fetch-anime4k.sh` и `assert_lgpl` (на синтетических данных) выполнены; сборки libmpv для Windows/Linux/macOS/Android/iOS в среде аудита **не запускались**
> (нет MSYS2/Android SDK/Xcode, сборка FFmpeg не выполнялась). Первый запуск CI должен подтвердить сборку; список зависимостей, фактически
> попавших в архивы, нужно сверить с этой таблицей вручную.

## Desktop: откуда берётся libmpv (CI)

Desktop-плеер рисует видео программно (render API libmpv), поэтому libmpv для desktop **не собирается из исходников** (`scripts/build-mpv/desktop.sh`
больше не используется CI и оставлен как справка):

* **Windows** — `libmpv-2.dll` из LGPL-сборки [zhongfly/mpv-winbuild](https://github.com/zhongfly/mpv-winbuild) (`mpv-dev-lgpl-x86_64-*.7z`,
  sha256 сверяется с `sha256.txt` релиза); кладётся рядом с `anilot.exe` как отдельная динамическая библиотека (LGPL).
* **Linux** и **macOS** — библиотека ставится пользователем (`libmpv2` / `brew install mpv`) и **не распространяется** вместе с приложением.

## Видеоисточники (идея из AnixApp)

Список поддерживаемых хостов и схема подмешивания AnimeLib / AnimeVost / SameBand / YummyAnime основаны на проекте
[AnixApp](https://github.com/Anixapp-Community/anixapp) (PolyForm Noncommercial 1.0.0). Код в `providers.rs` и
`external.rs` написан заново и не содержит исходного кода AnixApp; сторонние сервисы используются через их публичные
эндпоинты. Подробности — в [SOURCES.md](SOURCES.md).
