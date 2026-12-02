//! Настройки, внешний вид, плеер, синхронизация с Shikimori, проверка обновлений.

use crate::app::*;
use crate::backend::format_size;
use crate::theme::{self, pal};
use anilot_core::settings::{self, Theme};
use anilot_core::shikimori::{self, Shikimori};
use anilot_core::{download, update, APP_VERSION};
use gpui::{div, prelude::*, px, rgb, AnyElement, Context, ElementId};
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
    fn toggle_row(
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

    fn nav_row(&mut self, id: &'static str, title: &str, subtitle: &str, screen: Screen, cx: &mut Context<Self>) -> AnyElement {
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
            .hover(move |s| s.bg(p.surface2))
            .on_click(cx.listener(move |this, _, _, cx| this.push(screen.clone(), cx)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().child(title.to_string()))
                    .child(theme::muted(subtitle.to_string(), &p)),
            )
            .child(div().flex_shrink_0().text_xl().text_color(p.muted).child("›"))
            .into_any_element()
    }

    pub fn render_settings(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let mut col = div().flex().flex_col().gap_2().child(theme::heading("Настройки", &p));

        // аккаунт
        let account = if self.is_authorized() {
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .child(div().flex_1().min_w_0().flex().flex_col().child(div().font_weight(gpui::FontWeight::BOLD).truncate().child(self.login.clone())).child(theme::muted("Anixart", &p)))
                .child(theme::button("logout", "Выйти", &p, false).flex_shrink_0().on_click(cx.listener(|this, _, _, cx| this.sign_out(cx))))
        } else {
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .child(div().flex_1().min_w_0().flex().flex_col().child(div().font_weight(gpui::FontWeight::BOLD).child("Вы не вошли")).child(theme::muted("Нужен для закладок, истории и синхронизации", &p)))
                .child(theme::button("login", "Войти", &p, true).flex_shrink_0().on_click(cx.listener(|this, _, _, cx| this.push(Screen::Auth, cx))))
        };
        col = col.child(theme::card(&p).child(account));

        col = col.child(theme::section("Приложение", &p));
        col = col.child(self.nav_row("nav-look", "Внешний вид", "Тема и акцентный цвет", Screen::Appearance, cx));
        col = col.child(self.nav_row("nav-play", "Плеер", "Плеер, качество, AniSkip, следующая серия", Screen::PlaybackSettings, cx));
        col = col.child(self.nav_row("nav-shiki", "Shikimori", "Двусторонняя синхронизация списков", Screen::Shikimori, cx));

        col = col.child(theme::section("Данные", &p));
        let cache_size = dir_size(&self.backend.image_dir());
        let dl = download::total_size(&self.backend.storage);
        col = col.child(theme::card(&p).flex().flex_col().gap_2()
            .child(theme::muted(format!("Кэш обложек: {} · Загрузки: {}", format_size(cache_size), format_size(dl)), &p))
            .child(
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
            ));
        let alt = self.settings.alternative_connection;
        col = col.child(self.toggle_row("alt-conn", "Альтернативное подключение (резервный адрес API)", alt, cx, |this| this.settings.alternative_connection = !this.settings.alternative_connection));
        let proxy = self.settings.image_proxy_enabled;
        col = col.child(self.toggle_row("img-proxy", "Прокси для обложек, если CDN недоступен (HTTPS-апгрейд включён всегда)", proxy, cx, |this| this.settings.image_proxy_enabled = !this.settings.image_proxy_enabled));

        // обновления
        col = col.child(theme::section("Обновления", &p));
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

        col = col.child(theme::section("О приложении", &p));
        col = col.child(
            theme::card(&p).flex().flex_col().gap_2()
                .child(div().child("AniLot — неофициальный клиент Anixart. Rust + GPUI."))
                .child(theme::muted("Не является официальным приложением Anixart или Shikimori. Исходный iOS-клиент: vilefex/AniLot (MIT).", &p))
                .child(
                    div().flex().flex_wrap().gap_2()
                        .child(theme::button("repo", "Репозиторий оригинала", &p, false).on_click(cx.listener(|_, _, _, cx| crate::host::open_url(cx, REPO_URL))))
                        .child(theme::button("issues", "Сообщить о проблеме", &p, false).on_click(cx.listener(|_, _, _, cx| crate::host::open_url(cx, &format!("{REPO_URL}/issues"))))),
                ),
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
        let hint = if cfg!(target_os = "android") {
            "Видео открывается во внешнем плеере. mpv — приложение mpv-android (is.xyz.mpv), VLC — VLC для Android, «Системный» — любое установленное приложение, умеющее воспроизводить видео по ссылке. Если нужного плеера нет, AniLot подскажет, что установить."
        } else {
            "GPUI не содержит видеодекодера: видео открывается во внешнем плеере. mpv (ПК) поддерживает метки AniSkip, автопропуск и возврат позиции просмотра."
        };
        col = col.child(players).child(theme::muted(hint, &p));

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

        col = col.child(theme::section("Поведение", &p));
        let s = self.settings.clone();
        let rows: [(&str, &str, bool, fn(&mut AniLotApp)); 6] = [
            ("t-next", "Автоматически следующая серия", s.auto_next, |t| t.settings.auto_next = !t.settings.auto_next),
            ("t-remember", "Запоминать источник", s.remember_source, |t| t.settings.remember_source = !t.settings.remember_source),
            ("t-aniskip", "AniSkip: искать метки опенингов и эндингов", s.aniskip, |t| t.settings.aniskip = !t.settings.aniskip),
            ("t-autoskip", "Автоматически пропускать опенинг и эндинг", s.auto_skip, |t| t.settings.auto_skip = !t.settings.auto_skip),
            ("t-pos", "Запоминать позицию просмотра", s.save_position, |t| t.settings.save_position = !t.settings.save_position),
            ("t-mark", "Отмечать серию просмотренной в конце", s.mark_watched, |t| t.settings.mark_watched = !t.settings.mark_watched),
        ];
        for (id, label, value, f) in rows {
            col = col.child(self.toggle_row(id, label, value, cx, f));
        }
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
        if id.is_empty() || secret.is_empty() {
            self.toast("Укажите Client ID и Client Secret приложения Shikimori", cx);
            return;
        }
        let s = self.shikimori(cx, &id, &secret);
        crate::host::open_url(cx, &s.authorize_url());
        if cfg!(any(target_os = "android", target_os = "ios")) {
            self.toast("После входа вставьте код авторизации ниже", cx);
            return;
        }
        self.toast("Завершите вход в браузере…", cx);
        self.bg(
            cx,
            move |b| {
                let s = Shikimori::new(b.http.clone(), b.storage.clone(), &id, &secret);
                let code = shikimori::wait_for_loopback_code(shikimori::LOOPBACK_PORT, Duration::from_secs(180)).map_err(|e| e.to_string())?;
                s.exchange_code(&code).map_err(|e| e.to_string())
            },
            |this, r, cx| match r {
                Ok(nick) => this.toast(format!("Shikimori подключён: {nick}"), cx),
                Err(e) => this.toast(e, cx),
            },
        );
    }

    fn shiki_apply_code(&mut self, cx: &mut Context<Self>) {
        let (id, secret) = self.save_shiki_credentials(cx);
        let code = shikimori::extract_code(self.shiki.code.read(cx).text());
        if code.is_empty() {
            return;
        }
        self.bg(
            cx,
            move |b| {
                let mut s = Shikimori::new(b.http.clone(), b.storage.clone(), &id, &secret);
                // код получен вручную/через deep link — используем тот же redirect, что и при запросе
                s.redirect_uri = shikimori::default_redirect().into();
                s.exchange_code(&code).map_err(|e| e.to_string())
            },
            |this, r, cx| match r {
                Ok(nick) => this.toast(format!("Shikimori подключён: {nick}"), cx),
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
        col = col
            .child(theme::muted(format!("Создайте приложение на shikimori.one/oauth/applications и укажите Redirect URI: {}", shikimori::default_redirect()), &p))
            .child(self.shiki.client_id.clone())
            .child(self.shiki.client_secret.clone())
            .child(
                div().flex().flex_wrap().gap_2()
                    .child(theme::button("shiki-login", "Войти через Shikimori", &p, true).on_click(cx.listener(|this, _, _, cx| this.shiki_sign_in(cx))))
                    .child(theme::button("shiki-logout", "Отключить", &p, false).on_click(cx.listener(|this, _, _, cx| {
                        let s = this.shikimori(cx, "", "");
                        s.sign_out();
                        this.toast("Аккаунт Shikimori отключён", cx);
                    }))),
            )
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
