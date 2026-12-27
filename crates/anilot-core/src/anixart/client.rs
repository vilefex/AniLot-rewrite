//! Клиент API Anixart (замена `libanixart.xcframework`).
//!
//! Пути и формат запросов взяты из публичных обратных исследований API
//! (AnixartJS / anixart.py). Токен передаётся параметром `token`.

use super::models::*;
use super::routes;
use crate::external::{self, Catalog as ExtCatalog, Layout, Query};
use crate::http::{Http, ANIXART_USER_AGENT};
use crate::{Error, Result};
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

pub const BASE_URL: &str = "https://api-s.anixsekai.com";
pub const BASE_URL_ALT: &str = "https://api.anixsekai.com";
/// Зеркало для России (из общего списка зеркал). Его ставят в очередь автоматически,
/// если основной адрес недоступен (блокировка провайдера, сбой DNS и т. п.).
pub const BASE_URL_RU: &str = "https://api-s2.anixsekai.com";
const ENDPOINTS_URL: &str =
    "https://raw.githubusercontent.com/AnixHelper/pages/refs/heads/main/urls.json";

/// Последний адрес, который ответил. Общий для всех клиентов процесса.
struct Working {
    base: String,
    /// Адрес, который просил пользователь (настройка «альтернативное подключение»).
    preferred: String,
    at: Instant,
}

static WORKING_BASE: Mutex<Option<Working>> = Mutex::new(None);

/// Короткий отрицательный кэш: если все зеркала не отвечают, параллельные экраны
/// не должны каждый по очереди запускать шестисекундную проверку всех адресов.
struct FailedProbe {
    preferred: String,
    at: Instant,
}
static FAILED_PROBE: Mutex<Option<FailedProbe>> = Mutex::new(None);

/// Чтобы параллельные запросы не запускали проверку зеркал по нескольку раз.
static PROBE_LOCK: Mutex<()> = Mutex::new(());
/// Через сколько запомненный адрес считается устаревшим и зеркала проверяются заново.
const WORKING_TTL: Duration = Duration::from_secs(5 * 60);
const FAILED_PROBE_TTL: Duration = Duration::from_secs(15);
/// Преимущество выбранного адреса в гонке зеркал.
const PREFERRED_HEAD_START: Duration = Duration::from_millis(350);

fn cached_base(preferred: &str) -> Option<String> {
    let g = WORKING_BASE.lock().ok()?;
    let w = g.as_ref()?;
    (w.preferred == preferred && w.at.elapsed() < WORKING_TTL).then(|| w.base.clone())
}

fn remember_base(base: &str, preferred: &str) {
    if let Ok(mut g) = WORKING_BASE.lock() {
        *g = Some(Working { base: base.to_string(), preferred: preferred.to_string(), at: Instant::now() });
    }
    if let Ok(mut g) = FAILED_PROBE.lock() {
        *g = None;
    }
}

fn probe_failed_recently(preferred: &str) -> bool {
    let Ok(g) = FAILED_PROBE.lock() else { return false; };
    g.as_ref().is_some_and(|p| p.preferred == preferred && p.at.elapsed() < FAILED_PROBE_TTL)
}

fn remember_probe_failure(preferred: &str) {
    if let Ok(mut g) = FAILED_PROBE.lock() {
        *g = Some(FailedProbe { preferred: preferred.to_string(), at: Instant::now() });
    }
}

fn forget_base(base: &str) {
    if let Ok(mut g) = WORKING_BASE.lock() {
        if g.as_ref().is_some_and(|w| w.base == base) {
            *g = None;
        }
    }
}

/// Параллельно проверяет зеркала и возвращает первое ответившее. Первый в списке
/// (выбранный пользователем) получает небольшую фору. Вместо последовательных
/// таймаутов по 8 с на каждый недоступный адрес выбор занимает один RTT.
fn probe_fastest(bases: &[String]) -> Option<String> {
    let (tx, rx) = mpsc::channel::<(String, bool)>();
    for (i, base) in bases.iter().enumerate() {
        let (base, tx) = (base.clone(), tx.clone());
        std::thread::spawn(move || {
            if i > 0 {
                std::thread::sleep(PREFERRED_HEAD_START);
            }
            let ok = Http::with_timeouts(3, 5).ping(&format!("{base}/")).is_ok();
            let _ = tx.send((base, ok));
        });
    }
    drop(tx);
    let deadline = Instant::now() + Duration::from_secs(6);
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        match rx.recv_timeout(left) {
            Ok((base, true)) => return Some(base),
            Ok(_) => continue,
            Err(_) => break,
        }
    }
    None
}

#[derive(Clone)]
pub struct AnixartClient {
    http: Http,
    base: String,
    token: Option<String>,
    /// Адрес зафиксирован: без проверки зеркал и повторов на других адресах (локальные тесты, свой сервер).
    fixed: bool,
}

fn enc(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

/// Заголовки одного запроса к API. `Sign` одноразовый, поэтому значения владеют строками.
struct ApiHeaders(Vec<(&'static str, String)>);

impl ApiHeaders {
    /// Вызывает `f` с заголовками в виде среза, который принимают методы [`Http`].
    fn with<R>(&self, f: impl FnOnce(&[(&str, &str)]) -> R) -> R {
        let pairs: Vec<(&str, &str)> = self.0.iter().map(|(k, v)| (*k, v.as_str())).collect();
        f(pairs.as_slice())
    }
}

impl AnixartClient {
    pub fn new(http: Http, alternative: bool) -> Self {
        let base = if alternative { BASE_URL_ALT } else { BASE_URL };
        Self { http, base: base.to_string(), token: None, fixed: false }
    }

    /// Клиент для одного заданного адреса: зеркала не проверяются и запрос не повторяется на других адресах.
    /// Нужен тестам (локальный сервер) и пользователям собственного сервера.
    pub fn with_fixed_base(http: Http, base: &str) -> Self {
        Self { http, base: base.trim_end_matches('/').to_string(), token: None, fixed: true }
    }

    /// Универсальный вызов маршрута из таблицы [`routes`]: подставляет `args` в путь, добавляет токен и `query`,
    /// для POST отправляет `body` (JSON; `None` — `{}`). Возвращает разобранный JSON ответа (`code != 0` — ошибка).
    pub fn call(
        &self,
        route: &routes::Route,
        args: &[&dyn std::fmt::Display],
        query: &[(&str, String)],
        body: Option<&Value>,
    ) -> Result<Value> {
        let path = route.path(args).map_err(Error::msg)?;
        match route.method {
            routes::Method::Get => self.get_value(&path, query),
            routes::Method::Post => self.post_value_q(&path, query, body.unwrap_or(&json!({}))),
        }
    }

    pub fn with_token(mut self, token: Option<String>) -> Self {
        self.token = token.filter(|t| !t.is_empty());
        self
    }

    pub fn set_token(&mut self, token: Option<String>) {
        self.token = token.filter(|t| !t.is_empty());
    }

    pub fn token(&self) -> Option<&str> {
        self.token.as_deref()
    }

    pub fn is_authorized(&self) -> bool {
        self.token.is_some()
    }

    pub fn set_base_url(&mut self, base: &str) {
        self.base = base.trim_end_matches('/').to_string();
    }

    /// Актуальный адрес API из общего списка зеркал (как в AnixartJS).
    pub fn discover_base_url(http: &Http) -> Option<String> {
        let resp = http.get(ENDPOINTS_URL, &[]).ok()?;
        let v: Value = resp.json().ok()?;
        let url = v.get("default")?.get("api_url")?.as_str()?;
        Some(url.trim_end_matches('/').to_string())
    }

    fn url(&self, path: &str, query: &[(&str, String)]) -> String {
        let mut url = format!("{}{}", self.base, path);
        let mut sep = if url.contains('?') { '&' } else { '?' };
        if let Some(token) = &self.token {
            url.push(sep);
            url.push_str(&format!("token={}", enc(token)));
            sep = '&';
        }
        for (k, v) in query {
            url.push(sep);
            url.push_str(&format!("{k}={}", enc(v)));
            sep = '&';
        }
        url
    }

    fn candidate_bases(&self) -> Vec<String> {
        let mut bases: Vec<String> = Vec::new();
        for b in [self.base.as_str(), BASE_URL, BASE_URL_RU, BASE_URL_ALT] {
            let b = b.trim_end_matches('/').to_string();
            if !b.is_empty() && !bases.contains(&b) {
                bases.push(b);
            }
        }
        bases
    }

    /// Самый быстрый доступный адрес: из кэша либо после параллельной проверки зеркал.
    fn pick_base(&self) -> Option<String> {
        let preferred = self.base.trim_end_matches('/').to_string();
        if let Some(b) = cached_base(&preferred) {
            return Some(b);
        }
        if probe_failed_recently(&preferred) {
            return None;
        }
        let _guard = PROBE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(b) = cached_base(&preferred) {
            return Some(b);
        }
        if probe_failed_recently(&preferred) {
            return None;
        }
        match probe_fastest(&self.candidate_bases()) {
            Some(base) => {
                remember_base(&base, &preferred);
                Some(base)
            }
            None => {
                remember_probe_failure(&preferred);
                None
            }
        }
    }

    /// Прогрев: выбирает рабочий адрес заранее (при запуске), чтобы первый запрос
    /// и вход в аккаунт не ждали проверки зеркал. Блокирующий — вызывать в фоне.
    pub fn warm_up(&self) {
        let _ = self.pick_base();
        self.refresh_toggles();
    }

    /// Подтягивает динамический `codecProfile` из `/config/toggles` — приложение делает это при старте,
    /// а сервер ждёт значение в заголовке `X-Codec-Profile`. Ошибки не критичны: без профиля шлётся базовое значение.
    pub fn refresh_toggles(&self) {
        let query = [
            ("version_code", super::sign::version_code().to_string()),
            ("is_beta", super::sign::is_beta().to_string()),
        ];
        if let Ok(v) = self.get_value("/config/toggles", &query) {
            let profile = v.get("codecProfile").and_then(|p| match p {
                Value::String(s) => Some(s.clone()),
                Value::Number(n) => Some(n.to_string()),
                _ => None,
            });
            super::sign::set_codec_profile(profile.as_deref());
        }
    }

    /// Выполняет запрос и, если сервер недоступен (сеть, DNS, 5xx), пробует остальные зеркала.
    /// Первым берётся самый быстрый адрес (см. [`probe_fastest`]). Ошибки API (4xx, `code != 0`) не повторяются.
    fn failover(
        &self,
        op: impl Fn(&AnixartClient) -> Result<crate::http::Response>,
    ) -> Result<crate::http::Response> {
        if self.fixed {
            return op(self);
        }
        let preferred = self.base.trim_end_matches('/').to_string();
        let fast = self.pick_base();
        let mut bases: Vec<String> = Vec::new();
        match fast {
            Some(base) => {
                bases.push(base);
                // Keep at most two backups: mobile requests have a strict timeout,
                // and trying every mirror sequentially made a dead network look frozen.
                for base in self.candidate_bases() {
                    if bases.len() >= 3 { break; }
                    if !bases.contains(&base) {
                        bases.push(base);
                    }
                }
            }
            // All hosts failed the parallel probe. Try the requested host once only;
            // don't repeat the same failed connectivity test as four long HTTP calls.
            None => bases.push(preferred.clone()),
        }
        let mut last: Option<Error> = None;
        for base in bases {
            let mut c = self.clone();
            c.base = base.clone();
            match op(&c) {
                Ok(resp) if resp.status < 500 => {
                    remember_base(&base, &preferred);
                    return Ok(resp);
                }
                Ok(resp) => {
                    forget_base(&base);
                    last = Some(Error::Status(resp.status));
                }
                Err(e) if matches!(e, Error::Network(_)) || matches!(e, Error::Status(s) if s >= 500) => {
                    forget_base(&base);
                    last = Some(e)
                }
                Err(e) => return Err(e),
            }
        }
        Err(last.unwrap_or_else(|| Error::msg("сервер недоступен")))
    }

    /// Заголовки мобильного клиента Anixart 11: `User-Agent`, `Sign`, `X-Media-Session`, `X-Codec-Profile`, `API-Version`.
    /// `Sign` одноразовый и собирается на каждый запрос (см. [`super::sign`]).
    fn headers() -> ApiHeaders {
        ApiHeaders(super::sign::api_headers(ANIXART_USER_AGENT))
    }

    fn check(&self, resp: crate::http::Response) -> Result<Value> {
        if !resp.ok() {
            return Err(Error::Status(resp.status));
        }
        let value: Value = resp.json()?;
        if let Some(code) = value.get("code").and_then(Value::as_i64) {
            if code != 0 {
                return Err(Error::Api(code));
            }
        }
        Ok(value)
    }

    fn get_value(&self, path: &str, query: &[(&str, String)]) -> Result<Value> {
        let resp = self.failover(|c| Self::headers().with(|h| c.http.get_retry(&c.url(path, query), h, 1)))?;
        self.check(resp)
    }

    fn post_value(&self, path: &str, body: &Value) -> Result<Value> {
        let resp = self.failover(|c| Self::headers().with(|h| c.http.post_json(&c.url(path, &[]), body, h)))?;
        self.check(resp)
    }

    fn post_value_q(&self, path: &str, query: &[(&str, String)], body: &Value) -> Result<Value> {
        let resp = self.failover(|c| Self::headers().with(|h| c.http.post_json(&c.url(path, query), body, h)))?;
        self.check(resp)
    }

    fn field<T: DeserializeOwned + Default>(value: &Value, key: &str) -> Result<T> {
        match value.get(key) {
            None | Some(Value::Null) => Ok(T::default()),
            Some(v) => Ok(serde_json::from_value(v.clone())?),
        }
    }

    fn page<T: DeserializeOwned>(value: &Value) -> Result<Page<T>> {
        let mut items = Vec::new();
        if let Some(Value::Array(arr)) = value.get("content").or_else(|| value.get("releases")) {
            for v in arr {
                if let Ok(item) = serde_json::from_value::<T>(v.clone()) {
                    items.push(item);
                }
            }
        }
        let n = |k: &str| value.get(k).and_then(Value::as_i64).unwrap_or(0);
        Ok(Page {
            items,
            page: n("current_page") as i32,
            total_pages: n("total_page_count") as i32,
            total_count: n("total_count"),
        })
    }

    // ───────────────────────── Авторизация ─────────────────────────

    pub fn sign_in(&self, login: &str, password: &str) -> Result<Session> {
        // Для авторизации используем только документированный POST с URL-encoded телом.
        // Пароль нельзя помещать в query string: URL может попасть в логи прокси и сервера.
        // Сначала пробуем ранее выбранное/самое быстрое зеркало, затем остальные — по одному разу.
        let preferred = self.base.trim_end_matches('/').to_string();
        let mut bases = self.candidate_bases();
        if let Some(fast) = self.pick_base() {
            bases.retain(|base| base != &fast);
            bases.insert(0, fast);
        }

        let mut code_one_hosts = Vec::new();
        let mut last_error = None;
        for base in bases {
            let response = Self::headers().with(|h| {
                self.http.post_form(
                    &format!("{base}/auth/signIn"),
                    &[("login", login), ("password", password)],
                    h,
                )
            });

            let response = match response {
                Ok(response) => response,
                Err(error) => {
                    last_error = Some(error);
                    continue;
                }
            };

            match Self::parse_session(&response) {
                Ok(session) => {
                    remember_base(&base, &preferred);
                    return Ok(session);
                }
                Err(Error::Api(1)) => {
                    // Это общая ошибка сервера, а не подтверждение неправильного логина/пароля.
                    code_one_hosts.push(base);
                }
                Err(error @ (Error::Api(2) | Error::Api(3))) => return Err(error),
                Err(error) => last_error = Some(error),
            }
        }

        if !code_one_hosts.is_empty() {
            let hosts = code_one_hosts
                .iter()
                .filter_map(|base| url::Url::parse(base).ok()?.host_str().map(str::to_string))
                .collect::<Vec<_>>()
                .join(", ");
            let suffix = if last_error.is_some() {
                " Другие зеркала не ответили или вернули HTTP-ошибку."
            } else {
                ""
            };
            return Err(Error::msg(format!(
                "Anixart вернул общую ошибку входа (code 1) на сервере: {hosts}.{suffix} \
                 Это не означает, что логин или пароль неверны. Проверьте вход в официальном приложении Anixart \
                 и повторите попытку позже."
            )));
        }

        Err(last_error.unwrap_or_else(|| Error::msg("Не удалось подключиться к серверам Anixart")))
    }

    fn parse_session(resp: &crate::http::Response) -> Result<Session> {
        if !resp.ok() {
            return Err(Error::Status(resp.status));
        }
        let value: Value = resp.json()?;
        match value.get("code").and_then(Value::as_i64).unwrap_or(0) {
            0 => {}
            2 => return Err(Error::msg("Неверный логин")),
            3 => return Err(Error::msg("Неверный пароль")),
            other => return Err(Error::Api(other)),
        }
        let token = value
            .pointer("/profileToken/token")
            .and_then(Value::as_str)
            .ok_or_else(|| Error::msg("в ответе нет токена"))?
            .to_string();
        let profile: Profile = Self::field(&value, "profile")?;
        Ok(Session { token, profile_id: profile.id, login: profile.login, avatar: profile.avatar })
    }

    /// Запрос восстановления пароля (шаг 1). Возвращает `hash` для шага 2.
    pub fn restore(&self, email_or_login: &str) -> Result<String> {
        let v = self.post_form_value("/auth/restore", &[("login", email_or_login)])?;
        Ok(v.get("hash").and_then(Value::as_str).unwrap_or_default().to_string())
    }

    pub fn restore_verify(&self, login: &str, password: &str, hash: &str, code: &str) -> Result<Session> {
        let value = self.post_form_value(
            "/auth/restore/verify",
            &[("login", login), ("password", password), ("hash", hash), ("code", code)],
        )?;
        let token = value
            .pointer("/profileToken/token")
            .and_then(Value::as_str)
            .ok_or_else(|| Error::msg("в ответе нет токена"))?
            .to_string();
        let profile: Profile = Self::field(&value, "profile")?;
        Ok(Session { token, profile_id: profile.id, login: profile.login, avatar: profile.avatar })
    }

    fn post_form_value(&self, path: &str, form: &[(&str, &str)]) -> Result<Value> {
        let resp = self.failover(|c| Self::headers().with(|h| c.http.post_form(&c.url(path, &[]), form, h)))?;
        self.check(resp)
    }

    // ───────────────────────── Релизы ─────────────────────────

    pub fn release(&self, id: i64) -> Result<Release> {
        let v = self.get_value(&format!("/release/{id}"), &[])?;
        Self::field(&v, "release")
    }

    pub fn random_release(&self) -> Result<Release> {
        let v = self.get_value("/release/random", &[])?;
        Self::field(&v, "release")
    }

    pub fn search_releases(&self, query: &str, page: i32) -> Result<Page<Release>> {
        let v = self.post_value(&format!("/search/releases/{page}"), &json!({"query": query, "searchBy": 0}))?;
        Self::page(&v)
    }

    pub fn filter_releases(&self, filter: &Value, page: i32) -> Result<Page<Release>> {
        let v = self.post_value(&format!("/filter/{page}"), filter)?;
        Self::page(&v)
    }

    pub fn discover_watching(&self, page: i32) -> Result<Page<Release>> {
        let v = self.post_value(&format!("/discover/watching/{page}"), &json!({}))?;
        Self::page(&v)
    }

    /// Баннеры «Интересное» для блока «Обзор». Эндпоинт устаревший — вызывающий код должен
    /// спокойно переживать ошибку и пустой ответ.
    pub fn discover_interesting(&self) -> Result<Vec<Interesting>> {
        let v = self.post_value("/discover/interesting", &json!({}))?;
        Ok(Self::page::<Interesting>(&v)?.items)
    }

    /// «Обсуждаемое» (тоже устаревший эндпоинт, см. выше).
    pub fn discover_discussing(&self) -> Result<Page<Release>> {
        let v = self.post_value("/discover/discussing", &json!({}))?;
        Self::page(&v)
    }

    /// Готовая выборка каталога (онгоинги, анонсы, вышедшее, популярное…).
    pub fn catalog(&self, kind: Catalog, page: i32) -> Result<Page<Release>> {
        self.filter_releases(&kind.filter(), page)
    }

    /// Проверка сессии: `Ok(true)` — токен рабочий, `Ok(false)` — сервер его отверг
    /// (истёк / отозван), `Err` — сеть недоступна, и делать выводы рано.
    pub fn session_valid(&self, profile_id: i64) -> Result<bool> {
        match self.profile(profile_id) {
            Ok(_) => Ok(true),
            Err(Error::Api(_)) | Err(Error::Status(401)) | Err(Error::Status(403)) => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// Сервер явно отверг токен (`code 401` / HTTP 401): сессию нужно обновить повторным входом.
    /// `Ok(false)` — токен принят **или** причина другая (сеть, сбой сервера): выводов делать рано.
    pub fn session_rejected(&self, profile_id: i64) -> Result<bool> {
        match self.profile(profile_id) {
            Ok(_) => Ok(false),
            Err(e) if e.is_unauthorized() => Ok(true),
            Err(Error::Network(_)) => Err(Error::msg("нет связи с сервером")),
            Err(_) => Ok(false),
        }
    }

    /// Рекомендации главной. Сервер требует параметр `previous_page` (номер предыдущей
    /// загруженной страницы, для первой — 0): без него приложение Anixart получало ошибку,
    /// и блок «Рекомендации» оставался пустым. Если POST отвергнут — пробуем GET.
    pub fn discover_recommendations(&self, page: i32, previous_page: i32) -> Result<Page<Release>> {
        let path = format!("/discover/recommendations/{page}");
        let query = [("previous_page", previous_page.to_string())];
        let v = match self.post_value_q(&path, &query, &json!({})) {
            Ok(v) => v,
            Err(first) => match self.get_value(&path, &query) {
                Ok(v) => v,
                Err(_) => return Err(first),
            },
        };
        Self::page(&v)
    }

    /// Запасной вариант, если серверные рекомендации недоступны или пусты (мало оценок):
    /// «Похожее» у тайтлов, которые пользователь смотрит / досмотрел / открывал,
    /// без тех, что уже лежат в его списках.
    pub fn personal_recommendations(&self) -> Result<Page<Release>> {
        let mut seeds: Vec<Release> = Vec::new();
        for status in [ListStatus::Completed, ListStatus::Watching] {
            if let Ok(page) = self.my_list(status, 0) {
                seeds.extend(page.items.into_iter().take(3));
            }
        }
        if seeds.len() < 3 {
            if let Ok(page) = self.history(0) {
                seeds.extend(page.items.into_iter().take(4));
            }
        }
        if seeds.is_empty() {
            return Err(Error::msg("Пока не на чем строить рекомендации: добавьте тайтлы в закладки или поставьте оценки."));
        }
        let mut seen: std::collections::HashSet<i64> = seeds.iter().map(|r| r.id).collect();
        let mut items: Vec<Release> = Vec::new();
        let mut loaded = 0;
        let mut queue: Vec<i64> = Vec::new();
        for r in &seeds {
            if !queue.contains(&r.id) {
                queue.push(r.id);
            }
        }
        for id in queue.into_iter().take(6) {
            let Ok(release) = self.release(id) else { continue };
            loaded += 1;
            for rec in release.recommended_releases {
                if rec.profile_list_status == 0 && seen.insert(rec.id) {
                    items.push(rec);
                }
            }
        }
        if items.is_empty() {
            return Err(if loaded == 0 { Error::msg("не удалось загрузить рекомендации") } else { Error::msg("Рекомендаций пока нет") });
        }
        items.truncate(30);
        let total = items.len() as i64;
        Ok(Page { items, page: 0, total_pages: 1, total_count: total })
    }

    pub fn schedule(&self) -> Result<Schedule> {
        let v = self.get_value("/schedule", &[])?;
        let days = [
            ("Понедельник", "monday"),
            ("Вторник", "tuesday"),
            ("Среда", "wednesday"),
            ("Четверг", "thursday"),
            ("Пятница", "friday"),
            ("Суббота", "saturday"),
            ("Воскресенье", "sunday"),
        ];
        let mut out = Schedule::default();
        for (label, key) in days {
            let list: Vec<Release> = match v.get(key) {
                Some(Value::Array(arr)) => arr
                    .iter()
                    .filter_map(|x| serde_json::from_value(x.clone()).ok())
                    .collect(),
                _ => Vec::new(),
            };
            out.days.push((label, list));
        }
        Ok(out)
    }

    pub fn release_videos(&self, id: i64) -> Result<Vec<VideoBlock>> {
        let v = self.get_value(&format!("/video/release/{id}"), &[])?;
        Self::field(&v, "blocks")
    }

    pub fn release_comments(&self, id: i64, page: i32) -> Result<Page<Comment>> {
        self.scoped_comments(CommentScope::Release, id, page)
    }

    pub fn add_comment(&self, release_id: i64, message: &str, spoiler: bool) -> Result<()> {
        self.reply_comment(release_id, message, spoiler, None, None)
    }

    /// Комментарий или ответ: `parent` — id комментария верхнего уровня, `reply_to` — кому отвечаем.
    pub fn reply_comment(
        &self,
        release_id: i64,
        message: &str,
        spoiler: bool,
        parent: Option<i64>,
        reply_to: Option<i64>,
    ) -> Result<()> {
        self.post_value(
            &format!("/release/comment/add/{release_id}"),
            &json!({"message": message, "parentCommentId": parent, "replyToProfileId": reply_to, "isSpoiler": spoiler}),
        )?;
        Ok(())
    }

    /// Все ответы на комментарий (сервер отдаёт их одной страницей, новые первыми) — в порядке переписки.
    pub fn comment_replies(&self, comment_id: i64) -> Result<Vec<Comment>> {
        // Все ответы приходят на нулевой странице.
        let page = 0;
        let v = self.post_value(&format!("/release/comment/replies/{comment_id}/{page}"), &json!({}))?;
        let mut items = Self::page::<Comment>(&resolve_refs(v))?.items;
        items.sort_by_key(|c| (c.timestamp, c.id));
        Ok(items)
    }

    /// `vote`: 1 — лайк, 2 — дизлайк. Повторная отправка того же значения снимает голос.
    pub fn comment_vote(&self, comment_id: i64, vote: i32) -> Result<()> {
        self.get_value(&format!("/release/comment/vote/{comment_id}/{vote}"), &[])?;
        Ok(())
    }

    /// Комментарии пользователя; `kind` — "release", "collection" или "article".
    pub fn profile_comments(&self, profile_id: i64, kind: &str, page: i32) -> Result<Page<Comment>> {
        let path = match kind {
            "collection" => format!("/collection/comment/all/profile/{profile_id}/{page}"),
            "article" => format!("/article/comment/all/profile/{profile_id}/{page}"),
            _ => format!("/release/comment/all/profile/{profile_id}/{page}"),
        };
        let v = self.get_value(&path, &[("sort", "0".into())])?;
        Self::page(&resolve_refs(v))
    }

    pub fn profile_collections(&self, profile_id: i64, page: i32) -> Result<Page<Collection>> {
        let v = self.get_value(&format!("/collection/all/profile/{profile_id}/{page}"), &[])?;
        Self::page(&resolve_refs(v))
    }

    // ───────────────────────── Коллекции ─────────────────────────

    /// Общий список коллекций (вкладка «Коллекции»). `where=1` — как на странице обзора в приложении.
    pub fn collections(&self, sort: CollectionSort, page: i32) -> Result<Page<Collection>> {
        let query = [
            ("previous_page", page.saturating_sub(1).max(0).to_string()),
            ("where", "1".to_string()),
            ("sort", sort.id().to_string()),
        ];
        let v = self.get_value(&format!("/collection/all/{page}"), &query)?;
        Self::page(&resolve_refs(v))
    }

    /// Поиск по коллекциям.
    pub fn search_collections(&self, query: &str, page: i32) -> Result<Page<Collection>> {
        let v = self.post_value(&format!("/search/collections/{page}"), &json!({"query": query, "searchBy": 0}))?;
        Self::page(&resolve_refs(v))
    }

    /// Одна коллекция целиком (автор, описание, счётчики). Приватная чужая коллекция, удалённая и
    /// несуществующая возвращают понятную ошибку.
    pub fn collection(&self, id: i64) -> Result<Collection> {
        let v = self.get_value(&format!("/collection/{id}"), &[]).map_err(|e| collection_error(e, COLLECTION_GET_CODES))?;
        let mut collection: Collection = Self::field(&v, "collection")?;
        if collection.id == 0 {
            collection.id = id;
        }
        Ok(collection)
    }

    /// Избранные коллекции текущего пользователя.
    pub fn collection_favorites(&self, page: i32) -> Result<Page<Collection>> {
        let v = self.get_value(&format!("/collectionFavorite/all/{page}"), &[])?;
        Self::page(&resolve_refs(v))
    }

    pub fn collection_favorite_add(&self, id: i64) -> Result<()> {
        self.get_value(&format!("/collectionFavorite/add/{id}"), &[])
            .map_err(|e| collection_error(e, COLLECTION_FAVORITE_CODES))?;
        Ok(())
    }

    pub fn collection_favorite_remove(&self, id: i64) -> Result<()> {
        self.get_value(&format!("/collectionFavorite/delete/{id}"), &[])
            .map_err(|e| collection_error(e, COLLECTION_FAVORITE_CODES))?;
        Ok(())
    }

    /// Все релизы своей коллекции без постраничной разбивки (для редактора).
    pub fn my_collection_releases(&self, id: i64) -> Result<Vec<Release>> {
        let v = self.get_value(&format!("/collectionMy/{id}/releases"), &[])?;
        Ok(Self::page::<Release>(&v)?.items)
    }

    /// Создаёт коллекцию. `releases` — id релизов в нужном порядке. Картинка загружается отдельно.
    pub fn collection_create(&self, title: &str, description: &str, is_private: bool, releases: &[i64]) -> Result<Collection> {
        let body = json!({"title": title, "description": description, "is_private": is_private, "releases": releases});
        let v = self.post_value("/collectionMy/create", &body).map_err(|e| collection_error(e, COLLECTION_EDIT_CODES))?;
        Self::field(&v, "collection")
    }

    /// Сохраняет правки своей коллекции: название, описание, приватность и полный список релизов.
    pub fn collection_edit(&self, id: i64, title: &str, description: &str, is_private: bool, releases: &[i64]) -> Result<Collection> {
        let body = json!({"title": title, "description": description, "is_private": is_private, "releases": releases});
        let v = self
            .post_value(&format!("/collectionMy/edit/{id}"), &body)
            .map_err(|e| collection_error(e, COLLECTION_EDIT_CODES))?;
        Self::field(&v, "collection")
    }

    pub fn collection_delete(&self, id: i64) -> Result<()> {
        self.get_value(&format!("/collectionMy/delete/{id}"), &[])
            .map_err(|e| collection_error(e, COLLECTION_DELETE_CODES))?;
        Ok(())
    }

    /// Быстро добавляет релиз в свою коллекцию (с экрана релиза).
    pub fn collection_release_add(&self, collection_id: i64, release_id: i64) -> Result<()> {
        self.get_value(&format!("/collectionMy/release/add/{collection_id}"), &[("release_id", release_id.to_string())])
            .map_err(|e| collection_error(e, COLLECTION_RELEASE_ADD_CODES))?;
        Ok(())
    }

    // ── Комментарии коллекций (общий код с релизами: отличается только префикс пути) ──

    pub fn collection_comments(&self, collection_id: i64, page: i32) -> Result<Page<Comment>> {
        self.scoped_comments(CommentScope::Collection, collection_id, page)
    }

    pub fn collection_add_comment(&self, collection_id: i64, message: &str, spoiler: bool) -> Result<()> {
        self.scoped_reply(CommentScope::Collection, collection_id, message, spoiler, None, None)
    }

    pub fn scoped_comments(&self, scope: CommentScope, id: i64, page: i32) -> Result<Page<Comment>> {
        let path = match scope {
            CommentScope::Release => format!("/release/comment/all/{id}/{page}"),
            CommentScope::Collection => format!("/collection/comment/all/{id}/{page}"),
        };
        let v = self.get_value(&path, &[("sort", "3".into())])?;
        Self::page(&resolve_refs(v))
    }

    /// Комментарий или ответ: `parent` — id комментария верхнего уровня, `reply_to` — кому отвечаем.
    pub fn scoped_reply(
        &self,
        scope: CommentScope,
        id: i64,
        message: &str,
        spoiler: bool,
        parent: Option<i64>,
        reply_to: Option<i64>,
    ) -> Result<()> {
        // Документация API называет поле `spoiler`, а приложение отправляет `isSpoiler` — шлём оба.
        let body = json!({
            "message": message,
            "parentCommentId": parent,
            "replyToProfileId": reply_to,
            "spoiler": spoiler,
            "isSpoiler": spoiler,
        });
        self.post_value(&match scope {
            CommentScope::Release => format!("/release/comment/add/{id}"),
            CommentScope::Collection => format!("/collection/comment/add/{id}"),
        }, &body)?;
        Ok(())
    }

    pub fn scoped_replies(&self, scope: CommentScope, comment_id: i64) -> Result<Vec<Comment>> {
        let page = 0;
        let v = self.post_value(&match scope {
            CommentScope::Release => format!("/release/comment/replies/{comment_id}/{page}"),
            CommentScope::Collection => format!("/collection/comment/replies/{comment_id}/{page}"),
        }, &json!({}))?;
        let mut items = Self::page::<Comment>(&resolve_refs(v))?.items;
        items.sort_by_key(|c| (c.timestamp, c.id));
        Ok(items)
    }

    pub fn scoped_comment_vote(&self, scope: CommentScope, comment_id: i64, vote: i32) -> Result<()> {
        self.get_value(&match scope {
            CommentScope::Release => format!("/release/comment/vote/{comment_id}/{vote}"),
            CommentScope::Collection => format!("/collection/comment/vote/{comment_id}/{vote}"),
        }, &[])?;
        Ok(())
    }

    /// Правка своего комментария.
    pub fn scoped_comment_edit(&self, scope: CommentScope, comment_id: i64, message: &str, spoiler: bool) -> Result<()> {
        let body = json!({"message": message, "spoiler": spoiler, "isSpoiler": spoiler});
        self.post_value(&match scope {
            CommentScope::Release => format!("/release/comment/edit/{comment_id}"),
            CommentScope::Collection => format!("/collection/comment/edit/{comment_id}"),
        }, &body)?;
        Ok(())
    }

    pub fn scoped_comment_delete(&self, scope: CommentScope, comment_id: i64) -> Result<()> {
        self.get_value(&match scope {
            CommentScope::Release => format!("/release/comment/delete/{comment_id}"),
            CommentScope::Collection => format!("/collection/comment/delete/{comment_id}"),
        }, &[])?;
        Ok(())
    }

    pub fn collection_releases(&self, collection_id: i64, page: i32) -> Result<Page<Release>> {
        let v = self.get_value(&format!("/collection/{collection_id}/releases/{page}"), &[])?;
        Self::page(&v)
    }

    pub fn vote(&self, release_id: i64, stars: i32) -> Result<()> {
        self.get_value(&format!("/release/vote/add/{release_id}/{stars}"), &[])?;
        Ok(())
    }

    pub fn unvote(&self, release_id: i64) -> Result<()> {
        self.get_value(&format!("/release/vote/delete/{release_id}"), &[])?;
        Ok(())
    }

    // ───────────────────────── Профиль и списки ─────────────────────────

    pub fn profile(&self, id: i64) -> Result<Profile> {
        let v = self.get_value(&format!("/profile/{id}"), &[])?;
        let mut profile: Profile = Self::field(&v, "profile")?;
        // «Это я» приходит на верхнем уровне ответа (`is_my_profile`), а не внутри `profile`.
        if v.get("is_my_profile").and_then(Value::as_bool).unwrap_or(false) {
            profile.is_me = true;
        }
        Ok(profile)
    }

    pub fn my_list(&self, status: ListStatus, page: i32) -> Result<Page<Release>> {
        let v = self.get_value(&format!("/profile/list/all/{}/{page}", status.id()), &[("sort", "1".into())])?;
        Self::page(&v)
    }

    pub fn profile_list(&self, profile_id: i64, status: ListStatus, page: i32) -> Result<Page<Release>> {
        let v = self.get_value(
            &format!("/profile/list/all/{profile_id}/{}/{page}", status.id()),
            &[("sort", "1".into())],
        )?;
        Self::page(&v)
    }

    /// Поиск по закладкам (список статуса).
    pub fn search_list(&self, status: ListStatus, query: &str, page: i32) -> Result<Page<Release>> {
        let v = self.post_value(
            &format!("/search/profile/list/{}/{page}", status.id()),
            &json!({"query": query, "searchBy": 0}),
        )?;
        Self::page(&v)
    }

    pub fn list_add(&self, status: ListStatus, release_id: i64) -> Result<()> {
        self.get_value(&format!("/profile/list/add/{}/{release_id}", status.id()), &[])?;
        Ok(())
    }

    pub fn list_remove(&self, status: ListStatus, release_id: i64) -> Result<()> {
        self.get_value(&format!("/profile/list/delete/{}/{release_id}", status.id()), &[])?;
        Ok(())
    }

    pub fn favorites(&self, page: i32) -> Result<Page<Release>> {
        let v = self.get_value(&format!("/favorite/all/{page}"), &[("sort", "1".into())])?;
        Self::page(&v)
    }

    pub fn favorite_add(&self, release_id: i64) -> Result<()> {
        self.get_value(&format!("/favorite/add/{release_id}"), &[])?;
        Ok(())
    }

    pub fn favorite_remove(&self, release_id: i64) -> Result<()> {
        self.get_value(&format!("/favorite/delete/{release_id}"), &[])?;
        Ok(())
    }

    pub fn history(&self, page: i32) -> Result<Page<Release>> {
        let v = self.get_value(&format!("/history/{page}"), &[])?;
        Self::page(&v)
    }

    pub fn profile_votes(&self, profile_id: i64, page: i32) -> Result<Page<Release>> {
        let v = self.get_value(&format!("/profile/vote/release/voted/{profile_id}/{page}"), &[("sort", "1".into())])?;
        Self::page(&v)
    }

    // ───────────────────────── Друзья ─────────────────────────

    pub fn friends(&self, profile_id: i64, page: i32) -> Result<Page<Profile>> {
        let v = self.get_value(&format!("/profile/friend/all/{profile_id}/{page}"), &[])?;
        Self::page(&v)
    }

    /// Поиск пользователей по логину (чтобы найти новых друзей).
    pub fn search_profiles(&self, query: &str, page: i32) -> Result<Page<Profile>> {
        let v = self.post_value(&format!("/search/profiles/{page}"), &json!({"query": query, "searchBy": 0}))?;
        Self::page(&resolve_refs(v))
    }

    /// Отправляет заявку в друзья (или принимает входящую). Возвращает новое состояние дружбы.
    pub fn friend_request_send(&self, profile_id: i64) -> Result<Option<i32>> {
        let v = self.get_value(&format!("/profile/friend/request/send/{profile_id}"), &[])?;
        Ok(v.get("friend_status").and_then(Value::as_i64).map(|s| s as i32))
    }

    /// Отменяет заявку / убирает из друзей.
    pub fn friend_request_remove(&self, profile_id: i64) -> Result<Option<i32>> {
        let v = self.get_value(&format!("/profile/friend/request/remove/{profile_id}"), &[])?;
        Ok(v.get("friend_status").and_then(Value::as_i64).map(|s| s as i32))
    }

    // ───────────────────────── Лента ─────────────────────────

    /// Лента подписок (для гостя сервер отдаёт общую). `channel_id` — только статьи одного канала.
    pub fn feed(&self, page: i32, channel_id: Option<i64>) -> Result<Page<Article>> {
        let mut query: Vec<(&str, String)> = Vec::new();
        if let Some(id) = channel_id {
            query.push(("channel_id", id.to_string()));
        }
        let v = self.get_value(&format!("/feed/all/{page}"), &query)?;
        Self::page(&v)
    }

    /// Свежие статьи всех каналов.
    pub fn feed_latest(&self, page: i32) -> Result<Page<Article>> {
        let v = self.get_value(&format!("/feed/latest/all/{page}"), &[])?;
        Self::page(&v)
    }

    pub fn article(&self, id: i64) -> Result<Article> {
        let v = self.get_value(&format!("/article/{id}"), &[])?;
        Self::field(&v, "article")
    }

    /// Голос за статью: `1` — «за», `2` — «против».
    pub fn article_vote(&self, id: i64, vote: i32) -> Result<()> {
        self.get_value(&format!("/article/vote/{id}/{vote}"), &[])?;
        Ok(())
    }

    pub fn article_comments(&self, id: i64, page: i32) -> Result<Page<Comment>> {
        let v = self.get_value(&format!("/article/comment/all/{id}/{page}"), &[("sort", "3".into())])?;
        Self::page(&resolve_refs(v))
    }

    /// Комментарий к статье (посту ленты). `parent` и `reply_to` — для ответа внутри ветки.
    pub fn add_article_comment(
        &self,
        article_id: i64,
        message: &str,
        spoiler: bool,
        parent: Option<i64>,
        reply_to: Option<i64>,
    ) -> Result<()> {
        self.post_value(
            &format!("/article/comment/add/{article_id}"),
            &json!({"message": message, "parentCommentId": parent, "replyToProfileId": reply_to, "isSpoiler": spoiler}),
        )?;
        Ok(())
    }

    pub fn channel(&self, id: i64) -> Result<Channel> {
        let v = self.get_value(&format!("/channel/{id}"), &[])?;
        Self::field(&v, "channel")
    }

    pub fn channel_articles(&self, id: i64, page: i32) -> Result<Page<Article>> {
        let v = self.post_value(&format!("/channel/{id}/article/all/{page}"), &json!({}))?;
        Self::page(&v)
    }

    pub fn channel_subscribe(&self, id: i64) -> Result<()> {
        self.post_value(&format!("/channel/subscribe/{id}"), &json!({}))?;
        Ok(())
    }

    pub fn channel_unsubscribe(&self, id: i64) -> Result<()> {
        self.post_value(&format!("/channel/unsubscribe/{id}"), &json!({}))?;
        Ok(())
    }

    /// Каналы, на которые подписан пользователь.
    pub fn channels_subscribed(&self, page: i32) -> Result<Page<Channel>> {
        let v = self.get_value(&format!("/channel/subscription/all/{page}"), &[])?;
        Self::page(&v)
    }

    pub fn channels_recommended(&self, page: i32) -> Result<Page<Channel>> {
        let v = self.get_value(&format!("/channel/recommendations/{page}"), &[])?;
        Self::page(&v)
    }

    // ───────────────────────── Серии ─────────────────────────

    // Официальный список Anixart дополняется внешними каталогами (AnimeLib, AnimeVost, SameBand, YummyAnime) —
    // см. модуль `external`. Для вызывающего кода интерфейс не меняется: те же `Dubber`, `Source`, `Episode`.

    /// Озвучки: официальные + внешние. Каталог внешних источников запрашивается параллельно с официальным списком;
    /// если Anixart недоступен, а внешние источники нашлись, возвращаются они.
    pub fn episode_types(&self, release_id: i64) -> Result<Vec<Dubber>> {
        let (official, catalog) = std::thread::scope(|s| {
            let external = s.spawn(|| self.external_catalog(release_id));
            let official = self.episode_types_official(release_id);
            (official, external.join().unwrap_or_else(|_| Arc::new(ExtCatalog::default())))
        });
        if catalog.is_empty() {
            return official;
        }
        let mut types = match official {
            Ok(t) => t,
            Err(e) if catalog.sources.is_empty() => return Err(e),
            Err(_) => Vec::new(),
        };
        let known: Vec<(i64, String, bool)> = types.iter().map(|t| (t.id, t.name.clone(), t.is_sub)).collect();
        let layout = Arc::new(external::build_layout(&known, &catalog));
        types.extend(layout.extra_dubbers.iter().cloned());
        external::store_layout(release_id, layout);
        Ok(types)
    }

    pub fn episode_sources(&self, release_id: i64, type_id: i64) -> Result<Vec<Source>> {
        let layout = self.external_layout(release_id);
        let extra: Vec<&external::LaidSource> = layout.sources_of(type_id).collect();
        let mut sources = if type_id >= external::EXTERNAL_DUBBER_BASE {
            Vec::new()
        } else {
            match self.episode_sources_official(release_id, type_id) {
                Ok(s) => s,
                Err(e) if extra.is_empty() => return Err(e),
                Err(_) => Vec::new(),
            }
        };
        let mut names: HashSet<String> = sources.iter().map(|s| crate::titlematch::normalize(&s.name)).collect();
        for l in extra {
            if names.insert(crate::titlematch::normalize(&l.src.name)) {
                sources.push(Source {
                    id: l.source_id,
                    name: l.src.name.clone(),
                    episodes_count: l.src.episodes.len() as i32,
                    is_download_disabled: false,
                });
            }
        }
        Ok(sources)
    }

    pub fn episodes(&self, release_id: i64, type_id: i64, source_id: i64) -> Result<Vec<Episode>> {
        if !external::is_external_source(source_id) {
            return self.episodes_official(release_id, type_id, source_id);
        }
        let layout = self.external_layout(release_id);
        let found = layout.source(source_id).ok_or_else(|| Error::msg("внешний источник больше не доступен"))?;
        Ok(found
            .src
            .episodes
            .iter()
            .map(|e| Episode { position: e.position, name: e.name.clone(), url: e.url.clone(), ..Default::default() })
            .collect())
    }

    /// Ссылка на плеер конкретной серии.
    pub fn episode_target(&self, release_id: i64, source_id: i64, position: i32) -> Result<Episode> {
        if !external::is_external_source(source_id) {
            return self.episode_target_official(release_id, source_id, position);
        }
        let layout = self.external_layout(release_id);
        let found = layout.source(source_id).ok_or_else(|| Error::msg("внешний источник больше не доступен"))?;
        let ep = found
            .src
            .episodes
            .iter()
            .find(|e| e.position == position)
            .ok_or_else(|| Error::msg(format!("серия {position} не найдена у источника «{}»", found.src.name)))?;
        Ok(Episode { position: ep.position, name: ep.name.clone(), url: ep.url.clone(), ..Default::default() })
    }

    fn episode_types_official(&self, release_id: i64) -> Result<Vec<Dubber>> {
        let v = self.get_value(&format!("/episode/{release_id}"), &[])?;
        Self::field(&v, "types")
    }

    fn episode_sources_official(&self, release_id: i64, type_id: i64) -> Result<Vec<Source>> {
        let v = self.get_value(&format!("/episode/{release_id}/{type_id}"), &[])?;
        Self::field(&v, "sources")
    }

    fn episodes_official(&self, release_id: i64, type_id: i64, source_id: i64) -> Result<Vec<Episode>> {
        let v = self.get_value(
            &format!("/episode/{release_id}/{type_id}/{source_id}"),
            &[("sort", "1".into())],
        )?;
        Self::field(&v, "episodes")
    }

    fn episode_target_official(&self, release_id: i64, source_id: i64, position: i32) -> Result<Episode> {
        let v = self.get_value(&format!("/episode/target/{release_id}/{source_id}/{position}"), &[])?;
        Self::field(&v, "episode")
    }

    /// Каталог внешних источников релиза (кэшируется; ошибки провайдеров не пробрасываются).
    fn external_catalog(&self, release_id: i64) -> Arc<ExtCatalog> {
        if !external::enabled() {
            return Arc::new(ExtCatalog::default());
        }
        if let Some(c) = external::cached_catalog(release_id) {
            return c;
        }
        let Ok(release) = self.release(release_id) else { return Arc::new(ExtCatalog::default()) };
        let catalog = Arc::new(external::discover(&Query::from_release(&release)));
        external::store_catalog(release_id, catalog.clone());
        catalog
    }

    /// Раскладка внешних источников по озвучкам; при необходимости пересчитывается через `episode_types`.
    fn external_layout(&self, release_id: i64) -> Arc<Layout> {
        if !external::enabled() {
            return Arc::new(Layout::default());
        }
        if let Some(l) = external::cached_layout(release_id) {
            return l;
        }
        let _ = self.episode_types(release_id);
        external::cached_layout(release_id).unwrap_or_default()
    }

    /// Отметить серию просмотренной.
    pub fn mark_watched(&self, release_id: i64, source_id: i64, position: i32) -> Result<()> {
        if external::is_external_source(source_id) {
            return Ok(()); // внешних источников нет на сервере Anixart
        }
        let path = format!("/episode/watch/{release_id}/{source_id}/{position}");
        let resp = self.failover(|c| Self::headers().with(|h| c.http.post_json(&c.url(&path, &[]), &json!({}), h)))?;
        self.check(resp)?;
        Ok(())
    }

    /// Отметить просмотренным весь источник.
    pub fn mark_all_watched(&self, release_id: i64, source_id: i64) -> Result<()> {
        if external::is_external_source(source_id) {
            return Ok(());
        }
        let path = format!("/episode/watch/{release_id}/{source_id}");
        let resp = self.failover(|c| Self::headers().with(|h| c.http.post_json(&c.url(&path, &[]), &json!({}), h)))?;
        self.check(resp)?;
        Ok(())
    }

    pub fn unmark_watched(&self, release_id: i64, source_id: i64, position: i32) -> Result<()> {
        if external::is_external_source(source_id) {
            return Ok(());
        }
        let path = format!("/episode/unwatch/{release_id}/{source_id}/{position}");
        let resp = self.failover(|c| Self::headers().with(|h| c.http.post_json(&c.url(&path, &[]), &json!({}), h)))?;
        self.check(resp)?;
        Ok(())
    }

    /// Запись в историю просмотров.
    pub fn history_add(&self, release_id: i64, source_id: i64, position: i32) -> Result<()> {
        if external::is_external_source(source_id) {
            return Ok(());
        }
        self.get_value(&format!("/history/add/{release_id}/{source_id}/{position}"), &[])?;
        Ok(())
    }
}

const COLLECTION_GET_CODES: &[(i64, &str)] =
    &[(2, "Коллекция не найдена"), (3, "Эта коллекция приватная"), (4, "Коллекция удалена")];
const COLLECTION_FAVORITE_CODES: &[(i64, &str)] = &[(2, "Коллекция не найдена"), (3, "Коллекция уже в избранном")];
const COLLECTION_EDIT_CODES: &[(i64, &str)] = &[
    (2, "Некорректное название коллекции"),
    (3, "Некорректное описание коллекции"),
    (4, "Некорректный список аниме: добавьте хотя бы один релиз"),
    (5, "Достигнут лимит количества коллекций"),
    (6, "Коллекция не найдена"),
    (7, "Это не ваша коллекция"),
    (8, "Коллекция удалена"),
    (9, "Достигнут лимит аниме в коллекции"),
];
const COLLECTION_DELETE_CODES: &[(i64, &str)] =
    &[(2, "Коллекция не найдена"), (3, "Это не ваша коллекция"), (4, "Коллекция уже удалена")];
const COLLECTION_RELEASE_ADD_CODES: &[(i64, &str)] = &[
    (2, "Коллекция не найдена"),
    (3, "Это не ваша коллекция"),
    (4, "Релиз не найден"),
    (5, "Это аниме уже есть в коллекции"),
    (6, "Коллекция удалена"),
    (7, "Достигнут лимит аниме в коллекции"),
];
/// Заменяет код результата, специфичный для метода коллекций, понятным текстом. Общие коды (401, 403…) остаются как есть.
fn collection_error(error: Error, codes: &[(i64, &str)]) -> Error {
    match error {
        Error::Api(code) => match codes.iter().find(|(c, _)| *c == code) {
            Some((_, text)) => Error::msg(*text),
            None => Error::Api(code),
        },
        other => other,
    }
}

/// Сервер (Jackson) присылает повторяющийся объект списка только один раз: дальше вместо него стоит
/// число — его `@id`. Подставляем объекты обратно, иначе такие записи теряют «к чему комментарий».
fn resolve_refs(mut value: Value) -> Value {
    const KEYS: [&str; 5] = ["profile", "release", "collection", "article", "creator"];
    let mut seen: std::collections::HashMap<(String, i64), Value> = Default::default();
    if let Some(Value::Array(items)) = value.get_mut("content") {
        for item in items {
            for key in KEYS {
                let Some(field) = item.get_mut(key) else { continue };
                if let Some(at) = field.get("@id").and_then(Value::as_i64) {
                    seen.insert((key.to_string(), at), field.clone());
                } else if let Some(at) = field.as_i64() {
                    if let Some(object) = seen.get(&(key.to_string(), at)) {
                        *field = object.clone();
                    }
                }
            }
        }
    }
    value
}

#[cfg(test)]
mod tests {
    #[test]
    fn repeated_objects_are_restored_from_ids() {
        let value = super::resolve_refs(serde_json::json!({"content": [
            {"id": 1, "release": {"@id": 7, "id": 100, "title_ru": "A"}},
            {"id": 2, "release": 7},
        ]}));
        assert_eq!(value["content"][1]["release"]["id"], 100);
    }

    #[test]
    fn comment_vote_toggles() {
        let mut c = crate::anixart::Comment { vote: 0, vote_count: 5, ..Default::default() };
        assert_eq!(c.toggled_vote(1), (1, 6));
        (c.vote, c.vote_count) = (1, 6);
        assert_eq!(c.toggled_vote(2), (2, 4));
        assert_eq!(c.toggled_vote(1), (0, 5));
    }

    use super::*;

    #[test]
    fn builds_urls_with_token() {
        let c = AnixartClient::new(Http::new(), false).with_token(Some("a b".into()));
        let u = c.url("/x/1", &[("sort", "2".into())]);
        assert_eq!(u, format!("{BASE_URL}/x/1?token=a+b&sort=2"));
    }

    #[test]
    fn catalog_filters_use_expected_status_ids() {
        assert_eq!(Catalog::Ongoing.filter()["status_id"], 2);
        assert_eq!(Catalog::Announced.filter()["status_id"], 3);
        assert_eq!(Catalog::Finished.filter()["status_id"], 1);
        assert!(Catalog::Popular.filter()["status_id"].is_null());
        assert_eq!(Catalog::Movies.filter()["category_id"], 2);
        assert_eq!(Catalog::Ova.filter()["category_id"], 3);
        assert_eq!(Catalog::Ongoing.filter()["episodes_to"], 48);
    }

    #[test]
    fn interesting_banners() {
        let v = json!({"code":0,"content":[
            {"id":1,"type":1,"title":"A","image":"https://x/a.jpg","action":"123"},
            {"id":2,"type":3,"title":"B","action":"9"},
            {"id":3,"type":1,"title":"C","action":""}]});
        let items = AnixartClient::page::<Interesting>(&v).unwrap().items;
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].release_id(), Some(123));
        assert_eq!(items[1].release_id(), None);
        assert_eq!(items[2].release_id(), None);
    }

    #[test]
    fn page_parsing() {
        let v = json!({"code":0,"content":[{"id":1,"title_ru":"A"},{"id":2}],"current_page":0,"total_page_count":3,"total_count":50});
        let p: Page<Release> = AnixartClient::page(&v).unwrap();
        assert_eq!(p.items.len(), 2);
        assert!(p.has_next());
    }
}

#[cfg(test)]
mod probe_tests {
    use super::*;

    #[test]
    fn unreachable_mirrors_give_up_quickly() {
        let started = Instant::now();
        let bases = vec!["https://127.0.0.1:1".to_string(), "https://nonexistent.invalid".to_string()];
        assert_eq!(probe_fastest(&bases), None);
        assert!(started.elapsed() < Duration::from_secs(7));
    }

    #[test]
    fn forget_only_clears_matching_base() {
        remember_base("https://a.test", "https://a.test");
        forget_base("https://b.test");
        assert_eq!(cached_base("https://a.test").as_deref(), Some("https://a.test"));
        assert_eq!(cached_base("https://other").as_deref(), None);
        forget_base("https://a.test");
        assert_eq!(cached_base("https://a.test"), None);
    }
}
