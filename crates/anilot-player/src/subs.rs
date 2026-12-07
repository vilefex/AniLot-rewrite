//! Субтитры: libass, папка шрифтов фансаба, перекрытие стилей ASS и задержка.
//!
//! mpv рисует ASS/SSA встроенной libass (`sub-ass=yes`). Здесь собраны настройки, которые на неё влияют:
//!
//! * **Папка шрифтов** (`sub-fonts-dir`): фансаб-релизы называют шрифты, которых нет в системе (`Gandhi Sans`,
//!   `Trebuchet MS`…). Все `.ttf/.otf/.ttc/.otb` из пользовательской папки (с подпапками) доступны libass; шрифты,
//!   вложенные в mkv, подхватывает `embeddedfonts=yes`. Для локального файла (скачанная серия) рядом ищется
//!   `Fonts/` — так работают релизы вида «видео + `Fonts` + `Subs`».
//! * **Перекрытие стилей** ([`AssOverride`]): по умолчанию ASS рисуется ровно как задумал автор; пользователь может
//!   наложить свой стиль поверх стилей скрипта ([`AssStyle`]), масштабировать, принудить или убрать теги.
//! * **Задержка** (`sub-delay`, секунды, ±60): сдвигает все дорожки, в том числе ASS.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Режим `sub-ass-override` mpv.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AssOverride {
    /// Стили и позиционирование скрипта нетронуты (`no`).
    #[default]
    Native,
    /// Наложить собственный стиль [`AssStyle`] поверх стилей скрипта (`yes`).
    Style,
    /// То же и масштаб/положение из настроек (`scale`).
    Scale,
    /// Принудительно применить все пользовательские параметры (`force`).
    Force,
    /// Убрать из ASS все теги и стили, оставить текст (`strip`).
    Strip,
}

impl AssOverride {
    pub fn mpv_value(self) -> &'static str {
        match self {
            AssOverride::Native => "no",
            AssOverride::Style => "yes",
            AssOverride::Scale => "scale",
            AssOverride::Force => "force",
            AssOverride::Strip => "strip",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            AssOverride::Native => "как в файле",
            AssOverride::Style => "свой стиль",
            AssOverride::Scale => "свой стиль + масштаб",
            AssOverride::Force => "принудительно",
            AssOverride::Strip => "без тегов",
        }
    }

    pub const ALL: [AssOverride; 5] =
        [AssOverride::Native, AssOverride::Style, AssOverride::Scale, AssOverride::Force, AssOverride::Strip];
}

/// Собственный стиль плеера, накладываемый на стили ASS (`sub-ass-style-overrides`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct AssStyle {
    pub font: String,
    pub size: Option<u32>,
    pub bold: Option<bool>,
    pub outline: Option<f32>,
    pub shadow: Option<f32>,
    pub margin_v: Option<u32>,
    /// `#RRGGBB`
    pub color: Option<String>,
}

fn clean_token(s: &str) -> String {
    s.chars().filter(|c| !matches!(c, ',' | '=' | '\n' | '\r' | '\0' | '&')).collect::<String>().trim().to_string()
}

/// `#RRGGBB` → `&H00BBGGRR` (ASS хранит цвет как BGR).
pub fn ass_color(hex: &str) -> Option<String> {
    let h = hex.strip_prefix('#')?;
    if h.len() != 6 || !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let (r, g, b) = (&h[0..2], &h[2..4], &h[4..6]);
    Some(format!("&H00{}{}{}", b.to_ascii_uppercase(), g.to_ascii_uppercase(), r.to_ascii_uppercase()))
}

impl AssStyle {
    pub fn is_empty(&self) -> bool {
        self.font.trim().is_empty()
            && self.size.is_none()
            && self.bold.is_none()
            && self.outline.is_none()
            && self.shadow.is_none()
            && self.margin_v.is_none()
            && self.color.is_none()
    }

    /// Приводит значения к разумным пределам (повреждённый JSON не должен ломать libass).
    pub fn sanitize(&mut self) {
        self.font = clean_token(&self.font);
        self.size = self.size.map(|v| v.clamp(8, 200));
        self.outline = self.outline.filter(|v| v.is_finite()).map(|v| v.clamp(0.0, 10.0));
        self.shadow = self.shadow.filter(|v| v.is_finite()).map(|v| v.clamp(0.0, 10.0));
        self.margin_v = self.margin_v.map(|v| v.min(600));
        if self.color.as_deref().is_some_and(|c| ass_color(c).is_none()) {
            self.color = None;
        }
    }

    /// Значение `sub-ass-style-overrides`: `FontName=…,FontSize=…,…`. Пустая строка сбрасывает перекрытие.
    pub fn to_overrides(&self) -> String {
        let mut p: Vec<String> = Vec::new();
        let font = clean_token(&self.font);
        if !font.is_empty() {
            p.push(format!("FontName={font}"));
        }
        if let Some(v) = self.size {
            p.push(format!("FontSize={}", v.clamp(8, 200)));
        }
        if let Some(v) = self.bold {
            p.push(format!("Bold={}", if v { -1 } else { 0 }));
        }
        if let Some(v) = self.outline.filter(|v| v.is_finite()) {
            p.push(format!("Outline={:.1}", v.clamp(0.0, 10.0)));
        }
        if let Some(v) = self.shadow.filter(|v| v.is_finite()) {
            p.push(format!("Shadow={:.1}", v.clamp(0.0, 10.0)));
        }
        if let Some(v) = self.margin_v {
            p.push(format!("MarginV={}", v.min(600)));
        }
        if let Some(c) = self.color.as_deref().and_then(ass_color) {
            p.push(format!("PrimaryColour={c}"));
        }
        p.join(",")
    }
}

const FONT_EXT: [&str; 4] = ["ttf", "otf", "ttc", "otb"];

pub fn is_font_file(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| FONT_EXT.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

/// Шрифты в папке и подпапках (глубина до 3), в порядке имён.
pub fn scan_fonts(dir: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                if depth < 3 {
                    walk(&p, depth + 1, out);
                }
            } else if is_font_file(&p) {
                out.push(p);
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, 0, &mut out);
    out.sort();
    out
}

/// Папка шрифтов пользователя: заданная в настройках, иначе `default_dir`. Папка создаётся, если её нет.
pub fn resolve_fonts_dir(configured: &str, default_dir: Option<&Path>) -> Option<PathBuf> {
    let dir = if configured.trim().is_empty() { default_dir?.to_path_buf() } else { PathBuf::from(configured.trim()) };
    if !dir.is_dir() && std::fs::create_dir_all(&dir).is_err() {
        return None;
    }
    Some(dir)
}

/// Папка `Fonts` рядом с локальным файлом серии (регистр не важен). Для сетевых адресов — `None`.
pub fn sibling_fonts_dir(media: &str) -> Option<PathBuf> {
    if media.contains("://") && !media.starts_with("file://") {
        return None;
    }
    let path = PathBuf::from(media.strip_prefix("file://").unwrap_or(media));
    let parent = path.parent()?;
    std::fs::read_dir(parent).ok()?.flatten().map(|e| e.path()).find(|p| {
        p.is_dir() && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.eq_ignore_ascii_case("fonts"))
    })
}

/// Какую папку шрифтов отдать libass для этой серии: соседняя `Fonts` важнее общей.
pub fn fonts_dir_for(media: &str, user_dir: Option<&Path>) -> Option<PathBuf> {
    sibling_fonts_dir(media).filter(|d| !scan_fonts(d).is_empty()).or_else(|| user_dir.map(Path::to_path_buf))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn tmp(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("anilot-subs-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn override_modes_map_to_mpv() {
        assert_eq!(AssOverride::Native.mpv_value(), "no");
        assert_eq!(AssOverride::Style.mpv_value(), "yes");
        assert_eq!(AssOverride::Scale.mpv_value(), "scale");
        assert_eq!(AssOverride::Force.mpv_value(), "force");
        assert_eq!(AssOverride::Strip.mpv_value(), "strip");
    }

    #[test]
    fn colour_is_bgr() {
        assert_eq!(ass_color("#FFcc00").as_deref(), Some("&H0000CCFF"));
        assert_eq!(ass_color("FFFFFF"), None);
        assert_eq!(ass_color("#12345"), None);
    }

    #[test]
    fn style_string_is_built_and_sanitised() {
        let mut s = AssStyle {
            font: "Gandhi,Sans=x".into(),
            size: Some(500),
            bold: Some(true),
            outline: Some(2.0),
            shadow: Some(f32::NAN),
            margin_v: Some(30),
            color: Some("#00FF00".into()),
        };
        s.sanitize();
        assert_eq!(s.to_overrides(), "FontName=GandhiSansx,FontSize=200,Bold=-1,Outline=2.0,MarginV=30,PrimaryColour=&H0000FF00");
        assert!(AssStyle::default().is_empty());
        assert_eq!(AssStyle::default().to_overrides(), "");
    }

    #[test]
    fn fonts_are_found_recursively_by_extension() {
        let d = tmp("scan");
        fs::create_dir_all(d.join("a/b")).unwrap();
        fs::write(d.join("x.TTF"), b"").unwrap();
        fs::write(d.join("a/y.otf"), b"").unwrap();
        fs::write(d.join("a/b/z.ttc"), b"").unwrap();
        fs::write(d.join("a/readme.txt"), b"").unwrap();
        let f = scan_fonts(&d);
        assert_eq!(f.len(), 3);
        assert!(f.iter().all(|p| is_font_file(p)));
    }

    #[test]
    fn sibling_fonts_win_over_the_user_folder() {
        let d = tmp("sibling");
        fs::create_dir_all(d.join("Fonts")).unwrap();
        fs::write(d.join("Fonts/Gandhi.ttf"), b"").unwrap();
        let media = d.join("ep01.mkv");
        let user = tmp("user");
        assert_eq!(fonts_dir_for(media.to_str().unwrap(), Some(&user)), Some(d.join("Fonts")));
        // Пустая `Fonts` не перекрывает общую папку; сеть — тоже.
        fs::remove_file(d.join("Fonts/Gandhi.ttf")).unwrap();
        assert_eq!(fonts_dir_for(media.to_str().unwrap(), Some(&user)), Some(user.clone()));
        assert_eq!(fonts_dir_for("https://cdn/x.m3u8", Some(&user)), Some(user));
    }

    #[test]
    fn user_folder_is_created() {
        let d = tmp("create").join("fonts");
        assert_eq!(resolve_fonts_dir("", Some(&d)), Some(d.clone()));
        assert!(d.is_dir());
        assert_eq!(resolve_fonts_dir("", None), None);
    }
}
