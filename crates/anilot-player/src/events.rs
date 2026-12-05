//! `MpvEventLoop`: поток, который ждёт события libmpv (`mpv_wait_event`), обновляет состояние
//! и объединяет обновления интерфейса. Интерфейс libmpv не опрашивает.

use crate::backend::{EndReason, MpvBackend, PropKind, PropValue, RawEvent};
use crate::commands::{Cmd, SeekPrecision};
use crate::core::{lock, map_skip, redact, Engine};
use crate::shaders::GpuBackend;
use crate::state::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

const OBS_BASE: u64 = 100;

/// Свойства, за которыми следим (`mpv_observe_property`). Индекс + OBS_BASE — `reply_userdata`.
const OBSERVED: &[(&str, PropKind)] = &[
    ("time-pos", PropKind::Double),
    ("duration", PropKind::Double),
    ("pause", PropKind::Flag),
    ("paused-for-cache", PropKind::Flag),
    ("seeking", PropKind::Flag),
    ("eof-reached", PropKind::Flag),
    ("cache-buffering-state", PropKind::Int),
    ("demuxer-cache-time", PropKind::Double),
    ("speed", PropKind::Double),
    ("volume", PropKind::Double),
    ("mute", PropKind::Flag),
    ("aid", PropKind::Int),
    ("sid", PropKind::Int),
    ("vid", PropKind::Int),
    ("track-list/count", PropKind::Int),
    ("hwdec-current", PropKind::Str),
    ("audio-delay", PropKind::Double),
    ("sub-delay", PropKind::Double),
];

pub(crate) fn register(be: &dyn MpvBackend) -> crate::error::Result<()> {
    for (i, (name, kind)) in OBSERVED.iter().enumerate() {
        be.observe(OBS_BASE + i as u64, name, *kind)?;
    }
    // Android: без устройства с отладчиком узнать, почему не поднялся видеовыход, можно только из лога mpv — просим `info`
    // (создание VO, выбор hwdec, ошибки EGL/MediaCodec) и пересылаем в logcat (`adb logcat -s AniLot-mpv`).
    be.request_log_messages(if cfg!(target_os = "android") { "info" } else { "warn" })
}

/// Пересылка сообщений mpv в logcat. Адреса и токены скрываются (`redact`), как и в остальном ядре.
#[cfg(target_os = "android")]
fn android_log(level: &str, prefix: &str, text: &str) {
    use std::ffi::{c_char, c_int, CString};
    #[link(name = "log")]
    extern "C" {
        fn __android_log_write(prio: c_int, tag: *const c_char, text: *const c_char) -> c_int;
    }
    let prio = match level {
        "fatal" | "error" => 6,
        "warn" => 5,
        "info" => 4,
        _ => 3,
    };
    let line = format!("[{prefix}] {}", redact(text));
    if let (Ok(tag), Ok(msg)) = (CString::new("AniLot-mpv"), CString::new(line)) {
        unsafe { __android_log_write(prio, tag.as_ptr(), msg.as_ptr()) };
    }
}

pub(crate) fn run(e: Arc<Engine>, stop: Arc<AtomicBool>) {
    while !stop.load(Ordering::Acquire) {
        let first = e.backend.wait_event(0.1);
        if matches!(first, RawEvent::Shutdown) {
            break;
        }
        handle(&e, first);
        // Забираем всё, что накопилось, одним пакетом — снимок публикуется один раз.
        for _ in 0..256 {
            match e.backend.wait_event(0.0) {
                RawEvent::None => break,
                RawEvent::Shutdown => return,
                ev => handle(&e, ev),
            }
        }
        tick(&e);
        e.publish(false);
    }
}

/// Периодические задачи: повторная попытка после ошибки.
fn tick(e: &Engine) {
    let due = {
        let mut c = lock(&e.core);
        match c.retry_at {
            Some(t) if Instant::now() >= t => {
                c.retry_at = None;
                true
            }
            _ => false,
        }
    };
    if due {
        e.send(Cmd::Retry);
    }
}

fn handle(e: &Arc<Engine>, ev: RawEvent) {
    match ev {
        RawEvent::None | RawEvent::AudioReconfig | RawEvent::Seek | RawEvent::Shutdown => {}
        RawEvent::StartFile => {
            e.update(|c| {
                c.flags.loaded = false;
                c.flags.eof = false;
                c.flags.errored = false;
                c.recompute();
            });
            e.notify_vo_changed();
        }
        RawEvent::FileLoaded => {
            e.update(|c| {
                c.flags.loaded = true;
                c.flags.errored = false;
                c.snap.error = None;
                c.retries = 0;
                c.recompute();
            });
            refresh_tracks(e);
            refresh_video(e);
            if !lock(&e.core).pending_subs.is_empty() {
                e.send(Cmd::AttachSubs);
            }
            e.publish(true);
            e.notify_vo_changed();
        }
        RawEvent::VideoReconfig => {
            refresh_video(e);
            e.notify_vo_changed();
        }
        RawEvent::PlaybackRestart => e.update(|c| {
            c.flags.seeking = false;
            c.recompute();
        }),
        RawEvent::EndFile { reason, error } => match reason {
            EndReason::Error => {
                e.fail(error.unwrap_or_else(|| "не удалось воспроизвести видео".into()));
                e.notify_vo_changed();
            }
            // Stop приходит и при `loadfile replace` — состояние определяют start-file / file-loaded.
            _ => e.notify_vo_changed(),
        },
        RawEvent::Log {
            level,
            prefix,
            text,
        } => on_log(e, &level, &prefix, &text),
        RawEvent::Property { name, value } => on_property(e, &name, value),
    }
}

fn as_f64(v: &PropValue) -> Option<f64> {
    match v {
        PropValue::Double(d) if d.is_finite() => Some(*d),
        PropValue::Int(i) => Some(*i as f64),
        _ => None,
    }
}

fn as_flag(v: &PropValue) -> bool {
    matches!(v, PropValue::Flag(true))
}

fn on_property(e: &Arc<Engine>, name: &str, v: PropValue) {
    match name {
        "time-pos" => {
            let Some(pos) = as_f64(&v) else { return };
            on_time(e, pos);
        }
        "duration" => e.update(|c| c.snap.duration = as_f64(&v).unwrap_or(0.0).max(0.0)),
        "pause" => {
            let paused = as_flag(&v);
            e.update(|c| {
                c.flags.paused = paused;
                c.recompute();
            });
            if paused {
                e.save_position_if_due(true);
            }
        }
        "paused-for-cache" => e.update(|c| {
            c.flags.cache_pause = as_flag(&v);
            c.recompute();
        }),
        "seeking" => e.update(|c| {
            c.flags.seeking = as_flag(&v);
            c.recompute();
        }),
        "eof-reached" => on_eof(e, as_flag(&v)),
        "cache-buffering-state" => {
            e.update(|c| c.snap.buffering_percent = as_f64(&v).unwrap_or(0.0).clamp(0.0, 100.0))
        }
        "demuxer-cache-time" => e.update(|c| {
            c.snap.buffered_ahead = as_f64(&v)
                .map(|t| (t - c.snap.position).max(0.0))
                .unwrap_or(0.0);
        }),
        "speed" => e.update(|c| c.snap.speed = as_f64(&v).unwrap_or(1.0)),
        "volume" => e.update(|c| c.snap.volume = as_f64(&v).unwrap_or(100.0)),
        "mute" => e.update(|c| c.snap.muted = as_flag(&v)),
        "aid" => e.update(|c| {
            c.snap.active_audio = match v {
                PropValue::Int(i) => Some(i),
                _ => None,
            }
        }),
        "sid" => e.update(|c| {
            c.snap.active_subtitle = match v {
                PropValue::Int(i) => Some(i),
                _ => None,
            }
        }),
        "vid" => e.update(|c| {
            c.snap.active_video = match v {
                PropValue::Int(i) => Some(i),
                _ => None,
            }
        }),
        "track-list/count" => refresh_tracks(e),
        "hwdec-current" => {
            let active = match v {
                PropValue::Str(s) if !s.is_empty() => s,
                _ => "no".into(),
            };
            e.update(|c| {
                let hw = &mut c.snap.hwdec;
                hw.is_hardware = active != "no";
                if hw.is_hardware {
                    hw.fallback_reason = None;
                } else if hw.requested != "no" && c.flags.loaded && hw.fallback_reason.is_none() {
                    hw.fallback_reason =
                        Some("Аппаратное декодирование недоступно для этого кодека или устройства — используется программное".into());
                }
                hw.active = active;
            });
        }
        "audio-delay" => e.update(|c| c.snap.audio_delay = as_f64(&v).unwrap_or(0.0)),
        "sub-delay" => e.update(|c| c.snap.sub_delay = as_f64(&v).unwrap_or(0.0)),
        _ => {}
    }
}

/// Обновление позиции: AniSkip, порог «просмотрено», периодическая запись позиции.
fn on_time(e: &Arc<Engine>, pos: f64) {
    let settings_watched = lock(&e.settings).watched_percent;
    let mut auto_target = None;
    let mut watched = None;
    let session_id;
    {
        let mut c = lock(&e.core);
        c.snap.position = pos;
        // События уходят с номером той сессии, в рамках которой они вычислены (под этой же блокировкой).
        session_id = c.snap.session_id;
        c.dirty = true;
        // AniSkip: метки приходят из `anilot_core::aniskip`, логика попадания в интервал — тоже оттуда.
        let hit = c.markers.as_ref().and_then(|m| m.skip_target(pos));
        let active = hit.and_then(|(kind, _)| {
            let kind = map_skip(kind);
            c.snap
                .skip
                .segments
                .iter()
                .find(|s| s.kind == kind)
                .cloned()
        });
        if c.snap.skip.active != active {
            c.snap.skip.active = active.clone();
        }
        if let (Some(seg), Some((_, target))) = (active, hit) {
            if c.snap.skip.auto_skip && c.flags.loaded && c.auto_skipped.insert(seg.kind) {
                auto_target = Some((seg.kind, target));
            }
        }
        // Пока новая серия не загружена (`loaded == false`), события предыдущей серии (поздний `time-pos`/`duration`
        // из очереди mpv) не должны ни отмечать новую серию просмотренной, ни запускать AniSkip.
        if !c.watched_fired
            && c.flags.loaded
            && c.snap.duration > 30.0
            && pos / c.snap.duration >= settings_watched
        {
            c.watched_fired = true;
            watched = Some((c.snap.episode.clone(), pos, c.snap.duration));
        }
    }
    if let Some((kind, to)) = auto_target {
        e.send(Cmd::Seek {
            value: to,
            relative: false,
            precision: SeekPrecision::Exact,
        });
        e.emit(PlayerEvent::Skipped {
            session_id,
            kind,
            to,
        });
    }
    if let Some((episode, position, duration)) = watched {
        e.emit(PlayerEvent::WatchedThreshold {
            session_id,
            episode,
            position,
            duration,
        });
    }
    e.save_position_if_due(false);
}

fn on_eof(e: &Arc<Engine>, eof: bool) {
    let mut fire: Option<(u64, Option<EpisodeInfo>, bool, Option<(f64, f64)>)> = None;
    {
        let mut c = lock(&e.core);
        c.flags.eof = eof && c.flags.loaded;
        c.recompute();
        c.dirty = true;
        if c.flags.eof && !c.end_fired {
            c.end_fired = true;
            let watched = if !c.watched_fired {
                c.watched_fired = true;
                Some((c.snap.position, c.snap.duration))
            } else {
                None
            };
            let s = lock(&e.settings);
            let next = s.auto_next
                && c.snap
                    .episode
                    .as_ref()
                    .map(|x| x.has_next())
                    .unwrap_or(false);
            fire = Some((c.snap.session_id, c.snap.episode.clone(), next, watched));
        }
    }
    if let Some((session_id, episode, next_episode, watched)) = fire {
        e.clear_position();
        if let Some((position, duration)) = watched {
            e.emit(PlayerEvent::WatchedThreshold {
                session_id,
                episode: episode.clone(),
                position,
                duration,
            });
        }
        e.emit(PlayerEvent::EndReached {
            session_id,
            episode,
            next_episode,
        });
        e.publish(true);
    }
}

fn on_log(e: &Arc<Engine>, level: &str, prefix: &str, text: &str) {
    #[cfg(target_os = "android")]
    android_log(level, prefix, text);
    if !matches!(level, "error" | "warn" | "fatal") {
        return;
    }
    let lower = text.to_ascii_lowercase();
    let is_gpu = prefix.starts_with("vo")
        || prefix.contains("gpu")
        || prefix.contains("libplacebo")
        || prefix.contains("opengl");
    if is_gpu && (lower.contains("shader") || lower.contains("glsl") || lower.contains("compile")) {
        let message = redact(text);
        e.update(|c| {
            if c.snap.shader_errors.len() < 20 && !c.snap.shader_errors.contains(&message) {
                c.snap.shader_errors.push(message.clone());
            }
        });
        e.emit(PlayerEvent::ShaderError { message });
        return;
    }
    const HW: [&str; 7] = [
        "hwdec",
        "hardware",
        "vaapi",
        "d3d11va",
        "videotoolbox",
        "mediacodec",
        "nvdec",
    ];
    if HW.iter().any(|k| lower.contains(k)) {
        let message = redact(text);
        e.update(|c| {
            if !c.snap.hwdec.is_hardware {
                c.snap.hwdec.fallback_reason = Some(message);
            }
        });
    }
}

fn get(e: &Engine, name: &str) -> Option<String> {
    e.backend
        .get_property(name)
        .ok()
        .flatten()
        .filter(|s| !s.is_empty())
}

fn yes(v: Option<String>) -> bool {
    v.as_deref() == Some("yes")
}

/// Перечитывает список дорожек (поток событий; на каждый `track-list/count`).
fn refresh_tracks(e: &Engine) {
    let n: i64 = get(e, "track-list/count")
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let (mut audio, mut subs, mut video) = (Vec::new(), Vec::new(), Vec::new());
    for i in 0..n.clamp(0, 256) {
        let p = |f: &str| get(e, &format!("track-list/{i}/{f}"));
        let Some(kind) = p("type") else { continue };
        let Some(id) = p("id").and_then(|s| s.parse::<i64>().ok()) else {
            continue;
        };
        let title = p("title").unwrap_or_default();
        let lang = p("lang").unwrap_or_default();
        let codec = p("codec").unwrap_or_default();
        let selected = yes(p("selected"));
        let default = yes(p("default"));
        let external = yes(p("external"));
        match kind.as_str() {
            "audio" => audio.push(AudioTrack {
                id,
                title,
                lang,
                codec,
                channels: p("demux-channel-count").and_then(|s| s.parse().ok()),
                default,
                selected,
                external,
            }),
            "sub" => subs.push(SubtitleTrack {
                id,
                title,
                lang,
                codec,
                default,
                forced: yes(p("forced")),
                selected,
                external,
            }),
            "video" if !yes(p("albumart")) => video.push(VideoTrack {
                id,
                title,
                codec,
                width: p("demux-w").and_then(|s| s.parse().ok()).unwrap_or(0),
                height: p("demux-h").and_then(|s| s.parse().ok()).unwrap_or(0),
                bitrate: p("demux-bitrate")
                    .and_then(|s| s.parse::<f64>().ok())
                    .map(|b| b as i64),
                fps: p("demux-fps").and_then(|s| s.parse().ok()),
                selected,
            }),
            _ => {}
        }
    }
    e.update(|c| {
        c.snap.active_audio = audio.iter().find(|t| t.selected).map(|t| t.id);
        c.snap.active_subtitle = subs.iter().find(|t| t.selected).map(|t| t.id);
        c.snap.active_video = video.iter().find(|t| t.selected).map(|t| t.id);
        c.snap.audio_tracks = audio;
        c.snap.subtitle_tracks = subs;
        c.snap.video_tracks = video;
    });
}

fn refresh_video(e: &Engine) {
    let info = VideoInfo {
        width: get(e, "video-params/w")
            .and_then(|s| s.parse().ok())
            .unwrap_or(0),
        height: get(e, "video-params/h")
            .and_then(|s| s.parse().ok())
            .unwrap_or(0),
        pixel_format: get(e, "video-params/pixelformat").unwrap_or_default(),
        codec: get(e, "video-codec")
            .or_else(|| get(e, "video-format"))
            .unwrap_or_default(),
        fps: get(e, "container-fps")
            .and_then(|s| s.parse().ok())
            .unwrap_or(0.0),
        vo: get(e, "current-vo").unwrap_or_default(),
        gpu_api: get(e, "gpu-api").unwrap_or_default(),
    };
    e.update(|c| c.snap.video = info);
}

/// GPU-бэкенд текущего видеовыхода (для таблицы совместимости шейдеров).
pub(crate) fn gpu_backend(e: &Engine) -> GpuBackend {
    // `vo=libmpv` с OpenGL-рендерером: у mpv нет `gpu-api`, но бэкенд известен — OpenGL.
    if e.gl_video.load(std::sync::atomic::Ordering::Acquire) {
        return GpuBackend::OpenGl;
    }
    let api = lock(&e.core).snap.video.gpu_api.clone();
    let ctx = get(e, "current-gpu-context").unwrap_or_default();
    GpuBackend::detect(&api, &ctx)
}
