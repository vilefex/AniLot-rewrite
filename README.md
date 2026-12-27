[English](README.md) | [Русский](README.ru.md)

<p align="center">
  <img src="repo/app_icon.png" width="112" alt="AniLot logo">
</p>

<h1 align="center">AniLot</h1>

<p align="center">
  <strong>Unofficial cross-platform Anixart client built with Rust</strong>
</p>

<p align="center">
  <a href="https://github.com/vilefex/AniLot-rewrite/actions/workflows/ci.yml">
    <img src="https://github.com/vilefex/AniLot-rewrite/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI">
  </a>
  <img src="https://img.shields.io/badge/Rust-2021-orange?logo=rust" alt="Rust 2021">
  <a href="LICENSE">
    <img src="https://img.shields.io/github/license/vilefex/AniLot-rewrite" alt="MIT License">
  </a>
  <img src="https://img.shields.io/badge/version-0.1.0-informational" alt="Version 0.1.0">
</p>

<p align="center">
  <a href="#overview">Overview</a> ·
  <a href="#features">Features</a> ·
  <a href="#platforms">Platforms</a> ·
  <a href="#building">Build</a> ·
  <a href="#architecture">Architecture</a> ·
  <a href="#testing-and-ci">Tests and CI</a>
</p>

AniLot is an unofficial client for the Anixart anime catalog. It combines discovery, personal lists, social features, episode downloads, Shikimori synchronization and an integrated video player in one application.

The project uses a shared Rust core and a native UI on each platform:

- **Windows, Linux and macOS:** Rust + GPUI.
- **Android:** Kotlin + Jetpack Compose.
- **iOS:** Swift + SwiftUI.
- **Shared application logic and playback:** Rust crates, with UniFFI connecting the mobile clients to Rust.

> **Project status:** actively developed. The repository contains desktop and mobile applications, platform build scripts, tests and GitHub Actions workflows. A successful CI build does not replace testing on every physical device or GPU configuration; the remaining platform-specific caveats are listed below.

AniLot is a third-party project. It is not an official Anixart or Shikimori application and is not affiliated with either service.

## Contents

- [Overview](#overview)
- [Features](#features)
  - [Discovery, catalog and search](#discovery-catalog-and-search)
  - [Accounts, lists and social features](#accounts-lists-and-social-features)
  - [Built-in video player](#built-in-video-player)
  - [Video sources and subtitles](#video-sources-and-subtitles)
  - [AniSkip](#aniskip)
  - [Shikimori synchronization](#shikimori-synchronization)
  - [Episode downloads](#episode-downloads)
  - [Images, networking and cache](#images-networking-and-cache)
  - [Appearance and settings](#appearance-and-settings)
- [Platforms](#platforms)
- [Building](#building)
  - [Desktop](#desktop)
  - [Android](#android)
  - [iOS](#ios)
- [Shikimori setup](#shikimori-setup)
- [Configuration and application data](#configuration-and-application-data)
- [Architecture](#architecture)
- [Testing and CI](#testing-and-ci)
- [Known limitations](#known-limitations)
- [Security and privacy](#security-and-privacy)
- [License and third-party software](#license-and-third-party-software)

---

## Overview

AniLot has three UI applications over a shared domain layer. The desktop application calls the core and player crates directly. Android and iOS use native interfaces and access the same Rust functionality through the UniFFI bridge in <code>platform/ffi</code>. The mobile apps do not use the old GPUI Mobile prototype.

The main components are:

| Component | Responsibility |
| --- | --- |
| <code>anilot-core</code> | Anixart API, models, authentication, storage, stream resolution, downloads, image processing, AniSkip and Shikimori |
| <code>anilot-player</code> | libmpv playback engine, playback state, commands, events, subtitles, quality selection, shaders and playback-position handling |
| <code>anilot-app</code> | GPUI desktop application and desktop player UI |
| <code>platform/ffi</code> | UniFFI API for native apps, plus native video-surface integration |
| <code>platform/android-compose</code> | Android Jetpack Compose application |
| <code>platform/ios-swiftui</code> | iOS SwiftUI application |

The root Cargo workspace contains the three Rust crates under <code>crates/</code>. The UniFFI bridge has its own manifest and is built separately. Android and iOS are separate native projects.

## Features

### Discovery, catalog and search

- Home screen with featured and discovery sections.
- Recommendations, including personalized recommendations where the API provides them.
- Catalog categories for ongoing, announced, completed, popular titles, movies and OVA.
- Episode broadcast schedule and random-title discovery.
- Paginated search and locally stored search history.
- Release details with synopsis, poster, genres, studio, year, status, rating and episode information.
- Release screenshots with an in-app image gallery.
- Related and similar releases.
- Release comments, ratings, favorites and video entries when available from the service.
- **Collections** (desktop, Android, iOS): the **Collections** tile on the home screen opens the collections list (all with sorting and search, mine, favorites), a collection page with its anime, comments (replies, likes, spoilers) and favorites, plus creating, editing and deleting your own collections. Uploading a collection cover is not implemented yet.

The exact catalog data and available sections depend on the upstream Anixart API.

### Accounts, lists and social features

AniLot uses Anixart accounts for personal actions. After signing in, the application supports:

- Watching, planned, completed, on-hold and dropped list statuses.
- Favorites and watch history.
- Adding ratings and comments to releases.
- Marking individual episodes or all episodes as watched.
- Remembered accounts and session recovery when a saved session expires.
- Profiles with statistics, lists, ratings, friends and friend requests.
- The Anixart feed, including subscriptions and latest articles.
- Channels, article pages, comments and article votes.

On mobile, the bottom navigation is compact: less frequently used destinations such as Profile, Downloads and Settings are grouped under **More**.

### Built-in video player

The default player is AniLot's integrated **libmpv** player. It plays supported streams inside the application rather than opening a WebView or embedding a web player.

The playback engine is implemented in <code>crates/anilot-player</code> and shared by the desktop and mobile applications:

| Platform | Video output |
| --- | --- |
| Windows | Native Win32 underlay below the transparent GPUI window; libmpv owns D3D11 output |
| Linux X11 | Native X11 underlay below the transparent GPUI window; libmpv owns X11/EGL output |
| Linux Wayland | `wl_subsurface` below GPUI; libmpv render API writes to an EGL sink |
| macOS | libmpv render API writes NV12 to IOSurface/CVPixelBuffer; GPUI presents the surface |
| Android | libmpv renders to a native <code>SurfaceView</code> managed by the Compose player activity |
| iOS | libmpv renders through MPVKit to a <code>CAMetalLayer</code> hosted by SwiftUI |

The player includes:

- Play, pause, seek, relative seek and frame stepping.
- Playback speed, volume and mute controls.
- Audio, video and subtitle track selection.
- External subtitle tracks and subtitle delay, size, language and display settings.
- Stream quality selection when the source exposes multiple variants.
- Playback position save and restore.
- Automatic episode progression and watched-threshold handling.
- Configurable retry behavior after playback errors.
- AniSkip markers and automatic opening, ending and recap skipping.
- Built-in GLSL shader profiles, including Anime4K, plus custom shader paths and profiles.
- Hardware decoding where the platform and selected libmpv build support it.

Desktop video does not use one universal in-memory path. Windows and X11 use a native video window below the transparent GPUI window; Wayland uses a `wl_subsurface` and EGL sink; macOS presents an IOSurface-backed `CVPixelBuffer` in the GPUI scene. The UI controls are composed above the video. If a native plane cannot be created or later fails, AniLot falls back to the in-memory `vo=libmpv` path. `ANILOT_SOFTWARE_VIDEO=1` forces that fallback for diagnosis. The memory path may use an off-screen OpenGL renderer for GLSL shaders; if it is unavailable, playback can continue with software rendering and without GLSL. Copy-based hardware decoding is used when frames must be transferred through memory.

On Android, the player uses a native surface and includes Picture-in-Picture (PiP) handling in the application code. PiP behavior still needs physical-device validation across Android versions and vendor implementations. **iOS PiP is not implemented.**

External players remain available as a fallback or user-selected option:

| Platform | External options |
| --- | --- |
| Windows / Linux / macOS | mpv, VLC, system handler, copy link |
| Android | mpv-android, VLC, system chooser, copy link |
| iOS | VLC, Outplayer, nPlayer, system share/open options, copy link |

External applications have different capabilities. In particular, AniLot cannot receive full playback state and position updates from every external player.

More implementation and verification detail is available in [docs/PLAYER_ARCHITECTURE.md](docs/PLAYER_ARCHITECTURE.md).

### Video sources and subtitles

AniLot resolves an episode's source page into direct media URLs and quality variants when the provider permits it. The current resolver code includes handlers for:

- **Kodik** — player-page parsing and stream extraction.
- **Libria / AniLiberty** — API and player-page resolution, with multiple service endpoints.
- **Sibnet** — embedded video URL extraction.
- **Studio MIR (TSM), Rutube, VK Video, OK.ru, Mail.ru, Myvi, AllVideo, SovetRomantica, Collaps, Kinescope, Aksor, CVH** — dedicated handlers in `providers.rs`.
- **Generic providers** — discovery of direct media URLs and common player configuration formats.
- **Direct media and HLS** — MP4, WebM and HLS playlist URLs, including variant playlists where available.

**Additional catalogs.** **AnimeLib**, **AnimeVost**, **SameBand** and **YummyAnime** (CVH, Aksor) are merged into the dubbing/source lists from Anixart automatically, so they appear on desktop, Android and iOS without UI changes. Alloha is not supported because it only plays inside a browser. See [docs/SOURCES.md](docs/SOURCES.md) (in Russian) for details; set `ANILOT_EXTERNAL_SOURCES=0` to disable.

Some providers require HTTP headers such as <code>Referer</code> or <code>User-Agent</code>. AniLot carries the required headers into the integrated player and the supported external-player integrations.

Subtitle discovery covers HTML <code>&lt;track&gt;</code> elements and common PlayerJS / JSON player configurations. The subtitle parser supports SubRip (<code>.srt</code>), WebVTT (<code>.vtt</code>) and ASS/SSA (<code>.ass</code>, <code>.ssa</code>) tracks. Actual streams, subtitle languages and quality variants depend on each provider and can change without notice.

### Torrents

[](#torrents)

Torrents from **AniLibria, Rutor, Nyaa** and, through Prowlarr, **RuTracker, Kinozal** and other indexers are merged into the dubbing/source lists. For each episode the best release is chosen by resolution first, then bitrate and source (Remux, BD, WEB-DL…), and only then by seeders; up to three releases are kept as fallbacks. Playback goes through **TorrServer**: a private instance is downloaded from the official releases on first use, listens on `127.0.0.1` only and is tuned for maximum bitrate (1 GB read cache, 95 % read-ahead); an existing server can be configured instead. See [docs/TORRENTS.md](docs/TORRENTS.md) (in Russian) for details. Kodik also gets a hidden 1080p variant, added only after its manifest has been verified.

### AniSkip

AniSkip supplies opening, ending and recap time ranges for supported anime episodes.

Anixart release IDs are not AniSkip IDs. AniLot matches an Anixart release with a Shikimori entry, resolves its MyAnimeList (MAL) ID and then queries the AniSkip API. Matching considers titles, release year and episode count; ambiguous candidates are not selected arbitrarily. Resolved IDs and markers are cached locally.

The integrated player can use these markers for automatic skipping. External-player behavior depends on the player: desktop mpv has a bundled AniLot Lua integration, while other players may only accept a start position or may not expose playback events to AniLot.

### Shikimori synchronization

AniLot supports importing and exporting list information between Anixart and Shikimori:

- **Import:** reads a public Shikimori list by nickname. Shikimori OAuth is not required for public-list import.
- **Export:** uses Shikimori OAuth2 authorization and the configured Client ID / Client Secret.
- **Progress:** watched-episode progress can be synchronized along with list statuses when the progress option is enabled.
- **Matching:** title, year, episode count and MAL identifiers are used to reduce incorrect matches.
- **Reporting:** the UI displays operation progress and provides a completion report.

An Anixart account must be signed in before synchronization can be started. Export requires a connected Shikimori account.

### Episode downloads

Episodes can be queued from the release page. The download manager provides:

- A background queue that does not block the UI.
- Up to **two episode downloads at a time**.
- Up to **four parallel workers** for HLS segments within a download.
- Progress reporting, cancellation and retry of failed jobs.
- Grouping of downloaded episodes by release title.
- Download quality: ask on every download (the list shows the qualities the episode really has) or a fixed quality from 2160p (4K) down to 360p / Auto.
- Downloaded files open in the player the system has set as default for video (on iOS — the system "Open in…" menu); the in-app player choice can be used instead.

The downloader supports direct MP4/WebM files and HLS playlists. Interrupted direct-file downloads can resume using HTTP <code>Range</code> requests when the server supports them. HLS segments are retried and assembled into a local file. AES-128 HLS encryption is decrypted during download. fMP4 playlists are saved with an MP4 extension; MPEG-TS playlists are saved as TS.

**DRM and HLS SAMPLE-AES are not supported.** A provider's URL may also expire or become unavailable while a download is in progress.

### Images, networking and cache

Images use a separate request path so that a slow poster CDN does not unnecessarily block API requests or sign-in.

The image-loading fallback sequence includes:

1. Converting legacy HTTP and protocol-relative image URLs to HTTPS.
2. Trying an alternative request profile.
3. Retrying an original HTTP URL when the HTTPS endpoint is not usable.
4. Trying a configured image proxy and the built-in public proxy fallbacks when proxy fallback is enabled.
5. Validating and decoding the response before caching it.
6. Downscaling poster images before storing cached thumbnails.

The thumbnail downscaling limit is 560 pixels on the longest side. The image cache can be cleared from Settings. A custom proxy template can be supplied with the <code>{url}</code> placeholder.

The Anixart API client can probe available API mirrors, remember a responsive endpoint and try another endpoint after a connection failure. Separate HTTP agents are used for API requests, image requests and long-running downloads so their timeout policies do not interfere with each other.

### Appearance and settings

- Dark and light themes.
- Any accent color (colour picker or HEX); the default accent is orange. Text on accent fills switches between dark and white automatically.
- Settings are grouped into seven sections on every platform: Account, Appearance, Playback, Downloads, Network & cache, Shikimori, About & updates.
- Built-in or external player selection.
- Preferred playback quality (up to 2160p) and playback speed.
- Audio and subtitle preferences.
- AniSkip, automatic skipping and automatic next episode.
- Playback-position save/restore and watched-state options.
- Network and image-proxy settings.
- Cache cleanup.
- Shikimori credentials and synchronization options.
- Optional GitHub Release update checking.

## Platforms

| Platform | UI | Architecture / target | Current build output |
| --- | --- | --- | --- |
| Windows | GPUI | x86_64 | Desktop ZIP with <code>anilot.exe</code> and <code>libmpv-2.dll</code> |
| Linux | GPUI | x86_64 | Desktop TAR.GZ; system libmpv is required |
| macOS | GPUI | Apple Silicon (arm64) and Intel (x86_64) | Two <code>.dmg</code> images with <code>AniLot.app</code>; libmpv and its dependencies are bundled |
| Android | Jetpack Compose | ARM <code>arm64-v8a</code> / <code>armeabi-v7a</code>, x86 <code>x86_64</code> / <code>x86</code>; min SDK 26 | Signed release APK per ABI |
| iOS | SwiftUI | ARM64; iOS 16.0+ | Unsigned IPA |

macOS CI builds two separate images: <code>anilot-macos-apple-silicon.dmg</code> (arm64) and <code>anilot-macos-intel.dmg</code> (x86_64). The app is ad-hoc signed (no Apple Developer ID), so on first launch use right-click → Open. Local desktop builds use the host Rust target.

Android and iOS have dedicated build jobs in the same CI workflow. The latest workflow run can be checked on the [Actions page](https://github.com/vilefex/AniLot-rewrite/actions).

## Building

### Requirements

- Rust stable toolchain and Cargo.
- Git.
- Platform-specific compiler, SDK and native dependencies.
- Internet access for downloading Rust crates and pinned media dependencies.

The root workspace contains <code>anilot-core</code>, <code>anilot-player</code> and <code>anilot-app</code>. The mobile UniFFI bridge and native projects are built separately.

Clone the repository:

~~~bash
git clone https://github.com/vilefex/AniLot-rewrite.git
cd AniLot-rewrite
~~~

### Desktop

#### Linux

Install the system libraries used by GPUI and the runtime libmpv library. On Ubuntu 24.04, the CI dependency set is:

~~~bash
sudo apt update
sudo apt install -y \
  libmpv2 libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev \
  libxcb1-dev libx11-xcb-dev libvulkan-dev libfontconfig-dev \
  libasound2-dev libssl-dev pkg-config clang cmake
~~~

Build and run:

~~~bash
cargo build --release -p anilot-app
cargo run --release -p anilot-app
~~~

The Linux release archive does not bundle libmpv. Install the matching shared libmpv runtime package from your distribution.

#### Windows

Install:

- Rust stable with the MSVC toolchain.
- Visual Studio Build Tools with the C++ build tools.
- Windows SDK.

Build the application:

~~~powershell
cargo build --release -p anilot-app
~~~

The executable is <code>target/release/anilot.exe</code>. The application loads <code>libmpv-2.dll</code> dynamically. The CI ZIP includes this DLL next to the executable; a local build must also be provided with a compatible LGPL libmpv DLL.

#### macOS

Install the Xcode Command Line Tools and libmpv:

~~~bash
xcode-select --install
brew install mpv
~~~

Build and run:

~~~bash
cargo build --release -p anilot-app
cargo run --release -p anilot-app
~~~

The macOS CI images (<code>.dmg</code>, Apple Silicon and Intel) contain <code>AniLot.app</code> with libmpv and its Homebrew dependencies in <code>Contents/Frameworks</code>. To build one locally: <code>brew install mpv dylibbundler</code>, <code>cargo build --release -p anilot-app</code>, then <code>bash scripts/package-macos-dmg.sh target/release/anilot AniLot.dmg</code>.

### Android

The active Android application is the **Jetpack Compose** project under <code>platform/android-compose</code>. It uses the Rust core through <code>platform/ffi</code> and includes the native libmpv player.

Required tools:

- Android SDK and Android NDK.
- Android Platform 34 and Build Tools 34.0.0 (the versions used by CI).
- Android NDK 26.1.10909125 (the version used by CI).
- JDK 17.
- Gradle 8.9.
- Rust stable and the <code>aarch64-linux-android</code> target.
- <code>cargo-ndk</code>, Ninja, NASM, Meson 1.3 or newer, Autoconf, Automake and Libtool.

Install the Rust target and cargo-ndk:

~~~bash
rustup target add aarch64-linux-android
cargo install cargo-ndk --locked
~~~

Set the SDK/NDK environment variables and run the build script. Adjust the NDK version if your local installation differs:

~~~bash
export ANDROID_SDK_ROOT="$ANDROID_HOME"
export ANDROID_NDK_HOME="$ANDROID_HOME/ndk/26.1.10909125"
bash scripts/build-android-compose.sh
~~~

The script generates Kotlin UniFFI bindings, builds the pinned Android libmpv dependencies and Anime4K shaders, compiles the Rust FFI library and runs Gradle. The Rust NDK configured for CI and the NDK used internally by the pinned mpv-android build scripts can differ; the script checks that the packaged <code>libc++_shared.so</code> exports the symbols required by libmpv.

The ABI is chosen with <code>ANDROID_ABI</code> (<code>arm64-v8a</code> by default, also <code>armeabi-v7a</code>, <code>x86_64</code>, <code>x86</code>); one run produces one APK for that ABI. <code>ANDROID_BUILD=debug</code> builds a debug APK instead of the default release one.

Output:

<code>platform/android-compose/app/build/outputs/apk/release/app-release.apk</code>

The release APK is signed with the key from <code>ANILOT_KEYSTORE</code>, <code>ANILOT_KEYSTORE_PASSWORD</code>, <code>ANILOT_KEY_ALIAS</code>, <code>ANILOT_KEY_PASSWORD</code>; without them the local build falls back to the Android debug key. See [docs/RELEASE_SIGNING.md](docs/RELEASE_SIGNING.md).

### iOS

The active iOS application is the **SwiftUI** project under <code>platform/ios-swiftui</code>. It uses Rust through UniFFI and links the MPVKit/libmpv framework for playback.

Required tools:

- macOS with Xcode 15 or later.
- Xcode Command Line Tools.
- Rust stable and the <code>aarch64-apple-ios</code> target.
- XcodeGen.
- CMake, Meson, Ninja, NASM and pkg-config for the media dependency build.

Install the Rust target and XcodeGen:

~~~bash
rustup target add aarch64-apple-ios
brew install xcodegen cmake meson ninja nasm pkg-config
~~~

Run the build script:

~~~bash
bash scripts/build-ios-swiftui.sh
~~~

The script generates Swift UniFFI bindings, builds the Rust static library, builds the pinned MPVKit/libmpv dependency and shaders, generates the Xcode project and packages the application. <code>WITH_SIM=1</code> enables an additional simulator slice in the supported local build scenario; the standard CI artifact is an arm64 device IPA.

Output:

<code>platform/ios-swiftui/AniLot.ipa</code>

The generated IPA is **unsigned**. It must be signed with an appropriate certificate and provisioning profile before normal installation on a device. The active SwiftUI project sets iOS 16.0 as its deployment target.

## Shikimori setup

To export Anixart list information to Shikimori:

1. Create an OAuth application on the [Shikimori OAuth applications page](https://shikimori.io/oauth/applications). Name it **AniLot** (Shikimori requires the `User-Agent` to match the application name).
2. Open **Settings → Shikimori** in AniLot and press **Copy both addresses**. Paste the copied text into the application's **Redirect URI** field, one address per line:

   ```
   http://127.0.0.1:53682/callback
   anilot://shikimori
   ```

   The first address is used by the desktop client (AniLot receives the code with a built-in local server), the second one by Android and iOS (the link opens the app). Registering both lets one Client ID work on every device. The old `urn:ietf:wg:oauth:2.0:oob` address is no longer used: Shikimori now requires an exact redirect URI.
3. Copy the Client ID into AniLot. Client Secret is only needed if Shikimori shows one; leave it empty for a public application.
4. Press **Sign in with Shikimori** and confirm access in the browser. AniLot finishes the sign-in by itself (PKCE S256 and `state` are used).
5. If the browser does not return to AniLot, copy the address from its address bar (or the code from the page) and paste it into the code field.

To **import a public list**, enter the Shikimori nickname and start the import; Shikimori OAuth is not required for public data. Anixart sign-in is still required.

To **export a list**, complete Shikimori authorization first. The progress synchronization option controls whether watched episode counts are exported along with list statuses.

## Configuration and application data

### Environment variables

| Variable | Purpose |
| --- | --- |
| <code>ANILOT_UPDATE_REPO</code> | Build-time GitHub repository in <code>owner/name</code> format for checking the latest GitHub Release |
| <code>ANILOT_IMAGE_PROXY</code> | Custom image proxy URL template; use <code>{url}</code> as the encoded source URL placeholder |
| <code>ANILOT_DATA_DIR</code> | Overrides the application data directory |
| <code>ANILOT_SHIKIMORI_BASE</code> | Shikimori mirror/base URL to try before built-in endpoints |
| <code>ANILOT_EXTERNAL_SOURCES=0</code> | Disables merging AnimeLib, AnimeVost, SameBand and YummyAnime results into Anixart episode lists |
| <code>ANILOT_TORRENTS=0</code> | Disables torrent sources entirely |
| <code>ANILOT_TORRSERVER_URL</code> | TorrServer address (default: private instance on 127.0.0.1:8090) |
| <code>ANILOT_PROWLARR_URL</code>, <code>ANILOT_PROWLARR_KEY</code> | Prowlarr address and API key (RuTracker, Kinozal and other indexers) |
| <code>ANILOT_LIBMPV_DIR</code> | Additional directory to search for the dynamically loaded libmpv library |
| <code>ANILOT_SOFTWARE_VIDEO=1</code> | Disables desktop native video planes and forces the in-memory video fallback |
| <code>ANILOT_X11_UNDERLAY</code> | X11 video underlay mode: <code>managed</code> (window-manager-managed window below the app; automatic on Mutter/GNOME) or <code>override</code> (override-redirect window) |

Update checking is enabled at build time by setting <code>ANILOT_UPDATE_REPO</code>. For example:

~~~bash
ANILOT_UPDATE_REPO=vilefex/AniLot-rewrite cargo build --release -p anilot-app
~~~

The CI workflow sets this variable to the repository being built. The update checker reports the latest GitHub Release and links to an appropriate asset; it does **not** download or install updates automatically. The Updates section is hidden when no update repository was configured at build time.

### Local data

Settings, account/session data, cached metadata, playback positions, download records and other local state are stored in the application data directory.

Default locations:

| System | Directory |
| --- | --- |
| Linux | <code>$XDG_DATA_HOME/anilot</code> or <code>~/.local/share/anilot</code> |
| Windows | <code>%APPDATA%\AniLot</code> |
| macOS | <code>~/Library/Application Support/AniLot</code> |
| Android / iOS | Platform-specific private application data |

The primary storage file is <code>store.json</code>. The saved Anixart password encryption key is stored separately as <code>secret.key</code> in the same private application data directory.

## Architecture

### Repository layout

~~~text
AniLot-rewrite/
├── Cargo.toml / Cargo.lock
├── crates/
│   ├── anilot-core/          # Anixart API, sources, storage and integrations
│   ├── anilot-player/        # libmpv engine and native video planes
│   └── anilot-app/           # GPUI desktop application
├── platform/
│   ├── ffi/                  # separate UniFFI workspace and native surface bridges
│   ├── android-compose/      # Android Jetpack Compose application
│   └── ios-swiftui/          # iOS SwiftUI application
├── scripts/
│   ├── build-android-compose.sh
│   ├── build-ios-swiftui.sh
│   └── build-mpv/            # pinned media dependency build scripts
├── docs/                     # architecture, player, mobile, sources, routes and licensing
├── assets/
└── .github/workflows/ci.yml
~~~

The tree above lists the active projects. The former <code>platform/android</code>, <code>platform/ios</code> and <code>platform/mobile</code> GPUI Mobile prototype paths are not present in the current <code>main</code> tree; do not use them in build instructions.

### Rust core: <code>anilot-core</code>

The core is independent of the UI framework. Its modules cover:

| Module | Responsibility |
| --- | --- |
| <code>anixart/</code> | Anixart API client, authentication, endpoint handling and response models |
| <code>http.rs</code> | HTTP clients with separate timeout/retry behavior for API, image and download workloads |
| <code>sources.rs</code> | Source-page parsing and direct stream resolution |
| <code>hls.rs</code> | HLS playlist and quality-variant parsing |
| <code>subtitles.rs</code> | Subtitle discovery and parsing |
| <code>download.rs</code> | Download queue worker logic, resumable files and HLS assembly |
| <code>images.rs</code> | Image URL normalization, fallback requests, validation, resizing and caching support |
| <code>aniskip.rs</code> | Shikimori/MAL matching, AniSkip lookup and marker caching |
| <code>shikimori.rs</code> | OAuth2 and list/progress synchronization |
| <code>titlematch.rs</code> | Conservative matching of releases to Shikimori entries |
| <code>crypto.rs</code> | AES-256-GCM encryption helpers for saved credentials |
| <code>storage.rs</code> | Local JSON storage and batched atomic persistence |
| <code>settings.rs</code> | Application preferences, list state and playback-related settings |
| <code>update.rs</code> | GitHub Releases update lookup |

### Player: <code>anilot-player</code>

This crate owns the shared playback state machine and libmpv integration: public controller, serialized command queue, event loop, backend, session model, settings, shaders, native desktop planes and in-memory fallback.

Desktop output is platform-specific: Win32/X11 underlay, Wayland <code>wl_subsurface</code> + EGL sink, or macOS IOSurface/CVPixelBuffer in the GPUI scene. <code>ANILOT_SOFTWARE_VIDEO=1</code> forces the memory fallback. On Android and iOS, <code>platform/ffi</code> exposes <code>PlayerHandle</code> and coordinates native surface lifetime. Android passes <code>Surface</code> through JNI; iOS passes <code>CAMetalLayer</code> through the C bridge. Native pointers are not ordinary UniFFI values.

### Native mobile bridge

<code>platform/ffi</code> exposes the core operations to Kotlin and Swift through generated UniFFI bindings. The generated bindings are produced during the platform build and are not committed to the repository.

The exported engine methods are synchronous at the FFI boundary. The Android and iOS clients call network-heavy or blocking operations from background execution contexts rather than the UI thread.

More details:

- [Documentation index](docs/README.md)
- [Overall architecture and repository status](docs/ARCHITECTURE.md)
- [Player architecture and verification notes](docs/PLAYER_ARCHITECTURE.md)
- [Desktop zero-copy video planes](docs/ZERO_COPY.md)
- [Native mobile clients](docs/NATIVE_MOBILE.md)
- [Hardware test plan](docs/HARDWARE_TEST_PLAN.md)
- [Video source providers and resolver behavior](docs/SOURCES.md)
- [Anixart route table](docs/ANIXART_ROUTES.md)
- [Release page layout](docs/RELEASE_PAGE.md)
- [Third-party components and licenses](docs/THIRD_PARTY.md)

## Testing and CI

### Local tests

Run the core unit and integration tests:

~~~bash
cargo test -p anilot-core
~~~

Run player tests using the fake backend:

~~~bash
cargo test -p anilot-player --features testing
~~~

Run UniFFI bridge tests:

~~~bash
cargo test --manifest-path platform/ffi/Cargo.toml
~~~

Check the desktop app and the FFI bridge:

~~~bash
cargo check -p anilot-app --all-targets
cargo check --manifest-path platform/ffi/Cargo.toml
cargo check --manifest-path platform/ffi/Cargo.toml --features android
~~~

The real-libmpv smoke test requires an actual compatible libmpv installation. It runs in CI with the environment flag enabled:

~~~bash
ANILOT_LIBMPV_TEST=1 cargo test -p anilot-player --test libmpv_smoke -- --ignored --nocapture --test-threads=1
~~~

The core also contains ignored live network tests. They contact real external services and can fail because a provider is unavailable, has changed its API or restricts anonymous access. Run them explicitly only when you intend to make external requests:

~~~bash
cargo test -p anilot-core --test live -- --ignored --nocapture
~~~

### GitHub Actions

The workflow at <code>.github/workflows/ci.yml</code> runs on pushes to <code>main</code>/<code>master</code>, pull requests, manual dispatches and version tags.

| Job | Checks / output |
| --- | --- |
| Core | Core, player and FFI tests; desktop app and FFI compile checks; real-libmpv smoke test on Linux |
| Windows | Desktop build, real-libmpv smoke test and ZIP package |
| Linux | Desktop build, real-libmpv smoke test and TAR.GZ package |
| macOS (Apple Silicon, Intel) | Desktop build, real-libmpv smoke test, <code>.app</code> with bundled libmpv, <code>.dmg</code> package and its checks |
| Android (arm64-v8a, armeabi-v7a, x86_64, x86) | One job per ABI: signed release APK, signature/alignment and APK content/native-library checks |
| iOS | SwiftUI unsigned IPA build and app, architecture, libmpv and shader checks |
| Release | Publishes build artifacts for version tags |

Desktop packages include the application, README, MIT license and third-party notices. The Windows package includes <code>libmpv-2.dll</code>. Linux and macOS packages rely on a system-installed libmpv runtime.

Android and iOS are built by dedicated jobs, but both jobs use `continue-on-error: true`; a mobile build failure does not block publication of the desktop release. The release job requires successful core and desktop jobs and attaches mobile artifacts only when they were produced.

At the time of this documentation update, [CI run #47908597426](https://github.com/vilefex/AniLot-rewrite/actions/runs/47908597426) for source SHA `b436745012de80a53f48620343f60f9db8210ec5` passed core, Windows, Linux, macOS, Android and iOS jobs. The release job was skipped because the run was a branch push, not a version tag. This is a dated result, not a guarantee about later runs.

The real-libmpv smoke tests exercise the memory video output path; they do not visually test the native Windows/X11/Wayland/macOS planes. CI compilation and smoke tests are not equivalent to manual visual validation on every GPU, Android vendor build or iPhone model. See the player architecture document for the distinction between fake-backend tests, real-libmpv smoke tests and physical-device verification.

## Known limitations

- Anixart's API is unofficial and may change without notice.
- Provider pages and stream URLs can change, expire or require different headers; a working source today may stop resolving later.
- Stream variants and subtitle availability depend on the selected provider.
- DRM-protected streams and HLS SAMPLE-AES downloads are not supported.
- Android CI produces one signed APK per ABI (<code>arm64-v8a</code>, <code>armeabi-v7a</code>, <code>x86_64</code>, <code>x86</code>); there is no universal APK or Play Store bundle (AAB). Without the signing secrets only a temporary key is used (see [docs/RELEASE_SIGNING.md](docs/RELEASE_SIGNING.md)).
- The 32-bit Android ABIs (<code>armeabi-v7a</code>, <code>x86</code>) are built by the same scripts but have had less device testing.
- The iOS CI artifact is an unsigned IPA and requires signing before device installation.
- Android PiP is implemented in the code but still needs validation on physical devices and different Android builds.
- iOS PiP is not implemented.
- Desktop video normally uses platform-native video planes. If a plane fails, playback falls back to memory; GLSL shaders then require a working off-screen OpenGL renderer. If that renderer is unavailable, playback can continue without GLSL shaders.
- macOS <code>.dmg</code> images are ad-hoc signed and not notarized; Gatekeeper asks for confirmation on first launch.
- External players differ in their support for headers, subtitles, position reporting, watched-state events and automatic episode progression.
- The mobile projects and dependency build scripts require the corresponding native SDKs; they cannot be built on every host OS.

## Security and privacy

AniLot stores application data locally and sends network requests to Anixart, Shikimori, AniSkip, GitHub (when update checking is enabled), and the selected image/video providers.

Saved Anixart passwords are encrypted using **AES-256-GCM**. Each stored value uses a fresh random nonce. The random encryption key is stored in a separate <code>secret.key</code> file next to <code>store.json</code>; on Unix, the key file is created with owner-only permissions where supported. Older password entries using the previous obfuscation format are migrated when they are read.

This is protection for credentials at rest, not protection against malware or another process that can read the entire application data directory: the key is stored in that same private directory. A system Keychain/Keystore integration would provide a stronger boundary. Shikimori OAuth credentials and tokens are also stored locally. Do not share <code>store.json</code>, <code>secret.key</code>, backups of the app data directory or diagnostic files that may contain account data.

## License and third-party software

The AniLot source code is distributed under the **MIT License**. See [LICENSE](LICENSE).

The video engine and its dependencies have their own licenses and distribution requirements. The pinned media dependency versions, build options and notices are documented in [docs/THIRD_PARTY.md](docs/THIRD_PARTY.md). The build scripts aim to use LGPL-compatible mpv/FFmpeg builds; the iOS application statically links MPVKit, which has additional LGPL relinking and distribution considerations. Review the third-party notice before redistributing binaries.

The interface icons are from [Lucide](https://lucide.dev) and are distributed under the ISC license; see [the icon notice](crates/anilot-app/assets/icons/LICENSE.txt).

Useful links:

- [AniLot repository](https://github.com/vilefex/AniLot-rewrite)
- [Issues](https://github.com/vilefex/AniLot-rewrite/issues)
- [Releases](https://github.com/vilefex/AniLot-rewrite/releases)
- [GitHub Actions](https://github.com/vilefex/AniLot-rewrite/actions)
- [GPUI](https://gpui.rs)
- [Shikimori](https://shikimori.io)
- [AniSkip](https://aniskip.com)
