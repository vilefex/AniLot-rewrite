//! Поиск раздач: AniLibria (API), Rutor (HTML), Nyaa (RSS) и Prowlarr (RuTracker, Kinozal и любые
//! другие индексаторы). Каждая функция возвращает «сырые» находки; фильтрация и ранжирование — в
//! [`super`]. Сбой трекера (блокировка, таймаут, смена вёрстки) не ошибка: просто пустой список.

use super::parse;
use super::{Hit, Tracker, TorrentSettings};
use crate::http::{Http, BROWSER_USER_AGENT};
use crate::titlematch::normalize;
use crate::{Error, Result};
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

macro_rules! rx {
    ($pattern:expr) => {{
        static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new($pattern).unwrap());
        &*RE
    }};
}

const RUTOR_MIRRORS: [&str; 3] = ["https://rutor.info", "https://rutor.is", "http://rutor.org"];
const NYAA_MIRRORS: [&str; 2] = ["https://nyaa.si", "https://nyaa.land"];
/// Открытые трекеры для магнитов, собранных из `infoHash` (Nyaa отдаёт только хэш).
const PUBLIC_TRACKERS: [&str; 4] = [
    "http://nyaa.tracker.wf:7777/announce",
    "udp://tracker.opentrackr.org:1337/announce",
    "udp://open.stealth.si:80/announce",
    "udp://exodus.desync.com:6969/announce",
];

/// Процентное кодирование для пути и запроса (пробел — `%20`).
pub fn enc(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect::<String>().replace('+', "%20")
}

fn get_text(http: &Http, url: &str, extra: &[(&str, &str)]) -> Result<String> {
    let mut headers: Vec<(&str, &str)> = vec![("User-Agent", BROWSER_USER_AGENT), ("Accept-Language", "ru,en;q=0.8")];
    headers.extend_from_slice(extra);
    let resp = http.get(url, &headers)?;
    if !resp.ok() {
        return Err(Error::Status(resp.status));
    }
    Ok(resp.text())
}

// ───────────────────────── AniLibria ─────────────────────────

/// Выбор релизов AniLibria по ответу поиска: точное совпадение названия и года, иначе «содержит».
pub fn anilibria_pick(list: &Value, terms: &[String], year: i32) -> Vec<i64> {
    let wanted: Vec<String> = terms.iter().map(|t| normalize(t)).filter(|t| t.chars().count() >= 3).collect();
    let mut exact = Vec::new();
    let mut partial = Vec::new();
    for item in list.as_array().map(Vec::as_slice).unwrap_or_default() {
        let Some(id) = item.get("id").and_then(Value::as_i64) else { continue };
        let item_year = item.get("year").and_then(Value::as_i64).unwrap_or(0) as i32;
        if year > 0 && item_year > 0 && item_year != year {
            continue;
        }
        let names: Vec<String> = ["main", "english", "alternative"]
            .iter()
            .filter_map(|k| item.pointer(&format!("/name/{k}")).and_then(Value::as_str))
            .map(normalize)
            .filter(|n| !n.is_empty())
            .collect();
        if names.iter().any(|n| wanted.contains(n)) {
            exact.push(id);
        } else if names
            .iter()
            .any(|n| wanted.iter().any(|w| w.chars().count() >= 6 && (n.contains(w.as_str()) || w.contains(n.as_str()))))
        {
            partial.push(id);
        }
    }
    if exact.is_empty() {
        partial.truncate(1);
        partial
    } else {
        exact.truncate(2);
        exact
    }
}

/// Раздачи AniLibria из ответа `anime/torrents/release/{id}`.
pub fn anilibria_hits(list: &Value) -> Vec<Hit> {
    let mut out = Vec::new();
    for t in list.as_array().map(Vec::as_slice).unwrap_or_default() {
        let Some(magnet) = t.get("magnet").and_then(Value::as_str).filter(|m| m.starts_with("magnet:")) else { continue };
        let mut title = t.get("label").and_then(Value::as_str).unwrap_or("AniLibria").to_string();
        if let Some(q) = t.pointer("/quality/value").and_then(Value::as_str) {
            if !title.to_lowercase().contains(&q.to_lowercase()) {
                title = format!("{title} [{q}]");
            }
        }
        out.push(Hit {
            tracker: Tracker::AniLibria,
            indexer: "AniLibria".into(),
            title,
            link: magnet.to_string(),
            size: t.get("size").and_then(Value::as_u64).unwrap_or(0),
            seeders: t.get("seeders").and_then(Value::as_u64).unwrap_or(0) as u32,
            trusted: true,
        });
    }
    out
}

pub fn anilibria(http: &Http, terms: &[String], year: i32) -> Vec<Hit> {
    let headers = [("Accept", "application/json"), ("User-Agent", BROWSER_USER_AGENT)];
    for base in crate::sources::LIBRIA_API {
        let mut ids: Vec<i64> = Vec::new();
        let mut reached = false;
        for term in terms {
            let url = format!("{base}/app/search/releases?query={}", enc(term));
            let Ok(resp) = http.get(&url, &headers) else { continue };
            if !resp.ok() {
                continue;
            }
            reached = true;
            if let Ok(list) = resp.json::<Value>() {
                for id in anilibria_pick(&list, terms, year) {
                    if !ids.contains(&id) {
                        ids.push(id);
                    }
                }
            }
            if !ids.is_empty() {
                break;
            }
        }
        if !reached {
            continue;
        }
        let mut hits = Vec::new();
        for id in ids {
            let url = format!("{base}/anime/torrents/release/{id}");
            if let Ok(resp) = http.get(&url, &headers) {
                if resp.ok() {
                    if let Ok(list) = resp.json::<Value>() {
                        hits.extend(anilibria_hits(&list));
                    }
                }
            }
        }
        return hits;
    }
    Vec::new()
}

// ───────────────────────── Rutor ─────────────────────────

pub fn rutor_parse(html: &str, origin: &str) -> Vec<Hit> {
    let mut out = Vec::new();
    for row in rx!(r#"(?s)<tr class="(?:gai|tum)">(.*?)</tr>"#).captures_iter(html) {
        let row = &row[1];
        let Some(title) = rx!(r#"(?s)<a href="/torrent/\d+/[^"]*">(.*?)</a>"#).captures(row) else { continue };
        let title = parse::unescape(rx!(r"<[^>]*>").replace_all(&title[1], "").trim());
        let magnet = rx!(r#"href="(magnet:\?[^"]+)""#).captures(row).map(|c| parse::unescape(&c[1]));
        let download = rx!(r#"href="((?:https?:)?//[^"]*/download/\d+)""#).captures(row).map(|c| {
            let d = c[1].to_string();
            if d.starts_with("//") {
                format!("{}:{d}", origin.split(':').next().unwrap_or("https"))
            } else {
                d
            }
        });
        let Some(link) = magnet.or(download) else { continue };
        let size = rx!(r#"<td align="right">([^<]*(?:GB|MB|KB|TB)[^<]*)</td>"#)
            .captures(row)
            .map(|c| parse::parse_size(&c[1]))
            .unwrap_or(0);
        let seeders = rx!(r#"(?s)<span class="green">.*?(\d+)</span>"#).captures(row).and_then(|c| c[1].parse().ok()).unwrap_or(0);
        out.push(Hit { tracker: Tracker::Rutor, indexer: "Rutor".into(), title, link, size, seeders, trusted: false });
    }
    out
}

pub fn rutor(http: &Http, terms: &[String]) -> Vec<Hit> {
    for origin in RUTOR_MIRRORS {
        let mut hits: Vec<Hit> = Vec::new();
        let mut reached = false;
        for term in terms {
            if let Ok(html) = get_text(http, &format!("{origin}/search/0/0/000/0/{}", enc(term)), &[]) {
                reached = true;
                hits.extend(rutor_parse(&html, origin));
            }
        }
        if reached {
            return hits;
        }
    }
    Vec::new()
}

// ───────────────────────── Nyaa ─────────────────────────

pub fn magnet_from_hash(hash: &str, name: &str) -> String {
    let mut m = format!("magnet:?xt=urn:btih:{hash}&dn={}", enc(name));
    for t in PUBLIC_TRACKERS {
        m.push_str("&tr=");
        m.push_str(&enc(t));
    }
    m
}

pub fn nyaa_parse(xml: &str) -> Vec<Hit> {
    let mut out = Vec::new();
    for item in rx!(r"(?s)<item>(.*?)</item>").captures_iter(xml) {
        let item = &item[1];
        let field = |name: &str| -> Option<String> {
            let re = Regex::new(&format!(r"(?s)<{name}>(.*?)</{name}>", name = regex::escape(name))).ok()?;
            re.captures(item).map(|c| parse::unescape(c[1].trim()))
        };
        let (Some(title), Some(hash)) = (field("title"), field("nyaa:infoHash")) else { continue };
        out.push(Hit {
            tracker: Tracker::Nyaa,
            indexer: "Nyaa".into(),
            link: magnet_from_hash(&hash, &title),
            size: field("nyaa:size").map(|s| parse::parse_size(&s)).unwrap_or(0),
            seeders: field("nyaa:seeders").and_then(|s| s.parse().ok()).unwrap_or(0),
            title,
            trusted: false,
        });
    }
    out
}

pub fn nyaa(http: &Http, terms: &[String]) -> Vec<Hit> {
    // Второй запрос с «1080p» вытягивает из выдачи раздачи в лучшем качестве: по умолчанию сверху лежат самые
    // «живые», а не самые качественные.
    let mut queries: Vec<String> = terms.to_vec();
    if let Some(first) = terms.first() {
        queries.push(format!("{first} 1080p"));
    }
    for origin in NYAA_MIRRORS {
        let mut hits: Vec<Hit> = Vec::new();
        let mut reached = false;
        for q in &queries {
            let url = format!("{origin}/?page=rss&q={}&c=1_0&f=0&s=seeders&o=desc", enc(q));
            if let Ok(xml) = get_text(http, &url, &[]) {
                reached = true;
                hits.extend(nyaa_parse(&xml));
            }
        }
        if reached {
            return hits;
        }
    }
    Vec::new()
}

// ───────────────────────── Prowlarr (RuTracker, Kinozal, …) ─────────────────────────

/// К какому источнику в списке отнести индексатор Prowlarr.
pub fn tracker_of_indexer(name: &str) -> Tracker {
    let n = name.to_lowercase();
    if n.contains("rutracker") || n.contains("rutracker.org") {
        Tracker::RuTracker
    } else if n.contains("kinozal") {
        Tracker::Kinozal
    } else {
        Tracker::Prowlarr
    }
}

pub fn prowlarr_parse(list: &Value) -> Vec<Hit> {
    let mut out = Vec::new();
    for item in list.as_array().map(Vec::as_slice).unwrap_or_default() {
        if item.get("protocol").and_then(Value::as_str).is_some_and(|p| p != "torrent") {
            continue;
        }
        let Some(title) = item.get("title").and_then(Value::as_str) else { continue };
        let magnet = item.get("magnetUrl").and_then(Value::as_str).filter(|m| m.starts_with("magnet:"));
        let download = item.get("downloadUrl").and_then(Value::as_str).filter(|d| d.starts_with("http"));
        let hash = item.get("infoHash").and_then(Value::as_str).filter(|h| h.len() == 40);
        let link = match (magnet, hash, download) {
            (Some(m), _, _) => m.to_string(),
            (None, Some(h), _) => magnet_from_hash(h, title),
            (None, None, Some(d)) => d.to_string(),
            _ => continue,
        };
        let indexer = item.get("indexer").and_then(Value::as_str).unwrap_or("Prowlarr").to_string();
        out.push(Hit {
            tracker: tracker_of_indexer(&indexer),
            indexer,
            title: title.to_string(),
            link,
            size: item.get("size").and_then(Value::as_u64).unwrap_or(0),
            seeders: item.get("seeders").and_then(Value::as_u64).unwrap_or(0) as u32,
            trusted: false,
        });
    }
    out
}

pub fn prowlarr(http: &Http, cfg: &TorrentSettings, terms: &[String]) -> Vec<Hit> {
    let base = cfg.prowlarr_url.trim().trim_end_matches('/');
    let key = cfg.prowlarr_key.trim();
    if base.is_empty() || key.is_empty() {
        return Vec::new();
    }
    let headers = [("X-Api-Key", key), ("Accept", "application/json"), ("User-Agent", BROWSER_USER_AGENT)];
    let mut out = Vec::new();
    for term in terms {
        let url = format!("{base}/api/v1/search?query={}&type=search&limit=100", enc(term));
        if let Ok(resp) = http.get(&url, &headers) {
            if resp.ok() {
                if let Ok(list) = resp.json::<Value>() {
                    out.extend(prowlarr_parse(&list));
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn rutor_rows() {
        let html = r#"<tr class="gai"><td>05&nbsp;Апр&nbsp;26</td><td ><a class="downgif" href="//d.rutor.info/download/1070124"><img src="x" alt="D" /></a><a href="magnet:?xt=urn:btih:4be23e453cdc4c2915fc93dd5a8982dc70516cd2&amp;dn=rutor.info&amp;tr=udp://opentor.net:6969"><img src="m" alt="M" /></a>
<a href="/torrent/1070124/slug">Фрирен / Sousou no Frieren [S02] (2026) WEBRip 1080p | D, L | DreamCast </a></td> <td align="right">5<img src="c" alt="C" /></td>
<td align="right">15.74&nbsp;GB</td><td align="center"><span class="green"><img src="a" alt="S" />&nbsp;32</span>&nbsp;<img src="b" alt="L" /><span class="red">&nbsp;0</span></td></tr>"#;
        let hits = rutor_parse(html, "https://rutor.info");
        assert_eq!(hits.len(), 1);
        assert!(hits[0].link.starts_with("magnet:?xt=urn:btih:4be23e45") && hits[0].link.contains("&dn="));
        assert_eq!((hits[0].seeders, hits[0].size > 15 << 30), (32, true));
        assert!(hits[0].title.contains("WEBRip 1080p"));
    }

    #[test]
    fn nyaa_items() {
        let xml = r#"<item><title>[SubsPlease] Frieren - 05 (1080p) [ABCD1234].mkv</title><link>https://nyaa.si/download/1.torrent</link>
<nyaa:seeders>120</nyaa:seeders><nyaa:infoHash>26d677d7163e1441f8f60bf365e0ac8dbeedc237</nyaa:infoHash><nyaa:size>1.4 GiB</nyaa:size></item>"#;
        let hits = nyaa_parse(xml);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].seeders, 120);
        assert!(hits[0].link.starts_with("magnet:?xt=urn:btih:26d677d7"));
    }

    #[test]
    fn prowlarr_indexers() {
        let list = json!([
            {"title": "A 1080p", "indexer": "RuTracker.org", "size": 5, "seeders": 3, "magnetUrl": "magnet:?xt=urn:btih:aa", "protocol": "torrent"},
            {"title": "B 1080p", "indexer": "Kinozal", "size": 5, "seeders": 3, "downloadUrl": "http://localhost:9696/1/download?apikey=x", "protocol": "torrent"},
            {"title": "C", "indexer": "Usenet", "protocol": "usenet", "downloadUrl": "http://x/y.nzb"},
            {"title": "D", "indexer": "Other", "infoHash": "26d677d7163e1441f8f60bf365e0ac8dbeedc237"}
        ]);
        let hits = prowlarr_parse(&list);
        assert_eq!(hits.iter().map(|h| h.tracker).collect::<Vec<_>>(), vec![Tracker::RuTracker, Tracker::Kinozal, Tracker::Prowlarr]);
    }

    #[test]
    fn anilibria_matching() {
        let list = json!([
            {"id": 1, "year": 2023, "name": {"main": "Провожающая в последний путь Фрирен", "english": "Sousou no Frieren", "alternative": null}},
            {"id": 2, "year": 2026, "name": {"main": "Провожающая в последний путь Фрирен 2", "english": "Sousou no Frieren 2nd Season"}}
        ]);
        let terms = vec!["Sousou no Frieren".to_string()];
        assert_eq!(anilibria_pick(&list, &terms, 2023), vec![1]);
        assert_eq!(anilibria_pick(&list, &terms, 2026), vec![2]);
    }
}
