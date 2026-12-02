//! Общее состояние сервисного слоя: HTTP, хранилище, токен, каталог данных.

use anilot_core::anixart::AnixartClient;
use anilot_core::http::Http;
use anilot_core::images::{self, ImageOptions};
use anilot_core::settings::Settings;
use anilot_core::storage::Storage;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Once};

#[derive(Clone)]
pub struct Backend {
    pub http: Http,
    /// Отдельный агент и пул потоков для обложек: медленный CDN не блокирует API и вход.
    pub http_img: Http,
    pub images: ImageLoader,
    pub image_opts: ImageOptions,
    pub storage: Storage,
    pub data_dir: PathBuf,
    pub token: Option<String>,
    pub alternative: bool,
}

/// Каталог данных приложения. На Android/iOS его выставляет хост через `ANILOT_DATA_DIR`.
pub fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("ANILOT_DATA_DIR") {
        return PathBuf::from(dir);
    }
    let home = || std::env::var_os("HOME").map(PathBuf::from);
    let dir = if cfg!(target_os = "windows") {
        std::env::var_os("APPDATA").map(|p| PathBuf::from(p).join("AniLot"))
    } else if cfg!(target_os = "macos") {
        home().map(|h| h.join("Library/Application Support/AniLot"))
    } else if cfg!(any(target_os = "android", target_os = "ios")) {
        None
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(|p| PathBuf::from(p).join("anilot"))
            .or_else(|| home().map(|h| h.join(".local/share/anilot")))
    };
    dir.unwrap_or_else(|| std::env::temp_dir().join("anilot"))
}

pub const TOKEN_KEY: &str = "anixart_token";
pub const PROFILE_KEY: &str = "anixart_profile_id";
pub const LOGIN_KEY: &str = "anixart_login";

impl Backend {
    pub fn open() -> (Self, Settings) {
        let data_dir = data_dir();
        let storage = Storage::open(&data_dir).unwrap_or_else(|_| Storage::memory());
        let settings = Settings::load(&storage);
        let token: Option<String> = storage.get(TOKEN_KEY);
        let backend = Self {
            http: Http::new(),
            http_img: Http::for_images(),
            images: ImageLoader::default(),
            image_opts: image_options(&settings),
            storage,
            data_dir,
            token,
            alternative: settings.alternative_connection,
        };
        backend.warm_up();
        (backend, settings)
    }

    /// Обновляет сетевые настройки после изменения в «Настройках».
    pub fn apply_settings(&mut self, settings: &Settings) {
        self.alternative = settings.alternative_connection;
        self.image_opts = image_options(settings);
    }

    /// Выбирает самое быстрое зеркало API заранее, пока пользователь вводит логин.
    fn warm_up(&self) {
        let client = self.client();
        let _ = std::thread::Builder::new()
            .name("anilot-warmup".into())
            .spawn(move || client.warm_up());
    }

    pub fn client(&self) -> AnixartClient {
        AnixartClient::new(self.http.clone(), self.alternative).with_token(self.token.clone())
    }

    pub fn image_dir(&self) -> PathBuf {
        self.data_dir.join("images")
    }

    /// Путь файла в кэше изображений. Миниатюры (`thumb`) лежат отдельно от оригиналов.
    pub fn image_path(&self, url: &str, thumb: bool) -> PathBuf {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        // http/https-варианты одной ссылки делят один файл кэша
        images::upgrade_https(url).hash(&mut h);
        if thumb {
            return self.image_dir().join(format!("{:016x}_s.jpg", h.finish()));
        }
        let ext = url
            .split(['?', '#'])
            .next()
            .and_then(|u| u.rsplit('.').next())
            .filter(|e| matches!(e.to_lowercase().as_str(), "jpg" | "jpeg" | "png" | "webp" | "gif"))
            .unwrap_or("jpg");
        self.image_dir().join(format!("{:016x}.{ext}", h.finish()))
    }

    /// Ставит загрузку обложки в очередь (не блокирует вызывающий поток).
    pub fn request_image(&self, url: &str, thumb: bool) {
        self.images.enqueue(ImageJob {
            key: image_key(url, thumb),
            url: url.to_string(),
            path: self.image_path(url, thumb),
            thumb,
            http: self.http_img.clone(),
            opts: self.image_opts.clone(),
            batch: 0,
            seq: 0,
        });
    }

    /// Очистка кэша изображений. Возвращает освобождённый объём.
    pub fn clear_image_cache(&self) -> u64 {
        let mut freed = 0;
        if let Ok(rd) = std::fs::read_dir(self.image_dir()) {
            for e in rd.flatten() {
                freed += e.metadata().map(|m| m.len()).unwrap_or(0);
                let _ = std::fs::remove_file(e.path());
            }
        }
        freed
    }

    /// Если кэш больше лимита — удаляем самые старые файлы.
    pub fn trim_image_cache(&self, max_bytes: u64) {
        let Ok(rd) = std::fs::read_dir(self.image_dir()) else { return };
        let mut files: Vec<(std::time::SystemTime, u64, PathBuf)> = rd
            .flatten()
            .filter_map(|e| {
                let m = e.metadata().ok()?;
                Some((m.modified().ok()?, m.len(), e.path()))
            })
            .collect();
        let mut total: u64 = files.iter().map(|f| f.1).sum();
        files.sort_by_key(|f| f.0);
        for (_, size, path) in files {
            if total <= max_bytes {
                break;
            }
            if std::fs::remove_file(path).is_ok() {
                total = total.saturating_sub(size);
            }
        }
    }
}

fn image_options(settings: &Settings) -> ImageOptions {
    let custom = if settings.image_proxy.trim().is_empty() {
        std::env::var("ANILOT_IMAGE_PROXY").unwrap_or_default()
    } else {
        settings.image_proxy.clone()
    };
    ImageOptions {
        alternative: settings.alternative_connection,
        proxy_enabled: settings.image_proxy_enabled,
        custom_proxy: custom,
    }
}

/// Большая сторона миниатюры, px. Постер в ленте — ~176 px; запас под экраны с плотностью 3×.
pub const THUMB_SIDE: u32 = 560;

/// Ключ изображения в таблицах состояния приложения: ссылка + размер (миниатюра / оригинал).
pub fn image_key(url: &str, thumb: bool) -> String {
    if thumb {
        format!("{url}\u{1}s")
    } else {
        url.to_string()
    }
}

/// Задание на загрузку обложки.
pub struct ImageJob {
    pub key: String,
    pub url: String,
    pub path: PathBuf,
    /// Сохранить уменьшенную копию (для постеров), а не оригинал (для галереи).
    pub thumb: bool,
    pub http: Http,
    pub opts: ImageOptions,
    /// Заполняются очередью: пачка (новый экран важнее старого) и порядковый номер внутри неё.
    pub batch: u64,
    pub seq: u64,
}

impl ImageJob {
    /// Скачивает файл в кэш: HTTPS-апгрейд → альтернативное подключение → прокси (см. `anilot_core::images`).
    fn run(&self) -> bool {
        if self.path.exists() {
            return true;
        }
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let Ok(bytes) = images::fetch(&self.http, &self.url, &self.opts) else { return false };
        // Миниатюра: меньше байт на диске, быстрее декодирование и загрузка в видеопамять.
        let bytes = if self.thumb { images::downscale(&bytes, THUMB_SIDE).unwrap_or(bytes) } else { bytes };
        // Атомарная запись: недокачанный файл не будет принят за готовую обложку.
        let tmp = self.path.with_extension("part");
        std::fs::write(&tmp, &bytes).is_ok() && std::fs::rename(&tmp, &self.path).is_ok()
    }
}

/// Параллельных загрузок обложек. Лента главной — это 50–100 картинок сразу.
/// На телефоне потоков меньше: декодирование и уменьшение картинок грузит процессор и отнимает
/// время у потока интерфейса (раньше на 8 потоках лента заметно «подтормаживала»).
const IMAGE_WORKERS: usize = if cfg!(any(target_os = "android", target_os = "ios")) { 3 } else { 12 };

#[derive(Default)]
struct LoaderInner {
    queue: Mutex<Vec<ImageJob>>,
    wake: Condvar,
    done: Mutex<Vec<(String, bool)>>,
    pending: AtomicUsize,
    started: Once,
    batch: AtomicU64,
    seq: AtomicU64,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Очередь загрузки обложек на собственных потоках (не на исполнителе GPUI).
///
/// Приоритет: сначала самая свежая «пачка» (всё, что запросил последний кадр — то есть текущий экран),
/// а внутри пачки — по порядку запроса (сверху вниз, слева направо). Раньше очередь была просто стеком,
/// и первыми грузились последние постеры ленты — те, что за краем экрана.
#[derive(Clone, Default)]
pub struct ImageLoader {
    inner: Arc<LoaderInner>,
}

impl ImageLoader {
    /// Начинает новую пачку: задания, поставленные дальше, обгонят всё, что ещё не успело начаться.
    pub fn new_batch(&self) {
        self.inner.batch.fetch_add(1, Ordering::Relaxed);
    }

    pub fn enqueue(&self, mut job: ImageJob) {
        self.start();
        job.batch = self.inner.batch.load(Ordering::Relaxed);
        job.seq = self.inner.seq.fetch_add(1, Ordering::Relaxed);
        self.inner.pending.fetch_add(1, Ordering::SeqCst);
        lock(&self.inner.queue).push(job);
        self.inner.wake.notify_one();
    }

    /// Сколько заданий ещё в работе (в очереди или выполняется).
    pub fn pending(&self) -> usize {
        self.inner.pending.load(Ordering::SeqCst)
    }

    /// Завершённые задания: `(url, успех)`.
    pub fn take_done(&self) -> Vec<(String, bool)> {
        std::mem::take(&mut *lock(&self.inner.done))
    }

    fn start(&self) {
        self.inner.started.call_once(|| {
            for i in 0..IMAGE_WORKERS {
                let inner = self.inner.clone();
                let _ = std::thread::Builder::new()
                    .name(format!("anilot-img-{i}"))
                    .spawn(move || loop {
                        let job = {
                            let mut q = lock(&inner.queue);
                            loop {
                                let next = q
                                    .iter()
                                    .enumerate()
                                    .max_by_key(|(_, j)| (j.batch, std::cmp::Reverse(j.seq)))
                                    .map(|(i, _)| i);
                                if let Some(i) = next {
                                    break q.swap_remove(i);
                                }
                                q = inner.wake.wait(q).unwrap_or_else(|e| e.into_inner());
                            }
                        };
                        let ok = job.run();
                        lock(&inner.done).push((job.key, ok));
                        inner.pending.fetch_sub(1, Ordering::SeqCst);
                    });
            }
        });
    }
}

pub fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["Б", "КБ", "МБ", "ГБ"];
    let mut v = bytes as f64;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 { format!("{bytes} {}", UNITS[0]) } else { format!("{v:.1} {}", UNITS[i]) }
}

pub fn format_time(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumbs_and_originals_have_separate_keys() {
        assert_ne!(image_key("https://x/a.jpg", true), image_key("https://x/a.jpg", false));
        assert_eq!(image_key("https://x/a.jpg", false), "https://x/a.jpg");
    }

    #[test]
    fn formats() {
        assert_eq!(format_size(1536), "1.5 КБ");
        assert_eq!(format_time(3725.0), "1:02:05");
        assert_eq!(format_time(65.0), "1:05");
    }
}
