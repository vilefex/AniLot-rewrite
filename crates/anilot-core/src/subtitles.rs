//! Субтитры: WebVTT / SubRip / ASS (SSA) и поиск ссылок на дорожки в страницах плееров.

use crate::http::{absolutize, Http};
use crate::Result;
use regex::Regex;
use std::sync::LazyLock;

#[derive(Clone, Debug, PartialEq)]
pub struct Cue {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SubtitleTrack {
    pub label: String,
    pub url: String,
}

/// Реплика, которую нужно показывать в момент `time` (секунды).
pub fn text_at(cues: &[Cue], time: f64) -> Option<&str> {
    // cues отсортированы по start; ищем последнюю начатую реплику и проверяем конец
    let idx = cues.partition_point(|c| c.start <= time);
    cues[..idx]
        .iter()
        .rev()
        .take(8) // реплики могут пересекаться — смотрим несколько последних
        .find(|c| time < c.end)
        .map(|c| c.text.as_str())
}

/// Определяет формат и возвращает реплики по возрастанию времени начала.
pub fn parse(text: &str) -> Vec<Cue> {
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n").replace('\r', "\n");
    let head = text.trim_start();
    let mut cues = if head.starts_with("WEBVTT") {
        parse_vtt_like(&text, true)
    } else if text.contains("[Events]") || text.contains("Dialogue:") {
        parse_ass(&text)
    } else {
        parse_vtt_like(&text, false)
    };
    cues.retain(|c| !c.text.trim().is_empty() && c.end > c.start);
    cues.sort_by(|a, b| a.start.partial_cmp(&b.start).unwrap_or(std::cmp::Ordering::Equal));
    cues
}

static TAGS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]*>").unwrap());
static ASS_TAGS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{[^}]*\}").unwrap());

fn clean_markup(s: &str) -> String {
    let s = TAGS.replace_all(s, "");
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ")
        .trim()
        .to_string()
}

/// `00:01:02.345`, `01:02.345`, `00:01:02,345`
pub fn parse_timestamp(s: &str) -> Option<f64> {
    let s = s.trim().replace(',', ".");
    let parts: Vec<&str> = s.split(':').collect();
    let nums: Option<Vec<f64>> = parts.iter().map(|p| p.trim().parse::<f64>().ok()).collect();
    let nums = nums?;
    match nums.as_slice() {
        [h, m, s] => Some(h * 3600.0 + m * 60.0 + s),
        [m, s] => Some(m * 60.0 + s),
        [s] => Some(*s),
        _ => None,
    }
}

fn parse_vtt_like(text: &str, _vtt: bool) -> Vec<Cue> {
    let mut cues = Vec::new();
    for block in text.split("\n\n") {
        let lines: Vec<&str> = block.lines().collect();
        let Some(idx) = lines.iter().position(|l| l.contains("-->")) else { continue };
        let mut parts = lines[idx].splitn(2, "-->");
        let start = parts.next().and_then(parse_timestamp);
        let end = parts
            .next()
            .and_then(|r| r.trim().split_whitespace().next().and_then(parse_timestamp));
        let (Some(start), Some(end)) = (start, end) else { continue };
        let body = lines[idx + 1..].join("\n");
        cues.push(Cue { start, end, text: clean_markup(&body) });
    }
    cues
}

fn parse_ass(text: &str) -> Vec<Cue> {
    let mut cues = Vec::new();
    let mut in_events = false;
    let (mut i_start, mut i_end, mut i_text, mut n_fields) = (1usize, 2usize, 9usize, 10usize);
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            in_events = line.eq_ignore_ascii_case("[events]");
            continue;
        }
        if !in_events {
            continue;
        }
        if let Some(fmt) = line.strip_prefix("Format:") {
            let fields: Vec<String> = fmt.split(',').map(|f| f.trim().to_lowercase()).collect();
            n_fields = fields.len();
            i_start = fields.iter().position(|f| f == "start").unwrap_or(1);
            i_end = fields.iter().position(|f| f == "end").unwrap_or(2);
            i_text = fields.iter().position(|f| f == "text").unwrap_or(n_fields.saturating_sub(1));
        } else if let Some(dialogue) = line.strip_prefix("Dialogue:") {
            let fields: Vec<&str> = dialogue.splitn(n_fields, ',').collect();
            if fields.len() < n_fields {
                continue;
            }
            let (Some(start), Some(end)) =
                (parse_timestamp(fields[i_start]), parse_timestamp(fields[i_end]))
            else {
                continue;
            };
            let raw = fields[i_text];
            let text = ASS_TAGS
                .replace_all(raw, "")
                .replace("\\N", "\n")
                .replace("\\n", "\n")
                .replace("\\h", " ");
            cues.push(Cue { start, end, text: text.trim().to_string() });
        }
    }
    cues
}

static TRACK_TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)<track\b[^>]*>").unwrap());
static ATTR_SRC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)\bsrc\s*=\s*["']([^"']+)["']"#).unwrap());
static ATTR_LABEL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)\b(?:label|srclang)\s*=\s*["']([^"']+)["']"#).unwrap());
static PLAYERJS_SUB: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)["']subtitle["']\s*:\s*["']([^"']+)["']"#).unwrap());
static BRACKET_URL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"\[([^\]]+)\]\s*((?:https?:)?//[^,\s"'<>\]]+)"#).unwrap());
static JSON_FILE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)["'](?:file|src|url)["']\s*:\s*["']([^"']+\.(?:vtt|srt|ass|ssa)(?:\?[^"']*)?)["']"#).unwrap()
});
static JSON_LABEL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)["'](?:label|lang|name)["']\s*:\s*["']([^"']+)["']"#).unwrap());
static SUB_EXT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\.(vtt|srt|ass|ssa)(\?|#|$)").unwrap());

/// Ищет в тексте страницы/JSON ссылки на файлы субтитров.
pub fn find_tracks(text: &str, base_url: &str) -> Vec<SubtitleTrack> {
    let mut tracks: Vec<SubtitleTrack> = Vec::new();
    let mut add = |label: String, link: &str| {
        let url = absolutize(base_url, link);
        if !SUB_EXT.is_match(&url) || tracks.iter().any(|t| t.url == url) {
            return;
        }
        let label = if label.trim().is_empty() { format!("Дорожка {}", tracks.len() + 1) } else { label };
        tracks.push(SubtitleTrack { label, url });
    };

    // 1) <track src=… label=…>
    for m in TRACK_TAG.find_iter(text) {
        let tag = m.as_str();
        if let Some(src) = ATTR_SRC.captures(tag) {
            let label = ATTR_LABEL.captures(tag).map(|c| c[1].to_string()).unwrap_or_default();
            add(label, &src[1]);
        }
    }
    // 2) playerjs: "subtitle":"[Русский]https://a.vtt,[English]https://b.vtt"
    for m in PLAYERJS_SUB.captures_iter(text) {
        let value = m[1].replace("\\/", "/");
        let mut any = false;
        for b in BRACKET_URL.captures_iter(&value) {
            any = true;
            add(b[1].to_string(), &b[2]);
        }
        if !any {
            add(String::new(), value.trim());
        }
    }
    // 3) JSON/JS: {"file":"https://x.vtt","label":"Russian"}
    for m in JSON_FILE.captures_iter(text) {
        let whole = m.get(0).unwrap();
        let from = whole.start().saturating_sub(120);
        let to = (whole.end() + 120).min(text.len());
        // границы по char boundary
        let from = (from..=whole.start()).find(|i| text.is_char_boundary(*i)).unwrap_or(whole.start());
        let to = (whole.end()..=to).rev().find(|i| text.is_char_boundary(*i)).unwrap_or(whole.end());
        let label = JSON_LABEL.captures(&text[from..to]).map(|c| c[1].to_string()).unwrap_or_default();
        add(label, &m[1].replace("\\/", "/"));
    }
    tracks
}

/// Скачивает и разбирает файл субтитров.
pub fn load(http: &Http, track: &SubtitleTrack, headers: &[(&str, &str)]) -> Result<Vec<Cue>> {
    let resp = http.get_retry(&track.url, headers, 2)?;
    if !resp.ok() {
        return Err(crate::Error::Status(resp.status));
    }
    Ok(parse(&resp.text()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_vtt() {
        let cues = parse("WEBVTT\n\n00:00:01.000 --> 00:00:03.500 align:start\n<i>Привет</i>\nмир\n\n00:00:04.000 --> 00:00:05.000\nПока\n");
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0].text, "Привет\nмир");
        assert_eq!(text_at(&cues, 2.0), Some("Привет\nмир"));
        assert_eq!(text_at(&cues, 3.7), None);
    }

    #[test]
    fn parses_srt() {
        let cues = parse("1\n00:00:01,000 --> 00:00:02,000\nOne\n\n2\n00:01:00,500 --> 00:01:02,000\nTwo\n");
        assert_eq!(cues.len(), 2);
        assert!((cues[1].start - 60.5).abs() < 1e-9);
    }

    #[test]
    fn parses_ass_with_commas_and_tags() {
        let ass = "[Script Info]\nTitle: x\n\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\nDialogue: 0,0:00:01.00,0:00:02.50,Default,,0,0,0,,{\\an8}Hello, world\\Nsecond\n";
        let cues = parse(ass);
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].text, "Hello, world\nsecond");
        assert!((cues[0].end - 2.5).abs() < 1e-9);
    }

    #[test]
    fn finds_tracks_in_html_and_playerjs() {
        let html = r#"<video><track kind="subtitles" src="/s/ru.vtt" label="Русский"></video>
            <script>var p = {"subtitle":"[English]https:\/\/cdn.x\/en.srt,[Deutsch]https:\/\/cdn.x\/de.ass"};</script>"#;
        let tracks = find_tracks(html, "https://player.example/embed/1");
        assert_eq!(tracks.len(), 3);
        assert_eq!(tracks[0].url, "https://player.example/s/ru.vtt");
        assert_eq!(tracks[0].label, "Русский");
        assert_eq!(tracks[1].label, "English");
    }
}
