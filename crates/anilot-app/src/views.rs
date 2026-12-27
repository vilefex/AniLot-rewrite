//! Вкладки: главная, расписание, поиск, закладки, загрузки; галерея и вход.

use crate::app::*;
use crate::app::chrono_weekday;
use crate::backend::{format_size, format_time};
use crate::theme::{self, pal};
use anilot_core::anixart::*;
use anilot_core::{download, settings};
use gpui::{div, prelude::*, px, rgb, AnyElement, App, Context, Rgba, SharedString};

impl AniLotApp {
    pub fn render_screen(&mut self, screen: Screen, cx: &mut Context<Self>) -> AnyElement {
        match screen {
            Screen::Release(id) => self.render_release(id, cx),
            Screen::Watch(id) => self.render_watch(id, cx),
            Screen::Player => self.render_player(cx),
            Screen::Video => self.render_video(cx),
            Screen::Comments(id) => self.render_comments(id, cx),
            Screen::Episodes(id) => self.render_episodes(id, cx),
            Screen::UserComments(id) => self.render_user_comments(id, cx),
            Screen::Collections(id) => self.render_collections(id, cx),
            Screen::Collection(id) => self.render_collection(id, cx),
            Screen::CollectionsHub => self.render_collections_hub(cx),
            Screen::CollectionEditor(id) => self.render_collection_editor(id, cx),
            Screen::CollectionComments(id) => self.render_collection_comments(id, cx),
            Screen::Videos(id) => self.render_videos(id, cx),
            Screen::Gallery { urls, index } => self.render_gallery(urls, index, cx),
            Screen::Article(id) => self.render_article(id, cx),
            Screen::Channel(id) => self.render_channel(id, cx),
            Screen::Profile(id) => self.render_profile(id, cx),
            Screen::Friends(id) => self.render_friends(id, cx),
            Screen::Auth => self.render_auth(cx),
            Screen::Catalog => self.render_catalog(cx),
            Screen::SettingsAccount => self.render_settings_account(cx),
            Screen::Appearance => self.render_appearance(cx),
            Screen::PlaybackSettings => self.render_playback_settings(cx),
            Screen::SettingsDownloads => self.render_settings_downloads(cx),
            Screen::Shikimori => self.render_shikimori(cx),
            Screen::SettingsNetwork => self.render_settings_network(cx),
            Screen::SettingsTorrents => self.render_settings_torrents(cx),
            Screen::SettingsAbout => self.render_settings_about(cx),
        }
    }

    pub fn render_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        match self.tab {
            Tab::Home => self.render_home(cx),
            Tab::Feed => self.render_feed(cx),
            Tab::Profile => self.render_profile_tab(cx),
            Tab::Schedule => self.render_schedule(cx),
            Tab::Search => self.render_search(cx),
            Tab::Lists => self.render_lists(cx),
            Tab::Downloads => self.render_downloads(cx),
            Tab::Settings => self.render_settings(cx),
        }
    }

    // ───────────────────────── Главная ─────────────────────────

    /// Серая «заготовка» ленты постеров, пока данные грузятся.
    fn skeleton_strip(&self, cx: &App) -> AnyElement {
        let p = pal(cx);
        // Те же размеры, что у готовой ленты, — блок не «прыгает», когда приходят данные.
        let (cols, pw, ph) = self.poster_dims();
        let mut row = div().flex().gap_3().pb_2().overflow_hidden();
        if !crate::host::is_mobile() {
            row = row.gap_4();
        }
        for _ in 0..cols.min(if crate::host::is_mobile() { 6 } else { 12 }) {
            row = row.child(
                div()
                    .w(px(pw))
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().w(px(pw)).h(px(ph)).rounded_lg().bg(p.surface2))
                    .child(div().w(px(pw * 0.78)).h(px(12.)).rounded_md().bg(p.surface2))
                    .child(div().w(px(pw * 0.48)).h(px(10.)).rounded_md().bg(p.surface)),
            );
        }
        row.into_any_element()
    }

    /// Заголовок блока главной: акцентная полоска, название и ссылка «Все ›».
    fn home_header(&mut self, id: &'static str, title: &str, more: Option<HomeMore>, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let mut row = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .pt_3()
            .pb_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .child(div().w(px(4.)).h(px(18.)).flex_shrink_0().rounded_full().bg(p.accent))
                    .child(div().text_lg().font_weight(gpui::FontWeight::BOLD).truncate().child(title.to_string())),
            );
        if let Some(more) = more {
            row = row.child(
                div()
                    .id(SharedString::from(format!("{id}-more")))
                    .flex_shrink_0()
                    .px_2()
                    .py_1()
                    .rounded_full()
                    .text_sm()
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(p.accent)
                    .cursor_pointer()
                    .hover(move |s| s.bg(p.surface2))
                    .child("Все ›")
                    .on_click(cx.listener(move |this, _, _, cx| match more {
                        HomeMore::Catalog(kind) => this.open_catalog(kind, cx),
                        HomeMore::Schedule => this.select_tab(Tab::Schedule, cx),
                    })),
            );
        }
        row.into_any_element()
    }

    /// Блок главной: заголовок + лента. `optional` — при ошибке или пустом ответе блок скрывается.
    fn home_block(
        &mut self,
        id: &'static str,
        title: &str,
        feed: Feed,
        more: Option<HomeMore>,
        optional: bool,
        empty_hint: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let p = pal(cx);
        let header = self.home_header(id, title, more, cx);
        let block = div().flex().flex_col().gap_1().child(header);
        match feed {
            Feed::Loading => Some(block.child(self.skeleton_strip(cx)).into_any_element()),
            Feed::Items(items) => Some(block.child(self.strip(id, &items, cx)).into_any_element()),
            Feed::Empty => match empty_hint {
                Some(hint) if !optional => Some(block.child(theme::muted(hint.to_string(), &p)).into_any_element()),
                _ => None,
            },
            Feed::Failed(e) if !optional => Some(
                block
                    .child(self.error_box(&e, cx))
                    .child(
                        div().flex().child(
                            theme::chip(SharedString::from(format!("{id}-retry")), "↻ Повторить", false, &p)
                                .on_click(cx.listener(|this, _, _, cx| this.load_home(cx))),
                        ),
                    )
                    .into_any_element(),
            ),
            Feed::Failed(_) => None,
        }
    }

    /// Быстрые переходы: популярное, расписание, случайное, каталог, коллекции.
    fn home_tiles(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let tile = |id: &'static str, icon: &'static str, label: &'static str| {
            div()
                .id(id)
                .flex_1()
                .min_w_0()
                .h(px(70.))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_1()
                .rounded_xl()
                .bg(p.surface)
                .border_1()
                .border_color(p.border)
                .cursor_pointer()
                .hover(move |s| s.bg(p.surface2))
                .child(div().text_xl().child(icon))
                .child(div().text_xs().font_weight(gpui::FontWeight::MEDIUM).text_color(p.muted).truncate().child(label))
        };
        div()
            .flex()
            .gap_2()
            .child(tile("tile-popular", "🔥", "Популярное").on_click(cx.listener(|this, _, _, cx| this.open_catalog(Catalog::Popular, cx))))
            .child(tile("tile-schedule", "📅", "Расписание").on_click(cx.listener(|this, _, _, cx| this.select_tab(Tab::Schedule, cx))))
            .child(tile("tile-random", "🎲", "Случайное").on_click(cx.listener(|this, _, _, cx| {
                this.bg(
                    cx,
                    |b| b.client().random_release().map_err(|e| e.to_string()),
                    |this, r, cx| match r {
                        Ok(rel) => this.open_release(rel.id, cx),
                        Err(e) => this.toast(e, cx),
                    },
                );
            })))
            .child(tile("tile-catalog", "📚", "Каталог").on_click(cx.listener(|this, _, _, cx| this.open_catalog(Catalog::Ongoing, cx))))
            .child(tile("tile-collections", "🗂", "Коллекции").on_click(cx.listener(|this, _, _, cx| this.open_collections_hub(cx))))
            .into_any_element()
    }

    /// Баннеры «Обзор»: широкие карточки с подписью.
    fn home_banners(&mut self, items: &[Interesting], cx: &mut Context<Self>) -> AnyElement {
        let mobile = crate::host::is_mobile();
        // ПК: баннеры делят ширину поровну и не требуют горизонтальной прокрутки.
        let (bw, bh, limit) = if mobile {
            (300.0, 168.0, usize::MAX)
        } else {
            let gap = 16.0;
            let w = self.content_w.max(320.0);
            let cols = (((w + gap) / (380.0 + gap)).floor() as usize).clamp(1, 5);
            let bw = ((w - gap * (cols as f32 - 1.0)) / cols as f32).floor();
            (bw, (bw * 0.53).round(), cols)
        };
        let mut row = if mobile {
            theme::lock_axis(div().id("banners").flex().gap_3().overflow_x_scroll().pb_2())
        } else {
            div().id("banners").flex().gap_4().pb_2()
        };
        for (i, it) in items.iter().take(limit).enumerate() {
            let Some(rid) = it.release_id() else { continue };
            let picture = self.poster(&it.image, bw, bh, cx);
            let mut caption = div()
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .px_3()
                .py_2()
                .flex()
                .flex_col()
                .bg(Rgba { a: 0.66, ..rgb(0x000000) })
                .child(div().font_weight(gpui::FontWeight::BOLD).text_color(rgb(0xFFFFFF)).truncate().child(it.title.clone()));
            if !it.description.trim().is_empty() {
                caption = caption.child(div().text_xs().text_color(rgb(0xDDDDE4)).line_clamp(2).child(it.description.trim().to_string()));
            }
            row = row.child(
                div()
                    .id(("banner", i))
                    .relative()
                    .w(px(bw))
                    .h(px(bh))
                    .flex_shrink_0()
                    .rounded_xl()
                    .overflow_hidden()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.open_release(rid, cx)))
                    .child(picture)
                    .child(caption),
            );
        }
        row.into_any_element()
    }

    fn render_home(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let mut col = div().flex().flex_col().gap_1();
        col = col.child(
            div()
                .flex()
                .items_center()
                .justify_end()
                .pb_2()
                .child(theme::button("reload", "⟳", &p, false).on_click(cx.listener(|this, _, _, cx| this.load_home(cx)))),
        );
        col = col.child(self.home_tiles(cx));

        // Обзор — баннеры «Интересное»; блок необязательный и пропадает при ошибке сервера.
        match &self.home_interesting {
            Load::Ready(items) if items.iter().any(|i| i.release_id().is_some()) => {
                let items = items.clone();
                let header = self.home_header("overview", "Обзор", None, cx);
                col = col.child(header).child(self.home_banners(&items, cx));
            }
            Load::Loading => {
                let header = self.home_header("overview", "Обзор", None, cx);
                let (bw, bh) = if crate::host::is_mobile() { (300.0, 168.0) } else { (380.0, 200.0) };
                col = col.child(header).child(div().w(px(bw)).h(px(bh)).rounded_xl().bg(p.surface2));
            }
            _ => {}
        }

        // Рекомендовано
        if self.is_authorized() {
            let feed = Feed::of(&self.home_recs);
            let hint = "Рекомендаций пока нет — оцените несколько тайтлов или добавьте их в закладки.";
            if let Some(el) = self.home_block("recs", "Рекомендовано", feed, None, false, Some(hint), cx) {
                col = col.child(el);
            }
        } else {
            let header = self.home_header("recs", "Рекомендовано", None, cx);
            col = col.child(header).child(
                theme::card(&p)
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(div().flex_1().min_w_0().child(theme::muted("Войдите в аккаунт Anixart, чтобы видеть персональные рекомендации.", &p)))
                    .child(theme::button("home-login", "Войти", &p, true).flex_shrink_0().on_click(cx.listener(|this, _, _, cx| this.push(Screen::Auth, cx)))),
            );
        }

        // Онгоинги → сегодня в эфире → анонсы → вышедшее → популярное
        let row_feed = |this: &Self, kind: Catalog| this.home_rows.get(&kind).map(Feed::of).unwrap_or(Feed::Loading);
        let feed = row_feed(self, Catalog::Ongoing);
        if let Some(el) = self.home_block("ongoing", "Онгоинги", feed, Some(HomeMore::Catalog(Catalog::Ongoing)), false, None, cx) {
            col = col.child(el);
        }

        let today = match &self.schedule {
            Load::Ready(sch) => {
                let items = sch.days.get(chrono_weekday()).map(|d| d.1.clone()).unwrap_or_default();
                if items.is_empty() { Feed::Empty } else { Feed::Items(items) }
            }
            Load::Failed(e) => Feed::Failed(e.clone()),
            _ => Feed::Loading,
        };
        if let Some(el) = self.home_block("today", "Сегодня в эфире", today, Some(HomeMore::Schedule), true, None, cx) {
            col = col.child(el);
        }

        for (id, title, kind) in [
            ("announced", "Анонсы", Catalog::Announced),
            ("finished", "Вышедшее", Catalog::Finished),
            ("popular", "Популярное", Catalog::Popular),
        ] {
            let feed = row_feed(self, kind);
            if let Some(el) = self.home_block(id, title, feed, Some(HomeMore::Catalog(kind)), false, None, cx) {
                col = col.child(el);
            }
        }

        let feed = Feed::of(&self.home_discussing);
        if let Some(el) = self.home_block("discussing", "Обсуждаемое", feed, None, true, None, cx) {
            col = col.child(el);
        }
        let feed = Feed::of(&self.home_watching);
        if let Some(el) = self.home_block("watching", "Сейчас смотрят", feed, None, false, None, cx) {
            col = col.child(el);
        }
        col.into_any_element()
    }

    // ───────────────────────── Каталог ─────────────────────────

    fn render_catalog(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let mut col = div().flex().flex_col().gap_3().child(self.back_header("Каталог", cx));
        let mut chips = div().flex().flex_wrap().gap_2();
        for (i, kind) in Catalog::ALL.into_iter().enumerate() {
            chips = chips.child(
                theme::chip(("catalog-kind", i), kind.label(), self.catalog_kind == kind, &p)
                    .on_click(cx.listener(move |this, _, _, cx| this.load_catalog(kind, 0, cx))),
            );
        }
        col = col.child(chips);
        match &self.catalog {
            Load::Ready(page) => {
                let (items, has_next) = (page.items.clone(), page.has_next());
                if items.is_empty() {
                    col = col.child(theme::muted("Здесь пока пусто", &p));
                }
                if !items.is_empty() {
                    col = col.child(self.release_grid("catalog", &items, cx));
                }
                if has_next {
                    col = col.child(theme::button("more-catalog", "Показать ещё", &p, false).on_click(cx.listener(|this, _, _, cx| {
                        let (k, n) = (this.catalog_kind, this.catalog_page + 1);
                        this.load_catalog(k, n, cx)
                    })));
                }
            }
            Load::Failed(e) => {
                let e = e.clone();
                col = col.child(self.error_box(&e, cx)).child(
                    theme::button("catalog-retry", "↻ Повторить", &p, true).on_click(cx.listener(|this, _, _, cx| {
                        let k = this.catalog_kind;
                        this.load_catalog(k, 0, cx)
                    })),
                );
            }
            _ => col = col.child(self.loading_box(cx)),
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
                if !items.is_empty() {
                    col = col.child(self.release_grid("sched", &items, cx));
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
                if !items.is_empty() {
                    col = col.child(self.release_grid("found", &items, cx));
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
            let label = match self.list_counts.get(i).copied().flatten() {
                Some(n) => format!("{label} · {n}"),
                None => label,
            };
            chips = chips.child(theme::chip(("src", i), label, self.list_source == src, &p).on_click(cx.listener(move |this, _, _, cx| this.load_list(src, 0, cx))));
        }
        col = col.child(chips);
        match &self.list {
            Load::Ready(page) => {
                let (items, has_next) = (page.items.clone(), page.has_next());
                if items.is_empty() {
                    col = col.child(theme::muted("Список пуст", &p));
                }
                if !items.is_empty() {
                    col = col.child(self.release_grid("list", &items, cx));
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
        // Список лежит в памяти (обновляется при загрузке/удалении) — диск при отрисовке не трогаем.
        let groups = download::group(self.downloaded.clone());
        let total: u64 = self.downloaded.iter().map(|d| d.size).sum();
        let active = self.render_active_downloads(cx);
        let mut col = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(theme::heading("Загрузки", &p))
            .child(theme::muted(format!("Занято: {}", format_size(total)), &p));
        if !active.is_empty() {
            col = col.child(theme::section(format!("Идёт загрузка ({})", active.len()), &p));
            for card in active {
                col = col.child(card);
            }
            if !groups.is_empty() {
                col = col.child(theme::section("Скачано", &p));
            }
        }
        if groups.is_empty() && !self.has_jobs() {
            col = col.child(theme::muted("Скачанных серий пока нет. Загрузить серию можно из списка серий (кнопка ⇩) или на экране воспроизведения.", &p));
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
                let folder_item = item.clone();
                block = block.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().flex_1().min_w_0().child(format!("{} · {}", item.episode_name, format_size(item.size))))
                        .child(theme::chip(("dl-play", gi * 1000 + ei), "▶ Смотреть", true, &p).on_click(cx.listener(move |this, _, _, cx| this.play_downloaded(play_item.clone(), cx))))
                        .children((!crate::host::is_mobile()).then(|| {
                            let dir = std::path::Path::new(&folder_item.path).parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
                            theme::chip(("dl-dir", gi * 1000 + ei), "Папка", false, &p).on_click(cx.listener(move |_, _, _, cx| crate::host::open_url(cx, &crate::playback::file_url(&dir))))
                        }))
                        .child(theme::chip(("dl-del", gi * 1000 + ei), "Удалить", false, &p).on_click(cx.listener(move |this, _, _, cx| this.remove_downloaded(&del_item, cx)))),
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
            .w_full()
            .max_w(px(480.))
            .mx_auto()
            .child(self.back_header("Вход в Anixart", cx));

        // Запомненные аккаунты: достаточно нажать на нужный.
        let accounts = self.saved_accounts.clone();
        if !accounts.is_empty() {
            col = col.child(theme::section("Сохранённые аккаунты", &p));
            for (i, acc) in accounts.into_iter().enumerate() {
                let (login_in, login_del) = (acc.login.clone(), acc.login.clone());
                let initial = acc.display_name().chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
                col = col.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .p_2()
                        .rounded_xl()
                        .bg(p.surface)
                        .border_1()
                        .border_color(p.border)
                        .child(
                            div()
                                .id(("saved-acc", i))
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap_3()
                                .p_1()
                                .rounded_lg()
                                .cursor_pointer()
                                .hover(move |s| s.bg(p.surface2))
                                .on_click(cx.listener(move |this, _, _, cx| this.sign_in_saved(&login_in, cx)))
                                .child(crate::settings_ui::avatar(&initial, 40., &p))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .child(div().font_weight(gpui::FontWeight::SEMIBOLD).truncate().child(acc.display_name().to_string()))
                                        .child(theme::muted(if self.auth_busy { "Входим…" } else { "Нажмите, чтобы войти" }, &p)),
                                ),
                        )
                        .child(
                            theme::chip(("saved-del", i), "Забыть", false, &p)
                                .on_click(cx.listener(move |this, _, _, cx| this.forget_saved(&login_del, cx))),
                        ),
                );
            }
            col = col.child(theme::muted("или войдите с другим аккаунтом", &p));
        } else {
            col = col.child(theme::muted("Войдите в аккаунт Anixart: закладки, история, оценки и синхронизация с Shikimori работают только после входа.", &p));
        }

        col = col.child(self.auth_login.clone()).child(self.auth_password.clone());
        let remember = self.settings.remember_password;
        col = col.child(self.toggle_row("t-remember-auth", "Запомнить пароль на этом устройстве", remember, cx, |t| t.settings.remember_password = !t.settings.remember_password));
        if let Some(e) = &self.auth_error {
            col = col.child(self.error_box(e, cx));
        }
        if crate::host::has_password_manager() {
            col = col.child(
                theme::button("auth-pm", "🔑 Из менеджера паролей", &p, false)
                    .on_click(cx.listener(|this, _, _, cx| this.pick_from_password_manager(cx))),
            );
        }
        col = col.child(
            theme::button("auth-go", if self.auth_busy { "Входим…" } else { "Войти" }, &p, true)
                .on_click(cx.listener(|this, _, _, cx| this.sign_in(cx))),
        );
        col = col.child(theme::muted("Регистрация и восстановление пароля — на сайте Anixart.", &p));
        col.into_any_element()
    }
}

/// Куда ведёт ссылка «Все ›» в заголовке блока главной.
#[derive(Clone, Copy)]
pub enum HomeMore {
    Catalog(Catalog),
    Schedule,
}

/// Состояние ленты для отрисовки блока главной.
pub enum Feed {
    Loading,
    Empty,
    Failed(String),
    Items(Vec<Release>),
}

impl Feed {
    pub fn of(load: &Load<Page<Release>>) -> Feed {
        match load {
            Load::Ready(page) if page.items.is_empty() => Feed::Empty,
            Load::Ready(page) => Feed::Items(page.items.clone()),
            Load::Failed(e) => Feed::Failed(e.clone()),
            Load::Idle | Load::Loading => Feed::Loading,
        }
    }
}

pub fn watched_label(secs: f64) -> String {
    if secs > 5.0 { format!("Продолжить с {}", format_time(secs)) } else { "Смотреть сначала".into() }
}
