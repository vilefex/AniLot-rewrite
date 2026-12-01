//! Разбор видеоисточников. По ссылке на серию (`Episode::url`) получаем прямые
//! потоки по качествам, нужные заголовки, внешние субтитры и (если источник отдаёт)
//! метки опенинга/эндинга.

use crate::aniskip::SkipMarkers;
use crate::hls;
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

    let mut media = if host.contains("kodik") || host.contains("aniqit") {
        resolve_kodik(http, &url)?
    } else if host.contains("libria") || host.contains("liberty") {
        resolve_libria(http, &url)?
    } else if host.contains("sibnet.ru") {
        resolve_sibnet(http, &url)?
    } else if is_media_url(&url) {
        let mut m = ResolvedMedia { provider: host.clone(), ..Default::default() };
        m.variants.push(StreamVariant { label: label_from_url(&url), url: url.clone() });
        m
    } else {
        resolve_generic(http, &url)?
    };
    expand_master_playlists(http, &mut media);
    sort_variants(&mut media.variants);
    if media.variants.is_empty() {
        return Err(Error::msg("источник не отдал ни одного потока"));
    }
    Ok(media)
}

pub fn is_media_url(url: &str) -> bool {
    let path = url.split(['?', '#']).next().unwrap_or(url).to_lowercase();
    [".m3u8", ".mp4", ".mkv", ".webm", ".mov"].iter().any(|e| path.ends_with(e))
}

fn label_from_url(url: &str) -> String {
    static Q: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(1080|720|480|360|240)").unwrap());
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
    Ok(media)
}

// ───────────────────────── Libria / AniLiberty ─────────────────────────

fn first_match(re: &str, text: &str) -> Option<String> {
    Regex::new(re).ok()?.captures(text).map(|c| c[1].to_string())
}

fn resolve_libria(http: &Http, target: &str) -> Result<ResolvedMedia> {
    let release_key = first_match(r"[?&]id=(\d+)", target)
        .or_else(|| first_match(r"/release/([a-z0-9_-]+)", target))
        .ok_or_else(|| Error::msg("Libria: не удалось определить релиз из ссылки"))?;
    let episode_number: f64 = first_match(r"[?&]ep=(\d+)", target).and_then(|e| e.parse().ok()).unwrap_or(1.0);

    let mut release: Option<Value> = None;
    for base in ["https://aniliberty.top/api/v1", "https://anilibria.top/api/v1"] {
        let url = format!("{base}/anime/releases/{release_key}");
        if let Ok(resp) = http.get_retry(&url, &[("Accept", "application/json")], 2) {
            if resp.ok() {
                if let Ok(v) = resp.json::<Value>() {
                    release = Some(v);
                    break;
                }
            }
        }
    }
    let release = release.ok_or_else(|| Error::msg("Libria: API недоступно"))?;
    let episodes = release
        .get("episodes")
        .and_then(Value::as_array)
        .filter(|e| !e.is_empty())
        .ok_or_else(|| Error::msg("Libria: в ответе нет списка серий"))?;
    let chosen = episodes
        .iter()
        .find(|e| e.get("ordinal").and_then(Value::as_f64) == Some(episode_number))
        .or_else(|| episodes.get((episode_number as usize).saturating_sub(1)))
        .ok_or_else(|| Error::msg(format!("Libria: серия {episode_number} не найдена")))?;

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
        return Err(Error::msg("Libria: у серии нет HLS-ссылок"));
    }
    media.markers = Some(markers).filter(|m| !m.is_empty());
    Ok(media)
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
        Regex::new(r#""(?:hls_)?(1080|720|480|360|fhd|hd|sd)"\s*:\s*"((?:https?:)?//[^"]+)""#).unwrap()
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
    fn kodik_decoding_roundtrip() {
        let plain = "//cloud.kodik-storage.com/useruploads/abc/720.mp4:hls:manifest.m3u8";
        let b64 = base64::engine::general_purpose::STANDARD.encode(plain);
        // шифруем сдвигом 7 (обратный сдвиг при расшифровке — 19)
        let encoded = caesar(&b64, 7);
        assert_eq!(decode_kodik_url(&encoded).as_deref(), Some(plain));
        assert_eq!(decode_kodik_url("https://x/y.m3u8").as_deref(), Some("https://x/y.m3u8"));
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
    fn unquotes_ref() {
        assert_eq!(unquote("https%3A%2F%2Fanimego.org%2F"), "https://animego.org/");
    }
}
