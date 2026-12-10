//! Дополнительные каталоги серий вне Anixart: AnimeLib, AnimeVost, SameBand и YummyAnime (CVH, Aksor).
//!
//! Идея та же, что у AnixApp: к официальным озвучкам и источникам Anixart подмешиваются свои. Если команда
//! озвучки уже есть в Anixart (ключ совпал по [`translation_key`]), новый источник просто добавляется в её
//! список; иначе появляется отдельная «внешняя» озвучка. Всё это делает [`crate::anixart::AnixartClient`] в
//! методах `episode_types` / `episode_sources` / `episodes` / `episode_target`, поэтому настольный клиент,
//! мобильные приложения (через FFI) и загрузчик получают новые источники без изменений в интерфейсе.
//!
//! Идентификаторы синтетические и не пересекаются с Anixart:
//! * внешняя озвучка — `1_000_000_000 + hash(ключ) % 1_000_000_000`;
//! * источник — `100_000_000 + id_озвучки * 10 + индекс_провайдера` (см. [`index`]).
//!
//! Сбои внешних сервисов никогда не ломают официальный список: недоступный провайдер просто не даёт серий.
//! Отключить подмешивание можно переменной `ANILOT_EXTERNAL_SOURCES=0` или [`set_enabled`].

use crate::anixart::{Dubber, Release};
use crate::http::{Http, BROWSER_USER_AGENT};
use crate::providers::{self, ext_direct_url, num, Pairs};
use crate::titlematch::{choose_shikimori_candidate, normalize, ShikiCandidate};
use crate::{Error, Result};
use regex::Regex;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

macro_rules! rx {
    ($pattern:expr) => {{
        static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new($pattern).unwrap());
        &*RE
    }};
}

pub const SOURCE_BASE: i64 = 100_000_000;
pub const SOURCE_STRIDE: i64 = 10;
pub const EXTERNAL_DUBBER_BASE: i64 = 1_000_000_000;
/// Начало диапазона идентификаторов торрент-источников; выше любого `SOURCE_BASE + озвучка * 10 + 9`.
pub const TORRENT_SOURCE_BASE: i64 = 30_000_000_000;

/// Индексы провайдеров внутри идентификатора источника (совпадают с AnixApp; 1 зарезервирован под Alloha).
pub mod index {
    pub const AKSOR: i64 = 0;
    pub const CVH: i64 = 2;
    pub const ANIMELIB: i64 = 4;
    pub const ANIMEVOST: i64 = 5;
    pub const SAMEBAND: i64 = 6;
    // Торрент-источники. Индексы 0–9 заняты схемой `SOURCE_BASE + озвучка * 10 + индекс`, поэтому эти идут
    // в отдельном диапазоне (см. [`super::source_id`]) и не сдвигают уже сохранённые идентификаторы.
    pub const TORRENT_ANILIBRIA: i64 = 10;
    pub const TORRENT_RUTOR: i64 = 11;
    pub const TORRENT_NYAA: i64 = 12;
    pub const TORRENT_PROWLARR: i64 = 13;
    pub const TORRENT_RUTRACKER: i64 = 14;
    pub const TORRENT_KINOZAL: i64 = 15;
}

const YUMMY_PROVIDERS: [(&str, i64, &str); 2] =
    [("Aksor", index::AKSOR, "player.aksor.tv"), ("CVH", index::CVH, "ru.yummyani.me")];

const DISCOVERY_DEADLINE: Duration = Duration::from_secs(14);
/// Крайний срок YummyAnime внутри общего ожидания: CVH и Aksor отдаём то, что успело загрузиться.
const YUMMY_DEADLINE: Duration = Duration::from_secs(12);
const CACHE_TTL: Duration = Duration::from_secs(10 * 60);
const CACHE_TTL_EMPTY: Duration = Duration::from_secs(60);
const ANIMELIB_EAGER_LIMIT: usize = 24;
const ANIMELIB_BATCH: usize = 6;

// ───────────────────────── Включение ─────────────────────────

static ENABLED: AtomicBool = AtomicBool::new(true);

pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed) && std::env::var("ANILOT_EXTERNAL_SOURCES").map_or(true, |v| v.trim() != "0")
}

// ───────────────────────── Идентификаторы ─────────────────────────

pub fn is_external_source(source_id: i64) -> bool {
    source_id >= SOURCE_BASE + SOURCE_STRIDE
}

pub fn source_id(dubber_id: i64, provider_index: i64) -> i64 {
    if provider_index >= SOURCE_STRIDE {
        return TORRENT_SOURCE_BASE + dubber_id * SOURCE_STRIDE + (provider_index - SOURCE_STRIDE);
    }
    SOURCE_BASE + dubber_id * SOURCE_STRIDE + provider_index
}

// ───────────────────────── Ключ озвучки ─────────────────────────

/// Имя команды без префикса «Озвучка:».
pub fn translation_name(value: &str) -> String {
    rx!(r"(?i)^озвучка(?:\s*[:|–-]\s*|\s+)").replace(value.trim(), "").trim().to_string()
}

/// Нормализованный ключ озвучки: `voice:<команда>` или `sub:<команда>`. Пустая строка — имя не разобрать.
pub fn translation_key(value: &str, subtitles: bool) -> String {
    let raw = translation_name(value);
    let sub = subtitles
        || rx!(r"(?i)^(?:субтитры?|subs?)\b|^субтитр|[|.(]\s*(?:субтитры?|subtitles?|subs?)\s*\)?$").is_match(&raw);
    let s = rx!(r"(?i)^(?:субтитры?|subs?)\s*[:|–-]?\s*").replace(&raw, "").into_owned();
    let s = rx!(r"(?i)[|.]\s*(?:субтитры?|subtitles?|subs?)\s*$").replace(&s, "").into_owned();
    let s = rx!(r"(?i)\s*\((?:субтитры?|subtitles?|subs?|anilibria|aniliberty)\)\s*$").replace(&s, "").into_owned();
    let s = rx!(r"(?i)^то\s+").replace(&s, "").into_owned();
    let s = rx!(r"(?i)\.tv$").replace(&s, "").into_owned();
    let norm = normalize(s.trim());
    if norm.is_empty() {
        return String::new();
    }
    let label = match norm.as_str() {
        "anilibria" | "anilibriatv" | "anilibertyanilibria" | "aniliberty" => "aniliberty",
        "studioband" | "sameband" => "sameband",
        other => other,
    };
    format!("{}:{label}", if sub { "sub" } else { "voice" })
}

// ───────────────────────── Модель ─────────────────────────

#[derive(Clone, Debug, Default)]
pub struct Query {
    pub title_ru: String,
    pub title_orig: String,
    pub year: i32,
    /// Число серий релиза (максимум из всего и вышедших); `0` — неизвестно.
    pub episodes: i32,
}

impl Query {
    pub fn from_release(r: &Release) -> Self {
        Self {
            title_ru: r.title_ru.trim().to_string(),
            title_orig: r.title_original.trim().to_string(),
            year: r.year.trim().parse().unwrap_or(0),
            episodes: r.episodes_total.max(r.episodes_released).max(0),
        }
    }

    /// Основное название: оригинальное, иначе русское.
    pub fn title(&self) -> &str {
        if self.title_orig.is_empty() {
            &self.title_ru
        } else {
            &self.title_orig
        }
    }

    pub(crate) fn unique_titles(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for t in [&self.title_ru, &self.title_orig] {
            if !t.is_empty() && !out.contains(t) {
                out.push(t.clone());
            }
        }
        out
    }

    fn matches_title(&self, candidate: &str) -> bool {
        let c = normalize(candidate);
        !c.is_empty() && [&self.title_ru, &self.title_orig].iter().any(|t| !t.is_empty() && normalize(t) == c)
    }
}

#[derive(Clone, Debug, Default)]
pub struct ExtEpisode {
    pub position: i32,
    pub name: String,
    /// Ссылка, которую понимает [`crate::sources::resolve`].
    pub url: String,
}

#[derive(Clone, Debug)]
pub struct ExtSource {
    /// Индекс провайдера (см. [`index`]).
    pub index: i64,
    /// Название источника в списке («AnimeLib», «CVH (YummyAnime)»…).
    pub name: String,
    /// Название озвучки как у провайдера.
    pub dub_name: String,
    pub dub_key: String,
    pub is_sub: bool,
    pub episodes: Vec<ExtEpisode>,
}

#[derive(Clone, Debug, Default)]
pub struct Catalog {
    pub sources: Vec<ExtSource>,
}

impl Catalog {
    pub fn is_empty(&self) -> bool {
        self.sources.is_empty()
    }

    /// Добавляет источник; одинаковые (провайдер, озвучка) объединяются, позиции не дублируются.
    pub fn add(&mut self, src: ExtSource) {
        if src.dub_key.is_empty() || src.episodes.is_empty() {
            return;
        }
        match self.sources.iter_mut().find(|s| s.index == src.index && s.dub_key == src.dub_key) {
            Some(existing) => {
                for e in src.episodes {
                    if !existing.episodes.iter().any(|x| x.position == e.position) {
                        existing.episodes.push(e);
                    }
                }
                existing.episodes.sort_by_key(|e| e.position);
            }
            None => {
                let mut src = src;
                src.episodes.sort_by_key(|e| e.position);
                src.episodes.dedup_by_key(|e| e.position);
                self.sources.push(src);
            }
        }
    }
}

// ───────────────────────── Раскладка по озвучкам ─────────────────────────

#[derive(Clone, Debug)]
pub struct LaidSource {
    pub dubber_id: i64,
    pub source_id: i64,
    pub src: ExtSource,
}

#[derive(Clone, Debug, Default)]
pub struct Layout {
    /// Озвучки, которых нет в Anixart.
    pub extra_dubbers: Vec<Dubber>,
    pub sources: Vec<LaidSource>,
}

impl Layout {
    pub fn sources_of(&self, dubber_id: i64) -> impl Iterator<Item = &LaidSource> {
        self.sources.iter().filter(move |s| s.dubber_id == dubber_id)
    }

    pub fn source(&self, source_id: i64) -> Option<&LaidSource> {
        self.sources.iter().find(|s| s.source_id == source_id)
    }
}

fn fnv1a(key: &str) -> u32 {
    key.chars().fold(2166136261u32, |h, c| (h ^ c as u32).wrapping_mul(16777619))
}

/// `official` — озвучки Anixart: `(id, название, субтитры)`.
pub fn build_layout(official: &[(i64, String, bool)], catalog: &Catalog) -> Layout {
    let mut known: HashMap<String, i64> = HashMap::new();
    for (id, name, sub) in official {
        let key = translation_key(name, *sub);
        if !key.is_empty() {
            known.entry(key).or_insert(*id);
        }
    }
    // Озвучки, которых нет в Anixart: ключ → (название, субтитры, число серий).
    let mut extra: BTreeMap<String, (String, bool, i32)> = BTreeMap::new();
    for s in &catalog.sources {
        if known.contains_key(&s.dub_key) {
            continue;
        }
        let e = extra.entry(s.dub_key.clone()).or_insert_with(|| (s.dub_name.clone(), s.is_sub, 0));
        e.2 = e.2.max(s.episodes.len() as i32);
    }
    let mut used: HashSet<i64> = official.iter().map(|o| o.0).collect();
    let mut layout = Layout::default();
    let mut assigned: HashMap<String, i64> = HashMap::new();
    for (key, (name, is_sub, count)) in extra {
        let mut id = EXTERNAL_DUBBER_BASE + (fnv1a(&key) as i64) % 1_000_000_000;
        while used.contains(&id) {
            id += 1;
        }
        used.insert(id);
        assigned.insert(key, id);
        layout.extra_dubbers.push(Dubber { id, name, is_sub, episodes_count: count, ..Default::default() });
    }
    for s in &catalog.sources {
        let dubber_id = known.get(&s.dub_key).or_else(|| assigned.get(&s.dub_key)).copied();
        if let Some(dubber_id) = dubber_id {
            layout.sources.push(LaidSource { dubber_id, source_id: source_id(dubber_id, s.index), src: s.clone() });
        }
    }
    layout
}

// ───────────────────────── Кэш ─────────────────────────

struct Entry {
    expires: Instant,
    catalog: Arc<Catalog>,
    layout: Option<Arc<Layout>>,
}

static CACHE: LazyLock<Mutex<HashMap<i64, Entry>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

fn with_cache<T>(f: impl FnOnce(&mut HashMap<i64, Entry>) -> T) -> T {
    let mut guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    f(&mut guard)
}

pub fn cached_catalog(release_id: i64) -> Option<Arc<Catalog>> {
    with_cache(|c| c.get(&release_id).filter(|e| e.expires > Instant::now()).map(|e| e.catalog.clone()))
}

pub fn store_catalog(release_id: i64, catalog: Arc<Catalog>) {
    with_cache(|c| {
        if c.len() >= 32 {
            if let Some(oldest) = c.iter().min_by_key(|(_, e)| e.expires).map(|(k, _)| *k) {
                c.remove(&oldest);
            }
        }
        let ttl = if catalog.is_empty() { CACHE_TTL_EMPTY } else { CACHE_TTL };
        c.insert(release_id, Entry { expires: Instant::now() + ttl, catalog, layout: None });
    });
}

pub fn cached_layout(release_id: i64) -> Option<Arc<Layout>> {
    with_cache(|c| c.get(&release_id).filter(|e| e.expires > Instant::now()).and_then(|e| e.layout.clone()))
}

pub fn store_layout(release_id: i64, layout: Arc<Layout>) {
    with_cache(|c| {
        if let Some(e) = c.get_mut(&release_id) {
            e.layout = Some(layout);
        }
    });
}

/// Сбрасывает каталоги всех релизов (например, после смены адресов торрент-источников).
pub fn forget_all() {
    with_cache(|c| c.clear());
}

pub fn forget(release_id: i64) {
    with_cache(|c| {
        c.remove(&release_id);
    });
}

// ───────────────────────── Поиск у провайдеров ─────────────────────────

type Job = fn(&Http, &Query) -> Vec<ExtSource>;

/// Опрашивает всех провайдеров параллельно; ждёт не дольше [`DISCOVERY_DEADLINE`].
pub fn discover(query: &Query) -> Catalog {
    let mut catalog = Catalog::default();
    if query.title().is_empty() {
        return catalog;
    }
    let jobs: [Job; 5] = [animelib, animevost, sameband, yummy, torrents];
    let http = Http::with_timeouts(4, 7);
    let (tx, rx) = mpsc::channel::<(usize, Vec<ExtSource>)>();
    for (i, job) in jobs.into_iter().enumerate() {
        let (http, query, tx) = (http.clone(), query.clone(), tx.clone());
        std::thread::spawn(move || {
            let _ = tx.send((i, job(&http, &query)));
        });
    }
    drop(tx);
    let deadline = Instant::now() + DISCOVERY_DEADLINE;
    let mut results = Vec::new();
    while let Ok(r) = rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        results.push(r);
    }
    results.sort_by_key(|r| r.0);
    for (_, sources) in results {
        for s in sources {
            catalog.add(s);
        }
    }
    catalog
}

/// Торрент-источники: AniLibria, Rutor, Nyaa, Prowlarr (RuTracker, Kinozal). Свои сроки ожидания и настройки.
fn torrents(_http: &Http, q: &Query) -> Vec<ExtSource> {
    crate::torrent::discover(q)
}

// ───────────────────────── Общие помощники ─────────────────────────

fn ua() -> Pairs {
    vec![("User-Agent".into(), BROWSER_USER_AGENT.into())]
}

fn refs(p: &Pairs) -> Vec<(&str, &str)> {
    p.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect()
}

fn fetch_json(http: &Http, url: &str, headers: &Pairs) -> Result<Value> {
    let resp = http.get(url, &refs(headers))?;
    if !resp.ok() {
        return Err(Error::Status(resp.status));
    }
    resp.json()
}

fn fetch_text(http: &Http, url: &str) -> Result<String> {
    let resp = http.get(url, &refs(&ua()))?;
    if !resp.ok() {
        return Err(Error::Status(resp.status));
    }
    Ok(resp.text())
}

fn enc(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

/// Номер серии из названия «5 серия» / «Episode 5» / «5»; иначе порядковый номер.
pub fn episode_position(name: &str, index: usize) -> i32 {
    rx!(r"(?i)(?:^|\s)(\d+)\s*(?:серия|episode|$)")
        .captures(name.trim())
        .and_then(|c| c[1].parse().ok())
        .unwrap_or(index as i32 + 1)
}

/// `https`-ссылка без логина и порта; при `host` — только этого хоста.
fn secure_url(value: &str, host: Option<&str>) -> Option<String> {
    let v = value.trim();
    let v = if let Some(rest) = v.strip_prefix("//") { format!("https://{rest}") } else { v.to_string() };
    let u = url::Url::parse(&v).ok()?;
    let ok = u.scheme() == "https"
        && u.username().is_empty()
        && u.password().is_none()
        && u.port().is_none()
        && host.map_or(true, |h| u.host_str() == Some(h));
    ok.then(|| u.to_string())
}

fn strip_tags(s: &str) -> String {
    rx!(r"<[^>]*>").replace_all(s, "").into_owned()
}

// ───────────────────────── AnimeVost ─────────────────────────

fn animevost(http: &Http, q: &Query) -> Vec<ExtSource> {
    animevost_inner(http, q).unwrap_or_default()
}

fn animevost_inner(http: &Http, q: &Query) -> Result<Vec<ExtSource>> {
    let origin = "https://api.animevost.org";
    let mut id = None;
    for name in q.unique_titles() {
        let resp = http.post_form(&format!("{origin}/v1/search"), &[("name", &name)], &refs(&ua()))?;
        if !resp.ok() {
            continue;
        }
        if let Some(found) = animevost_match(&resp.json()?, q) {
            id = Some(found);
            break;
        }
    }
    let Some(id) = id else { return Ok(Vec::new()) };
    let resp = http.post_form(&format!("{origin}/v1/playlist"), &[("id", &id)], &refs(&ua()))?;
    if !resp.ok() {
        return Err(Error::Status(resp.status));
    }
    let episodes = animevost_episodes(&resp.json()?);
    Ok(vec![ExtSource {
        index: index::ANIMEVOST,
        name: "AnimeVost".into(),
        dub_name: "AnimeVost".into(),
        dub_key: translation_key("AnimeVost", false),
        is_sub: false,
        episodes,
    }])
}

/// Единственный результат поиска, название и год которого совпали.
pub fn animevost_match(search: &Value, q: &Query) -> Option<String> {
    let items = search.get("data")?.as_array()?;
    let matches: Vec<&Value> = items
        .iter()
        .filter(|item| {
            let title = item.get("title").and_then(Value::as_str).unwrap_or_default();
            let title_ok = title.split(" / ").any(|t| {
                let t = rx!(r"(?:\s*\[\s*\d+(?:\s*[-–]\s*\d+|\s+из\s+\d+\+?)*\s*\]\s*)+$").replace(t, "");
                q.matches_title(&t)
            });
            let year = item.get("year").and_then(num).unwrap_or(0);
            title_ok && (q.year == 0 || year == 0 || year == q.year as i64)
        })
        .collect();
    if matches.len() != 1 {
        return None;
    }
    let id = matches[0].get("id")?;
    let id = id.as_str().map(str::to_string).or_else(|| id.as_i64().map(|n| n.to_string()))?;
    id.chars().all(|c| c.is_ascii_digit()).then_some(id)
}

fn animevost_media_url(value: &str) -> Option<String> {
    let v = value.trim().replacen("http://video.animetop.info/", "https://video.animetop.info/", 1);
    let u = secure_url(&v, None)?;
    let host = url::Url::parse(&u).ok()?.host_str()?.to_string();
    (host == "video.animetop.info" || host == "animevost.org" || host.ends_with(".animevost.org")).then_some(u)
}

pub fn animevost_episodes(rows: &Value) -> Vec<ExtEpisode> {
    let mut out = Vec::new();
    for (i, row) in rows.as_array().into_iter().flatten().enumerate() {
        let name = row.get("name").and_then(Value::as_str).unwrap_or_default();
        let get = |k: &str| row.get(k).and_then(Value::as_str).and_then(animevost_media_url);
        let mut q: Vec<(String, String)> = Vec::new();
        if let Some(hd) = get("hd") {
            q.push(("720".into(), hd));
        }
        if let Some(std) = get("std") {
            q.push(("480".into(), std));
        }
        if q.is_empty() {
            continue;
        }
        let position = episode_position(name, i);
        out.push(ExtEpisode { position, name: format!("Серия {position}"), url: ext_direct_url(&q, None) });
    }
    out
}

// ───────────────────────── SameBand ─────────────────────────

const SAMEBAND_ORIGIN: &str = "https://sameband.studio";

fn sameband(http: &Http, q: &Query) -> Vec<ExtSource> {
    sameband_inner(http, q).unwrap_or_default()
}

fn sameband_url(value: &str, base: &str) -> Option<String> {
    let u = url::Url::parse(base).ok()?.join(value).ok()?;
    let host = u.host_str()?;
    (host == "sameband.studio" || host == "sb.sameband.studio").then(|| secure_url(u.as_str(), None)).flatten()
}

/// Слова названия в нижнем регистре, отсортированные: порядок слов у каталога может отличаться.
pub fn sameband_title_key(value: &str) -> String {
    let mut words: Vec<String> = rx!(r"[\p{L}\p{N}]+").find_iter(&value.to_lowercase()).map(|m| m.as_str().to_string()).collect();
    words.sort();
    words.join(" ")
}

/// Страница тайтла из выдачи поиска: подходит ровно одна карточка.
pub fn sameband_find_page(html: &str, q: &Query) -> Option<String> {
    let mut links: Vec<String> = Vec::new();
    for card in rx!(r#"<(?:article|div)\b[^>]*class=["'][^"']*\bcol-auto\b[^"']*["']"#).split(html).skip(1) {
        let title = rx!(r#"<[^>]*class=["'][^"']*\bposter\b[^"']*["'][^>]*\btitle=["']([^"']+)"#)
            .captures(card)
            .map(|c| c[1].to_string());
        let link = rx!(r#"<a\b[^>]*\bhref=["']([^"']*/anime/[^"']+\.html)["']"#).captures(card).map(|c| c[1].to_string());
        if let (Some(title), Some(link)) = (title, link) {
            let key = sameband_title_key(&title);
            let hit = q.unique_titles().iter().any(|n| sameband_title_key(n) == key);
            if hit && !links.contains(&link) {
                links.push(link);
            }
        }
    }
    if links.len() != 1 {
        return None;
    }
    sameband_url(&links[0], SAMEBAND_ORIGIN)
}

pub fn sameband_player_url(page_html: &str, page: &str) -> Option<String> {
    let src = rx!(r#"<iframe\b[^>]*\bsrc=["']([^"']*/(?:pl/a|v/play)/[^"']+)["']"#).captures(page_html)?[1].to_string();
    sameband_url(&src, page)
}

pub fn sameband_playlist_url(player_html: &str, player: &str) -> Option<String> {
    let src = rx!(r#"\bfile\s*:\s*["']([^"']*/v/list/[^"']+)["']"#).captures(player_html)?[1].to_string();
    sameband_url(&src, player)
}

pub fn sameband_episodes(rows: &Value, playlist: &str) -> Vec<ExtEpisode> {
    let mut out = Vec::new();
    for (i, row) in rows.as_array().into_iter().flatten().enumerate() {
        let title = strip_tags(row.get("title").and_then(Value::as_str).unwrap_or_default());
        let file = row.get("file").and_then(Value::as_str).unwrap_or_default();
        let mut q: Vec<(String, String)> = Vec::new();
        for item in file.split(',') {
            if let Some(c) = rx!(r"(?i)^\[(\d+)p\](/v/[^,]+\.m3u8)$").captures(item.trim()) {
                if let Some(u) = sameband_url(&c[2], playlist) {
                    q.push((c[1].to_string(), u));
                }
            }
        }
        if q.is_empty() {
            continue;
        }
        let position = episode_position(&title, i);
        out.push(ExtEpisode {
            position,
            name: format!("Серия {position}"),
            url: ext_direct_url(&q, Some("https://sameband.studio/")),
        });
    }
    out
}

fn sameband_inner(http: &Http, q: &Query) -> Result<Vec<ExtSource>> {
    if q.title_ru.is_empty() {
        return Ok(Vec::new());
    }
    let resp = http.post_form(
        &format!("{SAMEBAND_ORIGIN}/index.php?do=search"),
        &[
            ("do", "search"),
            ("subaction", "search"),
            ("search_start", "0"),
            ("full_search", "0"),
            ("result_from", "1"),
            ("story", &q.title_ru),
        ],
        &refs(&ua()),
    )?;
    if !resp.ok() {
        return Err(Error::Status(resp.status));
    }
    let Some(page) = sameband_find_page(&resp.text(), q) else { return Ok(Vec::new()) };
    let page_html = fetch_text(http, &page)?;
    let Some(player) = sameband_player_url(&page_html, &page) else { return Ok(Vec::new()) };
    let player_html = fetch_text(http, &player)?;
    let Some(playlist) = sameband_playlist_url(&player_html, &player) else { return Ok(Vec::new()) };
    let rows = fetch_json(http, &playlist, &ua())?;
    Ok(vec![ExtSource {
        index: index::SAMEBAND,
        name: "SameBand".into(),
        dub_name: "Studio Band".into(),
        dub_key: translation_key("Studio Band", false),
        is_sub: false,
        episodes: sameband_episodes(&rows, &playlist),
    }])
}

// ───────────────────────── YummyAnime (CVH, Aksor) ─────────────────────────

fn yummy(http: &Http, q: &Query) -> Vec<ExtSource> {
    yummy_inner(http, q).unwrap_or_default()
}

/// Shikimori ID по названию: нужен, чтобы YummyAnime не подсунул другой сезон.
fn shikimori_id(http: &Http, q: &Query) -> Option<i64> {
    for base in ["https://shikimori.io", "https://shikimori.one"] {
        let mut reachable = false;
        for title in q.unique_titles() {
            let url = format!("{base}/api/animes?limit=10&search={}", enc(&title));
            let Ok(v) = fetch_json(http, &url, &ua()) else { continue };
            reachable = true;
            let candidates = shiki_candidates(&v);
            if let Some(id) = choose_shikimori_candidate(&candidates, &title, q.year, 0) {
                return Some(id);
            }
        }
        if reachable {
            break;
        }
    }
    None
}

pub fn shiki_candidates(v: &Value) -> Vec<ShikiCandidate> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| {
            Some(ShikiCandidate {
                id: a.get("id").and_then(num)?,
                names: ["name", "russian"].iter().filter_map(|k| a.get(*k).and_then(Value::as_str)).map(str::to_string).collect(),
                year: a.get("aired_on").and_then(Value::as_str).and_then(|d| d.get(..4)).and_then(|y| y.parse().ok()).unwrap_or(0),
                episodes: a.get("episodes").and_then(num).unwrap_or(0) as i32,
            })
        })
        .collect()
}

pub fn yummy_find(search: &Value, shikimori_id: i64) -> Option<i64> {
    search
        .get("response")?
        .as_array()?
        .iter()
        .find(|i| i.pointer("/remote_ids/shikimori_id").and_then(num) == Some(shikimori_id))
        .and_then(|i| i.get("anime_id").and_then(num))
        .filter(|id| *id > 0)
}

pub fn yummy_sources(videos: &Value) -> Vec<ExtSource> {
    let mut catalog = Catalog::default();
    for v in videos.get("response").and_then(Value::as_array).into_iter().flatten() {
        let player = v.pointer("/data/player").and_then(Value::as_str).unwrap_or_default();
        let player = normalize(rx!(r"(?i)^плеер\s+").replace(player.trim(), "").as_ref());
        let Some((label, idx, host)) = YUMMY_PROVIDERS.iter().find(|(name, _, _)| normalize(name) == player) else { continue };
        let Some(url) = v.get("iframe_url").and_then(Value::as_str).and_then(|u| secure_url(u, Some(host))) else { continue };
        let Some(position) = v.get("number").and_then(num).filter(|n| *n >= 0 && *n <= i32::MAX as i64) else { continue };
        let dubbing = v.pointer("/data/dubbing").and_then(Value::as_str).unwrap_or_default();
        let key = translation_key(dubbing, false);
        catalog.add(ExtSource {
            index: *idx,
            name: format!("{label} (YummyAnime)"),
            dub_name: translation_name(dubbing),
            is_sub: key.starts_with("sub:"),
            dub_key: key,
            episodes: vec![ExtEpisode { position: position as i32, name: format!("Серия {position}"), url }],
        });
    }
    catalog.sources
}

/// Плейлист CDNVideoHub: `anime_id` в нём — это Shikimori ID. Отдаёт только то, что нужно CVH (около 20 КБ),
/// без списка видео YummyAnime (на длинных тайтлах он весит больше мегабайта).
const CVH_PLAYLIST_API: &str = "https://plapi.cdnvideohub.com/api/v1/player/sv/playlist";

/// Серии CVH прямо из плейлиста CDNVideoHub: по озвучкам (`voiceStudio`) и номерам серий.
/// Ссылка имеет тот же вид, что у iframe YummyAnime, поэтому её понимает [`crate::providers`].
pub fn cvh_sources(playlist: &Value, anime_id: i64) -> Vec<ExtSource> {
    let mut catalog = Catalog::default();
    for item in playlist.get("items").and_then(Value::as_array).into_iter().flatten() {
        if item.get("vkId").map_or(true, Value::is_null) {
            continue;
        }
        let Some(episode) = item.get("episode").and_then(num).filter(|n| *n >= 0 && *n <= i32::MAX as i64) else { continue };
        let voice = item.get("voiceStudio").and_then(Value::as_str).unwrap_or_default().trim();
        if voice.is_empty() {
            continue;
        }
        let subtitles = item.get("voiceType").and_then(Value::as_str).is_some_and(|t| t.to_lowercase().contains("субтитр"));
        let key = translation_key(voice, subtitles);
        let mut url = format!(
            "https://ru.yummyani.me/iframeCVH.html?dubbing_code={}&anime_id={anime_id}&episode={episode}",
            enc(voice)
        );
        if let Some(season) = item.get("season").and_then(num) {
            url.push_str(&format!("&season={season}"));
        }
        catalog.add(ExtSource {
            index: index::CVH,
            name: "CVH (YummyAnime)".into(),
            dub_name: translation_name(voice),
            is_sub: key.starts_with("sub:"),
            dub_key: key,
            episodes: vec![ExtEpisode { position: episode as i32, name: format!("Серия {episode}"), url }],
        });
    }
    catalog.sources
}

/// Запасной поиск, когда Shikimori недоступен: единственное совпадение названия (и года) в поиске YummyAnime.
/// Возвращает `(anime_id YummyAnime, Shikimori ID)`.
pub fn yummy_find_by_title(search: &Value, q: &Query) -> Option<(i64, i64)> {
    let mut hits = search
        .get("response")?
        .as_array()?
        .iter()
        .filter(|i| {
            i.get("title").and_then(Value::as_str).is_some_and(|t| q.matches_title(t))
                && (q.year <= 0 || i.get("year").and_then(num).map_or(true, |y| y == q.year as i64))
        })
        .filter_map(|i| Some((i.get("anime_id").and_then(num)?, i.pointer("/remote_ids/shikimori_id").and_then(num)?)))
        .filter(|(yani, shiki)| *yani > 0 && *shiki > 0);
    let first = hits.next()?;
    hits.next().is_none().then_some(first)
}

fn yummy_inner(_http: &Http, q: &Query) -> Result<Vec<ExtSource>> {
    let started = Instant::now();
    // Общий агент (7 с на запрос) для YummyAnime мал: список видео тянет больше мегабайта, а на мобильной сети
    // он обрывался, и CVH с Aksor молча пропадали. Поиск идёт коротким агентом, списки — длинным.
    let search_http = Http::with_timeouts(4, 10);
    let title = if q.title_ru.is_empty() { q.title().to_string() } else { q.title_ru.clone() };
    let search_url = format!("https://api.yani.tv/search?limit=20&offset=0&q={}", enc(&title));

    // Shikimori и поиск YummyAnime независимы — идём параллельно.
    let (shiki, search) = std::thread::scope(|s| {
        let shiki = s.spawn(|| shikimori_id(&search_http, q));
        let search = s.spawn(|| fetch_json(&search_http, &search_url, &ua()).ok());
        (shiki.join().ok().flatten(), search.join().ok().flatten())
    });
    let (yani_id, shiki_id) = match (shiki, &search) {
        (Some(id), Some(s)) => (yummy_find(s, id), Some(id)),
        (Some(id), None) => (None, Some(id)),
        (None, Some(s)) => match yummy_find_by_title(s, q) {
            Some((yani, shiki)) => (Some(yani), Some(shiki)),
            None => (None, None),
        },
        (None, None) => (None, None),
    };
    if yani_id.is_none() && shiki_id.is_none() {
        return Ok(Vec::new());
    }

    // CVH — из маленького плейлиста CDNVideoHub, Aksor и запасной CVH — из большого списка YummyAnime.
    // Запросы идут отдельными потоками: медленный список не должен задерживать CVH.
    let long_http = Http::with_timeouts(6, 25);
    let (tx, rx) = mpsc::channel::<(bool, Vec<ExtSource>)>();
    let mut pending = 0;
    if let Some(id) = shiki_id {
        pending += 1;
        let (http, tx) = (long_http.clone(), tx.clone());
        std::thread::spawn(move || {
            let origin = "https://ru.yummyani.me";
            let headers: Pairs = vec![
                ("User-Agent".into(), BROWSER_USER_AGENT.into()),
                ("Origin".into(), origin.into()),
                ("Referer".into(), format!("{origin}/")),
            ];
            let url = format!("{CVH_PLAYLIST_API}?pub=1&aggr=mali&id={id}");
            let sources = fetch_json(&http, &url, &headers).map(|v| cvh_sources(&v, id)).unwrap_or_default();
            let _ = tx.send((true, sources));
        });
    }
    if let Some(id) = yani_id {
        pending += 1;
        let (http, tx) = (long_http.clone(), tx.clone());
        std::thread::spawn(move || {
            let sources = fetch_json(&http, &format!("https://api.yani.tv/anime/{id}/videos"), &ua())
                .map(|v| yummy_sources(&v))
                .unwrap_or_default();
            let _ = tx.send((false, sources));
        });
    }
    drop(tx);

    let deadline = started + YUMMY_DEADLINE;
    let (mut cvh, mut yani) = (Vec::new(), Vec::new());
    while pending > 0 {
        match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok((true, s)) => cvh = s,
            Ok((false, s)) => yani = s,
            Err(_) => break,
        }
        pending -= 1;
        // CVH уже есть, а список YummyAnime ещё грузится — Aksor подождёт не дольше крайнего срока.
    }
    if !cvh.is_empty() {
        yani.retain(|s| s.index != index::CVH);
    }
    cvh.extend(yani);
    Ok(cvh)
}

// ───────────────────────── AnimeLib ─────────────────────────

fn animelib(http: &Http, q: &Query) -> Vec<ExtSource> {
    animelib_inner(http, q).unwrap_or_default()
}

fn animelib_json(http: &Http, path: &str, params: &[(&str, &str)]) -> Result<Value> {
    let headers = providers::animelib_headers();
    let query: String = params.iter().map(|(k, v)| format!("{}={}", enc(k), enc(v))).collect::<Vec<_>>().join("&");
    let mut last = Error::msg("AnimeLib недоступна");
    for origin in providers::ANIMELIB_API {
        let url = if query.is_empty() { format!("{origin}{path}") } else { format!("{origin}{path}?{query}") };
        match fetch_json(http, &url, &headers) {
            Ok(v) => return Ok(v),
            Err(Error::Status(404)) => return Err(Error::Status(404)),
            Err(Error::Status(429)) => return Err(Error::Status(429)),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// Короткий запрос для поиска: часть до «:» / «|» / «(», либо первые слова длинного названия.
fn short_title_query(value: &str) -> String {
    let clean = value.trim();
    if clean.is_empty() {
        return String::new();
    }
    let before = clean.split([':', '|', '(']).next().unwrap_or("").trim();
    if before.chars().count() >= 4 && before.len() < clean.len() {
        return before.to_string();
    }
    let words: Vec<&str> = clean.split_whitespace().collect();
    if words.len() > 5 {
        words[..4].join(" ")
    } else {
        String::new()
    }
}

/// Лучший кандидат поиска AnimeLib по названию и году (спин-оффы штрафуются).
pub fn animelib_best<'a>(items: &'a [Value], q: &Query) -> Option<&'a Value> {
    let target_orig = normalize(&q.title_orig);
    let target_ru = normalize(&q.title_ru);
    let spinoff = rx!(r"(?i)(?:mini\s*anime|мини[- ]?аниме|\bova\b|\bona\b|special|спешл|recap|рекап)");
    let target_is_spinoff = spinoff.is_match(&format!("{} {}", q.title_orig, q.title_ru));
    let mut best: Option<&Value> = None;
    let mut best_score = 0;
    for item in items {
        let mut raw: Vec<String> = ["rus_name", "name", "eng_name"]
            .iter()
            .filter_map(|k| item.get(*k).and_then(Value::as_str))
            .map(str::to_string)
            .collect();
        raw.extend(item.get("otherNames").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string));
        let names: Vec<String> = raw.iter().map(|n| normalize(n)).filter(|n| !n.is_empty()).collect();
        let mut score = 0;
        for cn in &names {
            let exact = (!target_orig.is_empty() && *cn == target_orig) || (!target_ru.is_empty() && *cn == target_ru);
            let loose = |t: &String| t.chars().count() >= 4 && (cn.contains(t.as_str()) || (cn.chars().count() >= 3 && t.contains(cn.as_str())));
            if exact {
                score = score.max(100);
            } else if loose(&target_orig) || loose(&target_ru) {
                score = score.max(60);
            }
        }
        if score == 0 {
            continue;
        }
        if !target_is_spinoff && spinoff.is_match(&raw.join(" ")) {
            score -= 50;
        }
        let date = item
            .get("releaseDateString")
            .or_else(|| item.get("releaseDate"))
            .map(|d| d.as_str().map(str::to_string).unwrap_or_else(|| d.to_string()))
            .unwrap_or_default();
        if q.year > 0 && date.contains(&q.year.to_string()) {
            score += 20;
        }
        if score > best_score {
            best_score = score;
            best = Some(item);
        }
    }
    best
}

#[derive(Clone, Debug)]
pub struct AlEpisode {
    pub id: i64,
    pub position: i32,
}

pub fn animelib_episode_list(list: &Value) -> Vec<AlEpisode> {
    let mut out: Vec<AlEpisode> = list
        .get("data")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|e| {
            let id = e.get("id").and_then(num)?;
            let position = e.get("number").or_else(|| e.get("item_number")).and_then(num)?;
            (0..=i32::MAX as i64).contains(&position).then_some(AlEpisode { id, position: position as i32 })
        })
        .collect();
    out.sort_by_key(|e| e.position);
    out
}

/// Выборка серий для разведки команд, когда серий много: начало, середина, конец.
fn animelib_sample(n: usize) -> Vec<usize> {
    if n <= ANIMELIB_EAGER_LIMIT {
        return (0..n).collect();
    }
    let mut idx: Vec<usize> = (0..6).collect();
    let mid = n / 2;
    idx.extend(mid - 1..=mid + 1);
    idx.extend(n - 3..n);
    idx.sort_unstable();
    idx.dedup();
    idx
}

struct TeamInfo {
    id: Option<i64>,
    name: String,
    is_sub: bool,
    key: String,
}

fn animelib_team(player: &Value) -> TeamInfo {
    let raw = player.pointer("/team/name").and_then(Value::as_str).unwrap_or_default().trim().to_string();
    let label = player.pointer("/translation_type/label").and_then(Value::as_str).unwrap_or_default();
    let is_sub = rx!(r"(?i)субтитр|subtitles?").is_match(label)
        || rx!(r"(?i)[|.(]\s*(?:субтитры?|subtitles?|subs?)\s*\)?$").is_match(&raw);
    let cleaned = rx!(r"(?i)[|.]\s*(?:субтитры?|subtitles?|subs?)\s*$").replace(&raw, "").into_owned();
    let cleaned = rx!(r"(?i)\s*\((?:субтитры?|subtitles?|subs?)\)\s*$").replace(&cleaned, "").into_owned();
    let name = translation_name(cleaned.trim());
    TeamInfo {
        id: player.pointer("/team/id").and_then(num),
        key: translation_key(&raw, is_sub),
        name: if name.is_empty() { raw } else { name },
        is_sub,
    }
}

/// Команды и их серии. `details`: id серии → плееры с прямыми файлами; `partial` — подробности получены не для всех
/// серий, и тогда команда считается присутствующей во всех остальных.
pub fn animelib_assemble(episodes: &[AlEpisode], details: &HashMap<i64, Vec<Value>>, partial: bool) -> Vec<ExtSource> {
    let mut catalog = Catalog::default();
    let mut teams: BTreeMap<String, (String, bool, Option<i64>)> = BTreeMap::new();
    for players in details.values() {
        for p in players {
            let t = animelib_team(p);
            if !t.key.is_empty() {
                teams.entry(t.key).or_insert((t.name, t.is_sub, t.id));
            }
        }
    }
    for (key, (name, is_sub, team_id)) in teams {
        let mut list = Vec::new();
        for ep in episodes {
            let present = match details.get(&ep.id) {
                Some(players) => players.iter().any(|p| animelib_team(p).key == key),
                None => partial,
            };
            if !present {
                continue;
            }
            let team_q = team_id.map(|t| format!("?team_id={t}")).unwrap_or_default();
            list.push(ExtEpisode {
                position: ep.position,
                name: format!("Серия {}", ep.position),
                url: format!("{}/api/episodes/{}{team_q}", providers::ANIMELIB_API[0], ep.id),
            });
        }
        catalog.add(ExtSource { index: index::ANIMELIB, name: "AnimeLib".into(), dub_name: name, dub_key: key, is_sub, episodes: list });
    }
    catalog.sources
}

fn animelib_inner(http: &Http, q: &Query) -> Result<Vec<ExtSource>> {
    let mut queries: Vec<String> = Vec::new();
    for t in [&q.title_orig, &q.title_ru] {
        let s = short_title_query(t);
        let s = if s.is_empty() { t.clone() } else { s };
        if !s.is_empty() && !queries.contains(&s) {
            queries.push(s);
        }
    }
    let mut candidates: Vec<Value> = Vec::new();
    let mut reached = false;
    for query in &queries {
        let params = [
            ("site_id[]", "5"),
            ("fields[]", "rate"),
            ("fields[]", "rate_avg"),
            ("fields[]", "userBookmark"),
            ("q", query.as_str()),
            ("page", "1"),
        ];
        if let Ok(v) = animelib_json(http, "/api/anime", &params) {
            reached = true;
            for item in v.get("data").and_then(Value::as_array).into_iter().flatten() {
                let id = item.get("id").and_then(num);
                if id.is_some() && !candidates.iter().any(|c| c.get("id").and_then(num) == id) {
                    candidates.push(item.clone());
                }
            }
        }
    }
    if !reached {
        return Err(Error::msg("AnimeLib: поиск не удался"));
    }
    let Some(anime_id) = animelib_best(&candidates, q).and_then(|a| a.get("id").and_then(num)) else {
        return Ok(Vec::new());
    };
    let list = animelib_json(http, "/api/episodes", &[("anime_id", &anime_id.to_string())])?;
    let episodes = animelib_episode_list(&list);
    if episodes.is_empty() {
        return Ok(Vec::new());
    }
    let sample = animelib_sample(episodes.len());
    let partial = sample.len() < episodes.len();
    let chosen: Vec<&AlEpisode> = sample.iter().map(|i| &episodes[*i]).collect();
    let mut details: HashMap<i64, Vec<Value>> = HashMap::new();
    for batch in chosen.chunks(ANIMELIB_BATCH) {
        let results: Vec<(i64, Option<Vec<Value>>)> = std::thread::scope(|s| {
            let handles: Vec<_> = batch
                .iter()
                .map(|ep| {
                    let id = ep.id;
                    s.spawn(move || {
                        let players = animelib_json(http, &format!("/api/episodes/{id}"), &[]).ok().map(|v| {
                            v.pointer("/data/players")
                                .and_then(Value::as_array)
                                .into_iter()
                                .flatten()
                                .filter(|p| p.pointer("/video/quality").and_then(Value::as_array).is_some_and(|q| !q.is_empty()))
                                .cloned()
                                .collect::<Vec<_>>()
                        });
                        (id, players)
                    })
                })
                .collect();
            handles.into_iter().filter_map(|h| h.join().ok()).collect()
        });
        for (id, players) in results {
            if let Some(players) = players.filter(|p| !p.is_empty()) {
                details.insert(id, players);
            }
        }
    }
    Ok(animelib_assemble(&episodes, &details, partial))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn q(ru: &str, orig: &str, year: i32) -> Query {
        Query { title_ru: ru.into(), title_orig: orig.into(), year, ..Default::default() }
    }

    #[test]
    fn translation_keys_are_normalized() {
        assert_eq!(translation_key("AniLibria.TV", false), "voice:aniliberty");
        assert_eq!(translation_key("Озвучка: AniLiberty", false), "voice:aniliberty");
        assert_eq!(translation_key("Studio Band", false), "voice:sameband");
        assert_eq!(translation_key("SameBand", false), "voice:sameband");
        assert_eq!(translation_key("Субтитры: Crunchyroll", false), "sub:crunchyroll");
        assert_eq!(translation_key("Dream Cast | Субтитры", false), "sub:dreamcast");
        assert_eq!(translation_key("AniDub", true), "sub:anidub");
        assert_eq!(translation_key("   ", false), "");
    }

    #[test]
    fn episode_positions() {
        assert_eq!(episode_position("5 серия", 0), 5);
        assert_eq!(episode_position("Episode 12", 0), 12);
        assert_eq!(episode_position("07", 3), 7);
        assert_eq!(episode_position("Фильм", 3), 4);
    }

    #[test]
    fn animevost_search_requires_single_match() {
        let search = json!({"data": [
            {"id": 11, "title": "Провожающая в последний путь Фрирен / Sousou no Frieren [1-28 из 28]", "year": "2023"},
            {"id": 12, "title": "Другое аниме / Other", "year": "2020"}
        ]});
        assert_eq!(animevost_match(&search, &q("Провожающая в последний путь Фрирен", "Sousou no Frieren", 2023)).as_deref(), Some("11"));
        assert_eq!(animevost_match(&search, &q("Провожающая в последний путь Фрирен", "", 2019)), None);
        let dup = json!({"data": [{"id": 1, "title": "A / B", "year": 2020}, {"id": 2, "title": "A / B", "year": 2020}]});
        assert_eq!(animevost_match(&dup, &q("A", "B", 2020)), None);
    }

    #[test]
    fn animevost_episodes_use_https_and_both_qualities() {
        let rows = json!([
            {"name": "1 серия", "std": "http://video.animetop.info/a/480.mp4", "hd": "http://video.animetop.info/a/720.mp4"},
            {"name": "2 серия", "std": "https://evil.example/x.mp4", "hd": ""},
            {"name": "3 серия", "std": "http://video.animetop.info/b/480.mp4"}
        ]);
        let eps = animevost_episodes(&rows);
        assert_eq!(eps.iter().map(|e| e.position).collect::<Vec<_>>(), vec![1, 3]);
        assert!(eps[0].url.starts_with("anilot-ext://direct/?q720=https%3A%2F%2Fvideo.animetop.info"));
        assert!(eps[0].url.contains("q480="));
        assert!(!eps[1].url.contains("q720"));
    }

    #[test]
    fn sameband_page_player_and_playlist() {
        let html = r#"
          <article class="shortstory col-4 col-auto">
            <div class="poster" title="Фрирен: провожающая в последний путь">
              <a class="image" href="https://sameband.studio/anime/37-friren.html"></a>
              <a class="info mt-2" href="https://sameband.studio/anime/37-friren.html"><div class="name-ru">x</div></a>
            </div>
          </article>
          <article class="shortstory col-4 col-auto">
            <div class="poster" title="Фрирен, провожающая в последний путь 2">
              <a class="image" href="/anime/104-friren-2.html"></a>
            </div>
          </article>"#;
        // порядок слов в названии не важен: каталог SameBand пишет «Фрирен провожающая…»
        let query = q("Провожающая в последний путь Фрирен", "", 0);
        assert_eq!(sameband_find_page(html, &query).as_deref(), Some("https://sameband.studio/anime/37-friren.html"));
        // но состав слов должен совпадать полностью
        assert!(sameband_find_page(html, &q("Фрирен", "", 0)).is_none());
        let query = q("Фрирен: провожающая в последний путь", "", 0);
        assert_eq!(sameband_find_page(html, &query).as_deref(), Some("https://sameband.studio/anime/37-friren.html"));

        let page_html = r#"<iframe width="1" src="/pl/a/123"></iframe>"#;
        let player = sameband_player_url(page_html, "https://sameband.studio/anime/37-friren.html").unwrap();
        assert_eq!(player, "https://sameband.studio/pl/a/123");
        assert!(sameband_player_url(r#"<iframe src="https://evil.example/pl/a/1"></iframe>"#, "https://sameband.studio/x").is_none());
        let player_html = r#"new Playerjs({file:"/v/list/123.txt"})"#;
        let playlist = sameband_playlist_url(player_html, &player).unwrap();
        assert_eq!(playlist, "https://sameband.studio/v/list/123.txt");

        let rows = json!([{"title": "<b>1 серия</b>", "file": "[720p]/v/a/720.m3u8,[480p]/v/a/480.m3u8"}, {"title": "2", "file": "bad"}]);
        let eps = sameband_episodes(&rows, &playlist);
        assert_eq!(eps.len(), 1);
        assert_eq!(eps[0].position, 1);
        assert!(eps[0].url.contains("q720=") && eps[0].url.contains("ref="));
    }

    #[test]
    fn yummy_groups_by_provider_and_dub() {
        let videos = json!({"response": [
            {"iframe_url": "//player.aksor.tv/video/abc123", "number": "1", "data": {"player": "Плеер Aksor", "dubbing": "AniLibria"}},
            {"iframe_url": "https://player.aksor.tv/video/def456", "number": 2, "data": {"player": "Aksor", "dubbing": "AniLibria"}},
            {"iframe_url": "https://ru.yummyani.me/?anime_id=5&episode=1&dubbing_code=Dream+Cast", "number": 1, "data": {"player": "CVH", "dubbing": "Dream Cast"}},
            {"iframe_url": "https://alloha.yani.tv/x", "number": 1, "data": {"player": "Alloha", "dubbing": "AniLibria"}},
            {"iframe_url": "https://evil.example/x", "number": 1, "data": {"player": "CVH", "dubbing": "AniLibria"}}
        ]});
        let src = yummy_sources(&videos);
        assert_eq!(src.len(), 2);
        let aksor = src.iter().find(|s| s.index == index::AKSOR).unwrap();
        assert_eq!(aksor.episodes.len(), 2);
        assert_eq!(aksor.dub_key, "voice:aniliberty");
        assert_eq!(aksor.name, "Aksor (YummyAnime)");
        assert!(src.iter().any(|s| s.index == index::CVH && s.dub_key == "voice:dreamcast"));
    }

    #[test]
    fn cvh_sources_come_straight_from_playlist() {
        let playlist = json!({"items": [
            {"vkId": "11", "voiceStudio": "AniLibria", "voiceType": "Неизвестный", "season": 1, "episode": 1},
            {"vkId": "12", "voiceStudio": "AniLibria", "voiceType": "Неизвестный", "season": 1, "episode": 2},
            {"vkId": "13", "voiceStudio": "Dream Cast", "voiceType": "Многоголосый", "season": 1, "episode": 1},
            {"vkId": null, "voiceStudio": "Dream Cast", "season": 1, "episode": 2},
            {"vkId": "14", "voiceType": "Субтитры", "season": 1, "episode": 1}
        ]});
        let src = cvh_sources(&playlist, 52991);
        assert_eq!(src.len(), 2);
        let libria = src.iter().find(|s| s.dub_key == "voice:aniliberty").unwrap();
        assert_eq!(libria.index, index::CVH);
        assert_eq!(libria.episodes.len(), 2);
        assert_eq!(
            libria.episodes[0].url,
            "https://ru.yummyani.me/iframeCVH.html?dubbing_code=AniLibria&anime_id=52991&episode=1&season=1"
        );
        let dream = src.iter().find(|s| s.dub_key == "voice:dreamcast").unwrap();
        assert_eq!(dream.episodes.len(), 1);
        assert!(dream.episodes[0].url.contains("dubbing_code=Dream+Cast"));
    }

    #[test]
    fn yummy_title_fallback_requires_single_match() {
        let search = json!({"response": [
            {"anime_id": "1", "title": "Фрирен", "year": "2023", "remote_ids": {"shikimori_id": 10}},
            {"anime_id": "2", "title": "Фрирен 2", "year": "2026", "remote_ids": {"shikimori_id": 20}}
        ]});
        let q = Query { title_ru: "Фрирен".into(), title_orig: String::new(), year: 2023, ..Default::default() };
        assert_eq!(yummy_find_by_title(&search, &q), Some((1, 10)));
        let wrong_year = Query { year: 2020, ..q.clone() };
        assert_eq!(yummy_find_by_title(&search, &wrong_year), None);
    }

    #[test]
    fn yummy_finds_anime_by_shikimori_id() {
        let search = json!({"response": [
            {"anime_id": 1, "remote_ids": {"shikimori_id": 10}},
            {"anime_id": 2, "remote_ids": {"shikimori_id": "20"}}
        ]});
        assert_eq!(yummy_find(&search, 20), Some(2));
        assert_eq!(yummy_find(&search, 30), None);
    }

    #[test]
    fn shikimori_candidates_parse() {
        let v = json!([{"id": 52991, "name": "Sousou no Frieren", "russian": "Фрирен", "aired_on": "2023-09-29", "episodes": 28}]);
        let c = shiki_candidates(&v);
        assert_eq!(choose_shikimori_candidate(&c, "Sousou no Frieren", 2023, 0), Some(52991));
        assert_eq!(c[0].year, 2023);
    }

    #[test]
    fn animelib_scoring_prefers_exact_and_penalizes_spinoffs() {
        let items = vec![
            json!({"id": 1, "name": "Sousou no Frieren: Mini Anime", "rus_name": "Фрирен: мини-аниме", "releaseDateString": "2023"}),
            json!({"id": 2, "name": "Sousou no Frieren", "rus_name": "Провожающая в последний путь Фрирен", "releaseDateString": "2023 г."}),
            json!({"id": 3, "name": "Totally different"}),
        ];
        let best = animelib_best(&items, &q("Провожающая в последний путь Фрирен", "Sousou no Frieren", 2023)).unwrap();
        assert_eq!(best["id"], 2);
        assert!(animelib_best(&items, &q("Нет такого", "Nothing", 0)).is_none());
    }

    #[test]
    fn animelib_episode_list_and_sample() {
        let list = json!({"data": [{"id": 5, "number": "2"}, {"id": 4, "number": "1"}, {"id": 6, "item_number": 3}, {"id": 7, "number": "1.5"}]});
        let eps = animelib_episode_list(&list);
        assert_eq!(eps.iter().map(|e| e.position).collect::<Vec<_>>(), vec![1, 2, 3]);
        assert_eq!(animelib_sample(10), (0..10).collect::<Vec<_>>());
        let s = animelib_sample(100);
        assert!(s.len() <= 12 && s.contains(&0) && s.contains(&99) && s.contains(&50));
    }

    #[test]
    fn animelib_assembles_teams_per_episode() {
        let eps = vec![AlEpisode { id: 10, position: 1 }, AlEpisode { id: 11, position: 2 }, AlEpisode { id: 12, position: 3 }];
        let a = json!({"team": {"id": 7, "name": "AniLibria"}, "translation_type": {"label": "Озвучка"}, "video": {"quality": [{"quality": 720, "href": "/x"}]}});
        let b = json!({"team": {"id": 9, "name": "Crunchy | Субтитры"}, "translation_type": {"label": "Субтитры"}, "video": {"quality": [{"quality": 720, "href": "/y"}]}});
        let mut details = HashMap::new();
        details.insert(10, vec![a.clone(), b]);
        details.insert(11, vec![a]);
        let src = animelib_assemble(&eps, &details, false);
        assert_eq!(src.len(), 2);
        let ani = src.iter().find(|s| s.dub_key == "voice:aniliberty").unwrap();
        assert_eq!(ani.episodes.len(), 2);
        assert!(ani.episodes[0].url.ends_with("/api/episodes/10?team_id=7"));
        let sub = src.iter().find(|s| s.is_sub).unwrap();
        assert_eq!(sub.dub_name, "Crunchy");
        assert_eq!(sub.episodes.len(), 1);
        // при выборочной разведке команда считается присутствующей и в неизученных сериях
        let partial = animelib_assemble(&eps, &details, true);
        assert_eq!(partial.iter().find(|s| s.dub_key == "voice:aniliberty").unwrap().episodes.len(), 3);
    }

    fn ep(p: i32) -> ExtEpisode {
        ExtEpisode { position: p, name: format!("Серия {p}"), url: format!("u{p}") }
    }

    #[test]
    fn layout_merges_known_dubs_and_creates_new_ones() {
        let official = vec![(100, "AniLibria".to_string(), false), (101, "Dream Cast".to_string(), false)];
        let mut cat = Catalog::default();
        cat.add(ExtSource { index: index::ANIMELIB, name: "AnimeLib".into(), dub_name: "AniLibria".into(), dub_key: translation_key("AniLibria", false), is_sub: false, episodes: vec![ep(1), ep(2)] });
        cat.add(ExtSource { index: index::ANIMEVOST, name: "AnimeVost".into(), dub_name: "AnimeVost".into(), dub_key: translation_key("AnimeVost", false), is_sub: false, episodes: vec![ep(1)] });
        // дубль (тот же провайдер и озвучка) объединяется
        cat.add(ExtSource { index: index::ANIMELIB, name: "AnimeLib".into(), dub_name: "AniLibria".into(), dub_key: translation_key("AniLibria", false), is_sub: false, episodes: vec![ep(2), ep(3)] });
        assert_eq!(cat.sources.len(), 2);
        assert_eq!(cat.sources[0].episodes.len(), 3);

        let layout = build_layout(&official, &cat);
        assert_eq!(layout.extra_dubbers.len(), 1);
        let extra = &layout.extra_dubbers[0];
        assert_eq!(extra.name, "AnimeVost");
        assert!(extra.id >= EXTERNAL_DUBBER_BASE && extra.id < 2 * EXTERNAL_DUBBER_BASE);

        let lib = layout.sources.iter().find(|s| s.src.index == index::ANIMELIB).unwrap();
        assert_eq!(lib.dubber_id, 100);
        assert_eq!(lib.source_id, SOURCE_BASE + 100 * SOURCE_STRIDE + index::ANIMELIB);
        assert!(is_external_source(lib.source_id));
        assert_eq!(layout.source(lib.source_id).unwrap().dubber_id, 100);
        assert_eq!(layout.sources_of(extra.id).count(), 1);
        // ids стабильны между пересчётами
        assert_eq!(build_layout(&official, &cat).extra_dubbers[0].id, extra.id);
        assert!(!is_external_source(12345));
    }

    #[test]
    fn disabling_works() {
        set_enabled(false);
        assert!(!enabled());
        set_enabled(true);
    }

    /// Живой запрос ко всем провайдерам: `cargo test -p anilot-core --lib live_discover -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn live_discover() {
        let query = q("Провожающая в последний путь Фрирен", "Sousou no Frieren", 2023);
        let catalog = discover(&query);
        for s in &catalog.sources {
            println!("[{}] {} / {} — {} серий, первая: {:?}", s.index, s.name, s.dub_name, s.episodes.len(), s.episodes.first().map(|e| &e.url));
        }
        let http = Http::with_timeouts(5, 20);
        for s in &catalog.sources {
            if let Some(e) = s.episodes.first() {
                match crate::sources::resolve(&http, &e.url) {
                    Ok(m) => println!("  OK  {} → {:?}", s.name, m.variants.iter().map(|v| v.label.clone()).collect::<Vec<_>>()),
                    Err(err) => println!("  ERR {} → {err}", s.name),
                }
            }
        }
    }

    #[test]
    #[ignore]
    fn live_sameband() {
        let http = Http::with_timeouts(5, 20);
        let query = q("Провожающая в последний путь Фрирен", "Sousou no Frieren", 2023);
        let r = sameband_inner(&http, &query);
        match r {
            Ok(v) => println!("sameband: {} sources, {:?}", v.len(), v.first().map(|s| (s.episodes.len(), s.episodes.first().map(|e| e.url.clone())))),
            Err(e) => println!("sameband error: {e}"),
        }
    }
}
