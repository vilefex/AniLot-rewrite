//! Клиент API Anixart (замена `libanixart.xcframework`).
//!
//! Пути и формат запросов взяты из публичных обратных исследований API
//! (AnixartJS / anixart.py). Токен передаётся параметром `token`.

use super::models::*;
use crate::http::{Http, ANIXART_USER_AGENT};
use crate::{Error, Result};
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use std::sync::{mpsc, Mutex};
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
}

fn enc(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

impl AnixartClient {
    pub fn new(http: Http, alternative: bool) -> Self {
        let base = if alternative { BASE_URL_ALT } else { BASE_URL };
        Self { http, base: base.to_string(), token: None }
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
    }

    /// Выполняет запрос и, если сервер недоступен (сеть, DNS, 5xx), пробует остальные зеркала.
    /// Первым берётся самый быстрый адрес (см. [`probe_fastest`]). Ошибки API (4xx, `code != 0`) не повторяются.
    fn failover(
        &self,
        op: impl Fn(&AnixartClient) -> Result<crate::http::Response>,
    ) -> Result<crate::http::Response> {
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

    fn headers() -> [(&'static str, &'static str); 2] {
        [("User-Agent", ANIXART_USER_AGENT), ("Accept", "application/json")]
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
        let resp = self.failover(|c| c.http.get_retry(&c.url(path, query), &Self::headers(), 1))?;
        self.check(resp)
    }

    fn post_value(&self, path: &str, body: &Value) -> Result<Value> {
        let resp = self.failover(|c| c.http.post_json(&c.url(path, &[]), body, &Self::headers()))?;
        self.check(resp)
    }

    fn post_value_q(&self, path: &str, query: &[(&str, String)], body: &Value) -> Result<Value> {
        let resp = self.failover(|c| c.http.post_json(&c.url(path, query), body, &Self::headers()))?;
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
        // Код 1 («непредвиденная ошибка») на входе бывает у конкретного узла или формата запроса:
        // раньше вход сдавался после одного повтора на одном и том же зеркале, и пользователь видел
        // «код 1», хотя другое зеркало отвечало нормально. Теперь: быстрое зеркало → повтор →
        // все остальные зеркала (форма, затем параметры в адресе, как в описании API).
        let result = match self.sign_in_once(login, password) {
            Err(Error::Api(1)) => {
                std::thread::sleep(Duration::from_millis(700));
                match self.sign_in_once(login, password) {
                    Err(Error::Api(1)) => self.sign_in_everywhere(login, password),
                    other => other,
                }
            }
            other => other,
        };
        result.map_err(|e| match e {
            Error::Api(1) => Error::msg(
                "Anixart не принял вход (код 1). Проверьте логин и пароль; если они верны — смените зеркало \
                 в настройках («Альтернативное подключение») или повторите позже",
            ),
            other => other,
        })
    }

    fn sign_in_once(&self, login: &str, password: &str) -> Result<Session> {
        let resp = self.failover(|c| {
            c.http.post_form(
                &format!("{}/auth/signIn", c.base),
                &[("login", login), ("password", password)],
                &Self::headers(),
            )
        })?;
        Self::parse_session(&resp)
    }

    /// Последняя попытка: каждое зеркало по очереди, сначала обычной формой, потом с параметрами в адресе.
    fn sign_in_everywhere(&self, login: &str, password: &str) -> Result<Session> {
        let mut last = Error::Api(1);
        for base in self.candidate_bases() {
            for as_query in [false, true] {
                let sent = if as_query {
                    let url = format!("{base}/auth/signIn?login={}&password={}", enc(login), enc(password));
                    self.http.post_form(&url, &[], &Self::headers())
                } else {
                    self.http.post_form(
                        &format!("{base}/auth/signIn"),
                        &[("login", login), ("password", password)],
                        &Self::headers(),
                    )
                };
                let resp = match sent {
                    Ok(r) => r,
                    Err(e) => {
                        last = e;
                        continue;
                    }
                };
                match Self::parse_session(&resp) {
                    Err(Error::Api(1)) => last = Error::Api(1),
                    Err(e @ (Error::Status(_) | Error::Network(_))) => last = e,
                    other => return other,
                }
            }
        }
        Err(last)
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
        let resp = self.failover(|c| c.http.post_form(&c.url(path, &[]), form, &Self::headers()))?;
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
        let v = self.get_value(&format!("/release/comment/all/{id}/{page}"), &[("sort", "3".into())])?;
        Self::page(&v)
    }

    pub fn add_comment(&self, release_id: i64, message: &str, spoiler: bool) -> Result<()> {
        self.post_value(
            &format!("/release/comment/add/{release_id}"),
            &json!({"message": message, "parentCommentId": null, "replyToProfileId": null, "isSpoiler": spoiler}),
        )?;
        Ok(())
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
        Self::page(&v)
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

    pub fn episode_types(&self, release_id: i64) -> Result<Vec<Dubber>> {
        let v = self.get_value(&format!("/episode/{release_id}"), &[])?;
        Self::field(&v, "types")
    }

    pub fn episode_sources(&self, release_id: i64, type_id: i64) -> Result<Vec<Source>> {
        let v = self.get_value(&format!("/episode/{release_id}/{type_id}"), &[])?;
        Self::field(&v, "sources")
    }

    pub fn episodes(&self, release_id: i64, type_id: i64, source_id: i64) -> Result<Vec<Episode>> {
        let v = self.get_value(
            &format!("/episode/{release_id}/{type_id}/{source_id}"),
            &[("sort", "1".into())],
        )?;
        Self::field(&v, "episodes")
    }

    /// Ссылка на плеер конкретной серии.
    pub fn episode_target(&self, release_id: i64, source_id: i64, position: i32) -> Result<Episode> {
        let v = self.get_value(&format!("/episode/target/{release_id}/{source_id}/{position}"), &[])?;
        Self::field(&v, "episode")
    }

    /// Отметить серию просмотренной.
    pub fn mark_watched(&self, release_id: i64, source_id: i64, position: i32) -> Result<()> {
        let path = format!("/episode/watch/{release_id}/{source_id}/{position}");
        let resp = self.failover(|c| c.http.post_json(&c.url(&path, &[]), &json!({}), &Self::headers()))?;
        self.check(resp)?;
        Ok(())
    }

    /// Отметить просмотренным весь источник.
    pub fn mark_all_watched(&self, release_id: i64, source_id: i64) -> Result<()> {
        let path = format!("/episode/watch/{release_id}/{source_id}");
        let resp = self.failover(|c| c.http.post_json(&c.url(&path, &[]), &json!({}), &Self::headers()))?;
        self.check(resp)?;
        Ok(())
    }

    pub fn unmark_watched(&self, release_id: i64, source_id: i64, position: i32) -> Result<()> {
        let path = format!("/episode/unwatch/{release_id}/{source_id}/{position}");
        let resp = self.failover(|c| c.http.post_json(&c.url(&path, &[]), &json!({}), &Self::headers()))?;
        self.check(resp)?;
        Ok(())
    }

    /// Запись в историю просмотров.
    pub fn history_add(&self, release_id: i64, source_id: i64, position: i32) -> Result<()> {
        self.get_value(&format!("/history/add/{release_id}/{source_id}/{position}"), &[])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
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
