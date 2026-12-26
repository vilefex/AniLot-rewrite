//! Раскладка для ПК (Windows / Linux / macOS).
//!
//! Раньше интерфейс был телефонным: одна колонка шириной до 920 px по центру окна, нижняя панель
//! вкладок и горизонтальные ленты, которые мышью не прокрутить. На широком окне по бокам оставались
//! пустые поля. Здесь:
//!
//! * боковая панель навигации (на узком окне — только значки);
//! * ширина контента зависит от окна и типа экрана (`max_content_width`), а не фиксирована;
//! * списки релизов — адаптивная сетка карточек, ленты постеров — ряд, который занимает всю ширину;
//! * видимая полоса прокрутки с перетаскиванием ползунка.
//!
//! На телефонах ничего из этого не используется (`host::is_mobile()`).

use crate::app::{AniLotApp, Screen, Tab};
use crate::host;
use crate::icons;
use crate::smooth::max_scroll;
use crate::theme::{self, pal};
use anilot_core::anixart::Release;
use gpui::{
    canvas, div, point, prelude::*, px, AnyElement, Context, FontWeight, MouseButton, MouseDownEvent, MouseMoveEvent,
    NavigationDirection, Rgba, ScrollHandle, ScrollWheelEvent, Window,
};

pub const SIDEBAR_WIDE: f32 = 232.0;
pub const SIDEBAR_COMPACT: f32 = 76.0;
/// Окно уже этого значения — боковая панель сворачивается до значков.
const COMPACT_BELOW: f32 = 1040.0;
/// Минимальная ширина карточки релиза в списке.
const ROW_MIN_W: f32 = 400.0;
/// Минимальная ширина постера в ряду.
const POSTER_MIN_W: f32 = 156.0;
/// Нижний отступ области контента (`pb_8`).
const CONTENT_BOTTOM_PAD: f32 = 32.0;

pub fn sidebar_width(viewport_w: f32) -> f32 {
    if viewport_w < COMPACT_BELOW {
        SIDEBAR_COMPACT
    } else {
        SIDEBAR_WIDE
    }
}

pub fn gutter(viewport_w: f32) -> f32 {
    if viewport_w < 900.0 {
        20.0
    } else {
        32.0
    }
}

/// Предельная ширина контента: каталожные экраны растягиваются почти на всё окно, а формы,
/// настройки и статьи остаются узкими — на 1600 px строка текста нечитаема.
pub fn max_content_width(screen: Option<&Screen>, tab: Tab) -> f32 {
    match screen {
        None => match tab {
            Tab::Home | Tab::Search | Tab::Lists | Tab::Schedule | Tab::Profile => 1760.0,
            Tab::Downloads => 1200.0,
            Tab::Feed => 1180.0,
            Tab::Settings => 980.0,
        },
        Some(screen) => match screen {
            Screen::Catalog | Screen::Profile(_) | Screen::Friends(_) | Screen::Collection(_) => 1760.0,
            Screen::Release(_) | Screen::Watch(_) | Screen::Episodes(_) => 1360.0,
            Screen::Gallery { .. } => 1760.0,
            _ => 980.0,
        },
    }
}

/// Ширина колонки контента при данных размерах окна и типе экрана.
pub fn content_width(viewport_w: f32, screen: Option<&Screen>, tab: Tab) -> f32 {
    let avail = viewport_w - sidebar_width(viewport_w) - 2.0 * gutter(viewport_w);
    avail.min(max_content_width(screen, tab)).max(320.0)
}

impl AniLotApp {
    /// Запоминает размеры окна и ширину области контента — от них зависят сетки.
    pub fn update_layout(&mut self, window: &Window) {
        let vw = f32::from(window.viewport_size().width);
        self.view_w = vw;
        self.view_h = f32::from(window.viewport_size().height);
        if !host::is_mobile() {
            self.content_w = content_width(vw, self.stack.last(), self.tab);
        }
    }

    /// Предел прокрутки вниз. GPUI считает его по размеру содержимого, куда попадает и то, что вылезает
    /// за последний элемент, — страница прокручивалась «в пустоту». Здесь предел — реальный низ контента
    /// (его измеряет невидимый элемент в конце страницы) плюс нижний отступ.
    pub(crate) fn scroll_limit(&self, handle: &ScrollHandle) -> f32 {
        let gpui_max = max_scroll(handle);
        let key = self.scroll_key();
        let (ref k, rel) = *self.content_bottom.borrow();
        if *k != key || !rel.is_finite() || rel <= 0.0 {
            return gpui_max;
        }
        let view_h = f32::from(handle.bounds().size.height);
        (rel + CONTENT_BOTTOM_PAD - view_h).max(0.0).min(gpui_max)
    }

    pub(crate) fn current_scroll(&mut self) -> ScrollHandle {
        let key = self.scroll_key();
        self.scrolls.entry(key).or_default().clone()
    }

    /// Переход на вкладку из боковой панели: закрывает все открытые экраны.
    /// Повторное нажатие на уже открытую вкладку возвращает её к началу.
    pub fn go_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if self.stack.is_empty() && self.tab == tab {
            let handle = self.current_scroll();
            self.smooth.cancel();
            handle.set_offset(point(px(0.), px(0.)));
            cx.notify();
            return;
        }
        while !self.stack.is_empty() {
            let key = self.scroll_key();
            self.scrolls.remove(&key);
            self.stack.pop();
        }
        self.select_tab(tab, cx);
    }

    // ───────────────────────── Боковая панель ─────────────────────────

    fn desktop_sidebar(&mut self, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let compact = width < SIDEBAR_WIDE;
        let pill = Rgba { a: 0.16, ..p.accent };
        let clear = Rgba { a: 0.0, ..p.accent };

        let mut brand = div().flex().items_center().gap_3().pb_4().child(
            div()
                .size(px(34.))
                .flex_shrink_0()
                .rounded_lg()
                .bg(p.accent)
                .flex()
                .items_center()
                .justify_center()
                .text_color(p.on_accent)
                .font_weight(FontWeight::BOLD)
                .child("A"),
        );
        brand = if compact {
            brand.justify_center()
        } else {
            brand.px_2().child(div().text_lg().font_weight(FontWeight::BOLD).child("AniLot"))
        };

        let mut col = div()
            .w(px(width))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap_1()
            .px_3()
            .py_4()
            .bg(p.surface)
            .border_r_1()
            .border_color(p.border)
            .child(brand);

        for tab in Tab::ALL {
            let active = self.tab == tab;
            let color = if active { p.accent } else { p.muted };
            let mut item = div()
                .id(tab.label())
                .h(px(44.))
                .flex()
                .items_center()
                .gap_3()
                .rounded_xl()
                .cursor_pointer()
                .text_color(color)
                .bg(if active { pill } else { clear })
                .hover(move |s| s.bg(if active { pill } else { p.surface2 }))
                .on_click(cx.listener(move |this, _, _, cx| this.go_tab(tab, cx)))
                .child(icons::icon(tab.icon(), px(22.), color));
            item = if compact {
                item.justify_center()
            } else {
                item.px_3().child(
                    div()
                        .text_sm()
                        .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                        .whitespace_nowrap()
                        .child(tab.label()),
                )
            };
            col = col.child(item);
        }

        // Аккаунт внизу панели.
        let (label, initial) = if self.is_authorized() && !self.login.is_empty() {
            (self.login.clone(), self.login.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default())
        } else {
            ("Войти".to_string(), "→".to_string())
        };
        let mut account = div()
            .id("sidebar-account")
            .h(px(48.))
            .flex()
            .items_center()
            .gap_3()
            .rounded_xl()
            .cursor_pointer()
            .hover(move |s| s.bg(p.surface2))
            .on_click(cx.listener(|this, _, _, cx| {
                if this.is_authorized() && this.profile_id > 0 {
                    this.go_tab(Tab::Profile, cx)
                } else {
                    this.push(Screen::Auth, cx)
                }
            }))
            .child(
                div()
                    .size(px(32.))
                    .flex_shrink_0()
                    .rounded_full()
                    .bg(p.surface2)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_sm()
                    .font_weight(FontWeight::BOLD)
                    .text_color(p.accent)
                    .child(initial),
            );
        account = if compact {
            account.justify_center()
        } else {
            account.px_2().child(div().min_w_0().text_sm().truncate().child(label))
        };
        col.child(div().flex_1()).child(account).into_any_element()
    }

    // ───────────────────────── Полоса прокрутки ─────────────────────────

    /// Геометрия ползунка из прошлого кадра: (высота окна, максимум прокрутки, высота ползунка).
    fn bar_metrics(&self, handle: &ScrollHandle) -> Option<(f32, f32, f32)> {
        let view_h = f32::from(handle.bounds().size.height);
        let max = self.scroll_limit(handle);
        if view_h <= 1.0 || max <= 1.0 {
            return None;
        }
        let thumb_h = (view_h * view_h / (view_h + max)).clamp(44.0, view_h);
        Some((view_h, max, thumb_h))
    }

    /// Ползунок поверх контента (виден только если есть что прокручивать).
    fn scrollbar(&self, handle: &ScrollHandle, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = pal(cx);
        let (view_h, max, thumb_h) = self.bar_metrics(handle)?;
        let offset = (-f32::from(handle.offset().y)).clamp(0.0, max);
        let top = offset / max * (view_h - thumb_h);
        let alpha = if self.bar_drag.is_some() { 0.7 } else { 0.38 };
        let (idle, hot) = (Rgba { a: alpha, ..p.muted }, Rgba { a: 0.7, ..p.muted });

        Some(
            div()
                .absolute()
                .top_0()
                .right_0()
                .h_full()
                .w(px(16.))
                .child(
                    div()
                        .id("scrollbar-thumb")
                        .absolute()
                        .top(px(top))
                        .right(px(3.))
                        .w(px(9.))
                        .h(px(thumb_h))
                        .rounded_full()
                        .bg(idle)
                        .cursor_pointer()
                        .hover(move |s| s.bg(hot))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                this.smooth.cancel();
                                this.bar_drag = Some((f32::from(ev.position.y), offset));
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        ),
                )
                .into_any_element(),
        )
    }

    fn drag_scrollbar(&mut self, y: f32, cx: &mut Context<Self>) {
        let Some((start_y, start_offset)) = self.bar_drag else { return };
        let handle = self.current_scroll();
        let Some((view_h, max, thumb_h)) = self.bar_metrics(&handle) else { return };
        let track = (view_h - thumb_h).max(1.0);
        let offset = (start_offset + (y - start_y) * max / track).clamp(0.0, max);
        let cur = handle.offset();
        handle.set_offset(point(cur.x, px(-offset)));
        cx.notify();
    }

    // ───────────────────────── Каркас окна ─────────────────────────

    /// Весь экран на ПК: боковая панель + прокручиваемая область контента.
    pub fn render_desktop_shell(&mut self, window: &mut Window, body: AnyElement, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let vw = self.view_w;
        let sidebar_w = sidebar_width(vw);
        // Видео под прозрачным окном: на экране плеера корень и область контента не закрашиваются, иначе фон
        // перекрыл бы видео (см. `plane_host`). Боковая панель закрашена собственным фоном, а экран плеера
        // раскладывает заголовок и элементы управления поверх видео сам.
        if crate::plane_host::hole_active() && matches!(self.stack.last(), Some(Screen::Video)) {
            let sidebar = self.desktop_sidebar(sidebar_w, cx);
            return div()
                .size_full()
                .flex()
                .flex_row()
                .text_color(p.text)
                .child(sidebar)
                .child(div().relative().flex_1().min_w_0().h_full().overflow_hidden().child(div().size_full().child(body)))
                .into_any_element();
        }
        let gap = gutter(vw);
        let max = max_content_width(self.stack.last(), self.tab);

        let key = self.scroll_key();
        let scroll = self.scrolls.entry(key.clone()).or_default().clone();
        // Плавная прокрутка: один шаг анимации на кадр, пока положение догоняет цель.
        if self.smooth.step(&key, &scroll) {
            window.request_animation_frame();
        }
        // Не даём уехать ниже последнего контента (тачпад, ползунок, смена размера окна).
        let limit = self.scroll_limit(&scroll);
        let cur = scroll.offset();
        if f32::from(cur.y) < -limit - 0.5 {
            scroll.set_offset(point(cur.x, px(-limit)));
        }

        // Невидимая «метка» в самом конце страницы: по ней узнаём, где реально заканчивается контент.
        let (cell, probe_scroll, probe_key) = (self.content_bottom.clone(), scroll.clone(), key.clone());
        let probe = canvas(
            move |b, _, _| {
                let rel = f32::from(b.bottom() - probe_scroll.bounds().top() - probe_scroll.offset().y);
                *cell.borrow_mut() = (probe_key, rel);
            },
            |_, _, _, _| {},
        )
        .w_full()
        .h(px(0.));

        let content = theme::lock_axis(div().id("content").size_full().overflow_y_scroll().track_scroll(&scroll))
            .overflow_x_hidden()
            .on_scroll_wheel(cx.listener(|this, ev: &ScrollWheelEvent, window, cx| {
                // Колесо мыши → плавное движение к цели (тачпад и касания GPUI уже сглаживает сам).
                let key = this.scroll_key();
                let handle = this.scrolls.entry(key.clone()).or_default().clone();
                let limit = this.scroll_limit(&handle);
                if this.smooth.on_wheel(&key, &handle, ev, window.line_height(), limit) {
                    cx.notify();
                }
            }))
            .px(px(gap))
            .pt_6()
            .pb_8()
            .child(div().w_full().min_w_0().max_w(px(max)).mx_auto().flex().flex_col().child(body).child(probe));

        let mut main = div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                if this.bar_drag.is_some() {
                    if ev.pressed_button == Some(MouseButton::Left) {
                        this.drag_scrollbar(f32::from(ev.position.y), cx);
                    } else {
                        this.bar_drag = None;
                        cx.notify();
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.bar_drag.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.bar_drag.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .child(content);
        if let Some(bar) = self.scrollbar(&scroll, cx) {
            main = main.child(bar);
        }
        if let Some(t) = &self.toast {
            main = main.child(
                div().absolute().bottom(px(24.)).left_0().right_0().flex().justify_center().px_4().child(
                    div().px_4().py_2().rounded_full().bg(p.accent).text_color(p.on_accent).text_sm().child(t.clone()),
                ),
            );
        }

        let sidebar = self.desktop_sidebar(sidebar_w, cx);
        div()
            .size_full()
            .flex()
            .flex_row()
            .bg(p.bg)
            .text_color(p.text)
            // Боковая кнопка мыши «Назад» — как в браузере.
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|this, _, _, cx| {
                    if !this.stack.is_empty() {
                        this.pop(cx);
                    }
                }),
            )
            .child(sidebar)
            .child(main)
            .into_any_element()
    }

    // ───────────────────────── Сетки ─────────────────────────

    /// Число колонок, ширина и высота постера в ряду. На телефоне — прежние 124×176.
    pub fn poster_dims(&self) -> (usize, f32, f32) {
        if host::is_mobile() {
            return (6, 124.0, 176.0);
        }
        let gap = 16.0;
        let w = self.content_w.max(320.0);
        let cols = (((w + gap) / (POSTER_MIN_W + gap)).floor() as usize).clamp(2, 12);
        let pw = ((w - gap * (cols as f32 - 1.0)) / cols as f32).floor();
        (cols, pw, (pw * 1.42).round())
    }

    /// Постеры сеткой: занимают всю ширину, горизонтальная прокрутка мышью не нужна.
    pub fn poster_grid(&mut self, id: &'static str, items: &[Release], rows: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let (cols, pw, ph) = self.poster_dims();
        let mut grid = div().flex().flex_wrap().gap_4().pb_2();
        for (i, r) in items.iter().take(cols * rows.max(1)).enumerate() {
            let rid = r.id;
            let title = r.title().to_string();
            let sub = if !r.episodes_text().is_empty() { r.episodes_text() } else { r.year.clone() };
            let poster = self.poster(&r.image, pw, ph, cx);
            let mut cover = div().relative().w(px(pw)).h(px(ph)).flex_shrink_0().child(poster);
            if r.grade > 0.0 {
                cover = cover.child(theme::badge(format!("★ {:.1}", r.grade), &p).absolute().top_1().left_1());
            }
            let mut card = div()
                .id((id, i))
                .w(px(pw))
                .flex_shrink_0()
                .flex()
                .flex_col()
                .gap_1()
                .cursor_pointer()
                .hover(|s| s.opacity(0.88))
                .on_click(cx.listener(move |this, _, _, cx| this.open_release(rid, cx)))
                .child(cover)
                .child(div().text_sm().text_color(p.text).line_clamp(2).child(title));
            if !sub.is_empty() {
                card = card.child(div().text_xs().text_color(p.muted).truncate().child(sub));
            }
            grid = grid.child(card);
        }
        grid.into_any_element()
    }

    /// Лента постеров в `rows` рядов: сетка на ПК, горизонтальная прокрутка на телефоне.
    pub fn strip_rows(&mut self, id: &'static str, items: &[Release], rows: usize, cx: &mut Context<Self>) -> AnyElement {
        if host::is_mobile() {
            self.strip(id, items, cx)
        } else {
            self.poster_grid(id, items, rows, cx)
        }
    }

    /// Список релизов: на телефоне — столбец, на ПК — сетка из нескольких колонок.
    pub fn release_grid(&mut self, id: &'static str, items: &[Release], cx: &mut Context<Self>) -> AnyElement {
        if host::is_mobile() {
            let mut col = div().flex().flex_col().gap_3();
            for (i, r) in items.iter().enumerate() {
                col = col.child(self.release_row(id, i, r, cx));
            }
            return col.into_any_element();
        }
        let gap = 12.0;
        let w = self.content_w.max(320.0);
        let cols = (((w + gap) / (ROW_MIN_W + gap)).floor() as usize).clamp(1, 4);
        let card_w = ((w - gap * (cols as f32 - 1.0)) / cols as f32).floor();
        let mut grid = div().flex().flex_wrap().items_start().gap_3();
        for (i, r) in items.iter().enumerate() {
            let row = self.release_row(id, i, r, cx);
            grid = grid.child(div().w(px(card_w)).min_w_0().flex_shrink_0().flex().flex_col().child(row));
        }
        grid.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_uses_the_window_instead_of_a_fixed_column() {
        // Раньше на любом окне колонка была не шире 920 px — по бокам оставались пустые поля.
        let wide = content_width(1920.0, None, Tab::Home);
        assert!(wide > 1500.0, "на Full HD контент занимает почти всё окно, а не 920 px: {wide}");
        let small = content_width(1000.0, None, Tab::Home);
        assert!(small < 1000.0 - SIDEBAR_COMPACT);
    }

    #[test]
    fn forms_stay_narrow_and_sidebar_collapses() {
        assert!(content_width(2560.0, None, Tab::Settings) <= 980.0);
        assert!(content_width(2560.0, Some(&Screen::Auth), Tab::Home) <= 980.0);
        assert_eq!(sidebar_width(900.0), SIDEBAR_COMPACT);
        assert_eq!(sidebar_width(1400.0), SIDEBAR_WIDE);
    }
}
