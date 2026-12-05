//! Встроенное видео desktop: libmpv рисует кадры **в память** (render API, `MPV_RENDER_API_TYPE_SW`),
//! а интерфейс (GPUI) показывает их как обычную картинку внутри своего окна.
//!
//! Почему так, а не нативное дочернее окно (`--wid`):
//!
//! * дочернее окно D3D11/X11, лежащее поверх swap-chain GPUI, постоянно перекрывается и перерисовывается
//!   обеими сторонами — отсюда мерцание и «артефакты» в видео;
//! * на Wayland и macOS встраивать чужое окно нельзя вообще, и плеер открывался отдельным окном;
//! * поверх нативного окна нельзя рисовать элементы GPUI (панель управления, подписи).
//!
//! Кадры собирает отдельный поток `anilot-mpv-video`: ждёт сигнал libmpv («есть новый кадр»), рисует его
//! в буфер BGRA нужного размера и кладёт в слот [`VideoOutput`]; интерфейс забирает **последний** кадр
//! ([`VideoOutput::take_frame`]), промежуточные при нехватке времени отбрасываются. Размер буфера задаёт
//! интерфейс ([`VideoOutput::set_target_size`]) — декодер масштабирует сразу под область на экране.

use crate::backend::{SwRenderer, RENDER_UPDATE_FRAME};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// Максимальный размер буфера: больше смысла нет — GPU интерфейса растянет картинку сам, а программное
/// масштабирование на CPU растёт квадратично.
pub const MAX_WIDTH: u32 = 1920;
pub const MAX_HEIGHT: u32 = 1080;

/// Готовый кадр: пиксели BGRA (порядок байт B, G, R, A), строка = `width * 4` байт, альфа всегда 255.
#[derive(Clone, Debug)]
pub struct VideoFrame {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
    /// Порядковый номер кадра (растёт с каждым отрисованным кадром).
    pub seq: u64,
}

#[derive(Default)]
pub struct VideoOutput {
    wake: (Mutex<bool>, Condvar),
    frame: Mutex<Option<VideoFrame>>,
    width: AtomicU32,
    height: AtomicU32,
    seq: AtomicU64,
    /// Есть кадр, который интерфейс ещё не забрал.
    fresh: AtomicBool,
    /// Перерисовать текущий кадр (смена размера).
    redraw: AtomicBool,
}

impl VideoOutput {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Размер области видео в физических пикселях. Слишком большой размер уменьшается (с сохранением пропорций).
    pub fn set_target_size(&self, w: u32, h: u32) {
        let (w, h) = clamp_size(w, h);
        let old = (self.width.swap(w, Ordering::AcqRel), self.height.swap(h, Ordering::AcqRel));
        if old != (w, h) {
            self.redraw.store(true, Ordering::Release);
            self.signal();
        }
    }

    pub fn target_size(&self) -> (u32, u32) {
        (self.width.load(Ordering::Acquire), self.height.load(Ordering::Acquire))
    }

    /// Есть ли новый кадр (дёшево: без блокировок).
    pub fn has_new_frame(&self) -> bool {
        self.fresh.load(Ordering::Acquire)
    }

    /// Сколько кадров нарисовано с начала работы.
    pub fn frames_rendered(&self) -> u64 {
        self.seq.load(Ordering::Acquire)
    }

    /// Забирает последний готовый кадр; повторный вызов без нового кадра вернёт `None`.
    pub fn take_frame(&self) -> Option<VideoFrame> {
        if !self.fresh.swap(false, Ordering::AcqRel) {
            return None;
        }
        self.frame.lock().unwrap_or_else(|e| e.into_inner()).take()
    }

    /// Просит поток отрисовать текущий кадр заново.
    pub fn request_redraw(&self) {
        self.redraw.store(true, Ordering::Release);
        self.signal();
    }

    /// Будит поток отрисовки (вызывается libmpv из его потоков и при остановке).
    pub(crate) fn signal(&self) {
        *self.wake.0.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.wake.1.notify_all();
    }

    fn wait(&self, timeout: Duration) {
        let guard = self.wake.0.lock().unwrap_or_else(|e| e.into_inner());
        let (mut guard, _) = self
            .wake
            .1
            .wait_timeout_while(guard, timeout, |woke| !*woke)
            .unwrap_or_else(|e| e.into_inner());
        *guard = false;
    }

    fn publish(&self, frame: VideoFrame) {
        self.seq.store(frame.seq, Ordering::Release);
        *self.frame.lock().unwrap_or_else(|e| e.into_inner()) = Some(frame);
        self.fresh.store(true, Ordering::Release);
    }
}

/// Уменьшает размер до [`MAX_WIDTH`]×[`MAX_HEIGHT`], сохраняя пропорции; стороны чётные (быстрее swscale).
pub fn clamp_size(w: u32, h: u32) -> (u32, u32) {
    if w == 0 || h == 0 {
        return (0, 0);
    }
    let k = (MAX_WIDTH as f64 / w as f64).min(MAX_HEIGHT as f64 / h as f64).min(1.0);
    let even = |v: f64| ((v.round() as u32).max(2)) & !1;
    (even(w as f64 * k), even(h as f64 * k))
}

/// libmpv оставляет четвёртый байт пикселя («0» в `bgr0`) неопределённым — для GPUI это альфа-канал.
pub fn force_opaque(bgra: &mut [u8]) {
    for px in bgra.chunks_exact_mut(4) {
        px[3] = 255;
    }
}

/// Тело потока отрисовки. Владеет рендерером: при выходе он освобождается (`mpv_render_context_free`),
/// а `PlayerController::shutdown` дожидается потока **до** `mpv_terminate_destroy`.
pub(crate) fn run(mut renderer: Box<dyn SwRenderer>, out: Arc<VideoOutput>, stop: Arc<AtomicBool>) {
    let mut seq = 0u64;
    let mut drawn = (0u32, 0u32);
    while !stop.load(Ordering::Acquire) {
        out.wait(Duration::from_millis(40));
        if stop.load(Ordering::Acquire) {
            break;
        }
        // update() нужно вызывать после каждого сигнала libmpv — иначе новых сигналов не будет.
        let flags = renderer.update();
        let (w, h) = out.target_size();
        if w == 0 || h == 0 {
            continue;
        }
        let redraw = out.redraw.swap(false, Ordering::AcqRel) || drawn != (w, h);
        if flags & RENDER_UPDATE_FRAME == 0 && !redraw {
            continue;
        }
        let mut buf = vec![0u8; w as usize * h as usize * 4];
        // Нет кадра (аудио, загрузка) или mpv закрывается — просто ждём следующего сигнала.
        if renderer.render(w, h, &mut buf).is_err() {
            continue;
        }
        force_opaque(&mut buf);
        seq += 1;
        drawn = (w, h);
        out.publish(VideoFrame { width: w, height: h, bgra: buf, seq });
    }
    drop(renderer);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_keeps_small_sizes() {
        assert_eq!(clamp_size(640, 360), (640, 360));
        assert_eq!(clamp_size(0, 100), (0, 0));
    }

    #[test]
    fn clamp_downscales_with_aspect_and_even_sides() {
        assert_eq!(clamp_size(3840, 2160), (1920, 1080));
        let (w, h) = clamp_size(2561, 1081);
        assert!(w <= MAX_WIDTH && h <= MAX_HEIGHT && w % 2 == 0 && h % 2 == 0);
    }

    #[test]
    fn opaque_alpha() {
        let mut px = vec![1, 2, 3, 0, 4, 5, 6, 7];
        force_opaque(&mut px);
        assert_eq!(px, vec![1, 2, 3, 255, 4, 5, 6, 255]);
    }
}
