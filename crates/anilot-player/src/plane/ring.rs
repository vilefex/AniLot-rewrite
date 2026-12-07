//! Кольцо буферов видеоплоскости и «ограда» показа: когда буфер можно переписать.
//!
//! Проблема (macOS). Кадр кладётся в `IOSurface`, который читает Metal (`gpui::surface`). OpenGL и Metal делят
//! поверхность без неявной синхронизации. `glFinish` в конце записи гарантирует лишь одно: **запись OpenGL закончена**
//! до того, как кадр увидит Metal. Обратного он не гарантирует: пока Metal ещё читает буфер для показа (команды
//! уже отправлены, но GPU их не выполнил), следующий проход OpenGL не должен писать в этот же буфер — иначе на экране
//! разрыв кадра (половина старого, половина нового).
//!
//! Решение — **никогда не писать в буфер, чьё чтение Metal не завершено**:
//!
//! * интерфейс (поток GPUI) при каждой отрисовке отмечает, какой буфер он отдал на показ ([`Fences::mark_shown`]);
//! * каждый кадр GPUI завершается колбэком «после отрисовки» — это тик ([`Fences::tick`]);
//! * чтение буфера считается законченным, когда прошло [`HOLD_TICKS`] тиков: у `CAMetalLayer` не больше трёх
//!   drawable одновременно ([`IN_FLIGHT_FRAMES`]), поэтому к моменту, когда GPUI получил drawable для кадра `k + 3`,
//!   GPU уже закончил кадр `k` (и его чтение буфера);
//! * последний опубликованный буфер не переписывается никогда (его могут показывать повторно);
//! * нет свободного буфера — кадр **пропускается** ([`Ring::acquire`] → `None`), а предыдущий остаётся на экране.
//!
//! Модуль не зависит от платформы: логику проверяют тесты на любой ОС, macOS-код ([`super::macos`]) только вызывает её.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

/// Сколько кадров GPUI одновременно может быть «в полёте» у Metal (максимум drawable у `CAMetalLayer`).
pub const IN_FLIGHT_FRAMES: u64 = 3;

/// Через сколько тиков после показа буфер можно переписывать: `IN_FLIGHT_FRAMES` кадров плюс кадр, в котором он
/// был показан (тик этого кадра приходит уже после того, как он отправлен GPU).
pub const HOLD_TICKS: u64 = IN_FLIGHT_FRAMES + 1;

/// Размер кольца: опубликованный + буферы под защитой (`HOLD_TICKS`) + один пишется + запас на частоту 120 Гц.
pub const RING_SLOTS: usize = 6;

struct FenceState {
    /// Номер поколения буферов: при смене размера кольцо создаётся заново, старые отметки недействительны.
    generation: u64,
    /// `shown[slot]` = значение эпохи в момент последнего показа + 1 (0 — буфер ещё не показывали).
    shown: Vec<u64>,
}

/// Ограда показа. Общая для потока интерфейса (отмечает показ, считает тики) и потока отрисовки (спрашивает).
pub struct Fences {
    epoch: AtomicU64,
    state: Mutex<FenceState>,
}

impl Default for Fences {
    fn default() -> Self {
        Fences { epoch: AtomicU64::new(0), state: Mutex::new(FenceState { generation: 0, shown: Vec::new() }) }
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

    /// Интерфейс отдал буфер `slot` поколения `generation` на показ (вызывать до публикации чтения Metal).
    pub fn mark_shown(&self, generation: u64, slot: usize) {
        let mut st = self.lock();
        if st.generation == generation {
            if let Some(s) = st.shown.get_mut(slot) {
                *s = self.epoch() + 1;
            }
        }
    }

    /// Можно ли писать в буфер: его не показывали или после последнего показа прошло [`HOLD_TICKS`] тиков.
    pub fn is_free(&self, slot: usize) -> bool {
        let st = self.lock();
        match st.shown.get(slot) {
            None => false,
            Some(0) => true,
            Some(&mark) => self.epoch() + 1 >= mark + HOLD_TICKS,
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

    /// Свободный буфер: не последний опубликованный и с законченным чтением. `None` — все заняты, кадр пропускается.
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

    /// Один «кадр интерфейса»: показ последнего опубликованного буфера, затем тик.
    fn ui_frame(f: &Fences, r: &Ring, g: u64) {
        if let Some(l) = r.latest() {
            f.mark_shown(g, l);
        }
        f.tick();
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
    fn a_shown_buffer_is_held_until_metal_is_done() {
        let (f, mut r, g) = setup(2);
        let a = r.acquire(&f).unwrap();
        r.published(a);
        f.mark_shown(g, a); // интерфейс отдал буфер Metal
        let b = r.acquire(&f).unwrap();
        r.published(b); // теперь `a` уже не последний, но Metal мог ещё его читать
        assert_ne!(b, a);
        assert_eq!(r.acquire(&f), None, "оба буфера заняты: кадр пропускается, а не пишется поверх читаемого");
        for _ in 0..HOLD_TICKS - 1 {
            f.tick();
            assert_eq!(r.acquire(&f), None, "до окончания защиты буфер недоступен");
        }
        f.tick();
        assert_eq!(r.acquire(&f), Some(a));
    }

    #[test]
    fn steady_state_at_display_rate_never_blocks() {
        // Каждый тик интерфейса — новый кадр и показ последнего: кольца RING_SLOTS хватает без пропусков.
        let (f, mut r, g) = setup(RING_SLOTS);
        for frame in 0..600 {
            let slot = r.acquire(&f).unwrap_or_else(|| panic!("кадр {frame} пропущен"));
            r.published(slot);
            ui_frame(&f, &r, g);
        }
    }

    #[test]
    fn writes_never_touch_a_buffer_still_in_flight() {
        // Моделируем Metal: буфер «читается» от показа до HOLD_TICKS тиков. Запись в читаемый буфер — ошибка.
        let (f, mut r, g) = setup(RING_SLOTS);
        let mut reading: Vec<(usize, u64)> = Vec::new(); // (слот, эпоха показа)
        for _ in 0..1000 {
            if let Some(slot) = r.acquire(&f) {
                let now = f.epoch();
                assert!(
                    !reading.iter().any(|&(s, shown)| s == slot && now < shown + HOLD_TICKS - 1),
                    "запись в буфер {slot}, который Metal ещё читает"
                );
                r.published(slot);
            }
            ui_frame(&f, &r, g);
            if let Some(l) = r.latest() {
                reading.push((l, f.epoch() - 1));
            }
            reading.retain(|&(_, shown)| f.epoch() < shown + HOLD_TICKS + 2);
        }
    }

    #[test]
    fn stalled_display_skips_frames_instead_of_overwriting() {
        // Интерфейс остановился (окно свёрнуто): тиков нет, буферы кончаются — рендер пропускает кадры.
        let (f, mut r, g) = setup(3);
        let mut published = 0;
        for _ in 0..20 {
            if let Some(s) = r.acquire(&f) {
                r.published(s);
                f.mark_shown(g, s);
                published += 1;
            }
        }
        assert!(published <= 3, "без тиков интерфейса переписывать показанные буферы нельзя ({published})");
    }

    #[test]
    fn stale_generation_marks_are_ignored() {
        let f = Fences::default();
        let old = f.reset(2);
        let new = f.reset(2);
        assert_ne!(old, new);
        f.mark_shown(old, 0); // кадр от прежнего размера кольца
        assert!(f.is_free(0), "отметка чужого поколения не должна блокировать новый буфер");
        f.mark_shown(new, 1);
        assert!(!f.is_free(1));
    }

    #[test]
    fn out_of_range_slot_is_not_free() {
        let f = Fences::default();
        f.reset(2);
        assert!(!f.is_free(5));
    }
}
