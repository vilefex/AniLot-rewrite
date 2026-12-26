//! Лента Anixart (статьи каналов) и профили — свой и чужие, как в iOS-оригинале AniLot:
//! * вкладка «Лента»: «Подписки» / «Новое», карточки статей, экран статьи с комментариями, экран канала;
//! * вкладка «Профиль» и экран профиля любого пользователя: статистика, друзья, списки, оценки, история.

use crate::app::{AniLotApp, Load, Screen, Tab};
use crate::host;
use crate::theme::{self, pal};
use anilot_core::anixart::*;
use gpui::{div, prelude::*, px, AnyElement, Context, Focusable, FontWeight};
use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

// ───────────────────────── Состояние ─────────────────────────

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FeedMode {
    /// Статьи каналов, на которые подписан пользователь.
    Subscriptions,
    /// Свежие статьи всех каналов.
    Latest,
}

/// Постраничный список с состоянием загрузки.
pub struct Paged<T> {
    pub items: Vec<T>,
    pub page: i32,
    pub more: bool,
    pub state: Load<()>,
}

impl<T> Default for Paged<T> {
    fn default() -> Self {
        Self { items: Vec::new(), page: 0, more: false, state: Load::Idle }
    }
}

impl<T> Paged<T> {
    /// Начать загрузку с первой страницы.
    pub fn restart(&mut self) {
        self.items.clear();
        self.page = 0;
        self.more = false;
        self.state = Load::Loading;
    }

    /// Применить ответ сервера для страницы `index`.
    pub fn apply(&mut self, index: i32, result: Result<Page<T>, String>) {
        match result {
            Ok(page) => {
                if index == 0 {
                    self.items.clear();
                }
                self.more = page.has_next() || (page.total_pages == 0 && !page.items.is_empty());
                self.page = index;
                self.items.extend(page.items);
                self.state = Load::Ready(());
            }
            Err(e) => self.state = Load::Failed(e),
        }
    }

    pub fn is_loading(&self) -> bool {
        matches!(self.state, Load::Loading)
    }
}

/// Что показано в нижней части профиля.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ProfileList {
    Status(ListStatus),
    Votes,
}

pub struct ProfileData {
    pub profile: Load<Profile>,
    pub which: ProfileList,
    pub list: Paged<Release>,
    /// Идёт запрос дружбы (кнопка недоступна).
    pub busy: bool,
}

impl Default for ProfileData {
    fn default() -> Self {
        Self { profile: Load::Idle, which: ProfileList::Status(ListStatus::Watching), list: Paged::default(), busy: false }
    }
}

/// Форма комментария к посту: одна на приложение, привязана к одной статье.
#[derive(Default)]
pub struct ArticleComposer {
    /// Статья, к которой относится черновик.
    pub article: i64,
    /// Форма раскрыта под карточкой в ленте / канале.
    pub open: bool,
    pub sending: bool,
}

pub struct Social {
    pub composer: ArticleComposer,
    /// Поиск пользователей на экране «Друзья»: запрос и найденное.
    pub people: (String, Paged<Profile>),
    pub feed_mode: FeedMode,
    pub feed: Paged<Article>,
    pub article: (i64, Load<Article>),
    pub article_comments: (i64, Paged<Comment>),
    pub channel: (i64, Load<Channel>),
    pub channel_articles: Paged<Article>,
    pub profiles: HashMap<i64, ProfileData>,
    pub friends: HashMap<i64, Paged<Profile>>,
}

impl Default for Social {
    fn default() -> Self {
        Self {
            composer: ArticleComposer::default(),
            people: (String::new(), Paged::default()),
            feed_mode: FeedMode::Latest,
            feed: Paged::default(),
            article: (0, Load::Idle),
            article_comments: (0, Paged::default()),
            channel: (0, Load::Idle),
            channel_articles: Paged::default(),
            profiles: HashMap::new(),
            friends: HashMap::new(),
        }
    }
}

// ───────────────────────── Форматирование ─────────────────────────

fn now_secs() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Дата `дд.мм.гггг` по Unix-времени (алгоритм «civil from days», без внешних зависимостей).
pub fn format_date(ts: i64) -> String {
    let days = ts.div_euclid(86_400) + 719_468;
    let era = days.div_euclid(146_097);
    let doe = days.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year + 1 } else { year };
    format!("{day:02}.{month:02}.{year}")
}

/// «5 мин. назад», «3 ч. назад», «2 дн. назад» или дата.
pub fn format_ago(ts: i64) -> String {
    if ts <= 0 {
        return String::new();
    }
    let d = (now_secs() - ts).max(0);
    match d {
        0..=59 => "только что".into(),
        60..=3599 => format!("{} мин. назад", d / 60),
        3600..=86_399 => format!("{} ч. назад", d / 3600),
        86_400..=2_591_999 => format!("{} дн. назад", d / 86_400),
        _ => format_date(ts),
    }
}

/// «12 д. 5 ч.» из секунд просмотра.
pub fn format_watch_time(secs: i64) -> String {
    let (days, hours, mins) = (secs / 86_400, (secs / 3600) % 24, (secs / 60) % 60);
    match (days, hours) {
        (0, 0) => format!("{mins} мин."),
        (0, h) => format!("{h} ч. {mins} мин."),
        (d, h) => format!("{d} д. {h} ч."),
    }
}

// ───────────────────────── Загрузка данных ─────────────────────────

impl AniLotApp {
    pub fn load_feed(&mut self, page: i32, cx: &mut Context<Self>) {
        let mode = self.social.feed_mode;
        if page == 0 {
            self.social.feed.restart();
        } else {
            self.social.feed.state = Load::Loading;
        }
        self.bg(
            cx,
            move |b| {
                let c = b.client();
                match mode {
                    FeedMode::Subscriptions => c.feed(page, None),
                    FeedMode::Latest => c.feed_latest(page),
                }
                .map_err(|e| e.to_string())
            },
            move |this, r, _| {
                if this.social.feed_mode == mode {
                    this.social.feed.apply(page, r);
                }
            },
        );
    }

    pub fn set_feed_mode(&mut self, mode: FeedMode, cx: &mut Context<Self>) {
        if mode == FeedMode::Subscriptions && !self.is_authorized() {
            self.toast("Лента подписок доступна после входа в аккаунт", cx);
            self.push(Screen::Auth, cx);
            return;
        }
        self.social.feed_mode = mode;
        self.load_feed(0, cx);
    }

    pub fn open_article(&mut self, id: i64, cx: &mut Context<Self>) {
        self.push(Screen::Article(id), cx);
        self.load_article(id, cx);
    }

    fn load_article(&mut self, id: i64, cx: &mut Context<Self>) {
        self.social.article = (id, Load::Loading);
        self.social.article_comments = (id, Paged { state: Load::Loading, ..Paged::default() });
        self.bg(
            cx,
            move |b| b.client().article(id).map_err(|e| e.to_string()),
            move |this, r, _| {
                if this.social.article.0 == id {
                    this.social.article.1 = r.map(Load::Ready).unwrap_or_else(Load::Failed);
                }
            },
        );
        self.load_article_comments(id, 0, cx);
    }

    fn load_article_comments(&mut self, id: i64, page: i32, cx: &mut Context<Self>) {
        if page > 0 {
            self.social.article_comments.1.state = Load::Loading;
        }
        self.bg(
            cx,
            move |b| b.client().article_comments(id, page).map_err(|e| e.to_string()),
            move |this, r, _| {
                if this.social.article_comments.0 == id {
                    this.social.article_comments.1.apply(page, r);
                }
            },
        );
    }

    pub fn vote_article(&mut self, id: i64, vote: i32, cx: &mut Context<Self>) {
        if !self.is_authorized() {
            self.push(Screen::Auth, cx);
            return;
        }
        if let (aid, Load::Ready(a)) = &mut self.social.article {
            if *aid == id {
                // Оптимистично обновляем счётчик, сервер подтвердит при следующей загрузке.
                let was = a.vote;
                a.vote_count += (vote == 1) as i32 - (was == 1) as i32;
                a.vote = if was == vote { 0 } else { vote };
            }
        }
        self.bg(
            cx,
            move |b| b.client().article_vote(id, vote).map_err(|e| e.to_string()),
            |this, r, cx| {
                if let Err(e) = r {
                    this.toast(format!("Не удалось проголосовать: {e}"), cx);
                }
            },
        );
    }

    /// Привязывает форму комментария к статье; черновик другой статьи сбрасывается.
    fn target_composer(&mut self, id: i64, cx: &mut Context<Self>) {
        if self.social.composer.article != id {
            self.social.composer.article = id;
            self.social.composer.open = false;
            self.article_input.update(cx, |f, cx| f.set_text("", cx));
        }
    }

    /// Кнопка «Комментировать» под карточкой: раскрывает / сворачивает форму. `true` — раскрыта.
    fn toggle_composer(&mut self, id: i64, cx: &mut Context<Self>) -> bool {
        self.target_composer(id, cx);
        self.social.composer.open = !self.social.composer.open;
        cx.notify();
        self.social.composer.open
    }

    pub fn send_article_comment(&mut self, cx: &mut Context<Self>) {
        let message = self.article_input.read(cx).text().trim().to_string();
        let id = self.social.composer.article;
        if message.is_empty() || id <= 0 || self.social.composer.sending || !self.is_authorized() {
            return;
        }
        self.social.composer.sending = true;
        cx.notify();
        self.bg(
            cx,
            move |b| b.client().add_article_comment(id, &message, false, None, None).map_err(|e| e.to_string()),
            move |this, r, cx| {
                this.social.composer.sending = false;
                match r {
                    Ok(()) => {
                        if this.social.composer.article == id {
                            this.social.composer.open = false;
                            this.article_input.update(cx, |f, cx| f.set_text("", cx));
                        }
                        // Счётчики 💬 в ленте, канале и открытой статье.
                        for a in this.social.feed.items.iter_mut().chain(this.social.channel_articles.items.iter_mut()) {
                            if a.id == id {
                                a.comment_count += 1;
                            }
                        }
                        if let (aid, Load::Ready(a)) = &mut this.social.article {
                            if *aid == id {
                                a.comment_count += 1;
                            }
                        }
                        if this.social.article_comments.0 == id {
                            this.social.article_comments.1.restart();
                            this.load_article_comments(id, 0, cx);
                        }
                        this.toast("Комментарий отправлен", cx);
                    }
                    Err(e) => this.toast(format!("Не удалось отправить комментарий: {e}"), cx),
                }
            },
        );
    }

    fn article_composer(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        if !self.is_authorized() {
            return div()
                .flex()
                .items_center()
                .gap_3()
                .child(div().flex_1().min_w_0().child(theme::muted("Войдите в аккаунт, чтобы писать комментарии", &p)))
                .child(theme::button("art-login", "Войти", &p, true).flex_shrink_0().on_click(cx.listener(|this, _, _, cx| this.push(Screen::Auth, cx))))
                .into_any_element();
        }
        let send = if self.social.composer.sending { "Отправка…" } else { "Отправить" };
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(div().flex_1().min_w_0().child(self.article_input.clone()))
            .child(theme::button("art-send", send, &p, true).flex_shrink_0().on_click(cx.listener(|this, _, _, cx| this.send_article_comment(cx))))
            .into_any_element()
    }

    pub fn open_channel(&mut self, id: i64, cx: &mut Context<Self>) {
        self.push(Screen::Channel(id), cx);
        self.load_channel(id, cx);
    }

    fn load_channel(&mut self, id: i64, cx: &mut Context<Self>) {
        self.social.channel = (id, Load::Loading);
        self.social.channel_articles.restart();
        self.bg(
            cx,
            move |b| b.client().channel(id).map_err(|e| e.to_string()),
            move |this, r, _| {
                if this.social.channel.0 == id {
                    this.social.channel.1 = r.map(Load::Ready).unwrap_or_else(Load::Failed);
                }
            },
        );
        self.load_channel_articles(id, 0, cx);
    }

    fn load_channel_articles(&mut self, id: i64, page: i32, cx: &mut Context<Self>) {
        if page > 0 {
            self.social.channel_articles.state = Load::Loading;
        }
        self.bg(
            cx,
            move |b| b.client().channel_articles(id, page).map_err(|e| e.to_string()),
            move |this, r, _| {
                if this.social.channel.0 == id {
                    this.social.channel_articles.apply(page, r);
                }
            },
        );
    }

    fn toggle_subscription(&mut self, id: i64, cx: &mut Context<Self>) {
        if !self.is_authorized() {
            self.push(Screen::Auth, cx);
            return;
        }
        let subscribe = match &mut self.social.channel {
            (cid, Load::Ready(c)) if *cid == id => {
                c.is_subscribed = !c.is_subscribed;
                c.subscriber_count += if c.is_subscribed { 1 } else { -1 };
                c.is_subscribed
            }
            _ => return,
        };
        self.bg(
            cx,
            move |b| {
                let c = b.client();
                if subscribe { c.channel_subscribe(id) } else { c.channel_unsubscribe(id) }.map_err(|e| e.to_string())
            },
            |this, r, cx| {
                if let Err(e) = r {
                    this.toast(format!("Не удалось изменить подписку: {e}"), cx);
                }
                // Лента подписок изменилась.
                if this.social.feed_mode == FeedMode::Subscriptions {
                    this.social.feed.state = Load::Idle;
                }
            },
        );
    }

    // ───────── профили ─────────

    /// Открывает профиль пользователя (свой или чужой).
    pub fn open_profile(&mut self, id: i64, cx: &mut Context<Self>) {
        if id <= 0 {
            return;
        }
        self.push(Screen::Profile(id), cx);
        self.load_profile(id, cx);
    }

    pub fn load_profile(&mut self, id: i64, cx: &mut Context<Self>) {
        self.social.profiles.entry(id).or_default().profile = Load::Loading;
        self.bg(
            cx,
            move |b| b.client().profile(id).map_err(|e| e.to_string()),
            move |this, r, cx| {
                let first = match &r {
                    Ok(p) => ListStatus::LISTS
                        .into_iter()
                        .find(|s| list_count(p, *s) > 0)
                        .map(ProfileList::Status)
                        .unwrap_or(ProfileList::Status(ListStatus::Watching)),
                    Err(_) => ProfileList::Status(ListStatus::Watching),
                };
                let ok = r.is_ok();
                this.social.profiles.entry(id).or_default().profile = r.map(Load::Ready).unwrap_or_else(Load::Failed);
                if ok {
                    this.load_profile_list(id, first, 0, cx);
                }
            },
        );
    }

    pub fn load_profile_list(&mut self, id: i64, which: ProfileList, page: i32, cx: &mut Context<Self>) {
        let entry = self.social.profiles.entry(id).or_default();
        entry.which = which;
        if page == 0 {
            entry.list.restart();
        } else {
            entry.list.state = Load::Loading;
        }
        self.bg(
            cx,
            move |b| {
                let c = b.client();
                match which {
                    ProfileList::Status(s) => c.profile_list(id, s, page),
                    ProfileList::Votes => c.profile_votes(id, page),
                }
                .map_err(|e| e.to_string())
            },
            move |this, r, _| {
                let entry = this.social.profiles.entry(id).or_default();
                if entry.which == which {
                    entry.list.apply(page, r);
                }
            },
        );
    }

    fn change_friendship(&mut self, id: i64, cx: &mut Context<Self>) {
        if !self.is_authorized() {
            self.push(Screen::Auth, cx);
            return;
        }
        let Some(Load::Ready(p)) = self.social.profiles.get(&id).map(|d| &d.profile) else { return };
        let remove = matches!(p.friendship(), Friendship::RequestSent | Friendship::Friends);
        if let Some(d) = self.social.profiles.get_mut(&id) {
            d.busy = true;
        }
        self.bg(
            cx,
            move |b| {
                let c = b.client();
                if remove { c.friend_request_remove(id) } else { c.friend_request_send(id) }.map_err(|e| e.to_string())
            },
            move |this, r, cx| {
                let Some(d) = this.social.profiles.get_mut(&id) else { return };
                d.busy = false;
                match r {
                    Ok(status) => {
                        if let Load::Ready(p) = &mut d.profile {
                            // После отмены заявки / удаления из друзей остаться может только чужая заявка.
                            p.friend_status = if remove { status.filter(|s| *s == 1) } else { status };
                        }
                    }
                    Err(e) => this.toast(format!("Не получилось: {e}"), cx),
                }
            },
        );
    }

    pub fn open_friends(&mut self, id: i64, cx: &mut Context<Self>) {
        self.social.people = (String::new(), Paged::default());
        self.friend_search.update(cx, |f, cx| f.set_text("", cx));
        self.push(Screen::Friends(id), cx);
        self.load_friends(id, 0, cx);
    }

    /// Поиск пользователей по нику среди всех (новые друзья).
    pub fn search_people(&mut self, page: i32, cx: &mut Context<Self>) {
        let query = self.friend_search.read(cx).text().trim().to_string();
        if query.is_empty() {
            return;
        }
        if !self.is_authorized() {
            self.toast("Войдите в аккаунт, чтобы искать пользователей", cx);
            return;
        }
        if page == 0 {
            self.social.people.0 = query.clone();
            self.social.people.1.restart();
        } else {
            self.social.people.1.state = Load::Loading;
        }
        cx.notify();
        self.bg(
            cx,
            {
                let query = query.clone();
                move |b| b.client().search_profiles(&query, page).map_err(|e| e.to_string())
            },
            move |this, r, _| {
                // Ответ на уже заменённый запрос не показываем.
                if this.social.people.0 == query {
                    this.social.people.1.apply(page, r);
                }
            },
        );
    }

    fn load_friends(&mut self, id: i64, page: i32, cx: &mut Context<Self>) {
        let entry = self.social.friends.entry(id).or_default();
        if page == 0 {
            entry.restart();
        } else {
            entry.state = Load::Loading;
        }
        self.bg(
            cx,
            move |b| b.client().friends(id, page).map_err(|e| e.to_string()),
            move |this, r, _| this.social.friends.entry(id).or_default().apply(page, r),
        );
    }

    /// Нужно при выходе из аккаунта: личные данные (лента подписок, статусы дружбы) сбрасываются.
    pub fn reset_social_for_user(&mut self) {
        self.social.profiles.clear();
        self.social.friends.clear();
        self.social.people = (String::new(), Paged::default());
        self.social.composer = ArticleComposer::default();
        self.social.feed = Paged::default();
        self.social.feed_mode = FeedMode::Latest;
    }

    // ───────────────────────── Общие виджеты ─────────────────────────

    /// Круглый аватар.
    pub fn avatar(&mut self, url: &str, size: f32, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        div()
            .size(px(size))
            .flex_shrink_0()
            .rounded_full()
            .overflow_hidden()
            .bg(p.surface2)
            // Скругляем саму картинку: `overflow_hidden` круглую обрезку не делает.
            .child(self.poster_shaped(url, size, size, true, cx))
            .into_any_element()
    }

    fn more_button(&self, id: &'static str, loading: bool, cx: &mut Context<Self>, on: impl Fn(&mut Self, &mut Context<Self>) + 'static) -> AnyElement {
        let p = pal(cx);
        if loading {
            return div().p_3().flex().justify_center().text_sm().text_color(p.muted).child("Загрузка…").into_any_element();
        }
        theme::button(id, "Показать ещё", &p, false).on_click(cx.listener(move |this, _, _, cx| on(this, cx))).into_any_element()
    }

    fn state_footer<T>(&self, paged: &Paged<T>, empty_hint: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = pal(cx);
        match &paged.state {
            Load::Failed(e) => Some(self.error_box(e, cx)),
            Load::Loading | Load::Idle if paged.items.is_empty() => Some(self.loading_box(cx)),
            Load::Ready(()) if paged.items.is_empty() => Some(theme::muted(empty_hint.to_string(), &p).into_any_element()),
            _ => None,
        }
    }

    // ───────────────────────── Лента ─────────────────────────

    /// Карточка статьи для ленты и каналов.
    fn article_card(&mut self, id: &'static str, idx: usize, a: &Article, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let aid = a.id;
        let (name, image, channel_id) = match &a.channel {
            Some(c) if !c.title.is_empty() => (c.title.clone(), c.avatar.clone(), Some(c.id)),
            _ => {
                let author = a.author.clone().unwrap_or_default();
                (author.login, author.avatar, None)
            }
        };
        let author_name = a.author.as_ref().map(|u| u.login.clone()).filter(|l| !l.is_empty() && a.channel.is_some());
        let mut sub = Vec::new();
        if let Some(n) = author_name {
            sub.push(n);
        }
        let when = format_ago(a.creation_date);
        if !when.is_empty() {
            sub.push(when);
        }
        let avatar = self.avatar(&image, 38.0, cx);
        let mut head = div()
            .id((id, idx * 4))
            .flex()
            .gap_3()
            .items_center()
            .child(avatar)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().font_weight(FontWeight::SEMIBOLD).truncate().child(if a.is_pinned { format!("📌 {name}") } else { name }))
                    .child(theme::muted(sub.join(" · "), &p)),
            );
        if let Some(cid) = channel_id {
            head = head.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| this.open_channel(cid, cx)));
        }

        let preview = a.preview(360);
        let mut body = div().id((id, idx * 4 + 1)).flex().flex_col().gap_2().cursor_pointer().on_click(cx.listener(move |this, _, _, cx| this.open_article(aid, cx)));
        if !preview.is_empty() {
            body = body.child(div().text_sm().text_color(p.text).line_clamp(8).child(preview));
        }
        if let Some(url) = a.first_image() {
            let w = if host::is_mobile() { 300.0 } else { 520.0 };
            body = body.child(self.poster(url, w, w * 0.5625, cx));
        }

        let mut foot = div().flex().gap_4().text_sm().text_color(p.muted);
        foot = foot.child(div().text_color(if a.vote == 1 { p.accent } else { p.muted }).child(format!("▲ {}", a.vote_count)));
        foot = foot.child(
            div()
                .id((id, idx * 4 + 2))
                .cursor_pointer()
                .hover(move |s| s.text_color(p.accent))
                .child(format!("💬 {} · Комментировать", a.comment_count))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if this.toggle_composer(aid, cx) && this.is_authorized() {
                        window.focus(&this.article_input.focus_handle(cx));
                    }
                })),
        );
        if a.repost_count > 0 {
            foot = foot.child(div().child(format!("↻ {}", a.repost_count)));
        }
        let mut card = theme::card(&p).flex().flex_col().gap_3().child(head).child(body).child(foot);
        if self.social.composer.open && self.social.composer.article == aid {
            card = card.child(self.article_composer(cx));
        }
        card.into_any_element()
    }

    pub fn render_feed(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let mode = self.social.feed_mode;
        let mut col = div().flex().flex_col().gap_3().child(theme::heading("Лента", &p));
        col = col.child(
            div()
                .flex()
                .gap_2()
                .child(theme::chip("feed-latest", "Новое", mode == FeedMode::Latest, &p).on_click(cx.listener(|this, _, _, cx| this.set_feed_mode(FeedMode::Latest, cx))))
                .child(theme::chip("feed-subs", "Подписки", mode == FeedMode::Subscriptions, &p).on_click(cx.listener(|this, _, _, cx| this.set_feed_mode(FeedMode::Subscriptions, cx))))
                .child(theme::chip("feed-refresh", "↻ Обновить", false, &p).on_click(cx.listener(|this, _, _, cx| this.load_feed(0, cx)))),
        );
        let items = self.social.feed.items.clone();
        for (i, a) in items.iter().enumerate() {
            col = col.child(self.article_card("feed", i, a, cx));
        }
        let hint = if mode == FeedMode::Subscriptions {
            "В ленте пока пусто. Подпишитесь на каналы в Anixart или откройте «Новое»."
        } else {
            "Статей пока нет."
        };
        if let Some(el) = self.state_footer(&self.social.feed, hint, cx) {
            col = col.child(el);
        }
        if self.social.feed.more && !matches!(self.social.feed.state, Load::Failed(_)) {
            let next = self.social.feed.page + 1;
            let loading = self.social.feed.is_loading();
            col = col.child(self.more_button("feed-more", loading, cx, move |this, cx| this.load_feed(next, cx)));
        }
        col.into_any_element()
    }

    // ───────────────────────── Статья ─────────────────────────

    pub fn render_article(&mut self, id: i64, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        if self.social.article.0 != id {
            // Вернулись на экран статьи из канала / профиля: данные в памяти уже чужие.
            self.load_article(id, cx);
        }
        let mut col = div().flex().flex_col().gap_3().child(self.back_header("Статья", cx));
        let article = match &self.social.article.1 {
            Load::Ready(a) => a.clone(),
            Load::Failed(e) => {
                let e = e.clone();
                return col.child(self.error_box(&e, cx)).into_any_element();
            }
            _ => return col.child(self.loading_box(cx)).into_any_element(),
        };

        // автор и канал
        let (name, image, channel_id) = match &article.channel {
            Some(c) if !c.title.is_empty() => (c.title.clone(), c.avatar.clone(), Some(c.id)),
            _ => {
                let u = article.author.clone().unwrap_or_default();
                (u.login, u.avatar, None)
            }
        };
        let avatar = self.avatar(&image, 44.0, cx);
        let mut head = div().id("article-head").flex().gap_3().items_center().child(avatar).child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().font_weight(FontWeight::BOLD).truncate().child(name))
                .child(theme::muted(format_ago(article.creation_date), &p)),
        );
        if let Some(cid) = channel_id {
            head = head.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| this.open_channel(cid, cx)));
        }
        col = col.child(head);
        if let Some(author) = article.author.clone().filter(|a| a.id > 0 && article.channel.is_some()) {
            let aid = author.id;
            col = col.child(
                theme::chip("article-author", format!("Автор: {}", author.login), false, &p).on_click(cx.listener(move |this, _, _, cx| this.open_profile(aid, cx))),
            );
        }

        // содержимое
        let gallery = article.images();
        let img_w = if host::is_mobile() { 320.0 } else { 560.0 };
        let mut media_index = 0usize;
        for (bi, block) in article.blocks.iter().enumerate() {
            match block {
                ArticleBlock::Paragraph(t) if !t.is_empty() => col = col.child(div().text_color(p.text).child(t.clone())),
                ArticleBlock::Paragraph(_) => {}
                ArticleBlock::Header { text, level } => {
                    let h = div().font_weight(FontWeight::BOLD).pt_2().child(text.clone());
                    col = col.child(match level {
                        1 => h.text_2xl(),
                        2 => h.text_xl(),
                        _ => h.text_lg(),
                    });
                }
                ArticleBlock::Quote { text, caption } => {
                    let mut q = div().pl_3().border_l_2().border_color(p.accent).flex().flex_col().gap_1().child(div().text_color(p.text).child(text.clone()));
                    if !caption.is_empty() {
                        q = q.child(theme::muted(format!("— {caption}"), &p));
                    }
                    col = col.child(q);
                }
                ArticleBlock::List { ordered, items } => {
                    let mut l = div().flex().flex_col().gap_1();
                    for (i, item) in items.iter().enumerate() {
                        let mark = if *ordered { format!("{}.", i + 1) } else { "•".to_string() };
                        l = l.child(div().flex().gap_2().child(div().text_color(p.muted).child(mark)).child(div().flex_1().min_w_0().child(item.clone())));
                    }
                    col = col.child(l);
                }
                ArticleBlock::Media(urls) => {
                    for url in urls {
                        let index = media_index;
                        media_index += 1;
                        let all = gallery.clone();
                        let pic = self.poster(url, img_w, img_w * 0.5625, cx);
                        col = col.child(
                            div().id(("article-img", bi * 100 + index)).cursor_pointer().child(pic).on_click(cx.listener(move |this, _, _, cx| {
                                this.push(Screen::Gallery { urls: all.clone(), index }, cx);
                            })),
                        );
                    }
                }
                ArticleBlock::Embed { url, title } => {
                    let (open, copy) = (url.clone(), url.clone());
                    let label = if title.is_empty() { url.clone() } else { title.clone() };
                    col = col.child(
                        theme::card(&p)
                            .flex()
                            .gap_2()
                            .items_center()
                            .child(div().flex_1().min_w_0().flex().flex_col().child(div().truncate().child(label)).child(theme::muted(url.clone(), &p).truncate()))
                            .child(theme::chip(("embed-open", bi), "Открыть", true, &p).on_click(cx.listener(move |_, _, _, cx| host::open_url(cx, &open))))
                            .child(theme::chip(("embed-copy", bi), "Копировать", false, &p).on_click(cx.listener(move |this, _, _, cx| {
                                host::copy_text(cx, &copy);
                                this.toast("Ссылка скопирована", cx);
                            }))),
                    );
                }
                ArticleBlock::Delimiter => col = col.child(div().h(px(1.)).w_full().bg(p.border).my_2()),
            }
        }

        // голоса
        let aid = article.id;
        col = col.child(
            div()
                .flex()
                .gap_2()
                .pt_2()
                .child(theme::chip("article-like", format!("▲ {}", article.vote_count), article.vote == 1, &p).on_click(cx.listener(move |this, _, _, cx| this.vote_article(aid, 1, cx))))
                .child(theme::chip("article-dislike", "▼", article.vote == 2, &p).on_click(cx.listener(move |this, _, _, cx| this.vote_article(aid, 2, cx)))),
        );

        // комментарии
        col = col.child(theme::section(format!("Комментарии · {}", article.comment_count), &p));
        self.target_composer(id, cx);
        col = col.child(self.article_composer(cx));
        let comments = self.social.article_comments.1.items.clone();
        for (i, c) in comments.iter().enumerate() {
            col = col.child(self.comment_card(i, c, cx));
        }
        if let Some(el) = self.state_footer(&self.social.article_comments.1, "Комментариев пока нет", cx) {
            col = col.child(el);
        }
        let paged = &self.social.article_comments.1;
        if paged.more && !matches!(paged.state, Load::Failed(_)) {
            let (next, loading) = (paged.page + 1, paged.is_loading());
            col = col.child(self.more_button("article-comments-more", loading, cx, move |this, cx| this.load_article_comments(id, next, cx)));
        }
        col.into_any_element()
    }

    /// Комментарий с кликабельным автором (профиль открывается по нажатию на имя).
    pub fn comment_card(&mut self, idx: usize, c: &Comment, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let author = c.profile.clone().unwrap_or_default();
        let pid = author.id;
        let avatar = self.avatar(&author.avatar, 32.0, cx);
        let mut meta = vec![format_ago(c.timestamp)];
        if c.reply_count > 0 {
            meta.push(format!("ответов: {}", c.reply_count));
        }
        meta.push(format!("рейтинг {}", c.vote));
        let who = if author.login.is_empty() { "—".to_string() } else { author.login.clone() };
        let mut head = div()
            .id(("comment-author", idx))
            .flex()
            .gap_2()
            .items_center()
            .child(avatar)
            .child(div().flex_1().min_w_0().flex().flex_col().child(div().font_weight(FontWeight::SEMIBOLD).truncate().child(who)).child(theme::muted(meta.join(" · "), &p)));
        if pid > 0 {
            head = head.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| this.open_profile(pid, cx)));
        }
        let text = if c.is_deleted { "[удалён]".to_string() } else { c.message.clone() };
        theme::card(&p).flex().flex_col().gap_2().child(head).child(div().text_sm().child(text)).into_any_element()
    }

    // ───────────────────────── Канал ─────────────────────────

    pub fn render_channel(&mut self, id: i64, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        if self.social.channel.0 != id {
            self.load_channel(id, cx);
        }
        let mut col = div().flex().flex_col().gap_3().child(self.back_header("Канал", cx));
        let channel = match &self.social.channel.1 {
            Load::Ready(c) => c.clone(),
            Load::Failed(e) => {
                let e = e.clone();
                return col.child(self.error_box(&e, cx)).into_any_element();
            }
            _ => return col.child(self.loading_box(cx)).into_any_element(),
        };
        let avatar = self.avatar(&channel.avatar, 64.0, cx);
        let mut info = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().text_lg().font_weight(FontWeight::BOLD).child(if channel.is_verified { format!("{} ✔", channel.title) } else { channel.title.clone() }))
            .child(theme::muted(format!("{} подписчиков · {} статей", channel.subscriber_count, channel.article_count), &p));
        if channel.is_blog && channel.blog_profile_id > 0 {
            let pid = channel.blog_profile_id;
            info = info.child(theme::chip("channel-owner", "Профиль автора", false, &p).on_click(cx.listener(move |this, _, _, cx| this.open_profile(pid, cx))));
        }
        let cid = channel.id;
        let sub_label = if channel.is_subscribed { "Вы подписаны" } else { "Подписаться" };
        let mut card = theme::card(&p).flex().flex_col().gap_3().child(div().flex().gap_3().child(avatar).child(info));
        if !channel.description.trim().is_empty() {
            card = card.child(div().text_sm().child(strip_html(&channel.description)));
        }
        card = card.child(theme::button("channel-sub", sub_label, &p, !channel.is_subscribed).on_click(cx.listener(move |this, _, _, cx| this.toggle_subscription(cid, cx))));
        col = col.child(card);

        let items = self.social.channel_articles.items.clone();
        for (i, a) in items.iter().enumerate() {
            col = col.child(self.article_card("chan", i, a, cx));
        }
        if let Some(el) = self.state_footer(&self.social.channel_articles, "В канале пока нет статей", cx) {
            col = col.child(el);
        }
        let paged = &self.social.channel_articles;
        if paged.more && !matches!(paged.state, Load::Failed(_)) {
            let (next, loading) = (paged.page + 1, paged.is_loading());
            col = col.child(self.more_button("chan-more", loading, cx, move |this, cx| this.load_channel_articles(id, next, cx)));
        }
        col.into_any_element()
    }

    // ───────────────────────── Профиль ─────────────────────────

    /// Вкладка «Профиль» — свой профиль.
    pub fn render_profile_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        if !self.is_authorized() || self.profile_id <= 0 {
            return div()
                .flex()
                .flex_col()
                .gap_3()
                .child(theme::heading("Профиль", &p))
                .child(theme::muted("Войдите в аккаунт Anixart, чтобы увидеть свой профиль, друзей и списки.", &p))
                .child(theme::button("profile-login", "Войти", &p, true).on_click(cx.listener(|this, _, _, cx| this.push(Screen::Auth, cx))))
                .into_any_element();
        }
        let id = self.profile_id;
        self.render_profile_body(id, true, cx)
    }

    /// Экран профиля любого пользователя.
    pub fn render_profile(&mut self, id: i64, cx: &mut Context<Self>) -> AnyElement {
        let title = match self.social.profiles.get(&id).map(|d| &d.profile) {
            Some(Load::Ready(p)) => p.login.clone(),
            _ => "Профиль".to_string(),
        };
        let back = self.back_header(&title, cx);
        let body = self.render_profile_body(id, false, cx);
        div().flex().flex_col().gap_3().child(back).child(body).into_any_element()
    }

    fn stat_box(&self, value: String, label: &str, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        div()
            .flex_1()
            .min_w(px(96.))
            .px_3()
            .py_2()
            .rounded_lg()
            .bg(p.surface2)
            .flex()
            .flex_col()
            .child(div().font_weight(FontWeight::BOLD).text_color(p.text).child(value))
            .child(div().text_xs().text_color(p.muted).child(label.to_string()))
            .into_any_element()
    }

    fn render_profile_body(&mut self, id: i64, own_tab: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let needs_load = !matches!(self.social.profiles.get(&id).map(|d| &d.profile), Some(Load::Ready(_) | Load::Loading | Load::Failed(_)));
        if needs_load {
            self.load_profile(id, cx);
        }
        let (state, which, busy) = match self.social.profiles.get(&id) {
            Some(d) => (
                match &d.profile {
                    Load::Ready(pr) => Ok(pr.clone()),
                    Load::Failed(e) => Err(Some(e.clone())),
                    _ => Err(None),
                },
                d.which,
                d.busy,
            ),
            None => return self.loading_box(cx),
        };
        let profile = match state {
            Ok(pr) => pr,
            Err(Some(e)) => {
                return div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(self.error_box(&e, cx))
                    .child(theme::button(("profile-retry", id as usize), "Повторить", &p, true).on_click(cx.listener(move |this, _, _, cx| this.load_profile(id, cx))))
                    .into_any_element();
            }
            Err(None) => return self.loading_box(cx),
        };
        let is_me = own_tab || profile.is_me || id == self.profile_id;
        let mut col = div().flex().flex_col().gap_3();
        if own_tab {
            col = col.child(theme::heading("Профиль", &p));
        }

        // шапка
        let avatar = self.avatar(&profile.avatar, if host::is_mobile() { 80.0 } else { 104.0 }, cx);
        // Anixart присылает `is_online`, но у части аккаунтов флаг не выставлен, хотя активность была
        // только что — считаем «в сети» тех, кто был активен в последние 5 минут.
        let recently_active = profile.last_activity_time > 0 && now_secs() - profile.last_activity_time < 300;
        let online = profile.is_online || recently_active;
        let presence = if online {
            "● в сети".to_string()
        } else if profile.last_activity_time > 0 {
            format!("был(а) {}", format_ago(profile.last_activity_time))
        } else {
            String::new()
        };
        let login = if profile.is_verified { format!("{} ✓", profile.login) } else { profile.login.clone() };
        let mut info = div().flex_1().min_w_0().flex().flex_col().gap_1().child(div().text_xl().font_weight(FontWeight::BOLD).truncate().child(login));
        if !profile.status.trim().is_empty() {
            info = info.child(div().text_sm().text_color(p.text).line_clamp(3).child(profile.status.clone()));
        }
        if !presence.is_empty() {
            info = info.child(div().text_xs().text_color(if online { p.success } else { p.muted }).child(presence));
        }
        if profile.register_date > 0 {
            info = info.child(theme::muted(format!("На сайте с {}", format_date(profile.register_date)), &p));
        }
        if profile.is_banned {
            info = info.child(div().text_xs().text_color(p.danger).child("Аккаунт заблокирован"));
        }
        let head = theme::card(&p).flex().items_center().gap_4().child(avatar).child(info);

        // действия
        let mut actions = div().flex().flex_wrap().gap_2();
        if is_me {
            actions = actions
                .child(theme::button("profile-settings", "Аккаунт", &p, false).on_click(cx.listener(|this, _, _, cx| this.push(Screen::SettingsAccount, cx))))
                .child(theme::button("profile-refresh", "↻ Обновить", &p, false).on_click(cx.listener(move |this, _, _, cx| this.load_profile(id, cx))));
        } else {
            let (label, primary) = match profile.friendship() {
                Friendship::None => ("Добавить в друзья", true),
                Friendship::RequestSent => ("Отменить заявку", false),
                Friendship::RequestReceived => ("Принять заявку", true),
                Friendship::Friends => ("Убрать из друзей", false),
            };
            if profile.is_me_blocked || profile.is_blocked {
                actions = actions.child(theme::muted("Действия недоступны: один из вас заблокировал другого", &p));
            } else if profile.is_friend_requests_disallowed && profile.friendship() == Friendship::None {
                actions = actions.child(theme::muted("Пользователь не принимает заявки в друзья", &p));
            } else if busy {
                actions = actions.child(theme::muted("Подождите…", &p));
            } else {
                actions = actions.child(theme::button("profile-friend", label, &p, primary).on_click(cx.listener(move |this, _, _, cx| this.change_friendship(id, cx))));
            }
        }
        // Счётчик друзей скрыт настройками приватности — не показываем «0», это вводит в заблуждение.
        let friends_label = if profile.is_counts_hidden && !is_me {
            "Друзья".to_string()
        } else {
            format!("Друзья · {}", profile.friend_count)
        };
        actions = actions.child(theme::button("profile-friends", friends_label, &p, false).on_click(cx.listener(move |this, _, _, cx| this.open_friends(id, cx))));

        // статистика
        let stats_hidden = (profile.is_stats_hidden || profile.is_private) && !is_me;
        let stats = if stats_hidden {
            div().child(theme::card(&p).child(theme::muted("Пользователь скрыл статистику", &p)))
        } else {
            let mut stats = div().flex().flex_wrap().gap_2();
            stats = stats
                .child(self.stat_box(profile.watched_episode_count.to_string(), "серий просмотрено", cx))
                // `watched_time` приходит в минутах, а не в секундах.
                .child(self.stat_box(format_watch_time(profile.watched_seconds()), "время просмотра", cx))
                .child({
                    let inner = self.stat_box(profile.comment_count.to_string(), "комментариев ›", cx);
                    div().id("stat-comments").flex().flex_1().cursor_pointer().child(inner)
                        .on_click(cx.listener(move |this, _, _, cx| this.open_user_comments(id, cx)))
                })
                .child({
                    let inner = self.stat_box(profile.collection_count.to_string(), "коллекций ›", cx);
                    div().id("stat-collections").flex().flex_1().cursor_pointer().child(inner)
                        .on_click(cx.listener(move |this, _, _, cx| this.open_collections(id, cx)))
                });
            if profile.favorite_count > 0 {
                stats = stats.child(self.stat_box(profile.favorite_count.to_string(), "в избранном", cx));
            }
            if profile.subscription_count > 0 {
                stats = stats.child(self.stat_box(profile.subscription_count.to_string(), "подписок", cx));
            }
            stats
        };

        if host::is_mobile() {
            col = col.child(head).child(actions).child(stats);
        } else {
            // ПК: шапка и кнопки слева, статистика справа — вместо длинной узкой колонки.
            col = col.child(
                div()
                    .flex()
                    .items_start()
                    .gap_4()
                    .child(div().flex_1().min_w_0().flex().flex_col().gap_3().child(head).child(actions))
                    .child(div().flex_1().min_w_0().child(stats)),
            );
        }

        let socials = if profile.is_social_hidden && !is_me { Vec::new() } else { profile.socials() };
        if !socials.is_empty() {
            let mut row = div().flex().flex_wrap().gap_2();
            for (i, (name, value)) in socials.into_iter().enumerate() {
                let value_copy = value.clone();
                row = row.child(theme::chip(("social", i), name, false, &p).on_click(cx.listener(move |this, _, _, cx| {
                    host::copy_text(cx, &value_copy);
                    this.toast(format!("Скопировано: {value_copy}"), cx);
                })));
            }
            col = col.child(row);
        }

        // недавно просмотренное
        if !profile.history.is_empty() {
            col = col.child(theme::section("Недавно смотрел", &p));
            let hist: Vec<Release> = profile.history.iter().take(20).cloned().collect();
            col = col.child(self.strip_rows("profile-history", &hist, 1, cx));
        }

        // списки и оценки
        col = col.child(theme::section(if is_me { "Мои списки" } else { "Списки" }, &p));
        let mut chips = div().flex().flex_wrap().gap_2();
        for (i, s) in ListStatus::LISTS.into_iter().enumerate() {
            let label = if profile.is_counts_hidden && !is_me {
                s.label().to_string()
            } else {
                format!("{} · {}", s.label(), list_count(&profile, s))
            };
            let w = ProfileList::Status(s);
            chips = chips.child(theme::chip(("plist", i), label, which == w, &p).on_click(cx.listener(move |this, _, _, cx| this.load_profile_list(id, w, 0, cx))));
        }
        chips = chips.child(theme::chip("plist-votes", "Оценки", which == ProfileList::Votes, &p).on_click(cx.listener(move |this, _, _, cx| this.load_profile_list(id, ProfileList::Votes, 0, cx))));
        col = col.child(chips);

        let items = self.social.profiles.get(&id).map(|d| d.list.items.clone()).unwrap_or_default();
        if !items.is_empty() {
            col = col.child(self.release_grid("plist-row", &items, cx));
        }
        if let Some(d) = self.social.profiles.get(&id) {
            let hint = "Здесь пока пусто (или пользователь скрыл список)";
            if let Some(el) = self.state_footer(&d.list, hint, cx) {
                col = col.child(el);
            }
            if d.list.more && !matches!(d.list.state, Load::Failed(_)) {
                let (next, loading) = (d.list.page + 1, d.list.is_loading());
                col = col.child(self.more_button("plist-more", loading, cx, move |this, cx| this.load_profile_list(id, which, next, cx)));
            }
        }
        col.into_any_element()
    }

    /// Строка пользователя (список друзей и результаты поиска).
    fn person_row(&mut self, id: &'static str, idx: usize, u: &Profile, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let uid = u.id;
        let avatar = self.avatar(&u.avatar, 44.0, cx);
        let mut info = div().flex_1().min_w_0().flex().flex_col().child(div().font_weight(FontWeight::SEMIBOLD).truncate().child(u.login.clone()));
        if !u.status.trim().is_empty() {
            info = info.child(theme::muted(u.status.clone(), &p).truncate());
        }
        div()
            .id((id, idx))
            .flex()
            .gap_3()
            .items_center()
            .p_2()
            .rounded_xl()
            .bg(p.surface)
            .cursor_pointer()
            .hover(move |s| s.bg(p.surface2))
            .on_click(cx.listener(move |this, _, _, cx| this.open_profile(uid, cx)))
            .child(avatar)
            .child(info)
            .into_any_element()
    }

    pub fn render_friends(&mut self, id: i64, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let mut col = div().flex().flex_col().gap_3().child(self.back_header("Друзья", cx));
        if !self.social.friends.contains_key(&id) {
            self.load_friends(id, 0, cx);
        }

        let query = self.friend_search.read(cx).text().trim().to_string();
        let mut bar = div()
            .flex()
            .items_center()
            .gap_2()
            .child(div().flex_1().min_w_0().child(self.friend_search.clone()));
        if !query.is_empty() {
            bar = bar.child(theme::chip("friend-search-clear", "✕", false, &p).on_click(cx.listener(|this, _, _, cx| {
                this.friend_search.update(cx, |f, cx| f.set_text("", cx));
                cx.notify();
            })));
        }
        col = col.child(bar.child(theme::button("friend-search", "Найти", &p, true).flex_shrink_0().on_click(cx.listener(|this, _, _, cx| this.search_people(0, cx)))));

        // Фильтр должен видеть всех друзей, а не только загруженную страницу: догружаем остальные.
        let next_page = self
            .social
            .friends
            .get(&id)
            .filter(|f| !query.is_empty() && f.more && matches!(f.state, Load::Ready(())) && f.page < MAX_FRIEND_PAGES)
            .map(|f| f.page + 1);
        if let Some(next) = next_page {
            self.load_friends(id, next, cx);
        }

        let mut items = self.social.friends.get(&id).map(|f| f.items.clone()).unwrap_or_default();
        items.retain(|u| login_matches(&u.login, &query));
        if !query.is_empty() {
            col = col.child(theme::section("В списке друзей", &p));
        }
        for (i, u) in items.iter().enumerate() {
            col = col.child(self.person_row("friend", i, u, cx));
        }
        if let Some(f) = self.social.friends.get(&id) {
            if let Some(el) = self.state_footer(f, "Друзей пока нет", cx) {
                col = col.child(el);
            } else if !query.is_empty() && items.is_empty() {
                let hint = if f.is_loading() { "Ищем среди друзей…" } else { "Среди друзей никого не нашлось" };
                col = col.child(theme::muted(hint, &p));
            }
            if query.is_empty() && f.more && !matches!(f.state, Load::Failed(_)) {
                let (next, loading) = (f.page + 1, f.is_loading());
                col = col.child(self.more_button("friends-more", loading, cx, move |this, cx| this.load_friends(id, next, cx)));
            }
        }

        if !query.is_empty() {
            col = col.child(theme::section("Все пользователи", &p));
            if self.social.people.0 != query {
                col = col.child(theme::muted("Нажмите «Найти» или Enter, чтобы искать среди всех пользователей", &p));
            } else {
                let found = self.social.people.1.items.clone();
                for (i, u) in found.iter().enumerate() {
                    col = col.child(self.person_row("person", i, u, cx));
                }
                if let Some(el) = self.state_footer(&self.social.people.1, "Пользователи не найдены", cx) {
                    col = col.child(el);
                }
                let paged = &self.social.people.1;
                if paged.more && !matches!(paged.state, Load::Failed(_)) {
                    let (next, loading) = (paged.page + 1, paged.is_loading());
                    col = col.child(self.more_button("people-more", loading, cx, move |this, cx| this.search_people(next, cx)));
                }
            }
        }
        col.into_any_element()
    }

    /// Вызывается при переключении на вкладку.
    pub fn enter_social_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        match tab {
            Tab::Feed => {
                if !self.is_authorized() && self.social.feed_mode == FeedMode::Subscriptions {
                    self.social.feed_mode = FeedMode::Latest;
                }
                if matches!(self.social.feed.state, Load::Idle) {
                    self.load_feed(0, cx);
                }
            }
            Tab::Profile if self.is_authorized() && self.profile_id > 0 => {
                let id = self.profile_id;
                if !self.social.profiles.contains_key(&id) {
                    self.load_profile(id, cx);
                }
            }
            _ => {}
        }
    }
}

/// Предел автоматической догрузки списка друзей при поиске.
const MAX_FRIEND_PAGES: i32 = 40;

/// Подходит ли ник под запрос (без учёта регистра; пустой запрос подходит всем).
fn login_matches(login: &str, query: &str) -> bool {
    login.to_lowercase().contains(&query.trim().to_lowercase())
}

fn list_count(p: &Profile, s: ListStatus) -> i32 {
    match s {
        ListStatus::Watching => p.watching_count,
        ListStatus::Planned => p.plan_count,
        ListStatus::Completed => p.completed_count,
        ListStatus::OnHold => p.hold_on_count,
        ListStatus::Dropped => p.dropped_count,
        ListStatus::None => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn friend_filter_ignores_case() {
        assert!(!login_matches("SakuraФан", "саку"));
        assert!(login_matches("SakuraФан", "sAkUrA"));
        assert!(login_matches("SakuraФан", "фАН"));
        assert!(login_matches("anyone", "  "));
        assert!(!login_matches("anyone", "zzz"));
    }

    #[test]
    fn dates_and_durations() {
        assert_eq!(format_date(0), "01.01.1970");
        assert_eq!(format_date(1_700_000_000), "14.11.2023");
        assert_eq!(format_date(951_782_400), "29.02.2000");
        assert_eq!(format_watch_time(90 * 86_400 + 5 * 3600), "90 д. 5 ч.");
        assert_eq!(format_watch_time(3 * 3600 + 120), "3 ч. 2 мин.");
        assert_eq!(format_watch_time(600), "10 мин.");
    }

    #[test]
    fn paged_appends_and_tracks_more() {
        let mut p: Paged<i32> = Paged::default();
        p.restart();
        p.apply(0, Ok(Page { items: vec![1, 2], page: 0, total_pages: 2, total_count: 4 }));
        assert!(p.more);
        p.apply(1, Ok(Page { items: vec![3, 4], page: 1, total_pages: 2, total_count: 4 }));
        assert_eq!(p.items, vec![1, 2, 3, 4]);
        assert!(!p.more);
        p.apply(0, Err("x".into()));
        assert!(matches!(p.state, Load::Failed(_)));
        assert_eq!(p.items.len(), 4, "при ошибке загруженное остаётся");
    }

    #[test]
    fn list_counts_follow_status() {
        let p = Profile { watching_count: 1, plan_count: 2, completed_count: 3, hold_on_count: 4, dropped_count: 5, ..Default::default() };
        let sum: i32 = ListStatus::LISTS.into_iter().map(|s| list_count(&p, s)).sum();
        assert_eq!(sum, 15);
    }
}
