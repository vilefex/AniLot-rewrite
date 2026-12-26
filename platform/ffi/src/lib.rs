//! Мост между `anilot-core` и нативными интерфейсами (SwiftUI / Jetpack Compose).
//!
//! Весь обмен данными — JSON-строки: модели `anilot-core` уже сериализуются serde, а на стороне
//! Swift и Kotlin они разбираются в `Codable` / `kotlinx.serialization`. Все методы блокирующие —
//! вызывайте их из фонового потока (`Dispatchers.IO` / `Task.detached`).

uniffi::setup_scaffolding!();

mod extra;
mod jobs;
mod native_surface;
mod player;

use anilot_core::anixart::*;
use anilot_core::http::Http;
use anilot_core::images::{self, ImageOptions};
use anilot_core::settings::{self, RememberedSource, Settings};
use anilot_core::sources;
use anilot_core::storage::Storage;
use serde::Serialize;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

const TOKEN_KEY: &str = "anixart_token";
const PROFILE_KEY: &str = "anixart_profile_id";
const LOGIN_KEY: &str = "anixart_login";
const THUMB_SIDE: u32 = 560;

#[derive(Debug, thiserror::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum FfiError {
    #[error("{0}")]
    Failed(String),
}

type FfiResult<T> = Result<T, FfiError>;

fn err<E: std::fmt::Display>(e: E) -> FfiError {
    FfiError::Failed(e.to_string())
}

fn js<T: Serialize>(value: &T) -> FfiResult<String> {
    serde_json::to_string(value).map_err(err)
}

fn page<T: Serialize>(p: Page<T>) -> FfiResult<String> {
    let has_next = p.has_next();
    js(&json!({
        "items": p.items,
        "page": p.page,
        "total_pages": p.total_pages,
        "total_count": p.total_count,
        "has_next": has_next,
    }))
}

fn catalog_kind(kind: &str) -> Catalog {
    match kind {
        "ongoing" => Catalog::Ongoing,
        "announced" => Catalog::Announced,
        "finished" => Catalog::Finished,
        "movies" => Catalog::Movies,
        "ova" => Catalog::Ova,
        _ => Catalog::Popular,
    }
}

fn block_json(b: &ArticleBlock) -> Value {
    match b {
        ArticleBlock::Paragraph(t) => json!({"type": "paragraph", "text": t}),
        ArticleBlock::Header { text, level } => {
            json!({"type": "header", "text": text, "level": level})
        }
        ArticleBlock::Quote { text, caption } => {
            json!({"type": "quote", "text": text, "caption": caption})
        }
        ArticleBlock::List { ordered, items } => {
            json!({"type": "list", "ordered": ordered, "items": items})
        }
        ArticleBlock::Media(urls) => json!({"type": "media", "urls": urls}),
        ArticleBlock::Embed { url, title } => json!({"type": "embed", "url": url, "title": title}),
        ArticleBlock::Delimiter => json!({"type": "delimiter"}),
    }
}

fn article_json(a: &Article) -> FfiResult<Value> {
    let mut v = serde_json::to_value(a).map_err(err)?;
    if let Some(obj) = v.as_object_mut() {
        obj.insert(
            "blocks".into(),
            Value::Array(a.blocks.iter().map(block_json).collect()),
        );
        obj.insert("preview".into(), Value::String(a.preview(280)));
        obj.insert(
            "first_image".into(),
            a.first_image()
                .map(|s| Value::String(s.to_string()))
                .unwrap_or(Value::Null),
        );
    }
    Ok(v)
}

struct State {
    settings: Settings,
    token: Option<String>,
    profile_id: i64,
}

#[derive(uniffi::Object)]
pub struct Engine {
    http: Http,
    /// Для «тяжёлых» запросов (разбор видеоисточников, Shikimori, AniSkip, обновления): медленная мобильная сеть,
    /// несколько запросов подряд и крупные JSON-ответы не укладываются в 8 с общего таймаута обычного агента.
    http_slow: Http,
    http_img: Http,
    storage: Storage,
    data_dir: PathBuf,
    state: Mutex<State>,
    downloads: Arc<jobs::Downloads>,
    sync: Arc<jobs::SyncJob>,
    /// Восстановление сессии выполняется по одному: при истёкшем токене сразу несколько экранов
    /// получают 401, и без блокировки каждый запускал бы свой вход.
    recover_lock: Mutex<()>,
}

impl Engine {
    /// Файл кэша обложки. Миниатюры (`thumb`) лежат отдельно от оригиналов.
    fn image_file(&self, url: &str, thumb: bool) -> PathBuf {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        // http/https-варианты одной ссылки делят один файл кэша
        images::upgrade_https(url).hash(&mut h);
        let suffix = if thumb { "_s.jpg" } else { ".img" };
        self.data_dir.join("images").join(format!("{:016x}{suffix}", h.finish()))
    }

    fn st(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn client(&self) -> AnixartClient {
        let s = self.st();
        AnixartClient::new(self.http.clone(), s.settings.alternative_connection)
            .with_token(s.token.clone())
    }

    /// Клиент для входа в аккаунт. Обычный агент (3 с на соединение, 8 с на запрос) рассчитан на
    /// быстрые запросы каталога; на мобильной сети TLS-рукопожатие + вход в него не укладывались,
    /// и вместо результата пользователь видел ошибку. Вход идёт на агенте с длинными таймаутами и
    /// всегда **без** старого токена.
    fn auth_client(&self) -> AnixartClient {
        let s = self.st();
        AnixartClient::new(self.http_slow.clone(), s.settings.alternative_connection)
    }

    fn image_opts(&self) -> ImageOptions {
        let s = self.st();
        let custom = if s.settings.image_proxy.trim().is_empty() {
            std::env::var("ANILOT_IMAGE_PROXY").unwrap_or_default()
        } else {
            s.settings.image_proxy.clone()
        };
        ImageOptions {
            alternative: s.settings.alternative_connection,
            proxy_enabled: s.settings.image_proxy_enabled,
            custom_proxy: custom,
        }
    }

    fn finish_sign_in(&self, login: &str, password: &str, s: &Session) -> FfiResult<String> {
        self.storage.set(TOKEN_KEY, &s.token);
        self.storage.set(PROFILE_KEY, &s.profile_id);
        self.storage.set(LOGIN_KEY, &s.login);
        self.storage.flush();
        let remember = {
            let mut st = self.st();
            st.token = Some(s.token.clone());
            st.profile_id = s.profile_id;
            st.settings.remember_password
        };
        if remember {
            settings::remember_account(&self.storage, login, &s.login, password);
            self.storage.flush();
        }
        js(&json!({"authorized": true, "profile_id": s.profile_id, "login": s.login}))
    }
}

#[uniffi::export]
impl Engine {
    #[uniffi::constructor]
    pub fn new(data_dir: String) -> Arc<Self> {
        let dir = PathBuf::from(data_dir);
        let storage = Storage::open(&dir).unwrap_or_else(|_| Storage::memory());
        let settings = Settings::load(&storage);
        let token: Option<String> = storage.get(TOKEN_KEY);
        let profile_id: i64 = storage.get(PROFILE_KEY).unwrap_or(0);
        // Mobile UI requests must fail promptly; large downloads use their own unbounded-body agent.
        let http = Http::with_timeouts(3, 8);
        // Разбор источников (Libria, Kodik, Sibnet) делает 2–5 запросов подряд и качает JSON/HTML с CDN за Cloudflare:
        // на 3 с соединения и 8 с общего времени он на мобильной сети почти всегда обрывался.
        let http_slow = Http::with_timeouts(8, 45);
        let engine = Arc::new(Self {
            downloads: jobs::Downloads::new(Http::for_downloads(), storage.clone(), dir.clone()),
            sync: jobs::SyncJob::new(),
            http,
            http_slow,
            http_img: Http::for_images(),
            storage,
            data_dir: dir,
            state: Mutex::new(State {
                settings,
                token,
                profile_id,
            }),
            recover_lock: Mutex::new(()),
        });
        // Выбираем рабочее зеркало API заранее, пока пользователь вводит логин.
        let client = engine.client();
        let _ = std::thread::Builder::new()
            .name("anilot-warmup".into())
            .spawn(move || client.warm_up());
        engine
    }

    pub fn version(&self) -> String {
        anilot_core::APP_VERSION.to_string()
    }

    // ───────── Аккаунт ─────────

    pub fn session_info(&self) -> FfiResult<String> {
        let s = self.st();
        let login: String = self.storage.get(LOGIN_KEY).unwrap_or_default();
        js(&json!({"authorized": s.token.is_some(), "profile_id": s.profile_id, "login": login}))
    }

    pub fn sign_in(&self, login: String, password: String) -> FfiResult<String> {
        let session = self
            .auth_client()
            .sign_in(login.trim(), &password)
            .map_err(err)?;
        self.finish_sign_in(login.trim(), &password, &session)
    }

    pub fn sign_in_saved(&self, login: String) -> FfiResult<String> {
        let account = settings::saved_accounts(&self.storage)
            .into_iter()
            .find(|a| a.matches(&login))
            .ok_or_else(|| err("сохранённый аккаунт не найден"))?;
        let password = account
            .password(&self.storage)
            .ok_or_else(|| err("не удалось прочитать пароль"))?;
        let session = self
            .auth_client()
            .sign_in(&account.login, &password)
            .map_err(err)?;
        self.finish_sign_in(&account.login, &password, &session)
    }

    /// Проверяет сохранённую сессию и при необходимости обновляет её. Вызывать при запуске и когда
    /// любой запрос вернул «Сессия истекла (код 401)».
    ///
    /// * токен рабочий или сети нет → ничего не меняется;
    /// * сервер отверг токен и пароль запомнен → тихий повторный вход;
    /// * сервер отверг токен, пароля нет → токен стирается, приложение покажет форму входа
    ///   (раньше на каждом экране бесконечно висел код ошибки).
    ///
    /// Возвращает то же, что `session_info`.
    pub fn recover_session(&self) -> FfiResult<String> {
        // Параллельные вызовы ждут первого: после него токен уже свежий, и повторный вход не нужен.
        let _guard = self.recover_lock.lock().unwrap_or_else(|e| e.into_inner());
        let (has_token, profile_id) = {
            let s = self.st();
            (s.token.is_some(), s.profile_id)
        };
        if !has_token || profile_id <= 0 {
            return self.session_info();
        }
        match self.client().session_rejected(profile_id) {
            Ok(true) => {}
            _ => return self.session_info(),
        }
        let login: String = self.storage.get(LOGIN_KEY).unwrap_or_default();
        let account = settings::saved_accounts(&self.storage)
            .into_iter()
            .find(|a| a.matches(&login));
        if let Some((account, password)) =
            account.and_then(|a| a.password(&self.storage).map(|p| (a, p)))
        {
            if let Ok(session) = self.auth_client().sign_in(&account.login, &password) {
                return self.finish_sign_in(&account.login, &password, &session);
            }
        }
        // Токен недействителен, а войти заново нечем (или вход не удался) — выходим из сессии.
        self.sign_out();
        self.session_info()
    }

    pub fn saved_accounts(&self) -> FfiResult<String> {
        let names: Vec<String> = settings::saved_accounts(&self.storage)
            .iter()
            .map(|a| a.display_name().to_string())
            .collect();
        js(&names)
    }

    pub fn forget_account(&self, login: String) {
        settings::forget_account(&self.storage, &login);
        self.storage.flush();
    }

    pub fn sign_out(&self) {
        self.storage.remove(TOKEN_KEY);
        self.storage.remove(PROFILE_KEY);
        self.storage.remove(LOGIN_KEY);
        self.storage.flush();
        let mut st = self.st();
        st.token = None;
        st.profile_id = 0;
    }

    // ───────── Каталог ─────────

    pub fn catalog(&self, kind: String, page_no: i32) -> FfiResult<String> {
        page(
            self.client()
                .catalog(catalog_kind(&kind), page_no)
                .map_err(err)?,
        )
    }

    pub fn recommendations(&self, page_no: i32, previous_page: i32) -> FfiResult<String> {
        let client = self.client();
        match client.discover_recommendations(page_no, previous_page) {
            Ok(p) if !p.items.is_empty() => page(p),
            _ => page(client.personal_recommendations().map_err(err)?),
        }
    }

    pub fn interesting(&self) -> FfiResult<String> {
        js(&self.client().discover_interesting().map_err(err)?)
    }

    pub fn schedule(&self) -> FfiResult<String> {
        let s = self.client().schedule().map_err(err)?;
        let days: Vec<Value> = s
            .days
            .iter()
            .map(|(label, list)| json!({"label": label, "items": list}))
            .collect();
        js(&days)
    }

    pub fn search(&self, query: String, page_no: i32) -> FfiResult<String> {
        if page_no == 0 {
            settings::add_search_history(&self.storage, &query);
        }
        page(
            self.client()
                .search_releases(&query, page_no)
                .map_err(err)?,
        )
    }

    pub fn search_history(&self) -> FfiResult<String> {
        js(&settings::search_history(&self.storage))
    }

    pub fn clear_search_history(&self) {
        settings::clear_search_history(&self.storage);
    }

    // ───────── Релиз ─────────

    pub fn release(&self, id: i64) -> FfiResult<String> {
        js(&self.client().release(id).map_err(err)?)
    }

    pub fn random_release(&self) -> FfiResult<String> {
        js(&self.client().random_release().map_err(err)?)
    }

    pub fn release_comments(&self, id: i64, page_no: i32) -> FfiResult<String> {
        page(self.client().release_comments(id, page_no).map_err(err)?)
    }

    pub fn add_comment(&self, release_id: i64, message: String, spoiler: bool) -> FfiResult<()> {
        self.client()
            .add_comment(release_id, &message, spoiler)
            .map_err(err)
    }

    pub fn vote(&self, release_id: i64, stars: i32) -> FfiResult<()> {
        if stars <= 0 {
            self.client().unvote(release_id).map_err(err)
        } else {
            self.client().vote(release_id, stars).map_err(err)
        }
    }

    // ───────── Серии и воспроизведение ─────────

    pub fn episode_types(&self, release_id: i64) -> FfiResult<String> {
        js(&self.client().episode_types(release_id).map_err(err)?)
    }

    pub fn episode_sources(&self, release_id: i64, type_id: i64) -> FfiResult<String> {
        js(&self
            .client()
            .episode_sources(release_id, type_id)
            .map_err(err)?)
    }

    pub fn episodes(&self, release_id: i64, type_id: i64, source_id: i64) -> FfiResult<String> {
        js(&self
            .client()
            .episodes(release_id, type_id, source_id)
            .map_err(err)?)
    }

    pub fn episode_target(
        &self,
        release_id: i64,
        source_id: i64,
        position: i32,
    ) -> FfiResult<String> {
        js(&self
            .client()
            .episode_target(release_id, source_id, position)
            .map_err(err)?)
    }

    pub fn mark_watched(&self, release_id: i64, source_id: i64, position: i32) -> FfiResult<()> {
        let c = self.client();
        c.mark_watched(release_id, source_id, position)
            .map_err(err)?;
        let _ = c.history_add(release_id, source_id, position);
        Ok(())
    }

    /// Достаёт прямые ссылки на поток (Kodik / Libria / Sibnet / generic).
    pub fn resolve(&self, page_url: String) -> FfiResult<String> {
        let preferred = self.st().settings.preferred_quality.clone();
        let m = sources::resolve(&self.http_slow, &page_url).map_err(err)?;
        let picked = m.pick(&preferred).map(|v| v.url.clone());
        js(&json!({
            "provider": m.provider,
            "variants": m.variants.iter().map(|v| json!({"label": v.label, "url": v.url})).collect::<Vec<_>>(),
            "headers": m.headers.iter().map(|(k, v)| json!({"name": k, "value": v})).collect::<Vec<_>>(),
            "subtitles": m.subtitles.iter().map(|s| json!({"label": s.label, "url": s.url})).collect::<Vec<_>>(),
            "picked": picked,
        }))
    }

    pub fn remembered_source(&self, release_id: i64) -> FfiResult<String> {
        js(&settings::remembered_source(&self.storage, release_id))
    }

    pub fn remember_source(
        &self,
        release_id: i64,
        type_id: i64,
        type_name: String,
        source_id: i64,
        source_name: String,
    ) {
        settings::remember_source(
            &self.storage,
            release_id,
            RememberedSource {
                type_id,
                type_name,
                source_id,
                source_name,
            },
        );
    }

    // ───────── Списки и профиль ─────────

    pub fn my_list(&self, status: i32, page_no: i32) -> FfiResult<String> {
        page(
            self.client()
                .my_list(ListStatus::from_id(status), page_no)
                .map_err(err)?,
        )
    }

    pub fn favorites(&self, page_no: i32) -> FfiResult<String> {
        page(self.client().favorites(page_no).map_err(err)?)
    }

    pub fn history(&self, page_no: i32) -> FfiResult<String> {
        page(self.client().history(page_no).map_err(err)?)
    }

    /// `status` = 0 — убрать из списка (`old_status` — откуда).
    pub fn set_list_status(&self, release_id: i64, old_status: i32, status: i32) -> FfiResult<()> {
        let c = self.client();
        if status == 0 {
            if old_status != 0 {
                c.list_remove(ListStatus::from_id(old_status), release_id)
                    .map_err(err)?;
            }
            return Ok(());
        }
        c.list_add(ListStatus::from_id(status), release_id)
            .map_err(err)
    }

    pub fn set_favorite(&self, release_id: i64, on: bool) -> FfiResult<()> {
        let c = self.client();
        if on {
            c.favorite_add(release_id).map_err(err)
        } else {
            c.favorite_remove(release_id).map_err(err)
        }
    }

    pub fn profile(&self, id: i64) -> FfiResult<String> {
        js(&self.client().profile(id).map_err(err)?)
    }

    // ───────── Лента ─────────

    pub fn feed(&self, page_no: i32, latest: bool) -> FfiResult<String> {
        let c = self.client();
        let p = if latest {
            c.feed_latest(page_no)
        } else {
            c.feed(page_no, None)
        }
        .map_err(err)?;
        let has_next = p.has_next();
        let items: Vec<Value> = p.items.iter().map(article_json).collect::<FfiResult<_>>()?;
        js(
            &json!({"items": items, "page": p.page, "total_pages": p.total_pages, "total_count": p.total_count, "has_next": has_next}),
        )
    }

    pub fn article(&self, id: i64) -> FfiResult<String> {
        js(&article_json(&self.client().article(id).map_err(err)?)?)
    }

    // ───────── Настройки и кэш ─────────

    pub fn settings(&self) -> FfiResult<String> {
        js(&self.st().settings)
    }

    /// Меняет одно поле настроек: `value_json` — JSON-значение (`"Dark"`, `true`, `16747039`).
    pub fn set_setting(&self, key: String, value_json: String) -> FfiResult<String> {
        let value: Value = serde_json::from_str(&value_json).map_err(err)?;
        let mut st = self.st();
        let mut current = serde_json::to_value(&st.settings).map_err(err)?;
        if let Some(obj) = current.as_object_mut() {
            obj.insert(key, value);
        }
        let updated: Settings = serde_json::from_value(current).map_err(err)?;
        updated.save(&self.storage);
        st.settings = updated;
        js(&st.settings)
    }

    /// Путь к уже скачанной обложке (без сети) — чтобы кэш не стоял в очереди за загрузками.
    pub fn cached_image_path(&self, url: String, thumb: bool) -> Option<String> {
        let path = self.image_file(&url, thumb);
        path.exists().then(|| path.to_string_lossy().into_owned())
    }

    /// Скачивает обложку в кэш (HTTPS-апгрейд → альтернативное подключение → прокси) и возвращает путь к файлу.
    pub fn image_path(&self, url: String, thumb: bool) -> FfiResult<String> {
        let path = self.image_file(&url, thumb);
        if !path.exists() {
            let side = thumb.then_some(THUMB_SIDE);
            images::fetch_to_file(&self.http_img, &url, &self.image_opts(), &path, side).map_err(err)?;
        }
        Ok(path.to_string_lossy().into_owned())
    }

    pub fn clear_image_cache(&self) -> u64 {
        let mut freed = 0;
        if let Ok(rd) = std::fs::read_dir(self.data_dir.join("images")) {
            for e in rd.flatten() {
                freed += e.metadata().map(|m| m.len()).unwrap_or(0);
                let _ = std::fs::remove_file(e.path());
            }
        }
        freed
    }
}
