//! `anilot-player` — встроенный видеоплеер AniLot на базе libmpv.
//!
//! Компоненты (см. `docs/PLAYER_ARCHITECTURE.md`):
//! * [`PlayerController`] — публичный API; методы только ставят команды в очередь;
//! * `MpvCommandQueue` (`queue.rs`, `commands.rs`) — поток последовательного выполнения команд;
//! * `MpvEventLoop` (`events.rs`) — поток `mpv_wait_event`, наблюдение свойств, AniSkip, позиция;
//! * [`libmpv::LibMpv`] — безопасная обёртка над C API (экземпляр mpv, `RwLock` на дескриптор);
//! * [`surface`] — нативные видеоповерхности desktop (дочернее окно Win32 / X11);
//! * [`PlayerSettings`], [`PlayerSnapshot`], [`PlayerEvent`], [`PlayerSession`].

mod commands;
mod controller;
mod core;
mod events;
mod queue;

pub mod backend;
pub mod error;
pub mod glctx;
pub mod glversion;
pub mod gpu;
pub mod hwdec;
pub mod pacing;
pub mod plane;
pub mod subs;
#[cfg(any(test, feature = "testing"))]
pub mod fake;
pub mod libmpv;
pub mod session;
pub mod settings;
pub mod shaders;
pub mod state;
pub mod store;
pub mod surface;
pub mod swvideo;

pub use commands::SeekPrecision;
pub use controller::{InitOptions, PlayerController};
pub use core::PlayerStore;
pub use error::{PlayerError, Result};
pub use session::{ExternalSubtitle, PlayerSession, PositionKey, StreamHeaders};
pub use settings::{HwDecodeMode, OnError, Platform, PlayerSettings};
pub use state::*;
pub use store::CoreStore;
