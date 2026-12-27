//! Коллекции: пути, тела запросов и тексты ошибок проверяются на локальном сервере (без сети и аккаунта).

use anilot_core::anixart::{AnixartClient, CollectionSort, CommentScope};
use anilot_core::http::Http;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

type Log = Arc<Mutex<Vec<(String, String, String)>>>;

/// Отвечает коллекцией с id 5; на путь `/collection/9` — кодом 3 («приватная»).
fn serve() -> (String, Log) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("порт");
    let base = format!("http://{}", listener.local_addr().unwrap());
    let log: Log = Arc::default();
    let seen = log.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let seen = seen.clone();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    return;
                }
                let mut parts = line.split_whitespace();
                let (method, target) = (parts.next().unwrap_or("").to_string(), parts.next().unwrap_or("").to_string());
                let mut len = 0usize;
                loop {
                    let mut h = String::new();
                    if reader.read_line(&mut h).unwrap_or(0) == 0 || h == "\r\n" {
                        break;
                    }
                    if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap_or(0);
                    }
                }
                let mut body = vec![0u8; len];
                let _ = reader.read_exact(&mut body);
                let path = target.split('?').next().unwrap_or("").to_string();
                let reply = if path == "/collection/9" {
                    r#"{"code":3}"#
                } else {
                    r#"{"code":0,"collection":{"id":5,"title":"Лучшее","creator":{"id":2,"login":"neko"}},"content":[{"id":5,"title":"Лучшее","creator":{"@id":1,"id":2,"login":"neko"}},{"id":6,"title":"Ещё","creator":1}],"total_page_count":2,"current_page":0}"#
                };
                seen.lock().unwrap().push((format!("{method} {target}"), method, String::from_utf8_lossy(&body).into_owned()));
                let mut s = stream;
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", reply.len(), reply);
            });
        }
    });
    (base, log)
}

fn client() -> (AnixartClient, Log) {
    let (base, log) = serve();
    (AnixartClient::with_fixed_base(Http::new(), &base).with_token(Some("t".into())), log)
}

#[test]
fn list_uses_sort_and_restores_repeated_authors() {
    let (c, log) = client();
    let page = c.collections(CollectionSort::Week, 0).unwrap();
    assert_eq!(page.items.len(), 2);
    assert_eq!(page.items[1].author_login(), "neko", "повторный автор приходит числом и должен быть восстановлен");
    assert!(page.has_next());
    let (request, ..) = log.lock().unwrap()[0].clone();
    assert!(request.starts_with("GET /collection/all/0?"), "{request}");
    assert!(request.contains("sort=4") && request.contains("where=1") && request.contains("token=t"), "{request}");
}

#[test]
fn create_and_edit_send_full_payload() {
    let (c, log) = client();
    let created = c.collection_create("Лучшее", "описание", true, &[10, 20]).unwrap();
    assert_eq!(created.id, 5);
    c.collection_edit(5, "Новое", "", false, &[20]).unwrap();
    let log = log.lock().unwrap();
    assert!(log[0].0.starts_with("POST /collectionMy/create"));
    let body: serde_json::Value = serde_json::from_str(&log[0].2).unwrap();
    assert_eq!(body["title"], "Лучшее");
    assert_eq!(body["is_private"], true);
    assert_eq!(body["releases"], serde_json::json!([10, 20]));
    assert!(log[1].0.starts_with("POST /collectionMy/edit/5"));
}

#[test]
fn private_collection_gives_readable_error() {
    let (c, _) = client();
    let err = c.collection(9).unwrap_err().to_string();
    assert_eq!(err, "Эта коллекция приватная");
    assert_eq!(c.collection(5).unwrap().title, "Лучшее");
}

#[test]
fn collection_comment_goes_to_collection_path() {
    let (c, log) = client();
    c.collection_add_comment(7, "Круто!", true).unwrap();
    c.scoped_reply(CommentScope::Collection, 7, "Ответ", false, Some(3), Some(2)).unwrap();
    let log = log.lock().unwrap();
    assert!(log[0].0.starts_with("POST /collection/comment/add/7"), "{}", log[0].0);
    let body: serde_json::Value = serde_json::from_str(&log[0].2).unwrap();
    assert_eq!((body["message"].as_str(), body["spoiler"].as_bool(), body["isSpoiler"].as_bool()), (Some("Круто!"), Some(true), Some(true)));
    let reply: serde_json::Value = serde_json::from_str(&log[1].2).unwrap();
    assert_eq!((reply["parentCommentId"].as_i64(), reply["replyToProfileId"].as_i64()), (Some(3), Some(2)));
}
