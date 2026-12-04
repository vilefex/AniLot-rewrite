//! Фоновые задачи моста: очередь загрузок серий и синхронизация с Shikimori.
//!
//! Это тот же сценарий, что и на desktop (`crates/anilot-app/src/downloads.rs`):
//! «Скачать» только ставит серию в очередь, каждая загрузка идёт в своём потоке,
//! одновременно качаются не больше [`MAX_PARALLEL`] серий. Интерфейс опрашивает состояние
//! методами `download_jobs` / `shiki_status` раз в полсекунды.

use anilot_core::anixart::AnixartClient;
use anilot_core::download::{self, DownloadedEpisode};
use anilot_core::http::Http;
use anilot_core::shikimori::{Shikimori, SyncReport};
use anilot_core::sources;
use anilot_core::storage::Storage;
use anilot_core::Error;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

/// Сколько серий качается одновременно.
pub const MAX_PARALLEL: usize = 2;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone)]
pub struct DlRequest {
    pub release_id: i64,
    pub release_title: String,
    pub image: String,
    pub source_id: i64,
    pub position: i32,
    pub episode_name: String,
    pub episode_url: String,
    pub quality: String,
    pub mal_id: Option<i64>,
}

#[derive(Clone)]
enum Phase {
    Queued,
    Preparing,
    Downloading,
    Done,
    Failed(String),
    Cancelled,
}

impl Phase {
    fn name(&self) -> &'static str {
        match self {
            Phase::Queued => "queued",
            Phase::Preparing => "preparing",
            Phase::Downloading => "downloading",
            Phase::Done => "done",
            Phase::Failed(_) => "failed",
            Phase::Cancelled => "cancelled",
        }
    }

    fn finished(&self) -> bool {
        matches!(self, Phase::Done | Phase::Failed(_) | Phase::Cancelled)
    }
}

struct Job {
    id: u64,
    req: DlRequest,
    client: AnixartClient,
    progress: AtomicU64,
    cancel: AtomicBool,
    phase: Mutex<Phase>,
    /// Поток уже запущен.
    started: AtomicBool,
}

impl Job {
    fn set(&self, p: Phase) {
        *lock(&self.phase) = p;
    }

    fn phase(&self) -> Phase {
        lock(&self.phase).clone()
    }

    fn fraction(&self) -> f64 {
        f64::from_bits(self.progress.load(Ordering::Relaxed)).clamp(0.0, 1.0)
    }

    fn matches(&self, rid: i64, sid: i64, pos: i32) -> bool {
        self.req.release_id == rid && self.req.source_id == sid && self.req.position == pos
    }
}

pub struct Downloads {
    http: Http,
    storage: Storage,
    data_dir: PathBuf,
    jobs: Mutex<Vec<Arc<Job>>>,
    next_id: AtomicU64,
}

impl Downloads {
    pub fn new(http: Http, storage: Storage, data_dir: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            http,
            storage,
            data_dir,
            jobs: Mutex::new(Vec::new()),
            next_id: AtomicU64::new(1),
        })
    }

    /// Ставит серию в очередь. Возвращает id задачи (0 — серия уже скачана или уже в очереди).
    pub fn enqueue(self: &Arc<Self>, req: DlRequest, client: AnixartClient) -> u64 {
        if download::find(&self.storage, req.release_id, req.source_id, req.position).is_some() {
            return 0;
        }
        let id = {
            let mut jobs = lock(&self.jobs);
            if jobs.iter().any(|j| {
                j.matches(req.release_id, req.source_id, req.position) && !j.phase().finished()
            }) {
                return 0;
            }
            // Старую неудавшуюся/отменённую попытку заменяем новой.
            jobs.retain(|j| {
                !(j.matches(req.release_id, req.source_id, req.position) && j.phase().finished())
            });
            let id = self.next_id.fetch_add(1, Ordering::Relaxed);
            jobs.push(Arc::new(Job {
                id,
                req,
                client,
                progress: AtomicU64::new(0f64.to_bits()),
                cancel: AtomicBool::new(false),
                phase: Mutex::new(Phase::Queued),
                started: AtomicBool::new(false),
            }));
            id
        };
        self.pump();
        id
    }

    /// Запускает ожидающие загрузки, пока есть свободные места.
    fn pump(self: &Arc<Self>) {
        let to_start: Vec<Arc<Job>> = {
            let jobs = lock(&self.jobs);
            let running = jobs
                .iter()
                .filter(|j| j.started.load(Ordering::Relaxed) && !j.phase().finished())
                .count();
            let free = MAX_PARALLEL.saturating_sub(running);
            jobs.iter()
                .filter(|j| {
                    !j.started.load(Ordering::Relaxed) && matches!(j.phase(), Phase::Queued)
                })
                .take(free)
                .cloned()
                .inspect(|j| j.started.store(true, Ordering::Relaxed))
                .collect()
        };
        for job in to_start {
            let me = self.clone();
            let worker = job.clone();
            let spawned = std::thread::Builder::new()
                .name(format!("anilot-dl-{}", job.id))
                .spawn(move || {
                    let phase = me.work(&worker);
                    worker.set(phase);
                    me.pump();
                });
            if spawned.is_err() {
                job.set(Phase::Failed("не удалось запустить поток загрузки".into()));
            }
        }
    }

    fn work(&self, job: &Job) -> Phase {
        if job.cancel.load(Ordering::Relaxed) {
            return Phase::Cancelled;
        }
        job.set(Phase::Preparing);
        let req = &job.req;
        let target = match job
            .client
            .episode_target(req.release_id, req.source_id, req.position)
        {
            Ok(t) => t,
            Err(e) => return Phase::Failed(e.to_string()),
        };
        let url = if target.url.is_empty() {
            req.episode_url.clone()
        } else {
            target.url
        };
        let media = match sources::resolve(&self.http, &url) {
            Ok(m) => m,
            Err(e) => return Phase::Failed(e.to_string()),
        };
        let Some(variant) = media.pick(&req.quality).cloned() else {
            return Phase::Failed("у серии нет доступных потоков".into());
        };
        if variant.label == "file" {
            return Phase::Failed("серия уже скачана".into());
        }
        if job.cancel.load(Ordering::Relaxed) {
            return Phase::Cancelled;
        }
        job.set(Phase::Downloading);
        let dir = download::default_dir(&self.data_dir);
        let r = download::Request {
            dir: &dir,
            release_id: req.release_id,
            release_title: &req.release_title,
            image: &req.image,
            source_id: req.source_id,
            position: req.position,
            episode_name: &req.episode_name,
            mal_id: req.mal_id,
            quality: &req.quality,
        };
        let progress = |f: f64| job.progress.store(f.to_bits(), Ordering::Relaxed);
        match download::download(
            &self.http,
            &self.storage,
            &media,
            &variant,
            &r,
            &progress,
            &job.cancel,
        ) {
            Ok(_) => Phase::Done,
            Err(Error::Cancelled) => Phase::Cancelled,
            Err(e) => Phase::Failed(e.to_string()),
        }
    }

    pub fn snapshot(&self) -> Value {
        let jobs = lock(&self.jobs);
        Value::Array(
            jobs.iter()
                .map(|j| {
                    let phase = j.phase();
                    let error = if let Phase::Failed(e) = &phase {
                        e.clone()
                    } else {
                        String::new()
                    };
                    json!({
                        "id": j.id,
                        "release_id": j.req.release_id,
                        "release_title": j.req.release_title,
                        "image": j.req.image,
                        "source_id": j.req.source_id,
                        "position": j.req.position,
                        "episode_name": j.req.episode_name,
                        "phase": phase.name(),
                        "progress": if matches!(phase, Phase::Done) { 1.0 } else { j.fraction() },
                        "error": error,
                    })
                })
                .collect(),
        )
    }

    pub fn cancel(&self, id: u64) {
        if let Some(j) = lock(&self.jobs).iter().find(|j| j.id == id) {
            j.cancel.store(true, Ordering::Relaxed);
            // Серия ещё ждёт очереди — отменяем сразу, поток не запускался.
            if !j.started.load(Ordering::Relaxed) {
                j.set(Phase::Cancelled);
            }
        }
    }

    /// Повторяет неудавшуюся или отменённую загрузку.
    pub fn retry(self: &Arc<Self>, id: u64) -> u64 {
        let found = lock(&self.jobs)
            .iter()
            .find(|j| j.id == id)
            .map(|j| (j.req.clone(), j.client.clone()));
        match found {
            Some((req, client)) => self.enqueue(req, client),
            None => 0,
        }
    }

    /// Убирает из списка завершённые задачи (успешные, отменённые и неудавшиеся).
    pub fn clear_finished(&self) {
        lock(&self.jobs).retain(|j| !j.phase().finished());
    }
}

pub fn grouped_json(storage: &Storage) -> Value {
    let groups = download::grouped(storage);
    Value::Array(
        groups
            .into_iter()
            .map(|(title, items)| {
                let items: Vec<Value> = items.iter().map(downloaded_json).collect();
                json!({ "title": title, "items": items })
            })
            .collect(),
    )
}

pub fn downloaded_json(d: &DownloadedEpisode) -> Value {
    json!({
        "release_id": d.release_id,
        "release_title": d.release_title,
        "image": d.image,
        "source_id": d.source_id,
        "position": d.position,
        "episode_name": d.episode_name,
        "path": d.path,
        "size": d.size,
        "saved_at": d.saved_at,
        "mal_id": d.mal_id,
    })
}

// ───────────────────────── Shikimori ─────────────────────────

#[derive(Default)]
struct SyncState {
    running: bool,
    kind: String,
    step: String,
    progress: f64,
    report: Option<String>,
    failed: bool,
}

pub struct SyncJob {
    state: Mutex<SyncState>,
    cancel: AtomicBool,
}

impl SyncJob {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(SyncState::default()),
            cancel: AtomicBool::new(false),
        })
    }

    pub fn status(&self) -> Value {
        let s = lock(&self.state);
        json!({
            "running": s.running,
            "kind": s.kind,
            "step": s.step,
            "progress": s.progress,
            "report": s.report,
            "failed": s.failed,
        })
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// Запускает импорт (`nickname = Some`) или экспорт (`None`) в отдельном потоке.
    pub fn start(
        self: &Arc<Self>,
        shiki: Shikimori,
        client: AnixartClient,
        nickname: Option<String>,
        sync_progress: bool,
    ) -> Result<(), String> {
        {
            let mut s = lock(&self.state);
            if s.running {
                return Err("синхронизация уже идёт".into());
            }
            *s = SyncState {
                running: true,
                kind: if nickname.is_some() {
                    "import".into()
                } else {
                    "export".into()
                },
                step: "Подготовка".into(),
                ..SyncState::default()
            };
        }
        self.cancel.store(false, Ordering::Relaxed);
        let me = self.clone();
        let spawned = std::thread::Builder::new()
            .name("anilot-shiki".into())
            .spawn(move || {
                let progress = |step: &str, f: f64| {
                    let mut s = lock(&me.state);
                    s.step = step.to_string();
                    s.progress = f.clamp(0.0, 1.0);
                };
                let report: SyncReport = match &nickname {
                    Some(n) => shiki.import_lists(&client, n, sync_progress, &progress, &me.cancel),
                    None => shiki.export_lists(&client, sync_progress, &progress, &me.cancel),
                };
                let mut s = lock(&me.state);
                s.running = false;
                s.progress = 1.0;
                s.failed = report.fatal_error.is_some();
                s.report = Some(report.summary());
            });
        match spawned {
            Ok(_) => Ok(()),
            Err(e) => {
                lock(&self.state).running = false;
                Err(e.to_string())
            }
        }
    }
}
