//! Резолверы дополнительных видеохостов: по ссылке на плеер получаем прямые потоки.
//!
//! Подключаются в [`crate::sources::resolve`] после Kodik / Libria / Sibnet. Список хостов:
//!
//! | Хост                                          | Как получаем поток                                   |
//! | --------------------------------------------- | ---------------------------------------------------- |
//! | Studio MIR / TSM (`studiomir.club`)           | публичный API `api.studiomir.club`                   |
//! | Rutube                                        | `play/options` → HLS-балансер                        |
//! | VK Видео                                      | анонимный токен + `video.get` (страница — запасной)  |
//! | OK.ru                                         | `data-options` страницы (MP4 по качествам, HLS)      |
//! | Mail.ru Видео                                 | `my.mail.ru/+/video/meta/{id}` + cookies             |
//! | Myvi                                          | `CreatePlayer("v=…")` на странице                    |
//! | AllVideo (`secvideo1`, `csst`, `sstrge`)      | `file:"[720p]…,[480p]…"` на странице                 |
//! | SovetRomantica                                | `"file"` — мастер-плейлист HLS                       |
//! | Collaps                                       | `hls` / `dash` / `seasons` в конфигурации плеера     |
//! | Kinescope                                     | `hls_link` на странице embed                         |
//! | Aksor (`player.aksor.tv`)                     | `api/video/{id}` → `tut-video.net`                   |
//! | CDNVideoHub / CVH (`ru.yummyani.me`)          | `plapi.cdnvideohub.com` → HLS / DASH / MP4           |
//! | AnimeLib (`api.cdnlibs.org`)                  | `api/episodes/{id}` → `video*.cdnlibs.org`           |
//! | `anilot-ext://` (внутренняя схема)            | серии AnimeVost / SameBand с несколькими качествами  |
//!
//! Alloha (`alloha.yani.tv`) отдаёт поток только внутри браузерного контекста (JS + iframe),
//! поэтому в нативном клиенте без WebView он не поддерживается.

use crate::http::{absolutize, Http, BROWSER_USER_AGENT};
use crate::sources::{ResolvedMedia, StreamVariant};
use crate::{Error, Result};
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

/// Пары «название заголовка → значение».
pub type Pairs = Vec<(String, String)>;

macro_rules! rx {
    ($pattern:expr) => {{
        static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new($pattern).unwrap());
        &*RE
    }};
}

/// Схема внутренних ссылок на серии, у которых несколько прямых файлов (см. [`ext_direct_url`]).
pub const EXT_SCHEME: &str = "anilot-ext://";

/// Публичный ключ Studio MIR (тот же, что у официального клиента Anixart).
const STUDIOMIR_API_KEY: &str = "80b2d3e9c4ff27eb2e924c4d38f7daec";
const STUDIOMIR_API: &str = "https://api.studiomir.club/api";

/// Анонимный клиент VK Видео (публичные параметры мобильного приложения).
const VK_CLIENT_ID: &str = "51552953";
const VK_CLIENT_SECRET: &str = "qgr0yWwXCrsxA1jnRtRX";
const VK_IOS_UA: &str = "com.vk.vkvideo.prod/822 (iPhone, iOS 16.7.7, iPhone10,4, Scale/2.0) SAK/1.119";

const OK_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/96.0.4664.45 Safari/537.36";

pub const ANIMELIB_UA: &str = "LibAppC/2.0.2 (Android 13; 2201116PG; POCO veux; ru) Complete/3066669";
pub const ANIMELIB_API: [&str; 2] = ["https://api.cdnlibs.org", "https://api.imglib.info"];
const ANIMELIB_VIDEO_BASE: &str = "https://video1.cdnlibs.org";
/// Префикс пути на CDN AnimeLib (вторая буква — кириллическая «а», это не опечатка).
const ANIMELIB_VIDEO_PREFIX: &str = "/.%D0%B0s";

const CVH_API: &str = "https://plapi.cdnvideohub.com/api/v1/player/sv";

// ───────────────────────── Диспетчер ─────────────────────────

/// Выбор резолвера по хосту. `None` — хост не относится к этому модулю.
pub fn resolve(http: &Http, url: &str, host: &str) -> Option<Result<ResolvedMedia>> {
    let has = |needle: &str| host.contains(needle);
    let r = if has("studiomir") {
        resolve_studiomir(http, url)
    } else if has("rutube") {
        resolve_rutube(http, url)
    } else if has("vkvideo") || host == "vk.com" || host.ends_with(".vk.com") || has("vk.ru") {
        resolve_vk(http, url)
    } else if has("ok.ru") || has("odnoklassniki") {
        resolve_ok(http, url)
    } else if has("mail.ru") {
        resolve_mailru(http, url)
    } else if has("myvi.top") || has("myvi.tv") {
        resolve_myvi(http, url)
    } else if has("secvideo1.online") || has("csst.online") || has("sstrge.online") {
        resolve_allvideo(http, url)
    } else if has("sovetromantica") {
        resolve_sovetromantica(http, url)
    } else if is_collaps_host(host) {
        resolve_collaps(http, url)
    } else if has("kinescope.io") {
        resolve_kinescope(http, url)
    } else if has("aksor.tv") {
        resolve_aksor(http, url)
    } else if has("yummyani.me") || has("cdnvideohub") {
        resolve_cvh(http, url)
    } else if (has("cdnlibs.org") || has("imglib.info")) && url.contains("/api/episodes/") {
        resolve_animelib(http, url)
    } else if has("alloha") {
        Err(Error::msg(
            "Alloha отдаёт поток только внутри браузера (JS-плеер) — выберите другой источник или внешний плеер",
        ))
    } else {
        return None;
    };
    Some(r)
}

pub fn is_collaps_host(host: &str) -> bool {
    ["collaps", "bhcesh", "delivembed"].iter().any(|h| host.contains(h))
}

// ───────────────────────── Общие помощники ─────────────────────────

fn browser_headers(referer: &str) -> Pairs {
    vec![("Referer".into(), referer.into()), ("User-Agent".into(), BROWSER_USER_AGENT.into())]
}

fn as_refs(p: &Pairs) -> Vec<(&str, &str)> {
    p.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect()
}

fn first_match(re: &Regex, text: &str) -> Option<String> {
    re.captures(text).and_then(|c| c.get(1)).map(|m| m.as_str().to_string())
}

fn query_param(url: &str, key: &str) -> Option<String> {
    url::Url::parse(url).ok()?.query_pairs().find(|(k, _)| k == key).map(|(_, v)| v.into_owned())
}

fn get_html(http: &Http, url: &str, headers: &Pairs) -> Result<String> {
    let resp = http.get_retry(url, &as_refs(headers), 2)?;
    if !resp.ok() {
        return Err(Error::Status(resp.status));
    }
    Ok(resp.text())
}

fn get_json(http: &Http, url: &str, headers: &Pairs) -> Result<Value> {
    let resp = http.get_retry(url, &as_refs(headers), 2)?;
    if !resp.ok() {
        return Err(Error::Status(resp.status));
    }
    resp.json()
}

/// Число из JSON (число или строка).
pub fn num(v: &Value) -> Option<i64> {
    v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)).or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
}

/// HTML-встраивания, а не медиафайлы: такие ссылки плееру отдавать нельзя.
pub fn is_html_player_page(url: &str) -> bool {
    let u = url.to_lowercase();
    if u.contains("sibnet.ru") && u.contains("shell.php") && u.contains("videoid=") && !u.contains("video_pid=") {
        return true;
    }
    if (u.contains("libria") || u.contains("aniliberty")) && (u.contains("iframe.php") || u.contains("/public/iframe")) {
        return !(u.contains(".m3u8") || u.contains("cache.libria.fun"));
    }
    rx!(r"(?i)youtube\.com|youtu\.be|vk\.com/video_ext|vkvideo\.ru/video_ext|rutube\.ru/play/embed|ok\.ru/videoembed|my\.mail\.ru/video/embed|myvi\.(tv|top)/embed|studiomir\.club/.*(tsmplayer|embed)|sovetromantica\.com/embed")
        .is_match(&u)
}

/// Собираем `ResolvedMedia` из пар «качество → ссылка»: отбрасываем HTML-плееры и дубли.
pub fn media_from(provider: &str, base: &str, qualities: Vec<(String, String)>, headers: Pairs) -> Result<ResolvedMedia> {
    let mut media = ResolvedMedia { provider: provider.into(), headers, ..Default::default() };
    for (label, link) in qualities {
        let link = absolutize(base, link.trim());
        if link.is_empty() || is_html_player_page(&link) || media.variants.iter().any(|v| v.url == link) {
            continue;
        }
        media.variants.push(StreamVariant { label: label.trim_end_matches('p').to_string(), url: link });
    }
    if media.variants.is_empty() {
        return Err(Error::msg(format!("{provider}: источник не отдал ни одного потока")));
    }
    Ok(media)
}

/// Разбор строки PlayerJS `[1080p]https://a,[720p]https://b` в пары «качество → ссылка».
pub fn parse_bracket_qualities(file: &str) -> Vec<(String, String)> {
    rx!(r"\[(\d{3,4})p?\]\s*([^,\[\s]+)")
        .captures_iter(&file.replace("\\/", "/"))
        .map(|c| (c[1].to_string(), c[2].to_string()))
        .collect()
}

/// Мастер-плейлист HLS без чтения: плеер сам выберет качество, а `sources::resolve` раскроет варианты.
fn single_hls(provider: &str, url: &str, headers: Pairs) -> Result<ResolvedMedia> {
    media_from(provider, url, vec![("auto".into(), url.to_string())], headers)
}

fn json_unescape(s: &str) -> String {
    s.replace("\\u0026", "&").replace("\\u002F", "/").replace("\\u002f", "/").replace("\\/", "/").replace("\\\"", "\"")
}

/// Первый JSON-массив/объект после `key:` в тексте страницы (конфигурации плееров — не валидный JSON целиком).
pub fn json_after(text: &str, key: &str) -> Option<Value> {
    let pattern = format!(r#"["']?\b{}["']?\s*:\s*([\[{{])"#, regex::escape(key));
    let re = Regex::new(&pattern).ok()?;
    let start = re.captures(text)?.get(1)?.start();
    serde_json::Deserializer::from_str(&text[start..]).into_iter::<Value>().next()?.ok()
}

fn random_uuid() -> String {
    let mut b = [0u8; 16];
    if getrandom::fill(&mut b).is_err() {
        b = *b"anilot-device-id";
    }
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

// ───────────────────────── Studio MIR / TSM ─────────────────────────

/// Серия из ответа API: «TV» предпочтительнее остальных, «TR» (трейлер) — в последнюю очередь.
pub fn studiomir_pick(body: &Value, ep: i64) -> Option<Vec<(String, String)>> {
    let list = body.get(0)?.get("players")?.get("tsm")?.as_array()?;
    let same: Vec<&Value> = list.iter().filter(|e| e.get("episode").and_then(num) == Some(ep)).collect();
    let kind = |e: &&Value| e.get("type").and_then(Value::as_str).unwrap_or_default().to_string();
    let chosen = same
        .iter()
        .find(|e| kind(e) == "TV")
        .or_else(|| same.iter().find(|e| kind(e) != "TR"))
        .or_else(|| same.first())?;
    let mut out = Vec::new();
    if let Some(hls) = chosen.get("hls").and_then(Value::as_object) {
        for q in ["2160", "1080", "720"] {
            if let Some(u) = hls.get(&format!("{q}p")).and_then(Value::as_str).filter(|u| !u.is_empty()) {
                out.push((q.to_string(), u.to_string()));
            }
        }
    }
    if out.is_empty() {
        if let Some(u) = chosen.get("url").and_then(Value::as_str).filter(|u| !u.is_empty()) {
            out.push(("720".into(), u.to_string()));
        }
    }
    Some(out).filter(|o| !o.is_empty())
}

fn resolve_studiomir(http: &Http, url: &str) -> Result<ResolvedMedia> {
    let ani = query_param(url, "ani").ok_or_else(|| Error::msg("TSM: в ссылке нет параметра ani"))?;
    let ep: i64 = query_param(url, "ep").and_then(|e| e.parse().ok()).unwrap_or(1);
    let api = format!("{STUDIOMIR_API}?ani={ani}&apikey={STUDIOMIR_API_KEY}");
    let headers = vec![
        ("User-Agent".to_string(), BROWSER_USER_AGENT.to_string()),
        ("Accept".to_string(), "application/json".to_string()),
        ("Referer".to_string(), "https://api.studiomir.club/".to_string()),
    ];
    let body = get_json(http, &api, &headers)?;
    let q = studiomir_pick(&body, ep).ok_or_else(|| Error::msg(format!("TSM: серия {ep} не найдена")))?;
    media_from("TSM", url, q, browser_headers(url))
}

// ───────────────────────── Rutube ─────────────────────────

fn resolve_rutube(http: &Http, url: &str) -> Result<ResolvedMedia> {
    let id = first_match(rx!(r"rutube\.ru/(?:play/embed|video(?:/private)?)/([0-9A-Za-z]+)"), url)
        .ok_or_else(|| Error::msg("Rutube: не найден id видео"))?;
    let headers = browser_headers("https://rutube.ru/");
    let api = format!("https://rutube.ru/api/play/options/{id}/?no_404=true&referer&pver=v2");
    let body = get_json(http, &api, &headers)?;
    let balancer = body
        .get("video_balancer")
        .and_then(|b| b.get("default").or_else(|| b.get("m3u8")))
        .and_then(Value::as_str)
        .ok_or_else(|| Error::msg("Rutube: нет video_balancer (видео закрыто или удалено)"))?;
    single_hls("Rutube", balancer, headers)
}

// ───────────────────────── VK Видео ─────────────────────────

/// Прямые потоки из `files` ответа `video.get`: HLS-мастер и MP4 по качествам.
pub fn vk_files(files: &Value) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for h in ["2160", "1440", "1080", "720", "480", "360", "240"] {
        if let Some(u) = files.get(format!("mp4_{h}")).and_then(Value::as_str).filter(|u| !u.is_empty()) {
            out.push((h.to_string(), u.to_string()));
        }
    }
    if out.is_empty() {
        for key in ["hls", "hls_ondemand", "dash_sep"] {
            if let Some(u) = files.get(key).and_then(Value::as_str).filter(|u| u.contains(".m3u8")) {
                out.push(("auto".into(), u.to_string()));
                break;
            }
        }
    }
    out
}

fn vk_from_api(http: &Http, oid: &str, id: &str, hash: &str) -> Result<Vec<(String, String)>> {
    let device = random_uuid();
    let token_url = format!(
        "https://oauth.vk.com/oauth/get_anonym_token?client_id={VK_CLIENT_ID}&client_secret={VK_CLIENT_SECRET}&device_id={device}"
    );
    let ios = vec![("User-Agent".to_string(), VK_IOS_UA.to_string())];
    let token = get_json(http, &token_url, &ios)?
        .get("token")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| Error::msg("VK: не выдан анонимный токен"))?;
    let videos = format!("{oid}_{id}_{hash}");
    let form = [
        ("anonymous_token", token.as_str()),
        ("device_id", device.as_str()),
        ("lang", "en"),
        ("v", "5.244"),
        ("videos", videos.as_str()),
    ];
    let resp = http.post_form("https://api.vk.com/method/video.get", &form, &[("User-Agent", VK_IOS_UA)])?;
    if !resp.ok() {
        return Err(Error::Status(resp.status));
    }
    let v: Value = resp.json()?;
    let files = v
        .pointer("/response/items/0/files")
        .ok_or_else(|| Error::msg("VK: видео недоступно (удалено или закрыто)"))?;
    Ok(vk_files(files))
}

/// Запасной путь: страница `video_ext.php` содержит `"url720":"…"` и `"hls":"…"`.
pub fn vk_from_page_html(html: &str) -> Vec<(String, String)> {
    let html = json_unescape(html);
    let mut out: Vec<(String, String)> = rx!(r#""url(\d{3,4})"\s*:\s*"(https?://[^"]+)""#)
        .captures_iter(&html)
        .map(|c| (c[1].to_string(), c[2].to_string()))
        .collect();
    if out.is_empty() {
        if let Some(h) = first_match(rx!(r#""hls"\s*:\s*"(https?://[^"]+)""#), &html) {
            out.push(("auto".into(), h));
        }
    }
    out
}

fn resolve_vk(http: &Http, url: &str) -> Result<ResolvedMedia> {
    let part = |re: &Regex| first_match(re, url);
    let oid = part(rx!(r"[?&]oid=(-?\d+)"));
    let id = part(rx!(r"[?&]id=(-?\d+)"));
    let hash = part(rx!(r"[?&]hash=(\w+)"));
    let (Some(oid), Some(id)) = (oid, id) else {
        return Err(Error::msg("VK: в ссылке нет oid/id"));
    };
    let mut files = match &hash {
        Some(h) => vk_from_api(http, &oid, &id, h).unwrap_or_default(),
        None => Vec::new(),
    };
    if files.is_empty() {
        let html = get_html(http, url, &browser_headers("https://vk.com/"))?;
        files = vk_from_page_html(&html);
    }
    media_from("VK", url, files, browser_headers(url))
}

// ───────────────────────── OK.ru ─────────────────────────

fn ok_unescape(s: &str) -> String {
    s.replace("&quot;", "\"")
        .replace("&amp;", "&")
        .replace("\\\"", "\"")
        .replace("\\\\", "\\")
        .replace("\\u0026", "&")
        .replace("\\&", "&")
        .replace("\\/", "/")
}

fn ok_quality(name: &str) -> Option<&'static str> {
    Some(match name {
        "ultra" => "2160",
        "quad" => "1440",
        "full" => "1080",
        "hd" => "720",
        "sd" => "480",
        "low" => "360",
        "lowest" => "240",
        _ => return None,
    })
}

/// Качества и HLS-манифест из `data-options` страницы OK.
pub fn ok_extract(html: &str) -> Vec<(String, String)> {
    let Some(raw) = first_match(rx!(r#"data-options="([^"]*)""#), html) else { return Vec::new() };
    let json = ok_unescape(&raw);
    if json.contains("\"is_live\":true") || json.contains("\"isLive\":true") {
        return Vec::new();
    }
    let mut out: Vec<(String, String)> = Vec::new();
    for c in rx!(r#""name":"(\w+)"[^{}]{0,240}?"url":"(https?:[^"]+)""#).captures_iter(&json) {
        let Some(q) = ok_quality(&c[1]) else { continue };
        let u = c[2].to_string();
        if u.contains("disallowed") || out.iter().any(|(l, _)| l == q) {
            continue;
        }
        out.push((q.to_string(), u));
    }
    if out.is_empty() {
        if let Some(h) = first_match(rx!(r#""(?:hlsManifestUrl|hlsMasterPlaylistUrl)":"(https?:[^"]+)""#), &json) {
            out.push(("auto".into(), h));
        } else if let Some(h) = first_match(rx!(r#"(https?:[^"\s]+video\.m3u8[^"\s]*)"#), &json) {
            out.push(("auto".into(), h));
        }
    }
    out
}

fn resolve_ok(http: &Http, url: &str) -> Result<ResolvedMedia> {
    let headers = vec![
        ("User-Agent".to_string(), OK_USER_AGENT.to_string()),
        ("Referer".to_string(), "https://ok.ru/".to_string()),
    ];
    let html = get_html(http, url, &headers)?;
    let q = ok_extract(&html);
    if q.is_empty() {
        return Err(Error::msg("OK: видео недоступно или это прямой эфир"));
    }
    media_from(
        "OK",
        url,
        q,
        vec![("Referer".into(), url.into()), ("User-Agent".into(), OK_USER_AGENT.into())],
    )
}

// ───────────────────────── Mail.ru ─────────────────────────

/// Список `videos` из ответа `video/meta`: ключ вида «1080p» → ссылка.
pub fn mailru_videos(body: &Value) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for v in body.get("videos").and_then(Value::as_array).into_iter().flatten() {
        let key = v.get("key").and_then(Value::as_str).unwrap_or_default();
        let Some(url) = v.get("url").and_then(Value::as_str).filter(|u| !u.is_empty()) else { continue };
        if let Some(q) = ["1080", "720", "480", "360"].into_iter().find(|q| key.contains(q)) {
            out.push((q.to_string(), url.to_string()));
        }
    }
    out
}

fn resolve_mailru(http: &Http, url: &str) -> Result<ResolvedMedia> {
    let id = first_match(rx!(r"embed/(\d+)"), url).ok_or_else(|| Error::msg("Mail.ru: не найден id видео"))?;
    let headers = vec![
        ("User-Agent".to_string(), BROWSER_USER_AGENT.to_string()),
        ("Accept".to_string(), "application/json,text/plain,*/*".to_string()),
        ("Referer".to_string(), url.to_string()),
    ];
    let resp = http.get_retry(&format!("https://my.mail.ru/+/video/meta/{id}"), &as_refs(&headers), 2)?;
    if !resp.ok() {
        return Err(Error::Status(resp.status));
    }
    let cookie = resp.set_cookies.join("; ");
    let body: Value = resp.json()?;
    let mut h = browser_headers("https://my.mail.ru/");
    if !cookie.is_empty() {
        h.push(("Cookie".into(), cookie));
    }
    media_from("Mail.ru", url, mailru_videos(&body), h)
}

// ───────────────────────── Myvi ─────────────────────────

fn resolve_myvi(http: &Http, url: &str) -> Result<ResolvedMedia> {
    let html = get_html(http, url, &browser_headers("https://www.myvi.top/"))?;
    let raw = first_match(rx!(r#"CreatePlayer\("v=(.*?)(?:\\u0026|&)"#), &html)
        .ok_or_else(|| Error::msg("Myvi: ссылка на видео не найдена"))?;
    let decoded = url::form_urlencoded::parse(format!("x={raw}").as_bytes())
        .next()
        .map(|(_, v)| v.into_owned())
        .unwrap_or(raw);
    let label = if decoded.contains(".m3u8") { "auto" } else { "720" };
    media_from("Myvi", url, vec![(label.into(), decoded)], browser_headers(url))
}

// ───────────────────────── AllVideo ─────────────────────────

fn resolve_allvideo(http: &Http, url: &str) -> Result<ResolvedMedia> {
    let html = get_html(http, url, &browser_headers(url))?;
    let file = first_match(rx!(r#"file\s*:\s*"(.*?)""#), &html)
        .ok_or_else(|| Error::msg("AllVideo: в странице нет file"))?;
    let mut q = parse_bracket_qualities(&file);
    if q.is_empty() {
        q.push(("720".into(), file));
    }
    media_from("AllVideo", url, q, browser_headers(url))
}

// ───────────────────────── SovetRomantica ─────────────────────────

fn resolve_sovetromantica(http: &Http, url: &str) -> Result<ResolvedMedia> {
    let html = get_html(http, url, &browser_headers("https://sovetromantica.com/"))?;
    let file = first_match(rx!(r#""file"\s*:\s*"(.*?)""#), &html)
        .ok_or_else(|| Error::msg("SovetRomantica: в странице нет file"))?
        .replace("\\\"", "\"");
    single_hls("SovetRomantica", &absolutize(url, &file), browser_headers("https://sovetromantica.com/"))
}

// ───────────────────────── Collaps ─────────────────────────

/// Поток из конфигурации плеера Collaps. Для сериалов выбирается серия из `seasons` по `season`/`episode` в ссылке.
pub fn collaps_extract(html: &str, season: i64, episode: i64) -> Vec<(String, String)> {
    let html = html.replace("\\/", "/");
    let pick = |v: &Value| -> Vec<(String, String)> {
        let mut out = Vec::new();
        for key in ["hls", "dash", "mpd", "mpeg", "mp4"] {
            if let Some(u) = v.get(key).and_then(Value::as_str).filter(|u| u.starts_with("http") || u.starts_with("//")) {
                out.push((if key == "hls" { "auto".to_string() } else { key.to_string() }, u.to_string()));
                if key == "hls" {
                    return out;
                }
            }
        }
        out
    };
    if let Some(Value::Array(seasons)) = json_after(&html, "seasons") {
        let ep_of = |s: &Value| -> Option<Vec<(String, String)>> {
            let eps = s.get("episodes")?.as_array()?;
            let e = eps.iter().find(|e| e.get("episode").and_then(num) == Some(episode)).or_else(|| eps.first())?;
            Some(pick(e))
        };
        let s = seasons.iter().find(|s| s.get("season").and_then(num) == Some(season)).or_else(|| seasons.first());
        if let Some(found) = s.and_then(ep_of).filter(|f| !f.is_empty()) {
            return found;
        }
    }
    let mut out = Vec::new();
    if let Some(h) = first_match(rx!(r#"["']?\bhls["']?\s*:\s*["'](https?://[^"']+)["']"#), &html) {
        out.push(("auto".to_string(), h));
    } else if let Some(d) = first_match(rx!(r#"["']?\b(?:dash|mpd)["']?\s*:\s*["'](https?://[^"']+)["']"#), &html) {
        out.push(("dash".to_string(), d));
    }
    out
}

fn resolve_collaps(http: &Http, url: &str) -> Result<ResolvedMedia> {
    let season = query_param(url, "season").and_then(|s| s.parse().ok()).unwrap_or(1);
    let episode = query_param(url, "episode").or_else(|| query_param(url, "ep")).and_then(|s| s.parse().ok()).unwrap_or(1);
    let html = get_html(http, url, &browser_headers("https://anixart.tv/"))?;
    let origin = format!("{}/", url.split('/').take(3).collect::<Vec<_>>().join("/"));
    let q = collaps_extract(&html, season, episode);
    if q.is_empty() {
        return Err(Error::msg("Collaps: в плеере нет ссылок на поток"));
    }
    media_from("Collaps", url, q, browser_headers(&origin))
}

// ───────────────────────── Kinescope ─────────────────────────

fn resolve_kinescope(http: &Http, url: &str) -> Result<ResolvedMedia> {
    let id = first_match(rx!(r"kinescope\.io/(?:embed/)?([0-9A-Za-z]{10,})"), url)
        .ok_or_else(|| Error::msg("Kinescope: не найден id видео"))?;
    let headers = browser_headers("https://anixart.tv/");
    let html = get_html(http, &format!("https://kinescope.io/embed/{id}"), &headers).unwrap_or_default();
    let html = json_unescape(&html);
    let master = first_match(rx!(r#""hls_link"\s*:\s*"(https?://[^"]+)""#), &html)
        .or_else(|| first_match(rx!(r#"(https?://[^"'\s]+master\.m3u8[^"'\s]*)"#), &html))
        .unwrap_or_else(|| format!("https://kinescope.io/{id}/master.m3u8"));
    single_hls("Kinescope", &master, headers)
}

// ───────────────────────── Aksor ─────────────────────────

/// Качества плеера Aksor; допускаются только ссылки `tut-video.net`.
pub fn aksor_qualities(data: &Value) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (key, h) in [("q4k", "2160"), ("q2k", "1440"), ("q1080", "1080"), ("q720", "720"), ("q480", "480"), ("q360", "360")] {
        let Some(u) = data.get("qualities").and_then(|q| q.get(key)).and_then(Value::as_str) else { continue };
        let ok = url::Url::parse(u)
            .ok()
            .and_then(|p| p.host_str().map(|h| h == "tut-video.net" || h.ends_with(".tut-video.net")))
            .unwrap_or(false);
        if ok {
            out.push((h.to_string(), u.to_string()));
        }
    }
    out
}

fn resolve_aksor(http: &Http, url: &str) -> Result<ResolvedMedia> {
    let id = first_match(rx!(r"(?i)/video/([a-f0-9]+)/?"), url).ok_or_else(|| Error::msg("Aksor: не найден id видео"))?;
    let headers = browser_headers("https://player.aksor.tv/");
    let data = get_json(http, &format!("https://player.aksor.tv/api/video/{id}"), &headers)?;
    media_from("Aksor", url, aksor_qualities(&data), headers)
}

// ───────────────────────── CDNVideoHub (CVH) ─────────────────────────

/// Выбор записи плейлиста: точное совпадение озвучки, иначе единственная с той же нормализованной.
pub fn cvh_pick<'a>(playlist: &'a Value, episode: i64, season: Option<i64>, dub: &str) -> Option<&'a Value> {
    let items = playlist.get("items")?.as_array()?;
    let same: Vec<&Value> = items
        .iter()
        .filter(|e| {
            e.get("episode").and_then(num) == Some(episode)
                && (season.is_none() || e.get("season").map_or(true, Value::is_null) || e.get("season").and_then(num) == season)
                && e.get("vkId").is_some_and(|v| !v.is_null())
        })
        .collect();
    let voice = |e: &&Value| e.get("voiceStudio").and_then(Value::as_str).unwrap_or_default().to_string();
    if let Some(exact) = same.iter().find(|e| voice(e) == dub) {
        return Some(exact);
    }
    let key = crate::external::translation_key(dub, false);
    let aliases: Vec<&&Value> = same.iter().filter(|e| crate::external::translation_key(&voice(e), false) == key).collect();
    if !key.is_empty() && aliases.len() == 1 {
        return Some(aliases[0]);
    }
    None
}

/// Потоки видео CVH: HLS (адаптивный) в приоритете, затем MP4 по качествам.
pub fn cvh_streams(video: &Value) -> Vec<(String, String)> {
    let src = video.get("sources").cloned().unwrap_or(Value::Null);
    let s = |k: &str| src.get(k).and_then(Value::as_str).filter(|u| u.starts_with("http")).map(str::to_string);
    if let Some(h) = s("hlsUrl") {
        return vec![("auto".into(), h)];
    }
    let mut out: Vec<(String, String)> = [
        ("mpeg4kUrl", "2160"),
        ("mpegQhdUrl", "1440"),
        ("mpegFullHdUrl", "1080"),
        ("mpegHighUrl", "720"),
        ("mpegMediumUrl", "480"),
        ("mpegLowUrl", "360"),
        ("mpegLowestUrl", "240"),
    ]
    .into_iter()
    .filter_map(|(k, h)| s(k).map(|u| (h.to_string(), u)))
    .collect();
    if out.is_empty() {
        if let Some(d) = s("dashUrl") {
            out.push(("dash".into(), d));
        }
    }
    out
}

fn resolve_cvh(http: &Http, url: &str) -> Result<ResolvedMedia> {
    let anime_id = query_param(url, "anime_id").ok_or_else(|| Error::msg("CVH: нет anime_id"))?;
    let episode: i64 = query_param(url, "episode").and_then(|e| e.parse().ok()).ok_or_else(|| Error::msg("CVH: нет episode"))?;
    let dub = query_param(url, "dubbing_code").unwrap_or_default().replace('+', " ").trim().to_string();
    let season = query_param(url, "season").and_then(|s| s.parse().ok());
    // `/video/{id}` отвечает 403 без Origin/Referer сайта-встраивателя (ru.yummyani.me).
    let origin = if url.contains("yummyani.me") {
        url.split('/').take(3).collect::<Vec<_>>().join("/")
    } else {
        "https://ru.yummyani.me".to_string()
    };
    let headers = vec![
        ("User-Agent".to_string(), BROWSER_USER_AGENT.to_string()),
        ("Origin".to_string(), origin.clone()),
        ("Referer".to_string(), format!("{origin}/")),
    ];
    let playlist = get_json(http, &format!("{CVH_API}/playlist?pub=1&aggr=mali&id={anime_id}"), &headers)?;
    let item = cvh_pick(&playlist, episode, season, &dub).ok_or_else(|| Error::msg("CVH: серия с такой озвучкой не найдена"))?;
    let vk_id = item
        .get("vkId")
        .map(|v| num(v).map(|n| n.to_string()).unwrap_or_else(|| v.as_str().unwrap_or_default().to_string()))
        .unwrap_or_default();
    let video = get_json(http, &format!("{CVH_API}/video/{vk_id}"), &headers)?;
    media_from("CVH", url, cvh_streams(&video), vec![("User-Agent".into(), BROWSER_USER_AGENT.into())])
}

// ───────────────────────── AnimeLib ─────────────────────────

pub fn animelib_headers() -> Pairs {
    vec![
        ("Accept".into(), "*/*;q=0.8".into()),
        ("Site-Id".into(), "5".into()),
        ("Origin".into(), "animelib.org".into()),
        ("Referer".into(), "animelib.org".into()),
        ("User-Agent".into(), ANIMELIB_UA.into()),
        ("X-Requested-With".into(), "XMLHttpRequest".into()),
        ("Accept-Encoding".into(), "identity".into()),
    ]
}

/// Ссылка на файл по `href` из списка качеств (путь или абсолютный адрес).
pub fn animelib_video_url(href: &str) -> Option<String> {
    let h = href.trim();
    if h.is_empty() {
        return None;
    }
    if h.starts_with("http") || h.starts_with("//") {
        return Some(absolutize("https://video1.cdnlibs.org/", h));
    }
    let path = if h.starts_with('/') { h.to_string() } else { format!("/{h}") };
    Some(format!("{ANIMELIB_VIDEO_BASE}{ANIMELIB_VIDEO_PREFIX}{path}"))
}

/// Плеер с прямыми файлами (а не iframe другого сервиса); при `team_id` — плеер этой команды.
pub fn animelib_pick_player(data: &Value, team_id: Option<i64>) -> Option<&Value> {
    let players = data.get("players")?.as_array()?;
    let direct = |p: &&Value| p.pointer("/video/quality").and_then(Value::as_array).is_some_and(|q| !q.is_empty());
    players
        .iter()
        .filter(direct)
        .find(|p| team_id.is_some() && p.pointer("/team/id").and_then(num) == team_id)
        .or_else(|| players.iter().find(direct))
}

pub fn animelib_qualities(player: &Value) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = player
        .pointer("/video/quality")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|q| {
            let h = q.get("quality").and_then(num).filter(|h| *h > 0)?;
            Some((h.to_string(), animelib_video_url(q.get("href")?.as_str()?)?))
        })
        .collect();
    out.sort_by(|a, b| crate::sources::quality_value(&b.0).cmp(&crate::sources::quality_value(&a.0)));
    out
}

fn resolve_animelib(http: &Http, url: &str) -> Result<ResolvedMedia> {
    let parsed = url::Url::parse(url).map_err(|e| Error::msg(e.to_string()))?;
    let team = query_param(url, "team_id").and_then(|t| t.parse::<i64>().ok());
    let path = parsed.path().to_string();
    let headers = animelib_headers();
    let mut last = Error::msg("AnimeLib недоступна");
    for origin in ANIMELIB_API {
        match get_json(http, &format!("{origin}{path}"), &headers) {
            Ok(v) => {
                let data = v.get("data").unwrap_or(&v);
                let player = animelib_pick_player(data, team)
                    .ok_or_else(|| Error::msg("AnimeLib: у серии нет прямых файлов (только внешний плеер)"))?;
                return media_from("AnimeLib", url, animelib_qualities(player), headers);
            }
            Err(Error::Status(404)) => return Err(Error::msg("AnimeLib: серия не найдена")),
            Err(e) => last = e,
        }
    }
    Err(last)
}

// ───────────────────────── Прямые файлы со многими качествами (AnimeVost, SameBand) ─────────────────────────

/// Внутренняя ссылка на серию с несколькими файлами: `anilot-ext://direct/?q720=…&q480=…&ref=…`.
pub fn ext_direct_url(qualities: &[(String, String)], referer: Option<&str>) -> String {
    let mut ser = url::form_urlencoded::Serializer::new(String::new());
    for (q, u) in qualities {
        ser.append_pair(&format!("q{q}"), u);
    }
    if let Some(r) = referer {
        ser.append_pair("ref", r);
    }
    format!("{EXT_SCHEME}direct/?{}", ser.finish())
}

fn resolve_ext_direct(http: &Http, url: &str) -> Result<ResolvedMedia> {
    let parsed = url::Url::parse(url).map_err(|e| Error::msg(e.to_string()))?;
    let mut qualities: Vec<(String, String)> = Vec::new();
    let mut referer = None;
    for (k, v) in parsed.query_pairs() {
        if let Some(q) = k.strip_prefix('q') {
            qualities.push((q.to_string(), v.into_owned()));
        } else if k == "ref" {
            referer = Some(v.into_owned());
        }
    }
    qualities.sort_by(|a, b| crate::sources::quality_value(&b.0).cmp(&crate::sources::quality_value(&a.0)));
    let headers = match &referer {
        Some(r) => browser_headers(r),
        None => vec![("User-Agent".into(), BROWSER_USER_AGENT.into())],
    };
    // Часть файлов AnimeVost (720p) бывает на сервере «битой»: проверяем лучший вариант по первым байтам.
    for _ in 0..2 {
        if qualities.len() > 1 && !looks_playable(http, &qualities[0].1, &headers) {
            qualities.remove(0);
        }
    }
    media_from("AnimeVost / SameBand", url, qualities, headers)
}

/// Читает первые байты файла (без загрузки целиком) и проверяет сигнатуру: MP4 (`ftyp`), WebM/MKV или HLS.
fn looks_playable(http: &Http, url: &str, headers: &Pairs) -> bool {
    use std::io::Read;
    let mut h = as_refs(headers);
    h.push(("Range", "bytes=0-31"));
    let Ok((status, _, mut reader)) = http.open_stream(url, &h) else { return false };
    if status != 200 && status != 206 {
        return false;
    }
    let mut buf = [0u8; 32];
    let mut n = 0;
    while n < buf.len() {
        match reader.read(&mut buf[n..]) {
            Ok(0) | Err(_) => break,
            Ok(k) => n += k,
        }
    }
    is_media_signature(&buf[..n])
}

pub fn is_media_signature(head: &[u8]) -> bool {
    head.starts_with(b"#EXTM3U") || (head.len() >= 8 && &head[4..8] == b"ftyp") || head.starts_with(&[0x1a, 0x45, 0xdf, 0xa3])
}

/// Точка входа для внутренней схемы; `None`, если ссылка другая.
pub fn resolve_internal(http: &Http, url: &str) -> Option<Result<ResolvedMedia>> {
    if url.starts_with(crate::torrent::SCHEME) {
        return Some(crate::torrent::resolve(http, url));
    }
    url.starts_with(EXT_SCHEME).then(|| resolve_ext_direct(http, url))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn studiomir_prefers_tv_over_trailer() {
        let body = json!([{ "players": { "tsm": [
            {"episode": "2", "type": "TR", "hls": {"720p": "//t/tr.m3u8"}},
            {"episode": 2, "type": "TV", "hls": {"1080p": "//t/1080.m3u8", "720p": "//t/720.m3u8"}},
            {"episode": 3, "type": "TV", "url": "//t/3.m3u8"}
        ]}}]);
        let q = studiomir_pick(&body, 2).unwrap();
        assert_eq!(q, vec![("1080".to_string(), "//t/1080.m3u8".to_string()), ("720".to_string(), "//t/720.m3u8".to_string())]);
        assert_eq!(studiomir_pick(&body, 3).unwrap()[0].1, "//t/3.m3u8");
        assert!(studiomir_pick(&body, 9).is_none());
    }

    #[test]
    fn vk_files_prefers_mp4_then_hls() {
        let f = json!({"mp4_720": "https://v/720.mp4", "mp4_1080": "https://v/1080.mp4", "hls": "https://v/a.m3u8"});
        let q = vk_files(&f);
        assert_eq!(q[0].0, "1080");
        assert_eq!(q.len(), 2);
        let only_hls = json!({"hls": "https://v/a.m3u8"});
        assert_eq!(vk_files(&only_hls), vec![("auto".to_string(), "https://v/a.m3u8".to_string())]);
    }

    #[test]
    fn vk_page_fallback_parses_urls() {
        let html = r#"{"url720":"https:\/\/cs.vk\/720.mp4?x=1\u0026y=2","url480":"https:\/\/cs.vk\/480.mp4"}"#;
        let q = vk_from_page_html(html);
        assert_eq!(q.len(), 2);
        assert_eq!(q[0].1, "https://cs.vk/720.mp4?x=1&y=2");
    }

    #[test]
    fn ok_named_qualities_and_hls_fallback() {
        let html = r#"<div data-options="{&quot;flashvars&quot;:{&quot;metadata&quot;:&quot;{\&quot;provider\&quot;:\&quot;UPLOADED_ODKL\&quot;,\&quot;videos\&quot;:[{\&quot;name\&quot;:\&quot;hd\&quot;,\&quot;url\&quot;:\&quot;https://vd1.okcdn.ru/?id=1\\u0026type=3\&quot;},{\&quot;name\&quot;:\&quot;sd\&quot;,\&quot;url\&quot;:\&quot;https://vd1.okcdn.ru/?id=1\\u0026type=2\&quot;}]}&quot;}}">"#;
        let q = ok_extract(html);
        assert_eq!(q.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), vec!["720", "480"]);
        assert!(q[0].1.contains("type=3") && q[0].1.contains('&'));

        let hls = r#"<div data-options="{&quot;hlsManifestUrl&quot;:&quot;https://vd.okcdn.ru/video.m3u8?a=1&quot;}">"#;
        assert_eq!(ok_extract(hls)[0].0, "auto");
        let live = r#"<div data-options="{&quot;is_live&quot;:true,&quot;hlsManifestUrl&quot;:&quot;https://x/video.m3u8&quot;}">"#;
        assert!(ok_extract(live).is_empty());
    }

    #[test]
    fn mailru_keys_map_to_heights() {
        let body = json!({"videos": [{"key": "1080p", "url": "//cdn/1080.mp4"}, {"key": "360p", "url": "//cdn/360.mp4"}, {"key": "x"}]});
        let q = mailru_videos(&body);
        assert_eq!(q, vec![("1080".to_string(), "//cdn/1080.mp4".to_string()), ("360".to_string(), "//cdn/360.mp4".to_string())]);
    }

    #[test]
    fn bracket_qualities_are_parsed() {
        let q = parse_bracket_qualities("[1080p]https://a/1080.m3u8,[720p]https:\\/\\/a\\/720.m3u8");
        assert_eq!(q, vec![("1080".to_string(), "https://a/1080.m3u8".to_string()), ("720".to_string(), "https://a/720.m3u8".to_string())]);
    }

    #[test]
    fn collaps_movie_and_series() {
        let movie = r#"makePlayer({ id: 1, source: {hls: "https:\/\/c.example\/m\/master.m3u8", dash: "https://c.example/m.mpd"} })"#;
        assert_eq!(collaps_extract(movie, 1, 1), vec![("auto".to_string(), "https://c.example/m/master.m3u8".to_string())]);
        let series = r#"seasons: [{"season":1,"episodes":[{"episode":"1","hls":"https://c/1.m3u8"},{"episode":"2","hls":"https://c/2.m3u8"}]}]"#;
        assert_eq!(collaps_extract(series, 1, 2)[0].1, "https://c/2.m3u8");
        assert_eq!(collaps_extract(series, 1, 7)[0].1, "https://c/1.m3u8");
    }

    #[test]
    fn json_after_reads_embedded_array() {
        let v = json_after(r#"var cfg = {seasons : [1,2,{"a":"]"}], other: 5};"#, "seasons").unwrap();
        assert_eq!(v.as_array().unwrap().len(), 3);
    }

    #[test]
    fn aksor_accepts_only_tut_video() {
        let d = json!({"qualities": {"q1080": "https://cdn.tut-video.net/1080.mp4", "q720": "https://evil.example/720.mp4", "q480": "http://tut-video.net/480.mp4"}});
        let q = aksor_qualities(&d);
        assert_eq!(q.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), vec!["1080", "480"]);
    }

    #[test]
    fn cvh_picks_exact_then_alias() {
        let pl = json!({"items": [
            {"episode": 1, "season": 1, "voiceStudio": "AniLibria", "vkId": 11},
            {"episode": 1, "season": 1, "voiceStudio": "SovetRomantica", "vkId": 12},
            {"episode": 1, "season": 1, "voiceStudio": "NoVideo", "vkId": null}
        ]});
        assert_eq!(cvh_pick(&pl, 1, Some(1), "SovetRomantica").unwrap()["vkId"], 12);
        assert_eq!(cvh_pick(&pl, 1, None, "AniLibria.TV").unwrap()["vkId"], 11);
        assert!(cvh_pick(&pl, 1, Some(1), "Unknown").is_none());
        assert!(cvh_pick(&pl, 2, Some(1), "AniLibria").is_none());
    }

    #[test]
    fn cvh_streams_prefers_hls() {
        let v = json!({"sources": {"hlsUrl": "https://ok/h.m3u8", "mpegHighUrl": "https://ok/720.mp4"}});
        assert_eq!(cvh_streams(&v), vec![("auto".to_string(), "https://ok/h.m3u8".to_string())]);
        let mp4 = json!({"sources": {"mpegHighUrl": "https://ok/720.mp4", "mpegLowUrl": "https://ok/360.mp4"}});
        assert_eq!(cvh_streams(&mp4).len(), 2);
    }

    #[test]
    fn animelib_player_and_urls() {
        let data = json!({"players": [
            {"player": "Kodik", "src": "https://kodik/x", "video": null},
            {"team": {"id": 7, "name": "A"}, "video": {"quality": [{"quality": 720, "href": "/a/720.mp4"}, {"quality": 1080, "href": "/a/1080.mp4"}]}},
            {"team": {"id": 9, "name": "B"}, "video": {"quality": [{"quality": 480, "href": "//video3.cdnlibs.org/b/480.mp4"}]}}
        ]});
        let p = animelib_pick_player(&data, Some(9)).unwrap();
        assert_eq!(animelib_qualities(p)[0].1, "https://video3.cdnlibs.org/b/480.mp4");
        let q = animelib_qualities(animelib_pick_player(&data, None).unwrap());
        assert_eq!(q[0].0, "1080");
        assert!(q[0].1.starts_with("https://video1.cdnlibs.org/.%D0%B0s/a/1080.mp4"));
    }

    #[test]
    fn ext_direct_roundtrip() {
        let url = ext_direct_url(&[("720".into(), "https://v/a.mp4?x=1&y=2".into()), ("480".into(), "https://v/b.mp4".into())], Some("https://r/"));
        assert!(url.starts_with(EXT_SCHEME));
        let parsed = url::Url::parse(&url).unwrap();
        let pairs: Vec<_> = parsed.query_pairs().into_owned().collect();
        assert_eq!(pairs[0], ("q720".to_string(), "https://v/a.mp4?x=1&y=2".to_string()));
        assert_eq!(pairs[2], ("ref".to_string(), "https://r/".to_string()));
    }

    #[test]
    fn html_embeds_are_filtered() {
        assert!(is_html_player_page("https://video.sibnet.ru/shell.php?videoid=1"));
        assert!(is_html_player_page("https://www.youtube.com/watch?v=1"));
        assert!(!is_html_player_page("https://cdn/x.m3u8"));
        assert!(media_from("T", "https://x/", vec![("720".into(), "https://rutube.ru/play/embed/abc".into())], vec![]).is_err());
    }

    #[test]
    fn media_signatures() {
        assert!(is_media_signature(b"#EXTM3U\n#EXT-X-VERSION:3"));
        assert!(is_media_signature(b"\x00\x00\x00\x18ftypmp42\x00\x00"));
        assert!(is_media_signature(&[0x1a, 0x45, 0xdf, 0xa3, 0x01]));
        assert!(!is_media_signature(b"<!DOCTYPE html>"));
        assert!(!is_media_signature(b""));
    }

    #[test]
    fn uuid_has_valid_shape() {
        let u = random_uuid();
        assert_eq!(u.len(), 36);
        assert_eq!(u.matches('-').count(), 4);
    }
}
