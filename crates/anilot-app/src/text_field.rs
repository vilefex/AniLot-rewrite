//! Однострочное поле ввода для GPUI.
//!
//! Поле регистрирует в окне настоящий обработчик ввода (`EntityInputHandler`). Благодаря этому:
//! * на Android/iOS при фокусе открывается экранная клавиатура, а набранный текст (в том числе
//!   «составной» ввод Gboard и других клавиатур) попадает именно в это поле;
//! * на ПК работает системный ввод и IME;
//! * поддерживаются курсор, выделение, вставка из буфера и стрелки.
//!
//! Раньше поле слушало только `on_key_down` — а экранная клавиатура так не открывается и
//! клавиш не присылает, поэтому на телефоне ввести логин или поисковый запрос было невозможно.

use crate::host;
use crate::theme::pal;
use gpui::{
    canvas, div, prelude::*, px, App, Bounds, ClipboardItem, Context, ElementId, ElementInputHandler,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, KeyDownEvent, MouseButton, Pixels,
    Point, SharedString, UTF16Selection, Window,
};
use std::ops::Range;

pub enum TextFieldEvent {
    Submit,
    Changed,
}

pub struct TextField {
    focus: FocusHandle,
    text: String,
    /// Выделение в байтах UTF-8; курсор — это `end`.
    selected: Range<usize>,
    /// Текст, который клавиатура ещё «собирает» (подчёркнутый фрагмент).
    marked: Option<Range<usize>>,
    placeholder: SharedString,
    secret: bool,
}

impl EventEmitter<TextFieldEvent> for TextField {}

impl Focusable for TextField {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// Смещение в UTF-16 → смещение в байтах (с округлением до границы символа).
fn utf16_to_byte(s: &str, offset: usize) -> usize {
    let mut units = 0;
    for (i, ch) in s.char_indices() {
        if units >= offset {
            return i;
        }
        units += ch.len_utf16();
    }
    s.len()
}

fn byte_to_utf16(s: &str, offset: usize) -> usize {
    s[..floor_boundary(s, offset)].encode_utf16().count()
}

fn floor_boundary(s: &str, mut i: usize) -> usize {
    i = i.min(s.len());
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

impl TextField {
    pub fn new(cx: &mut Context<Self>, placeholder: &str, secret: bool) -> Self {
        Self {
            focus: cx.focus_handle(),
            text: String::new(),
            selected: 0..0,
            marked: None,
            placeholder: placeholder.to_string().into(),
            secret,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.text = text.to_string();
        self.selected = self.text.len()..self.text.len();
        self.marked = None;
        cx.notify();
    }

    fn caret(&self) -> usize {
        self.selected.end.min(self.text.len())
    }

    fn range_from_utf16(&self, r: &Range<usize>) -> Range<usize> {
        utf16_to_byte(&self.text, r.start)..utf16_to_byte(&self.text, r.end)
    }

    fn range_to_utf16(&self, r: &Range<usize>) -> Range<usize> {
        byte_to_utf16(&self.text, r.start)..byte_to_utf16(&self.text, r.end)
    }

    fn move_to(&mut self, pos: usize, extend: bool, cx: &mut Context<Self>) {
        let pos = floor_boundary(&self.text, pos);
        self.selected = if extend { self.selected.start.min(pos)..self.selected.start.max(pos) } else { pos..pos };
        cx.notify();
    }

    fn prev_boundary(&self, from: usize) -> usize {
        self.text[..floor_boundary(&self.text, from)].char_indices().next_back().map(|(i, _)| i).unwrap_or(0)
    }

    fn next_boundary(&self, from: usize) -> usize {
        let from = floor_boundary(&self.text, from);
        self.text[from..].chars().next().map(|c| from + c.len_utf8()).unwrap_or(self.text.len())
    }

    /// Заменяет `range` на `new_text`. Перевод строки (Enter на экранной клавиатуре) = «Отправить».
    fn apply(
        &mut self,
        range: Range<usize>,
        new_text: &str,
        mark: bool,
        new_sel_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let submit = new_text.contains(['\n', '\r']);
        let clean: String = new_text.chars().filter(|c| !matches!(c, '\n' | '\r')).collect();
        let start = floor_boundary(&self.text, range.start.min(range.end));
        let end = floor_boundary(&self.text, range.end.max(range.start));
        self.text.replace_range(start..end, &clean);
        let inserted_end = start + clean.len();
        self.marked = if mark && !clean.is_empty() { Some(start..inserted_end) } else { None };
        self.selected = match new_sel_utf16 {
            Some(r) if mark => {
                let a = start + utf16_to_byte(&clean, r.start);
                let b = start + utf16_to_byte(&clean, r.end);
                a.min(b)..a.max(b)
            }
            _ => inserted_end..inserted_end,
        };
        cx.emit(TextFieldEvent::Changed);
        if submit {
            cx.emit(TextFieldEvent::Submit);
            self.leave(window, cx);
        }
        cx.notify();
    }

    /// Снимает фокус и прячет клавиатуру.
    fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        host::set_input_active(false);
        blur(window, cx);
        host::hide_keyboard();
    }

    fn delete_selection_or(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let range = if self.selected.start != self.selected.end {
            self.selected.clone()
        } else if back {
            self.prev_boundary(self.caret())..self.caret()
        } else {
            self.caret()..self.next_boundary(self.caret())
        };
        if range.start != range.end {
            self.apply(range, "", false, None, window, cx);
        }
    }

    fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &ev.keystroke;
        let command = k.modifiers.control || k.modifiers.platform;
        let shift = k.modifiers.shift;
        let mut handled = true;
        match k.key.as_str() {
            "backspace" => self.delete_selection_or(true, window, cx),
            "delete" => self.delete_selection_or(false, window, cx),
            "left" => {
                let to = if self.selected.start != self.selected.end && !shift { self.selected.start } else { self.prev_boundary(self.caret()) };
                self.move_to(to, shift, cx)
            }
            "right" => {
                let to = if self.selected.start != self.selected.end && !shift { self.selected.end } else { self.next_boundary(self.caret()) };
                self.move_to(to, shift, cx)
            }
            "home" => self.move_to(0, shift, cx),
            "end" => self.move_to(self.text.len(), shift, cx),
            "enter" => {
                cx.emit(TextFieldEvent::Submit);
                self.leave(window, cx);
            }
            "escape" => self.leave(window, cx),
            "a" if command => self.selected = 0..self.text.len(),
            "v" if command => {
                if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
                    let range = self.selected.clone();
                    let line = text.lines().next().unwrap_or_default().to_string();
                    self.apply(range, &line, false, None, window, cx);
                }
            }
            "c" if command => {
                if self.selected.start != self.selected.end && !self.secret {
                    cx.write_to_clipboard(ClipboardItem::new_string(self.text[self.selected.clone()].to_string()));
                }
            }
            "x" if command => {
                if self.selected.start != self.selected.end && !self.secret {
                    cx.write_to_clipboard(ClipboardItem::new_string(self.text[self.selected.clone()].to_string()));
                    self.delete_selection_or(true, window, cx);
                }
            }
            _ => handled = false,
        }
        if handled {
            // Иначе GPUI после этого ещё раз «вставит» символ клавиши в обработчик ввода.
            cx.stop_propagation();
        }
        cx.notify();
    }
}

#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) fn blur(window: &mut Window, cx: &mut App) {
    window.blur(cx);
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub(crate) fn blur(window: &mut Window, _cx: &mut App) {
    window.blur();
}

/// Снимает фокус с любого поля и прячет экранную клавиатуру (нажатие мимо поля, «Готово», прокрутка).
pub(crate) fn dismiss_keyboard(window: &mut Window, cx: &mut App) {
    host::set_input_active(false);
    blur(window, cx);
    host::hide_keyboard();
}

#[cfg(any(target_os = "android", target_os = "ios"))]
fn focus(handle: &FocusHandle, window: &mut Window, cx: &mut App) {
    window.focus(handle, cx);
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn focus(handle: &FocusHandle, window: &mut Window, _cx: &mut App) {
    window.focus(handle);
}

impl EntityInputHandler for TextField {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let r = self.range_from_utf16(&range);
        *adjusted = Some(self.range_to_utf16(&r));
        Some(self.text[r].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: self.range_to_utf16(&self.selected), reversed: false })
    }

    fn marked_text_range(&self, _window: &mut Window, _cx: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|r| self.range_to_utf16(r))
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        self.marked = None;
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selected.clone());
        self.apply(range, text, false, None, window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new_text: &str,
        new_selected_range: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selected.clone());
        self.apply(range, new_text, true, new_selected_range, window, cx);
    }

    fn bounds_for_range(
        &mut self,
        _range: Range<usize>,
        element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(element_bounds)
    }

    fn character_index_for_point(
        &mut self,
        _point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        Some(byte_to_utf16(&self.text, self.text.len()))
    }
}

impl gpui::Render for TextField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = pal(cx);
        let focused = self.focus.is_focused(window);
        let secret = self.secret;
        let mask = move |s: &str| -> String { if secret { "•".repeat(s.chars().count()) } else { s.to_string() } };
        let caret = floor_boundary(&self.text, self.caret());
        let (before, after) = self.text.split_at(caret);
        let (before, after) = (mask(before), mask(after));

        let content = if self.text.is_empty() && !focused {
            div().text_color(p.muted).truncate().child(self.placeholder.clone())
        } else {
            let mut row = div().flex().items_center().text_color(p.text).whitespace_nowrap().child(before);
            if focused {
                row = row.child(div().w(px(2.)).h(px(20.)).mx_px().rounded_sm().bg(p.accent));
            }
            row.child(after)
        };

        let entity = cx.entity();
        let handle = self.focus.clone();
        let height = if host::is_mobile() { 48. } else { 40. };

        div()
            .id(ElementId::from(("text-field", cx.entity_id().as_u64() as usize)))
            .relative()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    focus(&this.focus, window, cx);
                    host::set_input_active(true);
                    // Если клавиатуру смахнули, а поле осталось в фокусе — вернём её по касанию.
                    host::show_keyboard();
                    // Касание внутри поля не должно доходить до корня, который прячет клавиатуру.
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .h(px(height))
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
            // Невидимый слой: при отрисовке регистрирует обработчик ввода для этого поля.
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        window.handle_input(&handle, ElementInputHandler::new(bounds, entity.clone()), cx);
                    },
                )
                .absolute()
                .size_full(),
            )
    }
}
