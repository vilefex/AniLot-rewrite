//! Ошибки подсистемы воспроизведения.

use thiserror::Error;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum PlayerError {
    /// libmpv не найдена рядом с приложением (и в системных путях).
    #[error("libmpv не найдена: {0}")]
    LibraryNotFound(String),
    /// Найденная библиотека не подходит (версия клиентского API).
    #[error("несовместимая libmpv: {0}")]
    IncompatibleLibrary(String),
    /// Ошибка, которую вернул mpv (текст — `mpv_error_string`).
    #[error("mpv: {0}")]
    Mpv(String),
    /// Плеер уже закрыт.
    #[error("плеер закрыт")]
    Closed,
    #[error("{0}")]
    InvalidArgument(String),
    #[error("{0}")]
    Io(String),
}

pub type Result<T> = std::result::Result<T, PlayerError>;
