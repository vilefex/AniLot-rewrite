//! Паритет маршрутов API: таблица `routes::ROUTES` (285 записей), список `routes_parity.txt`, код клиента и
//! реальные запросы к локальному серверу. Ни сети, ни аккаунта не нужно.
//!
//! Что проверяется:
//! 1. таблица совпадает со списком (метод, шаблон, порядок), записей ровно 285, без повторов;
//! 2. каждый маршрут при вызове `AnixartClient::call` уходит на сервер с тем же методом и путём, что в таблице,
//!    с токеном профиля в query, а POST — с телом JSON;
//! 3. маршруты, у которых «получен» ответ `code != 0`, превращаются в ошибку (а не в успех);
//! 4. все пути, зашитые в `client.rs`, есть в таблице (кроме явно перечисленных устаревших) — типизированные методы
//!    не могут разойтись с таблицей.

use anilot_core::anixart::routes::{self, Method, ROUTES};
use anilot_core::anixart::AnixartClient;
use anilot_core::http::Http;
use serde_json::json;
use std::collections::HashSet;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

const LIST: &str = include_str!("routes_parity.txt");
const CLIENT_SRC: &str = include_str!("../src/anixart/client.rs");
const TOKEN: &str = "parity-token";

#[derive(Clone, Debug)]
struct Seen {
    method: String,
    path: String,
    query: String,
    content_type: String,
    body: String,
}

/// Локальный сервер: отвечает `{"code":0}` (или `{"code":N}` на пути `/__fail`) и запоминает каждый запрос.
fn serve() -> (String, Arc<Mutex<Vec<Seen>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("порт");
    let base = format!("http://{}", listener.local_addr().unwrap());
    let seen: Arc<Mutex<Vec<Seen>>> = Arc::default();
    let log = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let log = log.clone();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    return;
                }
                let mut parts = line.split_whitespace();
                let (method, target) = (parts.next().unwrap_or("").to_string(), parts.next().unwrap_or("").to_string());
                let (mut len, mut ct) = (0usize, String::new());
                loop {
                    let mut h = String::new();
                    if reader.read_line(&mut h).unwrap_or(0) == 0 || h == "\r\n" {
                        break;
                    }
                    let lower = h.to_ascii_lowercase();
                    if let Some(v) = lower.strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap_or(0);
                    }
                    if let Some(v) = lower.strip_prefix("content-type:") {
                        ct = v.trim().to_string();
                    }
                }
                let mut body = vec![0u8; len];
                let _ = reader.read_exact(&mut body);
                let (path, query) = target.split_once('?').map(|(p, q)| (p.to_string(), q.to_string())).unwrap_or((target.clone(), String::new()));
                let reply = if path == "/__fail" { r#"{"code":3}"# } else { r#"{"code":0}"# };
                log.lock().unwrap().push(Seen { method, path, query, content_type: ct, body: String::from_utf8_lossy(&body).into_owned() });
                let mut s = stream;
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", reply.len(), reply);
            });
        }
    });
    (base, seen)
}

fn expected_path(template: &str, args: &[String]) -> String {
    let mut it = args.iter();
    let mut out = String::from("/");
    for (i, part) in template.split("{}").enumerate() {
        if i > 0 {
            out.push_str(it.next().unwrap());
        }
        out.push_str(part);
    }
    out
}

#[test]
fn table_matches_the_parity_list() {
    let list: Vec<(&str, &str)> = LIST.lines().filter(|l| !l.trim().is_empty()).map(|l| l.split_once(' ').unwrap()).collect();
    assert_eq!(list.len(), 285, "в списке паритета должно быть 285 маршрутов");
    assert_eq!(ROUTES.len(), 285);
    assert_eq!(routes::COUNT, 285);
    for (r, (m, t)) in ROUTES.iter().zip(&list) {
        assert_eq!((r.method.as_str(), r.template), (*m, *t));
    }
    let unique: HashSet<_> = ROUTES.iter().map(|r| (r.method, r.template)).collect();
    assert_eq!(unique.len(), 285, "в таблице есть повторы");
    assert!(ROUTES.iter().all(|r| !r.template.starts_with('/')), "шаблоны — без ведущего «/»");
    assert_eq!(ROUTES.iter().filter(|r| r.method == Method::Get).count(), 166);
    assert_eq!(ROUTES.iter().filter(|r| r.method == Method::Post).count(), 119);
}

#[test]
fn every_route_is_sent_exactly_as_declared() {
    let (base, seen) = serve();
    let client = AnixartClient::with_fixed_base(Http::new(), &base).with_token(Some(TOKEN.into()));
    for (i, route) in ROUTES.iter().enumerate() {
        // Разные числа в параметрах: перепутанный порядок подстановки сразу виден.
        let args: Vec<String> = (0..route.arity()).map(|k| (7 + k * 4 + i % 3).to_string()).collect();
        let refs: Vec<&dyn std::fmt::Display> = args.iter().map(|a| a as &dyn std::fmt::Display).collect();
        let body = json!({ "probe": i });
        let before = seen.lock().unwrap().len();
        client
            .call(route, &refs, &[("extra", "1".into())], (route.method == Method::Post).then_some(&body))
            .unwrap_or_else(|e| panic!("{} {}: {e}", route.method.as_str(), route.template));
        let all = seen.lock().unwrap().clone();
        assert_eq!(all.len(), before + 1, "{} {}: ожидался ровно один запрос", route.method.as_str(), route.template);
        let got = &all[before];
        assert_eq!(got.method, route.method.as_str(), "метод: {}", route.template);
        assert_eq!(got.path, expected_path(route.template, &args), "путь: {}", route.template);
        assert!(got.query.contains(&format!("token={TOKEN}")), "токен: {} ({})", route.template, got.query);
        assert!(got.query.contains("extra=1"), "query: {}", route.template);
        if route.method == Method::Post {
            assert!(got.content_type.starts_with("application/json"), "тип тела: {}", route.template);
            assert_eq!(serde_json::from_str::<serde_json::Value>(&got.body).unwrap(), body, "тело: {}", route.template);
        }
    }
    assert_eq!(seen.lock().unwrap().len(), 285);
}

#[test]
fn wrong_argument_count_never_reaches_the_network() {
    let (base, seen) = serve();
    let client = AnixartClient::with_fixed_base(Http::new(), &base);
    assert!(client.call(&routes::GET_RELEASE_X, &[], &[], None).is_err());
    assert!(client.call(&routes::GET_RELEASE_X, &[&1, &2], &[], None).is_err());
    assert!(seen.lock().unwrap().is_empty());
}

#[test]
fn api_error_codes_are_errors() {
    let (base, _seen) = serve();
    let client = AnixartClient::with_fixed_base(Http::new(), &base);
    // Путь `/__fail` сервер отвечает `{"code":3}`: запрос к несуществующему маршруту строим вручную через таблицу.
    let fake = routes::Route { method: Method::Get, template: "__fail" };
    assert!(client.call(&fake, &[], &[], None).is_err());
}

#[test]
fn paths_hardcoded_in_the_client_belong_to_the_table() {
    // Устаревшие пути, которые клиент ещё использует, но которых нет в таблице актуальных маршрутов
    // (с версии 11 главная приходит одним `discover/hub`), и два «пути», не являющихся маршрутами.
    const LEGACY: [&str; 4] = ["discover/interesting", "discover/discussing", "profileToken/token", "x/1"];
    let known: HashSet<&str> = ROUTES.iter().map(|r| r.template).collect();
    let mut checked = 0;
    let mut rest = CLIENT_SRC;
    while let Some(i) = rest.find("\"/") {
        rest = &rest[i + 1..];
        let end = rest.find('"').unwrap();
        let lit = &rest[..end];
        rest = &rest[end + 1..];
        if lit.contains(char::is_whitespace) || lit.len() < 3 {
            continue;
        }
        let lit = lit.split('?').next().unwrap();
        // `{release_id}` / `{}` / `{}` с форматом → один сегмент-параметр.
        let mut norm = String::new();
        let mut depth = 0;
        for ch in lit.trim_start_matches('/').chars() {
            match ch {
                '{' => {
                    depth += 1;
                    if depth == 1 {
                        norm.push_str("{}");
                    }
                }
                '}' => depth -= 1,
                c if depth == 0 => norm.push(c),
                _ => {}
            }
        }
        if LEGACY.contains(&norm.as_str()) {
            continue;
        }
        assert!(known.contains(norm.as_str()), "путь «{norm}» из client.rs отсутствует в таблице маршрутов");
        checked += 1;
    }
    assert!(checked >= 40, "проверено слишком мало путей ({checked}) — разбор исходника сломался");
}
