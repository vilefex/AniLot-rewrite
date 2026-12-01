//! Живые проверки против настоящих сервисов. Запуск:
//!   cargo test -p anilot-core --test live -- --ignored --nocapture
//! Анонимный доступ Anixart ограничен, поэтому часть вызовов может вернуть ошибку API.

use anilot_core::anixart::AnixartClient;
use anilot_core::http::Http;
use anilot_core::storage::Storage;
use anilot_core::{aniskip, sources};

#[test]
#[ignore]
fn shikimori_resolves_mal_id_and_aniskip_has_markers() {
    let http = Http::new();
    let (mal, ok) = aniskip::resolve_mal_via_shikimori(&http, "Sousou no Frieren", 2023, 28);
    println!("MAL id = {mal:?} (request ok: {ok})");
    assert!(ok);
    let storage = Storage::memory();
    let markers = aniskip::fetch_markers(&http, &storage, mal.unwrap_or(52991), 1);
    println!("markers = {markers:?}");
}

#[test]
#[ignore]
fn anixart_search_and_episodes() {
    let http = Http::new();
    let client = AnixartClient::new(http.clone(), false);
    let page = client.search_releases("Frieren", 0);
    println!("search → {:?}", page.as_ref().map(|p| p.items.iter().map(|r| (r.id, r.title().to_string())).collect::<Vec<_>>()));
    let Ok(page) = page else { return };
    let Some(release) = page.items.first() else { return };
    let full = client.release(release.id).expect("release");
    println!("release {} — {} ({} / {})", full.id, full.title(), full.episodes_released, full.episodes_total);
    let types = client.episode_types(full.id).unwrap_or_default();
    println!("types: {:?}", types.iter().map(|t| &t.name).collect::<Vec<_>>());
    if let Some(t) = types.first() {
        let srcs = client.episode_sources(full.id, t.id).unwrap_or_default();
        println!("sources: {:?}", srcs.iter().map(|s| &s.name).collect::<Vec<_>>());
        if let Some(s) = srcs.first() {
            if let Ok(ep) = client.episode_target(full.id, s.id, 1) {
                println!("episode url: {}", ep.url);
                match sources::resolve(&http, &ep.url) {
                    Ok(m) => println!("resolved via {}: {:?}", m.provider, m.variants),
                    Err(e) => println!("resolve failed: {e}"),
                }
            }
        }
    }
}
