//! Тесты жизненного цикла `PlayerHandle` на программном бэкенде `FakeMpv`.
//!
//! Что это НЕ проверяет: настоящие JNI/`GlobalRef`, `SurfaceView`, `CAMetalLayer`, libmpv и GPU. Эти тесты
//! доказывают порядок операций и владение (кто и когда освобождает поверхность); поведение на устройствах — по
//! ручному чек-листу в `docs/NATIVE_MOBILE.md`.

use super::*;
use anilot_player::fake::FakeMpv;
use std::sync::atomic::AtomicUsize;
use std::time::Instant;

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

/// Токен-«поверхность»: при освобождении записывает, каким был видеовыход в этот момент.
struct TestSurface {
    name: &'static str,
    log: Arc<Mutex<Vec<String>>>,
    fake: Arc<Mutex<Vec<Arc<FakeMpv>>>>,
}

impl Drop for TestSurface {
    fn drop(&mut self) {
        let last = self.fake.lock().unwrap().last().cloned();
        let vo = last.as_ref().and_then(|f| f.prop("current-vo"));
        let destroyed = last.as_ref().map(|f| f.is_closed()).unwrap_or(false);
        self.log.lock().unwrap().push(format!(
            "drop {} (current-vo={}){}",
            self.name,
            vo.unwrap_or_else(|| "-".into()),
            if destroyed { " [mpv destroyed]" } else { "" }
        ));
    }
}

struct Rig {
    h: Arc<PlayerHandle>,
    fakes: Arc<Mutex<Vec<Arc<FakeMpv>>>>,
    log: Arc<Mutex<Vec<String>>>,
    created: Arc<AtomicUsize>,
}

impl Rig {
    fn new(kind: SurfaceKind) -> Rig {
        Self::with(kind, |_| {})
    }

    fn with(kind: SurfaceKind, prepare: impl Fn(&FakeMpv) + Send + Sync + 'static) -> Rig {
        let fakes: Arc<Mutex<Vec<Arc<FakeMpv>>>> = Arc::default();
        let created = Arc::new(AtomicUsize::new(0));
        let (f2, c2) = (fakes.clone(), created.clone());
        let factory: Factory = Box::new(move |settings, store, init| {
            let fake = Arc::new(FakeMpv::new());
            prepare(&fake);
            f2.lock().unwrap().push(fake.clone());
            c2.fetch_add(1, Ordering::SeqCst);
            let init = InitOptions {
                platform: Some(anilot_player::Platform::Linux),
                ..init
            };
            PlayerController::new(fake, settings, store, init)
        });
        let h = PlayerHandle::create(Storage::memory(), PathBuf::from("shaders"), kind, factory);
        Rig {
            h,
            fakes,
            log: Arc::default(),
            created,
        }
    }

    fn surface(&self, name: &'static str) -> SurfaceToken {
        Box::new(TestSurface {
            name,
            log: self.log.clone(),
            fake: self.fakes.clone(),
        })
    }

    fn fake(&self) -> Arc<FakeMpv> {
        self.fakes
            .lock()
            .unwrap()
            .last()
            .cloned()
            .expect("mpv не создан")
    }

    fn log(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }
}

/// События mpv приходят только после выполнения `loadfile`: имитируем загрузку после того, как команда выполнена.
fn finish(rig: &Rig) {
    let f = rig.fake();
    wait_for("loadfile выполнен", || {
        f.commands().iter().any(|c| c[0] == "loadfile")
    });
    f.finish_loading(1400.0);
}

fn request(position: i64) -> PlayerSessionRequest {
    PlayerSessionRequest {
        url: "https://cdn.example/v.m3u8".into(),
        title: "t".into(),
        headers: vec![],
        start_secs: 0.0,
        subtitles: vec![],
        variants: vec![],
        quality: String::new(),
        opening: None,
        ending: None,
        recap: None,
        release_id: 1,
        source_id: 2,
        position,
        index: 0,
        count: 2,
        release_title: "r".into(),
        episode_name: "e".into(),
    }
}

fn snapshot(h: &PlayerHandle) -> serde_json::Value {
    serde_json::from_str(&h.snapshot().unwrap()).unwrap()
}

// ── PiP ──────────────────────────────────────────────────────────────────────────────

#[test]
fn pip_supported_set_before_controller_is_kept_and_applied() {
    let rig = Rig::new(SurfaceKind::AndroidSurface);
    rig.h.set_pip_supported(true);
    rig.h.set_pip_active(true);
    // До появления поверхности контроллера нет, но снимок уже знает о PiP.
    assert_eq!(snapshot(&rig.h)["pip"]["supported"], true);
    assert_eq!(snapshot(&rig.h)["pip"]["active"], true);
    assert_eq!(rig.created.load(Ordering::SeqCst), 0);

    rig.h.attach_surface(1, rig.surface("A")).unwrap();
    wait_for("pip in controller snapshot", || {
        let s = snapshot(&rig.h);
        s["pip"]["supported"] == true && s["pip"]["active"] == true
    });
    // Последующие изменения доходят до существующего контроллера.
    rig.h.set_pip_active(false);
    wait_for("pip inactive", || {
        snapshot(&rig.h)["pip"]["active"] == false
    });
    assert_eq!(snapshot(&rig.h)["pip"]["supported"], true);
}

#[test]
fn pip_state_survives_opening_a_session() {
    let rig = Rig::new(SurfaceKind::AndroidSurface);
    rig.h.set_pip_supported(true);
    rig.h.open(request(1)).unwrap();
    rig.h.attach_surface(1, rig.surface("A")).unwrap();
    wait_for("loadfile", || {
        rig.fake().commands().iter().any(|c| c[0] == "loadfile")
    });
    assert_eq!(snapshot(&rig.h)["pip"]["supported"], true);
}

// ── Android: attach / detach ─────────────────────────────────────────────────────────

#[test]
fn android_attach_enables_output_and_detach_releases_after_confirmation() {
    let rig = Rig::new(SurfaceKind::AndroidSurface);
    rig.h.attach_surface(0x1000, rig.surface("A")).unwrap();
    let f = rig.fake();
    assert_eq!(f.option("wid").as_deref(), Some("4096"));
    assert_eq!(
        f.option("vo").as_deref(),
        Some("null"),
        "mpv создаётся без видеовыхода"
    );
    assert_eq!(f.prop("vo").as_deref(), Some("gpu"));
    assert_eq!(f.prop("force-window").as_deref(), Some("yes"));
    assert!(rig.log().is_empty(), "поверхность жива, пока используется");

    assert!(rig.h.detach_surface());
    assert_eq!(
        rig.log(),
        vec!["drop A (current-vo=null)"],
        "поверхность освобождена только после vo=null"
    );
    // Повторный detach безопасен и ничего не освобождает дважды.
    assert!(rig.h.detach_surface());
    assert_eq!(rig.log().len(), 1);
}

#[test]
fn android_unconfirmed_detach_destroys_mpv_before_releasing_surface_and_restarts_the_session() {
    let rig = Rig::new(SurfaceKind::AndroidSurface);
    rig.h.set_vo_timeout(Duration::from_millis(150));
    rig.h.open(request(7)).unwrap();
    rig.h.attach_surface(1, rig.surface("A")).unwrap();
    finish(&rig);
    wait_for("playing", || snapshot(&rig.h)["state"] == "Playing");
    let old = rig.fake();
    old.set_prop("time-pos", "321");
    old.prop_event("time-pos", anilot_player::backend::PropValue::Double(321.0));
    wait_for("position", || {
        snapshot(&rig.h)["position"].as_f64() == Some(321.0)
    });

    old.hold_vo_release(true); // VO ещё не отпустил поверхность
    let started = Instant::now();
    assert!(
        rig.h.detach_surface(),
        "после возврата поверхность не используется"
    );
    assert!(
        started.elapsed() >= Duration::from_millis(150),
        "сначала ждали подтверждения, а не вернулись сразу"
    );
    assert!(
        old.is_closed(),
        "таймаут не считается подтверждением: mpv уничтожен"
    );
    assert_eq!(
        rig.log(),
        vec!["drop A (current-vo=gpu-next) [mpv destroyed]"],
        "поверхность освобождена ровно один раз и только после уничтожения mpv"
    );
    assert!(rig.h.play().is_err(), "старый контроллер снят");

    // Следующий attach создаёт новый mpv и продолжает серию с той же позиции.
    rig.h.attach_surface(2, rig.surface("B")).unwrap();
    assert_eq!(rig.created.load(Ordering::SeqCst), 2);
    let new = rig.fake();
    wait_for("loadfile на новом mpv", || {
        new.commands().iter().any(|c| c[0] == "loadfile")
    });
    let load = new
        .commands()
        .into_iter()
        .find(|c| c[0] == "loadfile")
        .unwrap();
    assert!(
        load.iter().any(|a| a == "start=321.000"),
        "позиция восстановлена: {load:?}"
    );
    assert_eq!(new.option("wid").as_deref(), Some("2"));
}

#[test]
fn rejected_vo_command_is_not_a_confirmation() {
    // Ошибка команды `vo=null` не может быть принята за «отпущено», даже если current-vo ещё не создан.
    let rig = Rig::new(SurfaceKind::AndroidSurface);
    rig.h.set_vo_timeout(Duration::from_millis(100));
    rig.h.attach_surface(1, rig.surface("A")).unwrap();
    let f = rig.fake();
    f.fail_property("vo");
    assert!(rig.h.detach_surface());
    assert!(
        f.is_closed(),
        "mpv отверг vo=null → аварийное уничтожение, а не молчаливое освобождение Surface"
    );
    assert_eq!(rig.log(), vec!["drop A (current-vo=gpu) [mpv destroyed]"]);
}

#[test]
fn unconfirmed_surface_is_released_only_after_mpv_is_destroyed_on_close() {
    let rig = Rig::new(SurfaceKind::AndroidSurface);
    rig.h.attach_surface(1, rig.surface("A")).unwrap();
    rig.h.shutdown();
    assert!(rig.fake().is_closed());
    assert_eq!(
        rig.log().len(),
        1,
        "после mpv_terminate_destroy поверхность освобождена ровно один раз"
    );
    assert!(rig.log()[0].ends_with("[mpv destroyed]"), "{:?}", rig.log());
}

#[test]
fn unreadable_current_vo_triggers_emergency_destroy_instead_of_release() {
    let rig = Rig::new(SurfaceKind::AndroidSurface);
    rig.h.set_vo_timeout(Duration::from_millis(100));
    rig.h.attach_surface(1, rig.surface("A")).unwrap();
    let f = rig.fake();
    f.fail_strict_read("current-vo");
    assert!(rig.h.detach_surface());
    assert!(f.is_closed(), "ошибка чтения current-vo — не подтверждение");
    assert!(rig.log()[0].ends_with("[mpv destroyed]"), "{:?}", rig.log());
}

#[test]
fn detach_clears_wid_so_mpv_keeps_no_dangling_surface_pointer() {
    let rig = Rig::new(SurfaceKind::AndroidSurface);
    rig.h.attach_surface(0x1000, rig.surface("A")).unwrap();
    assert!(rig.h.detach_surface());
    assert_eq!(rig.fake().option("wid").as_deref(), Some("0"));
}

#[test]
fn attach_after_surface_destroyed_is_refused_and_surface_is_not_used() {
    // surfaceCreated → (surfaceDestroyed до начала attach) → attach: гонка, которую раньше пропускал `detach_seq`.
    let rig = Rig::new(SurfaceKind::AndroidSurface);
    let seq = rig.h.surface_seq();
    assert!(rig.h.detach_surface());
    let r = rig.h.attach_surface_at(1, rig.surface("dead"), seq);
    assert!(r.is_err());
    assert_eq!(
        rig.created.load(Ordering::SeqCst),
        0,
        "mpv для мёртвой поверхности не создаётся"
    );
    assert_eq!(rig.log().len(), 1, "токен освобождён ровно один раз");
}

#[test]
fn reattach_with_new_surface_releases_old_one_first() {
    let rig = Rig::new(SurfaceKind::AndroidSurface);
    rig.h.attach_surface(1, rig.surface("old")).unwrap();
    rig.h.attach_surface(2, rig.surface("new")).unwrap(); // поворот: surfaceCreated без предшествующего detach
    assert_eq!(
        rig.log(),
        vec!["drop old (current-vo=null)"],
        "старая отпущена до подключения новой"
    );
    let f = rig.fake();
    assert_eq!(f.option("wid").as_deref(), Some("2"));
    assert_eq!(f.prop("vo").as_deref(), Some("gpu"));
    assert_eq!(
        rig.created.load(Ordering::SeqCst),
        1,
        "второй экземпляр mpv не создаётся"
    );
}

#[test]
fn reattach_while_old_surface_is_stuck_recreates_mpv_instead_of_using_both() {
    let rig = Rig::new(SurfaceKind::AndroidSurface);
    rig.h.set_vo_timeout(Duration::from_millis(150));
    rig.h.attach_surface(1, rig.surface("old")).unwrap();
    let old = rig.fake();
    old.hold_vo_release(true);
    rig.h.attach_surface(2, rig.surface("new")).unwrap();
    assert!(
        old.is_closed(),
        "старая поверхность не отпущена → старый mpv уничтожен"
    );
    assert_eq!(rig.created.load(Ordering::SeqCst), 2);
    assert_eq!(rig.log(), vec!["drop old (current-vo=gpu) [mpv destroyed]"]);
    assert_eq!(rig.fake().option("wid").as_deref(), Some("2"));
}

#[test]
fn failed_first_attach_rolls_back_without_leaks() {
    let rig = Rig::with(SurfaceKind::AndroidSurface, |f| {
        f.fail_property("force-window")
    });
    let r = rig.h.attach_surface(1, rig.surface("A"));
    assert!(r.is_err());
    assert!(rig.fake().is_closed(), "частично созданный mpv уничтожен");
    assert_eq!(
        rig.log().len(),
        1,
        "поверхность освобождена ровно один раз, после уничтожения mpv"
    );
    assert!(rig.h.surface_error().is_some());
    assert!(rig.h.play().is_err(), "контроллер не опубликован");
    assert!(rig.h.surface.lock().unwrap().attached.is_none());
}

#[test]
fn failed_reattach_releases_surface_after_confirmation() {
    let rig = Rig::new(SurfaceKind::AndroidSurface);
    rig.h.attach_surface(1, rig.surface("A")).unwrap();
    assert!(rig.h.detach_surface());
    rig.fake().fail_property("force-window"); // сбой на последнем шаге повторного подключения
    let r = rig.h.attach_surface(2, rig.surface("B"));
    assert!(r.is_err());
    wait_for("drop B", || {
        rig.log().iter().any(|l| l.starts_with("drop B"))
    });
    assert_eq!(
        rig.log().iter().filter(|l| l.starts_with("drop B")).count(),
        1
    );
    assert!(
        rig.log().iter().any(|l| l == "drop B (current-vo=null)"),
        "VO отпущен до освобождения: {:?}",
        rig.log()
    );
    assert!(rig.h.surface.lock().unwrap().attached.is_none());
}

#[test]
fn resize_before_and_after_attach_reaches_engine() {
    let rig = Rig::new(SurfaceKind::AndroidSurface);
    rig.h.surface_resized(800, 450); // surfaceChanged пришёл раньше, чем mpv создан
    rig.h.attach_surface(1, rig.surface("A")).unwrap();
    assert_eq!(
        rig.fake().prop("android-surface-size").as_deref(),
        Some("800x450")
    );
    rig.h.surface_resized(1920, 1080);
    assert_eq!(
        rig.fake().prop("android-surface-size").as_deref(),
        Some("1920x1080")
    );
    // После detach и нового attach последний известный размер применяется снова.
    assert!(rig.h.detach_surface());
    rig.h.attach_surface(2, rig.surface("B")).unwrap();
    assert_eq!(
        rig.fake().prop("android-surface-size").as_deref(),
        Some("1920x1080")
    );
}

#[test]
fn pending_session_starts_after_surface_is_attached() {
    let rig = Rig::new(SurfaceKind::AndroidSurface);
    rig.h.open(request(1)).unwrap();
    rig.h.open(request(2)).unwrap(); // последняя заменяет предыдущую
    assert_eq!(rig.created.load(Ordering::SeqCst), 0);
    rig.h.attach_surface(1, rig.surface("A")).unwrap();
    wait_for("loadfile", || {
        rig.fake().commands().iter().any(|c| c[0] == "loadfile")
    });
    wait_for("episode", || snapshot(&rig.h)["episode"]["position"] == 2);
    assert_eq!(
        rig.fake()
            .commands()
            .iter()
            .filter(|c| c[0] == "loadfile")
            .count(),
        1
    );
}

// ── Закрытие ─────────────────────────────────────────────────────────────────────────

#[test]
fn close_is_idempotent_and_refuses_later_calls() {
    let rig = Rig::new(SurfaceKind::AndroidSurface);
    let id = rig.h.id();
    rig.h.attach_surface(1, rig.surface("A")).unwrap();
    rig.h.shutdown();
    rig.h.shutdown();
    assert!(rig.fake().is_closed());
    assert_eq!(rig.log().len(), 1);
    assert!(lookup(id).is_none(), "запись удалена из реестра");
    assert!(
        rig.h.attach_surface(2, rig.surface("B")).is_err(),
        "после close attach отклоняется"
    );
    assert_eq!(
        rig.log().iter().filter(|l| l.starts_with("drop B")).count(),
        1,
        "отклонённая поверхность не утекает"
    );
    assert!(rig.h.open(request(1)).is_err());
    assert!(rig.h.play().is_err());
    assert!(rig.h.detach_surface(), "detach после close безопасен");
    assert_eq!(rig.created.load(Ordering::SeqCst), 1);
}

#[test]
fn close_during_slow_attach_waits_and_leaves_nothing_behind() {
    // Создание mpv (dlopen + initialize) медленное: close() приходит, пока attach ещё выполняется.
    let rig = Rig::with(SurfaceKind::AndroidSurface, |_| {
        std::thread::sleep(Duration::from_millis(300))
    });
    let h = rig.h.clone();
    let token = rig.surface("A");
    let attach = std::thread::spawn(move || h.attach_surface(1, token));
    wait_for("attach started", || rig.h.surface.try_lock().is_err());
    let started = Instant::now();
    rig.h.shutdown(); // ждёт завершения attach (блокировка жизненного цикла), затем уничтожает mpv
    let attach_result = attach.join().unwrap();
    assert!(
        attach_result.is_err(),
        "attach, пережитый close(), не публикует контроллер"
    );
    assert!(started.elapsed() >= Duration::from_millis(100));
    assert!(
        rig.fake().is_closed(),
        "экземпляр mpv, созданный во время close, уничтожен"
    );
    assert_eq!(rig.log().len(), 1);
    assert!(rig.h.controller().is_none());
}

#[test]
fn detach_during_slow_attach_aborts_attach_and_surface_is_not_used() {
    let rig = Rig::with(SurfaceKind::AndroidSurface, |_| {
        std::thread::sleep(Duration::from_millis(300))
    });
    let h = rig.h.clone();
    let token = rig.surface("A");
    let attach = std::thread::spawn(move || h.attach_surface(1, token));
    wait_for("attach started", || rig.h.surface.try_lock().is_err());
    assert!(rig.h.detach_surface()); // surfaceDestroyed пришёл во время создания mpv
    assert!(attach.join().unwrap().is_err());
    assert!(
        rig.fake().prop("vo").is_none(),
        "видеовыход на уничтоженной поверхности не включался"
    );
    assert_eq!(rig.log().len(), 1);
}

#[test]
fn drop_without_close_destroys_mpv_and_unregisters() {
    let rig = Rig::new(SurfaceKind::AndroidSurface);
    let id = rig.h.id();
    rig.h.attach_surface(1, rig.surface("A")).unwrap();
    let fake = rig.fake();
    let Rig { h, log, .. } = rig;
    drop(h);
    assert!(fake.is_closed());
    assert_eq!(log.lock().unwrap().len(), 1);
    assert!(lookup(id).is_none());
}

#[test]
fn reopening_player_creates_independent_instance() {
    let first = Rig::new(SurfaceKind::AndroidSurface);
    first.h.attach_surface(1, first.surface("A")).unwrap();
    first.h.shutdown();
    let second = Rig::new(SurfaceKind::AndroidSurface);
    second.h.attach_surface(1, second.surface("B")).unwrap();
    assert!(first.fake().is_closed());
    assert!(!second.fake().is_closed());
    assert_ne!(first.h.id(), second.h.id());
    assert!(lookup(first.h.id()).is_none() && lookup(second.h.id()).is_some());
}

// ── iOS (CAMetalLayer) ───────────────────────────────────────────────────────────────

#[test]
fn ios_layer_is_passed_at_init_and_background_foreground_restores_video() {
    let rig = Rig::new(SurfaceKind::MetalLayer);
    rig.h.open(request(1)).unwrap();
    rig.h.attach_surface(0xBEEF, rig.surface("layer")).unwrap();
    let f = rig.fake();
    assert_eq!(
        f.option("wid").as_deref(),
        Some("48879"),
        "слой передан до initialize"
    );
    finish(&rig);
    wait_for("playing", || snapshot(&rig.h)["state"] == "Playing");

    // Фон: видеовыход отключён и подтверждён; звук (pause не менялся) продолжается.
    assert!(rig.h.detach_surface());
    assert!(f.prop("current-vo").is_none());
    assert_ne!(f.prop("pause").as_deref(), Some("yes"));
    // Повторный detach (повтор scenePhase) безопасен.
    assert!(rig.h.detach_surface());

    // Возврат: тот же слой → vid=auto без смены wid и без паузы/старта.
    rig.h.attach_surface(0xBEEF, rig.surface("layer")).unwrap();
    assert_eq!(f.prop("vid").as_deref(), Some("auto"));
    assert_eq!(f.prop("current-vo").as_deref(), Some("gpu-next"));
    assert_eq!(f.option("wid").as_deref(), Some("48879"));
    assert_eq!(
        rig.created.load(Ordering::SeqCst),
        1,
        "второй mpv не создаётся"
    );
    assert_eq!(
        f.commands().iter().filter(|c| c[0] == "loadfile").count(),
        1,
        "серия не перезапускается"
    );
}

#[test]
fn ios_recreated_view_passes_the_new_layer() {
    let rig = Rig::new(SurfaceKind::MetalLayer);
    rig.h.attach_surface(0x100, rig.surface("layer1")).unwrap();
    assert!(rig.h.detach_surface());
    rig.h.attach_surface(0x200, rig.surface("layer2")).unwrap();
    assert_eq!(
        rig.fake().option("wid").as_deref(),
        Some("512"),
        "mpv получил новый слой, а не устаревший указатель"
    );
}

#[test]
fn ios_unconfirmed_detach_destroys_mpv_so_the_layer_can_be_released() {
    let rig = Rig::new(SurfaceKind::MetalLayer);
    rig.h.set_vo_timeout(Duration::from_millis(150));
    rig.h.open(request(1)).unwrap();
    rig.h.attach_surface(0x100, rig.surface("layer")).unwrap();
    finish(&rig);
    wait_for("playing", || snapshot(&rig.h)["state"] == "Playing");
    rig.fake().hold_vo_release(true);
    assert!(
        rig.h.detach_surface(),
        "true → mpv больше не использует слой (уничтожен), Swift может освободить CAMetalLayer"
    );
    assert!(rig.fake().is_closed());

    // Возврат из фона: новый mpv получает слой при инициализации и продолжает серию.
    rig.h.attach_surface(0x200, rig.surface("layer2")).unwrap();
    assert_eq!(rig.created.load(Ordering::SeqCst), 2);
    assert_eq!(rig.fake().option("wid").as_deref(), Some("512"));
    let new = rig.fake();
    wait_for("loadfile", || {
        new.commands().iter().any(|c| c[0] == "loadfile")
    });
}

#[test]
fn ios_reconfigure_keeps_layer_attached_and_restores_video_track() {
    let rig = Rig::new(SurfaceKind::MetalLayer);
    rig.h.open(request(1)).unwrap();
    rig.h.attach_surface(0x100, rig.surface("layer")).unwrap();
    finish(&rig);
    wait_for("playing", || snapshot(&rig.h)["state"] == "Playing");
    let mpv = rig.fake();
    mpv.set_prop("vid", "2");
    assert!(rig.h.reconfigure_surface(), "видеодорожка включена обратно");
    // Слой не отпускался и mpv не пересоздавался (раньше поворот шёл через detach → таймаут → уничтожение mpv → чёрный экран).
    assert!(!mpv.is_closed());
    assert_eq!(rig.created.load(Ordering::SeqCst), 1);
    assert_eq!(mpv.prop("vid").as_deref(), Some("2"), "ручной выбор дорожки не сбрасывается");
    // Без подключённого слоя переподключать нечего.
    assert!(rig.h.detach_surface());
    assert!(!rig.h.reconfigure_surface());
}

#[test]
fn android_reconfigure_is_a_noop() {
    let rig = Rig::new(SurfaceKind::AndroidSurface);
    rig.h.open(request(1)).unwrap();
    rig.h.attach_surface(1, rig.surface("surface")).unwrap();
    assert!(!rig.h.reconfigure_surface());
}

#[test]
fn ios_reattach_keeps_user_pause() {
    let rig = Rig::new(SurfaceKind::MetalLayer);
    rig.h.open(request(1)).unwrap();
    rig.h.attach_surface(0x100, rig.surface("layer")).unwrap();
    finish(&rig);
    wait_for("playing", || snapshot(&rig.h)["state"] == "Playing");
    rig.h.pause().unwrap();
    wait_for("paused", || snapshot(&rig.h)["state"] == "Paused");
    assert!(rig.h.detach_surface());
    rig.h.attach_surface(0x100, rig.surface("layer")).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(
        rig.fake().prop("pause").as_deref(),
        Some("yes"),
        "пауза пользователя не снимается при возврате из фона"
    );
    assert_eq!(snapshot(&rig.h)["state"], "Paused");
}

// ── Реестр / события ─────────────────────────────────────────────────────────────────

#[test]
fn watched_event_json_contains_episode_identity() {
    let rig = Rig::new(SurfaceKind::AndroidSurface);
    rig.h.open(request(7)).unwrap();
    rig.h.attach_surface(1, rig.surface("A")).unwrap();
    let f = rig.fake();
    finish(&rig);
    wait_for("playing", || snapshot(&rig.h)["state"] == "Playing");
    f.prop_event(
        "time-pos",
        anilot_player::backend::PropValue::Double(1300.0),
    );
    let mut found = None;
    wait_for("watched json", || {
        let events: Vec<serde_json::Value> =
            serde_json::from_str(&rig.h.poll_events().unwrap()).unwrap();
        found = events
            .into_iter()
            .find(|e| e["type"] == "watched")
            .or(found.take());
        found.is_some()
    });
    let e = found.unwrap();
    assert_eq!(
        e["episode"]["position"], 7,
        "событие несёт серию, для которой возникло"
    );
    assert_eq!(e["episode"]["release_id"], 1);
    assert_eq!(e["episode"]["source_id"], 2);
    assert!(
        e["position"].as_f64().unwrap() >= 1300.0,
        "position — секунды воспроизведения, не номер серии"
    );
}

#[test]
fn android_tls_options_use_ca_file_only_when_it_exists() {
    assert!(android_tls_options(None).is_empty());
    assert!(android_tls_options(Some(String::new())).is_empty());
    assert!(android_tls_options(Some("/definitely/not/here/cacert.pem".into())).is_empty());

    let file = std::env::temp_dir().join(format!("anilot-ca-{}.pem", std::process::id()));
    std::fs::write(&file, "-----BEGIN CERTIFICATE-----\n-----END CERTIFICATE-----\n").unwrap();
    let path = file.to_string_lossy().into_owned();
    let opts = android_tls_options(Some(path.clone()));
    let _ = std::fs::remove_file(&file);
    assert!(opts.contains(&("tls-verify".to_string(), "yes".to_string())));
    assert!(opts.contains(&("tls-ca-file".to_string(), path)));
}
