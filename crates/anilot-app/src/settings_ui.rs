//! Настройки, внешний вид, плеер, синхронизация с Shikimori, проверка обновлений.

use crate::app::*;
use crate::backend::format_size;
use crate::theme::{self, pal};
use anilot_core::settings::{self, DefaultPlayer, Theme};
use anilot_core::shikimori::{self, Shikimori};
use anilot_core::{download, update, APP_VERSION};
use gpui::{div, prelude::*, px, rgb, AnyElement, App, Context, ElementId, Rgba, SharedString};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const REPO_URL: &str = "https://github.com/vilefex/AniLot";

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> u32 {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let to = |v: f32| ((v + m) * 255.0).round() as u32;
    (to(r) << 16) | (to(g) << 8) | to(b)
}

impl AniLotApp {
    pub(crate) fn toggle_row(
        &mut self,
        id: impl Into<ElementId>,
        label: &str,
        value: bool,
        cx: &mut Context<Self>,
        on_toggle: impl Fn(&mut Self) + 'static,
    ) -> AnyElement {
        let p = pal(cx);
        div()
            .id(id)
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .w_full()
            .min_w_0()
            .px_3()
            .py_3()
            .rounded_lg()
            .bg(p.surface)
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                on_toggle(this);
                this.save_settings(cx);
            }))
            .child(div().flex_1().min_w_0().text_sm().child(label.to_string()))
            .child(
                div()
                    .flex_shrink_0()
                    .w(px(44.))
                    .h(px(24.))
                    .rounded_full()
                    .bg(if value { p.accent } else { p.surface2 })
                    .flex()
                    .items_center()
                    .px_0p5()
                    .justify_start()
                    .child(div().ml(px(if value { 20. } else { 0. })).size(px(20.)).rounded_full().bg(rgb(0xFFFFFF))),
            )
            .into_any_element()
    }

    /// Пункт-раздел настроек: значок, название, пояснение, стрелка.
    fn nav_row(&mut self, id: &'static str, icon: &str, title: &str, subtitle: String, screen: Screen, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        div()
            .id(id)
            .flex()
            .items_center()
            .gap_3()
            .w_full()
            .min_w_0()
            .px_3()
            .py_2p5()
            .rounded_xl()
            .bg(p.surface)
            .border_1()
            .border_color(p.border)
            .cursor_pointer()
            .hover(move |s| s.bg(p.surface2))
            .on_click(cx.listener(move |this, _, _, cx| this.push(screen.clone(), cx)))
            .child(
                div()
                    .flex_shrink_0()
                    .size(px(40.))
                    .rounded_lg()
                    .bg(Rgba { a: 0.16, ..p.accent })
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_lg()
                    .child(icon.to_string()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().font_weight(gpui::FontWeight::MEDIUM).truncate().child(title.to_string()))
                    .child(div().text_sm().text_color(p.muted).truncate().child(subtitle)),
            )
            .child(div().flex_shrink_0().text_xl().text_color(p.muted).child("›"))
            .into_any_element()
    }

    /// Подзаголовок раздела внутри экрана настроек.
    fn group_title(&self, text: &str, cx: &App) -> AnyElement {
        theme::section(text.to_string(), &pal(cx)).into_any_element()
    }

    /// Пояснение под переключателями.
    fn note(&self, text: impl Into<SharedString>, cx: &App) -> AnyElement {
        div().px_1().child(theme::muted(text, &pal(cx))).into_any_element()
    }

    /// Работает ли возврат позиции из плеера: только mpv на ПК записывает состояние, которое мы читаем.
    fn tracking_supported(&self) -> bool {
        cfg!(not(any(target_os = "android", target_os = "ios"))) && self.settings.player == DefaultPlayer::Mpv
    }

    pub fn render_settings(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let mut col = div().flex().flex_col().gap_2().child(theme::heading("Настройки", &p));

        // Карточка аккаунта
        let authorized = self.is_authorized();
        let initial = if authorized { self.login.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default() } else { "?".into() };
        let (title, sub) = if authorized {
            (self.login.clone(), "Аккаунт Anixart".to_string())
        } else {
            ("Вы не вошли".to_string(), "Нужен для закладок, истории и синхронизации".to_string())
        };
        let action = if authorized {
            theme::button("logout", "Выйти", &p, false).on_click(cx.listener(|this, _, _, cx| this.sign_out(cx)))
        } else {
            theme::button("login", "Войти", &p, true).on_click(cx.listener(|this, _, _, cx| this.push(Screen::Auth, cx)))
        };
        col = col.child(
            theme::card(&p).flex().items_center().gap_3().child(avatar(&initial, 48., &p)).child(
                div().flex_1().min_w_0().flex().flex_col()
                    .child(div().font_weight(gpui::FontWeight::BOLD).truncate().child(title))
                    .child(theme::muted(sub, &p)),
            ).child(action.flex_shrink_0()),
        );

        // Основное
        col = col.child(self.group_title("Основное", cx));
        let acc_sub = match self.saved_accounts.len() {
            0 => "Вход и запомненные пароли".to_string(),
            n => format!("Запомнено аккаунтов: {n}"),
        };
        col = col.child(self.nav_row("nav-account", "👤", "Аккаунт", acc_sub, Screen::SettingsAccount, cx));
        let look = format!("{} тема, свой цвет акцента", if self.settings.theme == Theme::Dark { "Тёмная" } else { "Светлая" });
        col = col.child(self.nav_row("nav-look", "🎨", "Внешний вид", look, Screen::Appearance, cx));

        // Просмотр
        col = col.child(self.group_title("Просмотр", cx));
        let quality = if self.settings.preferred_quality == "auto" { "авто".to_string() } else { format!("{}p", self.settings.preferred_quality) };
        col = col.child(self.nav_row("nav-play", "🎬", "Плеер", format!("{} · качество {quality}", self.settings.player.label()), Screen::PlaybackSettings, cx));
        col = col.child(self.nav_row("nav-behavior", "⏭", "Воспроизведение", "Источник, AniSkip, следующая серия".into(), Screen::SettingsBehavior, cx));

        // Сервисы
        col = col.child(self.group_title("Сервисы", cx));
        let shiki = self.shikimori(cx, "", "").nickname().map(|n| format!("Подключён: {n}")).unwrap_or_else(|| "Синхронизация списков".into());
        col = col.child(self.nav_row("nav-shiki", "🔄", "Shikimori", shiki, Screen::Shikimori, cx));
        col = col.child(self.nav_row("nav-net", "🌐", "Сеть и картинки", "Резервный адрес API, прокси для обложек".into(), Screen::SettingsNetwork, cx));

        // Приложение
        col = col.child(self.group_title("Приложение", cx));
        col = col.child(self.nav_row("nav-data", "💾", "Данные и кэш", "Обложки, загрузки, история поиска".into(), Screen::SettingsData, cx));
        // Раздел обновлений показываем только если сборка знает, где искать релизы.
        if update::update_repo().is_some() {
            let sub = match &self.update {
                Some(Ok(info)) if info.is_newer => format!("Доступна версия {}", info.tag),
                _ => format!("Установлена версия {APP_VERSION}"),
            };
            col = col.child(self.nav_row("nav-upd", "⬇", "Обновления", sub, Screen::SettingsUpdates, cx));
        }
        col = col.child(self.nav_row("nav-about", "ℹ", "О приложении", format!("AniLot {APP_VERSION}"), Screen::SettingsAbout, cx));
        col.into_any_element()
    }

    // ───────────────────────── Аккаунт ─────────────────────────

    pub fn render_settings_account(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let mut col = div().flex().flex_col().gap_2().child(self.back_header("Аккаунт", cx));
        if self.is_authorized() {
            col = col.child(
                theme::card(&p).flex().items_center().gap_3()
                    .child(avatar(&self.login.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default(), 44., &p))
                    .child(div().flex_1().min_w_0().flex().flex_col()
                        .child(div().font_weight(gpui::FontWeight::BOLD).truncate().child(self.login.clone()))
                        .child(div().text_sm().text_color(p.success).child("Вы вошли в Anixart")))
                    .child(theme::button("acc-logout", "Выйти", &p, false).flex_shrink_0().on_click(cx.listener(|this, _, _, cx| this.sign_out(cx)))),
            );
        } else {
            col = col.child(
                theme::card(&p).flex().items_center().gap_3()
                    .child(div().flex_1().min_w_0().flex().flex_col()
                        .child(div().font_weight(gpui::FontWeight::BOLD).child("Вы не вошли"))
                        .child(theme::muted("Закладки, история и оценки доступны после входа", &p)))
                    .child(theme::button("acc-login", "Войти", &p, true).flex_shrink_0().on_click(cx.listener(|this, _, _, cx| this.push(Screen::Auth, cx)))),
            );
        }

        col = col.child(self.group_title("Запомненный вход", cx));
        let remember = self.settings.remember_password;
        col = col.child(self.toggle_row("t-remember-pass", "Запоминать пароль на этом устройстве", remember, cx, |t| t.settings.remember_password = !t.settings.remember_password));
        col = col.child(self.note("После выхода можно войти снова одним нажатием: выберите аккаунт на экране входа. Пароль хранится только в закрытой папке приложения на этом устройстве.", cx));

        let accounts = self.saved_accounts.clone();
        if !accounts.is_empty() {
            col = col.child(self.group_title("Сохранённые аккаунты", cx));
            for (i, acc) in accounts.into_iter().enumerate() {
                let (login_in, login_del) = (acc.login.clone(), acc.login.clone());
                col = col.child(
                    theme::card(&p).flex().items_center().gap_3()
                        .child(avatar(&acc.display_name().chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default(), 36., &p))
                        .child(div().flex_1().min_w_0().flex().flex_col()
                            .child(div().font_weight(gpui::FontWeight::MEDIUM).truncate().child(acc.display_name().to_string()))
                            .child(div().text_sm().text_color(p.muted).truncate().child(acc.login.clone())))
                        .child(theme::chip(("acc-use", i), "Войти", true, &p).on_click(cx.listener(move |this, _, _, cx| this.sign_in_saved(&login_in, cx))))
                        .child(theme::chip(("acc-del", i), "Забыть", false, &p).on_click(cx.listener(move |this, _, _, cx| this.forget_saved(&login_del, cx)))),
                );
            }
        }
        col.into_any_element()
    }

    // ───────────────────────── Воспроизведение ─────────────────────────

    pub fn render_settings_behavior(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let s = self.settings.clone();
        let mut col = div().flex().flex_col().gap_2().child(self.back_header("Воспроизведение", cx));

        col = col.child(self.group_title("Серии", cx));
        col = col.child(self.toggle_row("t-remember", "Запоминать озвучку и источник", s.remember_source, cx, |t| t.settings.remember_source = !t.settings.remember_source));

        col = col.child(self.group_title("AniSkip", cx));
        col = col.child(self.toggle_row("t-aniskip", "Искать метки опенингов и эндингов", s.aniskip, cx, |t| t.settings.aniskip = !t.settings.aniskip));

        if self.tracking_supported() {
            col = col.child(self.toggle_row("t-autoskip", "Автоматически пропускать опенинг и эндинг", s.auto_skip, cx, |t| t.settings.auto_skip = !t.settings.auto_skip));
            col = col.child(self.group_title("Прогресс просмотра", cx));
            col = col.child(self.toggle_row("t-next", "Автоматически запускать следующую серию", s.auto_next, cx, |t| t.settings.auto_next = !t.settings.auto_next));
            col = col.child(self.toggle_row("t-pos", "Запоминать позицию просмотра", s.save_position, cx, |t| t.settings.save_position = !t.settings.save_position));
            col = col.child(self.toggle_row("t-mark", "Отмечать серию просмотренной в конце", s.mark_watched, cx, |t| t.settings.mark_watched = !t.settings.mark_watched));
        } else {
            // Эти параметры физически не работают без возврата позиции из плеера — не показываем «мёртвые» переключатели.
            col = col.child(
                theme::card(&p).flex().flex_col().gap_1()
                    .child(div().font_weight(gpui::FontWeight::MEDIUM).child("Автопропуск и учёт прогресса недоступны"))
                    .child(theme::muted(
                        format!("Автопропуск опенинга, автоматическая следующая серия, запоминание позиции и отметка «просмотрено» работают, только когда серия открыта в mpv на компьютере: именно он сообщает приложению, где остановился просмотр. Сейчас выбран плеер «{}».", s.player.label()),
                        &p,
                    )),
            );
        }
        col.into_any_element()
    }

    // ───────────────────────── Сеть ─────────────────────────

    pub fn render_settings_network(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut col = div().flex().flex_col().gap_2().child(self.back_header("Сеть и картинки", cx));
        col = col.child(self.group_title("Подключение к Anixart", cx));
        let alt = self.settings.alternative_connection;
        col = col.child(self.toggle_row("alt-conn", "Альтернативное подключение", alt, cx, |this| this.settings.alternative_connection = !this.settings.alternative_connection));
        col = col.child(self.note("Использует резервный адрес API. Включите, если приложение не может загрузить ленту или войти в аккаунт.", cx));

        col = col.child(self.group_title("Обложки", cx));
        let proxy = self.settings.image_proxy_enabled;
        col = col.child(self.toggle_row("img-proxy", "Прокси, если CDN обложек недоступен", proxy, cx, |this| this.settings.image_proxy_enabled = !this.settings.image_proxy_enabled));
        col = col.child(self.note("Обложки загружаются параллельно и сохраняются на устройстве в уменьшенном виде, поэтому лента открывается быстро, а повторные просмотры не требуют сети. Прокси подключается только если основной адрес не отвечает.", cx));
        col.into_any_element()
    }

    // ───────────────────────── Данные ─────────────────────────

    pub fn render_settings_data(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let cache_size = dir_size(&self.backend.image_dir());
        let dl = download::total_size(&self.backend.storage);
        let mut col = div().flex().flex_col().gap_2().child(self.back_header("Данные и кэш", cx));
        col = col.child(
            theme::card(&p).flex().flex_col().gap_2()
                .child(stat_line("Кэш обложек", format_size(cache_size), &p))
                .child(stat_line("Скачанные серии", format_size(dl), &p))
                .child(stat_line("Лимит кэша обложек", format_size(self.settings.max_cache_bytes), &p)),
        );
        col = col.child(self.group_title("Очистка", cx));
        col = col.child(
            div().flex().flex_wrap().gap_2()
                .child(theme::button("clear-img", "Очистить кэш обложек", &p, false).on_click(cx.listener(|this, _, _, cx| {
                    let freed = this.backend.clear_image_cache();
                    this.requested_images.clear();
                    this.ready_images.clear();
                    this.failed_images.clear();
                    this.toast(format!("Освобождено {}", format_size(freed)), cx);
                })))
                .child(theme::button("clear-hist", "Очистить историю поиска", &p, false).on_click(cx.listener(|this, _, _, cx| {
                    settings::clear_search_history(&this.backend.storage);
                    this.toast("История поиска очищена", cx);
                }))),
        );
        col = col.child(self.note("Скачанные серии удаляются на вкладке «Загрузки».", cx));
        col.into_any_element()
    }

    // ───────────────────────── Обновления ─────────────────────────

    pub fn render_settings_updates(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let mut col = div().flex().flex_col().gap_2().child(self.back_header("Обновления", cx));
        let mut upd = div().flex().flex_col().gap_2().child(theme::muted(format!("Установлена версия {APP_VERSION}"), &p));
        match &self.update {
            Some(Ok(info)) => {
                let text = if info.is_newer { format!("Доступна новая версия: {}", info.name) } else { format!("Установлена последняя версия ({})", info.tag) };
                upd = upd.child(div().text_color(if info.is_newer { p.accent } else { p.success }).child(text));
                if info.is_newer {
                    let page = info.page_url.clone();
                    upd = upd.child(theme::button("upd-page", "Страница релиза", &p, false).on_click(cx.listener(move |_, _, _, cx| crate::host::open_url(cx, &page))));
                    if let Some(asset) = info.asset_url.clone() {
                        upd = upd.child(theme::button("upd-file", format!("Скачать {}", info.asset_name.clone().unwrap_or_default()), &p, true).on_click(cx.listener(move |_, _, _, cx| crate::host::open_url(cx, &asset))));
                    }
                }
            }
            Some(Err(e)) => upd = upd.child(div().text_color(p.danger).child(e.clone())),
            None => {}
        }
        let busy = self.update_busy;
        upd = upd.child(theme::button("upd-check", if busy { "Проверяем…" } else { "Проверить обновления" }, &p, false).on_click(cx.listener(|this, _, _, cx| this.check_updates(cx))));
        if self.settings.last_update_check > 0.0 {
            upd = upd.child(theme::muted(format!("Последняя проверка: {}", ago(self.settings.last_update_check)), &p));
        }
        col = col.child(theme::card(&p).child(upd));
        col.into_any_element()
    }

    // ───────────────────────── О приложении ─────────────────────────

    pub fn render_settings_about(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let mut col = div().flex().flex_col().gap_2().child(self.back_header("О приложении", cx));
        col = col.child(
            theme::card(&p).flex().flex_col().gap_2()
                .child(div().text_lg().font_weight(gpui::FontWeight::BOLD).child(format!("AniLot {APP_VERSION}")))
                .child(div().child("Неофициальный клиент Anixart. Rust + GPUI."))
                .child(theme::muted("Не является официальным приложением Anixart или Shikimori. Исходный iOS-клиент: vilefex/AniLot (MIT).", &p)),
        );
        col = col.child(
            div().flex().flex_wrap().gap_2()
                .child(theme::button("repo", "Репозиторий оригинала", &p, false).on_click(cx.listener(|_, _, _, cx| crate::host::open_url(cx, REPO_URL))))
                .child(theme::button("issues", "Сообщить о проблеме", &p, false).on_click(cx.listener(|_, _, _, cx| crate::host::open_url(cx, &format!("{REPO_URL}/issues"))))),
        );
        col.into_any_element()
    }

    pub fn check_updates(&mut self, cx: &mut Context<Self>) {
        let Some(repo) = update::update_repo() else {
            self.update = Some(Err("Репозиторий обновлений не задан при сборке (переменная ANILOT_UPDATE_REPO=owner/name).".into()));
            cx.notify();
            return;
        };
        self.update_busy = true;
        self.bg(cx, move |b| update::check(&b.http, repo, APP_VERSION).map_err(|e| e.to_string()), |this, r, _| {
            this.update_busy = false;
            this.settings.last_update_check = anilot_core::storage::now_secs();
            this.settings.save(&this.backend.storage);
            this.update = Some(r);
        });
    }

    pub fn render_appearance(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let mut col = div().flex().flex_col().gap_3().child(self.back_header("Внешний вид", cx));
        col = col.child(theme::section("Тема", &p));
        let mut themes = div().flex().gap_2();
        for (i, (t, label)) in [(Theme::Dark, "Тёмная"), (Theme::Light, "Светлая")].into_iter().enumerate() {
            themes = themes.child(theme::chip(("theme", i), label, self.settings.theme == t, &p).on_click(cx.listener(move |this, _, _, cx| {
                this.settings.theme = t;
                this.save_settings(cx);
            })));
        }
        col = col.child(themes).child(theme::section("Акцентный цвет", &p));
        let mut swatches = div().flex().flex_wrap().gap_2();
        let mut colors: Vec<u32> = vec![0xFF8A1F, 0xFFB300, 0xFF5A5F, 0xE91E63];
        colors.extend((0..12).map(|i| hsl_to_rgb(i as f32 * 30.0 + 15.0, 0.75, 0.55)));
        for (i, c) in colors.into_iter().enumerate() {
            let selected = self.settings.accent == c;
            swatches = swatches.child(
                div()
                    .id(("accent", i))
                    .size(px(40.))
                    .rounded_full()
                    .bg(rgb(c))
                    .border_2()
                    .border_color(if selected { p.text } else { p.border })
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.settings.accent = c;
                        this.save_settings(cx);
                    })),
            );
        }
        col.child(swatches).child(theme::muted("Основной стиль AniLot — чёрный и оранжевый; цвет можно выбрать любой.", &p)).into_any_element()
    }

    pub fn render_playback_settings(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let mut col = div().flex().flex_col().gap_2().child(self.back_header("Плеер", cx));
        col = col.child(theme::section("Плеер", &p));
        let mut players = div().flex().flex_wrap().gap_2();
        for (i, pl) in crate::playback::available_players().into_iter().enumerate() {
            players = players.child(theme::chip(("player", i), pl.label(), self.settings.player == pl, &p).on_click(cx.listener(move |this, _, _, cx| {
                this.settings.player = pl;
                this.save_settings(cx);
            })));
        }
        let hint = if self.settings.player == anilot_core::settings::DefaultPlayer::Builtin {
            "Встроенный плеер на libmpv работает прямо в окне AniLot: ASS/SSA через libass, HLS, GLSL-шейдеры (Anime4K), аппаратное декодирование, AniSkip и возврат позиции. Внешние плееры остаются доступными как запасной вариант."
        } else if cfg!(target_os = "android") {
            "Видео открывается во внешнем плеере. mpv — приложение mpv-android (is.xyz.mpv), VLC — VLC для Android, «Системный» — любое установленное приложение, умеющее воспроизводить видео по ссылке. Если нужного плеера нет, AniLot подскажет, что установить."
        } else {
            "GPUI не содержит видеодекодера: видео открывается во внешнем плеере. mpv (ПК) поддерживает метки AniSkip, автопропуск и возврат позиции просмотра."
        };
        col = col.child(players).child(theme::muted(hint, &p));
        if !cfg!(any(target_os = "android", target_os = "ios")) {
            col = col.child(self.render_builtin_settings(cx));
        }

        col = col.child(theme::section("Качество по умолчанию", &p));
        let mut q = div().flex().flex_wrap().gap_2();
        for (i, v) in ["1080", "720", "480", "360", "auto"].iter().enumerate() {
            let v = v.to_string();
            let sel = self.settings.preferred_quality == v;
            q = q.child(theme::chip(("pq", i), if v == "auto" { "Авто".to_string() } else { format!("{v}p") }, sel, &p).on_click(cx.listener(move |this, _, _, cx| {
                this.settings.preferred_quality = v.clone();
                this.save_settings(cx);
            })));
        }
        col = col.child(q);

        col.into_any_element()
    }

    // ───────────────────────── Shikimori ─────────────────────────

    fn shikimori(&self, cx: &gpui::App, id: &str, secret: &str) -> Shikimori {
        let _ = cx;
        Shikimori::new(self.backend.http.clone(), self.backend.storage.clone(), id, secret)
    }

    fn save_shiki_credentials(&mut self, cx: &mut Context<Self>) -> (String, String) {
        let id = self.shiki.client_id.read(cx).text().trim().to_string();
        let secret = self.shiki.client_secret.read(cx).text().trim().to_string();
        self.settings.shikimori_client_id = id.clone();
        self.settings.shikimori_client_secret = secret.clone();
        self.settings.save(&self.backend.storage);
        (id, secret)
    }

    fn shiki_sign_in(&mut self, cx: &mut Context<Self>) {
        let (id, secret) = self.save_shiki_credentials(cx);
        if id.is_empty() {
            self.toast("Укажите Client ID приложения Shikimori", cx);
            return;
        }
        // shikimori.one и shiki.one заблокированы РКН: сначала находим рабочее зеркало (в фоне,
        // проверка может занять несколько секунд), и только потом открываем страницу авторизации.
        self.toast("Проверяем доступность Shikimori…", cx);
        let (login_id, login_secret) = (id.clone(), secret.clone());
        self.bg(
            cx,
            move |b| {
                let s = Shikimori::new(b.http.clone(), b.storage.clone(), &login_id, &login_secret);
                let started = s.begin_login().map_err(|e| e.to_string());
                b.storage.flush();
                started
            },
            move |this, started, cx| match started {
                Err(e) => this.toast(e, cx),
                Ok(login) => {
                    crate::host::open_url(cx, &login.url);
                    this.toast("Подтвердите доступ в браузере — AniLot подключится сам", cx);
                    // Браузер вернётся на http://127.0.0.1:53682/callback — код принимает AniLot.
                    this.shiki_wait_for_browser(id, secret, cx);
                }
            },
        );
    }

    /// Ждёт, пока Shikimori вернёт браузер на локальный адрес, и сразу завершает вход.
    fn shiki_wait_for_browser(&mut self, id: String, secret: String, cx: &mut Context<Self>) {
        self.bg(
            cx,
            move |b| -> Result<Option<String>, String> {
                let callback = match shikimori::wait_for_login_callback(Duration::from_secs(300)) {
                    Ok(url) => url,
                    // Новое нажатие «Войти» заменило это ожидание — сообщать нечего.
                    Err(anilot_core::Error::Cancelled) => return Ok(None),
                    Err(e) => return Err(e.to_string()),
                };
                let s = Shikimori::new(b.http.clone(), b.storage.clone(), &id, &secret);
                let nick = s.complete_login(&callback).map_err(|e| e.to_string())?;
                b.storage.flush();
                Ok(Some(nick))
            },
            |this, result, cx| match result {
                Ok(Some(nick)) => this.toast(format!("Shikimori подключён: {nick}"), cx),
                Ok(None) => {}
                Err(e) => this.toast(format!("{e}. Можно вставить адрес из браузера в поле ниже."), cx),
            },
        );
    }

    /// Ручной ввод: код, адрес страницы с кодом или вся ссылка возврата из адресной строки.
    fn shiki_apply_code(&mut self, cx: &mut Context<Self>) {
        let (id, secret) = self.save_shiki_credentials(cx);
        let input = self.shiki.code.read(cx).text().trim().to_string();
        if input.is_empty() {
            self.toast("Вставьте код или ссылку из адресной строки браузера", cx);
            return;
        }
        if id.is_empty() {
            self.toast("Укажите Client ID приложения Shikimori", cx);
            return;
        }
        self.bg(
            cx,
            move |b| {
                let s = Shikimori::new(b.http.clone(), b.storage.clone(), &id, &secret);
                let r = s.complete_login(&input).map_err(|e| e.to_string());
                b.storage.flush();
                r
            },
            |this, r, cx| match r {
                Ok(nick) => {
                    shikimori::cancel_login_wait();
                    this.toast(format!("Shikimori подключён: {nick}"), cx)
                }
                Err(e) => this.toast(e, cx),
            },
        );
    }

    fn shiki_run(&mut self, import: bool, cx: &mut Context<Self>) {
        if self.shiki.running {
            return;
        }
        if !self.is_authorized() {
            self.toast("Сначала войдите в аккаунт Anixart", cx);
            return;
        }
        let (id, secret) = self.save_shiki_credentials(cx);
        let nick = self.shiki.nick.read(cx).text().trim().to_string();
        if import {
            self.settings.last_import_nickname = nick.clone();
            self.settings.save(&self.backend.storage);
        }
        let sync_progress = self.settings.sync_progress;
        self.shiki.running = true;
        self.shiki.report = None;
        self.shiki.progress = ("Начинаем…".into(), 0.0);
        self.shiki.cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let cancel = self.shiki.cancel.clone();
        let shared: Arc<Mutex<(String, f64)>> = Arc::new(Mutex::new(self.shiki.progress.clone()));
        let writer = shared.clone();

        self.bg(
            cx,
            move |b| {
                let s = Shikimori::new(b.http.clone(), b.storage.clone(), &id, &secret);
                let client = b.client();
                let cb = |text: &str, f: f64| {
                    if let Ok(mut g) = writer.lock() {
                        *g = (text.to_string(), f);
                    }
                };
                if import {
                    s.import_lists(&client, &nick, sync_progress, &cb, &cancel)
                } else {
                    s.export_lists(&client, sync_progress, &cb, &cancel)
                }
            },
            |this, report, cx| {
                this.shiki.running = false;
                this.shiki.report = Some(report.summary());
                this.list = Load::Idle;
                cx.notify();
            },
        );
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(300)).await;
            let alive = this
                .update(cx, |this, cx| {
                    if !this.shiki.running {
                        return false;
                    }
                    if let Ok(g) = shared.lock() {
                        this.shiki.progress = g.clone();
                    }
                    cx.notify();
                    true
                })
                .unwrap_or(false);
            if !alive {
                break;
            }
        })
        .detach();
    }

    pub fn render_shikimori(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let s = self.shikimori(cx, "", "");
        let mut col = div().flex().flex_col().gap_3().child(self.back_header("Синхронизация с Shikimori", cx));

        let status = match s.nickname() {
            Some(n) => div().text_color(p.success).child(format!("Подключён аккаунт: {n}")),
            None => div().text_color(p.muted).child("Аккаунт не подключён (для импорта публичного списка не нужен)"),
        };
        col = col.child(theme::card(&p).flex().flex_col().gap_2().child(status));

        col = col.child(theme::section("Приложение Shikimori (для экспорта)", &p));
        col = col.child(theme::muted(format!(
            "1. Откройте {}/oauth/applications и создайте приложение с названием «{}».\n\
             2. В поле Redirect URI вставьте оба адреса ниже (каждый на своей строке) — тогда один и тот же Client ID работает на ПК, Android и iPhone. Кнопка «Копировать оба адреса» копирует ровно то, что нужно.\n\
             3. Скопируйте Client ID (и Client Secret, если он есть) сюда и нажмите «Войти через Shikimori».",
            shikimori::SHIKI_BASE.trim_start_matches("https://"),
            shikimori::APP_NAME,
        ), &p));
        let mut uri_rows = div().flex().flex_col().gap_2();
        for (i, (label, uri)) in [
            ("ПК (Windows, Linux, macOS) — принимается автоматически", shikimori::REDIRECT_LOOPBACK),
            ("Android и iPhone — открывает приложение", shikimori::REDIRECT_MOBILE),
        ]
        .into_iter()
        .enumerate()
        {
            uri_rows = uri_rows.child(
                theme::card(&p).flex().items_center().gap_2()
                    .child(
                        div().flex_1().min_w_0().flex().flex_col().gap_1()
                            .child(theme::muted(label, &p))
                            .child(div().text_sm().child(uri)),
                    )
                    .child(theme::button(("shiki-copy-redirect", i), "Копировать", &p, false).on_click(cx.listener(move |this, _, _, cx| {
                        crate::host::copy_text(cx, uri);
                        this.toast("Redirect URI скопирован", cx);
                    }))),
            );
        }
        col = col
            .child(uri_rows)
            .child(theme::button("shiki-copy-redirect-all", "Копировать оба адреса", &p, true).on_click(cx.listener(|this, _, _, cx| {
                crate::host::copy_text(cx, &shikimori::redirect_uris_text());
                this.toast("Оба Redirect URI скопированы — вставьте их в приложение Shikimori", cx);
            })))
            .child(self.shiki.client_id.clone())
            .child(self.shiki.client_secret.clone())
            .child(theme::muted("Client Secret нужен, только если Shikimori его показал. У публичного приложения поле оставьте пустым.", &p))
            .child(
                div().flex().flex_wrap().gap_2()
                    .child(theme::button("shiki-login", "Войти через Shikimori", &p, true).on_click(cx.listener(|this, _, _, cx| this.shiki_sign_in(cx))))
                    .child(theme::button("shiki-logout", "Отключить", &p, false).on_click(cx.listener(|this, _, _, cx| {
                        let s = this.shikimori(cx, "", "");
                        s.sign_out();
                        shikimori::cancel_login_wait();
                        this.toast("Аккаунт Shikimori отключён", cx);
                    }))),
            )
            .child(theme::muted("Если браузер не вернулся в AniLot сам, скопируйте адрес из его адресной строки (или код со страницы) и вставьте сюда:", &p))
            .child(self.shiki.code.clone())
            .child(theme::button("shiki-code", "Применить код", &p, false).on_click(cx.listener(|this, _, _, cx| this.shiki_apply_code(cx))));

        let sp = self.settings.sync_progress;
        col = col.child(theme::section("Синхронизация", &p));
        col = col.child(self.toggle_row("t-sync-progress", "Переносить прогресс просмотра", sp, cx, |t| t.settings.sync_progress = !t.settings.sync_progress));
        col = col
            .child(theme::muted("Импорт: статусы и просмотренные серии из Shikimori попадут в Anixart. Укажите ник — вход не нужен.", &p))
            .child(self.shiki.nick.clone())
            .child(
                div().flex().flex_wrap().gap_2()
                    .child(theme::button("shiki-import", "Shikimori → Anixart", &p, true).on_click(cx.listener(|this, _, _, cx| this.shiki_run(true, cx))))
                    .child(theme::button("shiki-export", "Anixart → Shikimori", &p, true).on_click(cx.listener(|this, _, _, cx| this.shiki_run(false, cx)))),
            );

        if self.shiki.running {
            let (text, frac) = self.shiki.progress.clone();
            col = col.child(
                theme::card(&p).flex().flex_col().gap_2()
                    .child(div().text_sm().child(text))
                    .child(div().h(px(8.)).w_full().rounded_full().bg(p.surface2).child(div().h(px(8.)).w(gpui::relative(frac.clamp(0.0, 1.0) as f32)).rounded_full().bg(p.accent)))
                    .child(theme::button("shiki-stop", "Остановить", &p, false).on_click(cx.listener(|this, _, _, cx| {
                        this.shiki.cancel.store(true, Ordering::Relaxed);
                        cx.notify();
                    }))),
            );
        }
        if let Some(report) = &self.shiki.report {
            col = col.child(theme::section("Отчёт", &p)).child(theme::card(&p).text_sm().child(report.clone()));
        }
        col.into_any_element()
    }
}

/// Круглая заглушка-аватар с первой буквой логина.
pub fn avatar(initial: &str, size: f32, p: &theme::Palette) -> gpui::Div {
    div()
        .flex_shrink_0()
        .size(px(size))
        .rounded_full()
        .bg(p.accent)
        .text_color(p.on_accent)
        .flex()
        .items_center()
        .justify_center()
        .font_weight(gpui::FontWeight::BOLD)
        .child(initial.to_string())
}

fn stat_line(label: &str, value: String, p: &theme::Palette) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .child(div().flex_1().min_w_0().text_sm().text_color(p.muted).child(label.to_string()))
        .child(div().flex_shrink_0().font_weight(gpui::FontWeight::MEDIUM).child(value))
}

fn dir_size(dir: &std::path::Path) -> u64 {
    std::fs::read_dir(dir)
        .map(|rd| rd.flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum())
        .unwrap_or(0)
}

fn ago(ts: f64) -> String {
    let secs = (anilot_core::storage::now_secs() - ts).max(0.0) as u64;
    match secs {
        0..=59 => "только что".into(),
        60..=3599 => format!("{} мин. назад", secs / 60),
        3600..=86399 => format!("{} ч. назад", secs / 3600),
        _ => format!("{} дн. назад", secs / 86400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hsl_basic_colors() {
        assert_eq!(hsl_to_rgb(0.0, 1.0, 0.5), 0xFF0000);
        assert_eq!(hsl_to_rgb(120.0, 1.0, 0.5), 0x00FF00);
        assert_eq!(hsl_to_rgb(240.0, 1.0, 0.5), 0x0000FF);
    }
}
