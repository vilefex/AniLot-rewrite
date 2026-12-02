//! Загрузка серий: прямой файл (mp4/webm) или HLS без шифрования (склейка сегментов в .ts).

use crate::hls;
use crate::http::Http;
use crate::sources::{ResolvedMedia, StreamVariant};
use crate::storage::{now_secs, Storage};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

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
    let is_hls = variant.url.split(['?', '#']).next().unwrap_or("").ends_with(".m3u8")
        || variant.url.contains(":hls:manifest");
    let ext = if is_hls { "ts" } else if variant.url.contains(".webm") { "webm" } else { "mp4" };
    let path = folder.join(format!("{:03} {}.{ext}", req.position, safe_name(req.episode_name)));
    let tmp = path.with_extension(format!("{ext}.part"));
    let headers = media.header_refs();

    let result = if is_hls {
        download_hls(http, &variant.url, &headers, &tmp, progress, cancel)
    } else {
        download_file(http, &variant.url, &headers, &tmp, progress, cancel)
    };
    if let Err(e) = result {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    std::fs::rename(&tmp, &path)?;
    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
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

fn copy_with_progress(
    mut reader: impl Read,
    out: &mut File,
    total: Option<u64>,
    done: &mut u64,
    progress: &dyn Fn(f64),
    cancel: &AtomicBool,
) -> Result<()> {
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let n = reader.read(&mut buf)?;
        if n == 0 {
            return Ok(());
        }
        out.write_all(&buf[..n])?;
        *done += n as u64;
        if let Some(t) = total.filter(|t| *t > 0) {
            progress((*done as f64 / t as f64).min(1.0));
        }
    }
}

fn download_file(
    http: &Http,
    url: &str,
    headers: &[(&str, &str)],
    dest: &Path,
    progress: &dyn Fn(f64),
    cancel: &AtomicBool,
) -> Result<()> {
    let (status, len, reader) = http.open_stream(url, headers)?;
    if !(200..300).contains(&status) {
        return Err(Error::Status(status));
    }
    let mut out = File::create(dest)?;
    let mut done = 0;
    copy_with_progress(reader, &mut out, len, &mut done, progress, cancel)?;
    progress(1.0);
    Ok(())
}

fn download_hls(
    http: &Http,
    url: &str,
    headers: &[(&str, &str)],
    dest: &Path,
    progress: &dyn Fn(f64),
    cancel: &AtomicBool,
) -> Result<()> {
    let text = http.get_retry(url, headers, 3)?.text();
    let (playlist_url, playlist_text) = if hls::is_master(&text) {
        let master = hls::parse_master(&text, url);
        let best = master.variants.first().ok_or_else(|| Error::msg("пустой мастер-плейлист"))?;
        (best.url.clone(), http.get_retry(&best.url, headers, 3)?.text())
    } else {
        (url.to_string(), text)
    };
    let media = hls::parse_media(&playlist_text, &playlist_url);
    if media.encrypted {
        return Err(Error::msg("HLS с шифрованием не поддерживается для загрузки"));
    }
    if media.segments.is_empty() {
        return Err(Error::msg("в плейлисте нет сегментов"));
    }
    let mut out = File::create(dest)?;
    if let Some(init) = &media.init_map {
        out.write_all(&http.get_retry(init, headers, 3)?.body)?;
    }
    let total = media.segments.len();
    for (i, seg) in media.segments.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let resp = http.get_retry(seg, headers, 4)?;
        if !resp.ok() {
            return Err(Error::Status(resp.status));
        }
        out.write_all(&resp.body)?;
        progress((i + 1) as f64 / total as f64);
    }
    Ok(())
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
}
