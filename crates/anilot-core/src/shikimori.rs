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
use std::sync::{Arc, Mutex, OnceLock};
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
/// Redirect URI для **ПК** (Windows, Linux, macOS). После подтверждения доступа Shikimori
/// перенаправляет браузер на этот адрес, а AniLot принимает код встроенным локальным сервером —
/// ничего копировать не нужно.
pub const REDIRECT_LOOPBACK: &str = "http://127.0.0.1:53682/callback";
pub const LOOPBACK_PORT: u16 = 53682;
/// Redirect URI для **Android и iOS**: ссылка открывает AniLot и передаёт ему код.
pub const REDIRECT_MOBILE: &str = "anilot://shikimori";
/// Оба адреса. Их нужно вписать в приложение Shikimori **одновременно** (по одному на строку) —
/// тогда один и тот же Client ID работает на всех устройствах.
pub const REDIRECT_URIS: [&str; 2] = [REDIRECT_LOOPBACK, REDIRECT_MOBILE];

/// Redirect URI, который используется на этом устройстве.
pub const REDIRECT_URI: &str = if cfg!(any(target_os = "android", target_os = "ios")) {
    REDIRECT_MOBILE
} else {
    REDIRECT_LOOPBACK
};

/// Название приложения, которое нужно указать на Shikimori. Оно же отправляется в `User-Agent`:
/// Shikimori требует, чтобы они совпадали (иначе IP могут ограничить).
pub const APP_NAME: &str = "AniLot";
/// Права, которые запрашивает AniLot (изменение списков аниме).
pub const SCOPE: &str = "user_rates";

/// Redirect URI этого устройства.
pub fn default_redirect() -> &'static str {
    REDIRECT_URI
}

/// Текст для буфера обмена: оба адреса, каждый на своей строке — ровно то, что вставляется в
/// поле «Redirect URI» приложения Shikimori.
pub fn redirect_uris_text() -> String {
    REDIRECT_URIS.join("\n")
}

// ───────────────────────── PKCE ─────────────────────────

/// SHA-256 (FIPS 180-4). Нужен только для `code_challenge`, поэтому без внешних зависимостей.
fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98,
        0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786,
        0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8,
        0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13,
        0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819,
        0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a,
        0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 64];
        for (i, word) in chunk.chunks(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let mut v = h;
        for i in 0..64 {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let ch = (v[4] & v[5]) ^ (!v[4] & v[6]);
            let t1 = v[7].wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            let t2 = s0.wrapping_add(maj);
            v = [t1.wrapping_add(t2), v[0], v[1], v[2], v[3].wrapping_add(t1), v[4], v[5], v[6]];
        }
        for i in 0..8 {
            h[i] = h[i].wrapping_add(v[i]);
        }
    }
    let mut out = [0u8; 32];
    for (i, x) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&x.to_be_bytes());
    }
    out
}

fn b64url(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// Случайная строка из символов `A-Za-z0-9-_` (для `state` и `code_verifier`).
fn random_token<const N: usize>() -> String {
    match crate::crypto::random_bytes::<N>() {
        Some(b) => b64url(&b),
        // ОС не дала генератор — запасной вариант из времени и счётчика (крайне редкий случай).
        None => {
            let t = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(1);
            let mut seed = Vec::new();
            for i in 0..N.div_ceil(32) as u128 {
                seed.extend_from_slice(&sha256(&(t ^ (i << 100)).to_be_bytes()));
            }
            seed.truncate(N);
            b64url(&seed)
        }
    }
}

/// Начатый, но не завершённый вход: нужен, чтобы проверить `state` и передать `code_verifier`.
/// Хранится на диске — мобильная ОС может выгрузить приложение, пока открыт браузер.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct PendingLogin {
    state: String,
    verifier: String,
    redirect_uri: String,
    created: f64,
}

const PENDING_KEY: &str = "shiki_pending_login";
/// Код авторизации живёт недолго, поэтому и начатый вход устаревает через 30 минут.
const PENDING_TTL: f64 = 1800.0;

/// Результат [`Shikimori::begin_login`].
#[derive(Clone, Debug)]
pub struct LoginStart {
    /// Страница подтверждения доступа — её нужно открыть в браузере.
    pub url: String,
    pub state: String,
    pub redirect_uri: String,
}

/// Разобранная ссылка возврата (или просто код, вставленный пользователем).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Callback {
    pub code: String,
    pub state: Option<String>,
    pub error: Option<String>,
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

    /// Начинает вход: создаёт `state` и PKCE-пару, запоминает их и возвращает адрес страницы
    /// подтверждения. Проверяет зеркала, поэтому блокирует поток — вызывать только из фона.
    pub fn begin_login(&self) -> Result<LoginStart> {
        if self.client_id.is_empty() {
            return Err(Error::msg("Укажите Client ID приложения Shikimori"));
        }
        let base = working_base();
        Ok(self.start_login(&base))
    }

    fn start_login(&self, base: &str) -> LoginStart {
        let verifier = random_token::<32>();
        let state = random_token::<16>();
        let challenge = b64url(&sha256(verifier.as_bytes()));
        self.storage.set(
            PENDING_KEY,
            &PendingLogin {
                state: state.clone(),
                verifier,
                redirect_uri: self.redirect_uri.clone(),
                created: now_secs(),
            },
        );
        let url = format!(
            "{base}/oauth/authorize?response_type=code&client_id={}&redirect_uri={}&scope={}&state={}\
             &code_challenge={}&code_challenge_method=S256",
            q(&self.client_id),
            q(&self.redirect_uri),
            q(SCOPE),
            q(&state),
            q(&challenge),
        );
        LoginStart { url, state, redirect_uri: self.redirect_uri.clone() }
    }

    /// Адрес страницы подтверждения без проверки зеркал (использует запомненное).
    pub fn authorize_url(&self) -> String {
        self.start_login(&cached_base()).url
    }

    fn pending_login(&self) -> Option<PendingLogin> {
        self.storage
            .get::<PendingLogin>(PENDING_KEY)
            .filter(|p| !p.verifier.is_empty() && now_secs() - p.created < PENDING_TTL)
    }

    fn headers<'a>(token: Option<&'a str>, bearer: &'a mut String) -> Vec<(&'a str, &'a str)> {
        let mut h = vec![("User-Agent", APP_NAME), ("Accept", "application/json")];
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

    /// Завершает вход. `input` — что угодно из: ссылка возврата целиком
    /// (`anilot://shikimori?code=…&state=…`, `http://127.0.0.1:53682/callback?code=…`), адрес
    /// страницы с кодом или сам код. Возвращает ник.
    pub fn complete_login(&self, input: &str) -> Result<String> {
        let cb = parse_callback(input);
        if let Some(e) = &cb.error {
            return Err(Error::msg(match e.as_str() {
                "access_denied" => "Доступ не подтверждён: вход отменён на странице Shikimori".to_string(),
                other => format!("Shikimori вернул ошибку входа: {other}"),
            }));
        }
        if cb.code.is_empty() {
            return Err(Error::msg("Код авторизации не найден: вставьте код или всю ссылку из адресной строки"));
        }
        let pending = self.pending_login();
        if let (Some(got), Some(p)) = (&cb.state, &pending) {
            if got != &p.state {
                return Err(Error::msg(
                    "Ссылка относится к другой попытке входа. Нажмите «Войти через Shikimori» и повторите",
                ));
            }
        }
        self.exchange(&cb.code, pending.as_ref())
    }

    /// Обмен кода авторизации на токены. Возвращает ник.
    pub fn exchange_code(&self, code: &str) -> Result<String> {
        self.exchange(&extract_code(code), self.pending_login().as_ref())
    }

    fn exchange(&self, code: &str, pending: Option<&PendingLogin>) -> Result<String> {
        if self.client_id.is_empty() {
            return Err(Error::msg("Укажите Client ID приложения Shikimori"));
        }
        // Тот же redirect_uri, что был в запросе авторизации: иначе Shikimori ответит invalid_grant.
        let redirect = pending.map(|p| p.redirect_uri.as_str()).unwrap_or(self.redirect_uri.as_str());
        let mut form: Vec<(&str, &str)> = vec![
            ("grant_type", "authorization_code"),
            ("client_id", &self.client_id),
            ("code", code),
            ("redirect_uri", redirect),
        ];
        // «Публичное» приложение секрета не имеет — тогда обходимся одним PKCE.
        if !self.client_secret.is_empty() {
            form.push(("client_secret", &self.client_secret));
        }
        if let Some(p) = pending {
            form.push(("code_verifier", &p.verifier));
        }
        let base = self.api_base();
        let resp = self.http.post_form(
            &format!("{base}/oauth/token"),
            &form,
            &[("User-Agent", APP_NAME), ("Accept", "application/json")],
        )?;
        if !resp.ok() {
            return Err(token_error(resp.status, &resp.body, redirect));
        }
        let json: Value = resp.json().map_err(|_| token_error(resp.status, &resp.body, redirect))?;
        let auth = self.store_tokens(&json, None)?;
        let mut bearer = String::new();
        let who = self.http.get(
            &format!("{base}/api/users/whoami"),
            &Self::headers(Some(&auth.access_token), &mut bearer),
        )?;
        let who: Value = who.json().map_err(|_| Error::msg("Не удалось получить профиль Shikimori"))?;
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
        self.storage.remove(PENDING_KEY);
        Ok(nickname)
    }

    fn access_token(&self) -> Result<String> {
        let auth = self.auth().ok_or_else(|| Error::msg("Войдите в Shikimori"))?;
        if auth.expires_at - now_secs() > 120.0 || auth.refresh_token.is_empty() {
            return Ok(auth.access_token);
        }
        self.refresh(&auth)
    }

    fn force_refresh(&self) -> Result<String> {
        let auth = self.auth().ok_or_else(|| Error::msg("Войдите в Shikimori"))?;
        if auth.refresh_token.is_empty() {
            return Err(Error::msg("Сессия Shikimori истекла — войдите заново"));
        }
        self.refresh(&auth)
    }

    fn refresh(&self, auth: &ShikiAuth) -> Result<String> {
        let mut form: Vec<(&str, &str)> = vec![
            ("grant_type", "refresh_token"),
            ("client_id", &self.client_id),
            ("refresh_token", &auth.refresh_token),
        ];
        if !self.client_secret.is_empty() {
            form.push(("client_secret", &self.client_secret));
        }
        let resp = self.http.post_form(
            &format!("{}/oauth/token", self.api_base()),
            &form,
            &[("User-Agent", APP_NAME), ("Accept", "application/json")],
        )?;
        if !resp.ok() {
            return Err(if matches!(resp.status, 400 | 401) {
                Error::msg("Сессия Shikimori истекла — войдите заново (кнопка «Войти через Shikimori»)")
            } else {
                token_error(resp.status, &resp.body, &self.redirect_uri)
            });
        }
        let json: Value = resp.json()?;
        Ok(self.store_tokens(&json, Some(auth))?.access_token)
    }

    /// Запрос к API Shikimori с соблюдением лимита (5 запросов/с и 90/мин), повтором при 429/5xx,
    /// сетевых сбоях и однократным обновлением токена при 401.
    fn call(&self, method: &str, path: &str, body: Option<&Value>, authorized: bool) -> Result<crate::http::Response> {
        let mut refreshed = false;
        let mut last_err: Option<Error> = None;
        for attempt in 0..6u32 {
            throttle();
            let token = if authorized { Some(self.access_token()?) } else { None };
            let mut bearer = String::new();
            let headers = Self::headers(token.as_deref(), &mut bearer);
            let url = format!("{}{path}", self.api_base());
            let result = match body {
                Some(b) => self.http.send_json(method, &url, b, &headers),
                None => self.http.get(&url, &headers),
            };
            match result {
                Ok(r) if r.status == 429 || r.status >= 500 => {
                    last_err = Some(Error::Status(r.status));
                    std::thread::sleep(Duration::from_secs(2u64 << attempt.min(4)));
                }
                Ok(r) if r.status == 401 && authorized && !refreshed => {
                    refreshed = true;
                    self.force_refresh()?;
                }
                Ok(r) => return Ok(r),
                Err(e) => {
                    forget_base();
                    last_err = Some(e);
                    std::thread::sleep(Duration::from_millis(600 * (attempt as u64 + 1)));
                }
            }
        }
        Err(last_err.unwrap_or_else(|| Error::msg("Shikimori не отвечает")))
    }

    fn get_json(&self, path: &str, authorized: bool) -> Result<(u16, Value)> {
        let resp = self.call("GET", path, None, authorized)?;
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

    /// Весь список аниме пользователя (постранично).
    fn fetch_rates(
        &self,
        user_id: i64,
        authorized: bool,
        progress: ProgressFn,
        cancel: &AtomicBool,
    ) -> Result<Vec<Value>> {
        let mut rates: Vec<Value> = Vec::new();
        let page_size = 100;
        for page in 1..=60 {
            if cancel.load(Ordering::Relaxed) {
                return Err(Error::Cancelled);
            }
            progress("Загружаем список Shikimori…", 0.02);
            let (st, chunk) = self.get_json(
                &format!("/api/users/{user_id}/anime_rates?limit={page_size}&page={page}&censored=false"),
                authorized,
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
        Ok(rates)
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

        let rates = self.fetch_rates(user_id, own, progress, cancel)?;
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

        // Список Shikimori загружается один раз: уже совпадающие записи не перезаписываются,
        // поэтому повторная синхронизация быстрая и не упирается в лимит запросов.
        progress("Загружаем список Shikimori…", 0.03);
        let existing: HashMap<i64, ExistingRate> = self
            .fetch_rates(auth.user_id, true, progress, cancel)?
            .iter()
            .filter_map(|r| {
                let target = r.get("anime")?.get("id")?.as_i64()?;
                Some((
                    target,
                    ExistingRate {
                        id: r.get("id")?.as_i64()?,
                        status: r.get("status").and_then(Value::as_str).unwrap_or_default().to_string(),
                        episodes: r.get("episodes").and_then(Value::as_i64).unwrap_or(0),
                    },
                ))
            })
            .collect();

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
            match self.upsert_rate(auth.user_id, mal, shiki_status, episodes, existing.get(&mal)) {
                Ok(_) => {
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
        }
        Ok(())
    }

    /// Создаёт или обновляет запись в списке Shikimori. `existing` — запись из уже загруженного
    /// списка (id, статус, серии): если ничего не изменилось, запрос не отправляется.
    /// Возвращает `true`, если данные были записаны.
    fn upsert_rate(
        &self,
        user_id: i64,
        target_id: i64,
        status: &str,
        episodes: Option<i32>,
        existing: Option<&ExistingRate>,
    ) -> Result<bool> {
        if let Some(e) = existing {
            if e.status == status && episodes.map(|n| i64::from(n) == e.episodes).unwrap_or(true) {
                return Ok(false);
            }
        }
        let mut rate = json!({ "status": status });
        if let Some(e) = episodes {
            rate["episodes"] = json!(e);
        }
        let mut rate_id = existing.map(|e| e.id);
        for _ in 0..2 {
            let resp = match rate_id {
                Some(id) => self.call("PATCH", &format!("/api/v2/user_rates/{id}"), Some(&json!({ "user_rate": rate })), true)?,
                None => {
                    let mut created = rate.clone();
                    created["user_id"] = json!(user_id);
                    created["target_id"] = json!(target_id);
                    created["target_type"] = json!("Anime");
                    self.call("POST", "/api/v2/user_rates", Some(&json!({ "user_rate": created })), true)?
                }
            };
            if resp.ok() {
                return Ok(true);
            }
            // Запись уже есть (список устарел): находим её и обновляем.
            if rate_id.is_none() && resp.status == 422 {
                let found = self.call(
                    "GET",
                    &format!("/api/v2/user_rates?user_id={user_id}&target_id={target_id}&target_type=Anime"),
                    None,
                    true,
                )?;
                rate_id = found
                    .json::<Value>()
                    .ok()
                    .and_then(|v| v.as_array().and_then(|a| a.first().cloned()))
                    .and_then(|r| r.get("id").and_then(Value::as_i64));
                if rate_id.is_some() {
                    continue;
                }
            }
            let detail: String = resp.text().chars().take(160).collect();
            return Err(Error::msg(format!("Shikimori ответил HTTP {} {detail}", resp.status)));
        }
        Err(Error::msg("не удалось обновить запись"))
    }
}

/// Запись списка, уже существующая на Shikimori.
struct ExistingRate {
    id: i64,
    status: String,
    episodes: i64,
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

// ───────────────────────── ограничение частоты запросов ─────────────────────────

/// Shikimori: не более 5 запросов в секунду и 90 в минуту. Держим ~85 в минуту.
const MIN_GAP: Duration = Duration::from_millis(700);
static LAST_CALL: Mutex<Option<Instant>> = Mutex::new(None);

/// Ждёт, пока можно отправить следующий запрос к Shikimori. Общий для всех потоков и модулей
/// (синхронизация, поиск MAL ID для AniSkip), поэтому суммарно лимит не превышается.
pub fn throttle() {
    let wait = {
        let mut guard = LAST_CALL.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let slot = match *guard {
            Some(last) => (last + MIN_GAP).max(now),
            None => now,
        };
        *guard = Some(slot);
        slot.saturating_duration_since(now)
    };
    if !wait.is_zero() {
        std::thread::sleep(wait);
    }
}

/// Понятное сообщение об ошибке обмена кода (вместо голого «HTTP 400»).
fn token_error(status: u16, body: &[u8], redirect: &str) -> Error {
    let Ok(json) = serde_json::from_slice::<Value>(body) else {
        return Error::msg(format!(
            "Shikimori вернул не JSON (HTTP {status}). Возможно, домен заблокирован — включите VPN"
        ));
    };
    let code = json.get("error").and_then(Value::as_str).unwrap_or("");
    let desc = json.get("error_description").and_then(Value::as_str).unwrap_or("");
    let hint = match code {
        "invalid_client" => {
            "Неверный Client ID или Client Secret. Если приложение на Shikimori публичное (без секрета), \
             оставьте поле Client Secret пустым."
                .to_string()
        }
        "invalid_grant" => format!(
            "Код устарел, уже использован или Redirect URI в приложении Shikimori не совпадает с «{redirect}». \
             Впишите оба адреса из AniLot в поле Redirect URI и нажмите «Войти через Shikimori» заново."
        ),
        "invalid_request" | "invalid_redirect_uri" => format!(
            "Проверьте настройки приложения Shikimori: в Redirect URI должен быть точно «{redirect}»."
        ),
        "unauthorized_client" | "invalid_scope" => {
            "Приложение Shikimori не разрешает эти права — создайте приложение заново.".to_string()
        }
        _ => String::new(),
    };
    let detail = [code, desc].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(": ");
    let mut text = format!("Shikimori отклонил вход (HTTP {status}{}).", if detail.is_empty() { String::new() } else { format!(", {detail}") });
    if !hint.is_empty() {
        text.push(' ');
        text.push_str(&hint);
    }
    Error::msg(text)
}

// ───────────────────────── приём кода ─────────────────────────

fn html_page(ok: bool, title: &str, text: &str) -> String {
    let color = if ok { "#2e9d5b" } else { "#d64545" };
    format!(
        "<!doctype html><html><head><meta charset=utf-8><meta name=viewport content='width=device-width,initial-scale=1'>\
         <title>AniLot</title></head><body style=\"font-family:system-ui,sans-serif;text-align:center;margin:0;padding:20vh 24px 0;\
         background:#16161a;color:#f2f2f2\"><h2 style='color:{color}'>{title}</h2><p>{text}</p></body></html>"
    )
}

/// Слушает `http://127.0.0.1:PORT/callback` и возвращает полный адрес возврата
/// (`http://127.0.0.1:PORT/callback?code=…&state=…`) — его принимает [`Shikimori::complete_login`].
/// Работает, пока не придёт ответ, не истечёт `timeout` или не будет установлен `cancel`.
pub fn wait_for_loopback(port: u16, timeout: Duration, cancel: &AtomicBool) -> Result<String> {
    // Предыдущее ожидание могло ещё не освободить порт — даём ему до 1.5 с.
    let mut bound = None;
    for _ in 0..15 {
        match TcpListener::bind(("127.0.0.1", port)) {
            Ok(l) => {
                bound = Some(l);
                break;
            }
            Err(_) if cancel.load(Ordering::Relaxed) => return Err(Error::Cancelled),
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    }
    let Some(listener) = bound else {
        return Err(Error::msg(format!(
            "Порт {port} занят другой программой. Закройте её или вставьте адрес из браузера вручную"
        )));
    };
    listener.set_nonblocking(true)?;
    let deadline = Instant::now() + timeout;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        match listener.accept() {
            Ok((mut stream, _)) => {
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let mut buf = [0u8; 8192];
                let n = stream.read(&mut buf).unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]);
                let line = request.lines().next().unwrap_or_default();
                let target = line.split_whitespace().nth(1).unwrap_or("/").to_string();
                let full = format!("http://127.0.0.1:{port}{target}");
                let parsed = url::Url::parse(&full).ok();
                let is_callback = parsed.as_ref().map(|u| u.path() == "/callback").unwrap_or(false);
                let cb = parse_callback(&full);
                let has_answer = is_callback && (!cb.code.is_empty() || cb.error.is_some());
                let (status, body) = if has_answer && cb.error.is_none() {
                    ("200 OK", html_page(true, "AniLot: Shikimori подключён", "Можно закрыть эту вкладку и вернуться в приложение."))
                } else if has_answer {
                    ("200 OK", html_page(false, "AniLot: вход отменён", "Доступ не был подтверждён. Вернитесь в приложение и попробуйте ещё раз."))
                } else {
                    ("404 Not Found", html_page(false, "AniLot", "Ожидается переход со страницы Shikimori."))
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.flush();
                if has_answer {
                    return Ok(full);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if Instant::now() > deadline {
                    return Err(Error::msg(
                        "Время ожидания входа истекло. Нажмите «Войти через Shikimori» ещё раз",
                    ));
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(e) => return Err(e.into()),
        }
    }
}

static LOGIN_WAIT: Mutex<Option<Arc<AtomicBool>>> = Mutex::new(None);

/// Ждёт возврат из браузера на ПК. Новое ожидание отменяет предыдущее (повторное нажатие
/// «Войти» не оставляет занятый порт). Блокирует поток — вызывать из фона.
pub fn wait_for_login_callback(timeout: Duration) -> Result<String> {
    let flag = Arc::new(AtomicBool::new(false));
    if let Ok(mut g) = LOGIN_WAIT.lock() {
        if let Some(old) = g.replace(flag.clone()) {
            old.store(true, Ordering::Relaxed);
        }
    }
    wait_for_loopback(LOOPBACK_PORT, timeout, &flag)
}

/// Останавливает ожидание, начатое [`wait_for_login_callback`].
pub fn cancel_login_wait() {
    if let Ok(mut g) = LOGIN_WAIT.lock() {
        if let Some(old) = g.take() {
            old.store(true, Ordering::Relaxed);
        }
    }
}

fn apply_pairs(cb: &mut Callback, pairs: impl Iterator<Item = (String, String)>) {
    for (k, v) in pairs {
        match k.as_str() {
            "code" if cb.code.is_empty() => cb.code = v.trim().to_string(),
            "state" => cb.state = Some(v),
            "error" => cb.error = Some(v),
            _ => {}
        }
    }
}

/// Разбирает то, что вернул Shikimori или вставил пользователь:
/// * `anilot://shikimori?code=…&state=…`, `http://127.0.0.1:53682/callback?code=…`;
/// * адрес страницы кода `https://shikimori.io/oauth/authorize/КОД`;
/// * `code=…&state=…` или просто код (пробелы, переводы строк и кавычки отбрасываются).
pub fn parse_callback(input: &str) -> Callback {
    let input = input.trim().trim_matches(|c: char| matches!(c, '"' | '\'' | '`' | '<' | '>' | '«' | '»'));
    let mut cb = Callback::default();
    if let Ok(u) = url::Url::parse(input) {
        apply_pairs(&mut cb, u.query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())));
        if cb.code.is_empty() && cb.error.is_none() {
            // Страница с кодом: …/oauth/authorize/КОД (или …/oauth/authorize/native?code=…).
            let segs: Vec<&str> = u.path_segments().map(|s| s.filter(|p| !p.is_empty()).collect()).unwrap_or_default();
            if let Some(i) = segs.iter().position(|s| *s == "authorize") {
                if let Some(last) = segs.get(i + 1).filter(|s| **s != "native") {
                    cb.code = (*last).to_string();
                }
            }
        }
    } else if input.contains("code=") || input.contains("error=") {
        let query = input.split_once('?').map(|(_, q)| q).unwrap_or(input);
        let query = query.split('#').next().unwrap_or(query);
        apply_pairs(&mut cb, url::form_urlencoded::parse(query.as_bytes()).map(|(k, v)| (k.into_owned(), v.into_owned())));
    } else {
        cb.code = input.chars().filter(|c| !c.is_whitespace()).collect();
    }
    cb
}

/// Код авторизации из ссылки возврата или просто код. См. [`parse_callback`].
pub fn extract_code(input: &str) -> String {
    parse_callback(input).code
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_known_vectors() {
        let hex = |d: [u8; 32]| d.iter().map(|b| format!("{b:02x}")).collect::<String>();
        assert_eq!(hex(sha256(b"")), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(hex(sha256(b"abc")), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        // длиннее одного блока
        let long = "abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
        assert_eq!(hex(sha256(long.as_bytes())), "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1");
    }

    #[test]
    fn pkce_matches_rfc7636_example() {
        // RFC 7636, приложение B
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        assert_eq!(b64url(&sha256(verifier.as_bytes())), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    }

    #[test]
    fn redirect_uris_are_concrete_and_distinct() {
        assert_eq!(REDIRECT_URIS, ["http://127.0.0.1:53682/callback", "anilot://shikimori"]);
        assert_eq!(redirect_uris_text(), "http://127.0.0.1:53682/callback\nanilot://shikimori");
        assert!(REDIRECT_URIS.contains(&default_redirect()));
        // `urn:ietf:wg:oauth:2.0:oob` больше не используется: Shikimori требует точный адрес
        assert!(!redirect_uris_text().contains("urn:"));
    }

    #[test]
    fn authorize_url_has_pkce_state_and_exact_redirect() {
        let s = Shikimori::new(Http::new(), Storage::memory(), "my id", "secret");
        let u = s.authorize_url();
        assert!(u.contains("client_id=my+id") && u.contains("scope=user_rates") && u.contains("response_type=code"));
        assert!(u.contains("code_challenge_method=S256") && u.contains("&state=") && u.contains("&code_challenge="));
        assert!(u.contains(&format!("redirect_uri={}", q(default_redirect()))));
        let p = s.pending_login().expect("вход должен быть запомнен");
        assert!(u.contains(&format!("state={}", p.state)));
        assert!(u.contains(&format!("code_challenge={}", b64url(&sha256(p.verifier.as_bytes())))));
        assert!(p.verifier.len() >= 43 && p.verifier.len() <= 128);
        assert_eq!(p.redirect_uri, default_redirect());
    }

    #[test]
    fn every_login_gets_fresh_state() {
        let s = Shikimori::new(Http::new(), Storage::memory(), "id", "");
        s.authorize_url();
        let a = s.pending_login().unwrap();
        s.authorize_url();
        let b = s.pending_login().unwrap();
        assert_ne!(a.state, b.state);
        assert_ne!(a.verifier, b.verifier);
    }

    #[test]
    fn complete_login_rejects_foreign_state_without_network() {
        let s = Shikimori::new(Http::new(), Storage::memory(), "id", "secret");
        s.authorize_url();
        let e = s.complete_login("anilot://shikimori?code=abc&state=WRONG").unwrap_err().to_string();
        assert!(e.contains("другой попытке"), "{e}");
        let e = s.complete_login("anilot://shikimori?error=access_denied").unwrap_err().to_string();
        assert!(e.contains("отменён"), "{e}");
        assert!(s.complete_login("   ").unwrap_err().to_string().contains("Код авторизации не найден"));
    }

    #[test]
    fn parse_callback_understands_every_form() {
        assert_eq!(extract_code("  abc123\n"), "abc123");
        assert_eq!(extract_code("abc\n123 "), "abc123");
        assert_eq!(extract_code("anilot://shikimori?code=abc123"), "abc123");
        let cb = parse_callback("http://127.0.0.1:53682/callback?code=A-b_C&state=S1");
        assert_eq!((cb.code.as_str(), cb.state.as_deref()), ("A-b_C", Some("S1")));
        let cb = parse_callback("code=XYZ&state=Q");
        assert_eq!((cb.code.as_str(), cb.state.as_deref()), ("XYZ", Some("Q")));
        assert_eq!(extract_code("?code=XYZ"), "XYZ");
        assert_eq!(extract_code("\"quoted-code\""), "quoted-code");
        assert_eq!(extract_code("https://shikimori.io/oauth/authorize/PATHCODE"), "PATHCODE");
        assert_eq!(extract_code("https://shikimori.io/oauth/authorize/native?code=QCODE"), "QCODE");
        assert_eq!(parse_callback("anilot://shikimori?error=access_denied").error.as_deref(), Some("access_denied"));
        assert!(extract_code("https://shikimori.io/oauth/authorize/native").is_empty());
    }

    #[test]
    fn token_errors_are_explained() {
        let e = token_error(400, br#"{"error":"invalid_grant","error_description":"x"}"#, "anilot://shikimori").to_string();
        assert!(e.contains("invalid_grant") && e.contains("anilot://shikimori") && e.contains("оба адреса"), "{e}");
        let e = token_error(401, br#"{"error":"invalid_client"}"#, "x").to_string();
        assert!(e.contains("Client Secret"), "{e}");
        assert!(token_error(502, b"<html>", "x").to_string().contains("не JSON"));
    }

    #[test]
    fn throttle_spaces_requests() {
        throttle();
        let t = Instant::now();
        throttle();
        assert!(t.elapsed() >= MIN_GAP - Duration::from_millis(50));
    }

    #[test]
    fn mirrors_prefer_unblocked_domain() {
        // shikimori.one заблокирован РКН — рабочее зеркало должно идти первым.
        assert_eq!(SHIKI_MIRRORS[0], "https://shikimori.io");
        assert!(SHIKI_MIRRORS.iter().any(|m| m.contains("shikimori.one")));
        let list = candidate_bases();
        assert_eq!(list.last().map(String::as_str), Some("https://shiki.one"));
    }

    fn fetch(port: u16, path: &str) -> String {
        let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(s, "GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
        let mut out = String::new();
        let _ = s.read_to_string(&mut out);
        out
    }

    #[test]
    fn loopback_receives_code_and_state() {
        let port = 53699;
        let cancel = Arc::new(AtomicBool::new(false));
        let c = cancel.clone();
        let handle = std::thread::spawn(move || wait_for_loopback(port, Duration::from_secs(10), &c));
        std::thread::sleep(Duration::from_millis(300));
        // посторонние запросы (иконка, другой путь) не должны завершать ожидание
        assert!(fetch(port, "/favicon.ico").contains("404"));
        assert!(fetch(port, "/callback").contains("404"));
        assert!(fetch(port, "/callback?code=XYZ&state=ST").contains("200 OK"));
        let got = handle.join().unwrap().unwrap();
        let cb = parse_callback(&got);
        assert_eq!((cb.code.as_str(), cb.state.as_deref()), ("XYZ", Some("ST")));
    }

    #[test]
    fn loopback_wait_can_be_cancelled_and_reports_busy_port() {
        let port = 53698;
        let cancel = Arc::new(AtomicBool::new(false));
        let c = cancel.clone();
        let handle = std::thread::spawn(move || wait_for_loopback(port, Duration::from_secs(30), &c));
        std::thread::sleep(Duration::from_millis(300));
        let busy = wait_for_loopback(port, Duration::from_secs(1), &AtomicBool::new(false));
        assert!(busy.unwrap_err().to_string().contains("занят"));
        cancel.store(true, Ordering::Relaxed);
        assert!(matches!(handle.join().unwrap(), Err(Error::Cancelled)));
    }
}
