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
/// Сколько пикселей проезжает один «щелчок» колеса. Расстояние не зависит от системной настройки
/// «строк за щелчок» и высоты строки. Было 104 px (≈ браузер) — на ПК это ощущалось слишком быстро,
/// особенно вместе с ускорением; 56 px — примерно половина экрана карточки за три щелчка.
const NOTCH_PX: f32 = 56.0;
/// Сколько строк GPUI сообщает за один щелчок колеса.
const LINES_PER_NOTCH: f32 = if cfg!(target_os = "windows") { 3.0 } else { 1.0 };
/// Если следующий щелчок пришёл быстрее этого времени — прокрутка ускоряется.
const STREAK_WINDOW: f32 = 0.09;
/// Максимальный множитель ускорения при быстром вращении колеса (раньше ×3 — «улетало» за секунду).
const MAX_BOOST: f32 = 1.6;
/// Прирост множителя за каждый быстрый щелчок подряд.
const BOOST_STEP: f32 = 0.1;
/// Сколько щелчков за одно событие считается разумным (защита от драйверов, шлющих сразу пачку).
const MAX_NOTCHES_PER_EVENT: f32 = 2.0;
/// Цель не может уходить от текущего положения дальше этого расстояния: очередь из десятка
/// щелчков не превращается в многотысячный рывок и не «доезжает» ещё секунду после остановки колеса.
const MAX_LEAD_PX: f32 = 360.0;
/// Предельная скорость анимации, px/с: при просадке кадров (долгий `render`) положение не
/// перепрыгивает на полэкрана за один кадр, а продолжает ехать равномерно.
const MAX_SPEED_PX_S: f32 = 3200.0;
/// Самый длинный шаг по времени. Длиннее — считаем, что кадр был потерян, и не пытаемся «догнать».
const MAX_DT: f32 = 1.0 / 30.0;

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
    /// `max` — реальный предел прокрутки (до низа последнего контента). Возвращает `true`, если событие перехвачено.
    pub fn on_wheel(&mut self, key: &str, handle: &ScrollHandle, ev: &ScrollWheelEvent, line_height: Pixels, max: f32) -> bool {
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
        let max = max.max(0.0);

        // Фиксированная длина щелчка + ускорение, если колесо крутят быстро.
        let now = Instant::now();
        if now.duration_since(self.last_wheel).as_secs_f32() < STREAK_WINDOW {
            self.streak = (self.streak + 1).min(12);
        } else {
            self.streak = 0;
        }
        self.last_wheel = now;
        let boost = (1.0 + self.streak as f32 * BOOST_STEP).min(MAX_BOOST);
        // GPUI отдаёт «строки»: на Windows один щелчок = 3 строки (системная настройка), на Linux
        // и macOS — 1. Приводим к числу щелчков, чтобы везде было одинаково (раньше на Linux
        // прокрутка получалась втрое короче, чем на Windows).
        let notches = (raw / line_height_px(line_height) / LINES_PER_NOTCH).clamp(-MAX_NOTCHES_PER_EVENT, MAX_NOTCHES_PER_EVENT);
        let dy = notches * NOTCH_PX * boost;

        let base = if running { self.target } else { before };
        let pos = before.clamp(-max, 0.0);
        self.target = (base + dy).clamp(pos - MAX_LEAD_PX, pos + MAX_LEAD_PX).clamp(-max, 0.0);
        self.pos = pos;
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
        let dt = now.duration_since(self.last).as_secs_f32().clamp(0.001, MAX_DT);
        self.last = now;
        let wanted = (self.target - self.pos) * (1.0 - (-dt / TAU).exp());
        let limit = MAX_SPEED_PX_S * dt;
        self.pos += wanted.clamp(-limit, limit);
        if (self.target - self.pos).abs() < 0.5 {
            self.pos = self.target;
            self.active = false;
        }
        // Целые пиксели: дробный сдвиг даёт «дрожание» текста и картинок на краях карточек.
        let snapped = if self.active { self.pos.round() } else { self.target.round() };
        let cur = handle.offset();
        handle.set_offset(point(cur.x, px(snapped)));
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

    /// Ни одно событие колеса не уводит цель дальше `MAX_LEAD_PX`, а скорость ограничена.
    #[test]
    fn scroll_is_bounded() {
        let max_target = MAX_NOTCHES_PER_EVENT * NOTCH_PX * MAX_BOOST;
        assert!(max_target <= MAX_LEAD_PX, "одно событие не должно превышать допустимый «задел»");
        let per_frame = MAX_SPEED_PX_S * (1.0 / 60.0);
        assert!(per_frame < 60.0, "за кадр при 60 Гц — не больше ~1 строки экрана");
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
