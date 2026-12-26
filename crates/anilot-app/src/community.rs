//! «Как в Anixart»: выпадающие списки, рейтинг и списки релиза, страница комментариев с ответами
//! и голосованием, мои комментарии и коллекции.

use crate::app::{AniLotApp, Load, Screen};
use crate::social::{format_ago, Paged};
use crate::theme::{self, pal};
use anilot_core::anixart::*;
use gpui::{div, prelude::*, px, relative, rgb, AnyElement, Context, FontWeight};
use std::collections::{HashMap, HashSet};

/// Кому отвечаем: `parent` — комментарий верхнего уровня (ветка).
#[derive(Clone)]
pub struct ReplyTarget {
    pub parent: i64,
    pub profile_id: i64,
    pub login: String,
}

#[derive(Default)]
pub struct Community {
    /// Релиз, комментарии которого открыты на отдельной странице.
    pub release_id: i64,
    pub comments: Paged<Comment>,
    pub replies: HashMap<i64, Load<Vec<Comment>>>,
    pub reply_to: Option<ReplyTarget>,
    pub spoiler: bool,
    pub revealed: HashSet<i64>,
    pub sending: bool,
    /// Несколько комментариев под страницей релиза.
    pub preview: (i64, Vec<Comment>),

    pub user_comments: (i64, &'static str, Paged<Comment>),
    pub collections: (i64, Paged<Collection>),
    pub collection: (i64, Paged<Release>),
}

const COMMENT_KINDS: [(&str, &str); 3] = [("release", "К релизам"), ("collection", "К коллекциям"), ("article", "К записям")];
const LIST_COLORS: [u32; 5] = [0x43A047, 0x8E24AA, 0x1E88E5, 0xFFC107, 0xE53935];

/// Мою оценку учитываем в распределении сразу, не дожидаясь перезагрузки релиза.
pub fn apply_vote(release: &mut Release, next: i32) {
    let previous = release.my_vote;
    let mut counts = vote_counts(release);
    if (1..=5).contains(&previous) {
        counts[previous as usize - 1] = (counts[previous as usize - 1] - 1).max(0);
    }
    if (1..=5).contains(&next) {
        counts[next as usize - 1] += 1;
    }
    [release.vote_1_count, release.vote_2_count, release.vote_3_count, release.vote_4_count, release.vote_5_count] = counts;
    let total: i32 = counts.iter().sum();
    if total > 0 {
        let sum: i64 = counts.iter().enumerate().map(|(i, n)| (i as i64 + 1) * *n as i64).sum();
        release.grade = sum as f64 / total as f64;
        release.vote_count = total;
    }
    release.my_vote = next;
}

/// Переносит меня из одного списка в другой в счётчиках релиза.
pub fn apply_list_status(release: &mut Release, next: i32) {
    let previous = release.profile_list_status;
    for (status, delta) in [(previous, -1), (next, 1)] {
        let count = match status {
            1 => &mut release.watching_count,
            2 => &mut release.plan_count,
            3 => &mut release.completed_count,
            4 => &mut release.hold_on_count,
            5 => &mut release.dropped_count,
            _ => continue,
        };
        *count = (*count + delta).max(0);
    }
    release.profile_list_status = next;
}

fn vote_counts(r: &Release) -> [i32; 5] {
    [r.vote_1_count, r.vote_2_count, r.vote_3_count, r.vote_4_count, r.vote_5_count]
}

impl AniLotApp {
    // ───────────────────────── Выпадающий список ─────────────────────────

    /// Строка «название — значение ▾»; по нажатию раскрывается список вариантов.
    pub fn dropdown(
        &mut self,
        key: &'static str,
        title: &str,
        options: Vec<String>,
        selected: Option<usize>,
        cx: &mut Context<Self>,
        on_pick: impl Fn(&mut Self, usize, &mut Context<Self>) + Clone + 'static,
    ) -> AnyElement {
        let p = pal(cx);
        let open = self.open_dropdown == Some(key);
        let current = selected.and_then(|i| options.get(i).cloned()).unwrap_or_else(|| "—".into());
        let head = div()
            .id(key)
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_3()
            .rounded_xl()
            .bg(p.surface)
            .border_1()
            .border_color(if open { p.accent } else { p.border })
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.open_dropdown = if this.open_dropdown == Some(key) { None } else { Some(key) };
                cx.notify();
            }))
            .child(div().flex_1().min_w_0().font_weight(FontWeight::SEMIBOLD).child(title.to_string()))
            .child(div().text_color(p.accent).child(current))
            .child(div().text_color(p.muted).child(if open { "▴" } else { "▾" }));
        let mut col = div().flex().flex_col().gap_1().child(head);
        if open {
            let mut list = div().flex().flex_col().p_1().rounded_xl().bg(p.surface2);
            for (i, label) in options.into_iter().enumerate() {
                let pick = on_pick.clone();
                let active = selected == Some(i);
                list = list.child(
                    div()
                        .id((key, i))
                        .flex()
                        .px_3()
                        .py_2()
                        .rounded_lg()
                        .cursor_pointer()
                        .text_color(if active { p.accent } else { p.text })
                        .child(div().flex_1().child(label))
                        .child(if active { "✓" } else { "" })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_dropdown = None;
                            pick(this, i, cx);
                            cx.notify();
                        })),
                );
            }
            col = col.child(list);
        }
        col.into_any_element()
    }

    // ───────────────────────── Рейтинг и списки ─────────────────────────

    pub fn rating_block(&mut self, release: &Release, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let rid = release.id;
        let counts = vote_counts(release);
        let total: i32 = counts.iter().sum();
        let grade = if release.grade > 0.0 { format!("{:.1}", release.grade) } else { "—".into() };
        let mut bars = div().flex_1().min_w_0().flex().flex_col().gap_1();
        for star in (1..=5usize).rev() {
            let share = if total > 0 { counts[star - 1] as f32 / total as f32 } else { 0.0 };
            bars = bars.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().w(px(10.)).text_xs().text_color(p.muted).child(star.to_string()))
                    .child(div().flex_1().h(px(7.)).rounded_full().bg(p.surface2).child(div().h_full().w(relative(share)).rounded_full().bg(p.accent))),
            );
        }
        let top = div()
            .flex()
            .items_center()
            .gap_4()
            .child(
                div()
                    .min_w(px(110.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(div().text_3xl().font_weight(FontWeight::BOLD).child(grade))
                    .child(theme::muted(format!("{} голосов", release.vote_count.max(total)), &p)),
            )
            .child(bars);

        let mut card = theme::card(&p).flex().flex_col().gap_3().child(top);
        if self.is_authorized() {
            let me = self.profile_id;
            let url = match self.social.profiles.get(&me).map(|d| &d.profile) {
                Some(Load::Ready(profile)) => profile.avatar.clone(),
                Some(Load::Loading | Load::Failed(_)) => String::new(),
                _ => {
                    self.load_profile(me, cx);
                    String::new()
                }
            };
            let avatar = self.avatar(&url, 40.0, cx);
            let mut stars = div().flex_1().flex().justify_center().gap_2();
            for n in 1..=5 {
                let mine = release.my_vote;
                stars = stars.child(
                    div()
                        .id(("vote", n as usize))
                        .px_2()
                        .text_2xl()
                        .cursor_pointer()
                        .text_color(if n <= mine { p.accent } else { p.muted })
                        .child(if n <= mine { "★" } else { "☆" })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let next = if mine == n { 0 } else { n };
                            this.bg(
                                cx,
                                move |b| if next == 0 { b.client().unvote(rid) } else { b.client().vote(rid, next) }.map_err(|e| e.to_string()),
                                move |this, r, cx| match r {
                                    Ok(()) => {
                                        if let Load::Ready(rel) = &mut this.release {
                                            if rel.id == rid {
                                                apply_vote(rel, next);
                                            }
                                        }
                                    }
                                    Err(e) => this.toast(e, cx),
                                },
                            );
                        })),
                );
            }
            card = card.child(div().flex().items_center().gap_3().child(avatar).child(stars));
        } else {
            card = card.child(theme::muted("Войдите в аккаунт, чтобы поставить оценку", &p));
        }
        card.into_any_element()
    }

    pub fn list_stats_block(&self, release: &Release, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let counts = [release.watching_count, release.plan_count, release.completed_count, release.hold_on_count, release.dropped_count];
        let total = counts.iter().map(|n| *n as i64).sum::<i64>().max(1);
        let mut bar = div().flex().w_full().h(px(12.)).rounded_full().overflow_hidden().bg(p.surface2);
        for (n, color) in counts.iter().zip(LIST_COLORS) {
            bar = bar.child(div().h_full().w(relative(*n as f32 / total as f32)).bg(rgb(color)));
        }
        let mut card = theme::card(&p).flex().flex_col().gap_2().child(bar);
        for ((status, n), color) in ListStatus::LISTS.iter().zip(counts).zip(LIST_COLORS) {
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(div().size(px(10.)).rounded_full().bg(rgb(color)))
                    .child(div().flex_1().child(status.label()))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(n.to_string())),
            );
        }
        card.into_any_element()
    }

    // ───────────────────────── Комментарии ─────────────────────────

    pub fn load_comment_preview(&mut self, release_id: i64, cx: &mut Context<Self>) {
        self.community.preview = (release_id, Vec::new());
        self.bg(
            cx,
            move |b| b.client().release_comments(release_id, 0).map_err(|e| e.to_string()),
            move |this, r, _| {
                if let (true, Ok(mut page)) = (this.community.preview.0 == release_id, r) {
                    page.items.truncate(3);
                    this.community.preview.1 = page.items;
                }
            },
        );
    }

    pub fn comments_preview(&mut self, release: &Release, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let rid = release.id;
        let mut col = div().flex().flex_col().gap_2();
        if self.community.preview.0 == rid {
            for c in self.community.preview.1.clone() {
                col = col.child(theme::card(&p).child(self.comment_view(&c, None, cx)));
            }
        }
        let label = if release.comment_count > 0 { format!("Все комментарии ({})", release.comment_count) } else { "Написать комментарий".into() };
        col.child(theme::button("comments-all", label, &p, false).on_click(cx.listener(move |this, _, _, cx| this.open_comments(rid, cx))))
            .into_any_element()
    }

    pub fn open_comments(&mut self, release_id: i64, cx: &mut Context<Self>) {
        if self.community.release_id != release_id {
            self.community.release_id = release_id;
            self.community.reply_to = None;
            self.community.spoiler = false;
            self.community.revealed.clear();
            self.comment_input.update(cx, |f, cx| f.set_text("", cx));
        }
        self.reload_comments(cx);
        self.push(Screen::Comments(release_id), cx);
    }

    fn reload_comments(&mut self, cx: &mut Context<Self>) {
        self.community.comments.restart();
        self.community.replies.clear();
        self.load_comments(0, cx);
    }

    fn load_comments(&mut self, page: i32, cx: &mut Context<Self>) {
        let id = self.community.release_id;
        self.community.comments.state = Load::Loading;
        self.bg(
            cx,
            move |b| b.client().release_comments(id, page).map_err(|e| e.to_string()),
            move |this, r, _| {
                if this.community.release_id == id {
                    this.community.comments.apply(page, r);
                }
            },
        );
    }

    fn load_replies(&mut self, comment_id: i64, cx: &mut Context<Self>) {
        self.community.replies.insert(comment_id, Load::Loading);
        self.bg(
            cx,
            move |b| b.client().comment_replies(comment_id).map_err(|e| e.to_string()),
            move |this, r, _| {
                this.community.replies.insert(comment_id, r.map(Load::Ready).unwrap_or_else(Load::Failed));
            },
        );
    }

    fn vote_comment(&mut self, comment_id: i64, pressed: i64, cx: &mut Context<Self>) {
        if !self.is_authorized() {
            self.toast("Войдите в аккаунт", cx);
            return;
        }
        self.bg(
            cx,
            move |b| b.client().comment_vote(comment_id, pressed as i32).map_err(|e| e.to_string()),
            move |this, r, cx| match r {
                Ok(()) => {
                    let replies = this.community.replies.values_mut().filter_map(|l| match l {
                        Load::Ready(v) => Some(v),
                        _ => None,
                    });
                    for c in this.community.comments.items.iter_mut().chain(replies.flatten()) {
                        if c.id == comment_id {
                            (c.vote, c.vote_count) = c.toggled_vote(pressed);
                        }
                    }
                }
                Err(e) => this.toast(e, cx),
            },
        );
    }

    pub fn send_comment(&mut self, cx: &mut Context<Self>) {
        let message = self.comment_input.read(cx).text().trim().to_string();
        if message.is_empty() || self.community.sending || !self.is_authorized() {
            return;
        }
        let (id, spoiler, target) = (self.community.release_id, self.community.spoiler, self.community.reply_to.clone());
        let parent = target.as_ref().map(|t| t.parent);
        let reply_to = target.as_ref().map(|t| t.profile_id).filter(|id| *id > 0);
        self.community.sending = true;
        self.bg(
            cx,
            move |b| b.client().reply_comment(id, &message, spoiler, parent, reply_to).map_err(|e| e.to_string()),
            move |this, r, cx| {
                this.community.sending = false;
                match r {
                    Ok(()) => {
                        this.comment_input.update(cx, |f, cx| f.set_text("", cx));
                        this.community.spoiler = false;
                        this.community.reply_to = None;
                        match parent {
                            Some(parent) => this.load_replies(parent, cx),
                            None => this.reload_comments(cx),
                        }
                    }
                    Err(e) => this.toast(e, cx),
                }
            },
        );
    }

    /// Комментарий. `thread` — id ветки, если нужны «Ответить» и лайки.
    fn comment_view(&mut self, c: &Comment, thread: Option<i64>, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let author = c.profile.clone().unwrap_or_default();
        let (cid, pid) = (c.id, author.id);
        let key = cid as usize;
        let avatar = self.avatar(&author.avatar, 34.0, cx);
        let mut head = div()
            .id(("c-author", key))
            .flex()
            .items_center()
            .gap_2()
            .child(avatar)
            .child(div().font_weight(FontWeight::SEMIBOLD).child(author.login.clone()))
            .child(theme::muted(format_ago(c.timestamp), &p));
        if pid > 0 {
            head = head.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| this.open_profile(pid, cx)));
        }
        let text: AnyElement = if c.is_deleted {
            theme::muted("Комментарий удалён", &p).into_any_element()
        } else if c.is_spoiler && !self.community.revealed.contains(&cid) {
            div()
                .id(("c-spoiler", key))
                .text_sm()
                .text_color(p.accent)
                .cursor_pointer()
                .child("Спойлер — нажмите, чтобы показать")
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.community.revealed.insert(cid);
                    cx.notify();
                }))
                .into_any_element()
        } else {
            div().text_sm().child(c.message.clone()).into_any_element()
        };
        let mut col = div().flex().flex_col().gap_1().child(head).child(text);
        if let Some(parent) = thread.filter(|_| !c.is_deleted) {
            let login = author.login;
            let score = c.vote_count;
            let score_color = if score > 0 { p.success } else if score < 0 { p.danger } else { p.muted };
            col = col.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(theme::chip(("c-reply", key), "Ответить", false, &p).on_click(cx.listener(move |this, _, _, cx| {
                        if !this.is_authorized() {
                            this.toast("Войдите в аккаунт", cx);
                            return;
                        }
                        this.community.reply_to = Some(ReplyTarget { parent, profile_id: pid, login: login.clone() });
                        cx.notify();
                    })))
                    .child(div().flex_1())
                    .child(theme::chip(("c-like", key), "👍", c.vote == 1, &p).on_click(cx.listener(move |this, _, _, cx| this.vote_comment(cid, 1, cx))))
                    .child(div().font_weight(FontWeight::BOLD).text_color(score_color).child(score.to_string()))
                    .child(theme::chip(("c-dislike", key), "👎", c.vote == 2, &p).on_click(cx.listener(move |this, _, _, cx| this.vote_comment(cid, 2, cx)))),
            );
        }
        col.into_any_element()
    }

    fn composer(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        if !self.is_authorized() {
            return theme::muted("Войдите в аккаунт, чтобы писать комментарии и голосовать", &p).into_any_element();
        }
        let mut col = div().flex().flex_col().gap_2();
        if let Some(t) = &self.community.reply_to {
            col = col.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().text_sm().text_color(p.accent).child(format!("Ответ пользователю {}", t.login)))
                    .child(theme::chip("c-cancel", "✕", false, &p).on_click(cx.listener(|this, _, _, cx| {
                        this.community.reply_to = None;
                        cx.notify();
                    }))),
            );
        }
        let send = if self.community.sending { "Отправка…" } else { "Отправить" };
        col.child(self.comment_input.clone())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(theme::chip("c-spoiler-toggle", "Спойлер", self.community.spoiler, &p).on_click(cx.listener(|this, _, _, cx| {
                        this.community.spoiler = !this.community.spoiler;
                        cx.notify();
                    })))
                    .child(div().flex_1())
                    .child(theme::button("c-send", send, &p, true).on_click(cx.listener(|this, _, _, cx| this.send_comment(cx)))),
            )
            .into_any_element()
    }

    pub fn render_comments(&mut self, id: i64, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        if self.community.release_id != id {
            self.community.release_id = id;
            self.reload_comments(cx);
        }
        let mut col = div().flex().flex_col().gap_3().child(self.back_header("Комментарии", cx));
        // Поле ответа показывается прямо под веткой, на которую отвечают; новый комментарий — сверху.
        let replying = self.community.reply_to.as_ref().map(|t| t.parent);
        if replying.is_none() {
            col = col.child(theme::card(&p).child(self.composer(cx)));
        }
        for c in self.community.comments.items.clone() {
            let cid = c.id;
            let mut card = theme::card(&p).flex().flex_col().gap_2().child(self.comment_view(&c, Some(cid), cx));
            let loaded = self.community.replies.contains_key(&cid);
            if c.reply_count > 0 || loaded {
                let label = if loaded { "Скрыть ответы".to_string() } else { format!("Показать ответы ({})", c.reply_count) };
                card = card.child(div().flex().pl_8().child(theme::chip(("c-thread", cid as usize), label, false, &p).on_click(cx.listener(move |this, _, _, cx| {
                    if this.community.replies.remove(&cid).is_none() {
                        this.load_replies(cid, cx);
                    }
                    cx.notify();
                }))));
            }
            match self.community.replies.get(&cid) {
                Some(Load::Ready(list)) => {
                    for r in list.clone() {
                        card = card.child(div().pl_8().child(self.comment_view(&r, Some(cid), cx)));
                    }
                }
                Some(Load::Failed(e)) => card = card.child(self.error_box(e, cx)),
                Some(_) => card = card.child(self.loading_box(cx)),
                None => {}
            }
            if replying == Some(cid) {
                card = card.child(div().pl_8().child(self.composer(cx)));
            }
            col = col.child(card);
        }
        let paged = &self.community.comments;
        match &paged.state {
            Load::Failed(e) => col = col.child(self.error_box(e, cx)),
            Load::Loading => col = col.child(self.loading_box(cx)),
            _ if paged.items.is_empty() => col = col.child(theme::muted("Комментариев пока нет — будьте первым", &p)),
            _ if paged.more => {
                let next = paged.page + 1;
                col = col.child(theme::button("comments-more", "Показать ещё", &p, false).on_click(cx.listener(move |this, _, _, cx| this.load_comments(next, cx))));
            }
            _ => {}
        }
        col.into_any_element()
    }

    // ───────────────────────── Мои комментарии ─────────────────────────

    pub fn open_user_comments(&mut self, profile_id: i64, cx: &mut Context<Self>) {
        self.community.user_comments = (profile_id, "release", Paged::default());
        self.load_user_comments(0, cx);
        self.push(Screen::UserComments(profile_id), cx);
    }

    fn load_user_comments(&mut self, page: i32, cx: &mut Context<Self>) {
        let (id, kind) = (self.community.user_comments.0, self.community.user_comments.1);
        self.community.user_comments.2.state = Load::Loading;
        self.bg(
            cx,
            move |b| b.client().profile_comments(id, kind, page).map_err(|e| e.to_string()),
            move |this, r, _| {
                if (this.community.user_comments.0, this.community.user_comments.1) == (id, kind) {
                    this.community.user_comments.2.apply(page, r);
                }
            },
        );
    }

    pub fn render_user_comments(&mut self, _id: i64, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let mut tabs = div().flex().flex_wrap().gap_2();
        for (i, (kind, label)) in COMMENT_KINDS.into_iter().enumerate() {
            tabs = tabs.child(theme::chip(("uc-kind", i), label, self.community.user_comments.1 == kind, &p).on_click(cx.listener(move |this, _, _, cx| {
                this.community.user_comments.1 = kind;
                this.community.user_comments.2 = Paged::default();
                this.load_user_comments(0, cx);
            })));
        }
        let mut col = div().flex().flex_col().gap_3().child(self.back_header("Комментарии", cx)).child(tabs);
        for c in self.community.user_comments.2.items.clone() {
            let release = c.release.clone().map(|t| (t.id, t.title_ru));
            let collection = c.collection.clone().map(|t| (t.id, t.title));
            let article = c.article.clone().map(|t| t.id);
            let mut card = theme::card(&p).id(("uc", c.id as usize)).flex().flex_col().gap_2();
            if let Some((rid, title)) = release {
                card = card
                    .cursor_pointer()
                    .child(div().font_weight(FontWeight::BOLD).text_color(p.accent).child(format!("{title} ›")))
                    .on_click(cx.listener(move |this, _, _, cx| this.open_release(rid, cx)));
            } else if let Some((collection_id, title)) = collection {
                card = card
                    .cursor_pointer()
                    .child(div().font_weight(FontWeight::BOLD).text_color(p.accent).child(format!("{title} ›")))
                    .on_click(cx.listener(move |this, _, _, cx| this.open_collection(collection_id, cx)));
            } else if let Some(article_id) = article {
                card = card
                    .cursor_pointer()
                    .child(div().font_weight(FontWeight::BOLD).text_color(p.accent).child("Открыть запись ›"))
                    .on_click(cx.listener(move |this, _, _, cx| this.open_article(article_id, cx)));
            }
            col = col.child(card.child(self.comment_view(&c, None, cx)));
        }
        let paged = &self.community.user_comments.2;
        match &paged.state {
            Load::Failed(e) => col = col.child(self.error_box(e, cx)),
            Load::Loading => col = col.child(self.loading_box(cx)),
            _ if paged.items.is_empty() => col = col.child(theme::muted("Комментариев пока нет", &p)),
            _ if paged.more => {
                let next = paged.page + 1;
                col = col.child(theme::button("uc-more", "Показать ещё", &p, false).on_click(cx.listener(move |this, _, _, cx| this.load_user_comments(next, cx))));
            }
            _ => {}
        }
        col.into_any_element()
    }

    // ───────────────────────── Коллекции ─────────────────────────

    pub fn open_collections(&mut self, profile_id: i64, cx: &mut Context<Self>) {
        self.community.collections = (profile_id, Paged::default());
        self.load_collections(0, cx);
        self.push(Screen::Collections(profile_id), cx);
    }

    fn load_collections(&mut self, page: i32, cx: &mut Context<Self>) {
        let id = self.community.collections.0;
        self.community.collections.1.state = Load::Loading;
        self.bg(
            cx,
            move |b| b.client().profile_collections(id, page).map_err(|e| e.to_string()),
            move |this, r, _| {
                if this.community.collections.0 == id {
                    this.community.collections.1.apply(page, r);
                }
            },
        );
    }

    pub fn render_collections(&mut self, _id: i64, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let mut col = div().flex().flex_col().gap_3().child(self.back_header("Коллекции", cx));
        for c in self.community.collections.1.items.clone() {
            let cid = c.id;
            let cover = self.poster(&c.image, 144.0, 81.0, cx);
            let private = if c.is_private { " · приватная" } else { "" };
            col = col.child(
                theme::card(&p)
                    .id(("collection", cid as usize))
                    .flex()
                    .items_center()
                    .gap_3()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.open_collection(cid, cx)))
                    .child(cover)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().font_weight(FontWeight::BOLD).child(c.title.clone()))
                            .child(div().text_sm().text_color(p.muted).line_clamp(2).child(c.description.clone()))
                            .child(theme::muted(format!("{} аниме · ♥ {} · 💬 {}{private}", c.release_count, c.favorites_count, c.comment_count), &p)),
                    ),
            );
        }
        let paged = &self.community.collections.1;
        match &paged.state {
            Load::Failed(e) => col = col.child(self.error_box(e, cx)),
            Load::Loading => col = col.child(self.loading_box(cx)),
            _ if paged.items.is_empty() => col = col.child(theme::muted("Коллекций пока нет", &p)),
            _ if paged.more => {
                let next = paged.page + 1;
                col = col.child(theme::button("collections-more", "Показать ещё", &p, false).on_click(cx.listener(move |this, _, _, cx| this.load_collections(next, cx))));
            }
            _ => {}
        }
        col.into_any_element()
    }

    pub fn open_collection(&mut self, id: i64, cx: &mut Context<Self>) {
        self.community.collection = (id, Paged::default());
        self.load_collection(0, cx);
        self.push(Screen::Collection(id), cx);
    }

    fn load_collection(&mut self, page: i32, cx: &mut Context<Self>) {
        let id = self.community.collection.0;
        self.community.collection.1.state = Load::Loading;
        self.bg(
            cx,
            move |b| b.client().collection_releases(id, page).map_err(|e| e.to_string()),
            move |this, r, _| {
                if this.community.collection.0 == id {
                    this.community.collection.1.apply(page, r);
                }
            },
        );
    }

    pub fn render_collection(&mut self, _id: i64, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let mut col = div().flex().flex_col().gap_3().child(self.back_header("Коллекция", cx));
        let items = self.community.collection.1.items.clone();
        if !items.is_empty() {
            col = col.child(self.release_grid("collection-grid", &items, cx));
        }
        let paged = &self.community.collection.1;
        match &paged.state {
            Load::Failed(e) => col = col.child(self.error_box(e, cx)),
            Load::Loading => col = col.child(self.loading_box(cx)),
            _ if paged.items.is_empty() => col = col.child(theme::muted("В коллекции пока пусто", &p)),
            _ if paged.more => {
                let next = paged.page + 1;
                col = col.child(theme::button("collection-more", "Показать ещё", &p, false).on_click(cx.listener(move |this, _, _, cx| this.load_collection(next, cx))));
            }
            _ => {}
        }
        col.into_any_element()
    }

    // ───────────────────────── Счётчики закладок ─────────────────────────

    /// Сколько аниме в каждой закладке: пять списков, избранное, история.
    pub fn load_list_counts(&mut self, cx: &mut Context<Self>) {
        let me = self.profile_id;
        if me <= 0 || !self.is_authorized() {
            return;
        }
        self.bg(
            cx,
            move |b| {
                let c = b.client();
                let p = c.profile(me).ok();
                let mut counts = [None; 7];
                if let Some(p) = p {
                    let lists = [p.watching_count, p.plan_count, p.completed_count, p.hold_on_count, p.dropped_count];
                    for (slot, n) in counts.iter_mut().zip(lists) {
                        *slot = Some(n as i64);
                    }
                }
                counts[5] = c.favorites(0).ok().map(|p| p.total_count);
                counts[6] = c.history(0).ok().map(|p| p.total_count);
                counts
            },
            move |this, counts, _| {
                if this.profile_id == me {
                    this.list_counts = counts;
                }
            },
        );
    }
}
