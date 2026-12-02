//! Корневое представление: вкладки, стек экранов, асинхронные запросы, кэш обложек.

use crate::backend::{Backend, LOGIN_KEY, PROFILE_KEY, TOKEN_KEY};
use crate::host;
use crate::icons::{self, Icon};
use crate::text_field::{TextField, TextFieldEvent};
use crate::theme::{self, pal, Palette};
use anilot_core::anixart::*;
use anilot_core::aniskip::SkipMarkers;
use anilot_core::settings::{self, Settings};
use anilot_core::sources::ResolvedMedia;
use anilot_core::update::UpdateInfo;
use gpui::{
    div, img, prelude::*, px, AnyElement, App, Context, Entity, ObjectFit, Rgba, ScrollHandle,
    SharedString, StyledImage, Window,
};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Через сколько секунд повторять неудавшуюся загрузку обложки.
const IMAGE_RETRY: Duration = Duration::from_secs(20);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Home,
    Schedule,
    Search,
    Lists,
    Downloads,
    Settings,
}

impl Tab {
    pub const ALL: [Tab; 6] = [Tab::Home, Tab::Schedule, Tab::Search, Tab::Lists, Tab::Downloads, Tab::Settings];

    pub fn label(self) -> &'static str {
        match self {
            Tab::Home => "Главная",
            Tab::Schedule => "Расписание",
            Tab::Search => "Поиск",
            Tab::Lists => "Закладки",
            Tab::Downloads => "Загрузки",
            Tab::Settings => "Настройки",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Tab::Home => Icon::Home,
            Tab::Schedule => Icon::Schedule,
            Tab::Search => Icon::Search,
            Tab::Lists => Icon::Bookmarks,
            Tab::Downloads => Icon::Downloads,
            Tab::Settings => Icon::Settings,
        }
    }
}

#[derive(Clone, Debug)]
pub enum Screen {
    Release(i64),
    Watch(i64),
    Player,
    Comments(i64),
    Videos(i64),
    Gallery { urls: Vec<String>, index: usize },
    Auth,
    Shikimori,
    Appearance,
    PlaybackSettings,
}

pub enum Load<T> {
    Idle,
    Loading,
    Ready(T),
    Failed(String),
}

impl<T> Load<T> {
    pub fn ready(&self) -> Option<&T> {
        match self {
            Load::Ready(v) => Some(v),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ListSource {
    Status(ListStatus),
    Favorites,
    History,
}

pub struct WatchState {
    pub release_id: i64,
    pub release_title: String,
    pub image: String,
    pub types: Load<Vec<Dubber>>,
    pub sel_type: Option<Dubber>,
    pub sources: Load<Vec<Source>>,
    pub sel_source: Option<Source>,
    pub episodes: Load<Vec<Episode>>,
}

pub struct PlayerState {
    pub release_id: i64,
    pub release_title: String,
    pub image: String,
    pub source_id: i64,
    pub source_name: String,
    pub episodes: Vec<Episode>,
    pub index: usize,
    pub media: Load<ResolvedMedia>,
    pub quality: String,
    pub speed: f32,
    pub subtitle: Option<usize>,
    pub markers: Option<SkipMarkers>,
    pub mal_id: Option<i64>,
    pub status: String,
    pub download_progress: Option<f64>,
    pub download_cancel: Arc<AtomicBool>,
    pub playing: bool,
}

pub struct ShikiUi {
    pub nick: Entity<TextField>,
    pub client_id: Entity<TextField>,
    pub client_secret: Entity<TextField>,
    pub code: Entity<TextField>,
    pub running: bool,
    pub progress: (String, f64),
    pub report: Option<String>,
    pub cancel: Arc<AtomicBool>,
}

pub struct AniLotApp {
    pub backend: Backend,
    pub settings: Settings,
    pub tab: Tab,
    pub stack: Vec<Screen>,
    pub toast: Option<String>,
    pub requested_images: HashSet<String>,
    /// Обложки, уже лежащие в кэше (чтобы не обращаться к диску при каждой отрисовке).
    pub ready_images: HashSet<String>,
    /// Неудачные загрузки: повтор не раньше чем через `IMAGE_RETRY`.
    pub failed_images: HashMap<String, Instant>,
    pub image_poller: bool,
    /// Положение прокрутки у каждой вкладки / экрана (раньше все делили одно на всех).
    pub scrolls: HashMap<String, ScrollHandle>,

    pub login: String,
    pub profile_id: i64,

    pub home_watching: Load<Page<Release>>,
    pub home_recs: Load<Page<Release>>,
    pub schedule: Load<Schedule>,
    pub schedule_day: usize,

    pub search_field: Entity<TextField>,
    pub search_results: Load<Page<Release>>,
    pub search_page: i32,
    pub search_query: String,

    pub list_source: ListSource,
    pub list: Load<Page<Release>>,
    pub list_page: i32,

    pub release: Load<Release>,
    pub watch: Option<WatchState>,
    pub player: Option<PlayerState>,
    pub comments: Load<Page<Comment>>,
    pub videos: Load<Vec<VideoBlock>>,
    pub profile: Load<Profile>,

    pub auth_login: Entity<TextField>,
    pub auth_password: Entity<TextField>,
    pub auth_error: Option<String>,
    pub auth_busy: bool,

    pub shiki: ShikiUi,
    pub update: Option<Result<UpdateInfo, String>>,
    pub update_busy: bool,
}

impl AniLotApp {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (backend, settings) = Backend::open();
        cx.set_global(Palette::from_settings(&settings));

        let search_field = cx.new(|cx| TextField::new(cx, "Название аниме", false));
        cx.subscribe(&search_field, |this, _, ev: &TextFieldEvent, cx| {
            if matches!(ev, TextFieldEvent::Submit) {
                this.run_search(true, cx);
            }
        })
        .detach();
        let auth_login = cx.new(|cx| TextField::new(cx, "Логин или e-mail", false));
        let auth_password = cx.new(|cx| TextField::new(cx, "Пароль", true));
        cx.subscribe(&auth_password, |this, _, ev: &TextFieldEvent, cx| {
            if matches!(ev, TextFieldEvent::Submit) {
                this.sign_in(cx);
            }
        })
        .detach();

        let shiki = ShikiUi {
            nick: cx.new(|cx| TextField::new(cx, "Ник на Shikimori", false)),
            client_id: cx.new(|cx| TextField::new(cx, "Client ID", false)),
            client_secret: cx.new(|cx| TextField::new(cx, "Client Secret", true)),
            code: cx.new(|cx| TextField::new(cx, "Код авторизации (если не вернулся сам)", false)),
            running: false,
            progress: (String::new(), 0.0),
            report: None,
            cancel: Arc::new(AtomicBool::new(false)),
        };
        shiki.nick.update(cx, |f, cx| f.set_text(&settings.last_import_nickname, cx));
        shiki.client_id.update(cx, |f, cx| f.set_text(&settings.shikimori_client_id, cx));
        shiki.client_secret.update(cx, |f, cx| f.set_text(&settings.shikimori_client_secret, cx));

        let login: String = backend.storage.get(LOGIN_KEY).unwrap_or_default();
        let profile_id: i64 = backend.storage.get(PROFILE_KEY).unwrap_or(0);

        let mut app = Self {
            backend,
            settings,
            tab: Tab::Home,
            stack: Vec::new(),
            toast: None,
            requested_images: HashSet::new(),
            ready_images: HashSet::new(),
            failed_images: HashMap::new(),
            image_poller: false,
            scrolls: HashMap::new(),
            login,
            profile_id,
            home_watching: Load::Idle,
            home_recs: Load::Idle,
            schedule: Load::Idle,
            schedule_day: chrono_weekday(),
            search_field,
            search_results: Load::Idle,
            search_page: 0,
            search_query: String::new(),
            list_source: ListSource::Status(ListStatus::Watching),
            list: Load::Idle,
            list_page: 0,
            release: Load::Idle,
            watch: None,
            player: None,
            comments: Load::Idle,
            videos: Load::Idle,
            profile: Load::Idle,
            auth_login,
            auth_password,
            auth_error: None,
            auth_busy: false,
            shiki,
            update: None,
            update_busy: false,
        };
        app.load_home(cx);
        let max = app.settings.max_cache_bytes;
        let b = app.backend.clone();
        cx.background_spawn(async move { b.trim_image_cache(max) }).detach();
        app
    }

    // ───────────── служебное ─────────────

    /// Выполняет блокирующую работу в фоне и применяет результат в потоке интерфейса.
    pub fn bg<T, W, D>(&mut self, cx: &mut Context<Self>, work: W, done: D)
    where
        T: Send + 'static,
        W: FnOnce(Backend) -> T + Send + 'static,
        D: FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    {
        let backend = self.backend.clone();
        let task = cx.background_spawn(async move { work(backend) });
        cx.spawn(async move |this, cx| {
            let out = task.await;
            this.update(cx, |this, cx| {
                done(this, out, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn toast(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.toast = Some(text.into());
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            this.update(cx, |this, cx| {
                this.toast = None;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Ключ положения прокрутки: вкладка или экран на своей глубине стека.
    fn scroll_key(&self) -> String {
        match self.stack.last() {
            Some(screen) => format!("screen:{}:{:?}", self.stack.len(), screen),
            None => format!("tab:{:?}", self.tab),
        }
    }

    pub fn push(&mut self, screen: Screen, cx: &mut Context<Self>) {
        self.stack.push(screen);
        // Новый экран всегда открывается с самого верха.
        let key = self.scroll_key();
        self.scrolls.remove(&key);
        cx.notify();
    }

    pub fn pop(&mut self, cx: &mut Context<Self>) {
        let key = self.scroll_key();
        self.scrolls.remove(&key);
        self.stack.pop();
        cx.notify();
    }

    pub fn save_settings(&mut self, cx: &mut Context<Self>) {
        self.settings.save(&self.backend.storage);
        self.backend.apply_settings(&self.settings);
        cx.set_global(Palette::from_settings(&self.settings));
        cx.notify();
    }

    pub fn is_authorized(&self) -> bool {
        self.backend.token.is_some()
    }

    /// Обложка из кэша; если файла ещё нет — ставит загрузку в очередь и показывает заглушку.
    pub fn poster(&mut self, url: &str, w: f32, h: f32, cx: &mut Context<Self>) -> AnyElement {
        let bg = pal(cx).surface2;
        let frame = move || div().w(px(w)).h(px(h)).flex_shrink_0().rounded_lg().overflow_hidden().bg(bg);
        let picture = move |path: std::path::PathBuf| {
            frame()
                .child(img(path).w(px(w)).h(px(h)).object_fit(ObjectFit::Cover))
                .into_any_element()
        };
        if url.is_empty() {
            return frame().into_any_element();
        }
        if self.ready_images.contains(url) {
            return picture(self.backend.image_path(url));
        }
        if let Some(at) = self.failed_images.get(url) {
            if at.elapsed() < IMAGE_RETRY {
                return frame().into_any_element();
            }
            self.failed_images.remove(url);
            self.requested_images.remove(url);
        }
        if !self.requested_images.contains(url) {
            let path = self.backend.image_path(url);
            if path.exists() {
                self.ready_images.insert(url.to_string());
                return picture(path);
            }
            self.requested_images.insert(url.to_string());
            self.backend.request_image(url);
            self.ensure_image_poller(cx);
        }
        frame().into_any_element()
    }

    /// Опрашивает очередь загрузки обложек и обновляет экран пачкой (а не по разу на каждую картинку).
    /// Работает, только пока есть незавершённые задания.
    fn ensure_image_poller(&mut self, cx: &mut Context<Self>) {
        if self.image_poller {
            return;
        }
        self.image_poller = true;
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(120)).await;
            let keep = this
                .update(cx, |this, cx| {
                    let done = this.backend.images.take_done();
                    if !done.is_empty() {
                        for (url, ok) in done {
                            if ok {
                                this.ready_images.insert(url);
                            } else {
                                this.failed_images.insert(url, Instant::now());
                            }
                        }
                        cx.notify();
                    }
                    let busy = this.backend.images.pending() > 0;
                    if !busy {
                        this.image_poller = false;
                    }
                    busy
                })
                .unwrap_or(false);
            if !keep {
                break;
            }
        })
        .detach();
    }

    pub fn load_home(&mut self, cx: &mut Context<Self>) {
        self.home_watching = Load::Loading;
        self.home_recs = Load::Loading;
        self.bg(
            cx,
            |b| b.client().discover_watching(0).map_err(|e| e.to_string()),
            |this, r, _| this.home_watching = r.map(Load::Ready).unwrap_or_else(Load::Failed),
        );
        if self.is_authorized() {
            self.bg(
                cx,
                |b| {
                    let c = b.client();
                    let primary = c.discover_recommendations(0, 0);
                    if let Ok(page) = &primary {
                        if !page.items.is_empty() {
                            return Ok(page.clone());
                        }
                    }
                    // Сервер не вернул рекомендации — строим их сами по закладкам и истории.
                    match c.personal_recommendations() {
                        Ok(page) => Ok(page),
                        Err(e) => match primary {
                            Ok(page) => Ok(page),
                            Err(first) => Err(format!("{first}; {e}")),
                        },
                    }
                },
                |this, r: Result<Page<Release>, String>, _| this.home_recs = r.map(Load::Ready).unwrap_or_else(Load::Failed),
            );
        } else {
            self.home_recs = Load::Idle;
        }
    }

    pub fn load_schedule(&mut self, cx: &mut Context<Self>) {
        self.schedule = Load::Loading;
        self.bg(
            cx,
            |b| b.client().schedule().map_err(|e| e.to_string()),
            |this, r, _| this.schedule = r.map(Load::Ready).unwrap_or_else(Load::Failed),
        );
    }

    pub fn run_search(&mut self, reset: bool, cx: &mut Context<Self>) {
        if reset {
            self.search_query = self.search_field.read(cx).text().trim().to_string();
            self.search_page = 0;
            settings::add_search_history(&self.backend.storage, &self.search_query);
        } else {
            self.search_page += 1;
        }
        if self.search_query.is_empty() {
            return;
        }
        let (q, page) = (self.search_query.clone(), self.search_page);
        if reset {
            self.search_results = Load::Loading;
        }
        self.bg(
            cx,
            move |b| b.client().search_releases(&q, page).map_err(|e| e.to_string()),
            move |this, r, _| match r {
                Ok(mut new) => {
                    if !reset {
                        if let Load::Ready(old) = &mut this.search_results {
                            let mut items = std::mem::take(&mut old.items);
                            items.append(&mut new.items);
                            new.items = items;
                        }
                    }
                    this.search_results = Load::Ready(new);
                }
                Err(e) => this.search_results = Load::Failed(e),
            },
        );
    }

    pub fn load_list(&mut self, source: ListSource, page: i32, cx: &mut Context<Self>) {
        self.list_source = source;
        self.list_page = page;
        if page == 0 {
            self.list = Load::Loading;
        }
        self.bg(
            cx,
            move |b| {
                let c = b.client();
                match source {
                    ListSource::Status(s) => c.my_list(s, page),
                    ListSource::Favorites => c.favorites(page),
                    ListSource::History => c.history(page),
                }
                .map_err(|e| e.to_string())
            },
            move |this, r, _| match r {
                Ok(mut new) => {
                    if page > 0 {
                        if let Load::Ready(old) = &mut this.list {
                            let mut items = std::mem::take(&mut old.items);
                            items.append(&mut new.items);
                            new.items = items;
                        }
                    }
                    this.list = Load::Ready(new);
                }
                Err(e) => this.list = Load::Failed(e),
            },
        );
    }

    pub fn open_release(&mut self, id: i64, cx: &mut Context<Self>) {
        self.release = Load::Loading;
        self.push(Screen::Release(id), cx);
        self.bg(
            cx,
            move |b| b.client().release(id).map_err(|e| e.to_string()),
            |this, r, _| this.release = r.map(Load::Ready).unwrap_or_else(Load::Failed),
        );
    }

    pub fn sign_in(&mut self, cx: &mut Context<Self>) {
        let login = self.auth_login.read(cx).text().trim().to_string();
        let password = self.auth_password.read(cx).text().to_string();
        if login.is_empty() || password.is_empty() {
            self.auth_error = Some("Введите логин и пароль".into());
            cx.notify();
            return;
        }
        self.auth_busy = true;
        self.auth_error = None;
        self.bg(
            cx,
            move |b| b.client().sign_in(&login, &password).map_err(|e| e.to_string()),
            |this, r, cx| {
                this.auth_busy = false;
                match r {
                    Ok(session) => {
                        this.backend.token = Some(session.token.clone());
                        this.backend.storage.set(TOKEN_KEY, &session.token);
                        this.backend.storage.set(PROFILE_KEY, &session.profile_id);
                        this.backend.storage.set(LOGIN_KEY, &session.login);
                        this.login = session.login;
                        this.profile_id = session.profile_id;
                        this.auth_password.update(cx, |f, cx| f.set_text("", cx));
                        this.stack.clear();
                        this.toast("Вы вошли в аккаунт", cx);
                        this.load_home(cx);
                    }
                    Err(e) => this.auth_error = Some(e),
                }
            },
        );
    }

    pub fn sign_out(&mut self, cx: &mut Context<Self>) {
        self.backend.token = None;
        self.backend.storage.remove(TOKEN_KEY);
        self.backend.storage.remove(PROFILE_KEY);
        self.login.clear();
        self.profile_id = 0;
        self.profile = Load::Idle;
        self.list = Load::Idle;
        self.home_recs = Load::Idle;
        self.toast("Вы вышли из аккаунта", cx);
    }

    // ───────────── компоненты ─────────────

    /// Горизонтальная лента постеров (главная).
    pub fn strip(&mut self, id: &'static str, items: &[Release], cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let mut row = theme::lock_axis(div().id(id).flex().gap_3().overflow_x_scroll().pb_2());
        for (i, r) in items.iter().enumerate() {
            let rid = r.id;
            let title = r.title().to_string();
            let poster = self.poster(&r.image, 124.0, 176.0, cx);
            row = row.child(
                div()
                    .id((id, i))
                    .w(px(124.))
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.open_release(rid, cx)))
                    .child(poster)
                    .child(div().text_sm().text_color(p.text).line_clamp(2).child(title)),
            );
        }
        row.into_any_element()
    }

    /// Строка релиза в списках.
    pub fn release_row(&mut self, id: &'static str, idx: usize, r: &Release, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let rid = r.id;
        let poster = self.poster(&r.image, 72.0, 102.0, cx);
        let mut meta = Vec::new();
        if !r.year.is_empty() {
            meta.push(r.year.clone());
        }
        if !r.category_name().is_empty() {
            meta.push(r.category_name());
        }
        if !r.episodes_text().is_empty() {
            meta.push(r.episodes_text());
        }
        let mut info = div()
            .flex_1()
            .flex()
            .flex_col()
            .gap_1()
            .overflow_hidden()
            .child(div().font_weight(gpui::FontWeight::SEMIBOLD).text_color(p.text).line_clamp(2).child(r.title().to_string()))
            .child(theme::muted(meta.join(" · "), &p));
        if r.grade > 0.0 {
            info = info.child(div().text_sm().text_color(p.accent).child(format!("★ {:.1}", r.grade)));
        }
        if r.profile_list_status > 0 {
            info = info.child(theme::muted(r.list_status().label(), &p));
        }
        div()
            .id((id, idx))
            .flex()
            .gap_3()
            .p_2()
            .rounded_xl()
            .bg(p.surface)
            .cursor_pointer()
            .hover(move |s| s.bg(p.surface2))
            .on_click(cx.listener(move |this, _, _, cx| this.open_release(rid, cx)))
            .child(poster)
            .child(info)
            .into_any_element()
    }

    pub fn error_box(&self, text: &str, cx: &App) -> AnyElement {
        let p = pal(cx);
        card_text(text, p.danger, cx)
    }

    pub fn loading_box(&self, cx: &App) -> AnyElement {
        let p = pal(cx);
        div().p_6().flex().justify_center().text_color(p.muted).child("Загрузка…").into_any_element()
    }

    pub fn back_header(&self, title: &str, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        div()
            .flex()
            .items_center()
            .gap_3()
            .pb_3()
            .child(theme::button("back", "‹ Назад", &p, false).on_click(cx.listener(|this, _, _, cx| this.pop(cx))))
            .child(div().flex_1().min_w_0().text_lg().font_weight(gpui::FontWeight::BOLD).truncate().child(title.to_string()))
            .into_any_element()
    }
}

fn card_text(text: &str, color: gpui::Rgba, cx: &App) -> AnyElement {
    let p = pal(cx);
    div()
        .p_3()
        .rounded_lg()
        .bg(p.surface)
        .border_1()
        .border_color(color)
        .text_sm()
        .text_color(color)
        .child(SharedString::from(text.to_string()))
        .into_any_element()
}

fn chrono_weekday() -> usize {
    // 0 — понедельник. Считаем по UNIX-времени (1 января 1970 — четверг).
    let days = (anilot_core::storage::now_secs() / 86400.0) as u64;
    ((days + 3) % 7) as usize
}

/// Подпись вкладки: на телефоне короткая, чтобы шесть вкладок помещались в одну строку.
fn tab_label(tab: Tab, mobile: bool) -> &'static str {
    if !mobile {
        return tab.label();
    }
    match tab {
        Tab::Home => "Главная",
        Tab::Schedule => "Эфир",
        Tab::Search => "Поиск",
        Tab::Lists => "Закладки",
        Tab::Downloads => "Загрузки",
        Tab::Settings => "Ещё",
    }
}

impl gpui::Render for AniLotApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use std::sync::atomic::{AtomicU8, Ordering};
        static ICONS: AtomicU8 = AtomicU8::new(2);

        let p = pal(cx);
        let mobile = host::is_mobile();

        // Значки статус-бара: светлые на тёмной теме и наоборот (меняем только при смене темы).
        let light_icons = self.settings.theme == settings::Theme::Dark;
        if ICONS.swap(light_icons as u8, Ordering::Relaxed) != light_icons as u8 {
            host::set_light_status_icons(light_icons);
        }

        // Системные области: вырез / статус-бар сверху, кнопки навигации снизу, клавиатура.
        let inset = host::safe_area();
        let keyboard = host::keyboard_height();
        let keyboard_open = keyboard > 1.0;
        let bottom_pad = if keyboard_open { keyboard } else { inset.bottom };

        let screen = self.stack.last().cloned();
        let body = match &screen {
            Some(s) => self.render_screen(s.clone(), cx),
            None => self.render_tab(cx),
        };

        let gutter = if mobile { 12. } else { 16. };
        let scroll = {
            let key = self.scroll_key();
            self.scrolls.entry(key).or_default().clone()
        };
        let content = theme::lock_axis(
            div()
                .id("content")
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scroll()
                .track_scroll(&scroll),
        )
        // Всё, что не поместилось по ширине, обрезается, а не «вылезает» за экран.
        .overflow_x_hidden()
        .px(px(gutter))
        .pt_3()
        .pb_4()
        .child(div().w_full().min_w_0().max_w(px(920.)).mx_auto().flex().flex_col().gap_3().child(body));

        let mut root = div()
            .size_full()
            .flex()
            .flex_col()
            .bg(p.bg)
            .text_color(p.text)
            .pl(px(inset.left))
            .pr(px(inset.right))
            // Подложка под статус-баром.
            .child(div().w_full().h(px(inset.top)).flex_shrink_0().bg(p.bg))
            .child(content);

        // Нижняя панель вкладок; при открытой клавиатуре она только занимает место — прячем.
        let tabs_visible = screen.is_none() && !keyboard_open;
        let mut tab_bar_height = 0.;
        if tabs_visible {
            tab_bar_height = 62. + bottom_pad;
            let mut bar = div()
                .flex()
                .flex_shrink_0()
                .w_full()
                .bg(p.surface)
                .border_t_1()
                .border_color(p.border)
                .pb(px(bottom_pad));
            // Полупрозрачная «таблетка» под значком активной вкладки.
            let pill = Rgba { a: 0.18, ..p.accent };
            let clear = Rgba { a: 0.0, ..p.accent };
            for tab in Tab::ALL {
                let active = self.tab == tab;
                let color = if active { p.accent } else { p.muted };
                bar = bar.child(
                    div()
                        .id(tab.label())
                        .flex_1()
                        .min_w_0()
                        .h(px(62.))
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap_1()
                        .overflow_hidden()
                        .cursor_pointer()
                        .text_color(color)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.tab = tab;
                            match tab {
                                Tab::Schedule if matches!(this.schedule, Load::Idle) => this.load_schedule(cx),
                                Tab::Lists if matches!(this.list, Load::Idle) && this.is_authorized() => {
                                    let s = this.list_source;
                                    this.load_list(s, 0, cx)
                                }
                                _ => {}
                            }
                            cx.notify();
                        }))
                        .child(
                            div()
                                .w(px(48.))
                                .h(px(28.))
                                .flex_shrink_0()
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .bg(if active { pill } else { clear })
                                .child(icons::icon(tab.icon(), icons::tab_icon_size(), color)),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_weight(if active { gpui::FontWeight::SEMIBOLD } else { gpui::FontWeight::MEDIUM })
                                .whitespace_nowrap()
                                .child(tab_label(tab, mobile)),
                        ),
                );
            }
            root = root.child(bar);
        } else if bottom_pad > 0. {
            // Экран без вкладок: просто отступ под кнопки навигации / клавиатуру.
            root = root.child(div().w_full().h(px(bottom_pad)).flex_shrink_0().bg(p.bg));
        }

        if let Some(t) = &self.toast {
            root = root.child(
                div()
                    .absolute()
                    .bottom(px(tab_bar_height.max(bottom_pad) + 16.))
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .px_4()
                    .child(div().px_4().py_2().rounded_full().bg(p.accent).text_color(p.on_accent).text_sm().child(t.clone())),
            );
        }
        root
    }
}
