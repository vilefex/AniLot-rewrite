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

/// Ключ AES-128, действующий для группы сегментов.
#[derive(Clone, Debug, PartialEq)]
pub struct SegmentKey {
    pub uri: String,
    /// Вектор инициализации из плейлиста; без него берётся номер сегмента.
    pub iv: Option<[u8; 16]>,
}

#[derive(Clone, Debug, Default)]
pub struct MediaPlaylist {
    pub segments: Vec<String>,
    /// В плейлисте есть любое шифрование (метод, отличный от `NONE`).
    pub encrypted: bool,
    pub init_map: Option<String>,
    /// Ключи AES-128 в порядке появления.
    pub keys: Vec<SegmentKey>,
    /// Для каждого сегмента — индекс в `keys` (или `None`, если сегмент не зашифрован).
    pub segment_keys: Vec<Option<usize>>,
    /// `#EXT-X-MEDIA-SEQUENCE` (нужен для вектора по умолчанию).
    pub media_sequence: u64,
    /// Шифрование, которое нельзя расшифровать самим (SAMPLE-AES и т. п.).
    pub unsupported: Option<String>,
}

impl MediaPlaylist {
    /// Вектор инициализации сегмента: из плейлиста или номер сегмента (big-endian), как велит RFC 8216.
    pub fn iv_for(&self, index: usize) -> [u8; 16] {
        if let Some(Some(iv)) = self.segment_keys.get(index).map(|k| k.and_then(|k| self.keys[k].iv)) {
            return iv;
        }
        let mut iv = [0u8; 16];
        iv[8..].copy_from_slice(&(self.media_sequence + index as u64).to_be_bytes());
        iv
    }
}

/// `0x00112233…` (32 hex-символа) → 16 байт.
pub fn parse_iv(text: &str) -> Option<[u8; 16]> {
    let hex = text.trim().trim_start_matches("0x").trim_start_matches("0X");
    if hex.is_empty() || hex.len() > 32 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let padded = format!("{hex:0>32}");
    let mut out = [0u8; 16];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&padded[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

pub fn parse_media(text: &str, base: &str) -> MediaPlaylist {
    let mut pl = MediaPlaylist::default();
    let mut current: Option<usize> = None;
    for line in text.lines().map(str::trim) {
        if let Some(rest) = line.strip_prefix("#EXT-X-KEY:") {
            let method = attr(rest, "METHOD").unwrap_or_default();
            match method.as_str() {
                "" | "NONE" => current = None,
                "AES-128" => {
                    pl.encrypted = true;
                    match attr(rest, "URI") {
                        Some(uri) => {
                            pl.keys.push(SegmentKey {
                                uri: absolutize(base, &uri),
                                iv: attr(rest, "IV").and_then(|v| parse_iv(&v)),
                            });
                            current = Some(pl.keys.len() - 1);
                        }
                        None => pl.unsupported = Some("у ключа нет адреса".into()),
                    }
                }
                other => {
                    pl.encrypted = true;
                    pl.unsupported = Some(format!("шифрование {other}"));
                }
            }
        } else if let Some(rest) = line.strip_prefix("#EXT-X-MAP:") {
            pl.init_map = attr(rest, "URI").map(|u| absolutize(base, &u));
        } else if let Some(rest) = line.strip_prefix("#EXT-X-MEDIA-SEQUENCE:") {
            pl.media_sequence = rest.trim().parse().unwrap_or(0);
        } else if !line.is_empty() && !line.starts_with('#') {
            pl.segments.push(absolutize(base, line));
            pl.segment_keys.push(current);
        }
    }
    pl
}

/// Вариант мастер-плейлиста, ближайший к желаемому качеству (`"720"`, `"1080p"`);
/// для `"auto"` и неизвестного значения — самый качественный.
pub fn pick_variant<'a>(variants: &'a [HlsVariant], quality: &str) -> Option<&'a HlsVariant> {
    let want: Option<u32> = quality.trim().trim_end_matches('p').parse().ok();
    match want {
        Some(h) if variants.iter().any(|v| v.height > 0) => variants
            .iter()
            .filter(|v| v.height > 0)
            .min_by_key(|v| (v.height as i64 - h as i64).abs()),
        _ => variants.first(),
    }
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

    #[test]
    fn media_keys_ivs_and_sequence() {
        let text = "#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:7\n#EXT-X-KEY:METHOD=AES-128,URI=\"k1.key\"\n#EXTINF:4,\na.ts\n#EXT-X-KEY:METHOD=AES-128,URI=\"k2.key\",IV=0x000102030405060708090a0b0c0d0e0f\n#EXTINF:4,\nb.ts\n#EXT-X-KEY:METHOD=NONE\n#EXTINF:4,\nc.ts\n";
        let pl = parse_media(text, "https://x/y/p.m3u8");
        assert_eq!(pl.keys.len(), 2);
        assert_eq!(pl.keys[0].uri, "https://x/y/k1.key");
        assert_eq!(pl.segment_keys, vec![Some(0), Some(1), None]);
        assert!(pl.unsupported.is_none());
        let mut seq = [0u8; 16];
        seq[15] = 7;
        assert_eq!(pl.iv_for(0), seq);
        assert_eq!(pl.iv_for(1)[15], 0x0f);
        let sample = parse_media("#EXTM3U\n#EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"k\"\n#EXTINF:4,\na.ts\n", "https://x/p.m3u8");
        assert!(sample.unsupported.is_some());
    }

    #[test]
    fn picks_closest_variant() {
        let m = parse_master(MASTER, "https://cdn.example/v/master.m3u8");
        assert_eq!(pick_variant(&m.variants, "720").unwrap().height, 1080);
        assert_eq!(pick_variant(&m.variants, "480p").unwrap().height, 360);
        assert_eq!(pick_variant(&m.variants, "auto").unwrap().height, 1080);
    }
}
