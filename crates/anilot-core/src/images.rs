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
use std::sync::mpsc;
use std::time::Duration;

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

/// Скачивает изображение по цепочке попыток (блокирующий вызов).
pub fn fetch(http: &Http, url: &str, opts: &ImageOptions) -> Result<Vec<u8>> {
    if url.trim().is_empty() {
        return Err(Error::msg("пустая ссылка"));
    }
    let attempts = plan(url, opts);
    // Запасной путь стартует, если основной не ответил за это время (первый удачный ответ побеждает).
    let stagger = Duration::from_millis(if opts.alternative { 400 } else { 1200 });
    let (tx, rx) = mpsc::channel::<Result<Vec<u8>>>();
    let total = attempts.len();
    let (mut launched, mut finished) = (0usize, 0usize);
    let mut last: Option<Error> = None;

    let launch = |launched: &mut usize| {
        let a = attempts[*launched].clone();
        let (http, tx) = (http.clone(), tx.clone());
        *launched += 1;
        std::thread::spawn(move || {
            let _ = tx.send(run_attempt(&http, &a));
        });
    };

    launch(&mut launched);
    loop {
        match rx.recv_timeout(stagger) {
            Ok(Ok(bytes)) => return Ok(bytes),
            Ok(Err(e)) => {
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
}
