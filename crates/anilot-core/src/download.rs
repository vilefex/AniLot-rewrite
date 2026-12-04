//! Загрузка серий.
//!
//! * **Прямой файл** (mp4/webm) — потоком, с докачкой (`Range`) после обрыва. Для загрузок используется
//!   отдельный HTTP-агент ([`Http::for_downloads`]) без общего таймаута запроса: раньше любая серия, которая
//!   качалась дольше 30 секунд, обрывалась на полпути.
//! * **HLS** — сегменты качаются параллельно ([`HLS_WORKERS`] потоков), с повторами; ключи AES-128
//!   расшифровываются на лету, всё склеивается в один файл (`.ts`, а для fMP4 — `.mp4`), который
//!   открывается в любом плеере без папки с сегментами.

use crate::hls;
use crate::http::{Http, RangeStream};
use crate::sources::{ResolvedMedia, StreamVariant};
use crate::storage::{now_secs, Storage};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Duration;

/// Сколько сегментов HLS качается одновременно.
pub const HLS_WORKERS: usize = 4;
/// Сколько подряд неудачных попыток терпим, прежде чем сдаться.
const MAX_FAILS: u32 = 6;
/// Сколько сегментов может лежать в памяти впереди записанного (ограничивает расход памяти).
const WINDOW: usize = 12;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DownloadedEpisode {
    pub release_id: i64,
    pub release_title: String,
    pub image: String,
    pub source_id: i64,
    pub position: i32,
    pub episode_name: String,
    pub path: String,
    pub size: u64,
    pub saved_at: f64,
    pub mal_id: Option<i64>,
}

const KEY: &str = "downloads";

pub fn list(storage: &Storage) -> Vec<DownloadedEpisode> {
    let mut v: Vec<DownloadedEpisode> = storage.get(KEY).unwrap_or_default();
    v.retain(|d| Path::new(&d.path).exists());
    v
}

/// Загрузки, сгруппированные по названию аниме (как во вкладке «Загрузки»).
pub fn grouped(storage: &Storage) -> Vec<(String, Vec<DownloadedEpisode>)> {
    group(list(storage))
}

/// Группировка уже загруженного списка (без обращения к диску) — для кэша в интерфейсе.
pub fn group(items: Vec<DownloadedEpisode>) -> Vec<(String, Vec<DownloadedEpisode>)> {
    let mut groups: Vec<(String, Vec<DownloadedEpisode>)> = Vec::new();
    for d in items {
        match groups.iter_mut().find(|(title, _)| *title == d.release_title) {
            Some((_, items)) => items.push(d),
            None => groups.push((d.release_title.clone(), vec![d])),
        }
    }
    for (_, items) in &mut groups {
        items.sort_by_key(|d| d.position);
    }
    groups
}

pub fn find(storage: &Storage, release_id: i64, source_id: i64, position: i32) -> Option<DownloadedEpisode> {
    list(storage)
        .into_iter()
        .find(|d| d.release_id == release_id && d.source_id == source_id && d.position == position)
}

pub fn remove(storage: &Storage, item: &DownloadedEpisode) {
    let _ = std::fs::remove_file(&item.path);
    storage.update::<Vec<DownloadedEpisode>, _>(KEY, |v| {
        v.retain(|d| d.path != item.path);
    });
}

pub fn total_size(storage: &Storage) -> u64 {
    list(storage).iter().map(|d| d.size).sum()
}

fn safe_name(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .map(|c| if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.') { c } else { '_' })
        .collect();
    cleaned.trim().chars().take(80).collect()
}

pub struct Request<'a> {
    pub dir: &'a Path,
    pub release_id: i64,
    pub release_title: &'a str,
    pub image: &'a str,
    pub source_id: i64,
    pub position: i32,
    pub episode_name: &'a str,
    pub mal_id: Option<i64>,
    /// Желаемое качество (`"720"`, `"auto"`) — для выбора варианта в мастер-плейлисте HLS.
    pub quality: &'a str,
}

/// Скачивает серию. `progress(0..=1)`; отмена — через `cancel`.
pub fn download(
    http: &Http,
    storage: &Storage,
    media: &ResolvedMedia,
    variant: &StreamVariant,
    req: &Request,
    progress: &dyn Fn(f64),
    cancel: &AtomicBool,
) -> Result<DownloadedEpisode> {
    let folder = req.dir.join(safe_name(req.release_title));
    std::fs::create_dir_all(&folder)?;
    let stem = format!("{:03} {}", req.position, safe_name(req.episode_name));
    let tmp = folder.join(format!("{stem}.part"));
    let _ = std::fs::remove_file(&tmp);
    let headers = media.header_refs();
    let is_hls = is_hls_url(&variant.url);
    let dl = Http::for_downloads();

    let result: Result<&'static str> = if is_hls {
        download_hls(http, &dl, &variant.url, &headers, req.quality, &tmp, progress, cancel)
    } else {
        download_file(&dl, &variant.url, &headers, &tmp, progress, cancel)
            .map(|_| if variant.url.split(['?', '#']).next().unwrap_or("").ends_with(".webm") { "webm" } else { "mp4" })
    };
    let ext = match result {
        Ok(ext) => ext,
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
    };
    let path = folder.join(format!("{stem}.{ext}"));
    // Если серию уже скачивали раньше — заменяем файл.
    let _ = std::fs::remove_file(&path);
    std::fs::rename(&tmp, &path)?;
    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    if size == 0 {
        let _ = std::fs::remove_file(&path);
        return Err(Error::msg("сервер вернул пустой файл"));
    }
    let item = DownloadedEpisode {
        release_id: req.release_id,
        release_title: req.release_title.to_string(),
        image: req.image.to_string(),
        source_id: req.source_id,
        position: req.position,
        episode_name: req.episode_name.to_string(),
        path: path.to_string_lossy().into_owned(),
        size,
        saved_at: now_secs(),
        mal_id: req.mal_id,
    };
    storage.update::<Vec<DownloadedEpisode>, _>(KEY, |v| {
        v.retain(|d| d.path != item.path);
        v.push(item.clone());
    });
    storage.flush();
    Ok(item)
}

fn is_hls_url(url: &str) -> bool {
    url.split(['?', '#']).next().unwrap_or("").ends_with(".m3u8") || url.contains(":hls:manifest")
}

/// Разбирает `Content-Range: bytes 100-999/1000` → (начало, конец, общий размер).
pub fn parse_content_range(v: &str) -> Option<(u64, u64, Option<u64>)> {
    let value = v.trim().strip_prefix("bytes ")?;
    let (range, total) = value.split_once('/')?;
    let (start, end) = range.split_once('-')?;
    let (start, end) = (start.trim().parse::<u64>().ok()?, end.trim().parse::<u64>().ok()?);
    if end < start {
        return None;
    }
    let total = if total.trim() == "*" { None } else { Some(total.trim().parse::<u64>().ok()?) };
    if total.is_some_and(|n| end >= n) {
        return None;
    }
    Some((start, end, total))
}

/// Размер файла из ответа 416: `Content-Range: bytes */1000`.
fn total_from_unsatisfied(v: &str) -> Option<u64> {
    v.trim().strip_prefix("bytes */")?.trim().parse().ok()
}

/// Ошибки, которые повторять бессмысленно (404, 403…).
fn is_fatal(e: &Error) -> bool {
    matches!(e, Error::Cancelled) || matches!(e, Error::Status(c) if (400..500).contains(c) && *c != 408 && *c != 429)
}

fn backoff(attempt: u32) {
    std::thread::sleep(Duration::from_millis(500 * u64::from(attempt.min(6))));
}

/// Состояние докачки одного файла.
struct FileState {
    out: File,
    have: u64,
    total: Option<u64>,
}

/// Одна попытка: открывает поток с места `have` и дочитывает до конца. `Ok(true)` — файл полностью
/// получен, `Ok(false)` — соединение закрылось раньше времени (нужно докачать).
fn pump(
    http: &Http,
    url: &str,
    headers: &[(&str, &str)],
    st: &mut FileState,
    progress: &dyn Fn(f64),
    cancel: &AtomicBool,
) -> Result<bool> {
    let RangeStream { status, content_length, content_range, mut reader } = http.open_range(url, headers, st.have)?;
    match status {
        200 => {
            // Сервер не поддерживает Range (или это первая попытка): начинаем сначала.
            if st.have > 0 {
                st.out.set_len(0)?;
                st.out.seek(SeekFrom::Start(0))?;
                st.have = 0;
            }
            st.total = content_length;
        }
        206 => {
            let (start, _, total) = content_range
                .as_deref()
                .and_then(parse_content_range)
                .ok_or_else(|| Error::msg("ответ 206 без корректного Content-Range"))?;
            if start != st.have {
                return Err(Error::msg(format!("докачка началась с {start}, а ожидалось {}", st.have)));
            }
            st.total = total.or(st.total);
        }
        416 if st.have > 0 => {
            let reported = content_range.as_deref().and_then(total_from_unsatisfied).or(st.total);
            return if reported == Some(st.have) { Ok(true) } else { Err(Error::Status(416)) };
        }
        code => return Err(Error::Status(code)),
    }
    let mut buf = vec![0u8; 128 * 1024];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        st.out.write_all(&buf[..n])?;
        st.have += n as u64;
        if let Some(t) = st.total.filter(|t| *t > 0) {
            progress((st.have as f64 / t as f64).min(0.99));
        }
    }
    Ok(st.total.map(|t| st.have >= t).unwrap_or(true))
}

/// Скачивает файл с докачкой после обрывов и зависаний.
fn download_file(
    http: &Http,
    url: &str,
    headers: &[(&str, &str)],
    dest: &Path,
    progress: &dyn Fn(f64),
    cancel: &AtomicBool,
) -> Result<()> {
    let mut st = FileState { out: File::create(dest)?, have: 0, total: None };
    let mut fails = 0u32;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let before = st.have;
        match pump(http, url, headers, &mut st, progress, cancel) {
            Ok(true) => break,
            Ok(false) => {}
            Err(e) if is_fatal(&e) => return Err(e),
            Err(e) => {
                if st.have > before {
                    fails = 0;
                }
                fails += 1;
                if fails >= MAX_FAILS {
                    return Err(e);
                }
                backoff(fails);
                continue;
            }
        }
        // Соединение закрылось раньше времени: если данные шли — не считаем это сбоем.
        if st.have > before {
            fails = 0;
        }
        fails += 1;
        if fails >= MAX_FAILS {
            return Err(Error::msg("соединение постоянно обрывается"));
        }
        backoff(fails);
    }
    if st.have == 0 {
        return Err(Error::msg("пустой ответ сервера"));
    }
    st.out.flush()?;
    progress(1.0);
    Ok(())
}

/// Расшифровка сегмента AES-128-CBC (padding PKCS#7 снимается, если он корректен).
pub fn decrypt_aes128(key: &[u8; 16], iv: &[u8; 16], mut data: Vec<u8>) -> Result<Vec<u8>> {
    use cbc::cipher::{block_padding::NoPadding, BlockDecryptMut, KeyIvInit};
    if data.is_empty() || data.len() % 16 != 0 {
        return Err(Error::msg("зашифрованный сегмент имеет неверный размер"));
    }
    cbc::Decryptor::<aes::Aes128>::new(key.into(), iv.into())
        .decrypt_padded_mut::<NoPadding>(&mut data)
        .map_err(|_| Error::msg("не удалось расшифровать сегмент"))?;
    if let Some(&n) = data.last() {
        let n = n as usize;
        if (1..=16).contains(&n) && n <= data.len() && data[data.len() - n..].iter().all(|b| *b as usize == n) {
            data.truncate(data.len() - n);
        }
    }
    Ok(data)
}

/// Один сегмент (или ключ) с повторами. Клиентские ошибки (403/404) не повторяются.
fn fetch_bytes(
    http: &Http,
    url: &str,
    headers: &[(&str, &str)],
    cancel: &AtomicBool,
    abort: &AtomicBool,
) -> Result<Vec<u8>> {
    let mut last = Error::msg("запрос не выполнен");
    for attempt in 1..=MAX_FAILS {
        if cancel.load(Ordering::Relaxed) || abort.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let r = match http.get(url, headers) {
            Ok(resp) if resp.ok() && !resp.body.is_empty() => return Ok(resp.body),
            Ok(resp) if resp.ok() => Error::msg("пустой сегмент"),
            Ok(resp) => Error::Status(resp.status),
            Err(e) => e,
        };
        if is_fatal(&r) {
            return Err(r);
        }
        last = r;
        backoff(attempt);
    }
    Err(last)
}

#[allow(clippy::too_many_arguments)]
fn download_hls(
    http: &Http,
    dl: &Http,
    url: &str,
    headers: &[(&str, &str)],
    quality: &str,
    dest: &Path,
    progress: &dyn Fn(f64),
    cancel: &AtomicBool,
) -> Result<&'static str> {
    let text = http.get_retry(url, headers, 3)?.text();
    let (playlist_url, playlist_text) = if hls::is_master(&text) {
        let master = hls::parse_master(&text, url);
        let best = hls::pick_variant(&master.variants, quality).ok_or_else(|| Error::msg("пустой мастер-плейлист"))?;
        (best.url.clone(), http.get_retry(&best.url, headers, 3)?.text())
    } else {
        (url.to_string(), text)
    };
    let pl = hls::parse_media(&playlist_text, &playlist_url);
    if let Some(why) = &pl.unsupported {
        return Err(Error::msg(format!("загрузка не поддерживается: {why}")));
    }
    if pl.segments.is_empty() {
        return Err(Error::msg("в плейлисте нет сегментов"));
    }
    let never = AtomicBool::new(false);

    // Ключи AES-128 скачиваем один раз.
    let mut keys: Vec<[u8; 16]> = Vec::new();
    for k in &pl.keys {
        let bytes = fetch_bytes(http, &k.uri, headers, cancel, &never)?;
        let key: [u8; 16] = bytes.as_slice().try_into().map_err(|_| Error::msg("ключ шифрования должен быть 16 байт"))?;
        keys.push(key);
    }

    let mut out = File::create(dest)?;
    if let Some(init) = &pl.init_map {
        out.write_all(&fetch_bytes(http, init, headers, cancel, &never)?)?;
    }

    let total = pl.segments.len();
    let next = AtomicUsize::new(0);
    let written = AtomicUsize::new(0);
    let abort = AtomicBool::new(false);
    let (tx, rx) = mpsc::channel::<(usize, Result<Vec<u8>>)>();

    let outcome: Result<()> = std::thread::scope(|scope| {
        for _ in 0..HLS_WORKERS.min(total) {
            let tx = tx.clone();
            let (next, written, abort, keys, pl) = (&next, &written, &abort, &keys, &pl);
            scope.spawn(move || loop {
                let i = next.fetch_add(1, Ordering::SeqCst);
                if i >= total {
                    break;
                }
                // Не убегаем далеко вперёд записи — иначе вся серия окажется в памяти.
                while i >= written.load(Ordering::SeqCst) + WINDOW {
                    if abort.load(Ordering::SeqCst) || cancel.load(Ordering::Relaxed) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(25));
                }
                if abort.load(Ordering::SeqCst) {
                    return;
                }
                let result = fetch_bytes(dl, &pl.segments[i], headers, cancel, abort).and_then(|data| {
                    match pl.segment_keys.get(i).copied().flatten() {
                        Some(k) => decrypt_aes128(&keys[k], &pl.iv_for(i), data),
                        None => Ok(data),
                    }
                });
                let failed = result.is_err();
                let _ = tx.send((i, result));
                if failed {
                    return;
                }
            });
        }
        drop(tx);

        let mut ready: BTreeMap<usize, Vec<u8>> = BTreeMap::new();
        let mut expected = 0usize;
        let mut result: Result<()> = Ok(());
        while expected < total {
            if cancel.load(Ordering::Relaxed) {
                result = Err(Error::Cancelled);
                break;
            }
            match rx.recv_timeout(Duration::from_millis(200)) {
                Ok((i, Ok(data))) => {
                    ready.insert(i, data);
                    while let Some(data) = ready.remove(&expected) {
                        if let Err(e) = out.write_all(&data) {
                            result = Err(e.into());
                            break;
                        }
                        expected += 1;
                        written.store(expected, Ordering::SeqCst);
                        progress((expected as f64 / total as f64).min(0.99));
                    }
                    if result.is_err() {
                        break;
                    }
                }
                Ok((_, Err(e))) => {
                    result = Err(e);
                    break;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    result = Err(Error::msg("загрузка сегментов прервалась"));
                    break;
                }
            }
        }
        if result.is_err() {
            abort.store(true, Ordering::SeqCst);
        }
        result
    });
    outcome?;
    out.flush()?;
    progress(1.0);
    Ok(if pl.init_map.is_some() { "mp4" } else { "ts" })
}

pub fn default_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("downloads")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_names() {
        assert_eq!(safe_name("Re:Zero / 1?"), "Re_Zero _ 1_");
    }

    #[test]
    fn grouping_by_title() {
        let s = Storage::memory();
        let dir = std::env::temp_dir().join("anilot-test-dl");
        std::fs::create_dir_all(&dir).unwrap();
        let mut items = Vec::new();
        for (t, p) in [("A", 2), ("B", 1), ("A", 1)] {
            let path = dir.join(format!("{t}{p}.mp4"));
            std::fs::write(&path, b"x").unwrap();
            items.push(DownloadedEpisode {
                release_id: 1,
                release_title: t.into(),
                image: String::new(),
                source_id: 1,
                position: p,
                episode_name: String::new(),
                path: path.to_string_lossy().into(),
                size: 1,
                saved_at: 0.0,
                mal_id: None,
            });
        }
        s.set(KEY, &items);
        let g = grouped(&s);
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].1[0].position, 1);
        assert_eq!(total_size(&s), 3);
    }

    // ───── проверки на локальном HTTP-сервере ─────

    use std::io::BufRead;
    use std::net::TcpListener;
    use std::sync::atomic::AtomicU32;
    use std::sync::Arc;

    const KEY16: [u8; 16] = *b"0123456789abcdef";

    fn plain_segment(i: usize) -> Vec<u8> {
        (0..4000usize).map(|n| ((n + i * 7) % 251) as u8).collect()
    }

    fn encrypt_segment(i: usize) -> Vec<u8> {
        use cbc::cipher::{block_padding::Pkcs7, BlockEncryptMut, KeyIvInit};
        let data = plain_segment(i);
        let mut iv = [0u8; 16];
        iv[15] = i as u8; // media sequence = 0
        let mut buf = data.clone();
        buf.resize(data.len() + 16, 0);
        let n = cbc::Encryptor::<aes::Aes128>::new((&KEY16).into(), (&iv).into())
            .encrypt_padded_mut::<Pkcs7>(&mut buf, data.len())
            .unwrap()
            .len();
        buf.truncate(n);
        buf
    }

    /// `/v.mp4` — первое соединение обрывается на трети и медленно отдаёт данные, дальше работает `Range`;
    /// `/enc.m3u8` — плейлист с AES-128 из трёх сегментов; `/plain.m3u8` — без шифрования; `/missing` — 404.
    fn mock_server(body: Arc<Vec<u8>>, hits: Arc<AtomicU32>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for sock in listener.incoming() {
                let Ok(mut sock) = sock else { break };
                let (body, hits) = (body.clone(), hits.clone());
                std::thread::spawn(move || {
                    let mut reader = std::io::BufReader::new(sock.try_clone().unwrap());
                    let mut first = String::new();
                    if reader.read_line(&mut first).unwrap_or(0) == 0 {
                        return;
                    }
                    let path = first.split_whitespace().nth(1).unwrap_or("/").to_string();
                    let mut range: Option<usize> = None;
                    loop {
                        let mut line = String::new();
                        if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                            break;
                        }
                        if let Some(r) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
                            range = r.trim().trim_end_matches('-').parse().ok();
                        }
                    }
                    let ok = |len: usize| format!("HTTP/1.1 200 OK\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n");
                    let reply: Vec<u8> = if path == "/v.mp4" {
                        let nth = hits.fetch_add(1, Ordering::SeqCst);
                        let start = range.unwrap_or(0);
                        let part = &body[start..];
                        let mut head = if range.is_some() {
                            format!(
                                "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                body.len() - 1,
                                body.len(),
                                part.len()
                            )
                        } else {
                            ok(part.len())
                        }
                        .into_bytes();
                        head.extend_from_slice(if nth == 0 { &part[..part.len() / 3] } else { part });
                        head
                    } else if path == "/enc.m3u8" || path == "/plain.m3u8" {
                        let key = if path == "/enc.m3u8" { "#EXT-X-KEY:METHOD=AES-128,URI=\"k.key\"\n" } else { "" };
                        let pre = if path == "/enc.m3u8" { "e" } else { "s" };
                        let pl = format!("#EXTM3U\n#EXT-X-TARGETDURATION:4\n{key}#EXTINF:4,\n{pre}0.ts\n#EXTINF:4,\n{pre}1.ts\n#EXTINF:4,\n{pre}2.ts\n#EXT-X-ENDLIST\n");
                        let mut r = ok(pl.len()).into_bytes();
                        r.extend_from_slice(pl.as_bytes());
                        r
                    } else if path == "/k.key" {
                        let mut r = ok(16).into_bytes();
                        r.extend_from_slice(&KEY16);
                        r
                    } else if let Some(i) = path.strip_prefix("/e").and_then(|p| p.strip_suffix(".ts")).and_then(|n| n.parse::<usize>().ok()) {
                        let seg = encrypt_segment(i);
                        let mut r = ok(seg.len()).into_bytes();
                        r.extend_from_slice(&seg);
                        r
                    } else if let Some(i) = path.strip_prefix("/s").and_then(|p| p.strip_suffix(".ts")).and_then(|n| n.parse::<usize>().ok()) {
                        let seg = plain_segment(i);
                        let mut r = ok(seg.len()).into_bytes();
                        r.extend_from_slice(&seg);
                        r
                    } else {
                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
                    };
                    let _ = sock.write_all(&reply);
                });
            }
        });
        format!("http://{addr}")
    }

    fn tmp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("anilot-dl-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn mp4_resumes_after_dropped_connection() {
        let body: Arc<Vec<u8>> = Arc::new((0..300_000u32).map(|i| (i % 251) as u8).collect());
        let hits = Arc::new(AtomicU32::new(0));
        let base = mock_server(body.clone(), hits.clone());
        let dir = tmp_dir("mp4");
        let dest = dir.join("v.part");
        let cancel = AtomicBool::new(false);
        download_file(&Http::for_downloads(), &format!("{base}/v.mp4"), &[], &dest, &|_| {}, &cancel).expect("download");
        assert_eq!(std::fs::read(&dest).unwrap(), *body, "после докачки файл должен совпасть байт в байт");
        assert!(hits.load(Ordering::SeqCst) >= 2, "должна быть повторная попытка с Range");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_file_fails_fast_without_retries() {
        let base = mock_server(Arc::new(vec![]), Arc::new(AtomicU32::new(0)));
        let dir = tmp_dir("404");
        let started = std::time::Instant::now();
        let r = download_file(&Http::for_downloads(), &format!("{base}/missing"), &[], &dir.join("x.part"), &|_| {}, &AtomicBool::new(false));
        assert!(matches!(r, Err(Error::Status(404))));
        assert!(started.elapsed() < Duration::from_secs(2));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hls_plain_segments_are_concatenated_in_order() {
        let base = mock_server(Arc::new(vec![]), Arc::new(AtomicU32::new(0)));
        let dir = tmp_dir("hls-plain");
        let dest = dir.join("e.part");
        let p = std::cell::Cell::new(0.0);
        let ext = download_hls(&Http::new(), &Http::for_downloads(), &format!("{base}/plain.m3u8"), &[], "auto", &dest, &|f| p.set(f), &AtomicBool::new(false)).unwrap();
        assert_eq!(ext, "ts");
        let expected: Vec<u8> = (0..3).flat_map(plain_segment).collect();
        assert_eq!(std::fs::read(&dest).unwrap(), expected);
        assert_eq!(p.get(), 1.0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hls_encrypted_segments_are_decrypted() {
        let base = mock_server(Arc::new(vec![]), Arc::new(AtomicU32::new(0)));
        let dir = tmp_dir("hls-enc");
        let dest = dir.join("e.part");
        download_hls(&Http::new(), &Http::for_downloads(), &format!("{base}/enc.m3u8"), &[], "auto", &dest, &|_| {}, &AtomicBool::new(false)).unwrap();
        let expected: Vec<u8> = (0..3).flat_map(plain_segment).collect();
        assert_eq!(std::fs::read(&dest).unwrap(), expected, "расшифрованный файл должен совпасть с исходными данными");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn aes128_roundtrip_and_iv_from_sequence() {
        for i in 0..3 {
            let mut iv = [0u8; 16];
            iv[15] = i as u8;
            assert_eq!(decrypt_aes128(&KEY16, &iv, encrypt_segment(i)).unwrap(), plain_segment(i));
        }
        assert!(decrypt_aes128(&KEY16, &[0; 16], vec![1, 2, 3]).is_err());
    }

    #[test]
    fn cancelled_download_reports_cancelled() {
        let base = mock_server(Arc::new(vec![]), Arc::new(AtomicU32::new(0)));
        let dir = tmp_dir("cancel");
        let r = download_hls(&Http::new(), &Http::for_downloads(), &format!("{base}/plain.m3u8"), &[], "auto", &dir.join("c.part"), &|_| {}, &AtomicBool::new(true));
        assert!(matches!(r, Err(Error::Cancelled)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
