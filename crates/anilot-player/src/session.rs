//! `PlayerSession`: всё, что нужно плееру для одной серии (ссылка, заголовки, субтитры, AniSkip).

use crate::error::{PlayerError, Result};
use crate::state::{EpisodeInfo, QualityVariant};
use anilot_core::aniskip::SkipMarkers;
use anilot_core::sources::ResolvedMedia;

/// Заголовки потока. `Debug` никогда не печатает значения (Referer, Cookie, токены).
#[derive(Clone, Default, PartialEq, Eq)]
pub struct StreamHeaders(Vec<(String, String)>);

impl std::fmt::Debug for StreamHeaders {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names: Vec<&str> = self.0.iter().map(|(k, _)| k.as_str()).collect();
        write!(f, "StreamHeaders({names:?}, values redacted)")
    }
}

impl StreamHeaders {
    /// Отбрасывает пустые имена и значения с переводами строк (подмена заголовков).
    pub fn new(pairs: impl IntoIterator<Item = (String, String)>) -> Result<Self> {
        let mut out = Vec::new();
        for (k, v) in pairs {
            let k = k.trim().to_string();
            if k.is_empty() || k.contains([':', '\r', '\n', ' ']) {
                return Err(PlayerError::InvalidArgument(format!(
                    "недопустимое имя HTTP-заголовка: {k:?}"
                )));
            }
            if v.contains(['\r', '\n', '\0']) {
                return Err(PlayerError::InvalidArgument(format!(
                    "значение заголовка {k} содержит перевод строки"
                )));
            }
            out.push((k, v));
        }
        Ok(Self(out))
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// Все заголовки, кроме тех, для которых у mpv есть отдельные опции.
    pub fn extra(&self) -> Vec<String> {
        self.0
            .iter()
            .filter(|(k, _)| {
                !k.eq_ignore_ascii_case("referer") && !k.eq_ignore_ascii_case("user-agent")
            })
            .map(|(k, v)| format!("{k}: {v}"))
            .collect()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalSubtitle {
    pub url: String,
    pub label: String,
    pub lang: String,
}

/// Ключ сохранённой позиции — тот же, что у `anilot_core::settings::save_position`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PositionKey {
    pub release_id: i64,
    pub source_id: i64,
    pub position: i64,
}

#[derive(Clone, Debug)]
pub struct PlayerSession {
    pub url: String,
    pub title: String,
    pub headers: StreamHeaders,
    pub start: f64,
    pub subtitles: Vec<ExternalSubtitle>,
    pub markers: Option<SkipMarkers>,
    pub variants: Vec<QualityVariant>,
    pub quality: String,
    pub episode: Option<EpisodeInfo>,
    pub position_key: Option<PositionKey>,
}

impl PlayerSession {
    pub fn new(url: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            title: title.into(),
            headers: StreamHeaders::default(),
            start: 0.0,
            subtitles: Vec::new(),
            markers: None,
            variants: Vec::new(),
            quality: String::new(),
            episode: None,
            position_key: None,
        }
    }

    /// Сессия из уже разобранного источника AniLot (Kodik, AniLiberty, Sibnet…): ссылка выбирается по
    /// предпочитаемому качеству, заголовки и субтитры передаются как есть.
    pub fn from_resolved(
        media: &ResolvedMedia,
        preferred_quality: &str,
        title: impl Into<String>,
    ) -> Result<Self> {
        let variant = media.pick(preferred_quality).ok_or_else(|| {
            PlayerError::InvalidArgument("у источника нет ни одной ссылки на видео".into())
        })?;
        let mut s = Self::new(variant.url.clone(), title);
        s.headers = StreamHeaders::new(media.headers.clone())?;
        s.quality = variant.label.clone();
        s.variants = media
            .variants
            .iter()
            .map(|v| QualityVariant {
                label: v.label.clone(),
                url: v.url.clone(),
            })
            .collect();
        s.subtitles = media
            .subtitles
            .iter()
            .map(|t| ExternalSubtitle {
                url: t.url.clone(),
                label: t.label.clone(),
                lang: String::new(),
            })
            .collect();
        s.markers = media.markers.clone();
        Ok(s)
    }

    /// Скачанная серия: путь к файлу, без заголовков.
    pub fn local(path: impl Into<String>, title: impl Into<String>) -> Self {
        Self::new(path, title)
    }

    pub fn is_local(&self) -> bool {
        !self.url.contains("://")
    }

    pub fn validate(&self) -> Result<()> {
        if self.url.trim().is_empty() {
            return Err(PlayerError::InvalidArgument(
                "пустая ссылка на видео".into(),
            ));
        }
        if self.url.contains(['\0', '\n', '\r']) {
            return Err(PlayerError::InvalidArgument(
                "ссылка содержит недопустимые символы".into(),
            ));
        }
        Ok(())
    }
}
