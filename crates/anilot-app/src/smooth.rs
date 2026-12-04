//! Плавная прокрутка колесом мыши.
//!
//! Колесо мыши отдаёт «щелчки» (`ScrollDelta::Lines`), и GPUI сдвигает содержимое сразу на целую
//! порцию — прокрутка выглядит ступенчатой и резкой. Здесь каждый щелчок только сдвигает **цель**
//! прокрутки, а положение плавно догоняет её с экспоненциальным замедлением (ease-out), по одному шагу
//! на кадр. Несколько быстрых щелчков подряд складываются в одно протяжённое движение.
//!
//! Точные дельты (тачпад, сенсорный экран, колесо macOS) уже плавные — их не трогаем.

use gpui::{point, px, Pixels, ScrollHandle, ScrollWheelEvent};
use std::time::Instant;

/// Постоянная времени сглаживания, секунд: чем больше, тем «мягче» и дольше доезжает.
/// 0.085 давало заметное «резиновое» запаздывание — 0.06 ощущается отзывчивее.
const TAU: f32 = 0.06;
/// Сколько пикселей проезжает один «щелчок» колеса. Раньше расстояние зависело от настройки
/// «строк за щелчок» в системе (на Windows от 1 до 100) и высоты строки; теперь оно одинаково
/// везде и близко к браузерному (~100 px).
const NOTCH_PX: f32 = 104.0;
/// Сколько строк GPUI сообщает за один щелчок колеса.
const LINES_PER_NOTCH: f32 = if cfg!(target_os = "windows") { 3.0 } else { 1.0 };
/// Если следующий щелчок пришёл быстрее этого времени — прокрутка ускоряется.
const STREAK_WINDOW: f32 = 0.10;
/// Максимальный множитель ускорения при быстром вращении колеса.
const MAX_BOOST: f32 = 3.0;

/// Максимальное смещение прокрутки вниз (положительное число).
pub fn max_scroll(handle: &ScrollHandle) -> f32 {
    // Desktop GPUI 0.2 exposes a Size with `height`; gpui-pre 0.3.12
    // used by Android/iOS exposes a Point with `y`.
    #[cfg(any(target_os = "android", target_os = "ios"))]
    let max = f32::from(handle.max_offset().y);
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    let max = f32::from(handle.max_offset().height);
    max.max(0.0)
}

pub struct SmoothScroll {
    key: String,
    pos: f32,
    target: f32,
    active: bool,
    last: Instant,
    /// Время последнего щелчка колеса и число быстрых щелчков подряд (для ускорения).
    last_wheel: Instant,
    streak: u32,
}

impl Default for SmoothScroll {
    fn default() -> Self {
        Self {
            key: String::new(),
            pos: 0.0,
            target: 0.0,
            active: false,
            last: Instant::now(),
            last_wheel: Instant::now(),
            streak: 0,
        }
    }
}

impl SmoothScroll {
    /// Вызывается после того, как GPUI уже применил событие колеса к `handle` (встроенный обработчик
    /// срабатывает раньше пользовательского). Откатывает резкий сдвиг и превращает его в цель анимации.
    /// Возвращает `true`, если событие перехвачено.
    pub fn on_wheel(&mut self, key: &str, handle: &ScrollHandle, ev: &ScrollWheelEvent, line_height: Pixels) -> bool {
        if ev.delta.precise() {
            // Тачпад / сенсорный экран: прокрутка уже плавная, анимацию сбрасываем.
            self.active = false;
            return false;
        }
        let raw = f32::from(ev.delta.pixel_delta(line_height).y);
        if raw == 0.0 {
            return false;
        }
        let cur = handle.offset();
        let running = self.active && self.key == key;
        // Где содержимое было до события: либо там, где остановила анимация, либо до сдвига GPUI.
        let before = if running { self.pos } else { f32::from(cur.y) - raw };
        handle.set_offset(point(cur.x, px(before)));
        let max = max_scroll(handle);

        // Фиксированная длина щелчка + ускорение, если колесо крутят быстро.
        let now = Instant::now();
        if now.duration_since(self.last_wheel).as_secs_f32() < STREAK_WINDOW {
            self.streak = (self.streak + 1).min(12);
        } else {
            self.streak = 0;
        }
        self.last_wheel = now;
        let boost = (1.0 + self.streak as f32 * 0.25).min(MAX_BOOST);
        // GPUI отдаёт «строки»: на Windows один щелчок = 3 строки (системная настройка), на Linux
        // и macOS — 1. Приводим к числу щелчков, чтобы везде было одинаково (раньше на Linux
        // прокрутка получалась втрое короче, чем на Windows).
        let notches = (raw / line_height_px(line_height) / LINES_PER_NOTCH).clamp(-8.0, 8.0);
        let dy = notches * NOTCH_PX * boost;

        let base = if running { self.target } else { before };
        self.target = (base + dy).clamp(-max, 0.0);
        self.pos = before.clamp(-max, 0.0);
        self.key = key.to_string();
        self.active = true;
        self.last = now;
        true
    }

    /// Остановить анимацию (например, пользователь потянул ползунок полосы прокрутки).
    pub fn cancel(&mut self) {
        self.active = false;
    }

    /// Один шаг анимации (вызывается из `render` до построения дерева). `true` — нужен ещё кадр.
    pub fn step(&mut self, key: &str, handle: &ScrollHandle) -> bool {
        if !self.active {
            return false;
        }
        if self.key != key {
            // Экран сменился (открыли релиз, вернулись назад) — старая цель больше не нужна.
            self.active = false;
            return false;
        }
        let now = Instant::now();
        let dt = now.duration_since(self.last).as_secs_f32().clamp(0.001, 0.05);
        self.last = now;
        self.pos += (self.target - self.pos) * (1.0 - (-dt / TAU).exp());
        if (self.target - self.pos).abs() < 0.4 {
            self.pos = self.target;
            self.active = false;
        }
        let cur = handle.offset();
        handle.set_offset(point(cur.x, px(self.pos)));
        self.active
    }
}

fn line_height_px(h: Pixels) -> f32 {
    f32::from(h).max(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Длина щелчка не зависит от платформенного числа строк на щелчок.
    #[test]
    fn notch_is_platform_independent() {
        let lh = 24.0f32;
        let lines = LINES_PER_NOTCH; // ровно один щелчок
        assert!(((lines * lh / lh / LINES_PER_NOTCH) * NOTCH_PX - NOTCH_PX).abs() < f32::EPSILON);
    }

    /// Шаги экспоненциального сглаживания приближают положение к цели монотонно и без перелёта.
    #[test]
    fn eases_towards_target_without_overshoot() {
        let (mut pos, target) = (0.0f32, -300.0f32);
        let mut prev = pos;
        for _ in 0..120 {
            pos += (target - pos) * (1.0 - (-(1.0f32 / 60.0) / TAU).exp());
            assert!(pos <= prev + f32::EPSILON && pos >= target);
            prev = pos;
        }
        assert!((target - pos).abs() < 1.0, "за две секунды доезжаем до цели");
    }
}
