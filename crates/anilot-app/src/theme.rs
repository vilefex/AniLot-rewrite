//! Палитра и небольшие виджеты (кнопки, чипы, карточки).
//! Светлая/тёмная тема и любой акцентный цвет — как в разделе «Внешний вид» оригинала.

use anilot_core::settings::{Settings, Theme};
use gpui::{div, prelude::*, px, rgb, App, ElementId, Global, Rgba, SharedString, Stateful, Div};

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Rgba,
    pub surface: Rgba,
    pub surface2: Rgba,
    pub border: Rgba,
    pub text: Rgba,
    pub muted: Rgba,
    pub accent: Rgba,
    pub on_accent: Rgba,
    pub danger: Rgba,
    pub success: Rgba,
}

impl Global for Palette {}

impl Palette {
    pub fn from_settings(s: &Settings) -> Self {
        let accent = rgb(s.accent);
        // Акцентом может быть любой цвет — цвет текста на нём подбирается по яркости.
        let on_accent = rgb(anilot_core::settings::on_accent_color(s.accent));
        match s.theme {
            Theme::Dark => Self {
                bg: rgb(0x0B0B0D),
                surface: rgb(0x16161A),
                surface2: rgb(0x22222A),
                border: rgb(0x2E2E38),
                text: rgb(0xF2F2F5),
                muted: rgb(0x9A9AA6),
                accent,
                on_accent,
                danger: rgb(0xFF5A5F),
                success: rgb(0x4CD38A),
            },
            Theme::Light => Self {
                bg: rgb(0xF4F4F7),
                surface: rgb(0xFFFFFF),
                surface2: rgb(0xEBEBF0),
                border: rgb(0xD9D9E0),
                text: rgb(0x16161A),
                muted: rgb(0x6B6B78),
                accent,
                on_accent,
                danger: rgb(0xD93644),
                success: rgb(0x1E9E62),
            },
        }
    }
}

pub fn pal(cx: &App) -> Palette {
    *cx.global::<Palette>()
}

pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>, p: &Palette, primary: bool) -> Stateful<Div> {
    let (bg, fg, hover) = if primary {
        (p.accent, p.on_accent, p.accent)
    } else {
        (p.surface2, p.text, p.border)
    };
    div()
        .id(id)
        .px_4()
        .h(px(if cfg!(any(target_os = "android", target_os = "ios")) { 44. } else { 40. }))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded_lg()
        .bg(bg)
        .text_color(fg)
        .text_sm()
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .cursor_pointer()
        .hover(move |s| s.bg(hover).opacity(0.9))
        .child(label.into())
}

pub fn chip(id: impl Into<ElementId>, label: impl Into<SharedString>, selected: bool, p: &Palette) -> Stateful<Div> {
    let (bg, fg) = if selected { (p.accent, p.on_accent) } else { (p.surface2, p.text) };
    div()
        .id(id)
        .px_3()
        .h(px(if cfg!(any(target_os = "android", target_os = "ios")) { 38. } else { 32. }))
        .flex()
        .items_center()
        .rounded_full()
        .bg(bg)
        .text_color(fg)
        .text_sm()
        .cursor_pointer()
        .child(label.into())
}

/// Маленькая плашка поверх обложки (оценка, статус). Читается на любой картинке.
pub fn badge(text: impl Into<SharedString>, _p: &Palette) -> Div {
    div()
        .px_1p5()
        .py_0p5()
        .rounded_md()
        .bg(Rgba { a: 0.72, ..rgb(0x000000) })
        .text_xs()
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(rgb(0xFFFFFF))
        .child(text.into())
}

pub fn card(p: &Palette) -> Div {
    div().bg(p.surface).rounded_xl().border_1().border_color(p.border).p_3().min_w_0()
}

pub fn heading(text: impl Into<SharedString>, p: &Palette) -> Div {
    div().text_xl().font_weight(gpui::FontWeight::BOLD).text_color(p.text).child(text.into())
}

pub fn section(text: impl Into<SharedString>, p: &Palette) -> Div {
    div()
        .pt_4()
        .pb_1()
        .text_sm()
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(p.accent)
        .child(text.into())
}

pub fn muted(text: impl Into<SharedString>, p: &Palette) -> Div {
    div().text_sm().text_color(p.muted).child(text.into())
}

/// Блокирует прокрутку по «чужой» оси: вертикальный свайп не крутит горизонтальную ленту,
/// а горизонтальный не сдвигает страницу вверх-вниз. Без этого вложенные прокручиваемые
/// области перехватывали жесты друг у друга, и прокрутка на телефоне «дёргалась».
pub fn lock_axis<T: gpui::Styled>(mut el: T) -> T {
    el.style().restrict_scroll_to_axis = Some(true);
    el
}
