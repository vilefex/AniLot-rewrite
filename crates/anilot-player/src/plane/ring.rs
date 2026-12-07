//! Кольцо буферов видеоплоскости и «ограда показа»: когда буфер можно переписать.
//!
//! Проблема (macOS). Кадр кладётся в `IOSurface`, который читает Metal (`gpui::surface`). OpenGL и Metal делят
//! поверхность без неявной синхронизации. `glFinish` в конце записи гарантирует лишь одно: **запись OpenGL закончена**
//! до того, как кадр увидит Metal. Обратного он не гарантирует: пока Metal ещё читает буфер для показа (команды
//! уже отправлены, но GPU их не выполнил), следующий проход OpenGL не должен писать в этот же буфер — иначе на экране
//! разрыв кадра (половина старого, половина нового).
//!
//! Решение — **никогда не писать в буфер, чьё чтение Metal не подтверждено как завершённое**:
//!
//! * интерфейс (поток GPUI) при каждой отрисовке отмечает, какой буфер он отдал на показ ([`Fences::mark_shown`]);
//!   отметка получает сквозной номер показа;
//! * когда GPUI коммитит командный буфер Metal, хост снимает номер последнего показа ([`Fences::submitted`]) и вешает
//!   на `MTLCommandBuffer` completion handler, который по завершении выполнения команд на GPU вызывает
//!   [`Fences::complete_through`] (см. `macos/completion.rs`);
//! * буфер свободен, только если его не показывали или номер завершённых показов не меньше номера его последнего
//!   показа ([`Fences::is_free`]). Ни число кадров интерфейса (тики), ни время, ни `IOSurfaceIsInUse` подтверждением
//!   завершения чтения не считаются;
//! * последний опубликованный буфер не переписывается никогда (его могут показывать повторно);
//! * нет свободного буфера — кадр **пропускается** ([`Ring::acquire`] → `None`), а предыдущий остаётся на экране.
//!   Если подтверждения не приходят слишком долго при живом интерфейсе ([`STALL_TICKS`]), плоскость объявляется
//!   неработоспособной и хост переключается на вывод через память, а не перезаписывает буфер.
//!
//! Тики ([`Fences::tick`]) остаются только счётчиком кадров интерфейса: по ним определяется «застой» подтверждений.
//!
//! Модуль не зависит от платформы: логику проверяют тесты на любой ОС, macOS-код ([`super::macos`]) только вызывает её.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::thread::ThreadId;

/// Через сколько тиков интерфейса без единого подтверждения GPU (при том, что кадры пропускаются из-за занятых буферов)
/// плоскость считается неработоспособной: ~4 с при 60 Гц. Перезаписывать буфер вместо этого нельзя — хост уходит на
/// вывод через память.
pub const STALL_TICKS: u64 = 240;

/// Размер кольца: опубликованный + буферы, которые GPU ещё читает (до трёх drawable у `CAMetalLayer` и кадр в
/// подготовке) + один пишется + запас на частоту 120 Гц.
pub const RING_SLOTS: usize = 6;

struct FenceState {
    /// Номер поколения буферов: при смене размера кольцо создаётся заново, старые отметки недействительны.
    generation: u64,
    /// `shown[slot]` = номер последнего показа буфера (0 — буфер ещё не показывали).
    shown: Vec<u64>,
    /// Поток, который отмечает показ (поток интерфейса): только его командные буферы Metal несут чтение кадров.
    ui_thread: Option<ThreadId>,
}

/// Ограда показа. Общая для потока интерфейса (отмечает показ, считает тики), потока отрисовки (спрашивает) и
/// completion handler-ов Metal (подтверждают завершение).
pub struct Fences {
    /// Счётчик кадров интерфейса (тики).
    epoch: AtomicU64,
    /// Сквозной номер последнего показа.
    show_seq: AtomicU64,
    /// Все показы с номером не больше этого GPU уже закончил читать.
    completed_seq: AtomicU64,
    state: Mutex<FenceState>,
}

impl Default for Fences {
    fn default() -> Self {
        Fences {
            epoch: AtomicU64::new(0),
            show_seq: AtomicU64::new(0),
            completed_seq: AtomicU64::new(0),
            state: Mutex::new(FenceState { generation: 0, shown: Vec::new(), ui_thread: None }),
        }
    }
}

impl Fences {
    fn lock(&self) -> MutexGuard<'_, FenceState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Новое кольцо из `slots` буферов (смена размера, первый кадр). Возвращает номер поколения.
    pub fn reset(&self, slots: usize) -> u64 {
        let mut st = self.lock();
        st.generation += 1;
        st.shown = vec![0; slots];
        st.generation
    }

    /// Тик «кадр интерфейса завершён» (колбэк `on_next_frame`).
    pub fn tick(&self) -> u64 {
        self.epoch.fetch_add(1, Ordering::AcqRel) + 1
    }

    pub fn epoch(&self) -> u64 {
        self.epoch.load(Ordering::Acquire)
    }

    /// Интерфейс отдал буфер `slot` поколения `generation` на показ (вызывать до коммита команд Metal).
    /// Возвращает номер показа; `None` — отметка чужого поколения или несуществующий буфер.
    pub fn mark_shown(&self, generation: u64, slot: usize) -> Option<u64> {
        let mut st = self.lock();
        st.ui_thread = Some(std::thread::current().id());
        if st.generation != generation {
            return None;
        }
        let cell = st.shown.get_mut(slot)?;
        let seq = self.show_seq.fetch_add(1, Ordering::AcqRel) + 1;
        *cell = seq;
        Some(seq)
    }

    /// Номер последнего показа: снимается в момент коммита командного буфера Metal. Все показы с номером не больше
    /// этого уже записаны в команды, которые уйдут на GPU вместе с этим коммитом или раньше.
    pub fn submitted(&self) -> u64 {
        self.show_seq.load(Ordering::Acquire)
    }

    /// Есть показы, чьё завершение ещё не подтверждено.
    pub fn has_pending(&self) -> bool {
        self.submitted() > self.completed()
    }

    /// Вызывающий поток — тот, что отмечает показ (поток интерфейса).
    pub fn on_ui_thread(&self) -> bool {
        self.lock().ui_thread == Some(std::thread::current().id())
    }

    /// GPU закончил выполнение команд, записанных до снимка `seq` ([`Fences::submitted`]): completion handler
    /// `MTLCommandBuffer`. Подтверждения могут приходить не по порядку — номер только растёт.
    pub fn complete_through(&self, seq: u64) {
        self.completed_seq.fetch_max(seq, Ordering::AcqRel);
    }

    /// Номер последнего подтверждённого показа.
    pub fn completed(&self) -> u64 {
        self.completed_seq.load(Ordering::Acquire)
    }

    /// Можно ли писать в буфер: его не показывали или GPU подтвердил завершение чтения после последнего показа.
    pub fn is_free(&self, slot: usize) -> bool {
        let st = self.lock();
        match st.shown.get(slot) {
            None => false,
            Some(0) => true,
            Some(&seq) => self.completed() >= seq,
        }
    }

    pub fn generation(&self) -> u64 {
        self.lock().generation
    }
}

/// Выбор буфера для записи (живёт в потоке отрисовки).
pub struct Ring {
    slots: usize,
    next: usize,
    latest: Option<usize>,
}

impl Ring {
    pub fn new(slots: usize) -> Ring {
        Ring { slots, next: 0, latest: None }
    }

    /// Свободный буфер: не последний опубликованный и с подтверждённым завершением чтения. `None` — все заняты,
    /// кадр пропускается (буфер никогда не отдаётся «по таймауту»).
    pub fn acquire(&mut self, fences: &Fences) -> Option<usize> {
        for i in 0..self.slots {
            let slot = (self.next + i) % self.slots;
            if Some(slot) != self.latest && fences.is_free(slot) {
                return Some(slot);
            }
        }
        None
    }

    /// Буфер `slot` опубликован: он становится «последним» и не переписывается, пока не появится следующий.
    pub fn published(&mut self, slot: usize) {
        self.latest = Some(slot);
        self.next = (slot + 1) % self.slots;
    }

    /// Новое кольцо (после смены размера).
    pub fn reset(&mut self, slots: usize) {
        *self = Ring::new(slots);
    }

    pub fn latest(&self) -> Option<usize> {
        self.latest
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(n: usize) -> (Fences, Ring, u64) {
        let f = Fences::default();
        let g = f.reset(n);
        (f, Ring::new(n), g)
    }

    /// Модель Metal: каждый кадр интерфейса коммитит командный буфер; GPU подтверждает его не сразу, а через `lag` кадров.
    struct Gpu {
        lag: usize,
        queue: std::collections::VecDeque<u64>,
    }

    impl Gpu {
        fn new(lag: usize) -> Gpu {
            Gpu { lag, queue: Default::default() }
        }

        /// Один «кадр интерфейса»: показ последнего опубликованного буфера, коммит (снимок номера) и тик;
        /// затем GPU завершает самый старый кадр, если отстаёт не больше `lag`.
        fn ui_frame(&mut self, f: &Fences, r: &Ring, g: u64) {
            if let Some(l) = r.latest() {
                f.mark_shown(g, l);
            }
            self.queue.push_back(f.submitted());
            f.tick();
            while self.queue.len() > self.lag {
                let seq = self.queue.pop_front().unwrap();
                f.complete_through(seq);
            }
        }
    }

    #[test]
    fn fresh_slots_are_free_and_latest_is_never_reused() {
        let (f, mut r, _) = setup(3);
        let a = r.acquire(&f).unwrap();
        r.published(a);
        for _ in 0..10 {
            assert_ne!(r.acquire(&f), Some(a), "последний опубликованный буфер нельзя переписывать");
        }
    }

    #[test]
    fn a_shown_buffer_is_held_until_the_gpu_confirms_completion() {
        let (f, mut r, g) = setup(2);
        let a = r.acquire(&f).unwrap();
        r.published(a);
        let seq = f.mark_shown(g, a).unwrap(); // интерфейс отдал буфер Metal
        let b = r.acquire(&f).unwrap();
        r.published(b); // теперь `a` уже не последний, но Metal мог ещё его читать
        assert_ne!(b, a);
        let commit = f.submitted(); // GPUI закоммитил командный буфер
        assert_eq!(commit, seq);
        assert_eq!(r.acquire(&f), None, "оба буфера заняты: кадр пропускается, а не пишется поверх читаемого");
        for _ in 0..10_000 {
            f.tick();
        }
        assert_eq!(r.acquire(&f), None, "сколько бы кадров интерфейса ни прошло, без подтверждения GPU буфер не освобождается");
        f.complete_through(commit); // сработал completion handler
        assert_eq!(r.acquire(&f), Some(a));
    }

    #[test]
    fn completion_of_an_older_commit_does_not_release_a_newer_show() {
        let (f, mut r, g) = setup(3);
        let a = r.acquire(&f).unwrap();
        r.published(a);
        f.mark_shown(g, a);
        let first_commit = f.submitted();
        let b = r.acquire(&f).unwrap();
        r.published(b);
        f.mark_shown(g, a); // `a` показан повторно уже новым кадром
        f.mark_shown(g, b);
        f.complete_through(first_commit);
        assert!(!f.is_free(a), "повторный показ ещё не подтверждён");
        f.complete_through(f.submitted());
        assert!(f.is_free(a));
    }

    #[test]
    fn completions_out_of_order_never_move_the_watermark_back() {
        let f = Fences::default();
        f.reset(1);
        f.complete_through(7);
        f.complete_through(3);
        assert_eq!(f.completed(), 7);
    }

    #[test]
    fn there_is_no_timeout_release_for_stuck_buffers() {
        // Раньше буфер освобождался принудительно через MAX_HOLD_TICKS даже при занятой поверхности.
        let (f, mut r, g) = setup(2);
        let a = r.acquire(&f).unwrap();
        r.published(a);
        f.mark_shown(g, a);
        let b = r.acquire(&f).unwrap();
        r.published(b);
        for _ in 0..STALL_TICKS * 10 {
            f.tick();
            assert_eq!(r.acquire(&f), None);
        }
    }

    #[test]
    fn steady_state_with_a_lagging_gpu_never_blocks() {
        // GPU отстаёт на три кадра (три drawable): кольца RING_SLOTS хватает без пропусков.
        let (f, mut r, g) = setup(RING_SLOTS);
        let mut gpu = Gpu::new(3);
        for frame in 0..600 {
            let slot = r.acquire(&f).unwrap_or_else(|| panic!("кадр {frame} пропущен"));
            r.published(slot);
            gpu.ui_frame(&f, &r, g);
        }
    }

    #[test]
    fn writes_never_touch_a_buffer_the_gpu_may_still_read() {
        // Модель: буфер «читается» от показа до подтверждения. Запись в читаемый буфер — ошибка.
        let (f, mut r, g) = setup(RING_SLOTS);
        let mut gpu = Gpu::new(2);
        let mut shown_at: Vec<Option<u64>> = vec![None; RING_SLOTS];
        for _ in 0..1000 {
            if let Some(slot) = r.acquire(&f) {
                if let Some(seq) = shown_at[slot] {
                    assert!(f.completed() >= seq, "запись в буфер {slot}, который GPU ещё читает");
                }
                r.published(slot);
            }
            gpu.ui_frame(&f, &r, g);
            if let Some(l) = r.latest() {
                shown_at[l] = Some(f.submitted());
            }
        }
    }

    #[test]
    fn stalled_display_skips_frames_instead_of_overwriting() {
        // Интерфейс остановился (окно свёрнуто): подтверждений нет, буферы кончаются — рендер пропускает кадры.
        let (f, mut r, g) = setup(3);
        let mut published = 0;
        for _ in 0..20 {
            if let Some(s) = r.acquire(&f) {
                r.published(s);
                f.mark_shown(g, s);
                published += 1;
            }
        }
        assert!(published <= 3, "без подтверждений GPU переписывать показанные буферы нельзя ({published})");
    }

    #[test]
    fn stale_generation_marks_are_ignored() {
        let f = Fences::default();
        let old = f.reset(2);
        let new = f.reset(2);
        assert_ne!(old, new);
        assert_eq!(f.mark_shown(old, 0), None); // кадр от прежнего размера кольца
        assert!(f.is_free(0), "отметка чужого поколения не должна блокировать новый буфер");
        assert!(f.mark_shown(new, 1).is_some());
        assert!(!f.is_free(1));
    }

    #[test]
    fn out_of_range_slot_is_not_free() {
        let f = Fences::default();
        f.reset(2);
        assert!(!f.is_free(5));
    }

    #[test]
    fn ui_thread_is_the_one_that_marks_shown() {
        let f = std::sync::Arc::new(Fences::default());
        let g = f.reset(2);
        assert!(!f.on_ui_thread(), "показ ещё не отмечали");
        f.mark_shown(g, 0);
        assert!(f.on_ui_thread());
        let f2 = f.clone();
        assert!(!std::thread::spawn(move || f2.on_ui_thread()).join().unwrap(), "чужой поток не поток интерфейса");
    }

    #[test]
    fn pending_tracks_unconfirmed_shows() {
        let (f, _, g) = setup(2);
        assert!(!f.has_pending());
        f.mark_shown(g, 0);
        assert!(f.has_pending());
        f.complete_through(f.submitted());
        assert!(!f.has_pending());
    }
}
