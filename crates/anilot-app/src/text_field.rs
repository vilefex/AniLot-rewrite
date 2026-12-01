//! Однострочное поле ввода для GPUI (курсор всегда в конце строки; вставка из буфера обмена).
//! Хватает для логина, пароля, поиска и ника Shikimori.

use crate::theme::pal;
use gpui::{
    div, prelude::*, px, App, ClipboardItem, Context, EventEmitter, FocusHandle, Focusable,
    KeyDownEvent, MouseButton, SharedString, Window,
};

pub enum TextFieldEvent {
    Submit,
    Changed,
}

pub struct TextField {
    focus: FocusHandle,
    text: String,
    placeholder: SharedString,
    secret: bool,
}

impl EventEmitter<TextFieldEvent> for TextField {}

impl Focusable for TextField {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TextField {
    pub fn new(cx: &mut Context<Self>, placeholder: &str, secret: bool) -> Self {
        Self { focus: cx.focus_handle(), text: String::new(), placeholder: placeholder.to_string().into(), secret }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.text = text.to_string();
        cx.notify();
    }

    fn on_key(&mut self, ev: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let k = &ev.keystroke;
        let command = k.modifiers.control || k.modifiers.platform;
        match k.key.as_str() {
            "backspace" => {
                self.text.pop();
                cx.emit(TextFieldEvent::Changed);
            }
            "enter" => cx.emit(TextFieldEvent::Submit),
            "v" if command => {
                if let Some(item) = cx.read_from_clipboard() {
                    if let Some(text) = item.text() {
                        self.text.push_str(text.lines().next().unwrap_or_default());
                        cx.emit(TextFieldEvent::Changed);
                    }
                }
            }
            "c" if command => cx.write_to_clipboard(ClipboardItem::new_string(self.text.clone())),
            _ if !command && !k.modifiers.alt => {
                if let Some(ch) = &k.key_char {
                    if !ch.chars().any(char::is_control) {
                        self.text.push_str(ch);
                        cx.emit(TextFieldEvent::Changed);
                    }
                }
            }
            _ => {}
        }
        cx.notify();
    }
}

impl gpui::Render for TextField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = pal(cx);
        let focused = self.focus.is_focused(window);
        let shown: String = if self.secret { "•".repeat(self.text.chars().count()) } else { self.text.clone() };
        let content = if shown.is_empty() && !focused {
            div().text_color(p.muted).child(self.placeholder.clone())
        } else {
            div().text_color(p.text).child(format!("{shown}{}", if focused { "▏" } else { "" }))
        };
        div()
            .id("text-field")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    #[cfg(any(target_os = "android", target_os = "ios"))]
                    window.focus(&this.focus, cx);
                    #[cfg(not(any(target_os = "android", target_os = "ios")))]
                    window.focus(&this.focus);
                    cx.notify();
                }),
            )
            .h(px(44.))
            .w_full()
            .px_3()
            .flex()
            .items_center()
            .overflow_hidden()
            .rounded_lg()
            .bg(p.surface2)
            .border_1()
            .border_color(if focused { p.accent } else { p.border })
            .cursor_text()
            .child(content)
    }
}
