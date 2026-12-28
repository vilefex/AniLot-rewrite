<p align="right"><a href="README.md">English</a> · <b>Русский</b></p>

<p align="center">
  <img src="repo/app_icon.png" width="128" alt="Логотип AniLot">
</p>

<h1 align="center">AniLot</h1>

<p align="center">
  <b>Неофициальный клиент Anixart для компьютеров и телефонов</b><br>
  Общее ядро на Rust · нативный интерфейс · встроенный плеер на libmpv
</p>

<p align="center">
  <a href="https://github.com/vilefex/AniLot-rewrite/actions/workflows/ci.yml"><img src="https://github.com/vilefex/AniLot-rewrite/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI"></a>
  <img src="https://img.shields.io/badge/version-0.1.0-FF8A1F" alt="Версия 0.1.0">
  <img src="https://img.shields.io/badge/Rust-2021-orange?logo=rust" alt="Rust 2021">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="MIT"></a>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Windows-x86__64-0078D4?logo=windows" alt="Windows">
  <img src="https://img.shields.io/badge/Linux-X11%20%7C%20Wayland-FCC624?logo=linux&logoColor=black" alt="Linux">
  <img src="https://img.shields.io/badge/macOS-Apple%20Silicon%20%7C%20Intel-000000?logo=apple" alt="macOS">
  <img src="https://img.shields.io/badge/Android-8.0%2B-3DDC84?logo=android&logoColor=white" alt="Android 8.0+">
  <img src="https://img.shields.io/badge/iOS-16%2B-555555?logo=ios" alt="iOS 16+">
</p>

<p align="center">
  <a href="#-возможности">Возможности</a> ·
  <a href="#-скачать">Скачать</a> ·
  <a href="#-сборка-из-исходников">Сборка</a> ·
  <a href="#-настройка">Настройка</a> ·
  <a href="#-архитектура">Архитектура</a> ·
  <a href="docs/README.md">Документация</a>
</p>

---

> [!NOTE]
> AniLot — сторонний проект. Он не связан с Anixart, Shikimori и другими упомянутыми сервисами. API Anixart неофициальный и может измениться в любой момент.

## ✨ Возможности

<table>
<tr>
<td width="50%" valign="top">

### 🔎 Каталог
- Главная, рекомендации, подборки и расписание
- Поиск с историей и случайный релиз
- Карточка релиза: кадры, похожие и связанные
- **Коллекции**: общие, свои и избранные, создание и редактирование

</td>
<td width="50%" valign="top">

### 👥 Аккаунт и общение
- Списки, избранное, оценки, история
- Комментарии к релизам, коллекциям и постам ленты
- Лента, каналы, статьи
- Профили, друзья и поиск друзей

</td>
</tr>
<tr>
<td valign="top">

### ▶️ Плеер
- Встроенный libmpv, без WebView
- Качество до 2160p, дорожки и субтитры
- AniSkip: пропуск опенингов и эндингов
- Шейдеры Anime4K, запоминание позиции

</td>
<td valign="top">

### 📦 Источники и загрузки
- Озвучки Anixart и внешние каталоги
- Торренты через TorrServer
- Очередь загрузок, HLS и AES-128
- Двусторонний обмен списками с Shikimori

</td>
</tr>
</table>

Тёмная и светлая темы, любой цвет акцента (по умолчанию оранжевый `#FF8A1F`), семь основных разделов настроек; на ПК есть отдельный экран торрентов.

### Источники видео

| Группа | Что поддерживается |
| --- | --- |
| Плееры Anixart | Kodik, Libria / AniLiberty, Sibnet, Studio MIR, Rutube, VK Video, OK.ru, Mail.ru, Myvi, AllVideo, SovetRomantica, Collaps, Kinescope |
| Внешние каталоги | AnimeLib, AnimeVost, SameBand, YummyAnime (CVH и Aksor) |
| Торренты | AniLibria, Rutor, Nyaa; через Prowlarr — RuTracker, Kinozal и другие |
| Прямые ссылки | HLS, MP4, MKV, WebM, MOV |

Наличие обработчика не гарантирует, что сайт сейчас работает. DRM, SAMPLE-AES и Alloha не поддерживаются. Подробности — в [SOURCES.md](docs/SOURCES.md).

> [!WARNING]
> **Торренты включены по умолчанию.** При первом воспроизведении такого источника AniLot на ПК скачивает TorrServer из его официальных релизов и запускает на `127.0.0.1`. Контрольная сумма скачанного файла **пока не проверяется**. BitTorrent делает ваш IP видимым другим участникам раздачи. Отключить торренты: `ANILOT_TORRENTS=0` или «Настройки → Торренты». См. [TORRENTS.md](docs/TORRENTS.md).

## 📥 Скачать

Готовые сборки публикуются на странице [**Releases**](https://github.com/vilefex/AniLot-rewrite/releases) по тегам `v*`.

| Платформа | Файл | Что учесть |
| --- | --- | --- |
| Windows x86_64 | `anilot-windows-x86_64.zip` | `libmpv-2.dll` уже внутри |
| Linux x86_64 | `anilot-linux-x86_64.tar.gz` | Нужен системный пакет libmpv |
| macOS Apple Silicon | `anilot-macos-apple-silicon.dmg` | Подпись ad-hoc, без нотаризации |
| macOS Intel | `anilot-macos-intel.dmg` | То же |
| Android 8.0+ | `anilot-android-arm64-v8a.apk` | Подходит большинству телефонов; есть `armeabi-v7a`, `x86_64`, `x86` |
| iOS 16+ | `AniLot.ipa` | **Не подписан**, перед установкой нужна подпись |

<details>
<summary><b>macOS не открывает приложение</b></summary>

Нажмите на `AniLot.app` правой кнопкой → **Открыть**, либо выполните:

```bash
xattr -dr com.apple.quarantine /Applications/AniLot.app
```
</details>

## 🛠 Сборка из исходников

```bash
git clone https://github.com/vilefex/AniLot-rewrite.git
cd AniLot-rewrite
cargo run --release -p anilot-app   # desktop
```

<details>
<summary><b>🐧 Linux</b></summary>

Ubuntu 24.04:

```bash
sudo apt-get install -y --no-install-recommends \
  libmpv2 libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev \
  libxcb1-dev libx11-xcb-dev libvulkan-dev libfontconfig-dev \
  libasound2-dev libssl-dev pkg-config clang cmake
cargo build --release -p anilot-app
```
</details>

<details>
<summary><b>🪟 Windows</b></summary>

Нужны Rust stable (MSVC), Visual Studio Build Tools с C++ и Windows SDK.

```powershell
cargo build --release -p anilot-app
```

Положите совместимую LGPL-сборку `libmpv-2.dll` рядом с `target\release\anilot.exe`.
</details>

<details>
<summary><b>🍎 macOS</b></summary>

```bash
xcode-select --install
brew install mpv dylibbundler
cargo build --release -p anilot-app
bash scripts/package-macos-dmg.sh target/release/anilot AniLot.dmg
```
</details>

<details>
<summary><b>🤖 Android</b></summary>

Нужны JDK 17, Gradle 8.9, Android Platform 34, Build Tools 34.0.0, NDK 26.1.10909125, Rust, `cargo-ndk`, Ninja, NASM, Meson 1.3+, Autoconf, Automake, Libtool.

```bash
rustup target add aarch64-linux-android
cargo install cargo-ndk --locked
export ANDROID_SDK_ROOT="$ANDROID_HOME"
export ANDROID_NDK_HOME="$ANDROID_HOME/ndk/26.1.10909125"
bash scripts/build-android-compose.sh
```

`ANDROID_ABI` выбирает архитектуру (по умолчанию `arm64-v8a`), `ANDROID_BUILD=debug` собирает отладочный APK. Результат: `platform/android-compose/app/build/outputs/apk/release/app-release.apk`. Подпись — в [RELEASE_SIGNING.md](docs/RELEASE_SIGNING.md).
</details>

<details>
<summary><b>📱 iOS</b></summary>

Только на macOS с Xcode 15+.

```bash
rustup target add aarch64-apple-ios
brew install xcodegen cmake meson ninja nasm pkg-config
bash scripts/build-ios-swiftui.sh
```

Результат: неподписанный `platform/ios-swiftui/AniLot.ipa`. `WITH_SIM=1` добавляет сборку для симулятора.
</details>

## ⚙ Настройка

### Shikimori

1. Создайте OAuth-приложение на [shikimori.io/oauth/applications](https://shikimori.io/oauth/applications) с именем **AniLot**.
2. В поле **Redirect URI** укажите оба адреса, каждый с новой строки:
   ```text
   http://127.0.0.1:53682/callback
   anilot://shikimori
   ```
3. Вставьте Client ID в «Настройки → Shikimori» (Client Secret — только если Shikimori его выдал).
4. Нажмите **Войти через Shikimori**.

Импорт публичного списка по нику работает без OAuth. Для любой синхронизации нужен вход в Anixart.

### Переменные окружения и данные

Полный список переменных, расположение файлов и диагностика — в [CONFIGURATION.md](docs/CONFIGURATION.md).

| Система | Каталог данных |
| --- | --- |
| Linux | `$XDG_DATA_HOME/anilot` или `~/.local/share/anilot` |
| Windows | `%APPDATA%\AniLot` |
| macOS | `~/Library/Application Support/AniLot` |
| Android / iOS | Приватный каталог приложения |

## 🧩 Архитектура

```mermaid
flowchart TD
    D["🖥 Desktop · GPUI<br/>anilot-app"] --> C["anilot-core<br/>API, источники, загрузки"]
    D --> P["anilot-player<br/>libmpv"]
    A["🤖 Android · Compose"] --> F["platform/ffi<br/>UniFFI"]
    I["📱 iOS · SwiftUI"] --> F
    F --> C
    F --> P
    P --> C
```

```text
crates/anilot-core      Anixart API, источники, торренты, загрузки, Shikimori
crates/anilot-player    движок libmpv и нативный вывод видео
crates/anilot-app       настольный интерфейс GPUI
platform/ffi            мост UniFFI (отдельный Cargo workspace)
platform/android-compose, platform/ios-swiftui
scripts/                сборка и упаковка
docs/                   техническая документация
```

## ✅ Тесты и CI

```bash
cargo test -p anilot-core
cargo test -p anilot-player --features testing
cargo test --manifest-path platform/ffi/Cargo.toml
```

CI собирает все платформы. Релиз по тегу `vMAJOR.MINOR.PATCH[-suffix]` публикуется, только если успешны **все** задания и на месте все артефакты, включая Android и iOS. Зелёный CI не заменяет проверку на реальных устройствах и GPU — см. [HARDWARE_TEST_PLAN.md](docs/HARDWARE_TEST_PLAN.md).

## 🚧 Известные ограничения

- Сторонние API и плееры могут меняться и переставать работать.
- TorrServer скачивается без проверки SHA-256.
- Настроек торрентов на Android и iOS нет. На iOS встроенный запуск TorrServer не поддерживается; на Android запуск скачанного файла может блокировать система.
- iOS PiP не реализован; Android PiP не проверен на широком наборе устройств.
- Обложку коллекции загрузить пока нельзя.
- Нет универсального APK и AAB; 32-битные ABI тестировались меньше.
- Обновления только проверяются — приложение их не устанавливает.

## 🔐 Безопасность

Пароли Anixart шифруются AES-256-GCM, но ключ `secret.key` лежит в том же каталоге, что и `store.json`. Не передавайте эти файлы никому. Подробнее — [SECURITY.md](SECURITY.md).

## 🤝 Участие в проекте

См. [CONTRIBUTING.md](CONTRIBUTING.md). История изменений — [CHANGELOG.md](CHANGELOG.md).

## 📄 Лицензия

Код AniLot — под [MIT](LICENSE). У libmpv, FFmpeg, MPVKit, Anime4K и иконок [Lucide](https://lucide.dev) свои лицензии: [THIRD_PARTY.md](docs/THIRD_PARTY.md). В macOS `.dmg` вложена libmpv из Homebrew, она может содержать GPL-компоненты — учитывайте это при распространении.
