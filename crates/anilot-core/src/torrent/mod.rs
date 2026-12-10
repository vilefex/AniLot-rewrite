//! Торрент-источники: поиск раздач на AniLibria, Rutor, Nyaa, через Prowlarr (RuTracker, Kinozal и
//! другие индексаторы) и воспроизведение через TorrServer.
//!
//! Как это встроено в приложение:
//! * [`discover`] вызывается из [`crate::external::discover`] рядом с AnimeLib / AnimeVost / SameBand /
//!   YummyAnime. Находки превращаются в обычные «внешние источники»: к озвучке Anixart с совпавшим
//!   ключом добавляется источник «Rutor», «Nyaa» и т. д., иначе появляется отдельная озвучка. Поэтому
//!   настольный клиент, Android, iOS и загрузчик получают торренты без изменений интерфейса;
//! * у каждой серии ссылка вида `anilot-ext://torrent/?ep=5&c=<магнит>&s=1&h=1080&t=<название>…`.
//!   В ссылку кладутся до трёх лучших раздач, поэтому, если первая «мёртвая», воспроизведение
//!   переходит к следующей;
//! * [`resolve`] (вызывается из [`crate::sources::resolve`]) добавляет раздачу в TorrServer, находит
//!   файл серии и возвращает прямую ссылку на поток.
//!
//! Выбор раздачи — по максимальному качеству: сначала разрешение, затем битрейт (размер на серию),
//! затем источник (Remux > BD > WEB-DL > WEBRip > TV) и только потом число раздающих; раздачи
//! ниже порога раздающих отбрасываются.

pub mod parse;
pub mod torrserver;
pub mod trackers;

use crate::external::{self, index, ExtEpisode, ExtSource, Query};
use crate::http::Http;
use crate::sources::{ResolvedMedia, StreamVariant};
use crate::subtitles::SubtitleTrack;
use crate::titlematch::normalize;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc;
use std::sync::{LazyLock, RwLock};
use std::time::{Duration, Instant};

/// Префикс внутренней ссылки на серию из торрента.
pub const SCHEME: &str = "anilot-ext://torrent/";

/// Сколько секунд общий поиск ждёт трекеры: медленный трекер не должен задерживать список озвучек.
const SEARCH_DEADLINE: Duration = Duration::from_secs(10);
/// Сколько лучших озвучек оставлять у одного трекера (Nyaa — десятки релиз-групп).
const GROUPS_PER_TRACKER: usize = 8;
/// Сколько запасных раздач хранится в ссылке серии.
const FALLBACKS: usize = 3;

pub use torrserver::shutdown;

// ───────────────────────── Источники ─────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Tracker {
    AniLibria,
    Rutor,
    Nyaa,
    Prowlarr,
    RuTracker,
    Kinozal,
}

impl Tracker {
    pub const ALL: [Tracker; 6] =
        [Tracker::AniLibria, Tracker::Rutor, Tracker::Nyaa, Tracker::Prowlarr, Tracker::RuTracker, Tracker::Kinozal];

    pub fn name(self) -> &'static str {
        match self {
            Tracker::AniLibria => "AniLibria (торрент)",
            Tracker::Rutor => "Rutor",
            Tracker::Nyaa => "Nyaa",
            Tracker::Prowlarr => "Prowlarr",
            Tracker::RuTracker => "RuTracker",
            Tracker::Kinozal => "Kinozal",
        }
    }

    /// Индекс провайдера внутри идентификатора источника (см. [`external::index`]).
    pub fn index(self) -> i64 {
        match self {
            Tracker::AniLibria => index::TORRENT_ANILIBRIA,
            Tracker::Rutor => index::TORRENT_RUTOR,
            Tracker::Nyaa => index::TORRENT_NYAA,
            Tracker::Prowlarr => index::TORRENT_PROWLARR,
            Tracker::RuTracker => index::TORRENT_RUTRACKER,
            Tracker::Kinozal => index::TORRENT_KINOZAL,
        }
    }
}

/// Найденная раздача.
#[derive(Clone, Debug)]
pub struct Hit {
    pub tracker: Tracker,
    /// Название индексатора (для Prowlarr — конкретный трекер).
    pub indexer: String,
    pub title: String,
    /// Магнет-ссылка или адрес `.torrent`.
    pub link: String,
    pub size: u64,
    pub seeders: u32,
    /// Релиз уже подтверждён API источника (AniLibria): название и год не перепроверяются.
    pub trusted: bool,
}

// ───────────────────────── Настройки ─────────────────────────

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TorrentSettings {
    /// Искать раздачи и показывать их среди источников. Переменная `ANILOT_TORRENTS=0` отключает.
    pub enabled: bool,
    pub anilibria: bool,
    pub rutor: bool,
    pub nyaa: bool,
    /// Прочие индексаторы Prowlarr (кроме RuTracker и Kinozal, у них свои переключатели).
    pub prowlarr: bool,
    pub rutracker: bool,
    pub kinozal: bool,
    /// Адрес TorrServer. Пусто — собственный на `127.0.0.1:8090`.
    pub torrserver_url: String,
    /// Скачать и запустить TorrServer самим, если он не отвечает на локальном адресе.
    pub torrserver_manage: bool,
    /// Применять к уже запущенному серверу настройки «максимальный битрейт» (кэш, упреждающее чтение).
    pub torrserver_tune: bool,
    pub prowlarr_url: String,
    pub prowlarr_key: String,
    /// Минимум раздающих у раздачи.
    pub min_seeders: u32,
    /// Пропускать раздачи с личным ключом трекера (passkey) — они портят рейтинг на закрытых трекерах.
    pub skip_passkey: bool,
}

impl Default for TorrentSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            anilibria: true,
            rutor: true,
            nyaa: true,
            prowlarr: true,
            rutracker: true,
            kinozal: true,
            torrserver_url: String::new(),
            torrserver_manage: true,
            torrserver_tune: false,
            prowlarr_url: String::new(),
            prowlarr_key: String::new(),
            min_seeders: 1,
            skip_passkey: true,
        }
    }
}

impl TorrentSettings {
    pub fn tracker_enabled(&self, t: Tracker) -> bool {
        self.enabled
            && match t {
                Tracker::AniLibria => self.anilibria,
                Tracker::Rutor => self.rutor,
                Tracker::Nyaa => self.nyaa,
                Tracker::Prowlarr => self.prowlarr,
                Tracker::RuTracker => self.rutracker,
                Tracker::Kinozal => self.kinozal,
            }
    }

    pub fn prowlarr_ready(&self) -> bool {
        !self.prowlarr_url.trim().is_empty() && !self.prowlarr_key.trim().is_empty()
    }
}

static CONFIG: LazyLock<RwLock<TorrentSettings>> = LazyLock::new(|| RwLock::new(TorrentSettings::default()));

/// Применяет настройки (вызывается при загрузке и сохранении [`crate::settings::Settings`]).
pub fn apply(settings: &TorrentSettings) {
    *CONFIG.write().unwrap_or_else(|e| e.into_inner()) = settings.clone();
}

/// Действующие настройки с учётом переменных окружения:
/// `ANILOT_TORRENTS=0`, `ANILOT_TORRSERVER_URL`, `ANILOT_PROWLARR_URL`, `ANILOT_PROWLARR_KEY`.
pub fn config() -> TorrentSettings {
    let mut c = CONFIG.read().unwrap_or_else(|e| e.into_inner()).clone();
    let env = |k: &str| std::env::var(k).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    if env("ANILOT_TORRENTS").is_some_and(|v| v == "0") {
        c.enabled = false;
    }
    if let Some(v) = env("ANILOT_TORRSERVER_URL") {
        c.torrserver_url = v;
    }
    if let Some(v) = env("ANILOT_PROWLARR_URL") {
        c.prowlarr_url = v;
    }
    if let Some(v) = env("ANILOT_PROWLARR_KEY") {
        c.prowlarr_key = v;
    }
    c
}

/// Каталог данных приложения (для собственного TorrServer).
pub fn set_data_dir(dir: &std::path::Path) {
    torrserver::set_data_dir(dir);
}

// ───────────────────────── Выбор раздач ─────────────────────────

/// Ключ ранжирования: сравнивается по полям сверху вниз.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Score {
    pub height: u32,
    /// Битрейт в корзинах по 250 кбит/с (оценка: размер раздачи / число серий / 24 минуты).
    pub bitrate: u32,
    pub source: parse::Source,
    pub seeders: u32,
}

pub fn score(hit: &Hit, info: &parse::Info, episodes: i32) -> Score {
    let per_episode = hit.size / episodes.max(1) as u64;
    let kbps = per_episode.saturating_mul(8) / 1_440_000;
    Score { height: info.height, bitrate: (kbps / 250).min(400) as u32, source: info.source, seeders: hit.seeders }
}

#[derive(Clone, Debug)]
struct Cand {
    hit: Hit,
    info: parse::Info,
    start: i32,
    end: i32,
    score: Score,
}

#[derive(Clone, Debug)]
struct Voice {
    name: String,
    sub: bool,
}

fn voices_for(hit: &Hit) -> Vec<Voice> {
    match hit.tracker {
        Tracker::AniLibria => vec![Voice { name: "AniLibria".into(), sub: false }],
        Tracker::Nyaa => vec![Voice { name: parse::release_group(&hit.title).unwrap_or_else(|| "Nyaa".into()), sub: true }],
        _ => {
            let teams = parse::voices_from_title(&hit.title);
            if teams.is_empty() {
                vec![Voice { name: "Торрент".into(), sub: false }]
            } else {
                teams.into_iter().map(|name| Voice { name, sub: false }).collect()
            }
        }
    }
}

/// Названия для поиска: оригинальное и русское, без номера сезона и знаков препинания.
pub fn search_terms(q: &Query) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in [&q.title_orig, &q.title_ru] {
        let c = parse::clean_query_title(t);
        if c.chars().count() >= 2 && !out.contains(&c) {
            out.push(c);
        }
    }
    out
}

fn accept(hit: &Hit, info: &parse::Info, titles: &[String], year: i32, cfg: &TorrentSettings) -> bool {
    if hit.link.is_empty() || parse::is_noise(&hit.title) || hit.seeders < cfg.min_seeders {
        return false;
    }
    if cfg.skip_passkey && parse::has_passkey(&hit.link) {
        return false;
    }
    if hit.trusted {
        return true;
    }
    let norm = normalize(&hit.title);
    if !titles.iter().any(|t| norm.contains(t.as_str())) {
        return false;
    }
    match info.years {
        Some((lo, hi)) if year > 0 => (lo..=hi).contains(&year),
        _ => true,
    }
}

fn episode_url(episode: i32, cands: &[&Cand]) -> String {
    let mut ser = url::form_urlencoded::Serializer::new(String::new());
    ser.append_pair("ep", &episode.to_string());
    for c in cands {
        ser.append_pair("c", &c.hit.link);
        ser.append_pair("s", &c.start.to_string());
        ser.append_pair("h", &c.info.height.to_string());
        ser.append_pair("t", &c.hit.title);
    }
    format!("{SCHEME}?{}", ser.finish())
}

/// Находки → внешние источники: по одному на пару «трекер + озвучка».
pub fn build_sources(q: &Query, cfg: &TorrentSettings, hits: Vec<Hit>) -> Vec<ExtSource> {
    let titles: Vec<String> = search_terms(q).iter().map(|t| normalize(t)).filter(|t| t.chars().count() >= 3).collect();
    let cap = q.episodes.max(0);
    let mut seen_links = BTreeSet::new();
    let mut cands: Vec<Cand> = Vec::new();
    for hit in hits {
        if !cfg.tracker_enabled(hit.tracker) || !seen_links.insert(hit.link.clone()) {
            continue;
        }
        let info = parse::parse_title(&hit.title);
        if !accept(&hit, &info, &titles, q.year, cfg) {
            continue;
        }
        let (start, mut end) = info.range.unwrap_or((1, if cap > 0 { cap } else { 1 }));
        if cap > 0 {
            end = end.min(cap);
        }
        if end < start || start < 0 {
            continue;
        }
        let episodes = end - start + 1;
        let score = score(&hit, &info, episodes);
        cands.push(Cand { hit, info, start, end, score });
    }

    // (трекер, ключ озвучки) → озвучка и индексы раздач
    struct Group {
        voice: Voice,
        members: Vec<usize>,
    }
    let mut groups: BTreeMap<(Tracker, String), Group> = BTreeMap::new();
    for (i, c) in cands.iter().enumerate() {
        for voice in voices_for(&c.hit) {
            let key = external::translation_key(&voice.name, voice.sub);
            if key.is_empty() {
                continue;
            }
            groups.entry((c.hit.tracker, key)).or_insert_with(|| Group { voice, members: Vec::new() }).members.push(i);
        }
    }

    // У каждого трекера оставляем лучшие озвучки.
    let best = |g: &Group| g.members.iter().map(|&i| cands[i].score).max();
    let mut per_tracker: BTreeMap<Tracker, Vec<(Score, (Tracker, String))>> = BTreeMap::new();
    for (key, g) in &groups {
        if let Some(s) = best(g) {
            per_tracker.entry(key.0).or_default().push((s, key.clone()));
        }
    }
    let mut keep: BTreeSet<(Tracker, String)> = BTreeSet::new();
    for (_, mut list) in per_tracker {
        list.sort_by(|a, b| b.0.cmp(&a.0));
        keep.extend(list.into_iter().take(GROUPS_PER_TRACKER).map(|(_, k)| k));
    }

    let mut out = Vec::new();
    for (key, g) in groups {
        if !keep.contains(&key) {
            continue;
        }
        let mut positions: BTreeSet<i32> = BTreeSet::new();
        for &i in &g.members {
            positions.extend(cands[i].start..=cands[i].end);
        }
        let mut episodes = Vec::new();
        for pos in positions {
            let mut covering: Vec<&Cand> =
                g.members.iter().map(|&i| &cands[i]).filter(|c| c.start <= pos && pos <= c.end).collect();
            covering.sort_by(|a, b| b.score.cmp(&a.score));
            covering.dedup_by(|a, b| a.hit.link == b.hit.link);
            covering.truncate(FALLBACKS);
            if covering.is_empty() {
                continue;
            }
            episodes.push(ExtEpisode { position: pos, name: format!("{pos} серия"), url: episode_url(pos, &covering) });
        }
        if episodes.is_empty() {
            continue;
        }
        out.push(ExtSource {
            index: key.0.index(),
            name: key.0.name().into(),
            dub_name: g.voice.name.clone(),
            dub_key: key.1,
            is_sub: g.voice.sub,
            episodes,
        });
    }
    out
}

/// Поиск по всем включённым трекерам (параллельно, с общим сроком ожидания).
pub fn discover(q: &Query) -> Vec<ExtSource> {
    let cfg = config();
    if !cfg.enabled {
        return Vec::new();
    }
    let terms = search_terms(q);
    if terms.is_empty() {
        return Vec::new();
    }
    let http = Http::with_timeouts(4, 9);
    let (tx, rx) = mpsc::channel::<Vec<Hit>>();
    let mut jobs = 0usize;
    let mut spawn = |job: Box<dyn FnOnce() -> Vec<Hit> + Send>| {
        let tx = tx.clone();
        jobs += 1;
        std::thread::spawn(move || {
            let _ = tx.send(job());
        });
    };
    if cfg.anilibria {
        let (http, terms, year) = (http.clone(), terms.clone(), q.year);
        spawn(Box::new(move || trackers::anilibria(&http, &terms, year)));
    }
    if cfg.rutor {
        let (http, terms) = (http.clone(), terms.clone());
        spawn(Box::new(move || trackers::rutor(&http, &terms)));
    }
    if cfg.nyaa {
        let (http, terms) = (http.clone(), terms.clone());
        spawn(Box::new(move || trackers::nyaa(&http, &terms)));
    }
    if (cfg.prowlarr || cfg.rutracker || cfg.kinozal) && cfg.prowlarr_ready() {
        let (http, terms, cfg) = (http.clone(), terms.clone(), cfg.clone());
        spawn(Box::new(move || trackers::prowlarr(&http, &cfg, &terms)));
    }
    drop(tx);
    let deadline = Instant::now() + SEARCH_DEADLINE;
    let mut hits = Vec::new();
    for _ in 0..jobs {
        match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(h) => hits.extend(h),
            Err(_) => break,
        }
    }
    build_sources(q, &cfg, hits)
}

// ───────────────────────── Воспроизведение ─────────────────────────

#[derive(Clone, Debug, Default, PartialEq)]
struct Target {
    link: String,
    start: i32,
    height: u32,
    title: String,
}

/// Разбор ссылки серии; возвращает номер серии и раздачи по убыванию предпочтения.
fn parse_target(url: &str) -> Result<(i32, Vec<Target>)> {
    let parsed = url::Url::parse(url).map_err(|e| Error::msg(e.to_string()))?;
    let mut episode = 1;
    let mut targets: Vec<Target> = Vec::new();
    for (k, v) in parsed.query_pairs() {
        match (k.as_ref(), targets.last_mut()) {
            ("ep", _) => episode = v.parse().unwrap_or(1),
            ("c", _) => targets.push(Target { link: v.into_owned(), start: 1, ..Default::default() }),
            ("s", Some(t)) => t.start = v.parse().unwrap_or(1),
            ("h", Some(t)) => t.height = v.parse().unwrap_or(0),
            ("t", Some(t)) => t.title = v.into_owned(),
            _ => {}
        }
    }
    if targets.is_empty() {
        return Err(Error::msg("в ссылке на торрент нет раздач"));
    }
    Ok((episode, targets))
}

/// Читает первые килобайты потока: убеждаемся, что раздача действительно отдаёт данные.
fn probe(http: &Http, url: &str) -> Result<()> {
    use std::io::Read;
    let (status, _, mut reader) = http.open_stream(url, &[("Range", "bytes=0-4095")])?;
    if status != 200 && status != 206 {
        return Err(Error::Status(status));
    }
    let mut buf = [0u8; 4096];
    match reader.read(&mut buf) {
        Ok(n) if n > 0 => Ok(()),
        _ => Err(Error::msg("поток пуст (нет раздающих)")),
    }
}

fn open_target(http: &Http, server: &torrserver::Server, t: &Target, episode: i32) -> Result<ResolvedMedia> {
    let (hash, mut files) = server.add(http, &t.link, &t.title)?;
    if files.is_empty() {
        files = server.wait_files(http, &hash)?;
    }
    let file = torrserver::pick_file(&files, episode, t.start)
        .ok_or_else(|| Error::msg(format!("в раздаче нет файла серии {episode}")))?;
    let url = server.stream_url(&hash, file);
    probe(http, &url)?;
    let height = Some(parse::height_of(file.name())).filter(|h| *h > 0).unwrap_or(t.height);
    let mut media = ResolvedMedia { provider: "TorrServer".into(), ..Default::default() };
    media.variants.push(StreamVariant { label: if height > 0 { height.to_string() } else { "auto".into() }, url });
    for sub in torrserver::pick_subtitles(&files, episode) {
        media.subtitles.push(SubtitleTrack { label: sub.name().to_string(), url: server.stream_url(&hash, sub) });
    }
    Ok(media)
}

/// Разрешает ссылку `anilot-ext://torrent/…` в прямой поток TorrServer.
pub fn resolve(_http: &Http, url: &str) -> Result<ResolvedMedia> {
    let cfg = config();
    if !cfg.enabled {
        return Err(Error::msg("торренты отключены в настройках"));
    }
    let (episode, targets) = parse_target(url)?;
    // Метаданные и первые мегабайты могут ждать десятки секунд — отдельный клиент с большим сроком.
    let http = Http::with_timeouts(5, 60);
    let server = torrserver::ensure(&http, &cfg)?;
    let mut errors: Vec<String> = Vec::new();
    for t in &targets {
        match open_target(&http, &server, t, episode) {
            Ok(media) => return Ok(media),
            Err(e) => errors.push(e.to_string()),
        }
    }
    Err(Error::msg(format!("торрент не открылся: {}", errors.join("; "))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(tracker: Tracker, title: &str, size_gb: f64, seeders: u32) -> Hit {
        Hit {
            tracker,
            indexer: tracker.name().into(),
            title: title.into(),
            link: format!("magnet:?xt=urn:btih:{:040x}", title.len() as u64 * 7919 + seeders as u64),
            size: (size_gb * (1u64 << 30) as f64) as u64,
            seeders,
            trusted: false,
        }
    }

    fn query() -> Query {
        Query { title_ru: "Провожающая в последний путь Фрирен".into(), title_orig: "Sousou no Frieren".into(), year: 2023, episodes: 28 }
    }

    #[test]
    fn quality_beats_seeders() {
        let hi = Hit { tracker: Tracker::Rutor, ..hit(Tracker::Rutor, "Sousou no Frieren (2023) BDRemux 2160p [1-28 из 28] | P | AniLibria", 400.0, 3) };
        let mid = hit(Tracker::Rutor, "Sousou no Frieren (2023) WEBRip 1080p [1-28 из 28] | P | AniLibria", 40.0, 90);
        let lo = hit(Tracker::Rutor, "Sousou no Frieren (2023) WEBRip 720p [1-28 из 28] | P | AniLibria", 20.0, 200);
        let sources = build_sources(&query(), &TorrentSettings::default(), vec![mid, lo, hi]);
        assert_eq!(sources.len(), 1);
        let src = &sources[0];
        assert_eq!((src.index, src.dub_name.as_str()), (index::TORRENT_RUTOR, "AniLibria"));
        assert_eq!(src.episodes.len(), 28);
        let url = &src.episodes[4].url;
        let (ep, targets) = parse_target(url).unwrap();
        assert_eq!(ep, 5);
        assert_eq!(targets.len(), 3);
        assert_eq!(targets.iter().map(|t| t.height).collect::<Vec<_>>(), vec![2160, 1080, 720]);
    }

    #[test]
    fn filters_wrong_titles_years_and_low_seeds() {
        let cfg = TorrentSettings { min_seeders: 2, ..Default::default() };
        let hits = vec![
            hit(Tracker::Rutor, "Совсем другое аниме (2023) WEBRip 1080p [1-12 из 12]", 10.0, 50),
            hit(Tracker::Rutor, "Sousou no Frieren [S02] (2026) WEBRip 1080p [1-10 из 10]", 10.0, 50),
            hit(Tracker::Rutor, "Sousou no Frieren (2023) WEBRip 1080p [1-28 из 28]", 10.0, 1),
            hit(Tracker::Rutor, "OST Sousou no Frieren (2023) FLAC", 1.0, 50),
            hit(Tracker::Rutor, "Sousou no Frieren (2023) WEBRip 1080p [1-28 из 28]", 10.0, 5),
        ];
        let sources = build_sources(&query(), &cfg, hits);
        assert_eq!(sources.len(), 1);
        assert_eq!(sources[0].dub_name, "Торрент");
    }

    #[test]
    fn nyaa_groups_and_single_episodes() {
        let hits = vec![
            hit(Tracker::Nyaa, "[SubsPlease] Sousou no Frieren - 01 (1080p) [AAAA1111].mkv", 1.4, 500),
            hit(Tracker::Nyaa, "[SubsPlease] Sousou no Frieren - 02 (1080p) [BBBB2222].mkv", 1.4, 400),
            hit(Tracker::Nyaa, "[Erai-raws] Sousou no Frieren - 01 [720p]", 0.7, 300),
        ];
        let mut sources = build_sources(&query(), &TorrentSettings::default(), hits);
        sources.sort_by(|a, b| a.dub_name.cmp(&b.dub_name));
        assert_eq!(sources.iter().map(|s| (s.dub_name.as_str(), s.is_sub, s.episodes.len())).collect::<Vec<_>>(), vec![("Erai-raws", true, 1), ("SubsPlease", true, 2)]);
    }

    #[test]
    fn trusted_anilibria_and_multiple_teams() {
        let mut ali = hit(Tracker::AniLibria, "Sousou no Frieren - AniLiberty.TOP [WEBRip 1080p][HEVC][1-28]", 8.0, 98);
        ali.trusted = true;
        let multi = hit(Tracker::Kinozal, "Sousou no Frieren (2023) BDRip 1080p [1-28 из 28] | D | DreamCast, StudioBand", 41.0, 19);
        let sources = build_sources(&query(), &TorrentSettings::default(), vec![ali, multi]);
        let names: Vec<(&str, &str)> = sources.iter().map(|s| (s.name.as_str(), s.dub_name.as_str())).collect();
        assert!(names.contains(&("AniLibria (торрент)", "AniLibria")));
        assert!(names.contains(&("Kinozal", "DreamCast")) && names.contains(&("Kinozal", "StudioBand")));
    }

    #[test]
    fn disabled_trackers_are_skipped() {
        let cfg = TorrentSettings { rutor: false, ..Default::default() };
        let h = hit(Tracker::Rutor, "Sousou no Frieren (2023) WEBRip 1080p [1-28 из 28]", 10.0, 50);
        assert!(build_sources(&query(), &cfg, vec![h]).is_empty());
    }

    #[test]
    fn target_parsing_roundtrip() {
        let c = Cand {
            hit: hit(Tracker::Rutor, "A & B [1-2 из 2] 1080p", 1.0, 5),
            info: parse::parse_title("A & B [1-2 из 2] 1080p"),
            start: 1,
            end: 2,
            score: Score { height: 1080, bitrate: 0, source: parse::Source::Unknown, seeders: 5 },
        };
        let (ep, t) = parse_target(&episode_url(2, &[&c])).unwrap();
        assert_eq!(ep, 2);
        assert_eq!((t[0].link.as_str(), t[0].start, t[0].height, t[0].title.as_str()), (c.hit.link.as_str(), 1, 1080, "A & B [1-2 из 2] 1080p"));
        assert!(parse_target("anilot-ext://torrent/?ep=1").is_err());
    }
}
