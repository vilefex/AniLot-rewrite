//! Абстракция над `mpv_handle`. Реальная реализация — [`crate::libmpv::LibMpv`];
//! в тестах используется программная [`crate::fake::FakeMpv`], поэтому вся логика плеера
//! (состояние, очередь команд, события) проверяется без видеокарты и без libmpv.

use crate::error::Result;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropKind {
    Flag,
    Int,
    Double,
    Str,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PropValue {
    /// Свойство недоступно (например, `aid` при отсутствии аудио).
    None,
    Flag(bool),
    Int(i64),
    Double(f64),
    Str(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndReason {
    Eof,
    Stop,
    Quit,
    Error,
    Redirect,
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RawEvent {
    /// Таймаут `mpv_wait_event` или событие, которое нам не нужно.
    None,
    Shutdown,
    StartFile,
    FileLoaded,
    VideoReconfig,
    AudioReconfig,
    Seek,
    PlaybackRestart,
    EndFile { reason: EndReason, error: Option<String> },
    Property { name: String, value: PropValue },
    Log { level: String, prefix: String, text: String },
}

/// Потокобезопасный доступ к одному экземпляру mpv.
///
/// Контракт повторяет libmpv: `wait_event` вызывается только из одного потока (поток событий),
/// остальные методы — из любых потоков. `shutdown` вызывают после остановки потока событий.
pub trait MpvBackend: Send + Sync {
    /// Опция до `initialize` (после — то же, что свойство).
    fn set_option(&self, name: &str, value: &str) -> Result<()>;
    /// Целочисленная опция (`wid`).
    fn set_option_i64(&self, name: &str, value: i64) -> Result<()>;
    fn initialize(&self) -> Result<()>;
    fn set_property(&self, name: &str, value: &str) -> Result<()>;
    /// Список строк без экранирования (`http-header-fields`, `sub-files`): через `mpv_node`.
    fn set_property_list(&self, name: &str, values: &[String]) -> Result<()>;
    fn get_property(&self, name: &str) -> Result<Option<String>>;
    fn command(&self, args: &[&str]) -> Result<()>;
    fn observe(&self, id: u64, name: &str, kind: PropKind) -> Result<()>;
    fn request_log_messages(&self, min_level: &str) -> Result<()>;
    fn wait_event(&self, timeout_secs: f64) -> RawEvent;
    /// Будит `wait_event`.
    fn wakeup(&self);
    /// `mpv_terminate_destroy`. Повторные вызовы безопасны.
    fn shutdown(&self);
}
