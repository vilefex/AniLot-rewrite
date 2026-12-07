//! Пейсинг видеокадров от кадров самого интерфейса («после отрисовки»), а не от таймера.
//!
//! Если рисовать видео по таймеру (`sleep(16 ms)`) или по сигналу libmpv, момент показа кадра не связан с
//! вертикальной синхронизацией окна: часть кадров показывается дважды, часть пропадает, а оценка частоты
//! дисплея в mpv (`display-resample`, интерполяция) уплывает. Здесь ритм задаёт хост: интерфейс сообщает
//! [`Pacer::host_tick`] **сразу после того, как закончил рисовать свой кадр**, а поток видео отвечает на каждый
//! такой тик ровно одним проходом «узнать, есть ли новый кадр → нарисовать → `report_swap`».
//!
//! Из интервалов между тиками считается **частота дисплея** ([`Pacer::display_fps`]): её отдают mpv в
//! `display-fps-override`, потому что при отрисовке через render API mpv не видит собственной цепочки показа.
//! Значение устойчиво: медиана последних интервалов, выбросы (потерянные кадры, паузы) отбрасываются, а новое
//! значение публикуется только если отличается от предыдущего больше чем на 1.5 %.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaceMode {
    /// Ритм задают тики хоста (`host_tick`); сигналы libmpv лишь помечают «есть что показывать».
    Host,
    /// Ритм задаёт сигнал libmpv (поверхность с собственной цепочкой показа, например Wayland-подповерхность).
    Free,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    /// Можно делать проход рендера.
    Go,
    /// Ничего не произошло за время ожидания (нужно, чтобы поток мог проверить флаг остановки и размер).
    Idle,
    Closed,
}

const WINDOW: usize = 24;
/// Допустимые интервалы между тиками: 240 Гц … 20 Гц. Всё вне диапазона — пауза или потерянный кадр.
const MIN_INTERVAL: f64 = 1.0 / 240.0;
const MAX_INTERVAL: f64 = 1.0 / 20.0;
const HYSTERESIS: f64 = 0.015;
const MIN_SAMPLES: usize = 8;

#[derive(Default)]
struct State {
    ticks: u32,
    mpv_update: bool,
    closed: bool,
    last_tick: Option<Instant>,
    intervals: VecDeque<f64>,
    published_fps: Option<f64>,
    fps_changed: bool,
    /// Сколько тиков хоста прошло без нового кадра, и сколько кадров доставлено (статистика для окна «Информация»).
    idle_ticks: u64,
    rendered: u64,
}

pub struct Pacer {
    mode: PaceMode,
    st: Mutex<State>,
    cv: Condvar,
}

fn median(v: &VecDeque<f64>) -> f64 {
    let mut s: Vec<f64> = v.iter().copied().collect();
    s.sort_by(|a, b| a.total_cmp(b));
    s[s.len() / 2]
}

/// Ближайшая «настоящая» частота дисплея: 24, 25, 30, 48, 50, 60, 72, 75, 90, 100, 120, 144, 165, 240.
/// Измеренное значение прилипает к ней, если отличается меньше чем на 0.8 %, — дрожание таймера не превращается в «59.83».
/// Дробные частоты (59.94, 119.88) от целых по замерам не отличить, а у дисплеев целые значения встречаются на порядок чаще.
pub fn snap_refresh(fps: f64) -> f64 {
    const KNOWN: [f64; 14] = [24.0, 25.0, 30.0, 48.0, 50.0, 60.0, 72.0, 75.0, 90.0, 100.0, 120.0, 144.0, 165.0, 240.0];
    KNOWN
        .iter()
        .copied()
        .min_by(|a, b| (a - fps).abs().total_cmp(&(b - fps).abs()))
        .filter(|k| (k - fps).abs() / k < 0.008)
        .unwrap_or((fps * 100.0).round() / 100.0)
}

impl Pacer {
    pub fn new(mode: PaceMode) -> Arc<Pacer> {
        Arc::new(Pacer { mode, st: Mutex::new(State::default()), cv: Condvar::new() })
    }

    pub fn mode(&self) -> PaceMode {
        self.mode
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Из потоков libmpv: появился новый кадр. Ни при каких условиях не обращается к mpv.
    pub fn mpv_wake(&self) {
        self.lock().mpv_update = true;
        if self.mode == PaceMode::Free {
            self.cv.notify_one();
        }
    }

    /// Из потока интерфейса, **после** отрисовки его кадра. `now` передаётся явно, чтобы логику можно было проверить.
    pub fn host_tick(&self, now: Instant) {
        let mut s = self.lock();
        if let Some(prev) = s.last_tick.replace(now) {
            let dt = now.duration_since(prev).as_secs_f64();
            if (MIN_INTERVAL..=MAX_INTERVAL).contains(&dt) {
                if s.intervals.len() == WINDOW {
                    s.intervals.pop_front();
                }
                s.intervals.push_back(dt);
                if s.intervals.len() >= MIN_SAMPLES {
                    let fps = snap_refresh(1.0 / median(&s.intervals));
                    let changed = match s.published_fps {
                        None => true,
                        Some(old) => (fps - old).abs() / old > HYSTERESIS,
                    };
                    if changed {
                        s.published_fps = Some(fps);
                        s.fps_changed = true;
                    }
                }
            }
        }
        s.ticks = (s.ticks + 1).min(2); // два пропущенных тика не копятся в очередь догоняющих проходов
        drop(s);
        self.cv.notify_one();
    }

    /// Блокирует поток видео до следующего хода (тик хоста в [`PaceMode::Host`], сигнал libmpv в [`PaceMode::Free`]).
    pub fn wait_turn(&self, timeout: Duration) -> Turn {
        let mut s = self.lock();
        let deadline = Instant::now() + timeout;
        loop {
            if s.closed {
                return Turn::Closed;
            }
            match self.mode {
                PaceMode::Host if s.ticks > 0 => {
                    s.ticks = 0;
                    return Turn::Go;
                }
                PaceMode::Free if s.mpv_update => return Turn::Go,
                _ => {}
            }
            let Some(left) = deadline.checked_duration_since(Instant::now()) else { return Turn::Idle };
            s = self.cv.wait_timeout(s, left).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    /// Потоку видео: после `mpv_render_context_update` сообщает, нужно ли рисовать. Сбрасывает признак.
    pub fn take_update(&self) -> bool {
        std::mem::take(&mut self.lock().mpv_update)
    }

    /// Есть ли от libmpv непрочитанный сигнал «новый кадр» (не сбрасывает его).
    pub fn has_update(&self) -> bool {
        self.lock().mpv_update
    }

    /// Новая частота дисплея, если она изменилась с прошлого вызова.
    pub fn take_display_fps(&self) -> Option<f64> {
        let mut s = self.lock();
        if std::mem::take(&mut s.fps_changed) {
            s.published_fps
        } else {
            None
        }
    }

    pub fn display_fps(&self) -> Option<f64> {
        self.lock().published_fps
    }

    pub fn note_rendered(&self, drew: bool) {
        let mut s = self.lock();
        if drew {
            s.rendered += 1;
        } else {
            s.idle_ticks += 1;
        }
    }

    /// (нарисовано кадров, тиков хоста без нового кадра)
    pub fn stats(&self) -> (u64, u64) {
        let s = self.lock();
        (s.rendered, s.idle_ticks)
    }

    pub fn close(&self) {
        self.lock().closed = true;
        self.cv.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(p: &Pacer, start: Instant, n: usize, dt: f64) -> Instant {
        let mut t = start;
        for _ in 0..n {
            t += Duration::from_secs_f64(dt);
            p.host_tick(t);
        }
        t
    }

    #[test]
    fn snap_keeps_real_refresh_rates() {
        assert_eq!(snap_refresh(59.83), 60.0);
        assert_eq!(snap_refresh(59.94), 60.0);
        assert_eq!(snap_refresh(143.4), 144.0);
        assert_eq!(snap_refresh(23.98), 24.0);
        // Нестандартная частота остаётся измеренной.
        assert_eq!(snap_refresh(85.0), 85.0);
    }

    #[test]
    fn display_rate_is_measured_from_host_ticks() {
        let p = Pacer::new(PaceMode::Host);
        assert_eq!(p.display_fps(), None);
        feed(&p, Instant::now(), 20, 1.0 / 144.0);
        assert_eq!(p.take_display_fps(), Some(144.0));
        assert_eq!(p.take_display_fps(), None, "изменение сообщается один раз");
    }

    #[test]
    fn jitter_and_dropped_frames_do_not_move_the_estimate() {
        let p = Pacer::new(PaceMode::Host);
        let mut t = feed(&p, Instant::now(), 30, 1.0 / 60.0);
        assert_eq!(p.take_display_fps(), Some(60.0));
        // Один потерянный кадр (33 мс) и пауза в секунду — вне окна, в выборку не попадают.
        t += Duration::from_millis(33);
        p.host_tick(t);
        t += Duration::from_millis(1000);
        p.host_tick(t);
        feed(&p, t, 10, 1.0 / 60.0);
        assert_eq!(p.take_display_fps(), None);
        assert_eq!(p.display_fps(), Some(60.0));
    }

    #[test]
    fn switching_monitor_refresh_is_picked_up() {
        let p = Pacer::new(PaceMode::Host);
        let t = feed(&p, Instant::now(), 30, 1.0 / 60.0);
        let _ = p.take_display_fps();
        feed(&p, t, 40, 1.0 / 120.0);
        assert_eq!(p.take_display_fps(), Some(120.0));
    }

    #[test]
    fn host_mode_turns_follow_ticks_not_mpv() {
        let p = Pacer::new(PaceMode::Host);
        p.mpv_wake();
        assert_eq!(p.wait_turn(Duration::from_millis(5)), Turn::Idle, "сигнал libmpv сам по себе не даёт хода");
        p.host_tick(Instant::now());
        assert_eq!(p.wait_turn(Duration::from_millis(5)), Turn::Go);
        assert!(p.take_update());
        assert!(!p.take_update());
        // Несколько тиков подряд не копятся.
        let now = Instant::now();
        for i in 0..5 {
            p.host_tick(now + Duration::from_millis(i));
        }
        assert_eq!(p.wait_turn(Duration::from_millis(5)), Turn::Go);
        assert_eq!(p.wait_turn(Duration::from_millis(5)), Turn::Idle);
    }

    #[test]
    fn free_mode_turns_follow_mpv() {
        let p = Pacer::new(PaceMode::Free);
        assert_eq!(p.wait_turn(Duration::from_millis(5)), Turn::Idle);
        p.mpv_wake();
        assert_eq!(p.wait_turn(Duration::from_millis(5)), Turn::Go);
    }

    #[test]
    fn close_wakes_the_waiter() {
        let p = Pacer::new(PaceMode::Host);
        let q = p.clone();
        let h = std::thread::spawn(move || q.wait_turn(Duration::from_secs(5)));
        std::thread::sleep(Duration::from_millis(20));
        p.close();
        assert_eq!(h.join().unwrap(), Turn::Closed);
    }
}
