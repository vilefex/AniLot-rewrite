//! Минимальный разбор HLS-плейлистов (выбор качества и загрузка).

use crate::http::absolutize;

#[derive(Clone, Debug, PartialEq)]
pub struct HlsVariant {
    pub bandwidth: u64,
    pub height: u32,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HlsSubtitle {
    pub label: String,
    pub url: String,
}

#[derive(Clone, Debug, Default)]
pub struct Master {
    pub variants: Vec<HlsVariant>,
    pub subtitles: Vec<HlsSubtitle>,
}

fn attr(line: &str, key: &str) -> Option<String> {
    let needle = format!("{key}=");
    let mut start = 0;
    while let Some(pos) = line[start..].find(&needle) {
        let abs = start + pos;
        // ключ должен начинаться после ':' или ','
        let ok = abs == 0 || matches!(line.as_bytes()[abs - 1], b':' | b',');
        if ok {
            let rest = &line[abs + needle.len()..];
            return if let Some(stripped) = rest.strip_prefix('"') {
                stripped.split('"').next().map(str::to_string)
            } else {
                rest.split(',').next().map(str::to_string)
            };
        }
        start = abs + needle.len();
    }
    None
}

pub fn is_master(text: &str) -> bool {
    text.contains("#EXT-X-STREAM-INF")
}

pub fn parse_master(text: &str, base: &str) -> Master {
    let mut master = Master::default();
    let mut pending: Option<(u64, u32)> = None;
    for line in text.lines().map(str::trim) {
        if let Some(rest) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            let bandwidth = attr(rest, "BANDWIDTH").and_then(|v| v.parse().ok()).unwrap_or(0);
            let height = attr(rest, "RESOLUTION")
                .and_then(|r| r.split('x').nth(1).and_then(|h| h.parse().ok()))
                .unwrap_or(0);
            pending = Some((bandwidth, height));
        } else if line.starts_with("#EXT-X-MEDIA:") && line.contains("TYPE=SUBTITLES") {
            if let Some(uri) = attr(line, "URI") {
                master.subtitles.push(HlsSubtitle {
                    label: attr(line, "NAME").unwrap_or_else(|| "Субтитры".into()),
                    url: absolutize(base, &uri),
                });
            }
        } else if !line.is_empty() && !line.starts_with('#') {
            if let Some((bandwidth, height)) = pending.take() {
                master.variants.push(HlsVariant { bandwidth, height, url: absolutize(base, line) });
            }
        }
    }
    master.variants.sort_by(|a, b| b.height.cmp(&a.height).then(b.bandwidth.cmp(&a.bandwidth)));
    master
}

#[derive(Clone, Debug, Default)]
pub struct MediaPlaylist {
    pub segments: Vec<String>,
    pub encrypted: bool,
    pub init_map: Option<String>,
}

pub fn parse_media(text: &str, base: &str) -> MediaPlaylist {
    let mut pl = MediaPlaylist::default();
    for line in text.lines().map(str::trim) {
        if let Some(rest) = line.strip_prefix("#EXT-X-KEY:") {
            if attr(rest, "METHOD").map(|m| m != "NONE").unwrap_or(false) {
                pl.encrypted = true;
            }
        } else if let Some(rest) = line.strip_prefix("#EXT-X-MAP:") {
            pl.init_map = attr(rest, "URI").map(|u| absolutize(base, &u));
        } else if !line.is_empty() && !line.starts_with('#') {
            pl.segments.push(absolutize(base, line));
        }
    }
    pl
}

#[cfg(test)]
mod tests {
    use super::*;

    const MASTER: &str = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=640x360\n360/index.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=2800000,RESOLUTION=1920x1080,CODECS=\"avc1\"\n1080/index.m3u8\n#EXT-X-MEDIA:TYPE=SUBTITLES,NAME=\"Русский\",URI=\"sub/ru.vtt\"\n";

    #[test]
    fn master_sorted_by_height() {
        let m = parse_master(MASTER, "https://cdn.example/v/master.m3u8");
        assert_eq!(m.variants[0].height, 1080);
        assert_eq!(m.variants[0].url, "https://cdn.example/v/1080/index.m3u8");
        assert_eq!(m.subtitles[0].label, "Русский");
    }

    #[test]
    fn media_detects_encryption() {
        let pl = parse_media("#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"k\"\n#EXTINF:4,\na.ts\n", "https://x/y/p.m3u8");
        assert!(pl.encrypted);
        assert_eq!(pl.segments, vec!["https://x/y/a.ts"]);
    }
}
