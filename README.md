[English](README.md) | [Русский](README.ru.md)

<p align="center">
  <img src="repo/app_icon.png" width="112" alt="AniLot logo">
</p>

<h1 align="center">AniLot</h1>

<p align="center">
  <strong>Unofficial cross-platform Anixart client built with Rust and GPUI</strong>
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
  <a href="#features">Features</a> ·
  <a href="#supported-platforms">Platforms</a> ·
  <a href="#building">Building</a> ·
  <a href="#architecture">Architecture</a> ·
  <a href="#known-limitations">Limitations</a>
</p>

AniLot brings together the Anixart catalog, personal lists, search, release schedules, voice-over and video-source selection, episode downloads, and Shikimori integration. The project is written in **Rust**, with a graphical interface powered by **[GPUI](https://gpui.rs)**. Shared application logic is separated into its own core crate, while platform-specific layers provide desktop and mobile support.

> **Project status:** AniLot is under active development. Windows, Linux, macOS, Android, and iOS are represented in the project structure and build configurations. Desktop and mobile platforms have separate build instructions.

AniLot is an unofficial third-party client. It is not an official Anixart or Shikimori application and is not affiliated with the teams behind those services.

## Contents

- [Features](#features)
  - [Catalog and search](#catalog-and-search)
  - [Account and lists](#account-and-lists)
  - [Video sources and subtitles](#video-sources-and-subtitles)
  - [External players](#external-players)
  - [AniSkip](#aniskip)
  - [Shikimori synchronization](#shikimori-synchronization)
  - [Downloads](#downloads)
  - [Images and networking](#images-and-networking)
  - [Interface and settings](#interface-and-settings)
- [Supported platforms](#supported-platforms)
- [Building](#building)
- [Setting up Shikimori](#setting-up-shikimori)
- [Environment variables and data](#environment-variables-and-data)
- [Architecture](#architecture)
- [Testing and CI](#testing-and-ci)
- [Known limitations](#known-limitations)
- [Security and privacy](#security-and-privacy)
- [License and third-party components](#license-and-third-party-components)

---

## Features

### Catalog and search

- Home feed with themed sections and "Interesting" banners.
- Anixart recommendations, including personalized recommendations for signed-in users.
- Catalog sections: ongoing, announced, finished, popular, movies, and OVA.
- Episode release schedule.
- Random release discovery.
- Paginated catalog search.
- Local search history.
- Release pages with descriptions, posters, genres, release year, studio, rating, and available episodes.
- Release screenshots displayed in a built-in image gallery.
- Comments, ratings, favorites, and related videos when the corresponding data is available through the API.

### Account and lists

AniLot uses Anixart authentication. After signing in, personal account information and list operations become available:

| List | Purpose |
| --- | --- |
| Watching | Titles the user is currently watching |
| Planned | Titles the user intends to watch |
| Completed | Finished titles |
| On hold | Titles temporarily put on hold |
| Dropped | Titles the user has stopped watching |

Favorites and watch history are also available. For releases, users can change list status, add or remove favorites, submit a rating, and mark episodes as watched.

The application can revalidate a saved session. On the sign-in screen, a previously saved account can be selected without entering its login again.

### Video sources and subtitles

For an episode, AniLot opens the source page and attempts to extract direct media-stream URLs. The code includes handlers for:

- **Kodik** — page parsing and direct stream extraction;
- **Libria / AniLiberty** — media URL extraction;
- **Sibnet** — video URL extraction;
- **Generic page parsing** — searching for streams on pages provided by other players and sources;
- **MP4 / WebM and HLS** — recognizing direct media URLs and available quality variants.

When a source provides multiple streams, the application displays the available variants. Users can choose a preferred quality: 1080p, 720p, 480p, 360p, or automatic selection. Some streams require additional HTTP headers, such as Referer.

AniLot can discover external subtitle tracks in HTML pages and player configurations. The core supports parsing:

- WebVTT (<code>.vtt</code>);
- SubRip (<code>.srt</code>);
- ASS / SSA (<code>.ass</code>, <code>.ssa</code>);
- tracks declared through HTML <code>&lt;track&gt;</code> elements, PlayerJS, and JSON configurations.

The availability of a particular stream, quality level, or subtitle track depends on the selected source and its current state.

### External players

In this implementation, GPUI provides the interface but does not include its own video decoder. Video playback is therefore handled by an external application.

| Platform | Supported options |
| --- | --- |
| Windows / Linux / macOS | mpv, VLC, system application |
| Android | mpv-android, VLC, system application |
| iOS | VLC, Outplayer, nPlayer, system application |
| All platforms | Copy the stream URL |

**On desktop platforms, mpv** has additional integration through AniLot's bundled Lua script:

- passes subtitles and required request headers;
- passes AniSkip markers;
- automatically skips marked intervals;
- saves the playback position and duration to a state file;
- returns the playback position to AniLot after playback ends.

On Android, the application passes the URL, title, starting position, and available subtitles to mpv-android. Playback-progress integration differs from the desktop implementation.

> The current implementation does not include a built-in player or Picture-in-Picture. AniSkip auto-skip and playback-position reporting are implemented for the desktop mpv workflow; they should not be considered universal features of every external player.

### AniSkip

AniSkip looks up opening, ending, and recap intervals for the current anime.

Since Anixart and AniSkip use different identifiers, the application first matches the release to a Shikimori entry, obtains its MAL ID, and then queries the AniSkip API.

Title, release year, and episode count are considered during matching. Ambiguous matches are not selected arbitrarily.

Retrieved markers are cached locally. Previously cached markers can be reused without another network request. On desktop, the intervals are passed to mpv for automatic skipping.

### Shikimori synchronization

Synchronization is implemented in both directions:

- **Shikimori → Anixart:** import list statuses and, when enabled in settings, watch progress;
- **Anixart → Shikimori:** export list statuses and watch progress using OAuth2.

To import a public list, it is enough to enter a Shikimori nickname; Shikimori authentication is not required for this step. However, an Anixart account must be signed in before synchronization can run.

To export a list, create a Shikimori OAuth application, provide its Client ID and Client Secret, and authorize the application. The interface displays the current step and progress percentage. The operation can be stopped, and a report is generated when it finishes.

Release matching uses MAL IDs and compares titles, release years, and episode counts. This reduces the risk of writing data to the wrong entry, but it cannot guarantee a match for every title.

### Downloads

Episodes can be added to the download queue from the episode list or the playback screen.

- Background jobs do not block the interface.
- Up to two episodes download at the same time; the remaining jobs wait in the queue. HLS segments inside one episode are fetched in parallel (4 workers).
- The status and progress percentage are displayed.
- Active downloads can be cancelled.
- Failed downloads can be retried.
- Completed files are grouped by anime title.
- A downloaded episode can be opened in an external player.

Direct video files and HLS streams (including AES-128 encrypted ones) are supported. Downloads use a dedicated HTTP client without a global request timeout, resume interrupted transfers with HTTP `Range` and retry failed segments. HLS is decrypted on the fly and saved as a single `.ts` file (`.mp4` for fMP4 streams), so it opens in any player. Downloaded episodes open in the selected player (on Android through a `FileProvider`, so mpv-android, VLC and system players can read them).

### Images and networking

Poster and screenshot loading is handled by a separate subsystem so that a slow image CDN does not block API requests or sign-in.

The image-loading fallback chain includes:

1. Upgrading HTTP and protocol-relative URLs to HTTPS.
2. Retrying requests with an alternative request profile.
3. Using an image proxy as a fallback when the CDN is unavailable.
4. Validating response contents so that HTML error pages are not stored in the image cache.
5. Downscaling large posters before storing thumbnails.

Thumbnails are limited to 560 pixels on their longest side. Images are cached locally. Settings include an alternative connection option, proxy fallback, and cache cleanup.

The API client can switch between available Anixart mirrors. A working address is remembered, and an unavailable mirror should not keep requests waiting for too long before trying another one.

### Interface and settings

The application has seven tabs in the bottom bar (the schedule is reachable from Home):

- Home;
- Feed (Anixart articles: subscriptions and latest, article pages with comments, channels);
- Search;
- Bookmarks;
- Downloads;
- Profile (your own profile; any user's profile opens from comments, articles and friend lists: stats, friends, lists, ratings, friend requests);
- Settings.

Available options include dark and light themes, a customizable accent color, external player selection, preferred video quality, playback speed, AniSkip settings, source and playback-position memory, network settings, cache management, and Shikimori configuration.

The default visual style uses a dark theme with an orange accent. The accent color can be changed in settings.

---

## Supported platforms

| Platform | CI architecture | Repository status | Notes |
| --- | --- | --- | --- |
| Windows | x86_64 | Desktop build in CI | MSVC toolchain |
| Linux | x86_64 | Desktop build in CI | GPUI dependencies and system libraries |
| macOS | Intel / x86_64 | Desktop build in CI | Uses the <code>macos-26-intel</code> runner |
| Android | ARM64 / <code>arm64-v8a</code> | APK build supported | minSdk 26 |
| iOS | ARM64 | IPA build supported | Unsigned IPA, iOS 13.0 deployment target |

A platform being included in CI means that it is present in the GitHub Actions configuration. It does not, by itself, guarantee testing on physical devices or stable operation of every feature.

---

## Building

### Requirements

- Rust stable and Cargo;
- Git;
- build tools required by the target platform.

The root Cargo workspace contains <code>anilot-core</code> and <code>anilot-app</code>. The mobile wrapper in <code>platform/mobile</code> is intentionally maintained as a separate workspace.

### Clone the repository

    git clone https://github.com/vilefex/AniLot-rewrite.git
    cd AniLot-rewrite

### Linux

On Ubuntu/Debian, install the GPUI system dependencies:

    sudo apt update
    sudo apt install -y libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libxcb1-dev libx11-xcb-dev libvulkan-dev libfontconfig-dev libasound2-dev libssl-dev pkg-config clang cmake

Build and run the application:

    cargo build --release -p anilot-app
    cargo run --release -p anilot-app

### Windows

Install:

- Rust stable;
- Visual Studio Build Tools with the C++ / MSVC components;
- Windows SDK.

Then run the following command from the repository root:

    cargo build --release -p anilot-app

The executable will be created at <code>target/release/anilot.exe</code>.

### macOS

Install the Xcode Command Line Tools:

    xcode-select --install

Then build the application:

    cargo build --release -p anilot-app

The current CI configuration builds the Intel (x86_64) version. A separate Apple Silicon CI artifact is not currently declared in the repository.

### Core tests

Run the automated tests for the core logic from the repository root:

    cargo test -p anilot-core

The repository also contains separate network tests marked as ignored. They make requests to real services and must be run explicitly:

    cargo test -p anilot-core --test live -- --ignored --nocapture

Their results depend on the availability of external services and Anixart's anonymous-access restrictions.

### Android

Android SDK, Android NDK, JDK 17, Gradle 8.9, and <code>cargo-ndk</code> are required. CI uses Android NDK 26.1.10909125, Android Platform 34, and the <code>arm64-v8a</code> ABI.

Install the Rust target and cargo-ndk:

    rustup target add aarch64-linux-android
    cargo install cargo-ndk --locked

Set the NDK path (using the CI configuration as an example) and run the build script:

    export ANDROID_NDK_HOME="$ANDROID_HOME/ndk/26.1.10909125"
    bash scripts/build-android.sh

The script builds the Rust library with <code>cargo-ndk</code>, places it in the Android project, and runs Gradle. The resulting APK is located at:

    platform/android/app/build/outputs/apk/debug/app-debug.apk

The current configuration produces a debug APK, not a signed production release.

### iOS

Building requires macOS, Xcode 15 or later, and XcodeGen:

    rustup target add aarch64-apple-ios
    brew install xcodegen
    bash scripts/build-ios.sh

The script compiles the mobile Rust library, generates the Xcode project, and builds the application without code signing. The resulting file is:

    platform/ios/AniLot.ipa

The IPA is **unsigned**. Installing it normally on a device requires your own signing and provisioning setup. The project specifies iOS 13.0 as its minimum deployment target.

---

## Setting up Shikimori

To export a list from Anixart to Shikimori, register an OAuth application:

1. Open the [Shikimori OAuth applications page](https://shikimori.io/oauth/applications). `shikimori.one` and `shiki.one` are blocked in Russia; the app probes the mirrors (`shikimori.io` first) and uses the first one that answers with JSON.
2. Create an application.
3. Set the Redirect URI — **the same one on every platform** (Windows, Linux, macOS, Android, iOS): <code>urn:ietf:wg:oauth:2.0:oob</code>. The Shikimori settings screen has a **Copy** button for it.
4. Copy the Client ID and Client Secret into **Settings → Shikimori**.
5. Click "Sign in with Shikimori" and complete OAuth authorization.

After signing in, Shikimori shows an authorization code on the page: copy it and paste it into AniLot (the same flow on every device).

**Importing a public list:** enter a Shikimori nickname and start the import. Shikimori OAuth authorization is not required to read a public list, but you must be signed in to Anixart.

**Exporting a list:** requires a connected Shikimori account. The progress synchronization toggle controls whether the number of watched episodes is synchronized along with list statuses.

---

## Environment variables and data

| Variable | Purpose |
| --- | --- |
| <code>ANILOT_UPDATE_REPO</code> | GitHub repository in <code>owner/name</code> format used to check for new releases |
| <code>ANILOT_IMAGE_PROXY</code> | Custom image-proxy template; the destination URL uses the <code>{url}</code> placeholder |
| <code>ANILOT_DATA_DIR</code> | Overrides the application's data directory |
| <code>ANILOT_SHIKIMORI_BASE</code> | Custom Shikimori mirror (e.g. `https://shikimori.io`), tried before the built-in list |

Example build with update checking enabled:

    ANILOT_UPDATE_REPO=vilefex/AniLot-rewrite cargo build --release -p anilot-app

In GitHub Actions, <code>ANILOT_UPDATE_REPO</code> is automatically set to the current repository.

The update checker only reports a new GitHub Release and provides a link to a suitable asset. **It does not automatically download or install updates.** The Updates section is hidden when no update repository was configured at build time.

User settings, the session, and some application data are stored locally. The default locations are:

| System | Directory |
| --- | --- |
| Linux | <code>$XDG_DATA_HOME/anilot</code> or <code>~/.local/share/anilot</code> |
| Windows | <code>%APPDATA%&#92;AniLot</code> |
| macOS | <code>~/Library/Application Support/AniLot</code> |
| Android / iOS | Data directory provided by the mobile host |

On mobile platforms, the application uses the platform's private application-data directory.

---

## Architecture

The project is organized into three layers:

    AniLot-rewrite/
    ├── crates/
    │   ├── anilot-core/           # business logic and network integrations
    │   │   └── src/
    │   │       ├── anixart/       # Anixart API client and models
    │   │       ├── sources.rs     # video-source parsing
    │   │       ├── subtitles.rs   # subtitle discovery and parsing
    │   │       ├── aniskip.rs     # opening / ending / recap markers
    │   │       ├── shikimori.rs   # OAuth2 and list synchronization
    │   │       ├── titlematch.rs  # release matching
    │   │       ├── download.rs    # video downloads
    │   │       ├── hls.rs         # HLS playlist parsing
    │   │       ├── images.rs      # image loading and processing
    │   │       ├── http.rs        # HTTP client
    │   │       ├── settings.rs    # application settings
    │   │       ├── storage.rs     # local JSON storage
    │   │       └── update.rs      # GitHub Releases update checker
    │   │
    │   └── anilot-app/            # GPUI graphical interface
    │       └── src/
    │           ├── app.rs         # application state and tabs
    │           ├── views.rs       # main screens
    │           ├── release.rs     # release details and playback
    │           ├── playback.rs    # external player launching
    │           ├── downloads.rs   # download queue
    │           ├── settings_ui.rs # settings and Shikimori UI
    │           ├── backend.rs     # background requests and image cache
    │           └── host.rs        # bridge to platform functions
    │
    ├── platform/
    │   ├── android/               # Android project and native host
    │   ├── ios/                   # XcodeGen project and iOS entry point
    │   └── mobile/                # shared GPUI Mobile Rust wrapper
    │
    ├── scripts/                   # Android and iOS build scripts
    ├── docs/                      # technical documentation
    ├── assets/                    # shared resources
    └── .github/workflows/         # CI and release publishing

### <code>anilot-core</code>

A Rust layer independent of the graphical interface. It is responsible for:

- HTTP requests and error handling;
- Anixart API models and client;
- video sources and HLS;
- subtitles and AniSkip;
- OAuth2 and Shikimori synchronization;
- episode downloads;
- settings, cache, and local storage;
- update checking.

The core can be tested independently of GPUI and the mobile platforms.

### <code>anilot-app</code>

The GPUI application manages tabs, screens, navigation, release views, the download queue, and calls to platform-specific functions. Blocking network operations run in background tasks, and their results are passed back to the UI thread.

### <code>platform/mobile</code>

The shared GPUI startup layer for Android and iOS. It connects the Rust application to the native environment, including the system keyboard, safe areas, URL opening, clipboard access, and other platform capabilities.

The mobile wrapper is a separate Cargo workspace. The version of <code>gpui-mobile</code> used here is built against <code>gpui-pre 0.3.12</code>, while the desktop application uses GPUI <code>0.2.2</code>. Keeping the mobile wrapper separate avoids mixing these two different UI dependency versions into the desktop build.

Implementation details and additional technical notes are available in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

---

## Testing and CI

GitHub Actions runs the workflow on pushes to <code>main</code> / <code>master</code>, pull requests, manual dispatches, and tags matching <code>v*</code>.

The current configuration includes:

| Job | What it does |
| --- | --- |
| Core | Runs <code>cargo test -p anilot-core</code> on Linux |
| Windows | Builds the desktop binary and packages it as a ZIP |
| Linux | Builds the desktop binary and packages it as a TAR.GZ |
| macOS | Builds the Intel binary and packages it as a TAR.GZ |
| Android | Attempts to build a debug APK |
| iOS | Attempts to build an unsigned IPA |
| Release | On a <code>v*</code> tag, publishes available artifacts and automatically generates release notes |

The Android and iOS jobs are marked <code>continue-on-error</code>: their failures do not block the desktop portion of a release. Therefore, a published desktop release does not necessarily include an APK or IPA.

Desktop build artifacts contain the executable, README, and license. The current workflow creates a ZIP for Windows and TAR.GZ archives for Linux and macOS.

---

## Known limitations

- **No built-in video player.** An external application is required for playback.
- **No Picture-in-Picture.** This feature from the original iOS client is not implemented in the current GPUI version.
- **AniSkip and playback position depend on the player.** Full auto-skip and playback-position reporting are implemented for mpv on desktop; other players have different capabilities.
- **Only AES-128 HLS encryption can be downloaded.** SAMPLE-AES and DRM streams are rejected with a clear error.
- **The Anixart API is unofficial.** Request paths and formats are based on public API research and may stop working if the service changes.
- **Video sources can be unstable.** Providers may change their pages, signature parameters, URLs, headers, or stream availability.
- **Android builds target ARM64 only.** Other ABIs are not included in the current configuration.
- **The iOS IPA is unsigned.** You must sign it yourself before installation.
- **Notifications and the torrent module are not fully supported.** These features are not implemented in the current version.
- **The text field is single-line.** Basic editing, selection, paste, and IME composition are supported; positioning the cursor inside a line with the mouse is not currently supported.

---

## Security and privacy

AniLot stores settings, session information, cache data, and user data locally in the application's data directory. Network requests are made to Anixart, Shikimori, AniSkip, and the selected video and image providers.

**Important note about saved passwords:** Anixart passwords are encrypted with AES-256-GCM. The random key lives in a separate `secret.key` file (mode `0600`) next to `store.json`, so the storage file alone does not reveal passwords. This does not protect against malware that can read the whole application-data directory (the key is there too) — a system Keychain/Keystore would be needed for that. Passwords saved by older versions (Base64+XOR) are re-encrypted automatically on first launch. Shikimori Client ID, Client Secret, and authorization data are also stored locally. Do not publish the storage file, backups of the application-data directory, or diagnostic files if they may contain credentials or tokens.

Android includes integration with the system Autofill framework / password managers. On iOS, an unsigned build supports internal password storage; system integration with iCloud Passwords requires additional Associated Domains configuration and application signing.

---

## License and third-party components

AniLot is distributed under the **MIT** license. The full license text is available in [LICENSE](LICENSE).

The project uses third-party libraries and components that have their own licenses. The interface icons come from [Lucide](https://lucide.dev) and are distributed under the ISC license. Copyright information is available in [crates/anilot-app/assets/icons/LICENSE.txt](crates/anilot-app/assets/icons/LICENSE.txt).

Useful links:

- [AniLot repository](https://github.com/vilefex/AniLot-rewrite)
- [Issues — report a problem](https://github.com/vilefex/AniLot-rewrite/issues)
- [Releases](https://github.com/vilefex/AniLot-rewrite/releases)
- [Architecture documentation](docs/ARCHITECTURE.md)
- [GPUI](https://gpui.rs)
- [gpui-mobile](https://github.com/itsbalamurali/gpui-mobile)


## Built-in player (libmpv)

AniLot plays video in-app with a libmpv-based player (no WebView / HTML5 video); external players remain as a fallback
(Settings → Player). Supports ASS/SSA (libass), HLS with quality selection, per-stream Referer/User-Agent headers, seeking and
frame stepping, GLSL shaders and Anime4K profiles, hardware decoding (D3D11VA / VA-API / NVDEC / VideoToolbox / MediaCodec),
AniSkip, position persistence and auto-next. See [docs/PLAYER_ARCHITECTURE.md](docs/PLAYER_ARCHITECTURE.md) for the verification
status and **limitations** (Wayland/macOS windowing, iOS PiP) and [docs/THIRD_PARTY.md](docs/THIRD_PARTY.md) for licenses.
**Desktop:** the video is rendered by libmpv *into memory* (render API `sw`) and drawn **inside the AniLot window** as a regular
GPUI image — no native child window, no separate mpv window on Wayland/macOS, no flicker/artifacts. libmpv is loaded at run time:
Linux — `sudo apt install libmpv2`; macOS — `brew install mpv`; Windows — `libmpv-2.dll` ships next to `anilot.exe`.
On desktop, Anime4K (GLSL) shaders run through libmpv's OpenGL renderer drawing into an off-screen buffer (a hidden OpenGL context); if no context can be created the player falls back to software rendering and shaders are unavailable. `ANILOT_SOFTWARE_VIDEO=1` forces the software path.
Android/iOS libmpv is built by `scripts/build-mpv/` (pinned versions in `versions.env`, LGPL build).
