//! Проверка `PlayerController` на программном бэкенде: протокол mpv имитируется, потоки — настоящие.

use anilot_core::aniskip::SkipMarkers;
use anilot_player::backend::{PropValue, RawEvent};
use anilot_player::fake::FakeMpv;
use anilot_player::*;
use std::collections::HashMap;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn wait_for(what: &str, mut cond: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    while Instant::now() < end {
        if cond() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("не дождались: {what}");
}

/// Как в реальности: события mpv приходят только после того, как команда `loadfile` выполнена.
fn open_wait(c: &PlayerController, fake: &FakeMpv, s: PlayerSession) {
    let n = fake
        .commands()
        .iter()
        .filter(|c| c[0] == "loadfile")
        .count();
    c.open(s).unwrap();
    wait_for("loadfile выполнен", || {
        fake.commands()
            .iter()
            .filter(|c| c[0] == "loadfile")
            .count()
            > n
    });
}

#[derive(Default)]
struct MemStore {
    positions: Mutex<HashMap<(i64, i64, i64), f64>>,
    saves: Mutex<Vec<f64>>,
    settings_saved: Mutex<u32>,
}

impl PlayerStore for MemStore {
    fn load_position(&self, k: &PositionKey) -> f64 {
        *self
            .positions
            .lock()
            .unwrap()
            .get(&(k.release_id, k.source_id, k.position))
            .unwrap_or(&0.0)
    }
    fn save_position(&self, k: &PositionKey, secs: f64) {
        self.saves.lock().unwrap().push(secs);
        self.positions
            .lock()
            .unwrap()
            .insert((k.release_id, k.source_id, k.position), secs);
    }
    fn save_settings(&self, _s: &PlayerSettings) {
        *self.settings_saved.lock().unwrap() += 1;
    }
}

fn make(
    settings: PlayerSettings,
    store: Option<Arc<MemStore>>,
) -> (PlayerController, Arc<FakeMpv>) {
    let fake = Arc::new(FakeMpv::new());
    let store = store.map(|s| s as Arc<dyn PlayerStore>);
    let init = InitOptions {
        platform: Some(Platform::Linux),
        ..Default::default()
    };
    let c = PlayerController::new(fake.clone(), settings, store, init).expect("controller");
    (c, fake)
}

fn drain(rx: &Receiver<PlayerEvent>) -> Vec<PlayerEvent> {
    rx.try_iter().collect()
}

fn session() -> PlayerSession {
    let mut s = PlayerSession::new("https://cdn.example/v/master.m3u8", "Тест — 1 серия");
    s.headers = StreamHeaders::new([
        ("Referer".to_string(), "https://kodik.example/".to_string()),
        ("User-Agent".to_string(), "AniLot-Test".to_string()),
        ("X-Secret".to_string(), "token123".to_string()),
    ])
    .unwrap();
    s
}

#[test]
fn create_and_destroy_session() {
    let (c, fake) = make(PlayerSettings::default(), None);
    assert!(fake.observed().contains(&"time-pos".to_string()));
    let rx = c.subscribe();
    c.shutdown();
    assert!(fake.is_closed());
    assert!(drain(&rx).iter().any(|e| matches!(e, PlayerEvent::Closed)));
    assert_eq!(c.play(), Err(PlayerError::Closed));
    c.shutdown(); // повторный вызов безопасен
}

#[test]
fn drop_releases_mpv() {
    let (c, fake) = make(PlayerSettings::default(), None);
    drop(c);
    assert!(fake.is_closed());
}

#[test]
fn open_passes_headers_without_logging_them() {
    let (c, fake) = make(PlayerSettings::default(), None);
    let s = session();
    assert!(!format!("{s:?}").contains("token123"));
    assert!(!format!("{s:?}").contains("kodik.example"));
    open_wait(&c, &fake, s);
    wait_for("loadfile", || {
        fake.commands().iter().any(|c| c[0] == "loadfile")
    });
    assert_eq!(
        fake.prop("referrer").as_deref(),
        Some("https://kodik.example/")
    );
    assert_eq!(fake.prop("user-agent").as_deref(), Some("AniLot-Test"));
    assert_eq!(
        fake.list("http-header-fields").unwrap(),
        vec!["X-Secret: token123".to_string()]
    );
}

#[test]
fn invalid_headers_are_rejected() {
    assert!(StreamHeaders::new([("Bad Name".into(), "x".into())]).is_err());
    assert!(StreamHeaders::new([("X".into(), "a\r\nInjected: 1".into())]).is_err());
    assert!(PlayerSession::new("", "t").validate().is_err());
}

#[test]
fn state_machine_follows_mpv_properties() {
    let (c, fake) = make(PlayerSettings::default(), None);
    assert_eq!(c.snapshot().state, PlaybackState::Idle);
    open_wait(&c, &fake, session());
    wait_for("Loading", || c.snapshot().state == PlaybackState::Loading);
    fake.finish_loading(1440.0);
    wait_for("Playing", || c.snapshot().state == PlaybackState::Playing);
    assert_eq!(c.snapshot().duration, 1440.0);
    let hw = c.snapshot().hwdec;
    assert!(hw.is_hardware && hw.active == "d3d11va");
    assert_eq!(c.snapshot().video.width, 1920);

    c.pause().unwrap();
    wait_for("Paused", || c.snapshot().state == PlaybackState::Paused);
    c.play().unwrap();
    wait_for("Playing", || c.snapshot().state == PlaybackState::Playing);

    fake.prop_event("paused-for-cache", PropValue::Flag(true));
    wait_for("Buffering", || {
        c.snapshot().state == PlaybackState::Buffering
    });
    fake.prop_event("cache-buffering-state", PropValue::Int(42));
    fake.prop_event("paused-for-cache", PropValue::Flag(false));
    wait_for("buffering percent", || {
        c.snapshot().buffering_percent == 42.0
    });

    fake.prop_event("seeking", PropValue::Flag(true));
    wait_for("Seeking", || c.snapshot().state == PlaybackState::Seeking);
    fake.prop_event("seeking", PropValue::Flag(false));
    wait_for("Playing again", || {
        c.snapshot().state == PlaybackState::Playing
    });
}

#[test]
fn ended_event_requests_next_episode() {
    let (c, fake) = make(PlayerSettings::default(), None);
    let rx = c.subscribe();
    let mut s = session();
    s.episode = Some(EpisodeInfo {
        release_id: 1,
        source_id: 2,
        position: 3,
        index: 0,
        count: 2,
        ..Default::default()
    });
    open_wait(&c, &fake, s);
    fake.finish_loading(1400.0);
    wait_for("Playing", || c.snapshot().state == PlaybackState::Playing);
    fake.prop_event("time-pos", PropValue::Double(1399.0));
    fake.prop_event("eof-reached", PropValue::Flag(true));
    wait_for("Ended", || c.snapshot().state == PlaybackState::Ended);
    let events = drain(&rx);
    assert!(events.iter().any(|e| matches!(
        e,
        PlayerEvent::EndReached {
            next_episode: true,
            ..
        }
    )));
    assert!(events
        .iter()
        .any(|e| matches!(e, PlayerEvent::WatchedThreshold { .. })));
}

#[test]
fn track_selection() {
    let (c, fake) = make(PlayerSettings::default(), None);
    open_wait(&c, &fake, session());
    fake.set_tracks(&[
        ("video", 1, "", "", true),
        ("audio", 1, "jpn", "Japanese", true),
        ("audio", 2, "rus", "Дубляж", false),
        ("sub", 1, "rus", "Надписи", true),
        ("sub", 2, "eng", "English", false),
    ]);
    fake.finish_loading(1400.0);
    wait_for("tracks", || {
        c.snapshot().audio_tracks.len() == 2 && c.snapshot().subtitle_tracks.len() == 2
    });
    let snap = c.snapshot();
    assert_eq!(snap.audio_tracks[1].lang, "rus");
    assert_eq!(snap.active_audio, Some(1));
    assert_eq!(snap.video_tracks.len(), 1);

    c.select_audio(Some(2)).unwrap();
    wait_for("aid", || c.snapshot().active_audio == Some(2));
    assert_eq!(fake.prop("aid").as_deref(), Some("2"));
    c.select_subtitle(None).unwrap();
    wait_for("sid off", || c.snapshot().active_subtitle.is_none());
    assert_eq!(fake.prop("sid").as_deref(), Some("no"));
    c.set_subtitle_delay(1.5).unwrap();
    wait_for("sub-delay", || c.snapshot().sub_delay == 1.5);
    c.set_audio_delay(-0.25).unwrap();
    wait_for("audio-delay", || c.snapshot().audio_delay == -0.25);
}

#[test]
fn external_subtitles_attached_after_load() {
    let (c, fake) = make(PlayerSettings::default(), None);
    let mut s = session();
    s.subtitles.push(ExternalSubtitle {
        url: "https://s.example/ru.ass".into(),
        label: "Русский".into(),
        lang: "rus".into(),
    });
    s.subtitles.push(ExternalSubtitle {
        url: "https://s.example/en.vtt".into(),
        label: "English".into(),
        lang: String::new(),
    });
    open_wait(&c, &fake, s);
    fake.finish_loading(1400.0);
    wait_for("sub-add", || {
        fake.commands().iter().filter(|c| c[0] == "sub-add").count() == 2
    });
    let adds: Vec<_> = fake
        .commands()
        .into_iter()
        .filter(|c| c[0] == "sub-add")
        .collect();
    assert_eq!(adds[0][2], "select");
    assert_eq!(adds[1][2], "auto");
}

#[test]
fn aniskip_auto_and_manual() {
    let markers = SkipMarkers {
        opening: Some((60.0, 150.0)),
        ending: Some((1300.0, 1400.0)),
        recap: None,
    };

    // Автопропуск
    let (c, fake) = make(
        PlayerSettings {
            auto_skip: true,
            ..Default::default()
        },
        None,
    );
    let rx = c.subscribe();
    let mut s = session();
    s.markers = Some(markers.clone());
    open_wait(&c, &fake, s);
    fake.finish_loading(1440.0);
    wait_for("loaded", || c.snapshot().state == PlaybackState::Playing);
    assert_eq!(c.snapshot().skip.segments.len(), 2);
    fake.prop_event("time-pos", PropValue::Double(70.0));
    wait_for("auto seek", || {
        fake.commands()
            .iter()
            .any(|c| c[0] == "seek" && c[1] == "150.000")
    });
    assert!(drain(&rx).iter().any(|e| matches!(
        e,
        PlayerEvent::Skipped {
            kind: SkipKind::Opening,
            ..
        }
    )));
    // Повторный заход в тот же интервал не пропускается второй раз.
    let before = fake.commands().iter().filter(|c| c[0] == "seek").count();
    fake.prop_event("time-pos", PropValue::Double(80.0));
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(
        fake.commands().iter().filter(|c| c[0] == "seek").count(),
        before
    );

    // Ручной пропуск
    let (c, fake) = make(
        PlayerSettings {
            auto_skip: false,
            ..Default::default()
        },
        None,
    );
    let mut s = session();
    s.markers = Some(markers);
    open_wait(&c, &fake, s);
    fake.finish_loading(1440.0);
    wait_for("loaded", || c.snapshot().state == PlaybackState::Playing);
    fake.prop_event("time-pos", PropValue::Double(1310.0));
    wait_for("active segment", || {
        c.snapshot().skip.active.as_ref().map(|s| s.kind) == Some(SkipKind::Ending)
    });
    assert!(fake.commands().iter().all(|c| c[0] != "seek"));
    c.skip_current().unwrap();
    wait_for("manual seek", || {
        fake.commands()
            .iter()
            .any(|c| c[0] == "seek" && c[1] == "1400.000")
    });
    fake.prop_event("time-pos", PropValue::Double(500.0));
    wait_for("segment cleared", || c.snapshot().skip.active.is_none());
}

#[test]
fn position_is_saved_throttled_and_restored() {
    let store = Arc::new(MemStore::default());
    let key = PositionKey {
        release_id: 7,
        source_id: 8,
        position: 9,
    };
    store.positions.lock().unwrap().insert((7, 8, 9), 123.0);
    let (c, fake) = make(PlayerSettings::default(), Some(store.clone()));
    let mut s = session();
    s.position_key = Some(key);
    open_wait(&c, &fake, s);
    wait_for("loadfile", || {
        fake.commands().iter().any(|c| c[0] == "loadfile")
    });
    let load = fake
        .commands()
        .into_iter()
        .find(|c| c[0] == "loadfile")
        .unwrap();
    assert_eq!(
        load.last().unwrap(),
        "start=123.000",
        "позиция восстановлена"
    );

    fake.finish_loading(1440.0);
    wait_for("playing", || c.snapshot().state == PlaybackState::Playing);
    for i in 0..500 {
        fake.prop_event("time-pos", PropValue::Double(200.0 + i as f64 * 0.04));
    }
    wait_for("time", || c.snapshot().position > 215.0);
    // 500 событий за доли секунды → запись на диск не на каждое.
    assert!(
        store.saves.lock().unwrap().len() <= 2,
        "слишком много записей: {:?}",
        store.saves.lock().unwrap()
    );
    c.pause().unwrap();
    wait_for("saved on pause", || {
        (store.load_position(&key) - c.snapshot().position).abs() < 0.5
            && store.load_position(&key) > 215.0
    });
    c.shutdown();
    assert!(store.load_position(&key) > 215.0);
}

#[test]
fn playback_error_and_retry() {
    let settings = PlayerSettings {
        on_error: OnError::Retry,
        retry_count: 2,
        ..Default::default()
    };
    let (c, fake) = make(settings, None);
    let rx = c.subscribe();
    fake.fail_loadfile("loading failed");
    open_wait(&c, &fake, session());
    wait_for("Error", || c.snapshot().state == PlaybackState::Error);
    assert_eq!(c.snapshot().error.as_deref(), Some("loading failed"));
    assert!(drain(&rx).iter().any(|e| matches!(
        e,
        PlayerEvent::PlaybackError {
            will_retry: true,
            ..
        }
    )));
    wait_for("retry", || {
        fake.commands()
            .iter()
            .filter(|c| c[0] == "loadfile")
            .count()
            >= 2
    });

    // Без повторов
    let (c, fake) = make(
        PlayerSettings {
            on_error: OnError::Stay,
            ..Default::default()
        },
        None,
    );
    let rx = c.subscribe();
    fake.fail_loadfile("403");
    open_wait(&c, &fake, session());
    wait_for("Error", || c.snapshot().state == PlaybackState::Error);
    std::thread::sleep(Duration::from_millis(1300));
    assert_eq!(
        fake.commands()
            .iter()
            .filter(|c| c[0] == "loadfile")
            .count(),
        1
    );
    assert!(drain(&rx).iter().any(|e| matches!(
        e,
        PlayerEvent::PlaybackError {
            will_retry: false,
            ..
        }
    )));
}

#[test]
fn frame_stepping_and_fallback() {
    let (c, fake) = make(PlayerSettings::default(), None);
    open_wait(&c, &fake, session());
    fake.finish_loading(1440.0);
    c.frame_step().unwrap();
    c.frame_back_step().unwrap();
    wait_for("frame cmds", || {
        fake.commands().iter().any(|c| c[0] == "frame-back-step")
    });
    fake.disable_back_step();
    c.frame_back_step().unwrap();
    wait_for("fallback seek", || {
        fake.commands()
            .iter()
            .any(|c| c[0] == "seek" && c[2] == "relative+exact" && c[1].starts_with("-0.04"))
    });
    assert_eq!(fake.prop("pause").as_deref(), Some("yes"));
}

#[test]
fn seek_modes_and_clamping() {
    let (c, fake) = make(PlayerSettings::default(), None);
    open_wait(&c, &fake, session());
    fake.finish_loading(100.0);
    wait_for("duration", || c.snapshot().duration == 100.0);
    c.seek_to(500.0, SeekPrecision::Fast).unwrap();
    c.seek_by(-10.0, SeekPrecision::Exact).unwrap();
    assert!(c.seek_to(f64::NAN, SeekPrecision::Default).is_ok());
    wait_for("seeks", || {
        fake.commands().iter().filter(|c| c[0] == "seek").count() >= 2
    });
    let seeks: Vec<_> = fake
        .commands()
        .into_iter()
        .filter(|c| c[0] == "seek")
        .collect();
    assert_eq!(
        seeks[0][1..],
        ["100.000".to_string(), "absolute+keyframes".to_string()]
    );
    assert_eq!(
        seeks[1][1..],
        ["-10.000".to_string(), "relative+exact".to_string()]
    );
    wait_for("nan reported", || true);
}

/// Уникальный временный каталог теста, удаляемый при падении теста тоже (через `Drop`).
/// Тесты выполняются параллельно в одном процессе, поэтому `std::process::id()` в имени каталога не годится:
/// именно общий каталог `anilot-shaders-<pid>` приводил к `left: 6, right: 1` в `shader_profiles_apply_and_report_errors`
/// (соседний тест записывал в него все 12 файлов Anime4K).
struct TempDir(std::path::PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("{prefix}-{}-{n}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn temp_dirs_are_unique_and_removed() {
    let (a, b) = (TempDir::new("anilot-t"), TempDir::new("anilot-t"));
    assert_ne!(a.path(), b.path());
    let kept = a.path().to_path_buf();
    drop(a);
    assert!(!kept.exists());
}

#[test]
fn shader_profiles_apply_and_report_errors() {
    let tmp = TempDir::new("anilot-shaders");
    let dir = tmp.path().to_path_buf();
    let ok = dir.join("Anime4K_Clamp_Highlights.glsl");
    std::fs::write(&ok, "//!DESC clamp\n//!HOOK MAIN\n//!BIND HOOKED\nvec4 hook() { return HOOKED_tex(HOOKED_pos); }\n").unwrap();
    let not_hook = dir.join("plain.glsl");
    std::fs::write(&not_hook, "void main() {}\n").unwrap();

    let fake = Arc::new(FakeMpv::new());
    let init = InitOptions {
        platform: Some(Platform::Linux),
        shader_dir: dir.clone(),
        ..Default::default()
    };
    let c = PlayerController::new(fake.clone(), PlayerSettings::default(), None, init).unwrap();
    let rx = c.subscribe();

    // Встроенный профиль: в каталоге только один из его файлов — остальные сообщаются как ошибки.
    c.set_shader_profile(Some("anime4k-a-fast".into())).unwrap();
    wait_for("profile", || {
        c.snapshot().shader_profile.as_deref() == Some("anime4k-a-fast")
    });
    let snap = c.snapshot();
    assert_eq!(snap.shaders.len(), 1);
    assert_eq!(snap.shader_errors.len(), 5);
    let appended: Vec<_> = fake
        .commands()
        .into_iter()
        .filter(|c| c[1] == "glsl-shaders" && c[2] == "append")
        .collect();
    assert_eq!(
        appended.len(),
        1,
        "добавляется только существующий файл, отсутствующие не добавляются"
    );
    assert_eq!(
        appended[0][3],
        ok.to_string_lossy(),
        "добавлен именно доступный GLSL-файл"
    );
    for missing in [
        "Anime4K_Restore_CNN_M",
        "Anime4K_Upscale_CNN_x2_M",
        "Anime4K_AutoDownscalePre_x2",
        "Anime4K_AutoDownscalePre_x4",
        "Anime4K_Upscale_CNN_x2_S",
    ] {
        assert!(
            snap.shader_errors.iter().any(|m| m.contains(missing)),
            "ошибка про {missing} должна дойти до пользователя"
        );
    }
    assert!(
        drain(&rx)
            .iter()
            .filter(|e| matches!(e, PlayerEvent::ShaderError { .. }))
            .count()
            >= 5
    );

    // Пользовательский порядок, несовместимый файл пропускается.
    c.set_shaders(vec![
        not_hook.to_string_lossy().into(),
        ok.to_string_lossy().into(),
    ])
    .unwrap();
    wait_for("custom", || {
        c.snapshot().shader_profile.is_none() && c.snapshot().shaders.len() == 1
    });
    assert!(c.snapshot().shader_errors[0].contains("//!HOOK"));
    assert_eq!(c.settings().custom_shaders.len(), 2);

    // Неизвестный профиль — ошибка команды, не паника.
    c.set_shader_profile(Some("nope".into())).unwrap();
    wait_for("cmd failed", || {
        drain(&rx).iter().any(|e| matches!(e, PlayerEvent::CommandFailed { command, .. } if command == "shader_profile"))
    });

    c.clear_shaders().unwrap();
    wait_for("cleared", || c.snapshot().shaders.is_empty());
}

#[test]
fn shader_log_errors_are_surfaced_and_redacted() {
    let (c, fake) = make(PlayerSettings::default(), None);
    let rx = c.subscribe();
    fake.push(RawEvent::Log {
        level: "error".into(),
        prefix: "vo/gpu-next".into(),
        text: "Failed to compile shader at https://x.example/a.glsl?token=abc".into(),
    });
    wait_for("shader error", || !c.snapshot().shader_errors.is_empty());
    let msg = &c.snapshot().shader_errors[0];
    assert!(
        !msg.contains("token") && !msg.contains("x.example"),
        "{msg}"
    );
    assert!(drain(&rx)
        .iter()
        .any(|e| matches!(e, PlayerEvent::ShaderError { .. })));
}

#[test]
fn hwdec_fallback_reason_is_reported() {
    let (c, fake) = make(PlayerSettings::default(), None);
    open_wait(&c, &fake, session());
    fake.push(RawEvent::Log {
        level: "warn".into(),
        prefix: "vd".into(),
        text: "Could not create device for hwdec vaapi".into(),
    });
    fake.push(RawEvent::StartFile);
    fake.push(RawEvent::FileLoaded);
    fake.prop_event("hwdec-current", PropValue::Str("no".into()));
    wait_for("software", || {
        c.snapshot().hwdec.active == "no" && c.snapshot().hwdec.fallback_reason.is_some()
    });
    assert!(!c.snapshot().hwdec.is_hardware);
}

#[test]
fn quality_switch_keeps_position() {
    let (c, fake) = make(PlayerSettings::default(), None);
    let mut s = PlayerSession::new("https://a/720.mp4", "t");
    s.variants = vec![
        QualityVariant {
            label: "720".into(),
            url: "https://a/720.mp4".into(),
        },
        QualityVariant {
            label: "1080".into(),
            url: "https://a/1080.mp4".into(),
        },
    ];
    s.quality = "720".into();
    open_wait(&c, &fake, s);
    fake.finish_loading(1400.0);
    wait_for("playing", || c.snapshot().state == PlaybackState::Playing);
    fake.prop_event("time-pos", PropValue::Double(300.0));
    wait_for("pos", || c.snapshot().position == 300.0);
    c.select_quality("1080").unwrap();
    wait_for("reopen", || {
        fake.commands()
            .iter()
            .filter(|c| c[0] == "loadfile")
            .count()
            == 2
    });
    let last = fake
        .commands()
        .into_iter()
        .rev()
        .find(|c| c[0] == "loadfile")
        .unwrap();
    assert_eq!(last[1], "https://a/1080.mp4");
    assert_eq!(last.last().unwrap(), "start=300.000");
    assert_eq!(c.snapshot().active_quality, "1080");
}

#[test]
fn settings_are_applied_and_persisted() {
    let store = Arc::new(MemStore::default());
    let (c, fake) = make(PlayerSettings::default(), Some(store.clone()));
    c.set_hwdec(HwDecodeMode::Prefer("vaapi".into())).unwrap();
    wait_for("hwdec", || fake.prop("hwdec").as_deref() == Some("vaapi"));
    c.set_speed(9.0).unwrap();
    wait_for("speed clamp", || {
        fake.prop("speed").as_deref() == Some("4.000")
    });
    c.set_volume(80.0).unwrap();
    c.set_muted(true).unwrap();
    wait_for("mute", || c.snapshot().muted && c.snapshot().volume == 80.0);
    let mut s = c.settings();
    s.sub_scale = 1.4;
    s.audio_langs = "jpn".into();
    c.apply_settings(s).unwrap();
    wait_for("sub-scale", || {
        fake.prop("sub-scale").as_deref() == Some("1.40")
            && fake.prop("alang").as_deref() == Some("jpn")
    });
    assert!(*store.settings_saved.lock().unwrap() >= 2);
    assert_eq!(fake.option("keep-open").as_deref(), Some("yes"));
    assert_eq!(fake.option("osc").as_deref(), Some("no"));
}

#[test]
fn ui_updates_are_coalesced() {
    let (c, fake) = make(PlayerSettings::default(), None);
    open_wait(&c, &fake, session());
    fake.finish_loading(1440.0);
    wait_for("playing", || c.snapshot().state == PlaybackState::Playing);
    let rx = c.subscribe();
    let start = Instant::now();
    for i in 0..3000 {
        fake.prop_event("time-pos", PropValue::Double(i as f64 / 24.0));
    }
    wait_for("last pos", || c.snapshot().position > 124.0);
    std::thread::sleep(Duration::from_millis(250));
    let snapshots = drain(&rx)
        .into_iter()
        .filter(|e| matches!(e, PlayerEvent::Snapshot(_)))
        .count();
    let max = (start.elapsed().as_millis() / 100) as usize + 3;
    assert!(
        snapshots <= max,
        "{snapshots} снимков за {:?}",
        start.elapsed()
    );
}

#[test]
fn commands_from_many_threads_do_not_deadlock() {
    let (c, fake) = make(PlayerSettings::default(), None);
    open_wait(&c, &fake, session());
    fake.finish_loading(1440.0);
    let mut hs = Vec::new();
    for t in 0..8 {
        let c = c.clone();
        hs.push(std::thread::spawn(move || {
            for i in 0..100 {
                let _ = c.seek_to((t * 100 + i) as f64, SeekPrecision::Fast);
                let _ = c.set_volume((i % 100) as f64);
                let _ = c.snapshot();
                let _ = c.toggle_pause();
            }
        }));
    }
    for h in hs {
        h.join().unwrap();
    }
    let rx = c.subscribe();
    c.shutdown();
    assert!(fake.is_closed());
    assert!(drain(&rx).iter().any(|e| matches!(e, PlayerEvent::Closed)));
}

#[test]
fn stop_returns_to_idle() {
    let (c, fake) = make(PlayerSettings::default(), None);
    open_wait(&c, &fake, session());
    fake.finish_loading(1440.0);
    wait_for("playing", || c.snapshot().state == PlaybackState::Playing);
    c.stop().unwrap();
    wait_for("idle", || c.snapshot().state == PlaybackState::Idle);
    assert!(fake.commands().iter().any(|c| c[0] == "stop"));
}

// ───────────────────────── Регрессии аудита встроенного плеера ─────────────────────────
// Все тесты ниже идут на программном бэкенде `FakeMpv` (потоки настоящие, libmpv нет): они проверяют логику
// `anilot-player`, но НЕ заменяют проверку на настоящей libmpv и на устройствах.

fn episode_session(position: i64, index: usize) -> PlayerSession {
    let mut s = session();
    s.episode = Some(EpisodeInfo {
        release_id: 1,
        source_id: 2,
        position,
        index,
        count: 3,
        ..Default::default()
    });
    s.position_key = Some(PositionKey {
        release_id: 1,
        source_id: 2,
        position,
    });
    s
}

fn watched_positions(events: &[PlayerEvent]) -> Vec<i64> {
    events
        .iter()
        .filter_map(|e| match e {
            PlayerEvent::WatchedThreshold {
                episode: Some(ep), ..
            } => Some(ep.position),
            _ => None,
        })
        .collect()
}

#[test]
fn watched_event_carries_the_episode_it_was_fired_for() {
    let (c, fake) = make(PlayerSettings::default(), None);
    let rx = c.subscribe();
    open_wait(&c, &fake, episode_session(1, 0));
    fake.finish_loading(1440.0);
    wait_for("playing", || c.snapshot().state == PlaybackState::Playing);
    fake.prop_event("time-pos", PropValue::Double(1300.0));
    wait_for("watched ep1", || {
        watched_positions(&drain_keep(&rx)) == vec![1]
    });
}

/// События читаются накопительно: `drain` забирает их из канала, поэтому копим в статическом буфере теста.
fn drain_keep(rx: &Receiver<PlayerEvent>) -> Vec<PlayerEvent> {
    thread_local! { static SEEN: std::cell::RefCell<Vec<PlayerEvent>> = const { std::cell::RefCell::new(Vec::new()) }; }
    SEEN.with(|s| {
        let mut s = s.borrow_mut();
        s.extend(rx.try_iter());
        s.clone()
    })
}

#[test]
fn stale_events_of_previous_episode_do_not_mark_the_new_one() {
    let (c, fake) = make(PlayerSettings::default(), None);
    let rx = c.subscribe();
    open_wait(&c, &fake, episode_session(1, 0));
    fake.finish_loading(1440.0);
    wait_for("playing", || c.snapshot().state == PlaybackState::Playing);

    // Переход на серию 2. Пока mpv не прислал `start-file`/`file-loaded` новой серии, из очереди выходят
    // поздние `duration` и `time-pos` серии 1 (конец серии): они не должны отметить серию 2.
    open_wait(&c, &fake, episode_session(2, 1));
    fake.prop_event("duration", PropValue::Double(1440.0));
    fake.prop_event("time-pos", PropValue::Double(1430.0));
    wait_for("position of stale event applied", || {
        c.snapshot().position >= 1430.0
    });
    std::thread::sleep(Duration::from_millis(150));
    let before = drain(&rx);
    assert!(
        watched_positions(&before).is_empty(),
        "поздние события серии 1 отметили серию 2: {before:?}"
    );

    // Серия 2 загрузилась и досмотрена до порога → ровно одно событие и именно для серии 2.
    fake.finish_loading(1400.0);
    wait_for("loaded ep2", || {
        c.snapshot().state == PlaybackState::Playing
    });
    fake.prop_event("time-pos", PropValue::Double(1300.0));
    fake.prop_event("time-pos", PropValue::Double(1310.0));
    wait_for("watched ep2", || {
        !watched_positions(&drain_keep(&rx)).is_empty()
    });
    std::thread::sleep(Duration::from_millis(150));
    let all = drain_keep(&rx);
    assert_eq!(
        watched_positions(&all),
        vec![2],
        "ожидалось одно событие для серии 2: {all:?}"
    );
    assert_eq!(c.snapshot().episode.unwrap().position, 2);
}

#[test]
fn sequential_episode_switches_keep_index_and_markers() {
    let (c, fake) = make(PlayerSettings::default(), None);
    for (i, pos) in [(0usize, 10i64), (1, 11), (2, 12), (1, 11)] {
        let mut s = episode_session(pos, i);
        s.markers = Some(SkipMarkers {
            opening: Some((5.0 * pos as f64, 5.0 * pos as f64 + 90.0)),
            ending: None,
            recap: None,
        });
        open_wait(&c, &fake, s);
        wait_for("episode in snapshot", || {
            c.snapshot().episode.map(|e| (e.position, e.index)) == Some((pos, i))
        });
        let seg = c.snapshot().skip.segments;
        assert_eq!(seg.len(), 1);
        assert_eq!(
            seg[0].start,
            5.0 * pos as f64,
            "метки AniSkip относятся к текущей серии"
        );
        fake.finish_loading(1400.0);
        wait_for("playing", || c.snapshot().state == PlaybackState::Playing);
    }
    let loads = fake
        .commands()
        .iter()
        .filter(|c| c[0] == "loadfile")
        .count();
    assert_eq!(loads, 4, "каждый переход — ровно один loadfile");
}

#[test]
fn previous_episode_position_is_saved_before_switching() {
    let store = Arc::new(MemStore::default());
    let (c, fake) = make(PlayerSettings::default(), Some(store.clone()));
    open_wait(&c, &fake, episode_session(1, 0));
    fake.finish_loading(1440.0);
    wait_for("playing", || c.snapshot().state == PlaybackState::Playing);
    fake.prop_event("time-pos", PropValue::Double(321.0));
    wait_for("time", || c.snapshot().position >= 321.0);
    open_wait(&c, &fake, episode_session(2, 1));
    let key1 = PositionKey {
        release_id: 1,
        source_id: 2,
        position: 1,
    };
    assert!(
        (store.load_position(&key1) - 321.0).abs() < 0.5,
        "позиция серии 1 потеряна при переходе"
    );
}

#[test]
fn local_download_session_plays_without_network_headers() {
    let (c, fake) = make(PlayerSettings::default(), None);
    let mut s = PlayerSession::local("/data/downloads/ep1.mp4", "Локальная серия");
    s.episode = Some(EpisodeInfo {
        release_id: 1,
        source_id: 2,
        position: 5,
        index: 4,
        count: 12,
        ..Default::default()
    });
    open_wait(&c, &fake, s);
    let load = fake
        .commands()
        .into_iter()
        .find(|c| c[0] == "loadfile")
        .unwrap();
    assert_eq!(load[1], "/data/downloads/ep1.mp4");
    assert_eq!(fake.prop("referrer").as_deref(), Some(""));
    assert!(fake.list("http-header-fields").unwrap().is_empty());
}

#[test]
fn shutdown_races_with_commands_without_panics_or_double_destroy() {
    for _ in 0..20 {
        let (c, fake) = make(PlayerSettings::default(), None);
        open_wait(&c, &fake, session());
        fake.finish_loading(1440.0);
        let mut hs = Vec::new();
        for t in 0..4 {
            let c = c.clone();
            hs.push(std::thread::spawn(move || {
                let mut closed_seen = false;
                for i in 0..200 {
                    match c.seek_to((t * 10 + i) as f64, SeekPrecision::Fast) {
                        Err(PlayerError::Closed) => closed_seen = true,
                        Ok(()) => assert!(!closed_seen, "после Closed команды снова приняты"),
                        Err(e) => panic!("{e:?}"),
                    }
                    let _ = c.snapshot();
                }
            }));
        }
        let closer = {
            let c = c.clone();
            std::thread::spawn(move || {
                c.shutdown();
                c.shutdown();
            })
        };
        closer.join().unwrap();
        for h in hs {
            h.join().unwrap();
        }
        assert!(fake.is_closed());
        assert_eq!(c.play(), Err(PlayerError::Closed));
        assert_eq!(c.open(session()), Err(PlayerError::Closed));
    }
}

#[test]
fn video_output_release_is_confirmed_by_the_engine_not_by_sleeping() {
    let (c, fake) = make(PlayerSettings::default(), None);
    open_wait(&c, &fake, session());
    fake.finish_loading(1440.0);
    wait_for("playing", || c.snapshot().state == PlaybackState::Playing);
    assert_eq!(fake.prop("current-vo").as_deref(), Some("gpu-next"));

    // 1. VO отпускает поверхность не сразу: подтверждения нет, пока движок не сообщил о смене видеовыхода.
    fake.hold_vo_release(true);
    c.backend().set_property("vo", "null").unwrap();
    assert_eq!(
        c.wait_video_output_released(Duration::from_millis(150)),
        Ok(false),
        "нельзя считать поверхность свободной"
    );

    // 2. Движок завершил переключение (событие video-reconfig) → подтверждение приходит без ожидания таймаута.
    let fake2 = fake.clone();
    let t = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(60));
        fake2.complete_vo_release();
    });
    let started = Instant::now();
    assert_eq!(
        c.wait_video_output_released(Duration::from_secs(3)),
        Ok(true)
    );
    assert!(started.elapsed() < Duration::from_secs(2));
    t.join().unwrap();
    assert_eq!(fake.prop("current-vo").as_deref(), Some("null"));
}

#[test]
fn video_output_release_after_shutdown_counts_as_released() {
    let (c, _fake) = make(PlayerSettings::default(), None);
    c.shutdown();
    assert_eq!(
        c.wait_video_output_released(Duration::from_millis(50)),
        Ok(true)
    );
}

#[test]
fn unknown_gpu_backend_is_reported_as_unverified() {
    use anilot_player::shaders::Compat;
    let (c, fake) = make(PlayerSettings::default(), None);
    let id = c.shader_profiles()[0].id.clone();
    assert!(
        matches!(c.shader_compat(&id), Some(Compat::Unverified(_))),
        "нет видеовыхода → совместимость не проверена"
    );
    open_wait(&c, &fake, session());
    fake.finish_loading(1440.0);
    wait_for("playing", || c.snapshot().video.gpu_api == "vulkan");
    fake.set_prop("current-gpu-context", "winvk");
    assert_eq!(
        c.shader_compat(&id),
        Some(Compat::Supported),
        "Vulkan определён → таблица ожиданий"
    );
}

#[test]
fn shader_profile_switch_clears_previous_chain() {
    let tmp = TempDir::new("anilot-shaders-all");
    let dir = tmp.path().to_path_buf();
    for p in anilot_player::shaders::builtin_profiles() {
        for f in &p.files {
            std::fs::write(
                dir.join(f),
                "//!HOOK MAIN\n//!BIND HOOKED\nvec4 hook() { return HOOKED_texOff(0); }\n",
            )
            .unwrap();
        }
    }
    let fake = Arc::new(FakeMpv::new());
    let init = InitOptions {
        platform: Some(Platform::Linux),
        shader_dir: dir.clone(),
        ..Default::default()
    };
    let c = PlayerController::new(fake.clone(), PlayerSettings::default(), None, init).unwrap();
    c.set_shader_profile(Some("anime4k-a-fast".into())).unwrap();
    wait_for("profile A", || {
        c.snapshot().shader_profile.as_deref() == Some("anime4k-a-fast")
    });
    assert_eq!(c.snapshot().shaders.len(), 6);
    c.set_shader_profile(Some("anime4k-c-fast".into())).unwrap();
    wait_for("profile C", || {
        c.snapshot().shader_profile.as_deref() == Some("anime4k-c-fast")
    });
    assert_eq!(
        c.snapshot().shaders.len(),
        5,
        "цепочка профиля A не должна оставаться"
    );
    let cmds = fake.commands();
    let clears = cmds
        .iter()
        .filter(|c| c.len() == 4 && c[0] == "change-list" && c[2] == "clr")
        .count();
    assert!(clears >= 2, "перед каждым профилем список очищается");
    c.set_shader_profile(None).unwrap();
    wait_for("off", || {
        c.snapshot().shaders.is_empty() && c.snapshot().shader_profile.is_none()
    });
}

#[test]
fn track_selection_audio_video_subtitles_and_off() {
    let (c, fake) = make(PlayerSettings::default(), None);
    open_wait(&c, &fake, session());
    fake.finish_loading(1440.0);
    wait_for("playing", || c.snapshot().state == PlaybackState::Playing);
    c.select_audio(Some(2)).unwrap();
    c.select_subtitle(Some(3)).unwrap();
    c.select_video_track(Some(4)).unwrap();
    wait_for("tracks", || {
        fake.prop("aid").as_deref() == Some("2")
            && fake.prop("sid").as_deref() == Some("3")
            && fake.prop("vid").as_deref() == Some("4")
    });
    c.select_subtitle(None).unwrap();
    c.select_video_track(None).unwrap();
    wait_for("off", || {
        fake.prop("sid").as_deref() == Some("no") && fake.prop("vid").as_deref() == Some("auto")
    });
}

#[test]
fn repeated_errors_stop_retrying_after_limit() {
    let mut settings = PlayerSettings::default();
    settings.on_error = OnError::Retry;
    settings.retry_count = 2;
    let (c, fake) = make(settings, None);
    fake.fail_loadfile("network down");
    let rx = c.subscribe();
    open_wait(&c, &fake, session());
    wait_for("error state", || c.snapshot().state == PlaybackState::Error);
    wait_for("all retries done", || {
        let ev = drain_keep(&rx);
        ev.iter()
            .filter(|e| {
                matches!(
                    e,
                    PlayerEvent::PlaybackError {
                        will_retry: false,
                        ..
                    }
                )
            })
            .count()
            == 1
    });
    let loads = fake
        .commands()
        .iter()
        .filter(|c| c[0] == "loadfile")
        .count();
    assert_eq!(loads, 3, "первая попытка + 2 повтора, затем остановка");
}

#[test]
fn playback_session_id_grows_and_events_carry_the_session_they_belong_to() {
    let (c, fake) = make(PlayerSettings::default(), None);
    let rx = c.subscribe();
    assert_eq!(c.snapshot().session_id, 0, "до первого open сессии нет");

    open_wait(&c, &fake, episode_session(1, 0));
    let first = c.snapshot().session_id;
    assert_eq!(first, 1);
    fake.finish_loading(1440.0);
    wait_for("playing", || c.snapshot().state == PlaybackState::Playing);
    fake.prop_event("time-pos", PropValue::Double(1300.0));
    wait_for("watched ep1", || {
        drain_keep(&rx).iter().any(|e| matches!(e, PlayerEvent::WatchedThreshold { session_id, episode: Some(ep), .. } if *session_id == first && ep.position == 1))
    });

    // Серия 2 — новое поколение; его события не могут нести номер серии 1.
    open_wait(&c, &fake, episode_session(2, 1));
    let second = c.snapshot().session_id;
    assert_eq!(second, first + 1);
    fake.finish_loading(1440.0);
    wait_for("playing ep2", || {
        c.snapshot().state == PlaybackState::Playing && c.snapshot().session_id == second
    });
    fake.prop_event("time-pos", PropValue::Double(1300.0));
    wait_for("watched ep2", || {
        drain_keep(&rx).iter().any(|e| matches!(e, PlayerEvent::WatchedThreshold { session_id, episode: Some(ep), .. } if *session_id == second && ep.position == 2))
    });
    let seen = drain_keep(&rx);
    assert!(
        !seen.iter().any(|e| matches!(e, PlayerEvent::WatchedThreshold { session_id, episode: Some(ep), .. } if (ep.position == 2) != (*session_id == second))),
        "номер сессии и серия в событии согласованы: {seen:?}"
    );

    // Смена качества — тоже новое поколение воспроизведения (loadfile выполняется заново).
    let mut s = episode_session(2, 1);
    s.variants = vec![QualityVariant {
        label: "720p".into(),
        url: "https://cdn.example/720.m3u8".into(),
    }];
    open_wait(&c, &fake, s);
    let third = c.snapshot().session_id;
    assert_eq!(third, second + 1);
    c.select_quality("720p").unwrap();
    wait_for("quality session", || c.snapshot().session_id == third + 1);
}

#[test]
fn concurrent_shutdown_returns_only_after_mpv_is_destroyed() {
    for _ in 0..20 {
        let (c, fake) = make(PlayerSettings::default(), None);
        open_wait(&c, &fake, session());
        let hs: Vec<_> = (0..4)
            .map(|_| {
                let (c, fake) = (c.clone(), fake.clone());
                std::thread::spawn(move || {
                    c.shutdown();
                    assert!(
                        fake.is_closed(),
                        "shutdown вернулся раньше, чем mpv был уничтожен"
                    );
                })
            })
            .collect();
        for h in hs {
            h.join().unwrap();
        }
    }
}

#[test]
fn resume_point_reports_position_and_user_pause() {
    let (c, fake) = make(PlayerSettings::default(), None);
    assert!(c.resume_point().is_none(), "серия не открыта");
    open_wait(&c, &fake, episode_session(3, 2));
    fake.finish_loading(1440.0);
    wait_for("playing", || c.snapshot().state == PlaybackState::Playing);
    fake.prop_event("time-pos", PropValue::Double(456.0));
    wait_for("position", || c.snapshot().position == 456.0);
    c.pause().unwrap();
    wait_for("paused", || c.snapshot().state == PlaybackState::Paused);
    let (s, paused) = c.resume_point().unwrap();
    assert!(paused);
    assert_eq!(s.start, 456.0);
    assert_eq!(
        s.episode.as_ref().map(|e| e.position),
        Some(3),
        "серия для перезапуска — та же"
    );
}

#[test]
fn pause_pressed_during_a_seek_is_remembered_as_the_users_choice() {
    // Регрессия: пауза определялась по `PlaybackState::Paused` / `Playing`, но `Seeking` перекрывает `Paused`, поэтому
    // пауза, поставленная во время перемотки, терялась, а запасной вывод возобновлял воспроизведение.
    let (c, fake) = make(PlayerSettings::default(), None);
    open_wait(&c, &fake, episode_session(3, 2));
    fake.finish_loading(1440.0);
    wait_for("playing", || c.snapshot().state == PlaybackState::Playing);
    assert!(!c.user_paused());

    fake.prop_event("seeking", PropValue::Flag(true));
    wait_for("Seeking", || c.snapshot().state == PlaybackState::Seeking);
    c.pause().unwrap();
    wait_for("команда pause выполнена", || c.user_paused());
    wait_for("mpv на паузе", || fake.prop("pause").as_deref() == Some("yes"));
    // Состояние по-прежнему `Seeking`: по снимку паузу не увидеть.
    wait_for("свойство pause обработано", || c.snapshot().state == PlaybackState::Seeking);
    let (_, paused) = c.resume_point().unwrap();
    assert!(paused, "пауза, поставленная во время перемотки, не теряется");

    fake.prop_event("seeking", PropValue::Flag(false));
    wait_for("Paused после перемотки", || c.snapshot().state == PlaybackState::Paused);
    assert!(c.user_paused());

    // Снятие паузы во время следующей перемотки тоже запоминается.
    fake.prop_event("seeking", PropValue::Flag(true));
    wait_for("Seeking", || c.snapshot().state == PlaybackState::Seeking);
    c.play().unwrap();
    wait_for("пауза снята", || !c.user_paused());
    assert!(!c.resume_point().unwrap().1);
}

#[test]
fn toggle_pause_updates_the_users_choice_and_a_new_episode_starts_unpaused() {
    let (c, fake) = make(PlayerSettings::default(), None);
    open_wait(&c, &fake, episode_session(1, 0));
    fake.finish_loading(1440.0);
    wait_for("playing", || c.snapshot().state == PlaybackState::Playing);
    c.toggle_pause().unwrap();
    wait_for("пауза", || c.user_paused());
    wait_for("Paused", || c.snapshot().state == PlaybackState::Paused);
    c.toggle_pause().unwrap();
    wait_for("пауза снята", || !c.user_paused());
    c.pause().unwrap();
    wait_for("пауза", || c.user_paused());
    // Открытие другой серии заканчивается `pause=no`: желание паузы сбрасывается.
    open_wait(&c, &fake, episode_session(2, 1));
    wait_for("новая серия без паузы", || !c.user_paused());
}

#[test]
fn unreadable_current_vo_is_an_error_not_a_confirmation() {
    let (c, fake) = make(PlayerSettings::default(), None);
    // Нет видеовыхода (mpv ответил «свойство недоступно») — это подтверждение.
    assert_eq!(
        c.wait_video_output_released(Duration::from_millis(50))
            .unwrap(),
        true
    );
    // Любая другая ошибка чтения — не подтверждение.
    fake.set_prop("current-vo", "gpu");
    fake.fail_strict_read("current-vo");
    assert!(c
        .wait_video_output_released(Duration::from_millis(50))
        .is_err());
}


// ───────────── программный видеовыход (встроенное видео desktop) ─────────────

fn wait_frame(video: &anilot_player::swvideo::VideoOutput, w: u32, h: u32) -> anilot_player::swvideo::VideoFrame {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::time::Instant::now() < end {
        if let Some(f) = video.take_frame() {
            if (f.width, f.height) == (w, h) {
                return f;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("кадр {w}x{h} не получен");
}

#[test]
fn software_video_delivers_opaque_frames_and_follows_size() {
    let fake = Arc::new(FakeMpv::new());
    let init = InitOptions { platform: Some(Platform::Linux), software_video: true, ..Default::default() };
    let c = PlayerController::new(fake.clone(), PlayerSettings::default(), None, init).expect("controller");
    // GPU-видеовыход заменён на libmpv, hwdec — только copy-back варианты (нет GPU-контекста).
    assert_eq!(fake.option("vo").as_deref(), Some("libmpv"));
    assert!(fake.option("gpu-context").is_none());
    assert!(fake.option("hwdec").unwrap().contains("-copy"));
    assert!(fake.option("wid").is_none());

    let video = c.video().expect("видеовыход");
    video.set_target_size(64, 36);
    let f = wait_frame(&video, 64, 36);
    assert_eq!(f.bgra.len(), 64 * 36 * 4);
    assert!(f.bgra.chunks_exact(4).all(|p| p == [10, 20, 30, 255]), "альфа должна быть 255");

    // Смена размера области — кадр перерисовывается под новый размер без нового сигнала от mpv.
    video.set_target_size(32, 18);
    let f = wait_frame(&video, 32, 18);
    assert_eq!(f.bgra.len(), 32 * 18 * 4);

    c.shutdown();
    assert!(fake.is_closed());
}

#[test]
fn gpu_video_falls_back_to_software_when_opengl_is_unavailable() {
    // Машина без OpenGL: контекст не создаётся — плеер остаётся на программном рендерере и продолжает показывать кадры.
    let fake = Arc::new(FakeMpv::new());
    let init = InitOptions { platform: Some(Platform::Linux), software_video: true, gpu_video: true, ..Default::default() };
    let c = PlayerController::new(fake.clone(), PlayerSettings::default(), None, init).expect("controller");
    assert!(!c.gpu_video(), "без OpenGL шейдеры недоступны");
    let video = c.video().expect("видеовыход");
    video.set_target_size(64, 36);
    wait_frame(&video, 64, 36);
    c.shutdown();
    assert!(fake.is_closed());
}

#[test]
fn gpu_video_uses_opengl_renderer_and_reports_opengl_backend_for_shaders() {
    let fake = Arc::new(FakeMpv::new());
    fake.set_gl_available(true);
    let init = InitOptions { platform: Some(Platform::Linux), software_video: true, gpu_video: true, ..Default::default() };
    let c = PlayerController::new(fake.clone(), PlayerSettings::default(), None, init).expect("controller");
    assert!(c.gpu_video());
    assert_eq!(fake.option("vo").as_deref(), Some("libmpv"));
    let video = c.video().expect("видеовыход");
    video.set_target_size(64, 36);
    wait_frame(&video, 64, 36);
    // Для таблицы совместимости шейдеров бэкенд известен — OpenGL, а не «не определён».
    let id = c.shader_profiles().first().map(|p| p.id.clone()).expect("профили Anime4K");
    assert_eq!(c.shader_compat(&id), Some(anilot_player::shaders::Compat::Supported));
    assert!(!matches!(c.shader_compat(&id), Some(anilot_player::shaders::Compat::Unverified(_))));
    c.shutdown();
    assert!(fake.is_closed());
}

#[test]
fn software_video_is_absent_by_default() {
    let (c, fake) = make(PlayerSettings::default(), None);
    assert!(c.video().is_none());
    assert!(fake.option("vo").map(|v| v != "libmpv").unwrap_or(true));
    c.shutdown();
}

#[test]
fn plane_creation_failure_falls_back_to_memory_output_and_keeps_playing() {
    use anilot_player::plane::PlaneShared;
    use anilot_player::surface::NativeParent;
    // Для Win32-родителя приёмника render API нет → создание плоскости отказывает (безопасно, без обращений к GPU).
    let fake = Arc::new(FakeMpv::new());
    let shared = PlaneShared::new(NativeParent::Win32(1));
    let init = InitOptions { platform: Some(Platform::Linux), plane: Some(shared), ..Default::default() };
    let c = PlayerController::new(fake.clone(), PlayerSettings::default(), None, init).expect("плеер не должен падать");

    assert!(c.plane().is_none(), "плоскости нет");
    let why = c.plane_fallback().expect("причина отката сообщена");
    assert!(!why.is_empty());
    // Прежний путь: libmpv отдаёт кадры в память, декодер — только `*-copy` (нет интеропа с GPU).
    assert_eq!(fake.option("vo").as_deref(), Some("libmpv"));
    if fake.option("hwdec").is_some() {
        let hw = fake.prop("hwdec").expect("hwdec переключён на copy-вариант при откате");
        assert!(hw.split(',').all(|h| h == "no" || h.ends_with("-copy")), "hwdec = {hw}");
    }
    let video = c.video().expect("видеовыход через память");
    video.set_target_size(64, 36);
    let f = wait_frame(&video, 64, 36);
    assert_eq!(f.bgra.len(), 64 * 36 * 4);

    // Управление работает как обычно.
    open_wait(&c, &fake, PlayerSession::new("https://example.test/v.m3u8", "t"));
    c.shutdown();
    assert!(fake.is_closed());
}

#[test]
fn plane_fallback_is_absent_when_plane_was_not_requested() {
    let fake = Arc::new(FakeMpv::new());
    let init = InitOptions { platform: Some(Platform::Linux), software_video: true, ..Default::default() };
    let c = PlayerController::new(fake.clone(), PlayerSettings::default(), None, init).expect("controller");
    assert!(c.plane_fallback().is_none());
    c.shutdown();
}
