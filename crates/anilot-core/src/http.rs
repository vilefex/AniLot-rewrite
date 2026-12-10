//! Тонкая обёртка над `ureq`: общий агент, повторы, загрузка потоком.

use crate::{Error, Result};
use std::io::Read;
use std::time::Duration;

pub const ANIXART_USER_AGENT: &str =
    "AnixartApp/11 BETA 3-26111702 (Android 14; SDK 34; x86_64; OnePlus NE2210; ru)";
pub const BROWSER_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
     (KHTML, like Gecko) Chrome/124.0 Safari/537.36";

#[derive(Clone)]
pub struct Http {
    agent: ureq::Agent,
}

pub struct Response {
    pub status: u16,
    pub body: Vec<u8>,
    /// Заголовок `Content-Type` (в нижнем регистре, пустая строка — если не пришёл).
    pub content_type: String,
    /// Пары `name=value` из всех `Set-Cookie` (без атрибутов) — нужны источникам вроде my.mail.ru.
    pub set_cookies: Vec<String>,
}

impl Response {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    pub fn json<T: serde::de::DeserializeOwned>(&self) -> Result<T> {
        Ok(serde_json::from_slice(&self.body)?)
    }

    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

/// Ответ на запрос с докачкой: см. [`Http::open_range`].
pub struct RangeStream {
    pub status: u16,
    pub content_length: Option<u64>,
    pub content_range: Option<String>,
    pub reader: Box<dyn Read + Send + 'static>,
}

pub type Headers<'a> = &'a [(&'a str, &'a str)];

impl Default for Http {
    fn default() -> Self {
        Self::new()
    }
}

impl Http {
    pub fn new() -> Self {
        // Быстро отказываемся от недоступного адреса — дальше сработает запасное зеркало.
        Self::with_timeouts(5, 30)
    }

    /// Агент для обложек: отдельный пул соединений и короткие таймауты,
    /// чтобы медленный CDN не мешал запросам к API (и входу в аккаунт).
    pub fn for_images() -> Self {
        // Много параллельных загрузок с одного CDN: держим пул открытых соединений, чтобы не
        // проходить TLS-рукопожатие заново для каждой обложки (по умолчанию в ureq — всего 3 на хост).
        let config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(15)))
            .timeout_connect(Some(Duration::from_secs(4)))
            .user_agent(BROWSER_USER_AGENT)
            .max_idle_connections(64)
            .max_idle_connections_per_host(16)
            .build();
        Self { agent: config.into() }
    }

    /// Агент для **загрузки больших файлов**.
    ///
    /// У обычного агента (`new`) стоит общий таймаут запроса 30 с, и в `ureq` 3 он покрывает и чтение
    /// тела ответа: любая серия, которая качалась дольше полуминуты, обрывалась на середине. Здесь общего
    /// таймаута нет — ограничены только установка соединения, ожидание заголовков и **пауза между
    /// порциями данных** (`timeout_per_read`): живое, но медленное соединение не рвётся, а зависшее
    /// обнаруживается за полминуты и докачивается с места обрыва.
    pub fn for_downloads() -> Self {
        let config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(None)
            .timeout_connect(Some(Duration::from_secs(12)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .timeout_per_read(Some(Duration::from_secs(30)))
            .user_agent(BROWSER_USER_AGENT)
            .build();
        Self { agent: config.into() }
    }

    /// Агент с заданными таймаутами (секунды): на соединение и на весь запрос.
    pub fn with_timeouts(connect_secs: u64, global_secs: u64) -> Self {
        let config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(global_secs)))
            .timeout_connect(Some(Duration::from_secs(connect_secs)))
            .user_agent(BROWSER_USER_AGENT)
            .build();
        Self { agent: config.into() }
    }

    /// Лёгкая проверка доступности (HEAD). Любой HTTP-ответ означает, что узел достижим
    /// (включая TLS-рукопожатие), поэтому 404/405 тоже считаются успехом.
    pub fn ping(&self, url: &str) -> Result<u16> {
        let resp = self.agent.head(url).call()?;
        Ok(resp.status().as_u16())
    }

    /// `HEAD` без следования редиректам: возвращает код ответа как есть. Для CDN, который на существующий файл
    /// отвечает `3xx` на другой узел, а на отсутствующий — `404`, это самая дешёвая проверка наличия файла.
    pub fn probe(&self, url: &str, headers: Headers) -> Result<u16> {
        let mut req = self.agent.head(url);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let resp = req.config().max_redirects(0).build().call()?;
        Ok(resp.status().as_u16())
    }

    fn read_all(mut resp: ureq::http::Response<ureq::Body>) -> Result<Response> {
        let status = resp.status().as_u16();
        let content_type = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_lowercase();
        let set_cookies = resp
            .headers()
            .get_all("set-cookie")
            .iter()
            .filter_map(|v| v.to_str().ok())
            .filter_map(|c| c.split(';').next())
            .map(|c| c.trim().to_string())
            .filter(|c| !c.is_empty())
            .collect();
        let body = resp
            .body_mut()
            .with_config()
            .limit(64 * 1024 * 1024)
            .read_to_vec()
            .map_err(|e| Error::Network(e.to_string()))?;
        Ok(Response { status, body, content_type, set_cookies })
    }

    pub fn get(&self, url: &str, headers: Headers) -> Result<Response> {
        let mut req = self.agent.get(url);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        Self::read_all(req.call()?)
    }

    /// GET с повторами при сетевых сбоях и ответах 5xx/429.
    pub fn get_retry(&self, url: &str, headers: Headers, attempts: u32) -> Result<Response> {
        let mut last: Option<Error> = None;
        for attempt in 0..attempts.max(1) {
            match self.get(url, headers) {
                Ok(resp) if resp.status < 500 && resp.status != 429 => return Ok(resp),
                Ok(resp) => last = Some(Error::Status(resp.status)),
                Err(e) => last = Some(e),
            }
            std::thread::sleep(Duration::from_millis(300 * (attempt as u64 + 1)));
        }
        Err(last.unwrap_or_else(|| Error::msg("запрос не выполнен")))
    }

    pub fn post_form(&self, url: &str, form: &[(&str, &str)], headers: Headers) -> Result<Response> {
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(form.iter().copied())
            .finish();
        self.send_body("POST", url, "application/x-www-form-urlencoded", body, headers)
    }

    pub fn post_json(&self, url: &str, json: &serde_json::Value, headers: Headers) -> Result<Response> {
        self.send_body("POST", url, "application/json", json.to_string(), headers)
    }

    pub fn send_json(
        &self,
        method: &str,
        url: &str,
        json: &serde_json::Value,
        headers: Headers,
    ) -> Result<Response> {
        self.send_body(method, url, "application/json", json.to_string(), headers)
    }

    fn send_body(
        &self,
        method: &str,
        url: &str,
        content_type: &str,
        body: String,
        headers: Headers,
    ) -> Result<Response> {
        let mut req = match method {
            "PATCH" => self.agent.patch(url),
            "PUT" => self.agent.put(url),
            _ => self.agent.post(url),
        };
        req = req.header("Content-Type", content_type);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        Self::read_all(req.send(body)?)
    }

    /// Потоковое чтение с поддержкой докачки (`Range`). Сжатие отключено (`identity`), чтобы
    /// `Content-Length` и `Content-Range` соответствовали реальным байтам файла.
    pub fn open_range(&self, url: &str, headers: Headers, from: u64) -> Result<RangeStream> {
        let mut req = self.agent.get(url).header("Accept-Encoding", "identity");
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        if from > 0 {
            req = req.header("Range", format!("bytes={from}-"));
        }
        let resp = req.call()?;
        let status = resp.status().as_u16();
        let content_length = resp.body().content_length();
        let content_range =
            resp.headers().get("content-range").and_then(|v| v.to_str().ok()).map(str::to_string);
        Ok(RangeStream { status, content_length, content_range, reader: Box::new(resp.into_body().into_reader()) })
    }

    /// Потоковое чтение (для больших файлов). Возвращает статус, длину и читатель.
    pub fn open_stream(
        &self,
        url: &str,
        headers: Headers,
    ) -> Result<(u16, Option<u64>, Box<dyn Read + Send + 'static>)> {
        let mut req = self.agent.get(url);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let resp = req.call()?;
        let status = resp.status().as_u16();
        let len = resp.body().content_length();
        Ok((status, len, Box::new(resp.into_body().into_reader())))
    }
}

/// Абсолютная ссылка из относительной (`//host/x`, `/x`, `x`).
pub fn absolutize(base: &str, link: &str) -> String {
    let link = link.trim().replace("\\/", "/");
    if link.starts_with("http://") || link.starts_with("https://") {
        return link;
    }
    if let Some(rest) = link.strip_prefix("//") {
        return format!("https://{rest}");
    }
    match url::Url::parse(base).and_then(|b| b.join(&link)) {
        Ok(u) => u.to_string(),
        Err(_) => link,
    }
}
