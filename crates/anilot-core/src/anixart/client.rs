//! Клиент API Anixart (замена `libanixart.xcframework`).
//!
//! Пути и формат запросов взяты из публичных обратных исследований API
//! (AnixartJS / anixart.py). Токен передаётся параметром `token`.

use super::models::*;
use crate::http::{Http, ANIXART_USER_AGENT};
use crate::{Error, Result};
use serde::de::DeserializeOwned;
use serde_json::{json, Value};

pub const BASE_URL: &str = "https://api-s.anixsekai.com";
pub const BASE_URL_ALT: &str = "https://api.anixsekai.com";
/// Зеркало для России (из общего списка зеркал). Его ставят в очередь автоматически,
/// если основной адрес недоступен (блокировка провайдера, сбой DNS и т. п.).
pub const BASE_URL_RU: &str = "https://api-s2.anixsekai.com";
const ENDPOINTS_URL: &str =
    "https://raw.githubusercontent.com/AnixHelper/pages/refs/heads/main/urls.json";

/// Последний адрес, который ответил. Общий для всех клиентов процесса.
static WORKING_BASE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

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

    /// Выполняет запрос и, если сервер недоступен (сеть, DNS, 5xx), пробует остальные зеркала.
    /// Первым берётся последний рабочий адрес. Ошибки API (4xx, `code != 0`) не повторяются.
    fn failover(
        &self,
        op: impl Fn(&AnixartClient) -> Result<crate::http::Response>,
    ) -> Result<crate::http::Response> {
        let mut bases: Vec<String> = Vec::new();
        let mut add = |b: &str| {
            let b = b.trim_end_matches('/').to_string();
            if !b.is_empty() && !bases.contains(&b) {
                bases.push(b);
            }
        };
        if let Some(w) = WORKING_BASE.lock().ok().and_then(|g| g.clone()) {
            add(&w);
        }
        add(&self.base);
        for b in [BASE_URL, BASE_URL_RU, BASE_URL_ALT] {
            add(b);
        }
        let mut last: Option<Error> = None;
        for base in bases {
            let mut c = self.clone();
            c.base = base.clone();
            match op(&c) {
                Ok(resp) if resp.status < 500 => {
                    if let Ok(mut g) = WORKING_BASE.lock() {
                        *g = Some(base);
                    }
                    return Ok(resp);
                }
                Ok(resp) => last = Some(Error::Status(resp.status)),
                Err(e) if matches!(e, Error::Network(_)) || matches!(e, Error::Status(s) if s >= 500) => {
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
        let resp = self.failover(|c| {
            c.http.post_form(
                &format!("{}/auth/signIn", c.base),
                &[("login", login), ("password", password)],
                &Self::headers(),
            )
        })?;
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
        Ok(Session {
            token,
            profile_id: profile.id,
            login: profile.login,
            avatar: profile.avatar,
        })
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

    pub fn discover_recommendations(&self, page: i32) -> Result<Page<Release>> {
        let v = self.post_value(&format!("/discover/recommendations/{page}"), &json!({}))?;
        Self::page(&v)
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
        Self::field(&v, "profile")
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
    fn page_parsing() {
        let v = json!({"code":0,"content":[{"id":1,"title_ru":"A"},{"id":2}],"current_page":0,"total_page_count":3,"total_count":50});
        let p: Page<Release> = AnixartClient::page(&v).unwrap();
        assert_eq!(p.items.len(), 2);
        assert!(p.has_next());
    }
}
