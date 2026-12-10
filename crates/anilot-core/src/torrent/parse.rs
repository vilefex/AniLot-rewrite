//! Разбор названий раздач и файлов: разрешение, источник, диапазон серий, годы, команды озвучки.
//!
//! Названия на трекерах не стандартизированы, поэтому все функции здесь консервативны: если признак
//! не найден, возвращается «неизвестно», а не догадка.

use regex::Regex;
use std::sync::LazyLock;

macro_rules! rx {
    ($pattern:expr) => {{
        static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new($pattern).unwrap());
        &*RE
    }};
}

/// Источник видео; порядок вариантов = порядок предпочтения (Remux лучше всего).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    #[default]
    Unknown,
    Dvd,
    Tv,
    WebRip,
    WebDl,
    BdRip,
    Remux,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    /// Высота кадра (2160, 1080, 720…); 0 — не указана.
    pub height: u32,
    pub source: Source,
    pub hevc: bool,
    pub bit10: bool,
    /// Диапазон серий, который раздача содержит (включительно).
    pub range: Option<(i32, i32)>,
    /// Годы выхода, указанные в названии (минимум и максимум).
    pub years: Option<(i32, i32)>,
}

pub fn parse_title(title: &str) -> Info {
    let lower = title.to_lowercase();
    Info {
        height: height_of(title),
        source: source_of(&lower),
        hevc: lower.contains("hevc") || lower.contains("x265") || lower.contains("h.265") || lower.contains("h265"),
        bit10: lower.contains("10bit") || lower.contains("10-bit") || lower.contains("10 bit") || lower.contains("hi10"),
        range: episode_range(title),
        years: years_of(title),
    }
}

/// Высота кадра из названия. `0`, если не указана.
pub fn height_of(title: &str) -> u32 {
    let mut best = 0u32;
    if rx!(r"(?i)(?:^|[^a-z0-9])(?:4k|uhd)(?:[^a-z0-9]|$)").is_match(title) {
        best = 2160;
    }
    for c in rx!(r"(\d{3,4})\s?[x×]\s?(\d{3,4})").captures_iter(title) {
        if let Ok(h) = c[2].parse::<u32>() {
            if [2160, 1440, 1080, 720, 576, 480, 360].contains(&h) {
                best = best.max(h);
            }
        }
    }
    for c in rx!(r"(?i)(?:^|[^0-9])(2160|1440|1080|720|576|480|360)\s?[pi](?:[^a-z0-9]|$)").captures_iter(title) {
        best = best.max(c[1].parse().unwrap_or(0));
    }
    for c in rx!(r"[\[(]\s?(2160|1440|1080|720|480)\s?[\])]").captures_iter(title) {
        best = best.max(c[1].parse().unwrap_or(0));
    }
    if best == 0 {
        // Без явного разрешения: BD/Remux в аниме почти всегда 1080p, DVD — 480p.
        let lower = title.to_lowercase();
        if lower.contains("remux") || lower.contains("bdrip") || lower.contains("blu-ray") || lower.contains("bluray") {
            best = 1080;
        } else if lower.contains("dvd") {
            best = 480;
        }
    }
    best
}

fn source_of(lower: &str) -> Source {
    if lower.contains("remux") {
        Source::Remux
    } else if rx!(r"bdrip|bd-rip|blu-?ray|(?:^|[^a-z])bd(?:[^a-z]|$)|bdmv").is_match(lower) {
        Source::BdRip
    } else if lower.contains("web-dl") || lower.contains("webdl") {
        Source::WebDl
    } else if rx!(r"web-?rip|(?:^|[^a-z])web(?:[^a-z]|$)").is_match(lower) {
        Source::WebRip
    } else if rx!(r"hdtv|tvrip|tv-rip|satrip|hdrip").is_match(lower) {
        Source::Tv
    } else if lower.contains("dvd") {
        Source::Dvd
    } else {
        Source::Unknown
    }
}

fn plausible_episode(n: i32) -> bool {
    (0..2500).contains(&n) && !(1900..=2100).contains(&n)
}

/// Диапазон серий: `[01-12 из 12]`, `[12 из 12]`, `1-24`, `S01E05`, `- 05`.
pub fn episode_range(title: &str) -> Option<(i32, i32)> {
    let n = |s: &str| s.parse::<i32>().ok();
    if let Some(c) = rx!(r"(?i)(\d{1,4})\s*[-–~]\s*(\d{1,4})\s*(?:из|of)\s*\d{1,4}").captures(title) {
        let (a, b) = (n(&c[1])?, n(&c[2])?);
        if a <= b && plausible_episode(b) {
            return Some((a, b));
        }
    }
    if let Some(c) = rx!(r"(?i)[\[(]\s*(\d{1,4})\s*(?:из|of)\s*\d{1,4}\s*[\])]").captures(title) {
        let b = n(&c[1])?;
        if b >= 1 && plausible_episode(b) {
            return Some((1, b));
        }
    }
    for c in rx!(r"(?i)(?:^|[\s\[(,])(?:eps?\.?|episodes?|серии|серия)?\s*(\d{1,4})\s*[-–~]\s*(\d{1,4})(?:v\d)?(?:$|[\s\]),.+])")
        .captures_iter(title)
    {
        let (a, b) = (n(&c[1])?, n(&c[2])?);
        if a < b && plausible_episode(a) && plausible_episode(b) {
            return Some((a, b));
        }
    }
    if let Some(c) = rx!(r"(?i)(?:\bs\d{1,2}e|(?:^|[\s\[(._-])e(?:p|pisode)?\.?\s?)(\d{1,4})(?:v\d)?(?:$|[^0-9a-z])").captures(title) {
        let e = n(&c[1])?;
        if plausible_episode(e) {
            return Some((e, e));
        }
    }
    if let Some(c) = rx!(r"\s[-–]\s(\d{1,4})(?:v\d)?(?:\s|\[|\(|\.|$)").captures(title) {
        let e = n(&c[1])?;
        if plausible_episode(e) {
            return Some((e, e));
        }
    }
    None
}

/// Годы в названии (`(2023)`, `(2023-2024)`, `2019`); разрешения вроде `1920x1080` не считаются.
pub fn years_of(title: &str) -> Option<(i32, i32)> {
    let chars: Vec<char> = title.chars().collect();
    let mut years: Vec<i32> = Vec::new();
    for m in rx!(r"(?:19|20)\d{2}").find_iter(title) {
        let start = title[..m.start()].chars().count();
        let end = start + 4;
        let before = start.checked_sub(1).and_then(|i| chars.get(i)).copied();
        let after = chars.get(end).copied();
        if before.is_some_and(|c| c.is_ascii_digit()) || after.is_some_and(|c| c.is_ascii_digit()) {
            continue;
        }
        if after.is_some_and(|c| matches!(c, 'x' | 'X' | '×' | 'p' | 'P' | 'i')) || before.is_some_and(|c| matches!(c, 'x' | 'X' | '×')) {
            continue;
        }
        years.push(m.as_str().parse().ok()?);
    }
    Some((*years.iter().min()?, *years.iter().max()?))
}

/// Размер из строки вида «15.74 GB», «1.4 GiB», «810,12 MB».
pub fn parse_size(text: &str) -> u64 {
    let t = text.replace('\u{a0}', " ").replace("&nbsp;", " ");
    let Some(c) = rx!(r"(?i)([\d.,]+)\s*(tib|tb|gib|gb|mib|mb|kib|kb|b)\b").captures(&t) else { return 0 };
    let value: f64 = c[1].replace(',', ".").parse().unwrap_or(0.0);
    let mult = match c[2].to_lowercase().as_str() {
        "tib" | "tb" => 1u64 << 40,
        "gib" | "gb" => 1 << 30,
        "mib" | "mb" => 1 << 20,
        "kib" | "kb" => 1 << 10,
        _ => 1,
    };
    (value * mult as f64) as u64
}

/// Название для поискового запроса: без номера сезона и знаков препинания.
pub fn clean_query_title(title: &str) -> String {
    let s = rx!(r"(?i)[\s:\-–]*(?:\d+\s*(?:-?(?:й|ой|ый))?\s*сезон|сезон\s*\d+|season\s*\d+|\d+(?:st|nd|rd|th)\s+season)\s*$")
        .replace(title.trim(), "")
        .into_owned();
    let s = s.replace(['\'', '’'], "");
    let s = rx!(r#"[:!?.,"“”()\[\]/\\|~*;&]"#).replace_all(&s, " ").into_owned();
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `[Группа]` в начале названия (Nyaa и аниме-релиз-группы).
pub fn release_group(title: &str) -> Option<String> {
    rx!(r"^\s*\[([^\]]{2,40})\]").captures(title).map(|c| c[1].trim().to_string())
}

/// Команды озвучки из последнего сегмента через `|`:
/// `… 1080p | D, L | DreamCast, StudioBand, AniLibria` → `[DreamCast, StudioBand, AniLibria]`.
pub fn voices_from_title(title: &str) -> Vec<String> {
    const TAGS: [&str; 22] = [
        "d", "l", "p", "p1", "p2", "a", "vo", "mvo", "dvo", "avo", "sub", "subs", "rus", "ru", "jap", "jp", "eng", "en", "sd",
        "hd", "original", "raw",
    ];
    let segments: Vec<&str> = title.split('|').collect();
    if segments.len() < 2 {
        return Vec::new();
    }
    let last = segments[segments.len() - 1];
    let mut out: Vec<String> = Vec::new();
    for token in last.split([',', '+', '/', ';']) {
        let name = token.trim().trim_matches(|c: char| matches!(c, '[' | ']' | '(' | ')')).trim().to_string();
        let lower = name.to_lowercase();
        if name.chars().count() < 2 || name.chars().count() > 40 || TAGS.contains(&lower.as_str()) {
            continue;
        }
        if name.chars().all(|c| c.is_ascii_digit() || c.is_ascii_punctuation() || c == ' ') {
            continue;
        }
        if lower.starts_with("sub") || lower.starts_with("субтитр") {
            continue; // «Субтитры» — тег, а не команда
        }
        if !out.iter().any(|n| n.eq_ignore_ascii_case(&name)) {
            out.push(name);
        }
        if out.len() >= 6 {
            break;
        }
    }
    out
}

pub fn is_video(path: &str) -> bool {
    let lower = path.to_lowercase();
    [".mkv", ".mp4", ".webm", ".avi", ".m2ts", ".ts", ".mov", ".m4v", ".wmv"].iter().any(|e| lower.ends_with(e))
}

pub fn is_subtitle(path: &str) -> bool {
    let lower = path.to_lowercase();
    [".srt", ".ass", ".ssa", ".vtt"].iter().any(|e| lower.ends_with(e))
}

/// Файлы, которые не являются серией: ноп/нэд, трейлеры, превью, сэмплы.
pub fn is_extra(path: &str) -> bool {
    rx!(r"(?i)(?:^|[^a-z0-9])(?:sample|ncop\d*|nced\d*|creditless|trailer|promo|menu|pv\d*|cm\d*|preview|extra|extras|bonus|clean\s?(?:op|ed))(?:[^a-z0-9]|$)")
        .is_match(path)
}

/// Номер серии по имени файла внутри раздачи.
pub fn file_episode(path: &str) -> Option<i32> {
    let base = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let stem = match base.rsplit_once('.') {
        Some((s, e)) if e.len() <= 4 => s,
        _ => base,
    };
    let cleaned = rx!(
        r"(?i)\b(?:\d{3,4}p|\d{3,4}x\d{3,4}|[hx]\.?26[45]|hevc|avc|av1|aac|flac|ac3|dts|opus|hi10p?|10\s?-?bit|8\s?-?bit|\d\.\d|crc32)\b|\[[0-9a-f]{8}\]"
    )
    .replace_all(stem, " ")
    .into_owned();
    let n = |s: &str| s.parse::<i32>().ok().filter(|v| plausible_episode(*v));
    if let Some(c) = rx!(r"(?i)s\d{1,2}\s?e(\d{1,4})").captures(&cleaned) {
        return n(&c[1]);
    }
    if let Some(c) = rx!(r"(?i)(?:^|[\s._\[(-])e(?:p|pisode)?\.?\s?(\d{1,4})(?:v\d)?(?:$|[\s._\])-])").captures(&cleaned) {
        return n(&c[1]);
    }
    if let Some(c) = rx!(r"(?i)(?:серия|серии)\s*(\d{1,4})|#(\d{1,4})").captures(&cleaned) {
        return c.get(1).or_else(|| c.get(2)).and_then(|m| n(m.as_str()));
    }
    if let Some(c) = rx!(r"\s-\s(\d{1,4})(?:v\d)?(?:$|[\s._\[(])").captures(&cleaned) {
        return n(&c[1]);
    }
    // Последнее «голое» число из 1–3 цифр (токены, разделённые пробелами и скобками).
    cleaned
        .split(|c: char| c.is_whitespace() || matches!(c, '.' | '_' | '[' | ']' | '(' | ')'))
        .filter_map(|token| {
            let digits = token.split('v').next().unwrap_or(token);
            let plain = (1..=3).contains(&digits.len()) && digits.chars().all(|c| c.is_ascii_digit());
            let suffix_ok = token.len() == digits.len() || token[digits.len()..].strip_prefix('v').is_some_and(|v| v.chars().all(|c| c.is_ascii_digit()));
            if plain && suffix_ok { n(digits) } else { None }
        })
        .last()
}

/// Признак мусора: музыка, книги, картинки — всё, что не видео.
pub fn is_noise(title: &str) -> bool {
    rx!(r"(?i)(?:^|[^a-z0-9])(?:flac|mp3|ost|soundtrack|lossless|cbz|pdf|epub|artbook|manga|manhwa|audiobook)(?:[^a-z0-9]|$)")
        .is_match(title)
}

/// Магнет или ссылка содержит личный ключ трекера (passkey): такая раздача портит рейтинг.
pub fn has_passkey(link: &str) -> bool {
    let l = link.to_lowercase();
    ["passkey=", "torrent_pass=", "?uk=", "&uk=", "&pk=", "?pk=", "authkey="].iter().any(|k| l.contains(k))
}

/// Разбор `&amp;`, `&quot;`, `&#39;`, `&nbsp;` и числовых сущностей.
pub fn unescape(text: &str) -> String {
    let s = text
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'");
    let s = rx!(r"&#(x?[0-9a-fA-F]+);")
        .replace_all(&s, |c: &regex::Captures| {
            let raw = &c[1];
            let code = match raw.strip_prefix('x') {
                Some(h) => u32::from_str_radix(h, 16).ok(),
                None => raw.parse::<u32>().ok(),
            };
            code.and_then(char::from_u32).map(String::from).unwrap_or_default()
        })
        .into_owned();
    s.replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolution_and_source() {
        let i = parse_title("Провожающая в последний путь Фрирен / Sousou no Frieren [S02] (2026) WEBRip 1080p от MoscowGolem | D, L | DreamCast");
        assert_eq!((i.height, i.source), (1080, Source::WebRip));
        assert_eq!(parse_title("Show (2019) BDRemux 2160p HEVC HDR").height, 2160);
        assert_eq!(parse_title("Show 1920x1080 x264").height, 1080);
        assert_eq!(parse_title("Show BDRip").height, 1080);
        assert_eq!(parse_title("Show [BD 720p]").source, Source::BdRip);
        assert!(parse_title("Show WEBRip-HEVC 1080p 10bit").hevc);
    }

    #[test]
    fn episode_ranges() {
        assert_eq!(episode_range("Title [TV] [01-12 из 12] [RUS(int), JAP+SUB] [1080p]"), Some((1, 12)));
        assert_eq!(episode_range("Title [12 из 12] [BDRip]"), Some((1, 12)));
        assert_eq!(episode_range("Sousou no Frieren - AniLiberty.TOP [WEBRip 1080p][HEVC][1-28]"), Some((1, 28)));
        assert_eq!(episode_range("[SubsPlease] Sousou no Frieren - 05 (1080p) [ABCD1234].mkv"), Some((5, 5)));
        assert_eq!(episode_range("Title S01E07 1080p WEB-DL"), Some((7, 7)));
        assert_eq!(episode_range("Title (2019-2020) BDRip 1080p"), None);
        assert_eq!(episode_range("[Group] Title - 1080p"), None);
    }

    #[test]
    fn years() {
        assert_eq!(years_of("Frieren (2023-2024) BDRip 1080p"), Some((2023, 2024)));
        assert_eq!(years_of("Frieren 1920x1080 2160p"), None);
        assert_eq!(years_of("Frieren [S02] (2026) WEBRip"), Some((2026, 2026)));
    }

    #[test]
    fn sizes() {
        assert_eq!(parse_size("15.74&nbsp;GB"), (15.74 * (1u64 << 30) as f64) as u64);
        assert_eq!(parse_size("1.4 GiB"), (1.4 * (1u64 << 30) as f64) as u64);
        assert_eq!(parse_size("810,12 MB"), (810.12 * (1u64 << 20) as f64) as u64);
        assert_eq!(parse_size("n/a"), 0);
    }

    #[test]
    fn query_titles() {
        assert_eq!(clean_query_title("Sousou no Frieren 2nd Season"), "Sousou no Frieren");
        assert_eq!(clean_query_title("Провожающая в последний путь Фрирен 2 сезон"), "Провожающая в последний путь Фрирен");
        assert_eq!(clean_query_title("Re:Zero kara - Hajimeru?"), "Re Zero kara - Hajimeru");
    }

    #[test]
    fn voices() {
        let v = voices_from_title("Фрирен [S02] (2026) WEBRip 1080p | D, L | DreamCast, StudioBand, AniBaza, AniLibria, Red Head Sound ");
        assert_eq!(v, vec!["DreamCast", "StudioBand", "AniBaza", "AniLibria", "Red Head Sound"]);
        assert!(voices_from_title("Фрирен WEBRip 1080p | D, L").is_empty());
        assert!(voices_from_title("Фрирен WEBRip 1080p").is_empty());
        assert_eq!(release_group("[SubsPlease] Title - 01").as_deref(), Some("SubsPlease"));
    }

    #[test]
    fn file_episodes() {
        assert_eq!(file_episode("[SubsPlease] Sousou no Frieren - 05 (1080p) [ABCD1234].mkv"), Some(5));
        assert_eq!(file_episode("Frieren/Frieren.S01E12.1080p.WEB-DL.mkv"), Some(12));
        assert_eq!(file_episode("[Group] Title [05][BDRip 1080p HEVC FLAC].mkv"), Some(5));
        assert_eq!(file_episode("Title (2023) - 03v2.mkv"), Some(3));
        assert_eq!(file_episode("Title EP07.mp4"), Some(7));
        assert_eq!(file_episode("Title 2 12.mkv"), Some(12));
        assert_eq!(file_episode("Title.mkv"), None);
        assert!(is_extra("Frieren/NCOP1.mkv") && is_extra("Extras/Sample.mkv") && !is_extra("Frieren - 01.mkv"));
    }

    #[test]
    fn filters() {
        assert!(is_noise("OST - Frieren [4 CD] (2023-2024) FLAC"));
        assert!(!is_noise("Frieren BDRip 1080p"));
        assert!(has_passkey("magnet:?xt=urn:btih:abc&tr=http://t/announce?passkey=zzz"));
        assert!(!has_passkey("magnet:?xt=urn:btih:abc&tr=udp://opentor.net:6969"));
        assert_eq!(unescape("A &amp; B &#34;x&#34; &#x41;"), "A & B \"x\" A");
    }
}
