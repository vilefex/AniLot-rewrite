//! Загрузка обложек и кадров.
//!
//! Цепочка попыток (каждая следующая стартует сразу после неудачи предыдущей
//! либо через короткую паузу, если предыдущая «зависла» — первый валидный ответ побеждает):
//!
//! 1. **HTTPS-апгрейд** — `http://` и `//host` всегда переписываются в `https://`;
//! 2. **Альтернативное подключение** — тот же адрес, но с другим профилем запроса
//!    (UA клиента Anixart, без `Referer`); если исходная ссылка была `http://` и TLS
//!    недоступен — последним вариантом прямого доступа берётся оригинальная ссылка;
//! 3. **Прокси-fallback** — свой шаблон (`ANILOT_IMAGE_PROXY` / настройки) и публичные
//!    `wsrv.nl` / `images.weserv.nl`: пользователь подключается к прокси по HTTPS,
//!    а до источника докачивает сам прокси (помогает при блокировках CDN).
//!
//! Тело ответа проверяется по сигнатуре: HTML-заглушки провайдера и страницы ошибок
//! прокси не попадают в кэш.

use crate::http::{Http, ANIXART_USER_AGENT, BROWSER_USER_AGENT};
use crate::{Error, Result};
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

pub const REFERER: &str = "https://anixart.tv/";

/// Публичные прокси-сервисы для изображений. `{url}` — закодированная ссылка.
pub const PUBLIC_PROXIES: [&str; 2] = [
    "https://wsrv.nl/?url={url}",
    "https://images.weserv.nl/?url={url}",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageOptions {
    /// «Альтернативное подключение»: резервные пути запускаются почти сразу, без долгого ожидания.
    pub alternative: bool,
    /// Разрешить прокси-fallback.
    pub proxy_enabled: bool,
    /// Свой прокси-шаблон: `https://proxy.example/?u={url}`. Пусто — только публичные.
    pub custom_proxy: String,
}

impl Default for ImageOptions {
    fn default() -> Self {
        Self { alternative: false, proxy_enabled: true, custom_proxy: String::new() }
    }
}

/// Одна попытка загрузки.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attempt {
    pub label: &'static str,
    pub url: String,
    pub headers: Vec<(&'static str, String)>,
}

/// `http://x` и `//x` → `https://x`; `host.tld/path` → `https://host.tld/path`.
pub fn upgrade_https(url: &str) -> String {
    let u = url.trim().replace("\\/", "/");
    if u.is_empty() || u.starts_with("https://") {
        return u;
    }
    if let Some(rest) = u.strip_prefix("http://") {
        return format!("https://{rest}");
    }
    if let Some(rest) = u.strip_prefix("//") {
        return format!("https://{rest}");
    }
    let first = u.split('/').next().unwrap_or_default();
    if !u.starts_with('/') && !u.contains("://") && first.contains('.') {
        return format!("https://{u}");
    }
    u
}

fn enc(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

fn proxy_url(template: &str, target: &str) -> String {
    let t = template.trim();
    if t.contains("{url}") || t.contains("{raw}") {
        t.replace("{url}", &enc(target)).replace("{raw}", target)
    } else {
        format!("{t}{}", enc(target))
    }
}

/// Порядок попыток для ссылки.
pub fn plan(url: &str, opts: &ImageOptions) -> Vec<Attempt> {
    let original = url.trim().replace("\\/", "/");
    let secure = upgrade_https(&original);
    let upgraded = secure != original && original.starts_with("http://");
    let mut v = Vec::new();

    v.push(Attempt {
        label: "https",
        url: secure.clone(),
        headers: vec![("Referer", REFERER.into()), ("User-Agent", BROWSER_USER_AGENT.into())],
    });
    v.push(Attempt {
        label: "alt",
        url: secure.clone(),
        headers: vec![("User-Agent", ANIXART_USER_AGENT.into())],
    });
    if upgraded {
        v.push(Attempt {
            label: "http",
            url: original.clone(),
            headers: vec![("Referer", REFERER.into()), ("User-Agent", BROWSER_USER_AGENT.into())],
        });
    }
    if opts.proxy_enabled {
        let mut templates: Vec<String> = Vec::new();
        if !opts.custom_proxy.trim().is_empty() {
            templates.push(opts.custom_proxy.trim().to_string());
        }
        templates.extend(PUBLIC_PROXIES.iter().map(|s| s.to_string()));
        for t in &templates {
            v.push(Attempt { label: "proxy", url: proxy_url(t, &secure), headers: vec![] });
        }
        // Источник без TLS: отдаём прокси исходную http-ссылку (до прокси — всё равно HTTPS).
        if upgraded {
            v.push(Attempt { label: "proxy-http", url: proxy_url(&templates[0], &original), headers: vec![] });
        }
    }
    v
}

/// Сигнатуры JPEG / PNG / GIF / WebP / BMP / AVIF.
pub fn looks_like_image(b: &[u8]) -> bool {
    b.len() > 12
        && (b.starts_with(&[0xFF, 0xD8, 0xFF])
            || b.starts_with(&[0x89, b'P', b'N', b'G'])
            || b.starts_with(b"GIF8")
            || (b.starts_with(b"RIFF") && &b[8..12] == b"WEBP")
            || b.starts_with(b"BM")
            || &b[4..8] == b"ftyp")
}

fn run_attempt(http: &Http, a: &Attempt) -> Result<Vec<u8>> {
    let headers: Vec<(&str, &str)> = std::iter::once(("Accept", "image/avif,image/webp,image/*,*/*;q=0.8"))
        .chain(a.headers.iter().map(|(k, v)| (*k, v.as_str())))
        .collect();
    let resp = http.get(&a.url, &headers)?;
    if !resp.ok() {
        return Err(Error::Status(resp.status));
    }
    if !looks_like_image(&resp.body) {
        return Err(Error::msg("ответ не является изображением"));
    }
    Ok(resp.body)
}

/// Уменьшает изображение так, чтобы большая сторона не превышала `max_side`, и перекодирует в JPEG.
///
/// Оригинальные постеры — это сотни килобайт и тысячи пикселей, а на экране они занимают ~150 px:
/// GPUI декодирует каждую картинку целиком и заливает её в видеопамять, поэтому лента с десятками
/// постеров «тормозила». Миниатюра весит в разы меньше и декодируется мгновенно.
///
/// `None` — картинка уже маленькая, анимированная (GIF) или формат не поддержан: в кэш кладётся оригинал.
pub fn downscale(bytes: &[u8], max_side: u32) -> Option<Vec<u8>> {
    use image::{codecs::jpeg::JpegEncoder, ExtendedColorType, GenericImageView, ImageReader};

    if max_side == 0 || bytes.starts_with(b"GIF8") {
        return None;
    }
    let img = ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?.decode().ok()?;
    let (w, h) = img.dimensions();
    if w.max(h) <= max_side {
        return None;
    }
    let rgb = img.thumbnail(max_side, max_side).to_rgb8();
    let (w, h) = rgb.dimensions();
    let mut out = Vec::with_capacity(48 * 1024);
    JpegEncoder::new_with_quality(&mut out, 84).encode(rgb.as_raw(), w, h, ExtendedColorType::Rgb8).ok()?;
    // Если перекодирование не дало выигрыша — оставляем оригинал.
    (out.len() < bytes.len()).then_some(out)
}

/// Сколько помнить сработавший обходной путь, прежде чем снова начать с прямого.
const ROUTE_TTL: Duration = Duration::from_secs(5 * 60);

/// Путь, сработавший для CDN: вид попытки и узел, к которому она обращалась.
type Route = (&'static str, String);

fn routes() -> MutexGuard<'static, HashMap<String, (Route, Instant)>> {
    static ROUTES: OnceLock<Mutex<HashMap<String, (Route, Instant)>>> = OnceLock::new();
    ROUTES.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

fn host_of(url: &str) -> String {
    url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(|h| format!("{h}:{}", u.port_or_known_default().unwrap_or(0))))
        .unwrap_or_default()
}

fn route_of(a: &Attempt) -> Route {
    (a.label, host_of(&a.url))
}

/// Ставит первым путь, недавно сработавший для этого CDN. Остальные остаются запасными.
/// Отключённые пути (например прокси) не появляются: переставляется только то, что есть в плане.
fn prefer_known(attempts: &mut [Attempt], source: &str) {
    let known = routes().get(source).filter(|(_, at)| at.elapsed() < ROUTE_TTL).map(|(r, _)| r.clone());
    let Some(route) = known else { return };
    if let Some(i) = attempts.iter().position(|a| route_of(a) == route) {
        attempts[..=i].rotate_right(1);
    }
}

/// `first` — путь, стоящий первым без подсказок: если победил он, помнить нечего.
fn remember_route(source: &str, winner: &Attempt, first: &Route) {
    let route = route_of(winner);
    let mut map = routes();
    if route == *first {
        map.remove(source);
    } else if map.get(source).is_none_or(|(r, at)| *r != route || at.elapsed() >= ROUTE_TTL) {
        // Время не продлевается повторными успехами: раз в `ROUTE_TTL` прямой путь проверяется снова.
        map.insert(source.to_string(), (route, Instant::now()));
    }
}

/// Скачивает изображение по цепочке попыток (блокирующий вызов).
pub fn fetch(http: &Http, url: &str, opts: &ImageOptions) -> Result<Vec<u8>> {
    if url.trim().is_empty() {
        return Err(Error::msg("пустая ссылка"));
    }
    let mut attempts = plan(url, opts);
    let source = host_of(&upgrade_https(url));
    let first = attempts.first().map(route_of).unwrap_or_default();
    prefer_known(&mut attempts, &source);
    // Запасной путь стартует, если основной не ответил за это время (первый удачный ответ побеждает).
    let stagger = Duration::from_millis(if opts.alternative { 400 } else { 1200 });
    let (tx, rx) = mpsc::channel::<(usize, Result<Vec<u8>>)>();
    let total = attempts.len();
    let (mut launched, mut finished) = (0usize, 0usize);
    let mut last: Option<Error> = None;

    let launch = |launched: &mut usize| {
        let index = *launched;
        let a = attempts[index].clone();
        let (http, tx) = (http.clone(), tx.clone());
        *launched += 1;
        std::thread::spawn(move || {
            let _ = tx.send((index, run_attempt(&http, &a)));
        });
    };

    launch(&mut launched);
    loop {
        match rx.recv_timeout(stagger) {
            Ok((index, Ok(bytes))) => {
                remember_route(&source, &attempts[index], &first);
                return Ok(bytes);
            }
            Ok((_, Err(e))) => {
                finished += 1;
                last = Some(e);
                if launched < total {
                    launch(&mut launched);
                } else if finished >= launched {
                    break;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if launched < total {
                    launch(&mut launched);
                }
                // Иначе просто ждём: у каждого запроса есть собственный таймаут агента.
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    Err(last.unwrap_or_else(|| Error::msg("изображение недоступно")))
}

/// Замки по файлам кэша, которые сейчас скачиваются.
type InFlight = Mutex<HashMap<std::path::PathBuf, Arc<Mutex<()>>>>;

/// Скачивает изображение в файл `path`; `max_side` — уменьшить перед сохранением.
///
/// Готовый файл возвращается без обращения к сети. Одновременные вызовы для одного `path`
/// (одна обложка в двух блоках экрана) делят одну загрузку, а не пишут наперегонки во временный файл.
pub fn fetch_to_file(http: &Http, url: &str, opts: &ImageOptions, path: &Path, max_side: Option<u32>) -> Result<()> {
    static IN_FLIGHT: OnceLock<InFlight> = OnceLock::new();
    static TMP: AtomicU64 = AtomicU64::new(0);

    if path.exists() {
        return Ok(());
    }
    let in_flight = IN_FLIGHT.get_or_init(Default::default);
    let lock = in_flight.lock().unwrap_or_else(|e| e.into_inner()).entry(path.to_path_buf()).or_default().clone();
    let result = {
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        // Пока ждали замок, файл мог скачать другой поток.
        if path.exists() {
            Ok(())
        } else {
            fetch(http, url, opts).and_then(|bytes| {
                let bytes = max_side.and_then(|side| downscale(&bytes, side)).unwrap_or(bytes);
                if let Some(dir) = path.parent() {
                    std::fs::create_dir_all(dir).map_err(|e| Error::msg(e.to_string()))?;
                }
                // Атомарная запись: недокачанный файл не будет принят за готовую обложку.
                let tmp = path.with_extension(format!("{}.part", TMP.fetch_add(1, Ordering::Relaxed)));
                std::fs::write(&tmp, &bytes)
                    .and_then(|()| std::fs::rename(&tmp, path))
                    .map_err(|e| Error::msg(e.to_string()))
            })
        }
    };
    let mut map = in_flight.lock().unwrap_or_else(|e| e.into_inner());
    // 2 ссылки — карта и наша копия: ждущих нет, запись больше не нужна.
    if Arc::strong_count(&lock) <= 2 {
        map.remove(path);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn upgrades_to_https() {
        assert_eq!(upgrade_https("http://a.b/c.jpg"), "https://a.b/c.jpg");
        assert_eq!(upgrade_https("//a.b/c.jpg"), "https://a.b/c.jpg");
        assert_eq!(upgrade_https("a.b/c.jpg"), "https://a.b/c.jpg");
        assert_eq!(upgrade_https("https://a.b/c"), "https://a.b/c");
        assert_eq!(upgrade_https("https:\\/\\/a.b\\/c"), "https://a.b/c");
        assert_eq!(upgrade_https("/rel/x.jpg"), "/rel/x.jpg");
        assert_eq!(upgrade_https(""), "");
    }

    #[test]
    fn plan_order_and_proxies() {
        let o = ImageOptions { custom_proxy: "https://p.example/?u={url}".into(), ..Default::default() };
        let p = plan("http://cdn.x/a.jpg", &o);
        let labels: Vec<_> = p.iter().map(|a| a.label).collect();
        assert_eq!(labels, ["https", "alt", "http", "proxy", "proxy", "proxy", "proxy-http"]);
        assert_eq!(p[0].url, "https://cdn.x/a.jpg");
        assert_eq!(p[2].url, "http://cdn.x/a.jpg");
        assert_eq!(p[3].url, "https://p.example/?u=https%3A%2F%2Fcdn.x%2Fa.jpg");
        assert!(p[4].url.starts_with("https://wsrv.nl/"));
        assert!(p[3].headers.is_empty(), "прокси не должен получать Referer");

        let off = ImageOptions { proxy_enabled: false, ..Default::default() };
        assert!(plan("https://cdn.x/a.jpg", &off).iter().all(|a| a.label != "proxy"));
        assert_eq!(plan("https://cdn.x/a.jpg", &off).len(), 2);
    }

    #[test]
    fn downscale_shrinks_large_images_only() {
        let mut big = image::RgbImage::new(900, 1350);
        for (x, y, px) in big.enumerate_pixels_mut() {
            *px = image::Rgb([(x % 251) as u8, (y % 241) as u8, ((x + y) % 239) as u8]);
        }
        let mut png = Vec::new();
        image::DynamicImage::ImageRgb8(big)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let small = downscale(&png, 400).expect("большая картинка должна уменьшаться");
        assert!(looks_like_image(&small) && small.len() < png.len());
        let decoded = image::load_from_memory(&small).unwrap();
        assert_eq!(decoded.height(), 400);
        assert_eq!(decoded.width(), 267);
        // Маленькую картинку и мусор не трогаем.
        assert!(downscale(&small, 400).is_none());
        assert!(downscale(b"<html>not an image at all</html>", 400).is_none());
    }

    #[test]
    fn detects_images() {
        let mut png = vec![0x89, b'P', b'N', b'G', 13, 10, 26, 10];
        png.extend_from_slice(&[0; 16]);
        assert!(looks_like_image(&png));
        assert!(!looks_like_image(b"<html><body>blocked by provider</body></html>"));
    }

    /// Локальный сервер только с HTTP: https-попытки падают, срабатывает прямой http.
    #[test]
    fn falls_back_when_tls_unavailable() {
        let mut png = vec![0x89, b'P', b'N', b'G', 13, 10, 26, 10];
        png.extend_from_slice(&[7; 32]);
        let body = png.clone();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let body = body.clone();
                std::thread::spawn(move || {
                    let mut s = stream;
                    let mut buf = [0u8; 2048];
                    let n = s.read(&mut buf).unwrap_or(0);
                    if buf[..n].starts_with(b"GET ") {
                        let head = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = s.write_all(head.as_bytes());
                        let _ = s.write_all(&body);
                    }
                });
            }
        });
        let opts = ImageOptions { proxy_enabled: false, alternative: true, ..Default::default() };
        let got = fetch(&Http::for_images(), &format!("http://127.0.0.1:{port}/a.png"), &opts).unwrap();
        assert_eq!(got, png);
    }

    /// Локальный сервер: отдаёт PNG-сигнатуру на любой запрос с задержкой и считает обращения.
    fn counting_server() -> (String, Arc<AtomicU64>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let hits = Arc::new(AtomicU64::new(0));
        let counter = hits.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut stream = stream;
                let mut buf = [0u8; 2048];
                let n = stream.read(&mut buf).unwrap_or(0);
                // TLS-рукопожатие (попытки по https) сразу обрываем.
                if !buf[..n].starts_with(b"GET ") {
                    continue;
                }
                counter.fetch_add(1, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(100));
                let body = [0x89, b'P', b'N', b'G', 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
                let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(&body));
            }
        });
        (base, hits)
    }

    #[test]
    fn concurrent_requests_share_one_download() {
        let (base, hits) = counting_server();
        let dir = std::env::temp_dir().join(format!("anilot-img-dedup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("a.img");
        let opts = ImageOptions { proxy_enabled: false, ..Default::default() };
        let url = format!("{base}/a.png");
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| fetch_to_file(&Http::for_images(), &url, &opts, &path, Some(560)).unwrap());
            }
        });
        assert!(path.exists());
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "временные файлы не остаются");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn working_route_goes_first_next_time() {
        let opts = ImageOptions::default();
        let mut attempts = plan("https://route-test.invalid/a.jpg", &opts);
        let source = host_of("https://route-test.invalid/a.jpg");
        let first = route_of(&attempts[0]);
        let proxy = attempts.iter().find(|a| a.label == "proxy").unwrap().clone();
        remember_route(&source, &proxy, &first);

        prefer_known(&mut attempts, &source);
        assert_eq!(route_of(&attempts[0]), route_of(&proxy));
        assert_eq!(attempts[1].label, "https", "прямой путь остаётся первым запасным");
        assert_eq!(attempts.len(), plan("https://route-test.invalid/a.jpg", &opts).len());

        // Прокси выключен в настройках — подсказка не должна его вернуть.
        let mut direct = plan("https://route-test.invalid/a.jpg", &ImageOptions { proxy_enabled: false, ..opts });
        prefer_known(&mut direct, &source);
        assert!(direct.iter().all(|a| a.label != "proxy"));

        let original = plan("https://route-test.invalid/a.jpg", &ImageOptions::default());
        remember_route(&source, &original[0], &first);
        assert!(!routes().contains_key(&source), "прямой путь снова работает — подсказка забыта");
    }
}
