//! Страница релиза, выбор озвучки/источника/серии, экран воспроизведения, комментарии, видео.

use crate::app::*;
use crate::backend::format_time;
use crate::downloads::{DownloadRequest, Phase};
use crate::playback::{self, Launched, PlayRequest};
use crate::theme::{self, pal};
use anilot_core::anixart::*;
use anilot_core::settings::{self, DefaultPlayer, RememberedSource};
use anilot_core::sources::{self, ResolvedMedia};
use anilot_core::{aniskip, download};
use gpui::{div, prelude::*, px, AnyElement, Context};

/// Что делать с результатом внешнего плеера.
#[derive(Clone, Copy)]
pub(crate) enum Track {
    /// Ничего не сохранять.
    None,
    /// Серия открыта с экрана плеера: позиция, «просмотрено», автопереход.
    Player,
    /// Скачанная серия (релиз, источник, номер) — сохранить позицию и отметку.
    Local(i64, i64, i32),
}

impl AniLotApp {
    // ───────────────────────── Релиз ─────────────────────────

    pub fn render_release(&mut self, id: i64, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let release = match &self.release {
            Load::Ready(r) if r.id == id => r.clone(),
            Load::Failed(e) => {
                return div().flex().flex_col().gap_3().child(self.back_header("Релиз", cx)).child(self.error_box(e, cx)).into_any_element()
            }
            _ => {
                return div().flex().flex_col().gap_3().child(self.back_header("Релиз", cx)).child(self.loading_box(cx)).into_any_element()
            }
        };
        // Один размер обложки на всех устройствах (раньше телефон и ПК отличались).
        let (pw, ph) = (140.0, 210.0);
        let poster = self.poster(&release.image, pw, ph, cx);
        let mut facts: Vec<String> = Vec::new();
        let mut fact = |label: &str, value: String| {
            if !value.trim().is_empty() {
                facts.push(format!("{label}: {value}"));
            }
        };
        fact("Год", release.year.clone());
        fact("Тип", release.category_name());
        fact("Статус", release.status_name());
        fact("Серии", release.episodes_text());
        if release.duration > 0 {
            fact("Длительность", format!("{} мин.", release.duration));
        }
        fact("Страна", release.country.clone());
        fact("Студия", release.studio.clone());
        fact("Жанры", release.genres.clone());
        fact("Источник", release.source.clone());

        let rid = release.id;
        let mut header = div().flex().gap_4().child(poster).child({
            let mut info = div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().text_xl().font_weight(gpui::FontWeight::BOLD).child(release.title().to_string()));
            if !release.title_original.is_empty() {
                info = info.child(theme::muted(release.title_original.clone(), &p));
            }
            if release.grade > 0.0 {
                info = info.child(div().text_color(p.accent).child(format!("★ {:.2} · {} голосов", release.grade, release.vote_count)));
            }
            for f in facts {
                info = info.child(div().text_sm().text_color(p.muted).child(f));
            }
            info
        });
        header = header.items_start();

        let mut col = div().flex().flex_col().gap_3().child(self.back_header(release.title(), cx)).child(header);

        // действия: одинаковый набор и порядок на всех устройствах
        let panel = self.release_panel;
        let mut actions = div().flex().flex_wrap().gap_2();
        actions = actions
            .child(theme::chip("comments", format!("💬 {}", release.comment_count), panel == ReleasePanel::Comments, &p).on_click(cx.listener(move |this, _, _, cx| {
                if this.release_panel == ReleasePanel::Comments {
                    this.release_panel = ReleasePanel::None;
                    return;
                }
                this.release_panel = ReleasePanel::Comments;
                this.comments = Load::Loading;
                this.bg(cx, move |b| b.client().release_comments(rid, 0).map_err(|e| e.to_string()), |this, r, _| {
                    this.comments = r.map(Load::Ready).unwrap_or_else(Load::Failed)
                });
            })))
            .child(theme::chip("videos", "🎞 Видео", panel == ReleasePanel::Videos, &p).on_click(cx.listener(move |this, _, _, cx| {
                if this.release_panel == ReleasePanel::Videos {
                    this.release_panel = ReleasePanel::None;
                    return;
                }
                this.release_panel = ReleasePanel::Videos;
                this.videos = Load::Loading;
                this.bg(cx, move |b| b.client().release_videos(rid).map_err(|e| e.to_string()), |this, r, _| {
                    this.videos = r.map(Load::Ready).unwrap_or_else(Load::Failed)
                });
            })));
        if self.is_authorized() {
            let fav = release.is_favorite;
            actions = actions.child(
                theme::chip("fav", if fav { "♥ В избранном" } else { "♡ В избранное" }, fav, &p).on_click(cx.listener(move |this, _, _, cx| {
                    this.bg(
                        cx,
                        move |b| if fav { b.client().favorite_remove(rid) } else { b.client().favorite_add(rid) }.map_err(|e| e.to_string()),
                        move |this, r, cx| match r {
                            Ok(()) => {
                                if let Load::Ready(rel) = &mut this.release {
                                    rel.is_favorite = !fav;
                                }
                            }
                            Err(e) => this.toast(e, cx),
                        },
                    );
                })),
            );
        }
        col = col.child(actions);
        match panel {
            ReleasePanel::Comments => col = col.child(self.comments_body(cx)),
            ReleasePanel::Videos => col = col.child(self.videos_body(cx)),
            ReleasePanel::None => {}
        }

        // списки и оценка
        if self.is_authorized() {
            col = col.child(theme::section("Мой список", &p));
            let current = release.list_status();
            let mut chips = div().flex().flex_wrap().gap_2();
            for (i, s) in ListStatus::LISTS.iter().enumerate() {
                let s = *s;
                chips = chips.child(theme::chip(("ls", i), s.label(), current == s, &p).on_click(cx.listener(move |this, _, _, cx| {
                    this.bg(
                        cx,
                        move |b| {
                            let c = b.client();
                            if current == s {
                                c.list_remove(s, rid)
                            } else {
                                c.list_add(s, rid)
                            }
                            .map_err(|e| e.to_string())
                        },
                        move |this, r, cx| match r {
                            Ok(()) => {
                                if let Load::Ready(rel) = &mut this.release {
                                    rel.profile_list_status = if current == s { 0 } else { s.id() };
                                }
                                this.list = Load::Idle;
                            }
                            Err(e) => this.toast(e, cx),
                        },
                    );
                })));
            }
            col = col.child(chips);

            col = col.child(theme::section("Моя оценка", &p));
            let mut stars = div().flex().flex_wrap().gap_2();
            for n in 1..=5 {
                let selected = release.my_vote == n;
                stars = stars.child(theme::chip(("vote", n as usize), format!("{n} ★"), selected, &p).on_click(cx.listener(move |this, _, _, cx| {
                    this.bg(
                        cx,
                        move |b| if selected { b.client().unvote(rid) } else { b.client().vote(rid, n) }.map_err(|e| e.to_string()),
                        move |this, r, cx| match r {
                            Ok(()) => {
                                if let Load::Ready(rel) = &mut this.release {
                                    rel.my_vote = if selected { 0 } else { n };
                                }
                            }
                            Err(e) => this.toast(e, cx),
                        },
                    );
                })));
            }
            col = col.child(stars);
        }

        if !release.description.is_empty() {
            col = col.child(theme::section("Описание", &p)).child(div().text_sm().child(release.description.clone()));
        }

        // Серии: озвучка → источник → список, прямо на странице (на телефонах — то же самое).
        col = col.child(theme::section("Серии", &p));
        if release.is_play_disabled {
            col = col.child(theme::muted("Просмотр этого релиза недоступен", &p));
        } else if self.watch.as_ref().map(|w| w.release_id) == Some(rid) {
            col = col.child(self.watch_body(rid, cx));
        } else {
            col = col.child(self.loading_box(cx));
        }

        if !release.screenshot_images.is_empty() {
            col = col.child(theme::section("Кадры", &p));
            let urls = release.screenshot_images.clone();
            // Кадры — переносимая сетка с одинаковым размером на всех устройствах; нажатие открывает галерею.
            let mut row = div().id("shots").flex().flex_wrap().gap_3().pb_2();
            for (i, u) in urls.iter().enumerate() {
                let all = urls.clone();
                let shot = self.poster(u, 240.0, 135.0, cx);
                row = row.child(div().id(("shot", i)).cursor_pointer().on_click(cx.listener(move |this, _, _, cx| {
                    this.push(Screen::Gallery { urls: all.clone(), index: i }, cx)
                })).child(shot));
            }
            col = col.child(row);
        }
        if !release.related_releases.is_empty() {
            col = col.child(theme::section("Связанное", &p));
            let items = release.related_releases.clone();
            col = col.child(self.strip_rows("related", &items, 2, cx));
        }
        if !release.recommended_releases.is_empty() {
            col = col.child(theme::section("Похожее", &p));
            let items = release.recommended_releases.clone();
            col = col.child(self.strip_rows("similar", &items, 2, cx));
        }
        col.into_any_element()
    }

    // ───────────────────────── Озвучка / источник / серия ─────────────────────────

    /// Открывает выбор серий отдельным экраном (запасной путь; основной — блок «Серии» на странице релиза).
    #[allow(dead_code)]
    pub fn open_watch(&mut self, release_id: i64, cx: &mut Context<Self>) {
        self.begin_watch(release_id, true, cx);
    }

    /// Загружает озвучки релиза. `push` — открыть ещё и отдельный экран (иначе серии показываются
    /// прямо на странице релиза).
    pub fn begin_watch(&mut self, release_id: i64, push: bool, cx: &mut Context<Self>) {
        let (title, image) = match &self.release {
            Load::Ready(r) if r.id == release_id => (r.title().to_string(), r.image.clone()),
            _ => (String::new(), String::new()),
        };
        self.watch = Some(WatchState {
            release_id,
            release_title: title,
            image,
            types: Load::Loading,
            sel_type: None,
            sources: Load::Idle,
            sel_source: None,
            episodes: Load::Idle,
        });
        if push {
            self.push(Screen::Watch(release_id), cx);
        }
        let remember = self.settings.remember_source;
        self.bg(
            cx,
            move |b| {
                let types = b.client().episode_types(release_id).map_err(|e| e.to_string())?;
                let remembered = if remember { settings::remembered_source(&b.storage, release_id) } else { None };
                Ok::<_, String>((types, remembered))
            },
            move |this, r, cx| match r {
                Ok((types, remembered)) => {
                    let pick = remembered.as_ref().and_then(|m| types.iter().find(|t| t.id == m.type_id).cloned());
                    if let Some(w) = &mut this.watch {
                        w.types = Load::Ready(types);
                    }
                    if let Some(t) = pick {
                        this.select_type(t, remembered.map(|m| m.source_id), cx);
                    }
                }
                Err(e) => {
                    if let Some(w) = &mut this.watch {
                        w.types = Load::Failed(e);
                    }
                }
            },
        );
    }

    pub fn select_type(&mut self, t: Dubber, preferred_source: Option<i64>, cx: &mut Context<Self>) {
        let Some(w) = &mut self.watch else { return };
        let rid = w.release_id;
        w.sel_type = Some(t.clone());
        w.sources = Load::Loading;
        w.sel_source = None;
        w.episodes = Load::Idle;
        self.bg(
            cx,
            move |b| b.client().episode_sources(rid, t.id).map_err(|e| e.to_string()),
            move |this, r, cx| match r {
                Ok(sources) => {
                    let pick = preferred_source.and_then(|id| sources.iter().find(|s| s.id == id).cloned());
                    if let Some(w) = &mut this.watch {
                        w.sources = Load::Ready(sources);
                    }
                    if let Some(s) = pick {
                        this.select_source(s, cx);
                    }
                }
                Err(e) => {
                    if let Some(w) = &mut this.watch {
                        w.sources = Load::Failed(e);
                    }
                }
            },
        );
    }

    pub fn select_source(&mut self, s: Source, cx: &mut Context<Self>) {
        let Some(w) = &mut self.watch else { return };
        let (rid, type_id, type_name) = (w.release_id, w.sel_type.as_ref().map(|t| t.id).unwrap_or(0), w.sel_type.as_ref().map(|t| t.name.clone()).unwrap_or_default());
        w.sel_source = Some(s.clone());
        w.episodes = Load::Loading;
        if self.settings.remember_source {
            settings::remember_source(
                &self.backend.storage,
                rid,
                RememberedSource { type_id, type_name, source_id: s.id, source_name: s.name.clone() },
            );
        }
        self.bg(
            cx,
            move |b| {
                let mut eps = b.client().episodes(rid, type_id, s.id).map_err(|e| e.to_string())?;
                eps.sort_by_key(|e| e.position);
                Ok::<_, String>(eps)
            },
            |this, r, _| {
                if let Some(w) = &mut this.watch {
                    w.episodes = r.map(Load::Ready).unwrap_or_else(Load::Failed);
                }
            },
        );
    }

    pub fn render_watch(&mut self, id: i64, cx: &mut Context<Self>) -> AnyElement {
        let Some(w) = &self.watch else { return self.loading_box(cx) };
        let title = if w.release_title.is_empty() { "Серии".to_string() } else { w.release_title.clone() };
        let header = self.back_header(&title, cx);
        let body = self.watch_body(id, cx);
        div().flex().flex_col().gap_3().child(header).child(body).into_any_element()
    }

    /// Озвучка → источник → серии. Используется и на странице релиза, и на отдельном экране.
    pub fn watch_body(&mut self, id: i64, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let Some(w) = &self.watch else { return self.loading_box(cx) };
        let mut col = div().flex().flex_col().gap_3();

        // 1. озвучка: логотип студии + сколько раз её смотрели (как в Anixart)
        col = col.child(theme::section("Озвучка", &p));
        let types_view: Result<Option<(Vec<Dubber>, Option<i64>)>, String> = match &w.types {
            Load::Ready(t) => Ok(Some((t.clone(), w.sel_type.as_ref().map(|t| t.id)))),
            Load::Failed(e) => Err(e.clone()),
            _ => Ok(None),
        };
        match types_view {
            Ok(Some((types, sel))) => {
                let mut chips = div().flex().flex_wrap().gap_2();
                for (i, t) in types.iter().enumerate() {
                    let tc = t.clone();
                    let selected = sel == Some(t.id);
                    let (bg, fg) = if selected { (p.accent, p.on_accent) } else { (p.surface2, p.text) };
                    let sub = if selected { gpui::Rgba { a: 0.75, ..p.on_accent } } else { p.muted };
                    let mut meta = format!("{} просм.", compact_count(t.view_count));
                    if t.episodes_count > 0 {
                        meta.push_str(&format!(" · {} эп.", t.episodes_count));
                    }
                    let logo = self.poster_shaped(&t.icon, 36., 36., true, cx);
                    chips = chips.child(
                        div()
                            .id(("type", i))
                            .flex()
                            .items_center()
                            .gap_2()
                            .pl_2()
                            .pr_3()
                            .py_1()
                            .rounded_xl()
                            .bg(bg)
                            .text_color(fg)
                            .cursor_pointer()
                            .child(logo)
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .child(div().text_sm().child(t.name.clone()))
                                    .child(div().text_xs().text_color(sub).child(meta)),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| this.select_type(tc.clone(), None, cx))),
                    );
                }
                col = col.child(chips);
            }
            Err(e) => col = col.child(self.error_box(&e, cx)),
            Ok(None) => col = col.child(self.loading_box(cx)),
        }
        let Some(w) = &self.watch else { return col.into_any_element() };
        // 2. источник
        match &w.sources {
            Load::Ready(sources) => {
                col = col.child(theme::section("Источник", &p));
                let sel = w.sel_source.as_ref().map(|s| s.id);
                let mut chips = div().flex().flex_wrap().gap_2();
                for (i, s) in sources.iter().enumerate() {
                    let sc = s.clone();
                    chips = chips.child(theme::chip(("source", i), format!("{} · {}", s.name, s.episodes_count), sel == Some(s.id), &p).on_click(cx.listener(move |this, _, _, cx| this.select_source(sc.clone(), cx))));
                }
                col = col.child(chips);
            }
            Load::Failed(e) => col = col.child(self.error_box(e, cx)),
            Load::Loading => col = col.child(self.loading_box(cx)),
            Load::Idle => {}
        }
        // 3. серии
        match &w.episodes {
            Load::Ready(eps) => {
                col = col.child(theme::section(format!("Серии ({})", eps.len()), &p));
                let mut list = div().flex().flex_col().gap_1();
                let sid = w.sel_source.as_ref().map(|s| s.id).unwrap_or(0);
                for (i, e) in eps.iter().enumerate() {
                    let saved = settings::saved_position(&self.backend.storage, id, sid, e.position as i64);
                    // Основная часть строки открывает плеер, отдельная кнопка справа — скачивает серию.
                    let mut main = div()
                        .id(("ep", i))
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap_3()
                        .py_2()
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| this.open_player(i, false, cx)))
                        .child(div().w(px(22.)).text_color(if e.is_watched { p.success } else { p.muted }).child(if e.is_watched { "✓" } else { "○" }))
                        .child(div().flex_1().min_w_0().child(e.display_name()));
                    if saved > 5.0 {
                        main = main.child(theme::muted(format_time(saved), &p));
                    }
                    if e.is_filler {
                        main = main.child(theme::muted("филлер", &p));
                    }
                    let dl: AnyElement = if self.is_downloaded(id, sid, e.position) {
                        div().px_2().text_color(p.success).child("✓ Скачано").into_any_element()
                    } else if let Some(job) = self.active_job(id, sid, e.position) {
                        let text = match job.shared.phase() {
                            Phase::Downloading => format!("{:.0}%", job.shared.fraction() * 100.0),
                            _ => "В очереди".to_string(),
                        };
                        theme::chip(("ep-dl", i), text, true, &p).on_click(cx.listener(|this, _, _, cx| this.open_downloads(cx))).into_any_element()
                    } else {
                        theme::chip(("ep-dl", i), "⇩", false, &p).on_click(cx.listener(move |this, _, _, cx| this.download_episode(i, cx))).into_any_element()
                    };
                    list = list.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .pl_3()
                            .pr_2()
                            .rounded_lg()
                            .bg(p.surface)
                            .child(main)
                            .child(dl),
                    );
                }
                col = col.child(list);
            }
            Load::Failed(e) => col = col.child(self.error_box(e, cx)),
            Load::Loading => col = col.child(self.loading_box(cx)),
            Load::Idle => {}
        }
        col.into_any_element()
    }

    // ───────────────────────── Воспроизведение ─────────────────────────

    pub fn open_player(&mut self, index: usize, autoplay: bool, cx: &mut Context<Self>) {
        let Some(w) = &self.watch else { return };
        let (Some(source), Load::Ready(eps)) = (&w.sel_source, &w.episodes) else { return };
        let Some(episode) = eps.get(index).cloned() else { return };
        let (rid, source_id) = (w.release_id, source.id);
        let prev = self.player.take();
        let release = match &self.release {
            Load::Ready(r) if r.id == rid => Some(r.clone()),
            _ => None,
        };
        self.player = Some(PlayerState {
            release_id: rid,
            release_title: w.release_title.clone(),
            image: w.image.clone(),
            source_id,
            source_name: source.name.clone(),
            episodes: eps.clone(),
            index,
            media: Load::Loading,
            quality: prev.as_ref().map(|p| p.quality.clone()).unwrap_or_else(|| self.settings.preferred_quality.clone()),
            speed: self.settings.playback_speed,
            subtitle: None,
            markers: None,
            mal_id: None,
            status: String::new(),
            playing: false,
        });
        if !matches!(self.stack.last(), Some(Screen::Player)) {
            self.push(Screen::Player, cx);
        }

        let (aniskip_on, position) = (self.settings.aniskip, episode.position);
        let local = download::find(&self.backend.storage, rid, source_id, position);
        self.bg(
            cx,
            move |b| -> Result<(ResolvedMedia, Option<aniskip::SkipMarkers>, Option<i64>), String> {
                let mal = release.as_ref().and_then(|r| {
                    aniskip::cached_mal_id(&b.storage, r.id)
                        .or_else(|| if aniskip_on && local.is_none() { aniskip::lookup_mal_id(&b.http, &b.storage, r) } else { None })
                });
                let mut markers = None;
                let media = if let Some(item) = &local {
                    // скачанная серия работает без сети: метки берём из кэша
                    markers = mal.and_then(|m| aniskip::cached_markers_only(&b.storage, m, position));
                    let mut m = ResolvedMedia { provider: "Загрузка".into(), ..Default::default() };
                    m.variants.push(sources::StreamVariant { label: "file".into(), url: item.path.clone() });
                    m
                } else {
                    let target = b.client().episode_target(rid, source_id, position).map_err(|e| e.to_string())?;
                    let url = if target.url.is_empty() { episode.url.clone() } else { target.url };
                    sources::resolve(&b.http, &url).map_err(|e| e.to_string())?
                };
                if markers.is_none() {
                    markers = media.markers.clone();
                }
                if markers.is_none() && aniskip_on {
                    if let Some(m) = mal {
                        markers = aniskip::fetch_markers(&b.http, &b.storage, m, position);
                    }
                }
                Ok((media, markers, mal))
            },
            move |this, r, cx| {
                let Some(pl) = &mut this.player else { return };
                if pl.index != index {
                    return;
                }
                match r {
                    Ok((media, markers, mal)) => {
                        pl.markers = markers;
                        pl.mal_id = mal;
                        pl.media = Load::Ready(media);
                        if autoplay {
                            this.launch_current(cx);
                        }
                    }
                    Err(e) => pl.media = Load::Failed(e),
                }
            },
        );
    }

    fn current_request_parts(&self) -> Option<(ResolvedMedia, String, String, f64, f32, Vec<String>, Option<aniskip::SkipMarkers>)> {
        let pl = self.player.as_ref()?;
        let media = pl.media.ready()?.clone();
        let variant = media.pick(&pl.quality)?.clone();
        let ep = pl.episodes.get(pl.index)?;
        let title = format!("{} — {}", pl.release_title, ep.display_name());
        let start = if self.settings.save_position {
            settings::saved_position(&self.backend.storage, pl.release_id, pl.source_id, ep.position as i64)
        } else {
            0.0
        };
        let subs = pl.subtitle.and_then(|i| media.subtitles.get(i)).map(|s| vec![s.url.clone()]).unwrap_or_default();
        Some((media, variant.url, title, start, pl.speed, subs, pl.markers.clone()))
    }

    pub fn launch_current(&mut self, cx: &mut Context<Self>) {
        let Some((media, url, title, start, speed, subs, markers)) = self.current_request_parts() else { return };
        // Скачанная серия: отдаём файл плееру, который выбран в системе по умолчанию.
        if playback::is_local_path(&url) && self.settings.open_downloads_in_system_player {
            match playback::open_with_system_default(&url) {
                Ok(()) => {
                    if let Some(pl) = &mut self.player {
                        pl.status = "Серия открыта в плеере по умолчанию".into();
                    }
                }
                Err(e) => self.toast(e, cx),
            }
            cx.notify();
            return;
        }
        self.launch(self.settings.player, media, url, title, start, speed, subs, markers, Track::Player, cx);
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn launch(&mut self, player: DefaultPlayer, media: ResolvedMedia, url: String, title: String, start: f64, speed: f32, subs: Vec<String>, markers: Option<aniskip::SkipMarkers>, track: Track, cx: &mut Context<Self>) {
        if player == DefaultPlayer::Builtin {
            // Встроенный плеер: libmpv внутри окна AniLot. Если он не запустится, экран плеера
            // предложит открыть серию во внешнем приложении.
            self.launch_builtin(media, url, title, start, speed, subs, markers, track, cx);
            return;
        }
        let req = PlayRequest { media: &media, url: url.clone(), title, start, speed, subtitle_urls: subs, markers, auto_skip: self.settings.auto_skip };
        match playback::launch(player, &req, &self.backend.data_dir) {
            Ok(Launched::Process { mut child, state_file }) => {
                if let Some(pl) = &mut self.player {
                    pl.playing = true;
                    pl.status = "Воспроизведение запущено во внешнем плеере…".into();
                }
                cx.notify();
                let task = cx.background_spawn(async move {
                    let _ = child.wait();
                    playback::read_state(&state_file)
                });
                cx.spawn(async move |this, cx| {
                    let state = task.await;
                    this.update(cx, |this, cx| {
                        match track {
                            Track::Player => this.after_playback(state, cx),
                            Track::Local(rid, sid, position) => this.after_local_playback(rid, sid, position, state, cx),
                            Track::None => {}
                        }
                    })
                    .ok();
                })
                .detach();
            }
            Ok(Launched::OpenUrl(link)) => {
                crate::host::open_url(cx, &link);
                if let Some(pl) = &mut self.player {
                    pl.status = "Ссылка открыта во внешнем приложении".into();
                }
            }
            Ok(Launched::CopyLink(link)) => {
                crate::host::copy_text(cx, &link);
                self.toast("Ссылка на видео скопирована", cx);
            }
            Err(e) => {
                if let Some(pl) = &mut self.player {
                    pl.status = e;
                }
            }
        }
        cx.notify();
    }

    /// Плеер закрыт: сохраняем позицию, отмечаем серию, переходим к следующей.
    pub(crate) fn after_playback(&mut self, state: Option<(f64, f64)>, cx: &mut Context<Self>) {
        let Some(pl) = &mut self.player else { return };
        pl.playing = false;
        pl.status = String::new();
        let Some((pos, dur)) = state else {
            cx.notify();
            return;
        };
        let ep = pl.episodes.get(pl.index).cloned();
        let (rid, sid, index, count) = (pl.release_id, pl.source_id, pl.index, pl.episodes.len());
        let Some(ep) = ep else { return };
        let finished = dur > 0.0 && pos / dur >= 0.88;
        if self.settings.save_position {
            settings::save_position(&self.backend.storage, rid, sid, ep.position as i64, if finished { 0.0 } else { pos });
        }
        if finished && self.settings.mark_watched {
            let position = ep.position;
            if let Some(Load::Ready(eps)) = self.watch.as_mut().map(|w| &mut w.episodes) {
                if let Some(e) = eps.iter_mut().find(|e| e.position == position) {
                    e.is_watched = true;
                }
            }
            self.bg(cx, move |b| {
                let c = b.client();
                let _ = c.mark_watched(rid, sid, position);
                let _ = c.history_add(rid, sid, position);
            }, |_, _, _| {});
        }
        if finished && self.settings.auto_next && index + 1 < count {
            self.open_player(index + 1, true, cx);
        }
        cx.notify();
    }

    pub fn play_downloaded(&mut self, item: download::DownloadedEpisode, cx: &mut Context<Self>) {
        if !std::path::Path::new(&item.path).is_file() {
            // Файл удалили или перенесли — список в памяти устарел.
            self.refresh_downloads();
            self.toast("Файл серии не найден — возможно, его удалили. Список обновлён", cx);
            cx.notify();
            return;
        }
        // Скачанный файл открывается в плеере, который выбран в системе по умолчанию для видео.
        if self.settings.open_downloads_in_system_player {
            match playback::open_with_system_default(&item.path) {
                Ok(()) => self.toast("Открываем серию в плеере по умолчанию…", cx),
                Err(e) => self.toast(e, cx),
            }
            return;
        }
        let mut media = ResolvedMedia { provider: "Загрузка".into(), ..Default::default() };
        media.variants.push(sources::StreamVariant { label: "file".into(), url: item.path.clone() });
        let markers = item.mal_id.and_then(|m| aniskip::cached_markers_only(&self.backend.storage, m, item.position));
        let start = settings::saved_position(&self.backend.storage, item.release_id, item.source_id, item.position as i64);
        let player = if self.settings.player == DefaultPlayer::CopyLink { DefaultPlayer::System } else { self.settings.player };
        let title = format!("{} — {}", item.release_title, item.episode_name);
        let track = Track::Local(item.release_id, item.source_id, item.position);
        self.launch(player, media, item.path.clone(), title, start, self.settings.playback_speed, vec![], markers, track, cx);
        if self.player.is_none() {
            self.toast("Открываем серию в плеере…", cx);
        }
    }

    /// Скачанная серия, запущенная из вкладки «Загрузки»: экрана плеера нет, поэтому позицию
    /// и отметку «просмотрено» сохраняем напрямую.
    pub(crate) fn after_local_playback(&mut self, rid: i64, sid: i64, position: i32, state: Option<(f64, f64)>, cx: &mut Context<Self>) {
        let Some((pos, dur)) = state else { return };
        let finished = dur > 0.0 && pos / dur >= 0.88;
        if self.settings.save_position {
            settings::save_position(&self.backend.storage, rid, sid, position as i64, if finished { 0.0 } else { pos });
        }
        if finished && self.settings.mark_watched && self.is_authorized() {
            self.bg(cx, move |b| {
                let c = b.client();
                let _ = c.mark_watched(rid, sid, position);
                let _ = c.history_add(rid, sid, position);
            }, |_, _, _| {});
        }
    }

    /// «Скачать серию»: ставит загрузку в очередь и сразу возвращается. Идёт она в фоне,
    /// прогресс виден во вкладке «Загрузки» (см. `downloads.rs`).
    fn start_download(&mut self, cx: &mut Context<Self>) {
        let req = {
            let Some(pl) = &self.player else { return };
            let Load::Ready(media) = &pl.media else { return };
            let Some(variant) = media.pick(&pl.quality) else { return };
            if variant.label == "file" {
                None
            } else {
                pl.episodes.get(pl.index).cloned().map(|episode| DownloadRequest {
                    release_id: pl.release_id,
                    release_title: pl.release_title.clone(),
                    image: pl.image.clone(),
                    source_id: pl.source_id,
                    episode,
                    quality: pl.quality.clone(),
                    mal_id: pl.mal_id,
                    media: Some(media.clone()),
                })
            }
        };
        match req {
            Some(req) => self.request_download(req, cx),
            None => self.toast("Эта серия уже скачана", cx),
        }
    }

    pub fn render_player(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let Some(pl) = &self.player else { return self.loading_box(cx) };
        let ep = pl.episodes.get(pl.index).cloned();
        let ep_name = ep.as_ref().map(|e| e.display_name()).unwrap_or_default();
        let mut col = div().flex().flex_col().gap_3().child(self.back_header(&pl.release_title, cx));
        col = col.child(div().text_lg().font_weight(gpui::FontWeight::SEMIBOLD).child(ep_name));
        col = col.child(theme::muted(format!("Источник: {}", pl.source_name), &p));

        // навигация по сериям
        let (index, count) = (pl.index, pl.episodes.len());
        col = col.child(
            div()
                .flex()
                .gap_2()
                .child(theme::button("prev-ep", "‹ Предыдущая", &p, false).on_click(cx.listener(move |this, _, _, cx| {
                    if index > 0 {
                        this.open_player(index - 1, false, cx)
                    }
                })))
                .child(theme::button("next-ep", "Следующая ›", &p, false).on_click(cx.listener(move |this, _, _, cx| {
                    if index + 1 < count {
                        this.open_player(index + 1, false, cx)
                    }
                }))),
        );

        match &pl.media {
            Load::Loading | Load::Idle => return col.child(self.loading_box(cx)).child(theme::muted("Получаем ссылку на видео…", &p)).into_any_element(),
            Load::Failed(e) => {
                let e = e.clone();
                return col
                    .child(self.error_box(&e, cx))
                    .child(theme::button("retry", "Повторить", &p, true).on_click(cx.listener(move |this, _, _, cx| {
                        let i = this.player.as_ref().map(|p| p.index).unwrap_or(0);
                        this.open_player(i, false, cx)
                    })))
                    .into_any_element();
            }
            Load::Ready(_) => {}
        }
        let Load::Ready(media) = &pl.media else { return col.into_any_element() };

        col = col.child(theme::section(format!("Качество · {}", media.provider), &p));
        let mut q = div().flex().flex_wrap().gap_2();
        let picked = media.pick(&pl.quality).map(|v| v.label.clone());
        for (i, v) in media.variants.iter().enumerate() {
            let label = v.label.clone();
            let shown = if label.chars().all(|c| c.is_ascii_digit()) { format!("{label}p") } else { label.clone() };
            q = q.child(theme::chip(("q", i), shown, picked.as_deref() == Some(v.label.as_str()), &p).on_click(cx.listener(move |this, _, _, cx| {
                if let Some(pl) = &mut this.player {
                    pl.quality = label.clone();
                }
                this.settings.preferred_quality = label.clone();
                this.save_settings(cx);
            })));
        }
        col = col.child(q);

        col = col.child(theme::section("Скорость", &p));
        let mut s = div().flex().flex_wrap().gap_2();
        for (i, v) in [0.5f32, 0.75, 1.0, 1.25, 1.5, 2.0].iter().enumerate() {
            let v = *v;
            s = s.child(theme::chip(("speed", i), format!("{v}×"), (pl.speed - v).abs() < 0.01, &p).on_click(cx.listener(move |this, _, _, cx| {
                if let Some(pl) = &mut this.player {
                    pl.speed = v;
                }
                this.settings.playback_speed = v;
                this.save_settings(cx);
            })));
        }
        col = col.child(s);

        if !media.subtitles.is_empty() {
            col = col.child(theme::section("Субтитры", &p));
            let mut subs = div().flex().flex_wrap().gap_2();
            subs = subs.child(theme::chip("sub-off", "Выкл.", pl.subtitle.is_none(), &p).on_click(cx.listener(|this, _, _, cx| {
                if let Some(pl) = &mut this.player {
                    pl.subtitle = None;
                }
                cx.notify();
            })));
            for (i, t) in media.subtitles.iter().enumerate() {
                subs = subs.child(theme::chip(("sub", i), t.label.clone(), pl.subtitle == Some(i), &p).on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(pl) = &mut this.player {
                        pl.subtitle = Some(i);
                    }
                    cx.notify();
                })));
            }
            col = col.child(subs);
        }

        if let Some(m) = &pl.markers {
            let mut lines = Vec::new();
            for (name, span) in [("Рекап", m.recap), ("Опенинг", m.opening), ("Эндинг", m.ending)] {
                if let Some((a, b)) = span {
                    lines.push(format!("{name}: {} – {}", format_time(a), format_time(b)));
                }
            }
            col = col.child(theme::section(if self.settings.auto_skip { "AniSkip · автопропуск включён" } else { "AniSkip" }, &p)).child(theme::muted(lines.join("   "), &p));
        }

        col = col.child(theme::section("Воспроизведение", &p));
        let resume = settings::saved_position(&self.backend.storage, pl.release_id, pl.source_id, ep.as_ref().map(|e| e.position as i64).unwrap_or(0));
        let label = if self.settings.player == DefaultPlayer::CopyLink { "Скопировать ссылку".to_string() } else { format!("▶ {} ({})", crate::views::watched_label(resume), self.settings.player.label()) };
        col = col.child(theme::button("play", label, &p, true).on_click(cx.listener(|this, _, _, cx| this.launch_current(cx))));
        if !pl.status.is_empty() {
            col = col.child(theme::muted(pl.status.clone(), &p));
        }

        // другие плееры
        let mut others = div().flex().flex_wrap().gap_2();
        for (i, other) in playback::available_players().into_iter().enumerate() {
            if other == self.settings.player {
                continue;
            }
            others = others.child(theme::chip(("other", i), other.label(), false, &p).on_click(cx.listener(move |this, _, _, cx| {
                if let Some((media, url, title, start, speed, subs, markers)) = this.current_request_parts() {
                    this.launch(other, media, url, title, start, speed, subs, markers, if matches!(other, DefaultPlayer::Mpv | DefaultPlayer::Vlc | DefaultPlayer::Builtin) { Track::Player } else { Track::None }, cx);
                }
            })));
        }
        col = col.child(theme::muted("Открыть в другом плеере", &p)).child(others);

        // загрузка и отметка
        let mut tools = div().flex().flex_wrap().gap_2();
        let cur = ep.as_ref().map(|e| e.position).unwrap_or(0);
        if self.is_downloaded(pl.release_id, pl.source_id, cur) {
            tools = tools.child(theme::button("dl-done", "✓ Скачано", &p, false));
        } else if let Some(job) = self.active_job(pl.release_id, pl.source_id, cur) {
            let label = match job.shared.phase() {
                Phase::Downloading => format!("Загрузка {:.0}% · открыть «Загрузки»", job.shared.fraction() * 100.0),
                _ => "В очереди · открыть «Загрузки»".to_string(),
            };
            tools = tools.child(theme::button("dl-active", label, &p, false).on_click(cx.listener(|this, _, _, cx| this.open_downloads(cx))));
        } else {
            tools = tools.child(theme::button("dl", "⇩ Скачать серию", &p, false).on_click(cx.listener(|this, _, _, cx| this.start_download(cx))));
        }
        if self.is_authorized() {
            if let Some(e) = ep {
                let (rid, sid, pos) = (pl.release_id, pl.source_id, e.position);
                tools = tools.child(theme::button("mark", "✓ Отметить просмотренной", &p, false).on_click(cx.listener(move |this, _, _, cx| {
                    this.bg(cx, move |b| b.client().mark_watched(rid, sid, pos).map_err(|e| e.to_string()), |this, r, cx| match r {
                        Ok(()) => this.toast("Серия отмечена просмотренной", cx),
                        Err(e) => this.toast(e, cx),
                    });
                })));
            }
        }
        col.child(tools).into_any_element()
    }

    // ───────────────────────── Комментарии и видео ─────────────────────────

    pub fn render_comments(&mut self, _id: i64, cx: &mut Context<Self>) -> AnyElement {
        let header = self.back_header("Комментарии", cx);
        let body = self.comments_body(cx);
        div().flex().flex_col().gap_3().child(header).child(body).into_any_element()
    }

    pub fn comments_body(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let mut col = div().flex().flex_col().gap_3();
        match &self.comments {
            Load::Ready(page) => {
                if page.items.is_empty() {
                    col = col.child(theme::muted("Комментариев пока нет", &p));
                }
                let items = page.items.clone();
                for (i, c) in items.iter().enumerate() {
                    col = col.child(self.comment_card(i, c, cx));
                }
            }
            Load::Failed(e) => col = col.child(self.error_box(e, cx)),
            _ => col = col.child(self.loading_box(cx)),
        }
        col.into_any_element()
    }

    pub fn render_videos(&mut self, _id: i64, cx: &mut Context<Self>) -> AnyElement {
        let header = self.back_header("Видео", cx);
        let body = self.videos_body(cx);
        div().flex().flex_col().gap_3().child(header).child(body).into_any_element()
    }

    pub fn videos_body(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let mut col = div().flex().flex_col().gap_3();
        match &self.videos {
            Load::Ready(blocks) => {
                let blocks = blocks.clone();
                if blocks.is_empty() {
                    col = col.child(theme::muted("Видео нет", &p));
                }
                for (bi, block) in blocks.iter().enumerate() {
                    if let Some(cat) = &block.category {
                        col = col.child(theme::section(cat.name.clone(), &p));
                    }
                    for (vi, v) in block.videos.iter().enumerate() {
                        let thumb = self.poster(&v.image, 128.0, 72.0, cx);
                        let (url, copy) = (v.url.clone(), v.url.clone());
                        col = col.child(
                            div()
                                .id(("video", bi * 1000 + vi))
                                .flex()
                                .gap_3()
                                .items_center()
                                .p_2()
                                .rounded_lg()
                                .bg(p.surface)
                                .cursor_pointer()
                                .on_click(cx.listener(move |_, _, _, cx| crate::host::open_url(cx, &url)))
                                .child(thumb)
                                .child(div().flex_1().flex().flex_col().child(div().child(v.title.clone())).child(theme::muted(v.hosting.as_ref().map(|h| h.name.clone()).unwrap_or_default(), &p)))
                                .child(theme::chip(("vcopy", bi * 1000 + vi), "Копировать", false, &p).on_click(cx.listener(move |this, _, _, cx| {
                                    crate::host::copy_text(cx, &copy.clone());
                                    this.toast("Ссылка скопирована", cx);
                                }))),
                        );
                    }
                }
            }
            Load::Failed(e) => col = col.child(self.error_box(e, cx)),
            _ => col = col.child(self.loading_box(cx)),
        }
        col.into_any_element()
    }
}

/// 1234 → «1,2 тыс.», 2 500 000 → «2,5 млн»: счётчик просмотров озвучки.
fn compact_count(n: i32) -> String {
    let n = n.max(0) as f64;
    let trim = |s: String| s.replace('.', ",").replace(",0 ", " ");
    if n >= 1_000_000.0 {
        trim(format!("{:.1} млн", n / 1_000_000.0))
    } else if n >= 10_000.0 {
        format!("{} тыс.", (n / 1000.0) as i64)
    } else if n >= 1_000.0 {
        trim(format!("{:.1} тыс.", n / 1000.0))
    } else {
        format!("{}", n as i64)
    }
}
