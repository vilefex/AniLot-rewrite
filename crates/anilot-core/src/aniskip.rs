//! AniSkip: интервалы опенингов/эндингов.
//!
//! Цепочка: релиз Anixart → поиск на Shikimori (по названию, году, числу серий)
//! → MAL ID → `api.aniskip.com`. Результаты кэшируются локально.

use crate::anixart::Release;
use crate::http::Http;
use crate::storage::{now_secs, Storage};
use crate::titlematch::{choose_shikimori_candidate, ShikiCandidate};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

const ANISKIP: &str = "https://api.aniskip.com/v2/skip-times";
const MAL_NOT_FOUND_TTL: f64 = 7.0 * 86400.0;
const MARKERS_TTL: f64 = 30.0 * 86400.0;
const MARKERS_MISS_TTL: f64 = 86400.0;

/// Интервал в секундах.
pub type Span = (f64, f64);

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct SkipMarkers {
    pub opening: Option<Span>,
    pub ending: Option<Span>,
    pub recap: Option<Span>,
}

impl SkipMarkers {
    pub fn is_empty(&self) -> bool {
        self.opening.is_none() && self.ending.is_none() && self.recap.is_none()
    }

    /// Если `position` внутри интервала — время, куда нужно перейти.
    pub fn skip_target(&self, position: f64) -> Option<(SkipKind, f64)> {
        for (kind, span) in [
            (SkipKind::Recap, self.recap),
            (SkipKind::Opening, self.opening),
            (SkipKind::Ending, self.ending),
        ] {
            if let Some((a, b)) = span {
                if position >= a - 0.25 && position < b - 0.5 {
                    return Some((kind, b));
                }
            }
        }
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkipKind {
    Opening,
    Ending,
    Recap,
}

impl SkipKind {
    pub fn label(self) -> &'static str {
        match self {
            SkipKind::Opening => "Пропустить опенинг",
            SkipKind::Ending => "Пропустить эндинг",
            SkipKind::Recap => "Пропустить рекап",
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
struct MalCache {
    /// release_id → mal_id (0 — не найдено)
    ids: HashMap<String, i64>,
    /// release_id → время последней проверки (для «не найдено»)
    checked: HashMap<String, f64>,
}

#[derive(Clone, Serialize, Deserialize)]
struct MarkersEntry {
    time: f64,
    markers: SkipMarkers,
}

const MAL_KEY: &str = "aniskip_mal_ids";
const MARKERS_KEY: &str = "aniskip_markers";

/// Уже известный MAL ID (без сети).
pub fn cached_mal_id(storage: &Storage, release_id: i64) -> Option<i64> {
    let cache: MalCache = storage.get(MAL_KEY).unwrap_or_default();
    cache.ids.get(&release_id.to_string()).copied().filter(|v| *v > 0)
}

/// Обратный поиск: какой релиз Anixart уже сопоставлен этому MAL ID.
pub fn known_release_for_mal(storage: &Storage, mal_id: i64) -> Option<i64> {
    let cache: MalCache = storage.get(MAL_KEY).unwrap_or_default();
    cache.ids.iter().find(|(_, v)| **v == mal_id).and_then(|(k, _)| k.parse().ok())
}

/// MAL ID релиза: кэш → Shikimori. Отрицательный результат перепроверяется через неделю,
/// сетевой сбой не кэшируется.
pub fn lookup_mal_id(http: &Http, storage: &Storage, release: &Release) -> Option<i64> {
    let key = release.id.to_string();
    let mut cache: MalCache = storage.get(MAL_KEY).unwrap_or_default();
    match cache.ids.get(&key).copied() {
        Some(id) if id > 0 => return Some(id),
        Some(0) => {
            let checked = cache.checked.get(&key).copied().unwrap_or(0.0);
            let age = now_secs() - checked;
            if checked > 0.0 && (0.0..MAL_NOT_FOUND_TTL).contains(&age) {
                return None;
            }
        }
        _ => {}
    }

    let query = if !release.title_original.is_empty() { &release.title_original } else { release.title() };
    let (found, request_ok) =
        resolve_mal_via_shikimori(http, query, release.year_number(), release.episodes_total);
    if let Some(id) = found {
        cache.ids.insert(key, id);
        storage.set(MAL_KEY, &cache);
        return Some(id);
    }
    if request_ok {
        cache.ids.insert(key.clone(), 0);
        cache.checked.insert(key, now_secs());
        storage.set(MAL_KEY, &cache);
    }
    None
}

/// Публичный API Shikimori: поиск по оригинальному названию. Второе значение — успех запроса.
pub fn resolve_mal_via_shikimori(
    http: &Http,
    query: &str,
    year: i32,
    episodes_total: i32,
) -> (Option<i64>, bool) {
    if query.trim().is_empty() {
        return (None, false);
    }
    // Тот же выбор зеркала, что и в синхронизации: shikimori.one заблокирован РКН.
    let url = format!(
        "{}/api/animes?search={}&limit=8",
        crate::shikimori::working_base(),
        url::form_urlencoded::byte_serialize(query.as_bytes()).collect::<String>()
    );
    // Общий с синхронизацией лимит запросов к Shikimori (5/с, 90/мин).
    crate::shikimori::throttle();
    let Ok(resp) = http.get_retry(&url, &[("Accept", "application/json"), ("User-Agent", crate::shikimori::APP_NAME)], 3) else {
        return (None, false);
    };
    if !resp.ok() {
        return (None, false);
    }
    let Ok(Value::Array(items)) = resp.json::<Value>() else { return (None, false) };

    let candidates: Vec<ShikiCandidate> = items
        .iter()
        .filter_map(|item| {
            let id = item.get("id")?.as_i64().filter(|i| *i > 0)?;
            let names = ["name", "russian"]
                .iter()
                .filter_map(|k| item.get(*k).and_then(Value::as_str))
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect();
            let year = item
                .get("aired_on")
                .and_then(Value::as_str)
                .and_then(|d| d.get(..4))
                .and_then(|y| y.parse().ok())
                .unwrap_or(0);
            let episodes = item.get("episodes").and_then(Value::as_i64).unwrap_or(0) as i32;
            Some(ShikiCandidate { id, names, year, episodes })
        })
        .collect();
    (choose_shikimori_candidate(&candidates, query, year, episodes_total), true)
}

fn cached_markers(storage: &Storage, mal: i64, episode: i32) -> Option<MarkersEntry> {
    let map: HashMap<String, MarkersEntry> = storage.get(MARKERS_KEY)?;
    map.get(&format!("{mal}-{episode}")).cloned()
}

fn store_markers(storage: &Storage, mal: i64, episode: i32, markers: &SkipMarkers) {
    storage.update::<HashMap<String, MarkersEntry>, _>(MARKERS_KEY, |map| {
        let now = now_secs();
        map.insert(format!("{mal}-{episode}"), MarkersEntry { time: now, markers: markers.clone() });
        if map.len() > 300 {
            map.retain(|_, e| now - e.time < MARKERS_TTL);
        }
    });
}

/// Метки из кэша без сети (скачанные серии работают офлайн).
pub fn cached_markers_only(storage: &Storage, mal: i64, episode: i32) -> Option<SkipMarkers> {
    cached_markers(storage, mal, episode).map(|e| e.markers).filter(|m| !m.is_empty())
}

/// Метки AniSkip: чистые `op`/`ed` важнее смешанных `mixed-op`/`mixed-ed`; плюс `recap`.
pub fn fetch_markers(http: &Http, storage: &Storage, mal: i64, episode: i32) -> Option<SkipMarkers> {
    let cached = cached_markers(storage, mal, episode);
    if let Some(entry) = &cached {
        let ttl = if entry.markers.is_empty() { MARKERS_MISS_TTL } else { MARKERS_TTL };
        let age = now_secs() - entry.time;
        if (0.0..ttl).contains(&age) {
            return Some(entry.markers.clone()).filter(|m| !m.is_empty());
        }
    }
    let url = format!(
        "{ANISKIP}/{mal}/{episode}?types%5B%5D=op&types%5B%5D=ed&types%5B%5D=mixed-op&types%5B%5D=mixed-ed&types%5B%5D=recap&episodeLength=0"
    );
    let stale = || cached.as_ref().map(|e| e.markers.clone()).filter(|m| !m.is_empty());
    let resp = match http.get_retry(&url, &[("User-Agent", "AniLot")], 3) {
        Ok(r) => r,
        Err(_) => return stale(), // нет сети — берём устаревший кэш
    };
    if resp.status == 404 {
        store_markers(storage, mal, episode, &SkipMarkers::default());
        return None;
    }
    if !resp.ok() {
        return stale();
    }
    let Ok(json) = resp.json::<Value>() else { return stale() };
    if !json.get("found").and_then(Value::as_bool).unwrap_or(false) {
        store_markers(storage, mal, episode, &SkipMarkers::default());
        return None;
    }
    let markers = parse_results(&json);
    store_markers(storage, mal, episode, &markers);
    Some(markers).filter(|m| !m.is_empty())
}

pub fn parse_results(json: &Value) -> SkipMarkers {
    let mut primary: HashMap<String, Span> = HashMap::new();
    let mut mixed: HashMap<String, Span> = HashMap::new();
    if let Some(Value::Array(results)) = json.get("results") {
        for item in results {
            let Some(kind) = item.get("skipType").and_then(Value::as_str) else { continue };
            let (Some(a), Some(b)) = (
                item.pointer("/interval/startTime").and_then(Value::as_f64),
                item.pointer("/interval/endTime").and_then(Value::as_f64),
            ) else {
                continue;
            };
            if b <= a {
                continue;
            }
            match kind {
                "op" | "ed" | "recap" => {
                    primary.insert(kind.to_string(), (a, b));
                }
                "mixed-op" => {
                    mixed.insert("op".into(), (a, b));
                }
                "mixed-ed" => {
                    mixed.insert("ed".into(), (a, b));
                }
                _ => {}
            }
        }
    }
    let pick = |k: &str| primary.get(k).or_else(|| mixed.get(k)).copied();
    SkipMarkers { opening: pick("op"), ending: pick("ed"), recap: primary.get("recap").copied() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn primary_beats_mixed() {
        let j = json!({"found": true, "results": [
            {"skipType":"mixed-op","interval":{"startTime":10.0,"endTime":99.0}},
            {"skipType":"op","interval":{"startTime":5.0,"endTime":95.0}},
            {"skipType":"mixed-ed","interval":{"startTime":1300.0,"endTime":1400.0}}
        ]});
        let m = parse_results(&j);
        assert_eq!(m.opening, Some((5.0, 95.0)));
        assert_eq!(m.ending, Some((1300.0, 1400.0)));
    }

    #[test]
    fn skip_target_inside_interval() {
        let m = SkipMarkers { opening: Some((10.0, 100.0)), ..Default::default() };
        assert_eq!(m.skip_target(50.0), Some((SkipKind::Opening, 100.0)));
        assert_eq!(m.skip_target(99.8), None);
        assert_eq!(m.skip_target(5.0), None);
    }
}
