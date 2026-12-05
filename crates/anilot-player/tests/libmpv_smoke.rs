//! Проверка настоящей libmpv (без окна и звука: `vo=null`, `ao=null`).
//! Запускается в CI после сборки libmpv:
//!   ANILOT_LIBMPV_DIR=build/mpv/linux/lib ANILOT_LIBMPV_TEST=1 cargo test -p anilot-player --test libmpv_smoke -- --ignored
//! Воспроизводится сгенерированный FFmpeg-источник (`av://lavfi:testsrc`), внешних файлов не нужно.

use anilot_player::swvideo::VideoFrame;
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
    // lavfi testsrc is a generated input, not a seekable media file. Use a checked-in
    // MP4 fixture so this smoke test exercises absolute seeking on real media.
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("seek-smoke.mp4");
    assert!(
        fixture.is_file(),
        "seekable MP4 fixture is missing: {}",
        fixture.display()
    );
    c.open(PlayerSession::local(
        fixture.to_string_lossy().into_owned(),
        "smoke",
    ))
    .unwrap();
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

/// Встроенное видео: настоящая libmpv рисует `testsrc` в память, кадры не чёрные, непрозрачные, нужного размера;
/// смена размера области перерисовывает кадр; плеер закрывается без зависаний и падений.
#[test]
#[ignore = "нужна собранная libmpv (ANILOT_LIBMPV_TEST=1)"]
fn real_libmpv_renders_frames_into_memory() {
    if std::env::var("ANILOT_LIBMPV_TEST").is_err() {
        return;
    }
    let init = InitOptions {
        software_video: true,
        extra: vec![("ao".into(), "null".into()), ("hwdec".into(), "no".into())],
        ..Default::default()
    };
    let c = PlayerController::with_libmpv(PlayerSettings::default(), None, init)
        .expect("libmpv загружается, vo=libmpv и render context создаются");
    let video = c.video().expect("программный видеовыход");
    video.set_target_size(640, 360);
    c.open(PlayerSession::new("av://lavfi:testsrc=size=1280x720:rate=30:duration=20", "render")).unwrap();

    // До загрузки файла mpv рисует чёрный кадр (смена размера) — ждём кадр с настоящей картинкой.
    // testsrc — цветные полосы: однородным он быть не может.
    let started = Instant::now();
    let mut good: Option<VideoFrame> = None;
    wait_for("кадр с картинкой", 20, || {
        if let Some(f) = video.take_frame() {
            let first = [f.bgra[0], f.bgra[1], f.bgra[2]];
            if (f.width, f.height) == (640, 360) && f.bgra.chunks_exact(4).any(|p| p[..3] != first) {
                good = Some(f);
            }
        }
        good.is_some()
    });
    let f = good.unwrap();
    eprintln!("первый кадр с картинкой через {:?}", started.elapsed());
    assert_eq!(f.bgra.len(), 640 * 360 * 4);
    assert!(f.bgra.chunks_exact(4).all(|p| p[3] == 255), "альфа должна быть 255");

    // Идёт поток кадров (≥ 10 за 1 с при 30 к/с), а не единичный кадр.
    let n0 = video.frames_rendered();
    std::thread::sleep(Duration::from_secs(1));
    let n = video.frames_rendered() - n0;
    eprintln!("кадров за секунду: {n}");
    assert!(n >= 10, "слишком мало кадров: {n}");

    video.set_target_size(320, 180);
    wait_for("кадр нового размера", 10, || video.take_frame().is_some_and(|f| (f.width, f.height) == (320, 180)));

    c.pause().unwrap();
    wait_for("Paused", 10, || c.snapshot().state == PlaybackState::Paused);
    c.seek_to(10.0, SeekPrecision::Exact).unwrap();
    wait_for("кадр после перемотки на паузе", 10, || video.take_frame().is_some());

    let t = Instant::now();
    c.shutdown();
    assert!(t.elapsed() < Duration::from_secs(5), "shutdown завис");
}
