//! Вкладки: главная, расписание, поиск, закладки, загрузки; галерея и вход.

use crate::app::*;
use crate::backend::{format_size, format_time};
use crate::theme::{self, pal};
use anilot_core::anixart::*;
use anilot_core::{download, settings};
use gpui::{div, prelude::*, px, AnyElement, Context};

impl AniLotApp {
    pub fn render_screen(&mut self, screen: Screen, cx: &mut Context<Self>) -> AnyElement {
        match screen {
            Screen::Release(id) => self.render_release(id, cx),
            Screen::Watch(id) => self.render_watch(id, cx),
            Screen::Player => self.render_player(cx),
            Screen::Comments(id) => self.render_comments(id, cx),
            Screen::Videos(id) => self.render_videos(id, cx),
            Screen::Gallery { urls, index } => self.render_gallery(urls, index, cx),
            Screen::Auth => self.render_auth(cx),
            Screen::Shikimori => self.render_shikimori(cx),
            Screen::Appearance => self.render_appearance(cx),
            Screen::PlaybackSettings => self.render_playback_settings(cx),
        }
    }

    pub fn render_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        match self.tab {
            Tab::Home => self.render_home(cx),
            Tab::Schedule => self.render_schedule(cx),
            Tab::Search => self.render_search(cx),
            Tab::Lists => self.render_lists(cx),
            Tab::Downloads => self.render_downloads(cx),
            Tab::Settings => self.render_settings(cx),
        }
    }

    fn render_home(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let mut col = div().flex().flex_col().gap_2();
        col = col.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(theme::heading("AniLot", &p))
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(theme::button("random", "🎲 Случайное", &p, false).on_click(cx.listener(|this, _, _, cx| {
                            this.bg(
                                cx,
                                |b| b.client().random_release().map_err(|e| e.to_string()),
                                |this, r, cx| match r {
                                    Ok(rel) => this.open_release(rel.id, cx),
                                    Err(e) => this.toast(e, cx),
                                },
                            );
                        })))
                        .child(theme::button("reload", "⟳", &p, false).on_click(cx.listener(|this, _, _, cx| this.load_home(cx)))),
                ),
        );

        col = col.child(theme::section("Сейчас смотрят", &p));
        match &self.home_watching {
            Load::Ready(page) => {
                let items = page.items.clone();
                col = col.child(self.strip("watching", &items, cx));
            }
            Load::Failed(e) => {
                let e = e.clone();
                col = col.child(self.error_box(&e, cx)).child(
                    theme::button("home-retry", "↻ Повторить", &p, true).on_click(cx.listener(|this, _, _, cx| this.load_home(cx))),
                )
            }
            _ => col = col.child(self.loading_box(cx)),
        }

        col = col.child(theme::section("Рекомендации", &p));
        match &self.home_recs {
            Load::Ready(page) if page.items.is_empty() => {
                col = col.child(theme::muted("Рекомендаций пока нет — оцените несколько тайтлов или добавьте их в закладки.", &p));
            }
            Load::Ready(page) => {
                let items = page.items.clone();
                col = col.child(self.strip("recs", &items, cx));
            }
            Load::Failed(e) => {
                let e = e.clone();
                col = col.child(self.error_box(&e, cx)).child(
                    theme::button("recs-retry", "↻ Повторить", &p, false).on_click(cx.listener(|this, _, _, cx| this.load_home(cx))),
                )
            }
            Load::Loading => col = col.child(self.loading_box(cx)),
            Load::Idle => {
                col = col.child(theme::muted("Войдите в аккаунт Anixart, чтобы видеть персональные рекомендации.", &p)).child(
                    theme::button("home-login", "Войти", &p, true).on_click(cx.listener(|this, _, _, cx| this.push(Screen::Auth, cx))),
                )
            }
        }
        col.into_any_element()
    }

    fn render_schedule(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let mut col = div().flex().flex_col().gap_3().child(theme::heading("Расписание", &p));
        match &self.schedule {
            Load::Ready(schedule) => {
                let day = self.schedule_day.min(schedule.days.len().saturating_sub(1));
                let mut chips = div().flex().flex_wrap().gap_2();
                for (i, (label, items)) in schedule.days.iter().enumerate() {
                    chips = chips.child(
                        theme::chip(("day", i), format!("{} ({})", &label[..label.char_indices().nth(2).map(|(i, _)| i).unwrap_or(label.len())], items.len()), i == day, &p)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.schedule_day = i;
                                cx.notify();
                            })),
                    );
                }
                col = col.child(chips);
                let items = schedule.days.get(day).map(|d| d.1.clone()).unwrap_or_default();
                for (i, r) in items.iter().enumerate() {
                    col = col.child(self.release_row("sched", i, r, cx));
                }
            }
            Load::Failed(e) => col = col.child(self.error_box(e, cx)),
            _ => {
                col = col.child(self.loading_box(cx));
                if matches!(self.schedule, Load::Idle) {
                    self.load_schedule(cx);
                }
            }
        }
        col.into_any_element()
    }

    fn render_search(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let mut col = div().flex().flex_col().gap_3().child(theme::heading("Поиск", &p));
        col = col.child(
            div()
                .flex()
                .gap_2()
                .child(div().flex_1().child(self.search_field.clone()))
                .child(theme::button("do-search", "Найти", &p, true).on_click(cx.listener(|this, _, _, cx| this.run_search(true, cx)))),
        );
        match &self.search_results {
            Load::Idle => {
                let history = settings::search_history(&self.backend.storage);
                if !history.is_empty() {
                    col = col.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(theme::section("История поиска", &p))
                            .child(theme::chip("clear-history", "Очистить", false, &p).on_click(cx.listener(|this, _, _, cx| {
                                settings::clear_search_history(&this.backend.storage);
                                cx.notify();
                            }))),
                    );
                    let mut chips = div().flex().flex_wrap().gap_2();
                    for (i, q) in history.iter().enumerate() {
                        let query = q.clone();
                        chips = chips.child(theme::chip(("hist", i), q.clone(), false, &p).on_click(cx.listener(move |this, _, _, cx| {
                            this.search_field.update(cx, |f, cx| f.set_text(&query, cx));
                            this.run_search(true, cx);
                        })));
                    }
                    col = col.child(chips);
                }
            }
            Load::Loading => col = col.child(self.loading_box(cx)),
            Load::Failed(e) => col = col.child(self.error_box(e, cx)),
            Load::Ready(page) => {
                let (items, has_next, total) = (page.items.clone(), page.has_next(), page.total_count);
                if items.is_empty() {
                    col = col.child(theme::muted("Ничего не найдено", &p));
                } else if total > 0 {
                    col = col.child(theme::muted(format!("Найдено: {total}"), &p));
                }
                for (i, r) in items.iter().enumerate() {
                    col = col.child(self.release_row("found", i, r, cx));
                }
                if has_next {
                    col = col.child(theme::button("more-search", "Показать ещё", &p, false).on_click(cx.listener(|this, _, _, cx| this.run_search(false, cx))));
                }
            }
        }
        col.into_any_element()
    }

    fn render_lists(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let mut col = div().flex().flex_col().gap_3().child(theme::heading("Закладки", &p));
        if !self.is_authorized() {
            return col
                .child(theme::muted("Списки доступны после входа в аккаунт Anixart.", &p))
                .child(theme::button("lists-login", "Войти", &p, true).on_click(cx.listener(|this, _, _, cx| this.push(Screen::Auth, cx))))
                .into_any_element();
        }
        let mut chips = div().flex().flex_wrap().gap_2();
        let mut sources: Vec<(String, ListSource)> =
            ListStatus::LISTS.iter().map(|s| (s.label().to_string(), ListSource::Status(*s))).collect();
        sources.push(("Избранное".into(), ListSource::Favorites));
        sources.push(("История".into(), ListSource::History));
        for (i, (label, src)) in sources.into_iter().enumerate() {
            chips = chips.child(theme::chip(("src", i), label, self.list_source == src, &p).on_click(cx.listener(move |this, _, _, cx| this.load_list(src, 0, cx))));
        }
        col = col.child(chips);
        match &self.list {
            Load::Ready(page) => {
                let (items, has_next) = (page.items.clone(), page.has_next());
                if items.is_empty() {
                    col = col.child(theme::muted("Список пуст", &p));
                }
                for (i, r) in items.iter().enumerate() {
                    col = col.child(self.release_row("list", i, r, cx));
                }
                if has_next {
                    col = col.child(theme::button("more-list", "Показать ещё", &p, false).on_click(cx.listener(|this, _, _, cx| {
                        let (s, n) = (this.list_source, this.list_page + 1);
                        this.load_list(s, n, cx)
                    })));
                }
            }
            Load::Failed(e) => col = col.child(self.error_box(e, cx)),
            _ => col = col.child(self.loading_box(cx)),
        }
        col.into_any_element()
    }

    fn render_downloads(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let groups = download::grouped(&self.backend.storage);
        let total = download::total_size(&self.backend.storage);
        let mut col = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(theme::heading("Загрузки", &p))
            .child(theme::muted(format!("Занято: {}", format_size(total)), &p));
        if groups.is_empty() {
            col = col.child(theme::muted("Скачанных серий пока нет. Загрузить серию можно на экране воспроизведения.", &p));
        }
        for (gi, (title, items)) in groups.into_iter().enumerate() {
            let first = items.first().cloned();
            let poster = first.as_ref().map(|d| d.image.clone()).unwrap_or_default();
            let poster = self.poster(&poster, 56.0, 80.0, cx);
            let mut block = div().flex().flex_col().gap_2().child(
                div().flex().gap_3().items_center().child(poster).child(
                    div().flex().flex_col().child(div().font_weight(gpui::FontWeight::BOLD).child(title)).child(theme::muted(format!("{} эп.", items.len()), &p)),
                ),
            );
            for (ei, item) in items.into_iter().enumerate() {
                let play_item = item.clone();
                let del_item = item.clone();
                block = block.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().flex_1().child(format!("{} · {}", item.episode_name, format_size(item.size))))
                        .child(theme::chip(("dl-play", gi * 1000 + ei), "▶ Смотреть", true, &p).on_click(cx.listener(move |this, _, _, cx| this.play_downloaded(play_item.clone(), cx))))
                        .child(theme::chip(("dl-del", gi * 1000 + ei), "Удалить", false, &p).on_click(cx.listener(move |this, _, _, cx| {
                            download::remove(&this.backend.storage, &del_item);
                            cx.notify();
                        }))),
                );
            }
            col = col.child(theme::card(&p).child(block));
        }
        col.into_any_element()
    }

    fn render_gallery(&mut self, urls: Vec<String>, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let n = urls.len().max(1);
        let url = urls.get(index).cloned().unwrap_or_default();
        let picture = self.poster(&url, 640.0, 400.0, cx);
        let (u_prev, u_next, u_copy) = (urls.clone(), urls.clone(), url.clone());
        let u_open = url.clone();
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(self.back_header(&format!("Галерея · {}/{}", index + 1, n), cx))
            .child(div().flex().justify_center().child(picture))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .justify_center()
                    .child(theme::button("g-prev", "‹", &p, false).on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(Screen::Gallery { urls, index }) = this.stack.last_mut() {
                            *urls = u_prev.clone();
                            *index = (*index + u_prev.len() - 1) % u_prev.len().max(1);
                        }
                        cx.notify();
                    })))
                    .child(theme::button("g-next", "›", &p, false).on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(Screen::Gallery { urls, index }) = this.stack.last_mut() {
                            *urls = u_next.clone();
                            *index = (*index + 1) % u_next.len().max(1);
                        }
                        cx.notify();
                    })))
                    .child(theme::button("g-copy", "Копировать ссылку", &p, false).on_click(cx.listener(move |this, _, _, cx| {
                        crate::host::copy_text(cx, &u_copy.clone());
                        this.toast("Ссылка скопирована", cx);
                    })))
                    .child(theme::button("g-open", "Открыть", &p, false).on_click(cx.listener(move |_, _, _, cx| crate::host::open_url(cx, &u_open)))),
            )
            .into_any_element()
    }

    fn render_auth(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let mut col = div()
            .flex()
            .flex_col()
            .gap_3()
            .max_w(px(480.))
            .child(self.back_header("Вход в Anixart", cx))
            .child(theme::muted("Войдите в аккаунт Anixart: закладки, история, оценки и синхронизация с Shikimori работают только после входа.", &p))
            .child(self.auth_login.clone())
            .child(self.auth_password.clone());
        if let Some(e) = &self.auth_error {
            col = col.child(self.error_box(e, cx));
        }
        col = col.child(
            theme::button("auth-go", if self.auth_busy { "Входим…" } else { "Войти" }, &p, true)
                .on_click(cx.listener(|this, _, _, cx| this.sign_in(cx))),
        );
        col = col.child(theme::muted("Регистрация и восстановление пароля — на сайте Anixart.", &p));
        col.into_any_element()
    }
}

pub fn watched_label(secs: f64) -> String {
    if secs > 5.0 { format!("Продолжить с {}", format_time(secs)) } else { "Смотреть сначала".into() }
}
