# Сторонние компоненты встроенного плеера

Лицензия AniLot — MIT (файл `LICENSE` не менялся). Ниже — всё, что поставляется вместе с бинарными релизами
для воспроизведения видео. Версии зафиксированы в `scripts/build-mpv/versions.env` (коммит проверяется скриптом
`fetch_pinned`: тег должен указывать ровно на зафиксированный коммит).

| Компонент | Версия (коммит) | Лицензия в нашей сборке | Как подключён |
|---|---|---|---|
| [mpv](https://github.com/mpv-player/mpv) (`libmpv`) | v0.40.0 (`e48ac7c`) | LGPL-2.1+ при сборке `-Dgpl=false` (по умолчанию mpv — GPL-2.0+) | динамически (`dlopen`), iOS — статически |
| [FFmpeg](https://github.com/FFmpeg/FFmpeg) | n7.1.1 (`db69d06`) | LGPL-2.1+ на desktop; LGPL-3.0 на Android/iOS (`--enable-version3`, без GPL/nonfree) | динамические библиотеки; iOS — внутри MPVKit |
| [libass](https://github.com/libass/libass) | 0.17.3 (`e46aede`) | ISC | динамически |
| [libplacebo](https://github.com/haasn/libplacebo) | v7.349.0 (`1fd3c7b`) | LGPL-2.1+ | динамически |
| [shaderc](https://github.com/google/shaderc) | Ubuntu 24.04 `libshaderc1` / MSYS2 `mingw-w64-x86_64-shaderc` | Apache-2.0 | динамически; runtime включается в Linux- и Windows-архивы |
| [glslang](https://github.com/KhronosGroup/glslang) | MSYS2 `mingw-w64-x86_64-glslang` | BSD-3-Clause | Windows shaderc runtime; DLL включаются в архив |
| [SPIRV-Tools](https://github.com/KhronosGroup/SPIRV-Tools) | MSYS2 `mingw-w64-x86_64-spirv-tools` | Apache-2.0 | Windows shaderc / SPIRV-Cross runtime; DLL включаются в архив |
| [SPIRV-Cross](https://github.com/KhronosGroup/SPIRV-Cross) | MSYS2 `mingw-w64-x86_64-spirv-cross` | Apache-2.0 | Windows D3D11; runtime DLL включается в архив |
| FreeType / FriBidi / HarfBuzz | версии пакетов сборочной среды (MSYS2 / apt / Homebrew) | FTL или GPL-2 (на выбор: берём FTL) / LGPL-2.1+ / MIT | динамически, копируются в архив |
| [mpv-android](https://github.com/mpv-android/mpv-android) buildscripts | `1d3d90a` | скрипты — MIT; FFmpeg/mpv — LGPL-3.0 (GPL отключён, version3 включён для Mbed TLS 3) | Android arm64 |
| [MPVKit](https://github.com/mpvkit/MPVKit) | 0.40.0 (`3279468`), **LGPL-вариант** (без `enable-gpl`, не `MPVKit-GPL`) с патчем сборки: убран `--enable-nonfree` | LGPL-3.0 (FFmpeg собирается с `--enable-version3`; mpv — `-Dgpl=false`) | iOS: Libmpv + FFmpeg dependency XCFrameworks, статически |
| GnuTLS (Linux: системный `libgnutls28-dev`; iOS: GnuTLS + nettle + gmp из MPVKit) | версия пакета ОС / MPVKit | LGPL-2.1+ (GnuTLS), LGPL-3.0+/GPL-2.0+ двойная (nettle, gmp; берём LGPL) | TLS для HTTPS/HLS в FFmpeg (`--enable-gnutls`); Linux — динамически, iOS — статически |
| [nv-codec-headers](https://github.com/FFmpeg/nv-codec-headers) | n12.2.72.0 (`c692783`) | MIT | только заголовки при сборке FFmpeg для Linux (NVDEC) |
| [Anime4K](https://github.com/bloc97/Anime4K) GLSL | v4.0.1, SHA-256 `ef6b2b1e…08f88a9` | MIT | файлы `.glsl` в `shaders/`, текст лицензии рядом |
| `libloading`, `jni`, `raw-window-handle` (Rust) | см. `Cargo.lock` | MIT/Apache-2.0 | крейты |

## Обязательства при распространении

* **Apache-2.0 (shaderc).** Используется Linux-сборкой libplacebo для компиляции SPIR-V; фактический SONAME определяется по `DT_NEEDED` собранной `libplacebo` и включается в desktop-архив.
* **Windows Vulkan shader runtime.** `shaderc` зависит от `glslang` и `SPIRV-Tools`; вместе с `libshaderc_shared.dll` в архив включаются их runtime DLL. SPIRV-Cross нужен D3D11 backend mpv. Лицензии: shaderc / SPIRV-Tools / SPIRV-Cross — Apache-2.0; glslang — BSD-3-Clause.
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
  (для Android/iOS `version3` разрешён); (3) iOS: `ios.sh` отвергает любой XCFramework с `smb`/`gpl` в имени. Это проверка флагов FFmpeg и состава, но **не юридический аудит**
  лицензий каждой транзитивной зависимости (GnuTLS/nettle/gmp, libplacebo, shaderc, MoltenVK, lcms2 и др. из MPVKit — готовые бинарные артефакты MPVKit, а не собранные нами из исходников).
* **MPVKit 0.40.0 по умолчанию собирает FFmpeg с `--enable-nonfree`** (Sources/BuildScripts/XCFrameworkBuild/main.swift). Такой бинарник нельзя распространять; `ios.sh` убирает флаг, распаковывает `Libav*.xcframework.zip` из `dist/release/` и проверяет FFmpeg-конфигурацию в `Libavutil`.
  Артефакты MPVKit (OpenSSL/GnuTLS/MoltenVK и др.) скачиваются из релизов `mpvkit/*` — их контрольные суммы и лицензии нужно сверить вручную перед публикацией.
* **Android.** Зафиксированный mpv-android commit использует Mbed TLS 3.6.8, поэтому FFmpeg требует `--enable-version3`.
  `android.sh` оставляет `--disable-gpl`, включает `--enable-version3` (LGPL-3.0) и собирает mpv с `-Dgpl=false`.
  После чистой сборки `assert_lgpl` запускается с разрешённым version3, но по-прежнему отклоняет GPL/nonfree.
* **Двоичные релизы** не следует публиковать, пока не выполнены: (1) проверка полного списка зависимостей, попавших в
  архив (`ldd`/`otool -L`/список DLL), (2) приложение текстов лицензий каждой из них.

* **Инструменты сборки (не поставляются).** meson ≥ 1.3.0 (требование mpv v0.40.0; CI использует Ubuntu 24.04 и проверяет версию через `common.sh::require_meson`), `libgnutls28-dev` для Linux-сборки FFmpeg (`desktop.sh` проверяет `gnutls.pc`).
* Коммиты `versions.env` (mpv v0.40.0, FFmpeg n7.1.1, libass 0.17.3, libplacebo v7.349.0, nv-codec-headers n12.2.72.0, MPVKit 0.40.0) сверены с `git ls-remote` апстримов при аудите; в MPVKit 0.40.0 подтверждено наличие `--enable-nonfree` в `ffmpegConfiguers`
  (патч `ios.sh` его убирает) и каталог результата `dist/release/xcframework`. libsmbclient (GPL) входит в сборку MPVKit только при `enableGPL`.

> Состояние: `fetch-anime4k.sh` и `assert_lgpl` (на синтетических данных) выполнены; сборки libmpv для Windows/Linux/macOS/Android/iOS в среде аудита **не запускались**
> (нет MSYS2/Android SDK/Xcode, сборка FFmpeg не выполнялась). Первый запуск CI должен подтвердить сборку; список зависимостей, фактически
> попавших в архивы, нужно сверить с этой таблицей вручную.
