//! Двусторонняя синхронизация Anixart ↔ Shikimori (порт `ShikimoriSync.mm`).
//!
//! * Импорт Shikimori → Anixart: статусы и число просмотренных серий.
//!   Публичный список читается по нику без авторизации.
//! * Экспорт Anixart → Shikimori: те же данные; нужен OAuth2.
//!
//! ID аниме в Shikimori совпадает с MAL ID. Найденные соответствия запоминаются.

use crate::anixart::{AnixartClient, ListStatus, Release};
use crate::aniskip;
use crate::http::Http;
use crate::storage::{now_secs, Storage};
use crate::titlematch::{normalize, score_release, ACCEPT_SCORE};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Зеркала Shikimori в порядке предпочтения.
///
/// `shikimori.one` и `shiki.one` заблокированы Роскомнадзором (с января 2026), поэтому первым идёт
/// `shikimori.io`. Все зеркала — один и тот же бэкенд: OAuth-приложение, токены и API общие.
/// Свой адрес можно задать переменной окружения `ANILOT_SHIKIMORI_BASE`.
pub const SHIKI_MIRRORS: [&str; 3] = ["https://shikimori.io", "https://shikimori.one", "https://shiki.one"];
pub const SHIKI_BASE: &str = SHIKI_MIRRORS[0];

/// Сколько помнить найденное рабочее зеркало.
const BASE_TTL: Duration = Duration::from_secs(600);
static BASE_CACHE: OnceLock<Mutex<Option<(String, Instant)>>> = OnceLock::new();

fn base_cache() -> &'static Mutex<Option<(String, Instant)>> {
    BASE_CACHE.get_or_init(|| Mutex::new(None))
}

/// Адреса для проверки: пользовательский (если задан) и затем зеркала по порядку.
pub fn candidate_bases() -> Vec<String> {
    let mut list: Vec<String> = Vec::new();
    if let Ok(custom) = std::env::var("ANILOT_SHIKIMORI_BASE") {
        let c = custom.trim().trim_end_matches('/');
        if !c.is_empty() {
            list.push(if c.starts_with("http") { c.to_string() } else { format!("https://{c}") });
        }
    }
    list.extend(SHIKI_MIRRORS.iter().map(|m| m.to_string()));
    list
}

/// Зеркало «живое», если API отдаёт JSON. Заглушка провайдера / страница блокировки — это HTML
/// (часто с кодом 200), поэтому одного статуса недостаточно.
fn mirror_alive(base: &str) -> bool {
    let http = Http::with_timeouts(4, 8);
    let url = format!("{base}/api/animes?limit=1");
    match http.get(&url, &[("User-Agent", "AniLot"), ("Accept", "application/json")]) {
        Ok(r) if r.status == 429 => true,
        Ok(r) => r.ok() && serde_json::from_slice::<Value>(&r.body).map(|v| v.is_array()).unwrap_or(false),
        Err(_) => false,
    }
}

/// Адрес без сетевых запросов: найденное ранее рабочее зеркало или первое по списку.
pub fn cached_base() -> String {
    if let Some((base, at)) = base_cache().lock().ok().and_then(|g| g.clone()) {
        if at.elapsed() < BASE_TTL {
            return base;
        }
    }
    candidate_bases().remove(0)
}

/// Рабочее зеркало. Все кандидаты проверяются параллельно (не дольше ~8 с), выбирается первый
/// по порядку из доступных. Результат кэшируется. Блокирует поток — вызывать только из фона.
pub fn working_base() -> String {
    if let Some((base, at)) = base_cache().lock().ok().and_then(|g| g.clone()) {
        if at.elapsed() < BASE_TTL {
            return base;
        }
    }
    let candidates = candidate_bases();
    let handles: Vec<_> = candidates
        .iter()
        .cloned()
        .map(|c| std::thread::spawn(move || mirror_alive(&c)))
        .collect();
    let alive: Vec<bool> = handles.into_iter().map(|h| h.join().unwrap_or(false)).collect();
    match candidates.iter().zip(alive).find(|(_, ok)| *ok) {
        Some((base, _)) => {
            if let Ok(mut g) = base_cache().lock() {
                *g = Some((base.clone(), Instant::now()));
            }
            base.clone()
        }
        // Ни одно зеркало не ответило: не кэшируем, чтобы следующая попытка проверила заново.
        None => candidates[0].clone(),
    }
}

/// Сбросить запомненное зеркало (например, после сетевой ошибки).
pub fn forget_base() {
    if let Ok(mut g) = base_cache().lock() {
        *g = None;
    }
}
/// **Единый Redirect URI для всех платформ** (Windows, Linux, macOS, Android, iOS).
///
/// Раньше на ПК использовался `http://127.0.0.1:53682/callback`, а на телефонах `anilot://shikimori`:
/// в приложении Shikimori приходилось регистрировать разные адреса, а при несовпадении сервер отвечал
/// `redirect_uri_mismatch`. Теперь везде один «ручной» адрес — Shikimori показывает код на странице,
/// его копируют и вставляют в приложение. Этот адрес разрешён по умолчанию у любого OAuth-приложения.
pub const REDIRECT_URI: &str = "urn:ietf:wg:oauth:2.0:oob";
/// Старые адреса оставлены только ради совместимости: `extract_code` по-прежнему разбирает ссылки
/// `anilot://shikimori?code=…`, а `wait_for_loopback_code` — на случай ручной настройки.
pub const REDIRECT_LOOPBACK: &str = "http://127.0.0.1:53682/callback";
pub const LOOPBACK_PORT: u16 = 53682;
pub const REDIRECT_MOBILE: &str = "anilot://shikimori";
/// Синоним [`REDIRECT_URI`] (прежнее название).
pub const REDIRECT_MANUAL: &str = REDIRECT_URI;

/// Redirect URI, который нужно указать в настройках приложения на shikimori.io/oauth/applications.
pub fn default_redirect() -> &'static str {
    REDIRECT_URI
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ShikiAuth {
    pub access_token: String,
    pub refresh_token: String,
    pub expires_at: f64,
    pub user_id: i64,
    pub nickname: String,
}

#[derive(Clone, Debug, Default)]
pub struct SyncReport {
    pub total: usize,
    pub synced: usize,
    pub progress_synced: usize,
    pub failed: usize,
    pub cancelled: bool,
    pub fatal_error: Option<String>,
    pub problems: Vec<String>,
}

impl SyncReport {
    pub fn summary(&self) -> String {
        if let Some(e) = &self.fatal_error {
            return format!("Ошибка: {e}");
        }
        let mut s = format!(
            "Всего записей: {}\nПеренесено: {}\nПрогресс просмотра: {}\nНе удалось: {}",
            self.total, self.synced, self.progress_synced, self.failed
        );
        if self.cancelled {
            s.push_str("\nСинхронизация остановлена");
        }
        if !self.problems.is_empty() {
            s.push_str("\n\nПроблемные записи:\n");
            for p in self.problems.iter().take(30) {
                s.push_str(&format!("• {p}\n"));
            }
            if self.problems.len() > 30 {
                s.push_str(&format!("…и ещё {}", self.problems.len() - 30));
            }
        }
        s
    }
}

pub type ProgressFn<'a> = &'a dyn Fn(&str, f64);

#[derive(Clone)]
pub struct Shikimori {
    http: Http,
    storage: Storage,
    pub base: String,
    pub client_id: String,
    pub client_secret: String,
    pub redirect_uri: String,
}

const AUTH_KEY: &str = "shiki_auth";
const MAP_KEY: &str = "shiki_release_map";

fn q(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

impl Shikimori {
    pub fn new(http: Http, storage: Storage, client_id: &str, client_secret: &str) -> Self {
        Self {
            http,
            storage,
            base: cached_base(),
            client_id: client_id.trim().into(),
            client_secret: client_secret.trim().into(),
            redirect_uri: default_redirect().into(),
        }
    }

    /// Адрес для сетевых запросов (может проверять зеркала — только из фонового потока).
    fn api_base(&self) -> String {
        working_base()
    }

    pub fn auth(&self) -> Option<ShikiAuth> {
        self.storage.get::<ShikiAuth>(AUTH_KEY).filter(|a| !a.access_token.is_empty())
    }

    pub fn is_authorized(&self) -> bool {
        self.auth().is_some()
    }

    pub fn nickname(&self) -> Option<String> {
        self.auth().map(|a| a.nickname).filter(|n| !n.is_empty())
    }

    pub fn sign_out(&self) {
        self.storage.remove(AUTH_KEY);
    }

    pub fn authorize_url(&self) -> String {
        format!(
            "{}/oauth/authorize?client_id={}&redirect_uri={}&response_type=code&scope=user_rates",
            cached_base(),
            q(&self.client_id),
            q(&self.redirect_uri)
        )
    }

    fn headers<'a>(token: Option<&'a str>, bearer: &'a mut String) -> Vec<(&'a str, &'a str)> {
        let mut h = vec![("User-Agent", "AniLot"), ("Accept", "application/json")];
        if let Some(t) = token {
            *bearer = format!("Bearer {t}");
            h.push(("Authorization", bearer.as_str()));
        }
        h
    }

    fn store_tokens(&self, json: &Value, keep: Option<&ShikiAuth>) -> Result<ShikiAuth> {
        let access = json.get("access_token").and_then(Value::as_str).unwrap_or_default();
        if access.is_empty() {
            let desc = json
                .get("error_description")
                .or_else(|| json.get("error"))
                .and_then(Value::as_str)
                .unwrap_or("Shikimori не вернул токен");
            return Err(Error::msg(desc));
        }
        let created = json.get("created_at").and_then(Value::as_f64).unwrap_or_else(now_secs);
        let ttl = json.get("expires_in").and_then(Value::as_f64).unwrap_or(86400.0);
        let mut auth = keep.cloned().unwrap_or_default();
        auth.access_token = access.into();
        if let Some(r) = json.get("refresh_token").and_then(Value::as_str) {
            auth.refresh_token = r.into();
        }
        auth.expires_at = created + ttl;
        self.storage.set(AUTH_KEY, &auth);
        Ok(auth)
    }

    /// Обмен кода авторизации на токены. Возвращает ник.
    pub fn exchange_code(&self, code: &str) -> Result<String> {
        if self.client_id.is_empty() || self.client_secret.is_empty() {
            return Err(Error::msg("Укажите Client ID и Client Secret приложения Shikimori"));
        }
        let resp = self.http.post_form(
            &format!("{}/oauth/token", self.api_base()),
            &[
                ("grant_type", "authorization_code"),
                ("client_id", &self.client_id),
                ("client_secret", &self.client_secret),
                ("code", code.trim()),
                ("redirect_uri", &self.redirect_uri),
            ],
            &[("User-Agent", "AniLot"), ("Accept", "application/json")],
        )?;
        let json: Value = resp.json()?;
        let auth = self.store_tokens(&json, None)?;
        let mut bearer = String::new();
        let who = self.http.get(
            &format!("{}/api/users/whoami", self.api_base()),
            &Self::headers(Some(&auth.access_token), &mut bearer),
        )?;
        let who: Value = who.json()?;
        let id = who.get("id").and_then(Value::as_i64).unwrap_or(0);
        if id <= 0 {
            self.sign_out();
            return Err(Error::msg("Не удалось получить профиль Shikimori"));
        }
        let nickname = who.get("nickname").and_then(Value::as_str).unwrap_or_default().to_string();
        let mut auth = auth;
        auth.user_id = id;
        auth.nickname = nickname.clone();
        self.storage.set(AUTH_KEY, &auth);
        Ok(nickname)
    }

    fn access_token(&self) -> Result<String> {
        let auth = self.auth().ok_or_else(|| Error::msg("Войдите в Shikimori"))?;
        if auth.expires_at - now_secs() > 120.0 || auth.refresh_token.is_empty() {
            return Ok(auth.access_token);
        }
        let resp = self.http.post_form(
            &format!("{}/oauth/token", self.api_base()),
            &[
                ("grant_type", "refresh_token"),
                ("client_id", &self.client_id),
                ("client_secret", &self.client_secret),
                ("refresh_token", &auth.refresh_token),
            ],
            &[("User-Agent", "AniLot"), ("Accept", "application/json")],
        )?;
        let json: Value = resp.json()?;
        Ok(self.store_tokens(&json, Some(&auth))?.access_token)
    }

    fn get_json(&self, path: &str, authorized: bool) -> Result<(u16, Value)> {
        let token = if authorized { Some(self.access_token()?) } else { None };
        let mut bearer = String::new();
        let resp = self.http.get_retry(
            &format!("{}{path}", self.api_base()),
            &Self::headers(token.as_deref(), &mut bearer),
            3,
        )?;
        let status = resp.status;
        match resp.json::<Value>() {
            Ok(v) => Ok((status, v)),
            Err(_) => {
                // HTML вместо JSON — заглушка провайдера или защитная страница: пробуем другое зеркало.
                forget_base();
                Err(Error::msg(format!(
                    "Shikimori вернул не JSON (HTTP {status}). Возможно, домен заблокирован — \
                     включите VPN или задайте зеркало в ANILOT_SHIKIMORI_BASE"
                )))
            }
        }
    }

    // ───────────────────────── соответствия релизов ─────────────────────────

    fn release_map(&self) -> HashMap<String, i64> {
        self.storage.get(MAP_KEY).unwrap_or_default()
    }

    /// Релиз Anixart для записи Shikimori: из кэша или поиском по названию. 0 — не найден.
    fn release_id_for_anime(&self, anixart: &AnixartClient, anime: &Value) -> i64 {
        let mal = anime.get("id").and_then(Value::as_i64).unwrap_or(0);
        if let Some(id) = self.release_map().get(&mal.to_string()).copied().filter(|i| *i > 0) {
            return id;
        }
        if let Some(id) = aniskip::known_release_for_mal(&self.storage, mal) {
            return id;
        }
        let name = anime.get("name").and_then(Value::as_str).unwrap_or_default();
        let russian = anime.get("russian").and_then(Value::as_str).unwrap_or_default();
        let wanted: Vec<String> = [name, russian].iter().map(|t| normalize(t)).filter(|t| !t.is_empty()).collect();
        if wanted.is_empty() {
            return 0;
        }
        let year: i32 = anime
            .get("aired_on")
            .and_then(Value::as_str)
            .and_then(|d| d.get(..4))
            .and_then(|y| y.parse().ok())
            .unwrap_or(0);
        let episodes = anime.get("episodes").and_then(Value::as_i64).unwrap_or(0) as i32;

        let mut queries: Vec<&str> = Vec::new();
        if !name.is_empty() {
            queries.push(name);
        }
        if !russian.is_empty() && russian != name {
            queries.push(russian);
        }
        let (mut best_id, mut best_score) = (0i64, 0i32);
        for query in queries {
            if let Ok(page) = anixart.search_releases(query, 0) {
                for release in &page.items {
                    let score = score_release(release, &wanted, year, episodes);
                    if score > best_score {
                        best_score = score;
                        best_id = release.id;
                    }
                }
            }
            if best_score >= 120 {
                break;
            }
            std::thread::sleep(Duration::from_millis(150));
        }
        if best_score >= ACCEPT_SCORE && best_id > 0 {
            self.storage.update::<HashMap<String, i64>, _>(MAP_KEY, |m| {
                m.insert(mal.to_string(), best_id);
            });
            return best_id;
        }
        0
    }

    // ───────────────────────── импорт Shikimori → Anixart ─────────────────────────

    pub fn import_lists(
        &self,
        anixart: &AnixartClient,
        nickname: &str,
        sync_progress: bool,
        progress: ProgressFn,
        cancel: &AtomicBool,
    ) -> SyncReport {
        let mut report = SyncReport::default();
        if let Err(e) = self.import_inner(anixart, nickname, sync_progress, progress, cancel, &mut report) {
            if matches!(e, Error::Cancelled) {
                report.cancelled = true;
            } else {
                report.fatal_error = Some(e.to_string());
            }
        }
        progress("Готово", 1.0);
        report
    }

    fn import_inner(
        &self,
        anixart: &AnixartClient,
        nickname: &str,
        sync_progress: bool,
        progress: ProgressFn,
        cancel: &AtomicBool,
        report: &mut SyncReport,
    ) -> Result<()> {
        if !anixart.is_authorized() {
            return Err(Error::msg("Войдите в аккаунт Anixart"));
        }
        let nickname = nickname.trim();
        if nickname.is_empty() {
            return Err(Error::msg("Укажите ник Shikimori"));
        }
        let own = self.auth().map(|a| a.nickname.eq_ignore_ascii_case(nickname)).unwrap_or(false);
        progress("Ищем пользователя…", 0.0);
        let (status, user) = self.get_json(&format!("/api/users/{}?is_nickname=1", q(nickname)), own)?;
        let user_id = user.get("id").and_then(Value::as_i64).unwrap_or(0);
        if status == 404 || user_id <= 0 {
            return Err(Error::msg(format!("Пользователь «{nickname}» не найден на Shikimori")));
        }

        let mut rates: Vec<Value> = Vec::new();
        let page_size = 100;
        for page in 1..=60 {
            if cancel.load(Ordering::Relaxed) {
                return Err(Error::Cancelled);
            }
            progress("Загружаем список Shikimori…", 0.02);
            let (st, chunk) = self.get_json(
                &format!("/api/users/{user_id}/anime_rates?limit={page_size}&page={page}&censored=false"),
                own,
            )?;
            let Value::Array(items) = chunk else {
                if st == 200 {
                    break;
                }
                return Err(Error::msg(format!("Shikimori ответил HTTP {st}")));
            };
            let n = items.len();
            rates.extend(items);
            if n < page_size {
                break;
            }
        }
        report.total = rates.len();
        let total = rates.len().max(1) as f64;

        for (i, rate) in rates.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return Err(Error::Cancelled);
            }
            let Some(anime) = rate.get("anime").filter(|a| a.is_object()) else {
                report.failed += 1;
                continue;
            };
            let title = anime
                .get("russian")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .or_else(|| anime.get("name").and_then(Value::as_str))
                .unwrap_or("?")
                .to_string();
            progress(&format!("{title} ({}/{})", i + 1, rates.len()), 0.05 + 0.95 * i as f64 / total);

            let list_status = ListStatus::from_shikimori(rate.get("status").and_then(Value::as_str).unwrap_or(""));
            if list_status == ListStatus::None {
                report.failed += 1;
                report.problems.push(format!("{title}: неизвестный статус"));
                continue;
            }
            let release_id = self.release_id_for_anime(anixart, anime);
            if release_id <= 0 {
                report.failed += 1;
                report.problems.push(format!("{title}: не найдено в Anixart"));
                continue;
            }
            if let Err(e) = anixart.list_add(list_status, release_id) {
                report.failed += 1;
                report.problems.push(format!("{title}: {e}"));
                continue;
            }
            report.synced += 1;

            if sync_progress && matches!(list_status, ListStatus::Watching | ListStatus::Completed | ListStatus::OnHold | ListStatus::Dropped) {
                let watched = rate.get("episodes").and_then(Value::as_i64).unwrap_or(0) as i32;
                let total_eps = anime.get("episodes").and_then(Value::as_i64).unwrap_or(0) as i32;
                match apply_progress(
                    anixart,
                    release_id,
                    watched,
                    total_eps,
                    list_status == ListStatus::Completed,
                    cancel,
                ) {
                    Ok(n) if n > 0 => report.progress_synced += 1,
                    Ok(_) => {}
                    Err(Error::Cancelled) => return Err(Error::Cancelled),
                    Err(_) => report.problems.push(format!("{title}: не удалось перенести прогресс")),
                }
            }
            std::thread::sleep(Duration::from_millis(120));
        }
        Ok(())
    }

    // ───────────────────────── экспорт Anixart → Shikimori ─────────────────────────

    pub fn export_lists(
        &self,
        anixart: &AnixartClient,
        sync_progress: bool,
        progress: ProgressFn,
        cancel: &AtomicBool,
    ) -> SyncReport {
        let mut report = SyncReport::default();
        if let Err(e) = self.export_inner(anixart, sync_progress, progress, cancel, &mut report) {
            if matches!(e, Error::Cancelled) {
                report.cancelled = true;
            } else {
                report.fatal_error = Some(e.to_string());
            }
        }
        progress("Готово", 1.0);
        report
    }

    fn export_inner(
        &self,
        anixart: &AnixartClient,
        sync_progress: bool,
        progress: ProgressFn,
        cancel: &AtomicBool,
        report: &mut SyncReport,
    ) -> Result<()> {
        if !anixart.is_authorized() {
            return Err(Error::msg("Войдите в аккаунт Anixart"));
        }
        let auth = self.auth().ok_or_else(|| Error::msg("Подключите аккаунт Shikimori"))?;

        progress("Загружаем списки Anixart…", 0.0);
        let mut entries: Vec<(ListStatus, Release)> = Vec::new();
        for status in ListStatus::LISTS {
            for page in 0..200 {
                if cancel.load(Ordering::Relaxed) {
                    return Err(Error::Cancelled);
                }
                let result = anixart.my_list(status, page)?;
                let has_next = result.has_next();
                entries.extend(result.items.into_iter().map(|r| (status, r)));
                if !has_next {
                    break;
                }
            }
        }
        report.total = entries.len();
        let total = entries.len().max(1) as f64;

        for (i, (status, release)) in entries.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return Err(Error::Cancelled);
            }
            let title = release.title().to_string();
            progress(&format!("{title} ({}/{})", i + 1, entries.len()), 0.05 + 0.95 * i as f64 / total);

            let Some(mal) = aniskip::lookup_mal_id(&self.http, &self.storage, release) else {
                report.failed += 1;
                report.problems.push(format!("{title}: не найдено на Shikimori"));
                continue;
            };
            let Some(shiki_status) = status.shikimori() else { continue };

            let mut episodes: Option<i32> = None;
            if sync_progress {
                episodes = Some(match status {
                    ListStatus::Completed => release.episodes_total.max(0),
                    ListStatus::Planned => 0,
                    _ => {
                        let watched = match &release.last_view_episode {
                            Some(e) => e.position,
                            None => anixart
                                .release(release.id)
                                .ok()
                                .and_then(|r| r.last_view_episode.map(|e| e.position))
                                .unwrap_or(0),
                        };
                        if release.episodes_total > 0 { watched.min(release.episodes_total) } else { watched }
                    }
                });
            }
            match self.upsert_rate(auth.user_id, mal, shiki_status, episodes) {
                Ok(()) => {
                    report.synced += 1;
                    if episodes.map(|e| e > 0).unwrap_or(false) {
                        report.progress_synced += 1;
                    }
                    self.storage.update::<HashMap<String, i64>, _>(MAP_KEY, |m| {
                        m.insert(mal.to_string(), release.id);
                    });
                }
                Err(e) => {
                    report.failed += 1;
                    report.problems.push(format!("{title}: {e}"));
                }
            }
            // лимит Shikimori — 90 запросов в минуту
            std::thread::sleep(Duration::from_millis(750));
        }
        Ok(())
    }

    fn upsert_rate(&self, user_id: i64, target_id: i64, status: &str, episodes: Option<i32>) -> Result<()> {
        let token = self.access_token()?;
        let mut bearer = String::new();
        let headers = Self::headers(Some(&token), &mut bearer);

        let existing = self.http.get_retry(
            &format!("{}/api/v2/user_rates?user_id={user_id}&target_id={target_id}&target_type=Anime", self.api_base()),
            &headers,
            3,
        )?;
        let existing_id = existing
            .json::<Value>()
            .ok()
            .and_then(|v| v.as_array().and_then(|a| a.first().cloned()))
            .and_then(|r| r.get("id").and_then(Value::as_i64));

        let mut rate = json!({ "status": status });
        if let Some(e) = episodes {
            rate["episodes"] = json!(e);
        }
        let resp = match existing_id {
            Some(id) => self.http.send_json(
                "PATCH",
                &format!("{}/api/v2/user_rates/{id}", self.api_base()),
                &json!({ "user_rate": rate }),
                &headers,
            )?,
            None => {
                rate["user_id"] = json!(user_id);
                rate["target_id"] = json!(target_id);
                rate["target_type"] = json!("Anime");
                self.http.post_json(
                    &format!("{}/api/v2/user_rates", self.api_base()),
                    &json!({ "user_rate": rate }),
                    &headers,
                )?
            }
        };
        if resp.ok() { Ok(()) } else { Err(Error::Status(resp.status)) }
    }
}

/// Отмечает серии просмотренными в Anixart. Возвращает число отмеченных серий.
pub fn apply_progress(
    anixart: &AnixartClient,
    release_id: i64,
    watched: i32,
    total: i32,
    completed: bool,
    cancel: &AtomicBool,
) -> Result<i32> {
    let types = anixart.episode_types(release_id)?;
    let Some(kind) = types.iter().max_by_key(|t| t.episodes_count) else { return Ok(0) };
    let sources = anixart.episode_sources(release_id, kind.id)?;
    let Some(source) = sources.iter().max_by_key(|s| s.episodes_count) else { return Ok(0) };

    if completed && (watched <= 0 || (total > 0 && watched >= total)) {
        anixart.mark_all_watched(release_id, source.id)?;
        return Ok(total.max(1));
    }
    let mut episodes = anixart.episodes(release_id, kind.id, source.id)?;
    episodes.sort_by_key(|e| e.position);
    let limit = (watched.max(0) as usize).min(episodes.len());
    let mut marked = 0;
    for episode in episodes.iter().take(limit) {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        if episode.is_watched {
            continue;
        }
        anixart.mark_watched(release_id, source.id, episode.position)?;
        marked += 1;
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(marked)
}

/// Ждёт редирект OAuth на `http://127.0.0.1:PORT/callback?code=…` (настольные системы).
pub fn wait_for_loopback_code(port: u16, timeout: Duration) -> Result<String> {
    let listener = TcpListener::bind(("127.0.0.1", port))?;
    listener.set_nonblocking(true)?;
    let deadline = Instant::now() + timeout;
    loop {
        match listener.accept() {
            Ok((mut stream, _)) => {
                stream.set_nonblocking(false)?;
                stream.set_read_timeout(Some(Duration::from_secs(5)))?;
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]);
                let line = request.lines().next().unwrap_or_default();
                let target = line.split_whitespace().nth(1).unwrap_or("/");
                let parsed = url::Url::parse(&format!("http://127.0.0.1{target}"));
                let (mut code, mut err) = (None, None);
                if let Ok(u) = parsed {
                    for (k, v) in u.query_pairs() {
                        match k.as_ref() {
                            "code" => code = Some(v.into_owned()),
                            "error" => err = Some(v.into_owned()),
                            _ => {}
                        }
                    }
                }
                let ok = code.is_some();
                let body = if ok {
                    "<html><meta charset=utf-8><body style='font-family:sans-serif;text-align:center;margin-top:20vh'><h2>AniLot: Shikimori подключён</h2><p>Можно закрыть вкладку и вернуться в приложение.</p></body></html>"
                } else {
                    "<html><meta charset=utf-8><body><h2>AniLot: вход отменён</h2></body></html>"
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                if line.contains("favicon") {
                    continue;
                }
                return match (code, err) {
                    (Some(c), _) => Ok(c),
                    (None, Some(e)) => Err(Error::msg(format!("Shikimori: {e}"))),
                    _ => continue,
                };
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if Instant::now() > deadline {
                    return Err(Error::msg("Время ожидания входа истекло"));
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(e) => return Err(e.into()),
        }
    }
}

/// Из строки вида `anilot://shikimori?code=…`, `http://…/callback?code=…` (или просто кода) достаёт
/// код авторизации. Пробелы и переводы строк вокруг кода (при копировании с сайта) отбрасываются.
pub fn extract_code(input: &str) -> String {
    let input = input.trim();
    if let Ok(u) = url::Url::parse(input) {
        if let Some((_, v)) = u.query_pairs().find(|(k, _)| k == "code") {
            return v.into_owned();
        }
    }
    input.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redirect_uri_is_the_same_everywhere() {
        assert_eq!(default_redirect(), "urn:ietf:wg:oauth:2.0:oob");
        let s = Shikimori::new(Http::new(), Storage::memory(), "id", "secret");
        assert_eq!(s.redirect_uri, REDIRECT_URI);
        assert!(s.authorize_url().contains("redirect_uri=urn%3Aietf%3Awg%3Aoauth%3A2.0%3Aoob"));
    }

    #[test]
    fn extract_code_trims_whitespace() {
        assert_eq!(extract_code("  abc123\n"), "abc123");
    }

    #[test]
    fn extracts_code() {
        assert_eq!(extract_code("anilot://shikimori?code=abc123"), "abc123");
        assert_eq!(extract_code("  rawcode "), "rawcode");
    }

    #[test]
    fn authorize_url_contains_scope() {
        let s = Shikimori::new(Http::new(), Storage::memory(), "id", "secret");
        let u = s.authorize_url();
        assert!(u.contains("client_id=id") && u.contains("scope=user_rates") && u.contains("response_type=code"));
    }

    #[test]
    fn mirrors_prefer_unblocked_domain() {
        // shikimori.one заблокирован РКН — рабочее зеркало должно идти первым.
        assert_eq!(SHIKI_MIRRORS[0], "https://shikimori.io");
        assert!(SHIKI_MIRRORS.iter().any(|m| m.contains("shikimori.one")));
        let list = candidate_bases();
        assert_eq!(list.last().map(String::as_str), Some("https://shiki.one"));
    }

    #[test]
    fn loopback_receives_code() {
        let port = 53699;
        let handle = std::thread::spawn(move || wait_for_loopback_code(port, Duration::from_secs(5)));
        std::thread::sleep(Duration::from_millis(200));
        let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(s, "GET /callback?code=XYZ HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
        let mut out = String::new();
        let _ = s.read_to_string(&mut out);
        assert_eq!(handle.join().unwrap().unwrap(), "XYZ");
    }
}
