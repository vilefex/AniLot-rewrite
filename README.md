<p align="right"><b>English</b> · <a href="README.ru.md">Русский</a></p>

<p align="center">
  <img src="repo/app_icon.png" width="128" alt="AniLot logo">
</p>

<h1 align="center">AniLot</h1>

<p align="center">
  <b>Unofficial Anixart client for desktop and mobile</b><br>
  Shared Rust core · native UI · built-in libmpv player
</p>

<p align="center">
  <a href="https://github.com/vilefex/AniLot-rewrite/actions/workflows/ci.yml"><img src="https://github.com/vilefex/AniLot-rewrite/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI"></a>
  <img src="https://img.shields.io/badge/version-0.1.0-FF8A1F" alt="Version 0.1.0">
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
  <a href="#-features">Features</a> ·
  <a href="#-download">Download</a> ·
  <a href="#-building-from-source">Build</a> ·
  <a href="#-setup">Setup</a> ·
  <a href="#-architecture">Architecture</a> ·
  <a href="docs/README.md">Docs (Russian)</a>
</p>

---

> [!NOTE]
> AniLot is a third-party project. It is not affiliated with Anixart, Shikimori or any other service mentioned here. The Anixart API is unofficial and may change at any time.

## ✨ Features

<table>
<tr>
<td width="50%" valign="top">

### 🔎 Catalog
- Home, recommendations, categories and schedule
- Search with history, random release
- Release page with screenshots, related and similar titles
- **Collections**: public, own and favorites, with create and edit

</td>
<td width="50%" valign="top">

### 👥 Account and social
- Lists, favorites, ratings, history
- Comments on releases, collections and feed posts
- Feed, channels, articles
- Profiles, friends and friend search

</td>
</tr>
<tr>
<td valign="top">

### ▶️ Player
- Built-in libmpv, no WebView
- Up to 2160p, audio tracks and subtitles
- AniSkip opening and ending skip
- Anime4K shaders, resume position

</td>
<td valign="top">

### 📦 Sources and downloads
- Anixart dubs plus external catalogs
- Torrents through TorrServer
- Download queue with HLS and AES-128
- Two-way list exchange with Shikimori

</td>
</tr>
</table>

Dark and light themes, any accent color (orange `#FF8A1F` by default), seven main settings sections; desktop also has a torrent settings screen.

### Video sources

| Group | Supported |
| --- | --- |
| Anixart players | Kodik, Libria / AniLiberty, Sibnet, Studio MIR, Rutube, VK Video, OK.ru, Mail.ru, Myvi, AllVideo, SovetRomantica, Collaps, Kinescope |
| External catalogs | AnimeLib, AnimeVost, SameBand, YummyAnime (CVH and Aksor) |
| Torrents | AniLibria, Rutor, Nyaa; RuTracker, Kinozal and others through Prowlarr |
| Direct links | HLS, MP4, MKV, WebM, MOV |

A handler does not guarantee that a site works today. DRM, SAMPLE-AES and Alloha are not supported. Details: [SOURCES.md](docs/SOURCES.md).

> [!WARNING]
> **Torrents are enabled by default.** On first playback of such a source, desktop AniLot downloads TorrServer from its official releases and runs it on `127.0.0.1`. The checksum of the downloaded file is **not verified yet**. BitTorrent exposes your IP address to other peers. Disable with `ANILOT_TORRENTS=0` or in Settings → Torrents. See [TORRENTS.md](docs/TORRENTS.md).

## 📥 Download

Builds are published on [**Releases**](https://github.com/vilefex/AniLot-rewrite/releases) for `v*` tags.

| Platform | File | Notes |
| --- | --- | --- |
| Windows x86_64 | `anilot-windows-x86_64.zip` | `libmpv-2.dll` included |
| Linux x86_64 | `anilot-linux-x86_64.tar.gz` | Requires the system libmpv package |
| macOS Apple Silicon | `anilot-macos-apple-silicon.dmg` | Ad-hoc signed, not notarized |
| macOS Intel | `anilot-macos-intel.dmg` | Same |
| Android 8.0+ | `anilot-android-arm64-v8a.apk` | Fits most phones; also `armeabi-v7a`, `x86_64`, `x86` |
| iOS 16+ | `AniLot.ipa` | **Unsigned**, sign before installing |

<details>
<summary><b>macOS refuses to open the app</b></summary>

Right-click `AniLot.app` → **Open**, or run:

```bash
xattr -dr com.apple.quarantine /Applications/AniLot.app
```
</details>

## 🛠 Building from source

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

Requires Rust stable (MSVC), Visual Studio Build Tools with C++, and the Windows SDK.

```powershell
cargo build --release -p anilot-app
```

Put a compatible LGPL build of `libmpv-2.dll` next to `target\release\anilot.exe`.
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

Requires JDK 17, Gradle 8.9, Android Platform 34, Build Tools 34.0.0, NDK 26.1.10909125, Rust, `cargo-ndk`, Ninja, NASM, Meson 1.3+, Autoconf, Automake, Libtool.

```bash
rustup target add aarch64-linux-android
cargo install cargo-ndk --locked
export ANDROID_SDK_ROOT="$ANDROID_HOME"
export ANDROID_NDK_HOME="$ANDROID_HOME/ndk/26.1.10909125"
bash scripts/build-android-compose.sh
```

`ANDROID_ABI` selects the architecture (`arm64-v8a` by default), `ANDROID_BUILD=debug` builds a debug APK. Output: `platform/android-compose/app/build/outputs/apk/release/app-release.apk`. Signing: [RELEASE_SIGNING.md](docs/RELEASE_SIGNING.md).
</details>

<details>
<summary><b>📱 iOS</b></summary>

macOS with Xcode 15+ only.

```bash
rustup target add aarch64-apple-ios
brew install xcodegen cmake meson ninja nasm pkg-config
bash scripts/build-ios-swiftui.sh
```

Output: unsigned `platform/ios-swiftui/AniLot.ipa`. `WITH_SIM=1` adds a simulator build.
</details>

## ⚙ Setup

### Shikimori

1. Create an OAuth application named **AniLot** at [shikimori.io/oauth/applications](https://shikimori.io/oauth/applications).
2. Put both addresses into **Redirect URI**, one per line:
   ```text
   http://127.0.0.1:53682/callback
   anilot://shikimori
   ```
3. Paste the Client ID into Settings → Shikimori (Client Secret only if Shikimori shows one).
4. Press **Sign in with Shikimori**.

Importing a public list by nickname works without OAuth. Any synchronization requires an Anixart sign-in.

### Environment variables and data

The full variable list, file locations and troubleshooting are in [CONFIGURATION.md](docs/CONFIGURATION.md).

| System | Data directory |
| --- | --- |
| Linux | `$XDG_DATA_HOME/anilot` or `~/.local/share/anilot` |
| Windows | `%APPDATA%\AniLot` |
| macOS | `~/Library/Application Support/AniLot` |
| Android / iOS | Private application directory |

## 🧩 Architecture

```mermaid
flowchart TD
    D["🖥 Desktop · GPUI<br/>anilot-app"] --> C["anilot-core<br/>API, sources, downloads"]
    D --> P["anilot-player<br/>libmpv"]
    A["🤖 Android · Compose"] --> F["platform/ffi<br/>UniFFI"]
    I["📱 iOS · SwiftUI"] --> F
    F --> C
    F --> P
    P --> C
```

```text
crates/anilot-core      Anixart API, sources, torrents, downloads, Shikimori
crates/anilot-player    libmpv engine and native video output
crates/anilot-app       GPUI desktop interface
platform/ffi            UniFFI bridge (separate Cargo workspace)
platform/android-compose, platform/ios-swiftui
scripts/                build and packaging
docs/                   technical documentation (Russian)
```

## ✅ Tests and CI

```bash
cargo test -p anilot-core
cargo test -p anilot-player --features testing
cargo test --manifest-path platform/ffi/Cargo.toml
```

CI builds every platform. A `vMAJOR.MINOR.PATCH[-suffix]` tag is released only when **all** jobs succeed and every artifact exists, Android and iOS included. A green CI does not replace testing on real devices and GPUs, see [HARDWARE_TEST_PLAN.md](docs/HARDWARE_TEST_PLAN.md).

## 🚧 Known limitations

- Third-party APIs and players can change or stop working.
- TorrServer is downloaded without SHA-256 verification.
- Android and iOS have no torrent settings. Bundled TorrServer launch is not supported on iOS; Android may block running a downloaded binary.
- iOS PiP is not implemented; Android PiP lacks broad device testing.
- Collection covers cannot be uploaded yet.
- No universal APK or AAB; 32-bit ABIs are less tested.
- Updates are only checked, never installed automatically.

## 🔐 Security

Anixart passwords are encrypted with AES-256-GCM, but the `secret.key` file sits in the same directory as `store.json`. Never share these files. See [SECURITY.md](SECURITY.md).

## 🤝 Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Changes are listed in [CHANGELOG.md](CHANGELOG.md).

## 📄 License

AniLot source code is [MIT](LICENSE). libmpv, FFmpeg, MPVKit, Anime4K and the [Lucide](https://lucide.dev) icons have their own licenses: [THIRD_PARTY.md](docs/THIRD_PARTY.md). The macOS `.dmg` bundles Homebrew libmpv, which may contain GPL components; review this before redistributing.
