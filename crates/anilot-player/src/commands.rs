//! Команды плеера и их выполнение в потоке `MpvCommandQueue`.

use crate::core::{lock, Engine};
use crate::error::{PlayerError, Result};
use crate::session::{ExternalSubtitle, PlayerSession};
use crate::settings::{HwDecodeMode, PlayerSettings};
use crate::shaders;
use crate::state::*;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SeekPrecision {
    /// Как у mpv по умолчанию (точная перемотка для абсолютных позиций).
    #[default]
    Default,
    /// Покадрово точная (`exact`): медленнее, зато без «съезда» к ключевому кадру.
    Exact,
    /// Только по ключевым кадрам (`keyframes`): быстрая перемотка по сети.
    Fast,
}

pub(crate) enum Cmd {
    Open(Box<PlayerSession>),
    Play,
    Pause,
    TogglePause,
    Seek {
        value: f64,
        relative: bool,
        precision: SeekPrecision,
    },
    FrameStep,
    FrameBackStep,
    Speed(f64),
    Volume(f64),
    Mute(bool),
    Audio(Option<i64>),
    Subtitle(Option<i64>),
    Video(Option<i64>),
    AudioDelay(f64),
    SubDelay(f64),
    SubScale(f64),
    SubPos(i64),
    AttachSubs,
    AddSubtitle(ExternalSubtitle),
    Shaders(Vec<String>),
    ShaderProfile(Option<String>),
    ClearShaders,
    Hwdec(HwDecodeMode),
    Quality(String),
    SkipCurrent,
    Stop,
    ApplySettings(Box<PlayerSettings>),
    Retry,
    Shutdown,
}

impl Cmd {
    fn name(&self) -> &'static str {
        match self {
            Cmd::Open(_) => "open",
            Cmd::Play => "play",
            Cmd::Pause => "pause",
            Cmd::TogglePause => "toggle_pause",
            Cmd::Seek { .. } => "seek",
            Cmd::FrameStep => "frame_step",
            Cmd::FrameBackStep => "frame_back_step",
            Cmd::Speed(_) => "speed",
            Cmd::Volume(_) => "volume",
            Cmd::Mute(_) => "mute",
            Cmd::Audio(_) => "audio_track",
            Cmd::Subtitle(_) => "subtitle_track",
            Cmd::Video(_) => "video_track",
            Cmd::AudioDelay(_) => "audio_delay",
            Cmd::SubDelay(_) => "subtitle_delay",
            Cmd::SubScale(_) => "subtitle_scale",
            Cmd::SubPos(_) => "subtitle_position",
            Cmd::AttachSubs => "attach_subtitles",
            Cmd::AddSubtitle(_) => "add_subtitle",
            Cmd::Shaders(_) => "shaders",
            Cmd::ShaderProfile(_) => "shader_profile",
            Cmd::ClearShaders => "clear_shaders",
            Cmd::Hwdec(_) => "hwdec",
            Cmd::Quality(_) => "quality",
            Cmd::SkipCurrent => "skip",
            Cmd::Stop => "stop",
            Cmd::ApplySettings(_) => "settings",
            Cmd::Retry => "retry",
            Cmd::Shutdown => "shutdown",
        }
    }
}

/// Выполняет команду. `false` — поток нужно остановить.
pub(crate) fn run(e: &Arc<Engine>, cmd: Cmd) -> bool {
    let name = cmd.name();
    if matches!(cmd, Cmd::Shutdown) {
        return false;
    }
    if let Err(err) = execute(e, cmd) {
        if name == "open" || name == "retry" || name == "quality" {
            e.fail(err.to_string());
        } else {
            e.emit(PlayerEvent::CommandFailed {
                command: name.into(),
                message: err.to_string(),
            });
        }
    }
    e.publish(false);
    true
}

fn set(e: &Engine, name: &str, value: &str) -> Result<()> {
    e.backend.set_property(name, value)
}

/// Ставит или снимает паузу по желанию пользователя и запоминает это желание **в момент обработки команды**.
/// Состояние воспроизведения для этого не годится: `Seeking` и `Buffering` перекрывают `Paused`, поэтому пауза,
/// поставленная во время перемотки, в снимке не видна, а запасной вывод по ней возобновил бы воспроизведение.
fn set_user_pause(e: &Engine, paused: bool) -> Result<()> {
    set(e, "pause", if paused { "yes" } else { "no" })?;
    lock(&e.core).user_paused = paused;
    Ok(())
}

fn execute(e: &Arc<Engine>, cmd: Cmd) -> Result<()> {
    let be = &e.backend;
    match cmd {
        Cmd::Open(s) => open(e, *s),
        Cmd::Play => set_user_pause(e, false),
        Cmd::Pause => set_user_pause(e, true),
        Cmd::TogglePause => {
            let paused = lock(&e.core).flags.paused;
            // При Ended «пуск» запускает серию сначала.
            if lock(&e.core).flags.eof {
                be.command(&["seek", "0", "absolute"])?;
            }
            set_user_pause(e, !paused)
        }
        Cmd::Seek {
            value,
            relative,
            precision,
        } => seek(e, value, relative, precision),
        Cmd::FrameStep => {
            be.command(&["frame-step"])?;
            // Покадровый шаг оставляет mpv на паузе.
            lock(&e.core).user_paused = true;
            Ok(())
        }
        Cmd::FrameBackStep => {
            // `frame-back-step` не поддерживается некоторыми форматами/декодерами — тогда
            // сдвигаемся на длительность кадра точной перемоткой (без зависания интерфейса).
            if be.command(&["frame-back-step"]).is_err() {
                let fps = be
                    .get_property("container-fps")?
                    .and_then(|v| v.parse::<f64>().ok())
                    .filter(|f| *f > 1.0)
                    .unwrap_or(24.0);
                set_user_pause(e, true)?;
                be.command(&["seek", &format!("{:.5}", -1.0 / fps), "relative+exact"])?;
            } else {
                lock(&e.core).user_paused = true; // шаг назад тоже оставляет mpv на паузе
            }
            Ok(())
        }
        Cmd::Speed(v) => {
            let v = v.clamp(0.25, 4.0);
            lock(&e.settings).speed = v;
            set(e, "speed", &format!("{v:.3}"))
        }
        Cmd::Volume(v) => {
            let v = v.clamp(0.0, 130.0);
            lock(&e.settings).volume = v;
            set(e, "volume", &format!("{v:.0}"))
        }
        Cmd::Mute(m) => {
            lock(&e.settings).muted = m;
            set(e, "mute", if m { "yes" } else { "no" })
        }
        Cmd::Audio(id) => set(
            e,
            "aid",
            &id.map(|i| i.to_string()).unwrap_or_else(|| "no".into()),
        ),
        Cmd::Subtitle(id) => {
            lock(&e.settings).subtitles_enabled = id.is_some();
            set(
                e,
                "sid",
                &id.map(|i| i.to_string()).unwrap_or_else(|| "no".into()),
            )
        }
        Cmd::Video(id) => set(
            e,
            "vid",
            &id.map(|i| i.to_string()).unwrap_or_else(|| "auto".into()),
        ),
        Cmd::AudioDelay(v) => {
            let v = v.clamp(-30.0, 30.0);
            lock(&e.settings).audio_delay = v;
            set(e, "audio-delay", &format!("{v:.3}"))
        }
        Cmd::SubDelay(v) => {
            let v = v.clamp(-60.0, 60.0);
            lock(&e.settings).sub_delay = v;
            set(e, "sub-delay", &format!("{v:.3}"))
        }
        Cmd::SubScale(v) => {
            let v = v.clamp(0.3, 3.0);
            lock(&e.settings).sub_scale = v;
            set(e, "sub-scale", &format!("{v:.2}"))
        }
        Cmd::SubPos(v) => {
            let v = v.clamp(0, 100);
            lock(&e.settings).sub_pos = v;
            set(e, "sub-pos", &v.to_string())
        }
        Cmd::AttachSubs => {
            let subs = std::mem::take(&mut lock(&e.core).pending_subs);
            for (i, s) in subs.iter().enumerate() {
                // Первая дорожка выбирается, остальные только добавляются.
                attach_subtitle(e, s, i == 0)?;
            }
            Ok(())
        }
        Cmd::AddSubtitle(s) => attach_subtitle(e, &s, true),
        Cmd::Shaders(list) => {
            {
                let mut s = lock(&e.settings);
                s.custom_shaders = list.clone();
                s.shaders_enabled = !list.is_empty();
            }
            lock(&e.core).snap.shader_profile = None;
            let r = apply_shader_files(e, &list, None);
            persist_settings(e);
            r
        }
        Cmd::ShaderProfile(id) => {
            let profile = match &id {
                Some(id) => Some(e.settings().find_profile(id).ok_or_else(|| {
                    PlayerError::InvalidArgument(format!("нет профиля шейдеров «{id}»"))
                })?),
                None => None,
            };
            {
                let mut s = lock(&e.settings);
                s.shader_profile = id.clone();
                s.custom_shaders.clear();
                s.shaders_enabled = id.is_some();
            }
            let r = match profile {
                Some(p) => apply_shader_files(e, &p.files, Some(p.id)),
                None => apply_shader_files(e, &[], None),
            };
            persist_settings(e);
            r
        }
        Cmd::ClearShaders => {
            lock(&e.settings).shaders_enabled = false;
            let r = apply_shader_files(e, &[], None);
            persist_settings(e);
            r
        }
        Cmd::Hwdec(mode) => {
            let value = mode.mpv_value(e.platform);
            lock(&e.settings).hwdec = mode;
            lock(&e.core).snap.hwdec.requested = value.clone();
            persist_settings(e);
            // Смена hwdec на лету перезапускает декодер.
            set(e, "hwdec", &value)
        }
        Cmd::Quality(label) => {
            let (session, pos) = {
                let c = lock(&e.core);
                (c.session.clone(), c.snap.position)
            };
            let mut s =
                session.ok_or_else(|| PlayerError::InvalidArgument("нет открытой серии".into()))?;
            let v = s
                .variants
                .iter()
                .find(|v| v.label == label)
                .cloned()
                .ok_or_else(|| {
                    PlayerError::InvalidArgument(format!("нет варианта качества «{label}»"))
                })?;
            s.url = v.url;
            s.quality = v.label;
            s.start = pos;
            open(e, s)
        }
        Cmd::SkipCurrent => {
            let (seg, duration) = {
                let c = lock(&e.core);
                (c.snap.skip.active.clone(), c.snap.duration)
            };
            if let Some(seg) = seg {
                lock(&e.core).auto_skipped.insert(seg.kind);
                let target = if duration > 0.0 {
                    seg.end.min(duration)
                } else {
                    seg.end
                };
                seek(e, target, false, SeekPrecision::Exact)?;
            }
            Ok(())
        }
        Cmd::Stop => {
            e.save_position_if_due(true);
            be.command(&["stop"])?;
            e.update(|c| {
                c.session = None;
                c.flags = Default::default();
                c.snap.position = 0.0;
                c.snap.duration = 0.0;
                c.snap.error = None;
                c.recompute();
            });
            Ok(())
        }
        Cmd::ApplySettings(new) => {
            let mut new = *new;
            new.sanitize();
            for (k, v) in new.runtime_options(e.platform) {
                let _ = be.set_property(k, &v);
            }
            let hw = new.hwdec.mpv_value(e.platform);
            let changed_hw = lock(&e.settings).hwdec != new.hwdec;
            if changed_hw {
                let _ = be.set_property("hwdec", &hw);
            }
            let auto = new.auto_skip;
            *lock(&e.settings) = new.clone();
            e.update(|c| {
                c.snap.speed = new.speed;
                c.snap.volume = new.volume;
                c.snap.muted = new.muted;
                c.snap.skip.auto_skip = auto;
                c.snap.hwdec.requested = hw;
            });
            persist_settings(e);
            Ok(())
        }
        Cmd::Retry => {
            let (session, pos) = {
                let mut c = lock(&e.core);
                c.retry_at = None;
                (c.session.clone(), c.snap.position)
            };
            let mut s = session
                .ok_or_else(|| PlayerError::InvalidArgument("нет серии для повтора".into()))?;
            if pos >= 5.0 {
                s.start = pos;
            }
            open_inner(e, s, false)
        }
        Cmd::Shutdown => Ok(()),
    }
}

fn persist_settings(e: &Engine) {
    if let Some(store) = &e.store {
        store.save_settings(&e.settings());
    }
}

fn seek(e: &Engine, value: f64, relative: bool, precision: SeekPrecision) -> Result<()> {
    if !value.is_finite() {
        return Err(PlayerError::InvalidArgument(
            "некорректное время перемотки".into(),
        ));
    }
    let duration = lock(&e.core).snap.duration;
    let mut value = value;
    if !relative {
        value = value.max(0.0);
        if duration > 0.0 {
            value = value.min(duration);
        }
    }
    let flag = format!(
        "{}{}",
        if relative { "relative" } else { "absolute" },
        match precision {
            SeekPrecision::Default => "",
            SeekPrecision::Exact => "+exact",
            SeekPrecision::Fast => "+keyframes",
        }
    );
    // Перемотка из состояния Ended возвращает воспроизведение.
    if lock(&e.core).flags.eof {
        e.update(|c| {
            c.flags.eof = false;
            c.end_fired = false;
            c.recompute();
        });
        let _ = set_user_pause(e, false);
    }
    e.backend.command(&["seek", &format!("{value:.3}"), &flag])
}

fn attach_subtitle(e: &Engine, s: &ExternalSubtitle, select: bool) -> Result<()> {
    let mode = if select { "select" } else { "auto" };
    let label = if s.label.is_empty() {
        "Внешние"
    } else {
        &s.label
    };
    if s.lang.is_empty() {
        e.backend.command(&["sub-add", &s.url, mode, label])
    } else {
        e.backend
            .command(&["sub-add", &s.url, mode, label, &s.lang])
    }
}

fn shader_dir(e: &Engine) -> PathBuf {
    let custom = e.settings().shader_dir;
    if custom.is_empty() {
        lock(&e.shader_dir).clone()
    } else {
        PathBuf::from(custom)
    }
}

/// Проверяет файлы, применяет рабочие (`glsl-shaders`), ошибки сообщает событиями и в снимке.
fn apply_shader_files(e: &Engine, files: &[String], profile: Option<String>) -> Result<()> {
    let (ok, issues) = shaders::resolve_files(files, &shader_dir(e));
    e.backend
        .command(&["change-list", "glsl-shaders", "clr", ""])?;
    for p in &ok {
        e.backend.command(&[
            "change-list",
            "glsl-shaders",
            "append",
            &p.to_string_lossy(),
        ])?;
    }
    let messages: Vec<String> = issues.iter().map(|i| i.to_string()).collect();
    e.update(|c| {
        c.snap.shaders = ok
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        c.snap.shader_profile = profile;
        c.snap.shader_errors = messages.clone();
    });
    for m in messages {
        e.emit(PlayerEvent::ShaderError { message: m });
    }
    Ok(())
}

fn open(e: &Arc<Engine>, s: PlayerSession) -> Result<()> {
    open_inner(e, s, true)
}

fn open_inner(e: &Arc<Engine>, mut s: PlayerSession, reset_retries: bool) -> Result<()> {
    s.validate()?;
    let settings = e.settings();
    if s.start <= 0.0 && settings.save_position && settings.restore_position {
        if let (Some(key), Some(store)) = (s.position_key, &e.store) {
            let saved = store.load_position(&key);
            if saved >= 5.0 {
                s.start = saved;
            }
        }
    }
    // Позиция предыдущей серии (или этой же при повторе/смене качества) записывается до замены сессии.
    e.save_position_if_due(true);
    e.update(|c| {
        c.begin_session(&s, &settings);
        if reset_retries {
            c.retries = 0;
        }
        c.retry_at = None;
    });
    e.publish(true);

    let be = &e.backend;
    for (k, v) in settings.runtime_options(e.platform) {
        // Не все сборки знают все опции — отсутствие, например, `sub-color` не должно срывать запуск.
        let _ = be.set_property(k, &v);
    }
    // Шрифты фансаба: `Fonts/` рядом с локальным файлом серии важнее общей папки пользователя.
    if let Some(dir) = crate::subs::fonts_dir_for(&s.url, settings.fonts_dir_resolved().as_deref()) {
        let _ = be.set_property("sub-fonts-dir", &dir.to_string_lossy());
    }
    // Заголовки уходят в mpv как список (без экранирования) и нигде не логируются.
    be.set_property("referrer", s.headers.get("referer").unwrap_or(""))?;
    // Пустой User-Agent libmpv отправляет как есть, и часть CDN (Libria за Cloudflare) отвечает на него 500,
    // поэтому без заголовка от источника подставляем браузерный.
    let user_agent = s
        .headers
        .get("user-agent")
        .filter(|v| !v.trim().is_empty())
        .unwrap_or(anilot_core::http::BROWSER_USER_AGENT);
    be.set_property("user-agent", user_agent)?;
    be.set_property_list("http-header-fields", &s.headers.extra())?;

    if settings.shaders_enabled {
        let files = if !settings.custom_shaders.is_empty() {
            Some((settings.custom_shaders.clone(), None))
        } else {
            settings
                .shader_profile
                .as_ref()
                .and_then(|id| settings.find_profile(id))
                .map(|p| (p.files.clone(), Some(p.id)))
        };
        if let Some((files, id)) = files {
            apply_shader_files(e, &files, id)?;
        }
    }

    // Новое поколение воспроизведения: видеоплоскость забывает кадры прежнего файла и ждёт первый кадр нового.
    e.begin_playback();
    if s.start >= 5.0 {
        be.command(&[
            "loadfile",
            &s.url,
            "replace",
            "-1",
            &format!("start={:.3}", s.start),
        ])?;
    } else {
        be.command(&["loadfile", &s.url, "replace"])?;
    }
    set(e, "pause", "no")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::FakeMpv;
    use crate::plane::PlaneShared;
    use crate::settings::{Platform, PlayerSettings};
    use crate::surface::NativeParent;

    #[test]
    fn every_open_starts_a_new_plane_playback_generation() {
        // Открытие серии, смена качества и повтор идут через `open_inner`: плоскость сбрасывает «кадр уже был».
        let engine = Engine::new(Arc::new(FakeMpv::new()), PlayerSettings::default(), None, Platform::Linux, std::path::PathBuf::new());
        let plane = PlaneShared::new(NativeParent::AppKit);
        *lock(&engine.plane) = Some(plane.clone());
        let before = plane.playback_generation();

        let mut s = PlayerSession::new("https://example.test/1.m3u8", "Серия 1");
        s.quality = "720".into();
        s.variants = vec![
            crate::state::QualityVariant { label: "720".into(), url: "https://example.test/1.m3u8".into() },
            crate::state::QualityVariant { label: "1080".into(), url: "https://example.test/1080.m3u8".into() },
        ];
        assert!(run(&engine, Cmd::Open(Box::new(s))));
        assert_eq!(plane.playback_generation(), before + 1, "новая серия");
        assert!(run(&engine, Cmd::Quality("1080".into())));
        assert_eq!(plane.playback_generation(), before + 2, "смена качества");
        assert!(run(&engine, Cmd::Retry));
        assert_eq!(plane.playback_generation(), before + 3, "повтор после ошибки");
        assert!(run(&engine, Cmd::Pause));
        assert_eq!(plane.playback_generation(), before + 3, "пауза не начинает новое воспроизведение");
    }
}
