//! Воспроизведение. GPUI не содержит видеодекодера, поэтому, как и в iOS-оригинале
//! («Внешние плееры»), видео открывается во внешнем плеере. На ПК лучший вариант — mpv:
//! AniSkip-метки превращаются в главы и автопропуск, позиция возвращается в приложение.

use anilot_core::aniskip::SkipMarkers;
use anilot_core::settings::DefaultPlayer;
use anilot_core::sources::ResolvedMedia;
use std::path::{Path, PathBuf};

pub const MPV_SCRIPT: &str = include_str!("../assets/anilot.lua");

pub struct PlayRequest<'a> {
    pub media: &'a ResolvedMedia,
    pub url: String,
    pub title: String,
    pub start: f64,
    pub speed: f32,
    pub subtitle_urls: Vec<String>,
    pub markers: Option<SkipMarkers>,
    pub auto_skip: bool,
}

/// Что делать вызывающему коду после запуска.
pub enum Launched {
    /// Процесс плеера запущен; по завершении читаем состояние из файла.
    Process { child: std::process::Child, state_file: PathBuf },
    /// Нужно открыть ссылку средствами ОС (`cx.open_url`).
    OpenUrl(String),
    /// Скопировать ссылку в буфер обмена.
    CopyLink(String),
}

fn find_binary(candidates: &[&str]) -> Option<String> {
    for c in candidates {
        if c.contains(['/', '\\']) {
            if Path::new(c).exists() {
                return Some((*c).to_string());
            }
        } else if let Some(paths) = std::env::var_os("PATH") {
            for dir in std::env::split_paths(&paths) {
                for ext in ["", ".exe"] {
                    let p = dir.join(format!("{c}{ext}"));
                    if p.is_file() {
                        return Some(p.to_string_lossy().into_owned());
                    }
                }
            }
        }
    }
    None
}

/// Локальный файл (скачанная серия), а не сетевая ссылка.
pub fn is_local_path(url: &str) -> bool {
    !url.contains("://")
}

/// `file:///…` для открытия средствами ОС. Голый путь (`/home/…/001 Серия.mp4`, `C:\…`) система
/// как ссылку не понимает — из-за этого «Смотреть» в загрузках ничего не открывало.
pub fn file_url(path: &str) -> String {
    url::Url::from_file_path(path).map(|u| u.to_string()).unwrap_or_else(|_| format!("file://{path}"))
}

/// Что передать системе: сетевые ссылки как есть, локальные файлы — в виде `file://`.
fn system_target(url: &str) -> String {
    if is_local_path(url) {
        file_url(url)
    } else {
        url.to_string()
    }
}

/// Команда ОС «открыть файл программой по умолчанию».
#[cfg(target_os = "windows")]
fn system_open_command(path: &str) -> std::process::Command {
    use std::os::windows::process::CommandExt;
    let mut cmd = std::process::Command::new("rundll32");
    cmd.arg("url.dll,FileProtocolHandler").arg(path);
    // Без мигающего окна консоли.
    cmd.creation_flags(0x0800_0000);
    cmd
}

#[cfg(target_os = "macos")]
fn system_open_command(path: &str) -> std::process::Command {
    let mut cmd = std::process::Command::new("open");
    cmd.arg(path);
    cmd
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn system_open_command(path: &str) -> std::process::Command {
    let mut cmd = std::process::Command::new("xdg-open");
    cmd.arg(path);
    cmd
}

/// Открывает скачанный файл в приложении, которое система назначила для видео по умолчанию
/// (Windows — «Открыть с помощью → Всегда», macOS — «Программа по умолчанию», Linux — `xdg-open`).
pub fn open_with_system_default(path: &str) -> Result<(), String> {
    use std::process::Stdio;
    let mut child = system_open_command(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("не удалось открыть файл в системном плеере: {e}"))?;
    // Дожидаемся завершения помощника ОС в отдельном потоке, чтобы не оставлять «зомби»-процессов.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

fn header(media: &ResolvedMedia, name: &str) -> Option<String> {
    media.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.clone())
}

/// Ссылка для мобильных плееров iOS (URL-схемы).
#[allow(dead_code)]
pub fn external_url(player: DefaultPlayer, url: &str) -> Option<String> {
    let enc: String = url::form_urlencoded::byte_serialize(url.as_bytes()).collect();
    match player {
        DefaultPlayer::Vlc => Some(format!("vlc-x-callback://x-callback-url/stream?url={enc}")),
        DefaultPlayer::Outplayer => Some(format!("outplayer://{url}")),
        DefaultPlayer::NPlayer => Some(format!("nplayer-{url}")),
        DefaultPlayer::System => Some(url.to_string()),
        _ => None,
    }
}

/// Главы mpv (ffmetadata) из меток AniSkip.
pub fn chapters_file(markers: &SkipMarkers, duration_hint: f64) -> String {
    let mut points: Vec<(f64, f64, &str)> = Vec::new();
    if let Some((a, b)) = markers.recap {
        points.push((a, b, "Рекап"));
    }
    if let Some((a, b)) = markers.opening {
        points.push((a, b, "Опенинг"));
    }
    if let Some((a, b)) = markers.ending {
        points.push((a, b, "Эндинг"));
    }
    points.sort_by(|x, y| x.0.partial_cmp(&y.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut out = String::from(";FFMETADATA1\n");
    let mut cursor = 0.0;
    let ms = |s: f64| (s * 1000.0) as i64;
    let mut push = |start: f64, end: f64, title: &str| {
        out.push_str(&format!("[CHAPTER]\nTIMEBASE=1/1000\nSTART={}\nEND={}\ntitle={}\n", ms(start), ms(end), title));
    };
    for (a, b, name) in points {
        if a > cursor + 1.0 {
            push(cursor, a, "Серия");
        }
        push(a, b, name);
        cursor = b;
    }
    push(cursor, duration_hint.max(cursor + 1.0), "Серия");
    out
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub fn launch(player: DefaultPlayer, req: &PlayRequest, data_dir: &Path) -> Result<Launched, String> {
    use std::process::{Command, Stdio};

    match player {
        DefaultPlayer::CopyLink => Ok(Launched::CopyLink(req.url.clone())),
        DefaultPlayer::Builtin | DefaultPlayer::System | DefaultPlayer::Outplayer | DefaultPlayer::NPlayer => {
            Ok(Launched::OpenUrl(system_target(&req.url)))
        }
        DefaultPlayer::Mpv => {
            let bin = find_binary(&[
                "mpv",
                "/opt/homebrew/bin/mpv",
                "/usr/local/bin/mpv",
                "/Applications/mpv.app/Contents/MacOS/mpv",
                "C:\\Program Files\\mpv\\mpv.exe",
                "C:\\Program Files (x86)\\mpv\\mpv.exe",
            ])
            .ok_or("mpv не найден. Установите mpv (mpv.io) или выберите другой плеер в настройках.")?;
            let dir = data_dir.join("player");
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let script = dir.join("anilot.lua");
            std::fs::write(&script, MPV_SCRIPT).map_err(|e| e.to_string())?;
            let state_file = dir.join("state.txt");
            let _ = std::fs::remove_file(&state_file);

            let mut cmd = Command::new(bin);
            cmd.arg(format!("--force-media-title={}", req.title))
                .arg(format!("--speed={}", req.speed))
                .arg(format!("--script={}", script.display()))
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            if req.start > 5.0 {
                cmd.arg(format!("--start={}", req.start));
            }
            if let Some(r) = header(req.media, "Referer") {
                cmd.arg(format!("--referrer={r}"));
            }
            if let Some(ua) = header(req.media, "User-Agent") {
                cmd.arg(format!("--user-agent={ua}"));
            }
            for sub in &req.subtitle_urls {
                cmd.arg(format!("--sub-file={sub}"));
            }
            let mut opts = vec![format!("anilot-state=%{}%{}", state_file.to_string_lossy().len(), state_file.display())];
            opts.push(format!("anilot-auto={}", if req.auto_skip { 1 } else { 0 }));
            if let Some(m) = &req.markers {
                let fmt = |s: Option<(f64, f64)>| s.map(|(a, b)| format!("{a:.2}:{b:.2}")).unwrap_or_default();
                opts.push(format!("anilot-op={}", fmt(m.opening)));
                opts.push(format!("anilot-ed={}", fmt(m.ending)));
                opts.push(format!("anilot-recap={}", fmt(m.recap)));
                let chapters = dir.join("chapters.ffmeta");
                if std::fs::write(&chapters, chapters_file(m, 1440.0)).is_ok() {
                    cmd.arg(format!("--chapters-file={}", chapters.display()));
                }
            }
            cmd.arg(format!("--script-opts={}", opts.join(",")));
            cmd.arg("--").arg(&req.url);
            let child = cmd.spawn().map_err(|e| format!("не удалось запустить mpv: {e}"))?;
            Ok(Launched::Process { child, state_file })
        }
        DefaultPlayer::Vlc => {
            let bin = find_binary(&[
                "vlc",
                "/Applications/VLC.app/Contents/MacOS/VLC",
                "C:\\Program Files\\VideoLAN\\VLC\\vlc.exe",
                "C:\\Program Files (x86)\\VideoLAN\\VLC\\vlc.exe",
            ])
            .ok_or("VLC не найден. Установите VLC или выберите другой плеер в настройках.")?;
            let mut cmd = Command::new(bin);
            cmd.arg(format!("--meta-title={}", req.title))
                .arg(format!("--rate={}", req.speed))
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            if req.start > 5.0 {
                cmd.arg(format!("--start-time={}", req.start));
            }
            if let Some(r) = header(req.media, "Referer") {
                cmd.arg(format!("--http-referrer={r}"));
            }
            if let Some(ua) = header(req.media, "User-Agent") {
                cmd.arg(format!("--http-user-agent={ua}"));
            }
            cmd.arg(&req.url);
            let child = cmd.spawn().map_err(|e| format!("не удалось запустить VLC: {e}"))?;
            Ok(Launched::Process { child, state_file: data_dir.join("player").join("none.txt") })
        }
    }
}

/// Android: Kotlin/Java-хост (`MainActivity.anilotOpenUrl`) понимает ссылку вида
/// `anilot-play://<mpv|vlc|system>?u=<ссылка>&t=<название>&s=<старт, с>&sub=<субтитры>` и сам собирает
/// нужный `Intent`: mpv-android (`is.xyz.mpv`) и VLC — с явным пакетом, «системный» — через выбор
/// приложения с проверкой, что подходящее приложение вообще есть.
#[cfg(target_os = "android")]
pub fn android_play_url(target: &str, req: &PlayRequest) -> String {
    let mut q = url::form_urlencoded::Serializer::new(String::new());
    q.append_pair("u", &req.url);
    q.append_pair("t", &req.title);
    q.append_pair("s", &(req.start.max(0.0) as i64).to_string());
    for sub in &req.subtitle_urls {
        q.append_pair("sub", sub);
    }
    format!("anilot-play://{target}?{}", q.finish())
}

#[cfg(target_os = "android")]
pub fn launch(player: DefaultPlayer, req: &PlayRequest, _data_dir: &Path) -> Result<Launched, String> {
    match player {
        DefaultPlayer::CopyLink => Ok(Launched::CopyLink(req.url.clone())),
        DefaultPlayer::Mpv => Ok(Launched::OpenUrl(android_play_url("mpv", req))),
        DefaultPlayer::Vlc => Ok(Launched::OpenUrl(android_play_url("vlc", req))),
        // Outplayer и nPlayer — только iOS; на Android открываем системным способом.
        DefaultPlayer::Builtin | DefaultPlayer::System | DefaultPlayer::Outplayer | DefaultPlayer::NPlayer => {
            Ok(Launched::OpenUrl(android_play_url("system", req)))
        }
    }
}

#[cfg(target_os = "ios")]
pub fn launch(player: DefaultPlayer, req: &PlayRequest, _data_dir: &Path) -> Result<Launched, String> {
    match player {
        DefaultPlayer::CopyLink => Ok(Launched::CopyLink(req.url.clone())),
        other if is_local_path(&req.url) => Ok(Launched::OpenUrl(system_target(&req.url))),
        other => Ok(Launched::OpenUrl(external_url(other, &req.url).unwrap_or_else(|| req.url.clone()))),
    }
}

/// Какие плееры показывать в настройках на этой платформе.
pub fn available_players() -> Vec<DefaultPlayer> {
    DefaultPlayer::ALL
        .iter()
        .copied()
        .filter(|p| !cfg!(target_os = "android") || !matches!(p, DefaultPlayer::Outplayer | DefaultPlayer::NPlayer))
        .collect()
}

/// Читает `позиция длительность` из файла, записанного скриптом mpv.
pub fn read_state(path: &Path) -> Option<(f64, f64)> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut it = text.split_whitespace().filter_map(|x| x.parse::<f64>().ok());
    Some((it.next()?, it.next().unwrap_or(0.0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chapters_cover_timeline() {
        let m = SkipMarkers { opening: Some((10.0, 100.0)), ending: Some((1300.0, 1390.0)), recap: None };
        let text = chapters_file(&m, 1440.0);
        assert_eq!(text.matches("[CHAPTER]").count(), 5);
        assert!(text.contains("title=Опенинг"));
    }

    #[test]
    fn mobile_urls() {
        assert_eq!(external_url(DefaultPlayer::Outplayer, "https://x/y.m3u8").unwrap(), "outplayer://https://x/y.m3u8");
        assert!(external_url(DefaultPlayer::CopyLink, "u").is_none());
    }

    #[test]
    fn local_files_become_file_urls() {
        assert!(is_local_path("/home/u/anilot/downloads/Re_Zero/001 Серия.mp4"));
        assert!(is_local_path("C:\\Users\\u\\001.ts"));
        assert!(!is_local_path("https://cdn.example/v.m3u8"));
        #[cfg(unix)]
        assert_eq!(file_url("/tmp/a b.mp4"), "file:///tmp/a%20b.mp4");
        assert_eq!(system_target("https://x/y.mp4"), "https://x/y.mp4");
        assert!(system_target(if cfg!(windows) { "C:\\x\\y.mp4" } else { "/x/y.mp4" }).starts_with("file://"));
    }

    #[test]
    fn reads_state() {
        let p = std::env::temp_dir().join("anilot-state-test.txt");
        std::fs::write(&p, "123.5 1440.0\n").unwrap();
        assert_eq!(read_state(&p), Some((123.5, 1440.0)));
    }
}
