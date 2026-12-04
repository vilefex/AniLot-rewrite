use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("сетевая ошибка: {0}")]
    Network(String),
    #[error("{}", status_message(.0))]
    Status(u16),
    #[error("не удалось разобрать ответ: {0}")]
    Parse(String),
    #[error("{}", api_message(.0))]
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

    /// Сервер отверг токен сессии (истёк, отозван): `code 401` в теле либо HTTP 401.
    /// Именно это раньше выглядело на телефоне как бесконечное «API вернул код 401».
    pub fn is_unauthorized(&self) -> bool {
        matches!(self, Error::Api(401) | Error::Status(401))
    }
}

/// Человекочитаемый текст для кода из поля `code` ответа Anixart. Коды общие для всех методов:
/// 1 — внутренняя ошибка, 401 — нет авторизации, 402 — запрос отклонён (User-Agent), 403 — бан.
pub fn api_message(code: &i64) -> String {
    match *code {
        1 => "Сервер Anixart вернул непредвиденную ошибку (код 1). Повторите попытку чуть позже".into(),
        401 => "Сессия истекла — войдите в аккаунт заново (код 401)".into(),
        402 => "Сервер отклонил запрос приложения (код 402). Попробуйте другое зеркало в настройках или обновите AniLot".into(),
        403 => "Доступ закрыт: аккаунт заблокирован или запрос запрещён (код 403)".into(),
        n => format!("Сервер Anixart вернул код {n}"),
    }
}

/// То же для HTTP-статусов.
pub fn status_message(status: &u16) -> String {
    match *status {
        401 => "Сессия истекла — войдите в аккаунт заново (код 401)".into(),
        403 => "Доступ закрыт: сервер ответил 403. Возможно, адрес заблокирован — смените зеркало в настройках".into(),
        404 => "Сервер не нашёл запрошенные данные (HTTP 404)".into(),
        429 => "Слишком много запросов — подождите минуту и повторите (HTTP 429)".into(),
        s if s >= 500 => format!("Сервер временно недоступен (HTTP {s}). Повторите позже"),
        s => format!("Сервер ответил HTTP {s}"),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_codes_have_readable_messages() {
        assert!(Error::Api(401).to_string().contains("Сессия истекла"));
        assert!(Error::Api(403).to_string().contains("заблокирован"));
        assert!(Error::Api(7).to_string().contains('7'));
        assert!(Error::Status(503).to_string().contains("недоступен"));
        assert!(Error::Api(401).is_unauthorized());
        assert!(Error::Status(401).is_unauthorized());
        assert!(!Error::Api(2).is_unauthorized());
    }
}
