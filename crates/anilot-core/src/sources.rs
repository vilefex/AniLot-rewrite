//! Разбор видеоисточников. По ссылке на серию (`Episode::url`) получаем прямые
//! потоки по качествам, нужные заголовки, внешние субтитры и (если источник отдаёт)
//! метки опенинга/эндинга.

use crate::aniskip::SkipMarkers;
use crate::hls;
use crate::providers;
use crate::http::{absolutize, Http};
use crate::subtitles::{self, SubtitleTrack};
use crate::{Error, Result};
use base64::Engine;
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

#[derive(Clone, Debug, PartialEq)]
pub struct StreamVariant {
    /// «1080», «720», «auto»…
    pub label: String,
    pub url: String,
}

#[derive(Clone, Debug, Default)]
pub struct ResolvedMedia {
    pub provider: String,
    pub variants: Vec<StreamVariant>,
    /// Заголовки, без которых поток не отдаётся (Referer / User-Agent).
    pub headers: Vec<(String, String)>,
    pub subtitles: Vec<SubtitleTrack>,
    pub markers: Option<SkipMarkers>,
}

impl ResolvedMedia {
    /// Выбор варианта: точное совпадение → ближайшее не выше предпочитаемого → лучшее.
    pub fn pick(&self, preferred: &str) -> Option<&StreamVariant> {
        if let Some(v) = self.variants.iter().find(|v| v.label == preferred) {
            return Some(v);
        }
        let want: i32 = preferred.trim_end_matches('p').parse().unwrap_or(i32::MAX);
        self.variants
            .iter()
            .filter(|v| quality_value(&v.label) <= want)
            .max_by_key(|v| quality_value(&v.label))
            .or_else(|| self.variants.iter().max_by_key(|v| quality_value(&v.label)))
    }

    pub fn header_refs(&self) -> Vec<(&str, &str)> {
        self.headers.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect()
    }
}

pub fn quality_value(label: &str) -> i32 {
    label.trim_end_matches('p').parse().unwrap_or(0)
}

fn sort_variants(v: &mut Vec<StreamVariant>) {
    v.sort_by(|a, b| quality_value(&b.label).cmp(&quality_value(&a.label)));
    v.dedup_by(|a, b| a.url == b.url);
}

/// Главная точка входа.
pub fn resolve(http: &Http, page_url: &str) -> Result<ResolvedMedia> {
    let url = absolutize("https://anixart.tv/", page_url.trim());
    let host = url::Url::parse(&url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_lowercase))
        .ok_or_else(|| Error::msg(format!("некорректная ссылка: {url}")))?;

    let mut media = if host.contains("kodik")
        || host.contains("aniqit")
        || host.contains("anixis")
        || host.contains("aniqart")
    {
        resolve_kodik(http, &url)?
    } else if host.contains("libria") || host.contains("liberty") {
        resolve_libria(http, &url)?
    } else if host.contains("sibnet.ru") {
        resolve_sibnet(http, &url)?
    } else if let Some(r) = providers::resolve_internal(http, &url).or_else(|| providers::resolve(http, &url, &host)) {
        // Studio MIR, Rutube, VK, OK, Mail.ru, Myvi, AllVideo, SovetRomantica, Collaps, Kinescope,
        // Aksor, CVH, AnimeLib и внутренняя схема `anilot-ext://` (AnimeVost / SameBand).
        r?
    } else if is_media_url(&url) {
        let mut m = ResolvedMedia { provider: host.clone(), ..Default::default() };
        m.variants.push(StreamVariant { label: label_from_url(&url), url: url.clone() });
        m
    } else {
        resolve_generic(http, &url)?
    };
    ensure_user_agent(&mut media);
    expand_master_playlists(http, &mut media);
    sort_variants(&mut media.variants);
    if media.variants.is_empty() {
        return Err(Error::msg("источник не отдал ни одного потока"));
    }
    Ok(media)
}

/// У потока всегда должен быть `User-Agent`. Иначе встроенный плеер (libmpv) отправляет пустой заголовок, и CDN за
/// Cloudflare (сегменты Libria / AniLiberty — `cache.libria.fun`) отвечает 500: плейлист открывается, видео — нет.
fn ensure_user_agent(media: &mut ResolvedMedia) {
    if !media.headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("user-agent") && !v.trim().is_empty()) {
        media.headers.retain(|(k, _)| !k.eq_ignore_ascii_case("user-agent"));
        media.headers.push(("User-Agent".into(), crate::http::BROWSER_USER_AGENT.into()));
    }
}

pub fn is_media_url(url: &str) -> bool {
    let path = url.split(['?', '#']).next().unwrap_or(url).to_lowercase();
    [".m3u8", ".mp4", ".mkv", ".webm", ".mov"].iter().any(|e| path.ends_with(e))
}

fn label_from_url(url: &str) -> String {
    static Q: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(2160|1440|1080|720|480|360|240)").unwrap());
    Q.captures(url).map(|c| c[1].to_string()).unwrap_or_else(|| "auto".into())
}

/// Если единственный вариант — мастер-плейлист HLS, раскрываем его в качества и субтитры.
fn expand_master_playlists(http: &Http, media: &mut ResolvedMedia) {
    if media.variants.len() != 1 || !media.variants[0].url.contains(".m3u8") {
        return;
    }
    let url = media.variants[0].url.clone();
    let headers = media.header_refs();
    let Ok(resp) = http.get_retry(&url, &headers, 2) else { return };
    if !resp.ok() {
        return;
    }
    let text = resp.text();
    if !hls::is_master(&text) {
        return;
    }
    let master = hls::parse_master(&text, &url);
    if master.variants.is_empty() {
        return;
    }
    let mut variants: Vec<StreamVariant> = master
        .variants
        .iter()
        .map(|v| StreamVariant {
            label: if v.height > 0 { v.height.to_string() } else { label_from_url(&v.url) },
            url: v.url.clone(),
        })
        .collect();
    variants.push(StreamVariant { label: "auto".into(), url });
    media.variants = variants;
    for s in master.subtitles {
        if !media.subtitles.iter().any(|t| t.url == s.url) {
            media.subtitles.push(SubtitleTrack { label: s.label, url: s.url });
        }
    }
}

// ───────────────────────── Kodik ─────────────────────────

static URL_PARAMS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"urlParams\s*=\s*'(\{.*?\})'"#).unwrap());
static V_TYPE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"vInfo\.type\s*=\s*'([^']+)'"#).unwrap());
static V_HASH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"vInfo\.hash\s*=\s*'([^']+)'"#).unwrap());
static V_ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"vInfo\.id\s*=\s*'([^']+)'"#).unwrap());
static PLAYER_JS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"<script[^>]+src="(/assets/js/app\.player_single[^"]+)""#).unwrap());
static ATOB_PATH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"url\s*:\s*atob\(\s*["']([A-Za-z0-9+/=]+)["']\s*\)"#).unwrap());
static ANY_ATOB: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"atob\(\s*["'](L[A-Za-z0-9+/=]{3,24})["']\s*\)"#).unwrap());
static KODIK_PATH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"/(video|seria|serial)/(\d+)/([0-9a-f]{32})").unwrap());

fn unquote(s: &str) -> String {
    url::form_urlencoded::parse(format!("x={}", s.replace('+', "%2B")).as_bytes())
        .next()
        .map(|(_, v)| v.into_owned())
        .unwrap_or_else(|| s.to_string())
}

fn b64_decode_padded(s: &str) -> Option<Vec<u8>> {
    let mut s = s.trim().replace('-', "+").replace('_', "/");
    while s.len() % 4 != 0 {
        s.push('=');
    }
    base64::engine::general_purpose::STANDARD.decode(s).ok()
}

fn caesar(text: &str, shift: u8) -> String {
    text.chars()
        .map(|c| match c {
            'a'..='z' => (((c as u8 - b'a' + shift) % 26) + b'a') as char,
            'A'..='Z' => (((c as u8 - b'A' + shift) % 26) + b'A') as char,
            _ => c,
        })
        .collect()
}

/// Ссылки Kodik: шифр Цезаря (сдвиг подбирается) + base64.
pub fn decode_kodik_url(encoded: &str) -> Option<String> {
    if encoded.starts_with("http") || encoded.starts_with("//") {
        return Some(encoded.to_string());
    }
    for shift in 0..26u8 {
        if let Some(bytes) = b64_decode_padded(&caesar(encoded, shift)) {
            if let Ok(s) = String::from_utf8(bytes) {
                if s.starts_with("//") || s.starts_with("http") {
                    return Some(s);
                }
            }
        }
    }
    None
}

fn resolve_kodik(http: &Http, url: &str) -> Result<ResolvedMedia> {
    let parsed = url::Url::parse(url).map_err(|e| Error::msg(e.to_string()))?;
    let origin = format!("{}://{}", parsed.scheme(), parsed.host_str().unwrap_or("kodik.info"));
    let page_headers = [("Referer", "https://anixart.tv/"), ("User-Agent", crate::http::BROWSER_USER_AGENT)];
    // Ссылка Anixart содержит подписанные параметры (?d=&s=&ip=); если Kodik их не принял
    // (подпись привязана ко времени/адресу), повторяем без них — страница отдаёт те же данные.
    let mut url = url.to_string();
    let mut resp = http.get(&url, &page_headers)?;
    if !resp.ok() && url.contains('?') {
        url = url.split('?').next().unwrap_or(&url).to_string();
        resp = http.get_retry(&url, &page_headers, 3)?;
    }
    if !resp.ok() {
        return Err(Error::Status(resp.status));
    }
    let url = url.as_str();
    let html = resp.text();

    let params: Value = URL_PARAMS
        .captures(&html)
        .and_then(|c| serde_json::from_str(&c[1]).ok())
        .ok_or_else(|| Error::msg("Kodik: не найден urlParams"))?;
    let (mut ty, mut hash, mut id) = (
        V_TYPE.captures(&html).map(|c| c[1].to_string()),
        V_HASH.captures(&html).map(|c| c[1].to_string()),
        V_ID.captures(&html).map(|c| c[1].to_string()),
    );
    if let Some(c) = KODIK_PATH.captures(url) {
        ty.get_or_insert_with(|| c[1].to_string());
        id.get_or_insert_with(|| c[2].to_string());
        hash.get_or_insert_with(|| c[3].to_string());
    }
    let (Some(ty), Some(hash), Some(id)) = (ty, hash, id) else {
        return Err(Error::msg("Kodik: не найдены type/id/hash"));
    };

    // Адрес API спрятан в JS-бандле плеера: atob("L2Z0b3I=") → "/ftor"
    let mut endpoint = "/ftor".to_string();
    if let Some(js) = PLAYER_JS.captures(&html) {
        let js_url = format!("{origin}{}", &js[1]);
        if let Ok(js_resp) = http.get_retry(&js_url, &page_headers, 2) {
            let text = js_resp.text();
            let encoded = ATOB_PATH
                .captures(&text)
                .map(|c| c[1].to_string())
                .or_else(|| ANY_ATOB.captures(&text).map(|c| c[1].to_string()));
            if let Some(path) = encoded
                .and_then(|e| b64_decode_padded(&e))
                .and_then(|b| String::from_utf8(b).ok())
                .filter(|p| p.starts_with('/'))
            {
                endpoint = path;
            }
        }
    }

    let get = |k: &str| params.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    let reference = unquote(&get("ref"));
    let form = [
        ("d", get("d")),
        ("d_sign", get("d_sign")),
        ("pd", get("pd")),
        ("pd_sign", get("pd_sign")),
        ("ref", reference),
        ("ref_sign", get("ref_sign")),
        ("bad_user", "false".to_string()),
        ("cdn_is_working", "true".to_string()),
        ("type", ty),
        ("hash", hash),
        ("id", id),
        ("info", "{}".to_string()),
    ];
    let form_refs: Vec<(&str, &str)> = form.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let post_headers = [
        ("Referer", url),
        ("Origin", origin.as_str()),
        ("X-Requested-With", "XMLHttpRequest"),
        ("User-Agent", crate::http::BROWSER_USER_AGENT),
    ];
    let resp = http.post_form(&format!("{origin}{endpoint}"), &form_refs, &post_headers)?;
    if !resp.ok() {
        return Err(Error::Status(resp.status));
    }
    let json: Value = resp.json()?;
    let links = json
        .get("links")
        .and_then(Value::as_object)
        .ok_or_else(|| Error::msg("Kodik: в ответе нет links"))?;

    let mut media = ResolvedMedia { provider: "Kodik".into(), ..Default::default() };
    for (quality, list) in links {
        let Some(src) = list.get(0).and_then(|e| e.get("src")).and_then(Value::as_str) else { continue };
        let Some(decoded) = decode_kodik_url(src) else { continue };
        let mut link = absolutize(url, &decoded);
        if !link.ends_with(".m3u8") && link.contains(":hls:manifest.m3u8") {
            // формат NAME.mp4:hls:manifest.m3u8 — валидный HLS-манифест
            link = link.to_string();
        }
        media.variants.push(StreamVariant { label: quality.clone(), url: link });
    }
    media.headers = vec![("Referer".into(), format!("{origin}/")), ("User-Agent".into(), crate::http::BROWSER_USER_AGENT.into())];
    kodik_relabel(http, &mut media);
    Ok(media)
}

/// Высоты, которые проверяются за пределами меню Kodik, по возрастанию.
const KODIK_HIDDEN_HEIGHTS: [u32; 2] = [720, 1080];

/// Kodik подписывает варианты ключами меню, а «добитое» меню часто отдаёт один и тот же файл под несколькими
/// ключами. Поэтому подпись берётся из имени файла (`…/480.mp4:hls:manifest.m3u8`), повторы отбрасываются, а затем
/// подбирается скрытое качество.
///
/// Выше лучшего варианта из меню на CDN нередко лежат настоящие `720.mp4` и `1080.mp4`. Высота подставляется в
/// ссылку лучшего варианта и проверяется запросом `HEAD` без редиректов ([`Http::probe`]): 2xx/3xx — файл есть,
/// иначе нет. Высоты идут по возрастанию, поиск останавливается на первой «дыре». Отключить: `ANILOT_KODIK_HIDDEN=0`.
fn kodik_relabel(http: &Http, media: &mut ResolvedMedia) {
    let mut variants: Vec<StreamVariant> = Vec::with_capacity(media.variants.len());
    for v in media.variants.drain(..) {
        let label = kodik_file_height(&v.url).map(|h| h.to_string()).unwrap_or(v.label);
        if variants.iter().any(|o| o.url == v.url || o.label == label) {
            continue;
        }
        variants.push(StreamVariant { label, url: v.url });
    }
    media.variants = variants;
    if std::env::var("ANILOT_KODIK_HIDDEN").is_ok_and(|v| v.trim() == "0") {
        return;
    }
    let Some(best) = media.variants.iter().max_by_key(|v| quality_value(&v.label)).cloned() else { return };
    let best_height = quality_value(&best.label);
    let mut found: Vec<StreamVariant> = Vec::new();
    {
        let headers = media.header_refs();
        for height in KODIK_HIDDEN_HEIGHTS.into_iter().filter(|h| (*h as i32) > best_height) {
            let Some(candidate) = kodik_quality_url(&best.url, height) else { break };
            if media.variants.iter().any(|v| v.url == candidate) {
                continue;
            }
            match http.probe(&candidate, &headers) {
                Ok(status) if (200..400).contains(&status) => found.push(StreamVariant { label: height.to_string(), url: candidate }),
                _ => break,
            }
        }
    }
    media.variants.extend(found);
}

/// Высота из имени файла в ссылке Kodik: `…/480.mp4:hls:manifest.m3u8` → 480.
fn kodik_file_height(url: &str) -> Option<u32> {
    static FILE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"/(\d{3,4})\.mp4").unwrap());
    FILE.captures(url)?[1].parse().ok()
}

#[cfg(test)]
mod kodik_relabel_tests {
    use super::*;

    #[test]
    fn height_is_read_from_file_name() {
        assert_eq!(kodik_file_height("//cdn.example/a/b/480.mp4:hls:manifest.m3u8"), Some(480));
        assert_eq!(kodik_file_height("https://cdn.example/a/b/manifest.m3u8"), None);
    }

    #[test]
    fn quality_url_swaps_only_the_height() {
        let url = "https://cdn.example/a/b/720.mp4:hls:manifest.m3u8";
        assert_eq!(kodik_quality_url(url, 1080).as_deref(), Some("https://cdn.example/a/b/1080.mp4:hls:manifest.m3u8"));
        assert_eq!(kodik_quality_url(url, 720), None);
    }
}

/// Та же ссылка Kodik для другого качества: `…/720.mp4:hls:manifest.m3u8` → `…/1080.mp4:hls:manifest.m3u8`.
pub fn kodik_quality_url(url: &str, height: u32) -> Option<String> {
    static FILE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"/(\d{3,4})\.mp4").unwrap());
    let current: u32 = FILE.captures(url)?[1].parse().ok()?;
    (current != height).then(|| FILE.replace(url, format!("/{height}.mp4").as_str()).into_owned())
}

// ───────────────────────── Libria / AniLiberty ─────────────────────────

fn first_match(re: &str, text: &str) -> Option<String> {
    Regex::new(re).ok()?.captures(text).map(|c| c[1].to_string())
}

/// Зеркала API Libria / AniLiberty. Часть доменов бывает недоступна у провайдера или за Cloudflare-капчей.
pub(crate) const LIBRIA_API: [&str; 3] =
    ["https://aniliberty.top/api/v1", "https://anilibria.top/api/v1", "https://api.anilibria.app/api/v1"];

/// Поля, которые нужны разбору: ответ целиком (описание, торренты, участники…) на длинных тайтлах весит сотни килобайт,
/// а на мобильной сети это главная причина таймаутов.
const LIBRIA_FIELDS: &str = "id,is_blocked_by_geo,is_blocked_by_copyrights,episodes.ordinal,episodes.opening,\
episodes.ending,episodes.hls_480,episodes.hls_720,episodes.hls_1080";

/// Libria: API и страница плеера Anixart запрашиваются **параллельно** — побеждает первый удачный ответ.
/// Так серия открывается, даже если один из доменов недоступен (мобильные сети, DPI, Cloudflare).
fn resolve_libria(http: &Http, target: &str) -> Result<ResolvedMedia> {
    let numeric_id = first_match(r"[?&]id=(\d+)", target);
    let release_key = numeric_id
        .clone()
        .or_else(|| first_match(r"/release/([a-z0-9_-]+)", target))
        .ok_or_else(|| Error::msg("Libria: не удалось определить релиз из ссылки"))?;
    let episode_number: f64 = first_match(r"[?&]ep=(\d+)", target).and_then(|e| e.parse().ok()).unwrap_or(1.0);

    let (tx, rx) = std::sync::mpsc::channel::<(&'static str, Result<ResolvedMedia>)>();
    let mut pending = 1;
    {
        let (http, tx, key) = (http.clone(), tx.clone(), release_key.clone());
        std::thread::spawn(move || {
            let _ = tx.send(("API", libria_from_api(&http, &key, episode_number)));
        });
    }
    if let Some(id) = numeric_id {
        pending += 1;
        let (http, tx, target) = (http.clone(), tx.clone(), target.to_string());
        std::thread::spawn(move || {
            let _ = tx.send(("страница плеера", libria_from_iframe(&http, &target, &id, episode_number)));
        });
    }
    drop(tx);

    let mut errors = Vec::new();
    while pending > 0 {
        pending -= 1;
        match rx.recv() {
            Ok((_, Ok(media))) => return Ok(media),
            Ok((name, Err(e))) => errors.push(format!("{name}: {e}")),
            Err(_) => break,
        }
    }
    Err(Error::msg(format!("Libria недоступна ({})", errors.join("; "))))
}

fn libria_from_api(http: &Http, release_key: &str, episode_number: f64) -> Result<ResolvedMedia> {
    let headers = [("Accept", "application/json"), ("User-Agent", crate::http::BROWSER_USER_AGENT)];
    let mut last = Error::msg("API недоступно");
    for base in LIBRIA_API {
        // Сначала короткий ответ; если зеркало не знает `include` — полный.
        for query in [format!("?include={LIBRIA_FIELDS}"), String::new()] {
            let url = format!("{base}/anime/releases/{release_key}{query}");
            match http.get(&url, &headers) {
                Ok(resp) if resp.ok() => match resp.json::<Value>() {
                    Ok(v) if v.get("episodes").and_then(Value::as_array).is_some_and(|e| !e.is_empty()) => {
                        match libria_media(&v, episode_number) {
                            Ok(m) => return Ok(m),
                            Err(e) => last = e,
                        }
                    }
                    Ok(_) => last = Error::msg("в ответе нет списка серий"),
                    Err(e) => last = e,
                },
                Ok(resp) => last = Error::Status(resp.status),
                // Сеть до зеркала не работает — повтор с другим набором полей не поможет.
                Err(e) => {
                    last = e;
                    break;
                }
            }
        }
    }
    Err(last)
}

fn libria_media(release: &Value, episode_number: f64) -> Result<ResolvedMedia> {
    let episodes = release
        .get("episodes")
        .and_then(Value::as_array)
        .filter(|e| !e.is_empty())
        .ok_or_else(|| Error::msg("в ответе нет списка серий"))?;
    let chosen = episodes
        .iter()
        .find(|e| e.get("ordinal").and_then(Value::as_f64) == Some(episode_number))
        .or_else(|| episodes.get((episode_number as usize).saturating_sub(1)))
        .ok_or_else(|| Error::msg(format!("серия {episode_number} не найдена")))?;

    let mut markers = SkipMarkers::default();
    for (name, slot) in [("opening", &mut markers.opening), ("ending", &mut markers.ending)] {
        if let Some(m) = chosen.get(name) {
            if let (Some(a), Some(b)) =
                (m.get("start").and_then(Value::as_f64), m.get("stop").and_then(Value::as_f64))
            {
                if b > a {
                    *slot = Some((a, b));
                }
            }
        }
    }

    let mut media = ResolvedMedia { provider: "Libria".into(), ..Default::default() };
    for key in ["hls_480", "hls_720", "hls_1080"] {
        let Some(link) = chosen.get(key).and_then(Value::as_str).filter(|l| !l.is_empty()) else { continue };
        media.variants.push(StreamVariant {
            label: key[4..].to_string(),
            url: absolutize("https://aniliberty.top", link),
        });
    }
    if media.variants.is_empty() {
        let blocked = release.get("is_blocked_by_geo").and_then(Value::as_bool).unwrap_or(false)
            || release.get("is_blocked_by_copyrights").and_then(Value::as_bool).unwrap_or(false);
        return Err(Error::msg(if blocked {
            "релиз заблокирован правообладателем или по региону"
        } else {
            "у серии нет HLS-ссылок"
        }));
    }
    media.markers = Some(markers).filter(|m| !m.is_empty());
    Ok(media)
}

/// Запасной путь: страница плеера Anixart (`anixart.libria.fun/public/iframe.php`) отдаёт конфигурацию PlayerJS
/// со ссылками на все серии: `file:[{"id":"s1","skip":"54-142","file":"[480p]https://…m3u8,[720p]https://…m3u8"},…]`.
fn libria_from_iframe(http: &Http, target: &str, release_id: &str, episode_number: f64) -> Result<ResolvedMedia> {
    static PLAYER_FILE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"file\s*:\s*(\[\s*\{)").unwrap());
    static TRACK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\[(\d{3,4})p?\]\s*(.+)$").unwrap());

    let ep = episode_number.max(1.0) as u32;
    let mut pages = Vec::new();
    if target.contains("/public/iframe.php") {
        pages.push(target.to_string());
    }
    // Без подписи (`d`, `s`, `ip`) страница тоже отвечает.
    pages.push(format!("https://anixart.libria.fun/public/iframe.php?id={release_id}&ep={ep}"));

    let headers = [("Referer", "https://anixart.tv/"), ("User-Agent", crate::http::BROWSER_USER_AGENT)];
    let mut last = Error::msg("страница плеера недоступна");
    for page in pages {
        let html = match http.get(&page, &headers) {
            Ok(r) if r.ok() => r.text(),
            Ok(r) => {
                last = Error::Status(r.status);
                continue;
            }
            Err(e) => {
                last = e;
                continue;
            }
        };
        let Some(start) = PLAYER_FILE.captures(&html).and_then(|c| c.get(1)).map(|m| m.start()) else {
            last = Error::msg("в странице нет конфигурации плеера");
            continue;
        };
        let list = match serde_json::Deserializer::from_str(&html[start..]).into_iter::<Value>().next() {
            Some(Ok(Value::Array(list))) if !list.is_empty() => list,
            _ => {
                last = Error::msg("не удалось разобрать список серий плеера");
                continue;
            }
        };
        let wanted = format!("s{ep}");
        let item = list
            .iter()
            .find(|i| i.get("id").and_then(Value::as_str) == Some(wanted.as_str()))
            .or_else(|| list.get(ep as usize - 1))
            .ok_or_else(|| Error::msg(format!("серия {ep} не найдена")))?;

        let mut media = ResolvedMedia { provider: "Libria".into(), ..Default::default() };
        let files = item.get("file").and_then(Value::as_str).unwrap_or_default().replace("\\/", "/");
        for part in files.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            let (label, link) = match TRACK.captures(part) {
                Some(c) => (c[1].to_string(), c[2].trim().to_string()),
                None => (label_from_url(part), part.to_string()),
            };
            media.variants.push(StreamVariant { label, url: absolutize("https://anixart.libria.fun", &link) });
        }
        if media.variants.is_empty() {
            last = Error::msg("у серии нет ссылок на поток");
            continue;
        }
        // «54-142» — интервал опенинга в секундах.
        if let Some((a, b)) = item.get("skip").and_then(Value::as_str).and_then(|s| s.split_once('-')) {
            if let (Ok(a), Ok(b)) = (a.trim().parse::<f64>(), b.trim().parse::<f64>()) {
                if b > a {
                    media.markers = Some(SkipMarkers { opening: Some((a, b)), ..Default::default() });
                }
            }
        }
        return Ok(media);
    }
    Err(last)
}

// ───────────────────────── Sibnet ─────────────────────────

fn resolve_sibnet(http: &Http, url: &str) -> Result<ResolvedMedia> {
    let video_id = first_match(r"videoid=(\d+)", url)
        .or_else(|| first_match(r"/video(\d+)", url))
        .or_else(|| first_match(r"/(\d{4,})", url));
    let shell = match &video_id {
        Some(id) => format!("https://video.sibnet.ru/shell.php?videoid={id}"),
        None => url.to_string(),
    };
    let headers = [("Referer", "https://video.sibnet.ru/"), ("User-Agent", crate::http::BROWSER_USER_AGENT)];
    let resp = http.get_retry(&shell, &headers, 3)?;
    if !resp.ok() {
        return Err(Error::Status(resp.status));
    }
    let html = resp.text();
    let src = first_match(r#"player\.src\(\s*\[\s*\{\s*src\s*:\s*["']([^"']+)["']"#, &html)
        .or_else(|| first_match(r#"["'](/v/[^"']+\.mp4[^"']*)["']"#, &html))
        .ok_or_else(|| Error::msg("Sibnet: ссылка на видео не найдена"))?;
    let mut media = ResolvedMedia { provider: "Sibnet".into(), ..Default::default() };
    media.variants.push(StreamVariant { label: "auto".into(), url: absolutize("https://video.sibnet.ru", &src) });
    media.headers = vec![
        ("Referer".into(), shell),
        ("User-Agent".into(), crate::http::BROWSER_USER_AGENT.into()),
    ];
    media.subtitles = subtitles::find_tracks(&html, "https://video.sibnet.ru/");
    Ok(media)
}

// ───────────────────────── Универсальный разбор страницы ─────────────────────────

fn resolve_generic(http: &Http, url: &str) -> Result<ResolvedMedia> {
    static BRACKET: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"\[(\d{3,4})p?\]\s*((?:https?:)?//[^,\s"'<>\]]+)"#).unwrap()
    });
    static KEYED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#""(?:hls_)?(2160|1440|1080|720|480|360|fhd|hd|sd)"\s*:\s*"((?:https?:)?//[^"]+)""#).unwrap()
    });
    static BARE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"((?:https?:)?//[^"'\s<>\\]+?\.(?:m3u8|mp4)[^"'\s<>\\]*)"#).unwrap()
    });

    let referer = format!("{}/", url.split('/').take(3).collect::<Vec<_>>().join("/"));
    let headers = [("Referer", referer.as_str()), ("User-Agent", crate::http::BROWSER_USER_AGENT)];
    let resp = http.get_retry(url, &headers, 3)?;
    if !resp.ok() {
        return Err(Error::Status(resp.status));
    }
    let html = resp.text().replace("\\/", "/");
    let quality_from_key = |k: &str| match k {
        "fhd" => "1080".to_string(),
        "hd" => "720".to_string(),
        "sd" => "480".to_string(),
        other => other.to_string(),
    };

    let mut media = ResolvedMedia { provider: "Web".into(), ..Default::default() };
    let mut add = |label: String, link: &str| {
        let link = absolutize(url, link);
        if !media.variants.iter().any(|v| v.label == label || v.url == link) {
            media.variants.push(StreamVariant { label, url: link });
        }
    };
    for m in BRACKET.captures_iter(&html) {
        add(m[1].to_string(), &m[2]);
    }
    for m in KEYED.captures_iter(&html) {
        add(quality_from_key(&m[1]), &m[2]);
    }
    let mut idx = 0;
    for m in BARE.captures_iter(&html) {
        let l = label_from_url(&m[1]);
        add(if l == "auto" { idx += 1; format!("auto{idx}") } else { l }, &m[1]);
    }
    media.headers = vec![("Referer".into(), referer), ("User-Agent".into(), crate::http::BROWSER_USER_AGENT.into())];
    media.subtitles = subtitles::find_tracks(&html, url);
    if media.variants.is_empty() {
        let compact: String = html.split_whitespace().collect::<Vec<_>>().join(" ");
        let head: String = compact.chars().take(300).collect();
        return Err(Error::msg(format!("в странице нет ссылок на видео ({} байт): {head}", html.len())));
    }
    Ok(media)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stream_always_gets_user_agent() {
        let mut m = ResolvedMedia::default();
        ensure_user_agent(&mut m);
        assert_eq!(m.headers, vec![("User-Agent".to_string(), crate::http::BROWSER_USER_AGENT.to_string())]);

        let mut own = ResolvedMedia { headers: vec![("user-agent".into(), "Custom/1".into())], ..Default::default() };
        ensure_user_agent(&mut own);
        assert_eq!(own.headers, vec![("user-agent".to_string(), "Custom/1".to_string())]);

        let mut empty = ResolvedMedia { headers: vec![("User-Agent".into(), " ".into())], ..Default::default() };
        ensure_user_agent(&mut empty);
        assert_eq!(empty.headers.len(), 1);
        assert_eq!(empty.headers[0].1, crate::http::BROWSER_USER_AGENT);
    }

    #[test]
    fn kodik_hidden_quality_url() {
        let url = "https://cloud.kodik-storage.com/useruploads/abc/def/720.mp4:hls:manifest.m3u8";
        assert_eq!(
            kodik_quality_url(url, 1080).as_deref(),
            Some("https://cloud.kodik-storage.com/useruploads/abc/def/1080.mp4:hls:manifest.m3u8")
        );
        assert_eq!(kodik_quality_url("https://x/1080.mp4:hls:manifest.m3u8", 1080), None);
        assert_eq!(kodik_quality_url("https://x/master.m3u8", 1080), None);
    }

    #[test]
    fn kodik_decoding_roundtrip() {
        let plain = "//cloud.kodik-storage.com/useruploads/abc/720.mp4:hls:manifest.m3u8";
        let b64 = base64::engine::general_purpose::STANDARD.encode(plain);
        // шифруем сдвигом 7 (обратный сдвиг при расшифровке — 19)
        let encoded = caesar(&b64, 7);
        assert_eq!(decode_kodik_url(&encoded).as_deref(), Some(plain));
        assert_eq!(decode_kodik_url("https://x/y.m3u8").as_deref(), Some("https://x/y.m3u8"));
    }

    #[test]
    fn picks_4k_when_available() {
        let m = ResolvedMedia {
            variants: ["2160", "1080", "720"]
                .iter()
                .map(|l| StreamVariant { label: l.to_string(), url: format!("https://x/{l}") })
                .collect(),
            ..Default::default()
        };
        assert_eq!(m.pick("2160").unwrap().label, "2160");
        assert_eq!(m.pick("1440").unwrap().label, "1080");
        assert_eq!(m.pick("auto").unwrap().label, "2160");
    }

    #[test]
    fn picks_closest_quality() {
        let m = ResolvedMedia {
            variants: ["1080", "720", "480"]
                .iter()
                .map(|q| StreamVariant { label: q.to_string(), url: format!("u{q}") })
                .collect(),
            ..Default::default()
        };
        assert_eq!(m.pick("720").unwrap().label, "720");
        assert_eq!(m.pick("600").unwrap().label, "480");
        assert_eq!(m.pick("auto").unwrap().label, "1080");
    }

    #[test]
    fn media_url_detection() {
        assert!(is_media_url("https://a/b/c.m3u8?x=1"));
        assert!(!is_media_url("https://a/b/c.html"));
    }

    #[test]
    fn libria_picks_episode_from_api_json() {
        let v: Value = serde_json::json!({
            "is_blocked_by_geo": false,
            "episodes": [
                {"ordinal": 1, "hls_480": "https://c/1/480.m3u8", "hls_720": "https://c/1/720.m3u8", "hls_1080": null,
                 "opening": {"start": 10.0, "stop": 90.0}, "ending": {"start": null, "stop": null}},
                {"ordinal": 2, "hls_480": "//c/2/480.m3u8", "hls_720": null, "hls_1080": null}
            ]
        });
        let m = libria_media(&v, 1.0).unwrap();
        assert_eq!(m.variants.len(), 2);
        assert_eq!(m.markers.unwrap().opening, Some((10.0, 90.0)));
        let m2 = libria_media(&v, 2.0).unwrap();
        assert_eq!(m2.variants[0].url, "https://c/2/480.m3u8");
        assert!(libria_media(&serde_json::json!({"episodes": [{"ordinal": 1}]}), 1.0).is_err());
    }

    /// Живой запрос к странице плеера Anixart: `cargo test -p anilot-core --lib live_libria -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn live_libria_iframe() {
        let http = Http::with_timeouts(8, 45);
        let m = libria_from_iframe(&http, "https://anixart.libria.fun/public/iframe.php?id=8460&ep=2", "8460", 2.0).unwrap();
        println!("{m:?}");
        assert!(m.variants.iter().all(|v| v.url.contains("/8460/2/")));
        assert!(m.markers.is_some());
    }

    #[test]
    fn unquotes_ref() {
        assert_eq!(unquote("https%3A%2F%2Fanimego.org%2F"), "https://animego.org/");
    }
}
