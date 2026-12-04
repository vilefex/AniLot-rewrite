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
const TAU: f32 = 0.085;
/// Во сколько раз усиливаем щелчок колеса (1.0 — как в системе).
const GAIN: f32 = 1.15;

pub struct SmoothScroll {
    key: String,
    pos: f32,
    target: f32,
    active: bool,
    last: Instant,
}

impl Default for SmoothScroll {
    fn default() -> Self {
        Self { key: String::new(), pos: 0.0, target: 0.0, active: false, last: Instant::now() }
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
        let dy = f32::from(ev.delta.pixel_delta(line_height).y);
        if dy == 0.0 {
            return false;
        }
        let cur = handle.offset();
        let running = self.active && self.key == key;
        // Где содержимое было до события: либо там, где остановила анимация, либо до сдвига GPUI.
        let before = if running { self.pos } else { f32::from(cur.y) - dy };
        handle.set_offset(point(cur.x, px(before)));
        // Desktop GPUI 0.2 exposes a Size with `height`; gpui-pre 0.3.12
        // used by Android/iOS exposes a Point with `y`.
        #[cfg(any(target_os = "android", target_os = "ios"))]
        let max = f32::from(handle.max_offset().y).max(0.0);
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        let max = f32::from(handle.max_offset().height).max(0.0);
        let base = if running { self.target } else { before };
        self.target = (base + dy * GAIN).clamp(-max, 0.0);
        self.pos = before;
        self.key = key.to_string();
        self.active = true;
        self.last = Instant::now();
        true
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

#[cfg(test)]
mod tests {
    use super::*;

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
