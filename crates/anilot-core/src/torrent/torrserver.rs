//! Клиент TorrServer: добавление раздачи, список файлов, ссылка на поток и (на ПК) собственный
//! экземпляр сервера — скачивается из релизов проекта при первом воспроизведении и запускается
//! только на loopback с собственным каталогом данных.
//!
//! Для потоковой отдачи с максимальным битрейтом на собственном сервере выставляются большой кэш
//! чтения, упреждающее чтение 95 % и повышенный лимит соединений (см. [`Server::tune`]).

use super::parse;
use super::TorrentSettings;
use crate::http::Http;
use crate::{Error, Result};
use base64::Engine;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const DEFAULT_URL: &str = "http://127.0.0.1:8090";
const RELEASE_BASE: &str = "https://github.com/YouROK/TorrServer/releases/latest/download";
/// Сколько ждём метаданные раздачи (магнит без пиров не откроется никогда).
const METADATA_TIMEOUT: Duration = Duration::from_secs(45);
/// Кэш чтения собственного сервера: чем больше, тем лучше переживается пиковый битрейт ремуксов.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
const CACHE_BYTES: i64 = 1 << 30;
#[cfg(any(target_os = "android", target_os = "ios"))]
const CACHE_BYTES: i64 = 256 << 20;

static DATA_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);
static CHILD: Mutex<Option<Child>> = Mutex::new(None);
static TUNED: AtomicBool = AtomicBool::new(false);

/// Каталог данных приложения: сюда кладутся бинарник и база TorrServer.
pub fn set_data_dir(dir: &Path) {
    *DATA_DIR.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir.to_path_buf());
}

fn data_dir() -> Option<PathBuf> {
    DATA_DIR.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Останавливает собственный экземпляр TorrServer (если он был запущен этим приложением).
pub fn shutdown() {
    if let Some(mut child) = CHILD.lock().unwrap_or_else(|e| e.into_inner()).take() {
        let _ = child.kill();
        let _ = child.wait();
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TFile {
    /// Номер файла в раздаче (с единицы) — параметр `index` у потока.
    pub id: i64,
    pub path: String,
    pub length: u64,
}

impl TFile {
    pub fn name(&self) -> &str {
        self.path.rsplit(['/', '\\']).next().unwrap_or(&self.path)
    }
}

#[derive(Clone, Debug)]
pub struct Server {
    /// Адрес API без логина и пароля.
    api: String,
    /// Адрес для ссылок на поток (с `user:pass@`, если заданы).
    public: String,
    auth: Option<String>,
}

impl Server {
    pub fn parse(url: &str) -> Result<Self> {
        let raw = url.trim().trim_end_matches('/');
        let raw = if raw.contains("://") { raw.to_string() } else { format!("http://{raw}") };
        let parsed = url::Url::parse(&raw).map_err(|e| Error::msg(format!("адрес TorrServer: {e}")))?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err(Error::msg("адрес TorrServer должен начинаться с http:// или https://"));
        }
        let auth = (!parsed.username().is_empty()).then(|| {
            let pair = format!("{}:{}", parsed.username(), parsed.password().unwrap_or(""));
            format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(pair))
        });
        let mut clean = parsed.clone();
        let _ = clean.set_username("");
        let _ = clean.set_password(None);
        Ok(Self { api: clean.as_str().trim_end_matches('/').to_string(), public: raw, auth })
    }

    pub fn is_local(&self) -> bool {
        url::Url::parse(&self.api)
            .ok()
            .and_then(|u| u.host_str().map(|h| matches!(h, "127.0.0.1" | "localhost" | "[::1]" | "::1")))
            .unwrap_or(false)
    }

    fn port(&self) -> String {
        url::Url::parse(&self.api).ok().and_then(|u| u.port_or_known_default()).unwrap_or(8090).to_string()
    }

    fn headers(&self) -> Vec<(&str, &str)> {
        let mut h = vec![("Accept", "application/json")];
        if let Some(a) = &self.auth {
            h.push(("Authorization", a.as_str()));
        }
        h
    }

    pub fn echo(&self, http: &Http) -> bool {
        http.get(&format!("{}/echo", self.api), &self.headers()).map(|r| r.ok()).unwrap_or(false)
    }

    fn post(&self, http: &Http, path: &str, body: &Value) -> Result<crate::http::Response> {
        let resp = http.post_json(&format!("{}{path}", self.api), body, &self.headers())?;
        if !resp.ok() {
            let text = resp.text();
            let detail = text.chars().take(200).collect::<String>();
            return Err(if detail.trim().is_empty() { Error::Status(resp.status) } else { Error::msg(format!("TorrServer: {detail}")) });
        }
        Ok(resp)
    }

    /// Добавляет раздачу (магнит, хэш или ссылка на .torrent) и возвращает её хэш.
    pub fn add(&self, http: &Http, link: &str, title: &str) -> Result<(String, Vec<TFile>)> {
        let resp = self.post(http, "/torrents", &json!({"action": "add", "link": link, "title": title, "save_to_db": false}))?;
        let status: Value = resp.json()?;
        let hash = status
            .get("hash")
            .and_then(Value::as_str)
            .filter(|h| !h.is_empty())
            .ok_or_else(|| Error::msg("TorrServer не вернул хэш раздачи"))?
            .to_string();
        Ok((hash, parse_files(&status)))
    }

    /// Ждёт, пока TorrServer получит список файлов раздачи.
    pub fn wait_files(&self, http: &Http, hash: &str) -> Result<Vec<TFile>> {
        let deadline = Instant::now() + METADATA_TIMEOUT;
        loop {
            if let Ok(resp) = self.post(http, "/torrents", &json!({"action": "get", "hash": hash})) {
                if let Ok(status) = resp.json::<Value>() {
                    let files = parse_files(&status);
                    if !files.is_empty() {
                        return Ok(files);
                    }
                }
            }
            if Instant::now() >= deadline {
                return Err(Error::msg("раздача не отдала список файлов (нет раздающих)"));
            }
            std::thread::sleep(Duration::from_millis(800));
        }
    }

    /// Прямая ссылка на файл раздачи с поддержкой `Range` — её открывает плеер.
    pub fn stream_url(&self, hash: &str, file: &TFile) -> String {
        format!("{}/stream/{}?link={hash}&index={}&play", self.public, super::trackers::enc(file.name()), file.id)
    }

    /// Настройки для воспроизведения без просадок при максимальном битрейте.
    pub fn tune(&self, http: &Http) {
        let Ok(resp) = self.post(http, "/settings", &json!({"action": "get"})) else { return };
        let Ok(mut sets) = resp.json::<Value>() else { return };
        let Some(obj) = sets.as_object_mut() else { return };
        obj.insert("CacheSize".into(), json!(CACHE_BYTES));
        obj.insert("ReaderReadAHead".into(), json!(95));
        obj.insert("PreloadCache".into(), json!(50));
        obj.insert("ConnectionsLimit".into(), json!(200));
        obj.insert("TorrentDisconnectTimeout".into(), json!(120));
        obj.insert("ResponsiveMode".into(), json!(true));
        obj.insert("RetrackersMode".into(), json!(1));
        obj.insert("EnableDLNA".into(), json!(false));
        obj.insert("EnableBonjour".into(), json!(false));
        obj.insert("DownloadRateLimit".into(), json!(0));
        let _ = self.post(http, "/settings", &json!({"action": "set", "sets": sets}));
    }
}

fn parse_files(status: &Value) -> Vec<TFile> {
    status
        .get("file_stats")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|f| {
                    Some(TFile {
                        id: f.get("id").and_then(Value::as_i64)?,
                        path: f.get("path").and_then(Value::as_str)?.to_string(),
                        length: f.get("length").and_then(Value::as_u64).unwrap_or(0),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Видеофайл серии `episode` внутри раздачи. `start` — первая серия раздачи по названию.
pub fn pick_file(files: &[TFile], episode: i32, start: i32) -> Option<&TFile> {
    let all_videos: Vec<&TFile> = files.iter().filter(|f| parse::is_video(&f.path)).collect();
    let mut videos: Vec<&TFile> = all_videos.iter().copied().filter(|f| !parse::is_extra(&f.path)).collect();
    if videos.is_empty() {
        videos = all_videos;
    }
    match videos.len() {
        0 => return None,
        1 => return Some(videos[0]),
        _ => {}
    }
    let numbered: Vec<&TFile> = videos.iter().copied().filter(|f| parse::file_episode(&f.path) == Some(episode)).collect();
    if let Some(best) = numbered.into_iter().max_by_key(|f| f.length) {
        return Some(best);
    }
    // Ни у одного файла нет номера (например, «Серия.mkv» в папках) — берём по порядку.
    if videos.iter().all(|f| parse::file_episode(&f.path).is_none()) {
        videos.sort_by(|a, b| a.path.to_lowercase().cmp(&b.path.to_lowercase()));
        let index = (episode - start.max(0)).max(0) as usize;
        return videos.get(index).copied();
    }
    None
}

/// Внешние субтитры серии из той же раздачи.
pub fn pick_subtitles(files: &[TFile], episode: i32) -> Vec<&TFile> {
    let videos = files.iter().filter(|f| parse::is_video(&f.path) && !parse::is_extra(&f.path)).count();
    files
        .iter()
        .filter(|f| parse::is_subtitle(&f.path))
        .filter(|f| videos <= 1 || parse::file_episode(&f.path) == Some(episode))
        .take(6)
        .collect()
}

// ───────────────────────── Собственный экземпляр ─────────────────────────

fn asset_name() -> Option<String> {
    let os = match std::env::consts::OS {
        "linux" => "linux",
        "macos" => "darwin",
        "windows" => "windows",
        "android" => "android",
        _ => return None,
    };
    let arch = match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        "x86" => "386",
        "arm" => "arm7",
        _ => return None,
    };
    Some(format!("TorrServer-{os}-{arch}{}", if os == "windows" { ".exe" } else { "" }))
}

fn looks_executable(head: &[u8]) -> bool {
    head.starts_with(b"\x7fELF") || head.starts_with(b"MZ") || head.starts_with(&[0xcf, 0xfa, 0xed, 0xfe]) || head.starts_with(&[0xca, 0xfe, 0xba, 0xbe])
}

fn install(dir: &Path) -> Result<PathBuf> {
    let name = asset_name().ok_or_else(|| Error::msg("для этой платформы нет сборки TorrServer — укажите адрес внешнего сервера"))?;
    let bin_dir = dir.join("torrserver");
    std::fs::create_dir_all(&bin_dir)?;
    let exe = bin_dir.join(if cfg!(windows) { "TorrServer.exe" } else { "TorrServer" });
    if std::fs::metadata(&exe).map(|m| m.len() > 5 << 20).unwrap_or(false) {
        return Ok(exe);
    }
    let part = bin_dir.join("TorrServer.part");
    let downloader = Http::for_downloads();
    let (status, _, mut reader) =
        downloader.open_stream(&format!("{RELEASE_BASE}/{name}"), &[("User-Agent", crate::http::BROWSER_USER_AGENT)])?;
    if status != 200 {
        return Err(Error::Status(status));
    }
    let mut file = std::fs::File::create(&part)?;
    let written = std::io::copy(&mut reader, &mut file)?;
    drop(file);
    let mut head = [0u8; 4];
    {
        use std::io::Read;
        let _ = std::fs::File::open(&part).and_then(|mut f| f.read(&mut head));
    }
    if written < 5 << 20 || !looks_executable(&head) {
        let _ = std::fs::remove_file(&part);
        return Err(Error::msg("загруженный файл TorrServer повреждён"));
    }
    std::fs::rename(&part, &exe)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755))?;
    }
    Ok(exe)
}

fn spawn(exe: &Path, dir: &Path, port: &str) -> Result<()> {
    let data = dir.join("torrserver").join("data");
    std::fs::create_dir_all(&data)?;
    let mut cmd = Command::new(exe);
    cmd.args(["-p", port, "-i", "127.0.0.1", "-d"]).arg(&data).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let child = cmd.spawn()?;
    let mut slot = CHILD.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(mut old) = slot.replace(child) {
        let _ = old.kill();
    }
    Ok(())
}

/// Возвращает работающий сервер: заданный пользователем либо собственный (скачивается и запускается).
pub fn ensure(http: &Http, cfg: &TorrentSettings) -> Result<Server> {
    let url = if cfg.torrserver_url.trim().is_empty() { DEFAULT_URL } else { cfg.torrserver_url.trim() };
    let server = Server::parse(url)?;
    if server.echo(http) {
        if cfg.torrserver_tune && !TUNED.swap(true, Ordering::Relaxed) {
            server.tune(http);
        }
        return Ok(server);
    }
    if !server.is_local() {
        return Err(Error::msg(format!("TorrServer не отвечает по адресу {}", server.api)));
    }
    if !cfg.torrserver_manage {
        return Err(Error::msg("TorrServer не запущен, а автозапуск выключен в настройках"));
    }
    let dir = data_dir().ok_or_else(|| Error::msg("каталог данных приложения не задан"))?;
    let exe = install(&dir)?;
    spawn(&exe, &dir, &server.port())?;
    let deadline = Instant::now() + Duration::from_secs(25);
    while Instant::now() < deadline {
        if server.echo(http) {
            server.tune(http);
            TUNED.store(true, Ordering::Relaxed);
            return Ok(server);
        }
        std::thread::sleep(Duration::from_millis(400));
    }
    Err(Error::msg("TorrServer не запустился за 25 секунд"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(id: i64, path: &str, length: u64) -> TFile {
        TFile { id, path: path.into(), length }
    }

    #[test]
    fn server_urls() {
        let s = Server::parse("http://user:pass@192.168.1.5:8090/").unwrap();
        assert_eq!(s.api, "http://192.168.1.5:8090");
        assert_eq!(s.public, "http://user:pass@192.168.1.5:8090");
        assert!(s.auth.as_deref().unwrap().starts_with("Basic "));
        assert!(!s.is_local());
        let l = Server::parse("127.0.0.1:8090").unwrap();
        assert!(l.is_local());
        assert_eq!(l.port(), "8090");
        assert!(Server::parse("ftp://x").is_err());
    }

    #[test]
    fn stream_links() {
        let s = Server::parse(DEFAULT_URL).unwrap();
        let url = s.stream_url("abc", &f(3, "Show/[G] Show - 03 (1080p).mkv", 1));
        assert_eq!(url, "http://127.0.0.1:8090/stream/%5BG%5D%20Show%20-%2003%20%281080p%29.mkv?link=abc&index=3&play");
    }

    #[test]
    fn file_selection() {
        let files = vec![
            f(1, "Show/Show - 01.mkv", 100),
            f(2, "Show/Show - 02.mkv", 200),
            f(3, "Show/Show - 02 [alt].mkv", 300),
            f(4, "Show/NCOP1.mkv", 50),
            f(5, "Show/Show - 02.ass", 1),
        ];
        assert_eq!(pick_file(&files, 1, 1).unwrap().id, 1);
        assert_eq!(pick_file(&files, 2, 1).unwrap().id, 3, "из нескольких файлов серии берём самый крупный");
        assert!(pick_file(&files, 9, 1).is_none());
        assert_eq!(pick_subtitles(&files, 2).len(), 1);

        let single = vec![f(1, "Movie.mkv", 10), f(2, "Movie.srt", 1)];
        assert_eq!(pick_file(&single, 5, 1).unwrap().id, 1);

        let unnumbered = vec![f(1, "a/Серия.mkv", 1), f(2, "b/Серия.mkv", 1), f(3, "c/Серия.mkv", 1)];
        assert_eq!(pick_file(&unnumbered, 3, 1).unwrap().id, 3);
    }

    #[test]
    fn status_files() {
        let status = json!({"hash": "h", "file_stats": [{"id": 1, "path": "a.mkv", "length": 5}, {"path": "bad"}]});
        assert_eq!(parse_files(&status), vec![f(1, "a.mkv", 5)]);
    }

    #[test]
    fn executables() {
        assert!(looks_executable(b"\x7fELF\x02") && looks_executable(b"MZ\x90\x00") && !looks_executable(b"<htm"));
    }
}
