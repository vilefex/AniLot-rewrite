use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("сетевая ошибка: {0}")]
    Network(String),
    #[error("сервер ответил HTTP {0}")]
    Status(u16),
    #[error("не удалось разобрать ответ: {0}")]
    Parse(String),
    #[error("API вернул код {0}")]
    Api(i64),
    #[error("{0}")]
    Msg(String),
    #[error("ошибка ввода-вывода: {0}")]
    Io(#[from] std::io::Error),
    #[error("операция отменена")]
    Cancelled,
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn msg(text: impl Into<String>) -> Self {
        Error::Msg(text.into())
    }
}

impl From<ureq::Error> for Error {
    fn from(e: ureq::Error) -> Self {
        Error::Network(e.to_string())
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Parse(e.to_string())
    }
}
