//! `PlayerSettings` — единая конфигурация воспроизведения для всех платформ.
//! Хранится в общем `Storage` под ключом `player_settings`; общие с приложением поля
//! (скорость, автопропуск, сохранение позиции, автопереход) берутся из `anilot_core::settings::Settings`.

use crate::subs::{AssOverride, AssStyle};
use crate::shaders::{builtin_profiles, ShaderProfile};
use anilot_core::settings::Settings;
use anilot_core::storage::Storage;
use serde::{Deserialize, Serialize};

const STORAGE_KEY: &str = "player_settings";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Windows,
    Linux,
    MacOs,
    Android,
    Ios,
}

impl Platform {
    pub const fn current() -> Platform {
        if cfg!(target_os = "windows") {
            Platform::Windows
        } else if cfg!(target_os = "android") {
            Platform::Android
        } else if cfg!(target_os = "ios") {
            Platform::Ios
        } else if cfg!(target_os = "macos") {
            Platform::MacOs
        } else {
            Platform::Linux
        }
    }
    pub fn is_mobile(self) -> bool {
        matches!(self, Platform::Android | Platform::Ios)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum HwDecodeMode {
    /// Безопасный автоматический выбор (`auto-safe`) среди механизмов платформы.
    #[default]
    Auto,
    /// Программное декодирование.
    Off,
    /// Явный механизм (`d3d11va`, `vaapi`, `nvdec`, `videotoolbox`, `mediacodec`…).
    Prefer(String),
}

impl HwDecodeMode {
    /// Значение опции `hwdec`.
    ///
    /// «Авто» выбирает **zero-copy** механизм под видеокарту и графическую сессию ([`crate::hwdec::select`]):
    /// кадр остаётся в видеопамяти (D3D11VA, VA-API, NVDEC, VideoToolbox). Варианты `*-copy` в автоматический выбор
    /// не входят — они возвращают кадр в оперативную память; их можно выбрать явно. Если аппаратный декодер
    /// недоступен, mpv переходит на программный.
    pub fn mpv_value(&self, platform: Platform) -> String {
        match self {
            HwDecodeMode::Off => "no".into(),
            HwDecodeMode::Prefer(name) if is_safe_token(name) => name.clone(),
            HwDecodeMode::Prefer(_) | HwDecodeMode::Auto => match platform {
                Platform::Windows | Platform::Linux | Platform::MacOs => crate::hwdec::auto_value(platform),
                Platform::Ios => "videotoolbox".into(),
                Platform::Android => "mediacodec,mediacodec-copy".into(),
            },
        }
    }

    /// Механизмы, которые имеет смысл показывать в настройках на этой платформе (zero-copy — первыми).
    pub fn available(platform: Platform) -> &'static [&'static str] {
        match platform {
            Platform::Windows => &["d3d11va", "nvdec", "d3d11va-copy"],
            Platform::Linux => &["vaapi", "nvdec", "vaapi-copy", "nvdec-copy"],
            Platform::MacOs => &["videotoolbox", "videotoolbox-copy"],
            Platform::Ios => &["videotoolbox", "videotoolbox-copy"],
            Platform::Android => &["mediacodec", "mediacodec-copy"],
        }
    }
}

fn is_safe_token(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == ',' || c == '_')
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum OnError {
    /// Показать ошибку и остаться на экране плеера.
    #[default]
    Stay,
    /// Несколько повторных попыток с переоткрытием на той же позиции, затем ошибка.
    Retry,
    /// Закрыть плеер (экран вернётся к списку серий).
    Close,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlayerSettings {
    pub hwdec: HwDecodeMode,
    pub speed: f64,
    pub volume: f64,
    pub muted: bool,
    /// Задержка аудио, секунды (+ позже).
    pub audio_delay: f64,
    /// Предпочитаемые языки аудио / субтитров через запятую (`jpn,ja`, `rus,ru`).
    pub audio_langs: String,
    pub subtitle_langs: String,
    pub subtitles_enabled: bool,
    pub sub_delay: f64,
    /// Масштаб текста субтитров (1.0 = по умолчанию).
    pub sub_scale: f64,
    /// Положение по вертикали, 0..=100 (100 — внизу).
    pub sub_pos: i64,
    /// Применять масштаб/положение/цвет к ASS/SSA. По умолчанию выключено: стили, позиционирование
    /// и эффекты ASS отрисовывает libass ровно так, как задумал автор.
    pub override_ass_style: bool,
    /// Режим перекрытия стилей ASS. [`AssOverride::Native`] + `override_ass_style` (старое поле) = `scale`.
    pub ass_override: AssOverride,
    /// Свой стиль, накладываемый поверх стилей ASS (при `ass_override` ≠ `Native`/`Strip`).
    pub ass_style: AssStyle,
    /// Папка шрифтов для libass (фансаб). Пусто — `<данные приложения>/fonts`, её передаёт приложение через [`PlayerSettings::default_fonts_dir`].
    pub fonts_dir: String,
    /// Цвет текста для SRT/WebVTT (`#RRGGBB`); для ASS — только при `override_ass_style`.
    pub sub_color: String,
    pub shaders_enabled: bool,
    pub shader_profile: Option<String>,
    /// Свой порядок шейдеров (пути). Если задан, используется вместо профиля.
    pub custom_shaders: Vec<String>,
    pub custom_profiles: Vec<ShaderProfile>,
    /// Каталог с `.glsl` (Anime4K). Пусто — `<ресурсы приложения>/shaders`.
    pub shader_dir: String,
    pub auto_skip: bool,
    pub save_position: bool,
    pub restore_position: bool,
    /// Доля просмотра, после которой серия считается просмотренной.
    pub watched_percent: f64,
    pub auto_next: bool,
    pub pip: bool,
    pub on_error: OnError,
    pub retry_count: u32,
    /// Сколько секунд вперёд держать в кэше (сеть).
    pub cache_secs: f64,
    /// Предпочитаемое качество HLS: `auto`, `1080`, `720`…
    pub quality: String,
}

impl Default for PlayerSettings {
    fn default() -> Self {
        Self {
            hwdec: HwDecodeMode::Auto,
            speed: 1.0,
            volume: 100.0,
            muted: false,
            audio_delay: 0.0,
            audio_langs: "jpn,ja,eng,en".into(),
            subtitle_langs: "rus,ru,eng,en".into(),
            subtitles_enabled: true,
            sub_delay: 0.0,
            sub_scale: 1.0,
            sub_pos: 100,
            override_ass_style: false,
            ass_override: AssOverride::Native,
            ass_style: AssStyle::default(),
            fonts_dir: String::new(),
            sub_color: "#FFFFFF".into(),
            shaders_enabled: false,
            shader_profile: None,
            custom_shaders: Vec::new(),
            custom_profiles: Vec::new(),
            shader_dir: String::new(),
            auto_skip: true,
            save_position: true,
            restore_position: true,
            watched_percent: 0.88,
            auto_next: true,
            pip: true,
            on_error: OnError::Retry,
            retry_count: 3,
            cache_secs: 60.0,
            quality: "auto".into(),
        }
    }
}

impl PlayerSettings {
    /// Загружает настройки: собственные поля плеера — из `player_settings`, общие — из настроек приложения.
    pub fn load(storage: &Storage, app: &Settings) -> Self {
        let mut s: PlayerSettings = storage.get(STORAGE_KEY).unwrap_or_default();
        s.sync_from_app(app);
        s.sanitize();
        s
    }

    pub fn save(&self, storage: &Storage) {
        storage.set(STORAGE_KEY, self);
    }

    /// Общие поля — единственный источник истины в `Settings`, чтобы настройки совпадали на всех платформах.
    pub fn sync_from_app(&mut self, app: &Settings) {
        self.speed = app.playback_speed as f64;
        self.auto_skip = app.auto_skip && app.aniskip;
        self.save_position = app.save_position;
        self.auto_next = app.auto_next;
        if self.quality == "auto"
            && app.preferred_quality != "auto"
            && !app.preferred_quality.is_empty()
        {
            self.quality = app.preferred_quality.clone();
        }
    }

    /// Приводит значения к допустимым диапазонам (повреждённый JSON не должен ломать плеер).
    pub fn sanitize(&mut self) {
        let finite = |v: f64, d: f64| if v.is_finite() { v } else { d };
        self.speed = finite(self.speed, 1.0).clamp(0.25, 4.0);
        self.volume = finite(self.volume, 100.0).clamp(0.0, 130.0);
        self.audio_delay = finite(self.audio_delay, 0.0).clamp(-30.0, 30.0);
        self.sub_delay = finite(self.sub_delay, 0.0).clamp(-60.0, 60.0);
        self.sub_scale = finite(self.sub_scale, 1.0).clamp(0.3, 3.0);
        self.sub_pos = self.sub_pos.clamp(0, 100);
        self.ass_style.sanitize();
        self.watched_percent = finite(self.watched_percent, 0.88).clamp(0.5, 1.0);
        self.cache_secs = finite(self.cache_secs, 60.0).clamp(5.0, 600.0);
        self.retry_count = self.retry_count.min(10);
        if !is_hex_color(&self.sub_color) {
            self.sub_color = "#FFFFFF".into();
        }
        if !is_lang_list(&self.audio_langs) {
            self.audio_langs.clear();
        }
        if !is_lang_list(&self.subtitle_langs) {
            self.subtitle_langs.clear();
        }
    }

    pub fn all_profiles(&self) -> Vec<ShaderProfile> {
        let mut v = builtin_profiles();
        v.extend(self.custom_profiles.iter().cloned());
        v
    }

    pub fn find_profile(&self, id: &str) -> Option<ShaderProfile> {
        self.all_profiles().into_iter().find(|p| p.id == id)
    }

    /// Опции, которые задаются **до** `mpv_initialize`.
    pub fn init_options(&self, platform: Platform) -> Vec<(&'static str, String)> {
        let mut o: Vec<(&'static str, String)> = vec![
            // mpv — только движок: свои окна, горячие клавиши, скрипты и экранное меню отключены,
            // интерфейс рисуют GPUI / Compose / SwiftUI.
            ("config", "no".into()),
            ("terminal", "no".into()),
            ("load-scripts", "no".into()),
            ("ytdl", "no".into()),
            ("osc", "no".into()),
            ("osd-level", "0".into()),
            ("input-default-bindings", "no".into()),
            ("input-vo-keyboard", "no".into()),
            ("input-cursor", "no".into()),
            ("cursor-autohide", "no".into()),
            ("idle", "yes".into()),
            // После конца файла остаёмся на последнем кадре и ставим eof-reached (состояние Ended).
            ("keep-open", "yes".into()),
            ("save-position-on-quit", "no".into()),
            ("msg-level", "all=warn".into()),
            // Сеть и кэш.
            ("cache", "yes".into()),
            ("demuxer-readahead-secs", format!("{:.0}", self.cache_secs)),
            // Ремуксы и 4K из торрентов дают 50–100 Мбит/с: 192 МиБ — это меньше 30 секунд буфера.
            // На телефонах память ограничена, поэтому там прежнее значение.
            ("demuxer-max-bytes", if platform.is_mobile() { "192MiB" } else { "768MiB" }.into()),
            ("demuxer-max-back-bytes", if platform.is_mobile() { "32MiB" } else { "128MiB" }.into()),
            ("network-timeout", "15".into()),
            ("stream-lavf-o", "reconnect=1,reconnect_streamed=1,reconnect_on_network_error=1,reconnect_delay_max=5".into()),
            ("hls-bitrate", "max".into()),
            // Субтитры: libass рисует ASS/SSA с оригинальными стилями.
            ("sub-ass", "yes".into()),
            ("sub-auto", "exact".into()),
            ("embeddedfonts", "yes".into()),
            ("hwdec", self.hwdec.mpv_value(platform)),
            ("hwdec-codecs", "all".into()),
        ];
        match platform {
            Platform::Windows => {
                o.push(("vo", "gpu-next,gpu".into()));
                o.push(("gpu-api", "d3d11".into()));
                o.push(("gpu-context", "d3d11".into()));
            }
            Platform::Linux => {
                o.push(("vo", "gpu-next,gpu".into()));
                o.push(("gpu-context", "auto".into()));
            }
            Platform::MacOs => {
                o.push(("vo", "gpu-next,gpu".into()));
                o.push(("gpu-context", "auto".into()));
            }
            Platform::Android => {
                o.push(("vo", "gpu".into()));
                o.push(("gpu-context", "android".into()));
                o.push(("opengl-es", "yes".into()));
                o.push(("ao", "audiotrack,opensles".into()));
                o.push(("force-window", "no".into()));
            }
            Platform::Ios => {
                // MPVKit: Vulkan поверх MoltenVK в CAMetalLayer (wid = CAMetalLayer*).
                o.push(("vo", "gpu-next".into()));
                o.push(("gpu-api", "vulkan".into()));
                o.push(("gpu-context", "moltenvk".into()));
                o.push(("ao", "audiounit".into()));
            }
        }
        // Устройство VA-API и графический контекст под выбранную карту (только «Авто»).
        for (k, v) in crate::hwdec::init_extras(platform, &self.hwdec) {
            o.retain(|(name, _)| *name != k);
            o.push((k, v));
        }
        o.extend(
            self.runtime_options(platform)
                .into_iter()
                .map(|(k, v)| (k, v)),
        );
        o
    }

    /// Свойства, которые можно менять во время воспроизведения (применяются и при открытии серии).
    pub fn runtime_options(&self, _platform: Platform) -> Vec<(&'static str, String)> {
        let mut o = vec![
            ("speed", format!("{:.3}", self.speed)),
            ("volume", format!("{:.0}", self.volume)),
            ("mute", yes_no(self.muted)),
            ("audio-delay", format!("{:.3}", self.audio_delay)),
            ("sub-delay", format!("{:.3}", self.sub_delay)),
            ("sub-visibility", yes_no(self.subtitles_enabled)),
            ("alang", self.audio_langs.clone()),
            ("slang", self.subtitle_langs.clone()),
            ("sub-ass-override", self.effective_ass_override().mpv_value().into()),
        ];
        // `sub-ass-override=no` оставляет ASS/SSA полностью libass; масштаб, положение и цвет
        // действуют на SRT/WebVTT и (при `override_ass_style`) на ASS.
        o.push(("sub-scale", format!("{:.2}", self.sub_scale)));
        o.push(("sub-pos", self.sub_pos.to_string()));
        o.push(("sub-color", self.sub_color.clone()));
        o.push(("sub-ass-style-overrides", self.ass_style.to_overrides()));
        if let Some(dir) = self.fonts_dir_resolved() {
            o.push(("sub-fonts-dir", dir.to_string_lossy().into_owned()));
        }
        o
    }

    /// Режим перекрытия с учётом старого логического поля.
    pub fn effective_ass_override(&self) -> AssOverride {
        match (self.ass_override, self.override_ass_style) {
            (AssOverride::Native, true) => AssOverride::Scale,
            (m, _) => m,
        }
    }

    /// Папка шрифтов, которую получит libass: заданная пользователем либо `default_fonts_dir()`.
    pub fn fonts_dir_resolved(&self) -> Option<std::path::PathBuf> {
        crate::subs::resolve_fonts_dir(&self.fonts_dir, Self::default_fonts_dir().as_deref())
    }

    /// Папка шрифтов по умолчанию (`<ANILOT_DATA_DIR>/fonts`); без переменной окружения — `None`.
    pub fn default_fonts_dir() -> Option<std::path::PathBuf> {
        std::env::var_os("ANILOT_DATA_DIR").map(|d| std::path::PathBuf::from(d).join("fonts"))
    }
}

fn yes_no(b: bool) -> String {
    if b { "yes" } else { "no" }.into()
}

fn is_hex_color(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit())
}

fn is_lang_list(s: &str) -> bool {
    s.chars()
        .all(|c| c.is_ascii_alphanumeric() || c == ',' || c == '-')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hwdec_per_platform() {
        let auto = HwDecodeMode::Auto;
        assert_eq!(auto.mpv_value(Platform::Windows), "d3d11va");
        assert_eq!(auto.mpv_value(Platform::MacOs), "videotoolbox");
        assert_eq!(auto.mpv_value(Platform::Ios), "videotoolbox");
        assert!(auto.mpv_value(Platform::Android).starts_with("mediacodec"));
        // Linux: список зависит от видеокарты машины, но всегда содержит VA-API или NVDEC и никогда — `-copy`.
        let linux = auto.mpv_value(Platform::Linux);
        assert!(linux.contains("vaapi") || linux.contains("nvdec"), "{linux}");
        // Настольный «Авто» никогда не выбирает вариант с копией кадра в память.
        for p in [Platform::Windows, Platform::Linux, Platform::MacOs] {
            assert!(crate::hwdec::is_zero_copy(&auto.mpv_value(p)), "{p:?}");
        }
        assert_eq!(HwDecodeMode::Off.mpv_value(Platform::Linux), "no");
        // Явный выбор уважается, включая `-copy`.
        assert_eq!(HwDecodeMode::Prefer("vaapi-copy".into()).mpv_value(Platform::Linux), "vaapi-copy");
        // Небезопасное значение не попадает в опции mpv.
        assert!(!HwDecodeMode::Prefer("x;rm -rf".into())
            .mpv_value(Platform::Linux)
            .contains(';'));
    }

    #[test]
    fn sanitize_clamps_broken_values() {
        let mut s = PlayerSettings {
            speed: f64::NAN,
            volume: 900.0,
            sub_scale: -1.0,
            sub_color: "red".into(),
            audio_langs: "a b;c".into(),
            ..Default::default()
        };
        s.sanitize();
        assert_eq!((s.speed, s.volume, s.sub_scale), (1.0, 130.0, 0.3));
        assert_eq!(s.sub_color, "#FFFFFF");
        assert!(s.audio_langs.is_empty());
    }

    #[test]
    fn old_json_without_new_fields_still_loads() {
        let s: PlayerSettings = serde_json::from_str(r#"{"speed":1.5}"#).unwrap();
        assert_eq!(s.speed, 1.5);
        assert!(s.auto_skip && s.restore_position);
    }

    #[test]
    fn ass_is_not_overridden_by_default() {
        let o = PlayerSettings::default().runtime_options(Platform::Linux);
        assert!(o.contains(&("sub-ass-override", "no".to_string())));
        let o = PlayerSettings {
            override_ass_style: true,
            ..Default::default()
        }
        .runtime_options(Platform::Linux);
        assert!(o.contains(&("sub-ass-override", "scale".to_string())));
    }

    #[test]
    fn ass_override_modes_and_style_reach_mpv() {
        let mut st = PlayerSettings::default();
        st.ass_override = AssOverride::Style;
        st.ass_style = AssStyle { font: "Arial".into(), size: Some(48), ..Default::default() };
        let o = st.runtime_options(Platform::Linux);
        assert!(o.contains(&("sub-ass-override", "yes".to_string())));
        assert!(o.contains(&("sub-ass-style-overrides", "FontName=Arial,FontSize=48".to_string())));
        // Старое логическое поле продолжает означать `scale`.
        let legacy = PlayerSettings { override_ass_style: true, ..Default::default() };
        assert_eq!(legacy.effective_ass_override(), AssOverride::Scale);
        // Явный режим сильнее старого поля.
        let strip = PlayerSettings { override_ass_style: true, ass_override: AssOverride::Strip, ..Default::default() };
        assert_eq!(strip.effective_ass_override(), AssOverride::Strip);
    }

    #[test]
    fn user_fonts_dir_is_passed_to_libass_and_delay_is_applied() {
        let dir = std::env::temp_dir().join(format!("anilot-fonts-{}", std::process::id()));
        let st = PlayerSettings { fonts_dir: dir.to_string_lossy().into_owned(), sub_delay: -1.25, ..Default::default() };
        let o = st.runtime_options(Platform::Linux);
        assert!(o.contains(&("sub-fonts-dir", dir.to_string_lossy().into_owned())));
        assert!(o.contains(&("sub-delay", "-1.250".to_string())));
        assert!(dir.is_dir());
    }

    #[test]
    fn mobile_uses_gles_and_ios_uses_moltenvk() {
        let a: std::collections::HashMap<_, _> = PlayerSettings::default()
            .init_options(Platform::Android)
            .into_iter()
            .collect();
        assert_eq!(a["gpu-context"], "android");
        let i: std::collections::HashMap<_, _> = PlayerSettings::default()
            .init_options(Platform::Ios)
            .into_iter()
            .collect();
        assert_eq!(i["gpu-context"], "moltenvk");
        assert_eq!(i["hwdec"], "videotoolbox");
    }
}
