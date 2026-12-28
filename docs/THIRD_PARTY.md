# Сторонние компоненты, медиабиблиотеки и лицензии

[← Оглавление](README.md) · [README проекта](../README.ru.md)

 Состав и версии см. в <code>scripts/build-mpv/versions.env</code>. Любое изменение медиастека требует повторной проверки этой таблицы и фактических binaries.

Документ фиксирует текущие pinned версии и способ подключения медиастека в AniLot. **Это не юридическое заключение и не подтверждает автоматически, что любой бинарный пакет готов к распространению.** Перед публикацией проверяйте фактический состав артефактов, лицензии и обязательства каждой транзитивной зависимости.

Лицензия исходного кода AniLot — MIT; текст находится в корневом <code>LICENSE</code>. Иконки Lucide имеют отдельное уведомление ISC в <code>crates/anilot-app/assets/icons/LICENSE.txt</code>.

## Зафиксированные компоненты

Источник pinned версий — <code>scripts/build-mpv/versions.env</code>. Сборочные скрипты проверяют соответствие upstream tag ожидаемому commit; для точной сверки используйте полные SHA в env-файле.

| Компонент | Pinned версия | Подключение / заметка |
| --- | --- | --- |
| [mpv / libmpv](https://github.com/mpv-player/mpv) | v0.40.0, <code>e48ac7ce08462f5e33af6ef9deeac6fa87eef01e</code> | LGPL-совместимая конфигурация <code>-Dgpl=false</code>; динамически на desktop/Android, статически через MPVKit на iOS |
| [FFmpeg](https://github.com/FFmpeg/FFmpeg) | n7.1.1, <code>db69d06eeeab4f46da15030a80d539efb4503ca8</code> | Все platform builds отключают GPL/nonfree; desktop отключает version3, Android и iOS включают version3 для TLS-зависимостей и требуют анализа LGPL-3.0 |
| [libass](https://github.com/libass/libass) | 0.17.3, <code>e46aedea0a0d17da4c4ef49d84b94a7994664ab5</code> | Субтитры |
| [libplacebo](https://github.com/haasn/libplacebo) | v7.349.0, <code>1fd3c7bde7b943fe8985c893310b5269a09b46c5</code> | Media rendering dependency |
| [nv-codec-headers](https://github.com/FFmpeg/nv-codec-headers) | n12.2.72.0, <code>c69278340ab1d5559c7d7bf0edf615dc33ddbba7</code> | Заголовки NVDEC для Linux FFmpeg; не runtime NVIDIA driver |
| [mpv-android build scripts](https://github.com/mpv-android/mpv-android) | <code>1d3d90ab7c4f5f2e8939f90855b0ba56722851e3</code> | Источник Android build scripts и MediaCodec integration |
| [MPVKit](https://github.com/mpvkit/MPVKit) | 0.40.0, <code>32794687269115d5f93495d5bc3a86bf7bf95293</code> | iOS Swift Package/XCFramework; build script патчит upstream FFmpeg flags, чтобы убрать <code>--enable-nonfree</code> |
| [Anime4K](https://github.com/bloc97/Anime4K) | v4.0.1, SHA-256 <code>ef6b2b1e7641beb8a0df7a2ccce7096fa4d78a3379f3ba152cccc1a3408f88a9</code> | GLSL shader files; checksum проверяется при скачивании |
| FreeType / FriBidi / HarfBuzz | Пакеты build environment / MPVKit | Лицензии и runtime binaries зависят от платформенного пакета |
| GnuTLS / nettle / gmp и связанные зависимости | Системные пакеты Linux или зависимости MPVKit | Нужно отдельно проверять точную версию, лицензию и способ линковки |
| Rust crates (libloading, jni, uniffi и др.) | См. <code>Cargo.lock</code> и отдельные manifests | Проверяйте лицензии транзитивного dependency graph перед распространением |

### TorrServer (скачивается во время работы)

[TorrServer](https://github.com/YouROK/TorrServer) не входит в пакеты AniLot: desktop-клиент скачивает последний официальный релиз при первом использовании. Версия не закреплена, SHA-256 сейчас не проверяется. Это отдельная программа со своей лицензией — проверьте её в репозитории проекта.

## Что реально входит в platform artifacts

Медиабиблиотека подключается по-разному на каждой ОС. Текущая схема CI:

| Платформа | Источник libmpv | Входит в пакет AniLot |
| --- | --- | --- |
| Windows x86_64 | LGPL build <code>libmpv-2.dll</code> из [zhongfly/mpv-winbuild](https://github.com/zhongfly/mpv-winbuild), checksum сверяется с release metadata | Да, DLL кладётся рядом с <code>anilot.exe</code> в ZIP |
| Linux x86_64 | Системный пакет <code>libmpv2</code> | Нет; пользователь устанавливает runtime dependency из дистрибутива |
| macOS Apple Silicon arm64 и Intel x86_64 | Homebrew <code>mpv</code> (на runner своей архитектуры) | Да: libmpv и транзитивные <code>.dylib</code> копируются <code>dylibbundler</code> в <code>AniLot.app/Contents/Frameworks</code>; список — <code>Resources/BUNDLED-LIBRARIES.txt</code>. Сборка Homebrew может содержать GPL-компоненты — учитывайте при распространении |
| Android arm64-v8a, armeabi-v7a, x86_64, x86 | Сборка через pinned mpv-android scripts (отдельно под каждый ABI) | Да, libmpv и транзитивные <code>.so</code> входят в APK своего ABI |
| iOS arm64 | Локальная MPVKit 0.40.0 build/XCFramework, static-link | Статически линкуется с приложением; IPA неподписан |

<code>scripts/build-mpv/desktop.sh</code> остаётся отдельным сценарием ручной сборки desktop libmpv. Текущий CI workflow не использует его для Windows/Linux/macOS artifacts: он использует Windows DLL, system runtime для Linux и Homebrew libmpv (вложенную в .app) для macOS.

## Конфигурация сборки и лицензионные проверки

- Desktop FFmpeg configure flags задают <code>--disable-gpl --disable-nonfree --disable-version3</code>; mpv собирается с <code>-Dgpl=false</code>.
- Android script использует pinned mpv-android build scripts, убирает GPL-only компоненты и оставляет <code>--enable-version3</code>, необходимый Mbed TLS 3. Для этого вызывается <code>ALLOW_VERSION3=1 assert_lgpl</code>; итоговая конфигурация должна рассматриваться как LGPL-3.0, а не GPL. Скрипт проверяет ожидаемую структуру upstream и завершает сборку с ошибкой, если patch point изменился.
- iOS MPVKit 0.40.0 по умолчанию добавляет <code>--enable-nonfree</code> в FFmpeg build. <code>scripts/build-mpv/ios.sh</code> модифицирует build script и проверяет, что флаг убран; <code>--enable-version3</code> остаётся для зависимостей Mbed TLS 3, поэтому нужен отдельный LGPL-3.0 анализ.
- <code>common.sh::assert_lgpl</code> проверяет доступные конфигурационные сведения собранного FFmpeg и завершается ошибкой, если не может выполнить проверку. Для Android и iOS version3 разрешён намеренно; desktop build использует конфигурацию без version3.
- iOS script проверяет набор XCFrameworks и отклоняет известные GPL/SMB признаки.
- Проверки флагов и имён не заменяют полный аудит лицензий всех транзитивных бинарных зависимостей, включая зависимости, получаемые MPVKit как SwiftPM binary targets.

## Обязательства и риски распространения

### LGPL dynamic linking

Для динамических библиотек Windows/Android и системных библиотек Linux/macOS необходимо:
- сохранять уведомления и тексты лицензий соответствующих компонентов;
- предоставлять исходники/ссылки и build scripts для версий, которые распространяются AniLot;
- не препятствовать замене пользовательской LGPL-библиотеки собственной совместимой сборкой;
- проверять реальные DLL и <code>.so</code> в конечном пакете и включать необходимые notices.

Перед публикацией каждого release нужно сверять runtime dependency closure:
- Windows: зависимости DLL и фактически скопированные runtime files;
- Linux: <code>ldd</code> и перечень системных библиотек;
- macOS: <code>otool -L</code>;
- Android: <code>readelf -d</code>/<code>DT_NEEDED</code>, ABI и system libraries.

Android build script проверяет замыкание ELF dependencies и совместимость требуемых libc++ symbols. Успешный APK build не заменяет лицензионную проверку всех бинарных объектов.

### iOS static linking

iOS использует статически линкуемый MPVKit/libmpv. LGPL-3.0 распространяется на этот состав; требования к relinking и предоставлению объектных файлов/исходников нужно оценить для конкретного способа распространения. Также отдельно учитывайте условия App Store и ограничения на установку/замену частей приложения. **До распространения через App Store требуется юридическая проверка.** CI IPA неподписан и не является App Store submission package.

### Что не утверждается

- Таблица не гарантирует, что каждый бинарный компонент уже прошёл полный юридический аудит.
- Проверка configure flags не доказывает лицензию каждой transitive dependency.
- Хеш upstream archive не удостоверяет лицензионные права на все bundled binary targets.
- Наличие MIT у AniLot не меняет лицензии libmpv, FFmpeg, MPVKit, Anime4K, Lucide или других включённых компонентов.

## Сторонний код и происхождение источников

Идея объединения дополнительных каталогов источников и часть схемы synthetic identifiers вдохновлены [AnixApp](https://github.com/Anixapp-Community/anixapp), у которого указана PolyForm Noncommercial 1.0.0. В AniLot заявлена самостоятельная Rust-реализация по наблюдаемому поведению публичных endpoints, а не перенос исходного JavaScript. Сохраняйте эту границу и не переносите исходный код/ресурсы другого проекта без проверки лицензии. Подробности provider code — в [SOURCES.md](SOURCES.md).

## Перед созданием релиза

- [ ] Сверить <code>scripts/build-mpv/versions.env</code> с этим документом.
- [ ] Убедиться, что build output не содержит GPL/nonfree компонентов вопреки ожидаемой конфигурации.
- [ ] Проверить runtime dependencies конечных ZIP/TAR.GZ/APK/IPA, а не только build logs.
- [ ] Добавить требуемые текстовые лицензии и notices в распространяемые пакеты.
- [ ] Проверить checksum скачиваемых binary artifacts, включая MPVKit binary targets.
- [ ] Пересмотреть LGPL obligations для фактической схемы linking, особенно iOS static linking.
- [ ] Не трактовать зелёный CI как юридическое подтверждение.
