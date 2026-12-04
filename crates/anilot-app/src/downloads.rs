//! Фоновые загрузки серий.
//!
//! Нажатие «Скачать» только ставит серию в очередь. Дальше всё происходит независимо от экрана:
//! каждая загрузка идёт в **собственном потоке** (долгое блокирующее скачивание не занимает пул
//! GPUI и не мешает запросам и отрисовке), а прогресс виден во вкладке «Загрузки» и в списке серий.
//! Одновременно качаются не больше [`MAX_PARALLEL`] серий, остальные ждут в очереди.
//!
//! Серию можно поставить на загрузку прямо из списка серий — ссылку на поток приложение
//! определяет само, уже внутри фонового потока (`DownloadRequest::media == None`).

use crate::app::{AniLotApp, Load, Tab};
use crate::backend::{format_size, Backend};
use crate::theme::{self, pal};
use anilot_core::anixart::Episode;
use anilot_core::download::{self, DownloadedEpisode};
use anilot_core::sources::{self, ResolvedMedia};
use anilot_core::Error;
use gpui::{div, prelude::*, px, relative, AnyElement, Context};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// Сколько серий качается одновременно.
const MAX_PARALLEL: usize = 2;
/// Как часто интерфейс опрашивает прогресс.
const POLL: Duration = Duration::from_millis(500);

/// Что именно скачать.
#[derive(Clone)]
pub struct DownloadRequest {
    pub release_id: i64,
    pub release_title: String,
    pub image: String,
    pub source_id: i64,
    pub episode: Episode,
    /// Предпочитаемое качество (если потока с таким нет — берётся ближайшее).
    pub quality: String,
    pub mal_id: Option<i64>,
    /// Уже найденный поток (с экрана плеера). `None` — определить в фоне.
    pub media: Option<ResolvedMedia>,
}

#[derive(Clone)]
pub enum Phase {
    Queued,
    Preparing,
    Downloading,
    Done(DownloadedEpisode),
    Failed(String),
    Cancelled,
}

impl Phase {
    fn code(&self) -> u8 {
        match self {
            Phase::Queued => 0,
            Phase::Preparing => 1,
            Phase::Downloading => 2,
            Phase::Done(_) => 3,
            Phase::Failed(_) => 4,
            Phase::Cancelled => 5,
        }
    }
}

/// Общее состояние между потоком загрузки и интерфейсом.
pub struct Shared {
    progress: AtomicU64,
    pub cancel: AtomicBool,
    phase: Mutex<Phase>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Shared {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            progress: AtomicU64::new(0f64.to_bits()),
            cancel: AtomicBool::new(false),
            phase: Mutex::new(Phase::Queued),
        })
    }

    pub fn fraction(&self) -> f64 {
        f64::from_bits(self.progress.load(Ordering::Relaxed)).clamp(0.0, 1.0)
    }

    pub fn phase(&self) -> Phase {
        lock(&self.phase).clone()
    }

    fn set_phase(&self, phase: Phase) {
        *lock(&self.phase) = phase;
    }
}

pub struct DownloadJob {
    pub id: u64,
    pub req: DownloadRequest,
    pub shared: Arc<Shared>,
    /// Поток запущен.
    pub started: bool,
    /// Завершилась (успехом, ошибкой или отменой) — поток больше не работает.
    pub ended: bool,
    /// Что интерфейс показал в последний раз (чтобы не перерисовывать зря).
    shown: f64,
    shown_phase: u8,
}

impl DownloadJob {
    fn matches(&self, rid: i64, sid: i64, pos: i32) -> bool {
        self.req.release_id == rid && self.req.source_id == sid && self.req.episode.position == pos
    }
}

/// Тело потока: определить поток видео (если ещё не найден) и скачать файл.
fn work(b: &Backend, req: &DownloadRequest, sh: &Shared) -> Phase {
    if sh.cancel.load(Ordering::Relaxed) {
        return Phase::Cancelled;
    }
    sh.set_phase(Phase::Preparing);
    let media = match &req.media {
        Some(m) => m.clone(),
        None => {
            let target = match b.client().episode_target(req.release_id, req.source_id, req.episode.position) {
                Ok(t) => t,
                Err(e) => return Phase::Failed(e.to_string()),
            };
            let url = if target.url.is_empty() { req.episode.url.clone() } else { target.url };
            match sources::resolve(&b.http, &url) {
                Ok(m) => m,
                Err(e) => return Phase::Failed(e.to_string()),
            }
        }
    };
    let Some(variant) = media.pick(&req.quality).cloned() else {
        return Phase::Failed("у серии нет доступных потоков".into());
    };
    if variant.label == "file" {
        return Phase::Failed("серия уже скачана".into());
    }
    if sh.cancel.load(Ordering::Relaxed) {
        return Phase::Cancelled;
    }
    sh.set_phase(Phase::Downloading);
    let dir = download::default_dir(&b.data_dir);
    let name = req.episode.display_name();
    let r = download::Request {
        dir: &dir,
        release_id: req.release_id,
        release_title: &req.release_title,
        image: &req.image,
        source_id: req.source_id,
        position: req.episode.position,
        episode_name: &name,
        mal_id: req.mal_id,
        quality: &req.quality,
    };
    let progress = |f: f64| sh.progress.store(f.to_bits(), Ordering::Relaxed);
    match download::download(&b.http, &b.storage, &media, &variant, &r, &progress, &sh.cancel) {
        Ok(item) => Phase::Done(item),
        Err(Error::Cancelled) => Phase::Cancelled,
        Err(e) => Phase::Failed(e.to_string()),
    }
}

enum Event {
    Done(u64, DownloadedEpisode),
    Cancelled(u64),
    Failed(String),
}

impl AniLotApp {
    /// Серия уже лежит на устройстве (по кэшу списка — без обращения к диску).
    pub fn is_downloaded(&self, rid: i64, sid: i64, pos: i32) -> bool {
        self.downloaded.iter().any(|d| d.release_id == rid && d.source_id == sid && d.position == pos)
    }

    /// Загрузка этой серии, пока она ещё идёт или ждёт очереди.
    pub fn active_job(&self, rid: i64, sid: i64, pos: i32) -> Option<&DownloadJob> {
        self.jobs.iter().find(|j| j.matches(rid, sid, pos) && !j.ended)
    }

    pub fn has_jobs(&self) -> bool {
        !self.jobs.is_empty()
    }

    /// Перечитывает список скачанного с диска (после загрузки, удаления, открытия вкладки).
    pub fn refresh_downloads(&mut self) {
        self.downloaded = download::list(&self.backend.storage);
    }

    /// Ставит серию в очередь. Возвращается сразу, интерфейс не блокируется.
    pub fn enqueue_download(&mut self, req: DownloadRequest, cx: &mut Context<Self>) {
        let (rid, sid, pos) = (req.release_id, req.source_id, req.episode.position);
        if self.is_downloaded(rid, sid, pos) {
            self.toast("Эта серия уже скачана", cx);
            return;
        }
        if self.active_job(rid, sid, pos).is_some() {
            self.toast("Эта серия уже загружается", cx);
            return;
        }
        // Старая неудачная попытка по этой серии больше не нужна.
        self.jobs.retain(|j| !j.matches(rid, sid, pos));
        self.next_job_id += 1;
        self.jobs.push(DownloadJob {
            id: self.next_job_id,
            req,
            shared: Shared::new(),
            started: false,
            ended: false,
            shown: 0.0,
            shown_phase: 0,
        });
        self.toast("Загрузка началась — прогресс во вкладке «Загрузки»", cx);
        self.pump_downloads(cx);
        cx.notify();
    }

    /// Поставить на загрузку серию из списка серий (поток определяется в фоне).
    pub fn download_episode(&mut self, index: usize, cx: &mut Context<Self>) {
        let req = {
            let Some(w) = &self.watch else { return };
            let (Some(source), Load::Ready(eps)) = (&w.sel_source, &w.episodes) else { return };
            let Some(episode) = eps.get(index).cloned() else { return };
            DownloadRequest {
                release_id: w.release_id,
                release_title: w.release_title.clone(),
                image: w.image.clone(),
                source_id: source.id,
                episode,
                quality: self.settings.preferred_quality.clone(),
                mal_id: anilot_core::aniskip::cached_mal_id(&self.backend.storage, w.release_id),
                media: None,
            }
        };
        self.enqueue_download(req, cx);
    }

    /// Отмена: ждущая в очереди серия убирается сразу, идущая — останавливается потоком.
    pub fn cancel_download(&mut self, id: u64, cx: &mut Context<Self>) {
        let mut remove = false;
        if let Some(job) = self.jobs.iter().find(|j| j.id == id) {
            job.shared.cancel.store(true, Ordering::Relaxed);
            remove = !job.started;
        }
        if remove {
            self.jobs.retain(|j| j.id != id);
        }
        cx.notify();
    }

    /// Убрать неудавшуюся загрузку из списка.
    pub fn dismiss_download(&mut self, id: u64, cx: &mut Context<Self>) {
        self.jobs.retain(|j| !(j.id == id && j.ended));
        cx.notify();
    }

    pub fn retry_download(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(job) = self.jobs.iter_mut().find(|j| j.id == id && j.ended) {
            job.shared = Shared::new();
            job.started = false;
            job.ended = false;
            job.shown = 0.0;
            job.shown_phase = 0;
        }
        self.pump_downloads(cx);
        cx.notify();
    }

    pub fn remove_downloaded(&mut self, item: &DownloadedEpisode, cx: &mut Context<Self>) {
        download::remove(&self.backend.storage, item);
        self.refresh_downloads();
        cx.notify();
    }

    /// Открывает вкладку «Загрузки» из любого места.
    pub fn open_downloads(&mut self, cx: &mut Context<Self>) {
        self.stack.clear();
        self.select_tab(Tab::Downloads, cx);
    }

    /// Запускает ждущие загрузки, пока есть свободные «слоты».
    fn pump_downloads(&mut self, cx: &mut Context<Self>) {
        let mut running = self.jobs.iter().filter(|j| j.started && !j.ended).count();
        for job in self.jobs.iter_mut() {
            if running >= MAX_PARALLEL {
                break;
            }
            if job.started || job.ended {
                continue;
            }
            job.started = true;
            running += 1;
            let (b, req, sh) = (self.backend.clone(), job.req.clone(), job.shared.clone());
            let worker = sh.clone();
            let spawned = std::thread::Builder::new().name(format!("anilot-dl-{}", job.id)).spawn(move || {
                let end = work(&b, &req, &worker);
                worker.set_phase(end);
            });
            if spawned.is_err() {
                sh.set_phase(Phase::Failed("не удалось запустить поток загрузки".into()));
            }
        }
        if self.jobs.iter().any(|j| !j.ended) {
            self.ensure_download_poller(cx);
        }
    }

    /// Опрос прогресса: работает, только пока есть незавершённые загрузки.
    fn ensure_download_poller(&mut self, cx: &mut Context<Self>) {
        if self.dl_poller {
            return;
        }
        self.dl_poller = true;
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(POLL).await;
            let keep = this.update(cx, |this, cx| this.tick_downloads(cx)).unwrap_or(false);
            if !keep {
                break;
            }
        })
        .detach();
    }

    fn tick_downloads(&mut self, cx: &mut Context<Self>) -> bool {
        let mut changed = false;
        let mut events = Vec::new();
        for job in self.jobs.iter_mut().filter(|j| j.started && !j.ended) {
            let phase = job.shared.phase();
            let frac = job.shared.fraction();
            match phase {
                Phase::Done(item) => {
                    job.ended = true;
                    events.push(Event::Done(job.id, item));
                }
                Phase::Cancelled => {
                    job.ended = true;
                    events.push(Event::Cancelled(job.id));
                }
                Phase::Failed(e) => {
                    job.ended = true;
                    events.push(Event::Failed(format!("Загрузка не удалась: {e}")));
                }
                other => {
                    // Перерисовываем не чаще, чем прогресс сдвинулся хотя бы на 1 %.
                    if other.code() != job.shown_phase || (frac - job.shown).abs() >= 0.01 {
                        job.shown_phase = other.code();
                        job.shown = frac;
                        changed = true;
                    }
                }
            }
        }
        for ev in events {
            changed = true;
            match ev {
                Event::Done(id, item) => {
                    self.jobs.retain(|j| j.id != id);
                    self.refresh_downloads();
                    self.toast(format!("Скачано: {} ({})", item.episode_name, format_size(item.size)), cx);
                }
                Event::Cancelled(id) => {
                    self.jobs.retain(|j| j.id != id);
                    self.toast("Загрузка отменена", cx);
                }
                Event::Failed(text) => self.toast(text, cx),
            }
        }
        self.pump_downloads(cx);
        if changed {
            cx.notify();
        }
        let keep = self.jobs.iter().any(|j| !j.ended);
        if !keep {
            self.dl_poller = false;
        }
        keep
    }

    /// Карточки «Идёт загрузка» для вкладки «Загрузки».
    pub fn render_active_downloads(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = pal(cx);
        let jobs: Vec<(u64, String, String, Phase, f64)> = self
            .jobs
            .iter()
            .map(|j| (j.id, j.req.release_title.clone(), j.req.episode.display_name(), j.shared.phase(), j.shared.fraction()))
            .collect();
        let mut out = Vec::new();
        for (id, title, episode, phase, frac) in jobs {
            let key = id as usize;
            let (status, failed) = match &phase {
                Phase::Queued => ("В очереди".to_string(), false),
                Phase::Preparing => ("Подготовка…".to_string(), false),
                Phase::Downloading => (format!("{:.0}%", frac * 100.0), false),
                Phase::Failed(e) => (e.clone(), true),
                Phase::Done(_) | Phase::Cancelled => (String::new(), false),
            };
            let mut actions = div().flex().flex_shrink_0().gap_2().items_center();
            if failed {
                actions = actions
                    .child(theme::chip(("dl-retry", key), "Повторить", true, &p).on_click(cx.listener(move |this, _, _, cx| this.retry_download(id, cx))))
                    .child(theme::chip(("dl-dismiss", key), "Убрать", false, &p).on_click(cx.listener(move |this, _, _, cx| this.dismiss_download(id, cx))));
            } else {
                actions = actions.child(
                    theme::chip(("dl-cancel", key), "Отмена", false, &p).on_click(cx.listener(move |this, _, _, cx| this.cancel_download(id, cx))),
                );
            }
            let mut body = div()
                .flex()
                .flex_col()
                .gap_2()
                .child(div().font_weight(gpui::FontWeight::SEMIBOLD).truncate().child(title))
                .child(theme::muted(episode, &p));
            if !failed {
                body = body.child(
                    div()
                        .w_full()
                        .h(px(6.))
                        .rounded_full()
                        .bg(p.surface2)
                        .overflow_hidden()
                        .child(div().h_full().w(relative(frac as f32)).rounded_full().bg(p.accent)),
                );
            }
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(div().flex_1().min_w_0().text_sm().text_color(if failed { p.danger } else { p.muted }).child(status))
                    .child(actions),
            );
            out.push(theme::card(&p).child(body).into_any_element());
        }
        out
    }
}
