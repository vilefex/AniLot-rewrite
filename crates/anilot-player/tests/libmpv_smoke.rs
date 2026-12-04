//! Проверка настоящей libmpv (без окна и звука: `vo=null`, `ao=null`).
//! Запускается в CI после сборки libmpv:
//!   ANILOT_LIBMPV_DIR=build/mpv/linux/lib ANILOT_LIBMPV_TEST=1 cargo test -p anilot-player --test libmpv_smoke -- --ignored
//! Проверяет перемотку на настоящем seekable MP4-файле, созданном в CI через FFmpeg.

use anilot_player::*;
use std::time::{Duration, Instant};

fn wait_for(what: &str, secs: u64, mut cond: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < end {
        if cond() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("не дождались: {what}");
}

#[test]
#[ignore = "нужна собранная libmpv (ANILOT_LIBMPV_TEST=1)"]
fn real_libmpv_plays_seeks_and_shuts_down() {
    if std::env::var("ANILOT_LIBMPV_TEST").is_err() {
        return;
    }
    let init = InitOptions {
        extra: vec![
            ("vo".into(), "null".into()),
            ("ao".into(), "null".into()),
            ("hwdec".into(), "no".into()),
        ],
        ..Default::default()
    };
    let c = PlayerController::with_libmpv(PlayerSettings::default(), None, init)
        .expect("libmpv загружается и инициализируется");
    let rx = c.subscribe();
    let media_path = std::env::var_os("ANILOT_LIBMPV_TEST_FILE")
        .map(std::path::PathBuf::from)
        .expect("ANILOT_LIBMPV_TEST_FILE указывает на seekable MP4-файл");
    assert!(media_path.is_file(), "тестовый MP4-файл существует");

    let session = PlayerSession::local(media_path.to_string_lossy().into_owned(), "smoke");
    c.open(session).unwrap();
    wait_for("Playing", 20, || {
        c.snapshot().state == PlaybackState::Playing
    });
    wait_for("position advances", 10, || c.snapshot().position > 0.5);
    assert_eq!(c.snapshot().video.width, 320);
    assert!(!c.snapshot().video_tracks.is_empty());

    c.pause().unwrap();
    wait_for("Paused", 10, || c.snapshot().state == PlaybackState::Paused);
    c.seek_to(10.0, SeekPrecision::Exact).unwrap();
    wait_for("seek landed", 10, || {
        (c.snapshot().position - 10.0).abs() < 1.0
    });
    c.frame_step().unwrap();
    c.set_speed(1.5).unwrap();
    wait_for("speed", 10, || (c.snapshot().speed - 1.5).abs() < 0.01);
    c.set_volume(40.0).unwrap();
    wait_for("volume", 10, || (c.snapshot().volume - 40.0).abs() < 1.0);

    // Несуществующий файл → состояние Error, плеер остаётся рабочим.
    c.open(PlayerSession::new(
        "/nonexistent/anilot-missing.mkv",
        "missing",
    ))
    .unwrap();
    wait_for("Error", 15, || c.snapshot().state == PlaybackState::Error);

    c.shutdown();
    assert!(rx.try_iter().any(|e| matches!(e, PlayerEvent::Closed)));
}
