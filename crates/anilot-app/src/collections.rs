//! Вкладка «Коллекции» (как в Anixart): общий список с сортировкой и поиском, «Мои» и «Избранные»,
//! страница коллекции с комментариями, создание и редактирование своей коллекции.
//!
//! Комментарии используют общий код `community.rs` (`CommentScope::Collection`): ответы, лайки и спойлеры.

use crate::app::{AniLotApp, Load, Screen};
use crate::social::{format_ago, Paged};
use crate::text_field::{TextField, TextFieldEvent};
use crate::theme::{self, pal};
use anilot_core::anixart::*;
use gpui::{div, prelude::*, px, AnyElement, Context, Entity, FontWeight};

/// Раздел списка коллекций.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CollectionsTab {
    All,
    Mine,
    Favorites,
}

impl CollectionsTab {
    const ALL: [(CollectionsTab, &'static str); 3] =
        [(CollectionsTab::All, "Все"), (CollectionsTab::Mine, "Мои"), (CollectionsTab::Favorites, "Избранные")];
}

/// Черновик редактируемой коллекции (название и описание лежат в полях ввода).
pub struct Editor {
    /// `None` — создаётся новая коллекция.
    pub id: Option<i64>,
    pub private: bool,
    pub releases: Vec<Release>,
    /// Идёт загрузка списка релизов редактируемой коллекции.
    pub loading: bool,
    /// Последний поисковый запрос и его результат (для добавления релизов).
    pub query: String,
    pub results: Load<Page<Release>>,
    pub saving: bool,
}

pub struct Collections {
    pub tab: CollectionsTab,
    pub sort: CollectionSort,
    /// Запрос поиска (только в разделе «Все»).
    pub query: String,
    pub list: Paged<Collection>,
    /// Номер запроса списка: ответ на устаревший запрос (сменили раздел или сортировку) отбрасывается.
    pub generation: u64,

    pub detail_id: i64,
    pub detail: Load<Collection>,
    pub releases: Paged<Release>,
    pub preview: Vec<Comment>,
    pub confirm_delete: bool,

    pub editor: Option<Editor>,

    pub search: Entity<TextField>,
    pub title: Entity<TextField>,
    pub description: Entity<TextField>,
    pub release_search: Entity<TextField>,
}

impl Collections {
    pub fn new(cx: &mut Context<AniLotApp>) -> Self {
        let search = cx.new(|cx| TextField::new(cx, "Поиск коллекций", false));
        cx.subscribe(&search, |this: &mut AniLotApp, _, ev: &TextFieldEvent, cx| {
            if matches!(ev, TextFieldEvent::Submit) {
                this.run_collection_search(cx);
            }
        })
        .detach();
        let title = cx.new(|cx| TextField::new(cx, "Название коллекции", false));
        let description = cx.new(|cx| TextField::new(cx, "Описание (необязательно)", false));
        let release_search = cx.new(|cx| TextField::new(cx, "Найти аниме, чтобы добавить", false));
        cx.subscribe(&release_search, |this: &mut AniLotApp, _, ev: &TextFieldEvent, cx| {
            if matches!(ev, TextFieldEvent::Submit) {
                this.search_editor_releases(cx);
            }
        })
        .detach();
        Self {
            tab: CollectionsTab::All,
            sort: CollectionSort::Popular,
            query: String::new(),
            list: Paged::default(),
            generation: 0,
            detail_id: 0,
            detail: Load::Idle,
            releases: Paged::default(),
            preview: Vec::new(),
            confirm_delete: false,
            editor: None,
            search,
            title,
            description,
            release_search,
        }
    }
}

impl AniLotApp {
    // ───────────────────────── Список коллекций ─────────────────────────

    pub fn open_collections_hub(&mut self, cx: &mut Context<Self>) {
        self.push(Screen::CollectionsHub, cx);
        self.reload_collections(cx);
    }

    pub fn reload_collections(&mut self, cx: &mut Context<Self>) {
        self.collections.generation += 1;
        self.collections.list.restart();
        self.load_collections_page(0, cx);
    }

    fn load_collections_page(&mut self, page: i32, cx: &mut Context<Self>) {
        let generation = self.collections.generation;
        let (tab, sort, query, me) = (self.collections.tab, self.collections.sort, self.collections.query.clone(), self.profile_id);
        if tab != CollectionsTab::All && (!self.is_authorized() || (tab == CollectionsTab::Mine && me <= 0)) {
            self.collections.list.state = Load::Ready(());
            return;
        }
        self.collections.list.state = Load::Loading;
        self.bg(
            cx,
            move |b| {
                let c = b.client();
                match tab {
                    CollectionsTab::All if !query.is_empty() => c.search_collections(&query, page),
                    CollectionsTab::All => c.collections(sort, page),
                    CollectionsTab::Mine => c.profile_collections(me, page),
                    CollectionsTab::Favorites => c.collection_favorites(page),
                }
                .map_err(|e| e.to_string())
            },
            move |this, r, _| {
                if this.collections.generation == generation {
                    this.collections.list.apply(page, r);
                }
            },
        );
    }

    fn select_collections_tab(&mut self, tab: CollectionsTab, cx: &mut Context<Self>) {
        self.collections.tab = tab;
        self.reload_collections(cx);
    }

    fn select_collections_sort(&mut self, sort: CollectionSort, cx: &mut Context<Self>) {
        self.collections.sort = sort;
        self.collections.query.clear();
        self.collections.search.update(cx, |f, cx| f.set_text("", cx));
        self.reload_collections(cx);
    }

    pub fn run_collection_search(&mut self, cx: &mut Context<Self>) {
        self.collections.tab = CollectionsTab::All;
        self.collections.query = self.collections.search.read(cx).text().trim().to_string();
        self.reload_collections(cx);
    }

    /// Карточка коллекции в списке: обложка, название, автор, описание и счётчики.
    pub fn collection_card(&mut self, key: &'static str, c: &Collection, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let cid = c.id;
        let cover = self.poster(&c.cover(), 144.0, 81.0, cx);
        let mut info = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().font_weight(FontWeight::BOLD).line_clamp(2).child(c.title.clone()));
        let author = c.author_login();
        if !author.is_empty() {
            info = info.child(theme::muted(format!("Автор: {author}"), &p));
        }
        if !c.description.trim().is_empty() {
            info = info.child(div().text_sm().text_color(p.muted).line_clamp(2).child(c.description.trim().to_string()));
        }
        let private = if c.is_private { " · 🔒 приватная" } else { "" };
        info = info.child(theme::muted(
            format!("{} аниме · ♥ {} · 💬 {}{private}", c.release_count, c.favorites_count, c.comment_count),
            &p,
        ));
        theme::card(&p)
            .id((key, cid as usize))
            .flex()
            .items_center()
            .gap_3()
            .cursor_pointer()
            .hover(move |s| s.bg(p.surface2))
            .on_click(cx.listener(move |this, _, _, cx| this.open_collection(cid, cx)))
            .child(cover)
            .child(info)
            .into_any_element()
    }

    pub fn render_collections_hub(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let authorized = self.is_authorized();
        let tab = self.collections.tab;
        let mut col = div().flex().flex_col().gap_3().child(self.back_header("Коллекции", cx));

        let mut tabs = div().flex().flex_wrap().items_center().gap_2();
        for (i, (t, label)) in CollectionsTab::ALL.into_iter().enumerate() {
            tabs = tabs.child(
                theme::chip(("collections-tab", i), label, tab == t, &p)
                    .on_click(cx.listener(move |this, _, _, cx| this.select_collections_tab(t, cx))),
            );
        }
        tabs = tabs.child(div().flex_1());
        tabs = tabs.child(
            theme::button("collection-new", "＋ Создать", &p, true).on_click(cx.listener(|this, _, _, cx| this.open_collection_editor(None, cx))),
        );
        col = col.child(tabs);

        if tab == CollectionsTab::All {
            col = col.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(self.collections.search.clone()))
                    .child(theme::button("collection-search", "Найти", &p, false).on_click(cx.listener(|this, _, _, cx| this.run_collection_search(cx)))),
            );
            let mut sorts = div().flex().flex_wrap().gap_2();
            for (i, sort) in CollectionSort::ALL.into_iter().enumerate() {
                let selected = self.collections.query.is_empty() && self.collections.sort == sort;
                sorts = sorts.child(
                    theme::chip(("collections-sort", i), sort.label(), selected, &p)
                        .on_click(cx.listener(move |this, _, _, cx| this.select_collections_sort(sort, cx))),
                );
            }
            col = col.child(sorts);
        } else if !authorized {
            col = col.child(theme::muted("Войдите в аккаунт, чтобы видеть свои и избранные коллекции", &p));
        }

        for c in self.collections.list.items.clone() {
            col = col.child(self.collection_card("collection-card", &c, cx));
        }
        let paged = &self.collections.list;
        let empty_text = match tab {
            CollectionsTab::All => Some("Коллекции не найдены"),
            CollectionsTab::Mine if authorized => Some("У вас пока нет коллекций — создайте первую"),
            CollectionsTab::Favorites if authorized => Some("В избранном пока пусто"),
            _ => None,
        };
        match &paged.state {
            Load::Failed(e) => {
                let e = e.clone();
                col = col.child(self.error_box(&e, cx)).child(
                    theme::button("collections-retry", "↻ Повторить", &p, true).on_click(cx.listener(|this, _, _, cx| this.reload_collections(cx))),
                );
            }
            Load::Loading | Load::Idle => col = col.child(self.loading_box(cx)),
            _ if paged.items.is_empty() => {
                if let Some(text) = empty_text {
                    col = col.child(theme::muted(text, &p));
                }
            }
            _ if paged.more => {
                let next = paged.page + 1;
                col = col.child(
                    theme::button("collections-hub-more", "Показать ещё", &p, false)
                        .on_click(cx.listener(move |this, _, _, cx| this.load_collections_page(next, cx))),
                );
            }
            _ => {}
        }
        col.into_any_element()
    }

    // ───────────────────────── Страница коллекции ─────────────────────────

    pub fn open_collection(&mut self, id: i64, cx: &mut Context<Self>) {
        self.load_collection_all(id, cx);
        self.push(Screen::Collection(id), cx);
    }

    /// Загружает описание, релизы и несколько последних комментариев заново.
    fn load_collection_all(&mut self, id: i64, cx: &mut Context<Self>) {
        let c = &mut self.collections;
        c.detail_id = id;
        c.detail = Load::Loading;
        c.releases = Paged::default();
        c.preview.clear();
        c.confirm_delete = false;
        self.bg(
            cx,
            move |b| b.client().collection(id).map_err(|e| e.to_string()),
            move |this, r, _| {
                if this.collections.detail_id == id {
                    this.collections.detail = r.map(Load::Ready).unwrap_or_else(Load::Failed);
                }
            },
        );
        self.load_collection_releases(0, cx);
        self.load_collection_preview(cx);
    }

    fn load_collection_releases(&mut self, page: i32, cx: &mut Context<Self>) {
        let id = self.collections.detail_id;
        self.collections.releases.state = Load::Loading;
        self.bg(
            cx,
            move |b| b.client().collection_releases(id, page).map_err(|e| e.to_string()),
            move |this, r, _| {
                if this.collections.detail_id == id {
                    this.collections.releases.apply(page, r);
                }
            },
        );
    }

    fn load_collection_preview(&mut self, cx: &mut Context<Self>) {
        let id = self.collections.detail_id;
        self.bg(
            cx,
            move |b| b.client().collection_comments(id, 0).map_err(|e| e.to_string()),
            move |this, r, _| {
                if let (true, Ok(mut page)) = (this.collections.detail_id == id, r) {
                    page.items.truncate(3);
                    this.collections.preview = page.items;
                }
            },
        );
    }

    /// Вызывается после отправки комментария к коллекции: обновляет счётчик и превью на её странице.
    pub fn collection_comment_added(&mut self, id: i64, cx: &mut Context<Self>) {
        if self.collections.detail_id != id {
            return;
        }
        if let Load::Ready(c) = &mut self.collections.detail {
            c.comment_count += 1;
        }
        self.load_collection_preview(cx);
    }

    fn is_my_collection(&self, c: &Collection) -> bool {
        c.creator.as_ref().is_some_and(|u| u.is_me || (self.profile_id > 0 && u.id == self.profile_id))
    }

    fn toggle_collection_favorite(&mut self, cx: &mut Context<Self>) {
        if !self.is_authorized() {
            self.toast("Войдите в аккаунт", cx);
            return;
        }
        let id = self.collections.detail_id;
        let Load::Ready(c) = &mut self.collections.detail else { return };
        let add = !c.is_favorite;
        c.is_favorite = add;
        c.favorites_count = (c.favorites_count + if add { 1 } else { -1 }).max(0);
        self.bg(
            cx,
            move |b| {
                let client = b.client();
                if add { client.collection_favorite_add(id) } else { client.collection_favorite_remove(id) }.map_err(|e| e.to_string())
            },
            move |this, r, cx| {
                if let Err(e) = r {
                    if this.collections.detail_id == id {
                        if let Load::Ready(c) = &mut this.collections.detail {
                            c.is_favorite = !add;
                            c.favorites_count = (c.favorites_count + if add { -1 } else { 1 }).max(0);
                        }
                    }
                    this.toast(e, cx);
                }
            },
        );
    }

    fn delete_collection(&mut self, cx: &mut Context<Self>) {
        let id = self.collections.detail_id;
        self.collections.confirm_delete = false;
        self.bg(
            cx,
            move |b| b.client().collection_delete(id).map_err(|e| e.to_string()),
            move |this, r, cx| match r {
                Ok(()) => {
                    if matches!(this.stack.last(), Some(Screen::Collection(open)) if *open == id) {
                        this.pop(cx);
                    }
                    this.toast("Коллекция удалена", cx);
                    this.reload_collections(cx);
                }
                Err(e) => this.toast(e, cx),
            },
        );
    }

    pub fn render_collection(&mut self, id: i64, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        if self.collections.detail_id != id {
            self.load_collection_all(id, cx);
        }
        let mut col = div().flex().flex_col().gap_3().child(self.back_header("Коллекция", cx));
        let c = match &self.collections.detail {
            Load::Ready(c) => c.clone(),
            Load::Failed(e) => {
                let e = e.clone();
                return col
                    .child(self.error_box(&e, cx))
                    .child(
                        theme::button("collection-retry", "↻ Повторить", &p, true)
                            .on_click(cx.listener(move |this, _, _, cx| this.load_collection_all(id, cx))),
                    )
                    .into_any_element();
            }
            _ => return col.child(self.loading_box(cx)).into_any_element(),
        };
        let mine = self.is_my_collection(&c);

        // Шапка: обложка и сведения.
        let cover = self.poster(&c.cover(), 288.0, 162.0, cx);
        let mut info = div()
            .flex_1()
            .min_w(px(240.))
            .flex()
            .flex_col()
            .gap_2()
            .child(div().text_xl().font_weight(FontWeight::BOLD).child(c.title.clone()));
        if let Some(author) = c.creator.clone().filter(|a| a.id > 0) {
            let aid = author.id;
            let avatar = self.avatar(&author.avatar, 28.0, cx);
            info = info.child(
                div()
                    .id("collection-author")
                    .flex()
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.open_profile(aid, cx)))
                    .child(avatar)
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(author.login.clone())),
            );
        }
        if !c.description.trim().is_empty() {
            info = info.child(div().text_sm().child(c.description.trim().to_string()));
        }
        let updated = format_ago(if c.last_update_date > 0 { c.last_update_date } else { c.creation_date });
        let mut meta = format!("{} аниме · ♥ {} · 💬 {}", c.release_count, c.favorites_count, c.comment_count);
        if c.is_private {
            meta.push_str(" · 🔒 приватная");
        }
        if !updated.is_empty() {
            meta.push_str(&format!(" · обновлена {updated}"));
        }
        info = info.child(theme::muted(meta, &p));

        let mut actions = div().flex().flex_wrap().items_center().gap_2();
        if !mine {
            let label = if c.is_favorite { "♥ В избранном" } else { "♡ В избранное" };
            actions = actions.child(
                theme::chip("collection-fav", label, c.is_favorite, &p).on_click(cx.listener(|this, _, _, cx| this.toggle_collection_favorite(cx))),
            );
        } else {
            actions = actions.child(
                theme::chip("collection-edit", "✎ Редактировать", false, &p)
                    .on_click(cx.listener(move |this, _, _, cx| this.open_collection_editor(Some(id), cx))),
            );
            if self.collections.confirm_delete {
                actions = actions
                    .child(theme::muted("Удалить коллекцию?", &p))
                    .child(theme::chip("collection-del-yes", "Да, удалить", true, &p).on_click(cx.listener(|this, _, _, cx| this.delete_collection(cx))))
                    .child(theme::chip("collection-del-no", "Отмена", false, &p).on_click(cx.listener(|this, _, _, cx| {
                        this.collections.confirm_delete = false;
                        cx.notify();
                    })));
            } else {
                actions = actions.child(theme::chip("collection-del", "🗑 Удалить", false, &p).on_click(cx.listener(|this, _, _, cx| {
                    this.collections.confirm_delete = true;
                    cx.notify();
                })));
            }
        }
        info = info.child(actions);
        col = col.child(theme::card(&p).flex().flex_wrap().gap_4().child(cover).child(info));

        // Релизы коллекции.
        col = col.child(theme::section("Аниме в коллекции", &p));
        let items = self.collections.releases.items.clone();
        if !items.is_empty() {
            col = col.child(self.release_grid("collection-grid", &items, cx));
        }
        let paged = &self.collections.releases;
        match &paged.state {
            Load::Failed(e) => {
                let e = e.clone();
                col = col.child(self.error_box(&e, cx));
            }
            Load::Loading => col = col.child(self.loading_box(cx)),
            _ if paged.items.is_empty() => col = col.child(theme::muted("В коллекции пока пусто", &p)),
            _ if paged.more => {
                let next = paged.page + 1;
                col = col.child(
                    theme::button("collection-more", "Показать ещё", &p, false)
                        .on_click(cx.listener(move |this, _, _, cx| this.load_collection_releases(next, cx))),
                );
            }
            _ => {}
        }

        // Комментарии: последние три и переход к полной странице с полем ввода.
        col = col.child(theme::section(format!("Комментарии ({})", c.comment_count), &p));
        for comment in self.collections.preview.clone() {
            col = col.child(theme::card(&p).child(self.comment_view(&comment, None, cx)));
        }
        let label = if c.comment_count > 0 { format!("Все комментарии ({})", c.comment_count) } else { "Написать комментарий".to_string() };
        col = col.child(
            theme::button("collection-comments", label, &p, c.comment_count == 0)
                .on_click(cx.listener(move |this, _, _, cx| this.open_collection_comments(id, cx))),
        );
        col.into_any_element()
    }

    // ───────────────────────── Создание и редактирование ─────────────────────────

    /// `None` — новая коллекция, `Some(id)` — правка своей.
    pub fn open_collection_editor(&mut self, id: Option<i64>, cx: &mut Context<Self>) {
        if !self.is_authorized() {
            self.toast("Войдите в аккаунт, чтобы создавать коллекции", cx);
            return;
        }
        let (mut title, mut description, mut private) = (String::new(), String::new(), false);
        if let (Some(id), Load::Ready(c)) = (id, &self.collections.detail) {
            if c.id == id {
                (title, description, private) = (c.title.clone(), c.description.clone(), c.is_private);
            }
        }
        self.collections.title.update(cx, |f, cx| f.set_text(&title, cx));
        self.collections.description.update(cx, |f, cx| f.set_text(&description, cx));
        self.collections.release_search.update(cx, |f, cx| f.set_text("", cx));
        self.collections.editor = Some(Editor {
            id,
            private,
            releases: Vec::new(),
            loading: id.is_some(),
            query: String::new(),
            results: Load::Idle,
            saving: false,
        });
        if let Some(id) = id {
            self.bg(
                cx,
                move |b| b.client().my_collection_releases(id).map_err(|e| e.to_string()),
                move |this, r, cx| {
                    let failed = match this.collections.editor.as_mut().filter(|e| e.id == Some(id)) {
                        Some(ed) => {
                            ed.loading = false;
                            match r {
                                Ok(list) => {
                                    ed.releases = list;
                                    None
                                }
                                Err(e) => Some(e),
                            }
                        }
                        None => None,
                    };
                    if let Some(e) = failed {
                        this.toast(e, cx);
                    }
                },
            );
        }
        self.push(Screen::CollectionEditor(id), cx);
    }

    pub fn search_editor_releases(&mut self, cx: &mut Context<Self>) {
        let query = self.collections.release_search.read(cx).text().trim().to_string();
        if query.is_empty() {
            return;
        }
        let Some(ed) = self.collections.editor.as_mut() else { return };
        ed.query = query.clone();
        ed.results = Load::Loading;
        self.bg(
            cx,
            {
                let q = query.clone();
                move |b| b.client().search_releases(&q, 0).map_err(|e| e.to_string())
            },
            move |this, r, _| {
                if let Some(ed) = this.collections.editor.as_mut().filter(|e| e.query == query) {
                    ed.results = r.map(Load::Ready).unwrap_or_else(Load::Failed);
                }
            },
        );
    }

    fn save_collection(&mut self, cx: &mut Context<Self>) {
        let title = self.collections.title.read(cx).text().trim().to_string();
        let description = self.collections.description.read(cx).text().trim().to_string();
        let (saving, ids, id, private) = match self.collections.editor.as_ref() {
            Some(ed) => (ed.saving, ed.releases.iter().map(|r| r.id).collect::<Vec<i64>>(), ed.id, ed.private),
            None => return,
        };
        if saving {
            return;
        }
        if title.is_empty() {
            self.toast("Введите название коллекции", cx);
            return;
        }
        if ids.is_empty() {
            self.toast("Добавьте в коллекцию хотя бы одно аниме", cx);
            return;
        }
        if let Some(ed) = self.collections.editor.as_mut() {
            ed.saving = true;
        }
        self.bg(
            cx,
            move |b| {
                let c = b.client();
                match id {
                    Some(id) => c.collection_edit(id, &title, &description, private, &ids),
                    None => c.collection_create(&title, &description, private, &ids),
                }
                .map_err(|e| e.to_string())
            },
            move |this, r, cx| {
                if let Some(ed) = this.collections.editor.as_mut() {
                    ed.saving = false;
                }
                match r {
                    Ok(saved) => {
                        this.collections.editor = None;
                        if matches!(this.stack.last(), Some(Screen::CollectionEditor(_))) {
                            this.pop(cx);
                        }
                        this.reload_collections(cx);
                        match id {
                            Some(id) => {
                                this.toast("Коллекция сохранена", cx);
                                if this.collections.detail_id == id {
                                    this.load_collection_all(id, cx);
                                }
                            }
                            None => {
                                this.toast("Коллекция создана", cx);
                                if saved.id > 0 {
                                    this.open_collection(saved.id, cx);
                                }
                            }
                        }
                    }
                    Err(e) => this.toast(e, cx),
                }
            },
        );
    }

    /// Строка релиза (постер, название, год и жанры) для редактора; справа дописывается кнопка.
    fn release_line(&mut self, r: &Release, cx: &mut Context<Self>) -> gpui::Div {
        let p = pal(cx);
        let poster = self.poster(&r.image, 44.0, 62.0, cx);
        let name = if r.title_ru.is_empty() { r.title_original.clone() } else { r.title_ru.clone() };
        let sub = [r.year.clone(), r.genres.clone()].into_iter().filter(|s| !s.trim().is_empty()).collect::<Vec<_>>().join(" · ");
        div().flex().items_center().gap_3().child(poster).child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().font_weight(FontWeight::SEMIBOLD).truncate().child(name))
                .child(div().text_xs().text_color(p.muted).truncate().child(sub)),
        )
    }

    pub fn render_collection_editor(&mut self, id: Option<i64>, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let heading = if id.is_some() { "Редактирование коллекции" } else { "Новая коллекция" };
        let mut col = div().flex().flex_col().gap_3().child(self.back_header(heading, cx));
        let (private, saving, loading, releases, results, searching) = match self.collections.editor.as_ref() {
            Some(ed) => {
                let results = match &ed.results {
                    Load::Ready(page) => Some(Ok(page.items.clone())),
                    Load::Failed(e) => Some(Err(e.clone())),
                    _ => None,
                };
                (ed.private, ed.saving, ed.loading, ed.releases.clone(), results, matches!(ed.results, Load::Loading))
            }
            None => return col.child(self.loading_box(cx)).into_any_element(),
        };

        let toggle = theme::chip("ce-private", if private { "🔒 Приватная" } else { "🌐 Публичная" }, private, &p).on_click(cx.listener(|this, _, _, cx| {
            if let Some(ed) = this.collections.editor.as_mut() {
                ed.private = !ed.private;
            }
            cx.notify();
        }));
        col = col.child(
            theme::card(&p)
                .flex()
                .flex_col()
                .gap_2()
                .child(theme::section("Название", &p))
                .child(self.collections.title.clone())
                .child(theme::section("Описание", &p))
                .child(self.collections.description.clone())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .pt_2()
                        .child(toggle)
                        .child(theme::muted("Приватную коллекцию видите только вы", &p)),
                ),
        );

        // Добавленные релизы.
        col = col.child(theme::section(format!("Аниме в коллекции ({})", releases.len()), &p));
        if loading {
            col = col.child(self.loading_box(cx));
        } else if releases.is_empty() {
            col = col.child(theme::muted("Пока ничего не добавлено — найдите аниме ниже", &p));
        }
        for (i, r) in releases.iter().enumerate() {
            let remove = theme::chip(("ce-remove", i), "✕ Убрать", false, &p).on_click(cx.listener(move |this, _, _, cx| {
                if let Some(ed) = this.collections.editor.as_mut() {
                    if i < ed.releases.len() {
                        ed.releases.remove(i);
                    }
                }
                cx.notify();
            }));
            let line = self.release_line(r, cx);
            col = col.child(theme::card(&p).child(line.child(remove)));
        }

        // Поиск аниме для добавления.
        col = col.child(theme::section("Добавить аниме", &p)).child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().flex_1().min_w_0().child(self.collections.release_search.clone()))
                .child(theme::button("ce-search", "Найти", &p, false).on_click(cx.listener(|this, _, _, cx| this.search_editor_releases(cx)))),
        );
        if searching {
            col = col.child(self.loading_box(cx));
        }
        match results {
            Some(Err(e)) => col = col.child(self.error_box(&e, cx)),
            Some(Ok(found)) => {
                if found.is_empty() {
                    col = col.child(theme::muted("Ничего не найдено", &p));
                }
                for (i, r) in found.into_iter().enumerate().take(20) {
                    let already = releases.iter().any(|x| x.id == r.id);
                    let action = if already {
                        theme::chip(("ce-add", i), "✓ Добавлено", true, &p)
                    } else {
                        let added = r.clone();
                        theme::chip(("ce-add", i), "＋ Добавить", false, &p).on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(ed) = this.collections.editor.as_mut() {
                                if !ed.releases.iter().any(|x| x.id == added.id) {
                                    ed.releases.push(added.clone());
                                }
                            }
                            cx.notify();
                        }))
                    };
                    let line = self.release_line(&r, cx);
                    col = col.child(theme::card(&p).child(line.child(action)));
                }
            }
            None => {}
        }

        let label = match (saving, id.is_some()) {
            (true, _) => "Сохранение…",
            (false, true) => "Сохранить",
            (false, false) => "Создать коллекцию",
        };
        col = col.child(theme::button("ce-save", label, &p, true).on_click(cx.listener(|this, _, _, cx| this.save_collection(cx))));
        col.into_any_element()
    }
}
