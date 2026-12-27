//! Корневое представление: вкладки, стек экранов, асинхронные запросы, кэш обложек.

use crate::backend::{image_key, Backend, LOGIN_KEY, PROFILE_KEY, TOKEN_KEY};
use crate::downloads::DownloadJob;
use crate::host;
use crate::icons::{self, Icon};
use crate::smooth::SmoothScroll;
use crate::social::Social;
use crate::text_field::{dismiss_keyboard, TextField, TextFieldEvent};
use crate::theme::{self, pal, Palette};
use anilot_core::anixart::*;
use anilot_core::aniskip::SkipMarkers;
use anilot_core::download::{self, DownloadedEpisode};
use anilot_core::settings::{self, SavedAccount, Settings};
use anilot_core::sources::ResolvedMedia;
use anilot_core::update::UpdateInfo;
use gpui::{
    div, img, prelude::*, px, AnyElement, App, Context, Entity, MouseButton, ObjectFit, Rgba,
    ScrollHandle, ScrollWheelEvent, SharedString, StyledImage, Window,
};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Через сколько секунд повторять неудавшуюся загрузку обложки.
const IMAGE_RETRY: Duration = Duration::from_secs(20);

/// Как часто собирать готовые обложки в один кадр. На телефоне реже: каждая перерисовка
/// пересобирает всё дерево интерфейса, а обложки приходят десятками.
const IMAGE_POLL: Duration = Duration::from_millis(if cfg!(any(target_os = "android", target_os = "ios")) { 150 } else { 60 });

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Home,
    /// Лента Anixart (статьи каналов).
    Feed,
    /// Расписание: открывается с главной (плитка «Расписание»), в нижней панели его нет.
    Schedule,
    Search,
    Lists,
    /// Свой профиль.
    Profile,
    Downloads,
    Settings,
}

impl Tab {
    pub const ALL: [Tab; 7] = [Tab::Home, Tab::Feed, Tab::Search, Tab::Lists, Tab::Profile, Tab::Downloads, Tab::Settings];

    pub fn label(self) -> &'static str {
        match self {
            Tab::Home => "Главная",
            Tab::Feed => "Лента",
            Tab::Schedule => "Расписание",
            Tab::Search => "Поиск",
            Tab::Lists => "Закладки",
            Tab::Profile => "Профиль",
            Tab::Downloads => "Загрузки",
            Tab::Settings => "Настройки",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Tab::Home => Icon::Home,
            Tab::Feed => Icon::Feed,
            Tab::Schedule => Icon::Schedule,
            Tab::Search => Icon::Search,
            Tab::Lists => Icon::Bookmarks,
            Tab::Profile => Icon::Profile,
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
    /// Встроенный плеер на libmpv (`player_ui.rs`).
    Video,
    /// Серии выбранной озвучки (открывается из списка озвучек `Watch`).
    Episodes(i64),
    /// Страница комментариев релиза (см. `community.rs`).
    Comments(i64),
    UserComments(i64),
    /// Коллекции пользователя (из профиля).
    Collections(i64),
    Collection(i64),
    /// Вкладка «Коллекции»: общий список, мои и избранные.
    CollectionsHub,
    /// Создание (`None`) или редактирование своей коллекции.
    CollectionEditor(Option<i64>),
    /// Комментарии к коллекции.
    CollectionComments(i64),
    /// Видео раскрываются прямо на странице релиза (`ReleasePanel`); вариант оставлен для совместимости.
    #[allow(dead_code)]
    Videos(i64),
    Gallery { urls: Vec<String>, index: usize },
    /// Статья ленты, канал, профиль пользователя и его друзья (см. `social.rs`).
    Article(i64),
    Channel(i64),
    Profile(i64),
    Friends(i64),
    Auth,
    /// Подборки каталога: онгоинги, анонсы, вышедшее, популярное…
    Catalog,
    // Разделы настроек
    SettingsAccount,
    Appearance,
    /// Плеер, качество просмотра, автопропуск и учёт прогресса.
    PlaybackSettings,
    /// Качество и способ открытия скачанных серий, занятое место.
    SettingsDownloads,
    Shikimori,
    /// Подключение, обложки и кэш.
    SettingsNetwork,
    /// Торрент-источники, TorrServer и Prowlarr.
    SettingsTorrents,
    /// О приложении и обновления.
    SettingsAbout,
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

/// Раскрывающиеся блоки страницы релиза.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ReleasePanel {
    None,
    Videos,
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
    /// Плавная прокрутка колесом мыши (см. `smooth.rs`).
    pub smooth: SmoothScroll,
    /// Ширина окна и ширина колонки контента (для адаптивных сеток на ПК, см. `desktop.rs`).
    pub view_w: f32,
    pub content_w: f32,
    /// Перетаскивание ползунка полосы прокрутки: (y курсора в начале, смещение в начале).
    pub bar_drag: Option<(f32, f32)>,
    /// Лента, статьи, каналы и профили.
    pub social: Social,

    pub login: String,
    pub profile_id: i64,

    pub home_watching: Load<Page<Release>>,
    pub home_recs: Load<Page<Release>>,
    /// Баннеры «Обзор» (необязательный блок: при ошибке просто скрывается).
    pub home_interesting: Load<Vec<Interesting>>,
    /// Блоки главной: онгоинги, анонсы, вышедшее, популярное.
    pub home_rows: HashMap<Catalog, Load<Page<Release>>>,
    pub home_discussing: Load<Page<Release>>,

    pub catalog_kind: Catalog,
    pub catalog: Load<Page<Release>>,
    pub catalog_page: i32,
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
    /// Встроенный плеер (libmpv): поверхность, контроллер и последний снимок состояния.
    pub embedded: Option<crate::player_ui::EmbeddedPlayer>,
    pub view_h: f32,
    pub community: crate::community::Community,
    /// Вкладка «Коллекции»: список, страница коллекции и редактор.
    pub collections: crate::collections::Collections,
    pub comment_input: Entity<TextField>,
    /// Комментарий к посту ленты (черновик отдельный от комментариев релиза).
    pub article_input: Entity<TextField>,
    /// Строка поиска на экране «Друзья».
    pub friend_search: Entity<TextField>,
    /// Какой выпадающий список сейчас раскрыт.
    pub open_dropdown: Option<&'static str>,
    pub list_counts: [Option<i64>; 7],
    /// Какая раскрывающаяся панель открыта на странице релиза (комментарии / видео).
    pub release_panel: ReleasePanel,
    /// Низ последнего элемента контента относительно начала области прокрутки (экран, значение): измеряется
    /// при отрисовке, чтобы на ПК нельзя было прокрутить дальше реального конца страницы.
    pub content_bottom: std::rc::Rc<std::cell::RefCell<(String, f32)>>,
    pub videos: Load<Vec<VideoBlock>>,
    pub profile: Load<Profile>,

    pub auth_login: Entity<TextField>,
    pub auth_password: Entity<TextField>,
    pub auth_error: Option<String>,
    pub auth_busy: bool,
    /// Запомненные входы (выбираются одним нажатием на экране входа).
    pub saved_accounts: Vec<SavedAccount>,

    pub shiki: ShikiUi,
    pub update: Option<Result<UpdateInfo, String>>,
    pub update_busy: bool,

    /// Выбор любого цвета акцента: оттенок (0–360), насыщенность и яркость (0–1) и поле HEX.
    pub accent_hsl: (f32, f32, f32),
    pub accent_hex: Entity<TextField>,
    /// Адреса торрент-источников: TorrServer, Prowlarr и ключ API Prowlarr.
    pub torrserver_url: Entity<TextField>,
    pub prowlarr_url: Entity<TextField>,
    pub prowlarr_key: Entity<TextField>,
    /// Запрос на загрузку, ждущий выбора качества.
    pub download_pick: Option<crate::downloads::DownloadPick>,

    /// Фоновые загрузки серий (см. `downloads.rs`).
    pub jobs: Vec<DownloadJob>,
    pub next_job_id: u64,
    pub dl_poller: bool,
    /// Скачанные серии в памяти: список не читается с диска при каждой отрисовке.
    pub downloaded: Vec<DownloadedEpisode>,
    /// Идёт ожидание выбора в системном менеджере паролей.
    pub cred_poller: bool,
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
        let comment_input = cx.new(|cx| TextField::new(cx, "Ваш комментарий", false));
        cx.subscribe(&comment_input, |this, _, ev: &TextFieldEvent, cx| {
            if matches!(ev, TextFieldEvent::Submit) {
                this.send_comment(cx);
            }
        })
        .detach();
        let article_input = cx.new(|cx| TextField::new(cx, "Ваш комментарий", false));
        cx.subscribe(&article_input, |this, _, ev: &TextFieldEvent, cx| {
            if matches!(ev, TextFieldEvent::Submit) {
                this.send_article_comment(cx);
            }
        })
        .detach();
        let friend_search = cx.new(|cx| TextField::new(cx, "Поиск друзей по нику", false));
        cx.subscribe(&friend_search, |this, _, ev: &TextFieldEvent, cx| match ev {
            TextFieldEvent::Submit => this.search_people(0, cx),
            // Список друзей фильтруется по мере набора.
            TextFieldEvent::Changed => cx.notify(),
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
            client_secret: cx.new(|cx| TextField::new(cx, "Client Secret (если есть)", true)),
            code: cx.new(|cx| TextField::new(cx, "Код или ссылка из адресной строки", false)),
            running: false,
            progress: (String::new(), 0.0),
            report: None,
            cancel: Arc::new(AtomicBool::new(false)),
        };
        shiki.nick.update(cx, |f, cx| f.set_text(&settings.last_import_nickname, cx));
        shiki.client_id.update(cx, |f, cx| f.set_text(&settings.shikimori_client_id, cx));
        shiki.client_secret.update(cx, |f, cx| f.set_text(&settings.shikimori_client_secret, cx));

        let torrserver_url = cx.new(|cx| TextField::new(cx, "http://127.0.0.1:8090 (пусто — собственный TorrServer)", false));
        torrserver_url.update(cx, |f, cx| f.set_text(&settings.torrents.torrserver_url, cx));
        let prowlarr_url = cx.new(|cx| TextField::new(cx, "Адрес Prowlarr, например http://127.0.0.1:9696", false));
        prowlarr_url.update(cx, |f, cx| f.set_text(&settings.torrents.prowlarr_url, cx));
        let prowlarr_key = cx.new(|cx| TextField::new(cx, "Ключ API Prowlarr", true));
        prowlarr_key.update(cx, |f, cx| f.set_text(&settings.torrents.prowlarr_key, cx));

        let accent_hex = cx.new(|cx| TextField::new(cx, "HEX, например FF8A1F", false));
        accent_hex.update(cx, |f, cx| f.set_text(&format!("{:06X}", settings.accent & 0xFFFFFF), cx));
        cx.subscribe(&accent_hex, |this, _, ev: &TextFieldEvent, cx| {
            if matches!(ev, TextFieldEvent::Submit) {
                this.apply_accent_hex(cx);
            }
        })
        .detach();
        let accent_hsl = crate::settings_ui::rgb_to_hsl(settings.accent);

        let saved_accounts = settings::saved_accounts(&backend.storage);
        let login: String = backend.storage.get(LOGIN_KEY).unwrap_or_default();
        let profile_id: i64 = backend.storage.get(PROFILE_KEY).unwrap_or(0);
        let downloaded = download::list(&backend.storage);

        let collections = crate::collections::Collections::new(cx);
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
            smooth: SmoothScroll::default(),
            release_panel: ReleasePanel::None,
            content_bottom: Default::default(),
            view_w: 1000.0,
            content_w: 920.0,
            bar_drag: None,
            social: Social::default(),
            login,
            profile_id,
            home_watching: Load::Idle,
            home_recs: Load::Idle,
            home_interesting: Load::Idle,
            home_rows: HashMap::new(),
            home_discussing: Load::Idle,
            catalog_kind: Catalog::Popular,
            catalog: Load::Idle,
            catalog_page: 0,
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
            embedded: None,
            view_h: 0.0,
            community: Default::default(),
            collections,
            comment_input,
            article_input,
            friend_search,
            open_dropdown: None,
            list_counts: [None; 7],
            videos: Load::Idle,
            profile: Load::Idle,
            auth_login,
            auth_password,
            auth_error: None,
            auth_busy: false,
            saved_accounts,
            shiki,
            update: None,
            update_busy: false,
            accent_hsl,
            accent_hex,
            torrserver_url,
            prowlarr_url,
            prowlarr_key,
            download_pick: None,
            jobs: Vec::new(),
            next_job_id: 0,
            dl_poller: false,
            downloaded,
            cred_poller: false,
        };
        app.load_home(cx);
        app.revalidate_session(cx);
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
    pub(crate) fn scroll_key(&self) -> String {
        match self.stack.last() {
            Some(screen) => format!("screen:{}:{:?}", self.stack.len(), screen),
            None => format!("tab:{:?}", self.tab),
        }
    }

    pub fn push(&mut self, screen: Screen, cx: &mut Context<Self>) {
        self.open_dropdown = None;
        self.stack.push(screen);
        // Новый экран всегда открывается с самого верха.
        let key = self.scroll_key();
        self.scrolls.remove(&key);
        cx.notify();
    }

    pub fn pop(&mut self, cx: &mut Context<Self>) {
        let key = self.scroll_key();
        self.scrolls.remove(&key);
        self.open_dropdown = None;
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
    /// Небольшие картинки (постеры) хранятся в виде уменьшенных копий — так лента грузится и рисуется быстрее.
    pub fn poster(&mut self, url: &str, w: f32, h: f32, cx: &mut Context<Self>) -> AnyElement {
        self.poster_shaped(url, w, h, false, cx)
    }

    /// То же, но `round = true` — круг (аватары). `overflow_hidden` в GPUI обрезает только по
    /// прямоугольнику и скругления родителя не учитывает, поэтому картинка скругляется сама:
    /// раньше аватар на экране профиля был квадратным внутри круглой рамки.
    pub fn poster_shaped(&mut self, url: &str, w: f32, h: f32, round: bool, cx: &mut Context<Self>) -> AnyElement {
        let bg = pal(cx).surface2;
        let frame = move || {
            let f = div().w(px(w)).h(px(h)).flex_shrink_0().overflow_hidden().bg(bg);
            if round { f.rounded_full() } else { f.rounded_lg() }
        };
        let picture = move |path: std::path::PathBuf| {
            let image = img(path).w(px(w)).h(px(h)).object_fit(ObjectFit::Cover);
            let image = if round { image.rounded_full() } else { image.rounded_lg() };
            frame().child(image).into_any_element()
        };
        if url.is_empty() {
            return frame().into_any_element();
        }
        let thumb = w.max(h) <= 420.0;
        let key = image_key(url, thumb);
        if self.ready_images.contains(&key) {
            return picture(self.backend.image_path(url, thumb));
        }
        if let Some(at) = self.failed_images.get(&key) {
            if at.elapsed() < IMAGE_RETRY {
                return frame().into_any_element();
            }
            self.failed_images.remove(&key);
            self.requested_images.remove(&key);
        }
        if !self.requested_images.contains(&key) {
            let path = self.backend.image_path(url, thumb);
            if path.exists() {
                self.ready_images.insert(key);
                return picture(path);
            }
            self.requested_images.insert(key);
            self.backend.request_image(url, thumb);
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
            cx.background_executor().timer(IMAGE_POLL).await;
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

    /// Блоки главной, которые идут сразу после «Рекомендовано».
    pub const HOME_ROWS: [Catalog; 4] = [Catalog::Ongoing, Catalog::Announced, Catalog::Finished, Catalog::Popular];

    pub fn load_home(&mut self, cx: &mut Context<Self>) {
        self.home_watching = Load::Loading;
        self.home_recs = Load::Loading;
        self.home_interesting = Load::Loading;
        self.home_discussing = Load::Loading;
        for kind in Self::HOME_ROWS {
            self.home_rows.insert(kind, Load::Loading);
            self.bg(
                cx,
                move |b| b.client().catalog(kind, 0).map_err(|e| e.to_string()),
                move |this, r, _| {
                    this.home_rows.insert(kind, r.map(Load::Ready).unwrap_or_else(Load::Failed));
                },
            );
        }
        self.bg(
            cx,
            |b| b.client().discover_interesting().map_err(|e| e.to_string()),
            |this, r, _| this.home_interesting = r.map(Load::Ready).unwrap_or_else(Load::Failed),
        );
        self.bg(
            cx,
            |b| b.client().discover_discussing().map_err(|e| e.to_string()),
            |this, r, _| this.home_discussing = r.map(Load::Ready).unwrap_or_else(Load::Failed),
        );
        self.bg(
            cx,
            |b| b.client().discover_watching(0).map_err(|e| e.to_string()),
            |this, r, _| this.home_watching = r.map(Load::Ready).unwrap_or_else(Load::Failed),
        );
        // Расписание нужно главной для блока «Сегодня в эфире».
        if !matches!(self.schedule, Load::Ready(_) | Load::Loading) {
            self.load_schedule(cx);
        }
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

    /// Открывает экран подборок каталога на выбранной вкладке.
    pub fn open_catalog(&mut self, kind: Catalog, cx: &mut Context<Self>) {
        self.push(Screen::Catalog, cx);
        self.load_catalog(kind, 0, cx);
    }

    pub fn load_catalog(&mut self, kind: Catalog, page: i32, cx: &mut Context<Self>) {
        self.catalog_kind = kind;
        self.catalog_page = page;
        if page == 0 {
            self.catalog = Load::Loading;
            self.scrolls.remove(&self.scroll_key());
        }
        self.bg(
            cx,
            move |b| b.client().catalog(kind, page).map_err(|e| e.to_string()),
            move |this, r, _| {
                // Пока грузилась страница, пользователь мог переключить вкладку.
                if this.catalog_kind != kind {
                    return;
                }
                match r {
                    Ok(mut new) => {
                        if page > 0 {
                            if let Load::Ready(old) = &mut this.catalog {
                                let mut items = std::mem::take(&mut old.items);
                                items.append(&mut new.items);
                                new.items = items;
                            }
                        }
                        this.catalog = Load::Ready(new);
                    }
                    Err(e) => this.catalog = Load::Failed(e),
                }
            },
        );
    }

    /// Переключение вкладки нижней панели (общий путь для панели и ссылок «Всё расписание»).
    pub fn select_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.tab = tab;
        match tab {
            Tab::Downloads => self.refresh_downloads(),
            Tab::Feed | Tab::Profile => self.enter_social_tab(tab, cx),
            Tab::Schedule if matches!(self.schedule, Load::Idle | Load::Failed(_)) => self.load_schedule(cx),
            Tab::Lists if matches!(self.list, Load::Idle) && self.is_authorized() => {
                let s = self.list_source;
                self.load_list(s, 0, cx)
            }
            _ => {}
        }
        cx.notify();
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
        if page == 0 {
            self.load_list_counts(cx);
        }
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
        self.release_panel = ReleasePanel::None;
        self.watch = None;
        self.push(Screen::Release(id), cx);
        self.load_release(id, cx);
    }

    /// Загружает страницу релиза (и повторно — при возврате с другого релиза).
    pub fn load_release(&mut self, id: i64, cx: &mut Context<Self>) {
        self.release = Load::Loading;
        self.load_comment_preview(id, cx);
        self.bg(
            cx,
            move |b| b.client().release(id).map_err(|e| e.to_string()),
            move |this, r, cx| {
                this.release = r.map(Load::Ready).unwrap_or_else(Load::Failed);
                // Озвучки загружаются заранее, чтобы экран после «Смотреть» открывался без ожидания.
                let playable = matches!(&this.release, Load::Ready(rel) if rel.id == id && !rel.is_play_disabled);
                if playable {
                    this.begin_watch(id, false, cx);
                }
            },
        );
    }

    /// Вход по тому, что введено в полях.
    pub fn sign_in(&mut self, cx: &mut Context<Self>) {
        let login = self.auth_login.read(cx).text().trim().to_string();
        let password = self.auth_password.read(cx).text().to_string();
        if login.is_empty() || password.is_empty() {
            self.auth_error = Some("Введите логин и пароль".into());
            cx.notify();
            return;
        }
        self.sign_in_with(login, password, false, cx);
    }

    /// Вход одним нажатием по запомненному аккаунту.
    pub fn sign_in_saved(&mut self, login: &str, cx: &mut Context<Self>) {
        if self.auth_busy {
            return;
        }
        let Some(account) = self.saved_accounts.iter().find(|a| a.login == login).cloned() else { return };
        let Some(password) = account.password(&self.backend.storage) else {
            self.auth_error = Some("Не удалось прочитать сохранённый пароль — введите его вручную".into());
            cx.notify();
            return;
        };
        self.auth_login.update(cx, |f, cx| f.set_text(&account.login, cx));
        self.sign_in_with(account.login, password, false, cx);
    }

    /// Убирает сохранённый пароль (сам аккаунт Anixart остаётся как был).
    pub fn forget_saved(&mut self, login: &str, cx: &mut Context<Self>) {
        settings::forget_account(&self.backend.storage, login);
        self.saved_accounts = settings::saved_accounts(&self.backend.storage);
        self.toast("Сохранённый пароль удалён", cx);
    }

    /// `silent` — тихий повторный вход при истёкшей сессии: без закрытия экранов и лишних сообщений.
    fn sign_in_with(&mut self, login: String, password: String, silent: bool, cx: &mut Context<Self>) {
        self.auth_busy = true;
        self.auth_error = None;
        cx.notify();
        if !silent {
            // Системный менеджер паролей (Android): начинаем сеанс, чтобы после входа он предложил сохранение.
            host::credentials_begin();
        }
        let remember = self.settings.remember_password;
        let typed = login.clone();
        let typed_password = password.clone();
        self.bg(
            cx,
            move |b| b.client().sign_in(&login, &password).map_err(|e| e.to_string()),
            move |this, r, cx| {
                this.auth_busy = false;
                match r {
                    Ok(session) => {
                        this.backend.token = Some(session.token.clone());
                        this.backend.storage.set(TOKEN_KEY, &session.token);
                        this.backend.storage.set(PROFILE_KEY, &session.profile_id);
                        this.backend.storage.set(LOGIN_KEY, &session.login);
                        if remember {
                            settings::remember_account(&this.backend.storage, &typed, &session.login, &typed_password);
                        }
                        // Вход — важные данные: не ждём фоновой записи.
                        this.backend.storage.flush();
                        if !silent {
                            host::credentials_save(&typed, &typed_password);
                        }
                        this.saved_accounts = settings::saved_accounts(&this.backend.storage);
                        this.login = session.login;
                        this.profile_id = session.profile_id;
                        this.auth_password.update(cx, |f, cx| f.set_text("", cx));
                        if !silent {
                            this.stack.clear();
                            this.toast("Вы вошли в аккаунт", cx);
                        }
                        this.list = Load::Idle;
                        this.load_home(cx);
                    }
                    Err(e) if silent => {
                        this.toast(format!("Сессия истекла, войдите снова ({e})"), cx);
                        this.sign_out_quiet();
                        this.push(Screen::Auth, cx);
                    }
                    Err(e) => this.auth_error = Some(e),
                }
            },
        );
    }

    /// Открывает системный список сохранённых паролей; выбранный вход выполняется сразу.
    pub fn pick_from_password_manager(&mut self, cx: &mut Context<Self>) {
        host::credentials_request();
        if self.cred_poller {
            return;
        }
        self.cred_poller = true;
        cx.spawn(async move |this, cx| {
            // Ждём выбора пользователя не дольше двух минут.
            for _ in 0..240 {
                cx.background_executor().timer(Duration::from_millis(500)).await;
                let stop = this
                    .update(cx, |this, cx| {
                        if !matches!(this.stack.last(), Some(Screen::Auth)) {
                            return true;
                        }
                        match host::credentials_take() {
                            Some((login, password)) => {
                                this.auth_login.update(cx, |f, cx| f.set_text(&login, cx));
                                this.sign_in_with(login, password, false, cx);
                                true
                            }
                            None => false,
                        }
                    })
                    .unwrap_or(true);
                if stop {
                    break;
                }
            }
            this.update(cx, |this, _| this.cred_poller = false).ok();
        })
        .detach();
    }

    /// При запуске проверяет, что запомненная сессия ещё жива. Если сервер отверг токен и пароль
    /// сохранён — тихо входит заново, чтобы пользователю не приходилось вводить данные снова.
    pub fn revalidate_session(&mut self, cx: &mut Context<Self>) {
        if !self.is_authorized() || self.profile_id <= 0 {
            return;
        }
        let pid = self.profile_id;
        self.bg(
            cx,
            move |b| b.client().session_valid(pid),
            |this, r, cx| {
                // Нет сети (Err) или токен рабочий — ничего не делаем.
                if !matches!(r, Ok(false)) {
                    return;
                }
                let account = this.saved_accounts.iter().find(|a| a.matches(&this.login)).cloned();
                match account.and_then(|a| a.password(&this.backend.storage).map(|p| (a.login, p))) {
                    Some((login, password)) => this.sign_in_with(login, password, true, cx),
                    // Пароль не сохранён: код ответа сервера не даёт уверенности, что сессия
                    // действительно истекла, поэтому пользователя не разлогиниваем.
                    None => {}
                }
            },
        );
    }

    fn sign_out_quiet(&mut self) {
        self.backend.token = None;
        self.backend.storage.remove(TOKEN_KEY);
        self.backend.storage.remove(PROFILE_KEY);
        self.login.clear();
        self.profile_id = 0;
        self.profile = Load::Idle;
        self.list = Load::Idle;
        self.list_counts = [None; 7];
        self.community = Default::default();
        self.home_recs = Load::Idle;
        self.reset_social_for_user();
    }

    /// Выход из аккаунта. Запомненные пароли остаются — войти снова можно одним нажатием.
    pub fn sign_out(&mut self, cx: &mut Context<Self>) {
        self.sign_out_quiet();
        self.toast("Вы вышли из аккаунта", cx);
    }

    // ───────────── компоненты ─────────────

    /// Горизонтальная лента постеров (главная): оценка поверх обложки, под названием — серии или год.
    pub fn strip(&mut self, id: &'static str, items: &[Release], cx: &mut Context<Self>) -> AnyElement {
        // На ПК горизонтальную ленту мышью не прокрутить — показываем ряд постеров во всю ширину.
        if !host::is_mobile() {
            return self.poster_grid(id, items, 1, cx);
        }
        let p = pal(cx);
        let (pw, ph) = (124.0, 176.0);
        let mut row = theme::lock_axis(div().id(id).flex().gap_3().overflow_x_scroll().pb_2());
        for (i, r) in items.iter().enumerate() {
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
                .on_click(cx.listener(move |this, _, _, cx| this.open_release(rid, cx)))
                .child(cover)
                .child(div().text_sm().text_color(p.text).line_clamp(2).child(title));
            if !sub.is_empty() {
                card = card.child(div().text_xs().text_color(p.muted).truncate().child(sub));
            }
            row = row.child(card);
        }
        row.into_any_element()
    }

    /// Строка релиза в списках.
    pub fn release_row(&mut self, id: &'static str, idx: usize, r: &Release, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let rid = r.id;
        let (rw, rh) = if host::is_mobile() { (72.0, 102.0) } else { (84.0, 120.0) };
        let poster = self.poster(&r.image, rw, rh, cx);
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
            .min_w_0()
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

pub(crate) fn chrono_weekday() -> usize {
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
        Tab::Feed => "Лента",
        Tab::Schedule => "Эфир",
        Tab::Search => "Поиск",
        Tab::Lists => "Закладки",
        Tab::Profile => "Профиль",
        Tab::Downloads => "Загрузки",
        Tab::Settings => "Ещё",
    }
}

impl gpui::Render for AniLotApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use std::sync::atomic::{AtomicU8, Ordering};
        static ICONS: AtomicU8 = AtomicU8::new(2);

        let p = pal(cx);
        let mobile = host::is_mobile();
        crate::plane_host::remember(window, cx);
        // Обложки, запрошенные в этом кадре (текущий экран), обгоняют хвост предыдущей очереди.
        self.backend.images.new_batch();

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

        // Размеры окна нужны до построения экрана: от них зависят сетки (на ПК).
        self.update_layout(window);
        // Полноэкранный режим окна определяет раскладку экрана видео (см. `render_video_fullscreen`).
        let fullscreen = window.is_fullscreen();
        if let Some(e) = self.embedded.as_mut() {
            e.set_fullscreen(fullscreen);
        }
        // Ушли с экрана видео (назад, другая вкладка) — освобождаем плеер.
        if self.embedded.is_some() && !matches!(self.stack.last(), Some(Screen::Video)) {
            self.close_embedded(cx);
        }

        let screen = self.stack.last().cloned();
        let body = match &screen {
            Some(s) => self.render_screen(s.clone(), cx),
            None => self.render_tab(cx),
        };

        // ПК, полный экран плеера: без боковой панели и отступов — видео занимает всё окно.
        // Если видео лежит ПОД прозрачным окном (Wayland `wl_subsurface`, X11, Windows — `plane_host::hole_active`), корень
        // нельзя закрашивать: чёрный фон перекрыл бы видео, и в полном экране осталась бы одна чёрная картинка.
        if !mobile && fullscreen && matches!(screen, Some(Screen::Video)) && self.embedded.is_some() {
            let root = div().size_full();
            let root = if crate::plane_host::hole_active() { root } else { root.bg(gpui::rgb(0x000000)) };
            return root.child(body).into_any_element();
        }
        // ПК: боковая панель + контент во всю ширину окна (см. `desktop.rs`).
        if !mobile {
            return self.render_desktop_shell(window, body, cx);
        }

        let gutter = 12.;
        let scroll = {
            let key = self.scroll_key();
            self.scrolls.entry(key).or_default().clone()
        };
        // Плавная прокрутка: один шаг анимации на кадр, пока положение догоняет цель.
        if self.smooth.step(&self.scroll_key(), &scroll) {
            window.request_animation_frame();
        }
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
        // Прокрутка списка прячет клавиатуру (как «потянуть вниз» в iOS-приложениях).
        .on_scroll_wheel(cx.listener(|this, ev: &ScrollWheelEvent, window, cx| {
            // Колесо мыши: превращаем «щелчок» в плавное движение (тачпад и касания не трогаем).
            let key = this.scroll_key();
            let handle = this.scrolls.entry(key.clone()).or_default().clone();
            if this.smooth.on_wheel(&key, &handle, ev, window.line_height(), crate::smooth::max_scroll(&handle)) {
                cx.notify();
            }
            if host::is_mobile() && (host::input_active() || host::keyboard_height() > 1.0) {
                dismiss_keyboard(window, cx);
                cx.notify();
            }
        }))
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
            // Нажатие мимо поля ввода убирает клавиатуру. Само поле гасит это событие у себя.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, window, cx| {
                    if host::is_mobile() && (host::input_active() || host::keyboard_height() > 1.0) {
                        dismiss_keyboard(window, cx);
                        cx.notify();
                    }
                }),
            )
            .pl(px(inset.left))
            .pr(px(inset.right))
            // Подложка под статус-баром.
            .child(div().w_full().h(px(inset.top)).flex_shrink_0().bg(p.bg))
            .child(content);

        // Кнопка «Готово» над клавиатурой: на iPhone без неё клавиатуру было нечем убрать.
        if mobile && (keyboard_open || host::input_active()) {
            root = root.child(
                div()
                    .w_full()
                    .flex_shrink_0()
                    .flex()
                    .justify_end()
                    .px_3()
                    .py_1()
                    .bg(p.surface)
                    .border_t_1()
                    .border_color(p.border)
                    .child(theme::button("kb-done", "Готово", &p, true).on_click(cx.listener(|_, _, window, cx| {
                        dismiss_keyboard(window, cx);
                        cx.notify();
                    }))),
            );
        }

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
                        .on_click(cx.listener(move |this, _, _, cx| this.select_tab(tab, cx)))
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
        if let Some(overlay) = self.render_download_pick(cx) {
            root = root.child(overlay);
        }
        root.into_any_element()
    }
}
