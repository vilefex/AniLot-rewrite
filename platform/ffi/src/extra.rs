//! Остальные функции desktop-приложения, доступные мобильным клиентам:
//! загрузки, Shikimori, AniSkip, друзья и каналы, проверка обновлений, размер кэша.
//!
//! Модуль дочерний по отношению к `lib.rs`, поэтому видит приватные поля `Engine`.

use super::*;
use crate::jobs::{self, DlRequest};
use anilot_core::{aniskip, download, shikimori, update};

impl Engine {
    fn shiki(&self) -> shikimori::Shikimori {
        let s = self.st();
        shikimori::Shikimori::new(
            self.http_slow.clone(),
            self.storage.clone(),
            &s.settings.shikimori_client_id,
            &s.settings.shikimori_client_secret,
        )
    }

    fn dir_size(dir: &std::path::Path) -> u64 {
        let mut total = 0;
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                if let Ok(m) = e.metadata() {
                    total += if m.is_dir() {
                        Self::dir_size(&e.path())
                    } else {
                        m.len()
                    };
                }
            }
        }
        total
    }

    /// Коллекция для мобильного интерфейса: добавляет `cover` (своя картинка или постер первого релиза)
    /// и `is_mine` (как `is_my_collection` на desktop).
    fn collection_json(&self, c: &Collection) -> FfiResult<Value> {
        let me = self.st().profile_id;
        let is_mine = c
            .creator
            .as_ref()
            .is_some_and(|u| u.is_me || (me > 0 && u.id == me));
        let mut v = serde_json::to_value(c).map_err(err)?;
        if let Some(obj) = v.as_object_mut() {
            obj.insert("cover".into(), Value::String(c.cover()));
            obj.insert("is_mine".into(), Value::Bool(is_mine));
        }
        Ok(v)
    }

    fn collection_page(&self, p: Page<Collection>) -> FfiResult<String> {
        let has_next = p.has_next();
        let items: Vec<Value> = p
            .items
            .iter()
            .map(|c| self.collection_json(c))
            .collect::<FfiResult<_>>()?;
        js(
            &json!({"items": items, "page": p.page, "total_pages": p.total_pages, "total_count": p.total_count, "has_next": has_next}),
        )
    }
}

#[uniffi::export]
impl Engine {
    // ───────── Загрузки ─────────

    /// Ставит серию в очередь. `0` — серия уже скачана или уже в очереди.
    ///
    /// `quality` — выбранное качество («2160», «1080», «auto»…). Пустая строка: берётся качество загрузок
    /// из настроек, а если там «спрашивать» — предпочитаемое качество просмотра.
    pub fn download_enqueue(
        &self,
        release_id: i64,
        release_title: String,
        image: String,
        source_id: i64,
        position: i32,
        episode_name: String,
        episode_url: String,
        quality: String,
    ) -> u64 {
        let quality = {
            let st = self.st();
            let q = quality.trim();
            if q.is_empty() || q == anilot_core::settings::DOWNLOAD_ASK {
                anilot_core::settings::download_quality_choice(&st.settings)
                    .unwrap_or_else(|| st.settings.preferred_quality.clone())
            } else {
                q.to_string()
            }
        };
        let req = DlRequest {
            release_id,
            release_title,
            image,
            source_id,
            position,
            episode_name,
            episode_url,
            quality,
            mal_id: aniskip::cached_mal_id(&self.storage, release_id),
        };
        self.downloads.enqueue(req, self.client())
    }

    /// Состояние очереди: `[{id, release_title, position, episode_name, phase, progress, error}]`.
    pub fn download_jobs(&self) -> FfiResult<String> {
        js(&self.downloads.snapshot())
    }

    pub fn download_cancel(&self, id: u64) {
        self.downloads.cancel(id);
    }

    pub fn download_retry(&self, id: u64) -> u64 {
        self.downloads.retry(id)
    }

    pub fn download_clear_finished(&self) {
        self.downloads.clear_finished();
    }

    /// Скачанные серии, сгруппированные по названию: `[{title, items: [...]}]`.
    pub fn downloads(&self) -> FfiResult<String> {
        js(&jobs::grouped_json(&self.storage))
    }

    /// Путь к скачанной серии (если она есть на устройстве).
    pub fn downloaded_path(
        &self,
        release_id: i64,
        source_id: i64,
        position: i32,
    ) -> Option<String> {
        download::find(&self.storage, release_id, source_id, position).map(|d| d.path)
    }

    pub fn download_remove(&self, path: String) {
        if let Some(item) = download::list(&self.storage)
            .into_iter()
            .find(|d| d.path == path)
        {
            download::remove(&self.storage, &item);
            self.storage.flush();
        }
    }

    pub fn downloads_size(&self) -> u64 {
        download::total_size(&self.storage)
    }

    pub fn image_cache_size(&self) -> u64 {
        Self::dir_size(&self.data_dir.join("images"))
    }

    // ───────── AniSkip ─────────

    /// Метки опенинга / эндинга / рекапа серии: `{mal_id, opening: [a, b], ending: [a, b], recap: [a, b]}`.
    /// `null`, если AniSkip выключен, MAL ID не найден или меток нет.
    pub fn aniskip(&self, release_id: i64, episode: i32) -> FfiResult<String> {
        if !self.st().settings.aniskip {
            return js(&Value::Null);
        }
        let release = self.client().release(release_id).map_err(err)?;
        let Some(mal) = aniskip::lookup_mal_id(&self.http_slow, &self.storage, &release) else {
            return js(&Value::Null);
        };
        match aniskip::fetch_markers(&self.http_slow, &self.storage, mal, episode) {
            Some(m) => js(
                &json!({"mal_id": mal, "opening": m.opening, "ending": m.ending, "recap": m.recap}),
            ),
            None => js(&Value::Null),
        }
    }

    // ───────── Shikimori ─────────

    pub fn shiki_state(&self) -> FfiResult<String> {
        let shiki = self.shiki();
        let s = self.st();
        js(&json!({
            "authorized": shiki.is_authorized(),
            "nickname": shiki.nickname(),
            "client_id": s.settings.shikimori_client_id,
            "client_secret": s.settings.shikimori_client_secret,
            "redirect_uri": shiki.redirect_uri,
            // Оба адреса для поля «Redirect URI» приложения Shikimori (ПК + телефон) и готовый
            // текст для буфера обмена — по одному адресу на строку.
            "redirect_uris": shikimori::REDIRECT_URIS,
            "redirect_block": shikimori::redirect_uris_text(),
            "app_name": shikimori::APP_NAME,
            "last_import_nickname": s.settings.last_import_nickname,
            "sync_progress": s.settings.sync_progress,
        }))
    }

    /// Адрес страницы подтверждения доступа (с `state` и PKCE). Client Secret не обязателен:
    /// у «публичного» приложения Shikimori его нет.
    pub fn shiki_authorize_url(&self) -> FfiResult<String> {
        let shiki = self.shiki();
        let login = shiki.begin_login().map_err(err)?;
        // Вход нужно пережить выгрузку приложения, пока открыт браузер.
        self.storage.flush();
        Ok(login.url)
    }

    /// Принимает код, адрес страницы с кодом или всю ссылку `anilot://shikimori?code=…&state=…`.
    /// Возвращает ник.
    pub fn shiki_exchange_code(&self, input: String) -> FfiResult<String> {
        let nick = self.shiki().complete_login(&input).map_err(err)?;
        self.storage.flush();
        Ok(nick)
    }

    pub fn shiki_sign_out(&self) {
        self.shiki().sign_out();
        self.storage.flush();
    }

    /// Импорт публичного списка Shikimori → Anixart (нужен вход в Anixart).
    pub fn shiki_import(&self, nickname: String) -> FfiResult<()> {
        let nickname = nickname.trim().to_string();
        if nickname.is_empty() {
            return Err(err("Введите ник на Shikimori"));
        }
        let client = self.client();
        if !client.is_authorized() {
            return Err(err("Сначала войдите в аккаунт Anixart"));
        }
        let sync_progress = {
            let mut st = self.st();
            st.settings.last_import_nickname = nickname.clone();
            st.settings.save(&self.storage);
            st.settings.sync_progress
        };
        self.sync
            .start(self.shiki(), client, Some(nickname), sync_progress)
            .map_err(err)
    }

    /// Экспорт списков Anixart → Shikimori (нужна авторизация в обоих сервисах).
    pub fn shiki_export(&self) -> FfiResult<()> {
        let client = self.client();
        if !client.is_authorized() {
            return Err(err("Сначала войдите в аккаунт Anixart"));
        }
        let shiki = self.shiki();
        if !shiki.is_authorized() {
            return Err(err("Сначала войдите через Shikimori"));
        }
        let sync_progress = self.st().settings.sync_progress;
        self.sync
            .start(shiki, client, None, sync_progress)
            .map_err(err)
    }

    pub fn shiki_status(&self) -> FfiResult<String> {
        js(&self.sync.status())
    }

    pub fn shiki_cancel(&self) {
        self.sync.cancel();
    }

    // ───────── Профили, друзья ─────────

    pub fn profile_list(&self, profile_id: i64, status: i32, page_no: i32) -> FfiResult<String> {
        page(
            self.client()
                .profile_list(profile_id, ListStatus::from_id(status), page_no)
                .map_err(err)?,
        )
    }

    pub fn profile_votes(&self, profile_id: i64, page_no: i32) -> FfiResult<String> {
        page(
            self.client()
                .profile_votes(profile_id, page_no)
                .map_err(err)?,
        )
    }

    pub fn friends(&self, profile_id: i64, page_no: i32) -> FfiResult<String> {
        page(self.client().friends(profile_id, page_no).map_err(err)?)
    }

    /// Поиск пользователей по логину среди всех (чтобы найти новых друзей). Нужен вход в аккаунт.
    pub fn search_profiles(&self, query: String, page_no: i32) -> FfiResult<String> {
        let query = query.trim();
        if query.is_empty() {
            return Err(err("Введите ник пользователя"));
        }
        let client = self.client();
        if !client.is_authorized() {
            return Err(err("Войдите в аккаунт, чтобы искать пользователей"));
        }
        page(client.search_profiles(query, page_no).map_err(err)?)
    }

    /// Отправляет (`send = true`) или отзывает заявку. Возвращает новый статус дружбы (`-1` — никаких).
    pub fn friend_request(&self, profile_id: i64, send: bool) -> FfiResult<i32> {
        let c = self.client();
        let status = if send {
            c.friend_request_send(profile_id)
        } else {
            c.friend_request_remove(profile_id)
        };
        Ok(status.map_err(err)?.unwrap_or(-1))
    }

    // ───────── Комментарии и коллекции ─────────

    /// `parent_id` / `reply_to_profile_id` = 0 — обычный комментарий.
    pub fn reply_comment(
        &self,
        release_id: i64,
        message: String,
        spoiler: bool,
        parent_id: i64,
        reply_to_profile_id: i64,
    ) -> FfiResult<()> {
        self.client()
            .reply_comment(
                release_id,
                &message,
                spoiler,
                (parent_id > 0).then_some(parent_id),
                (reply_to_profile_id > 0).then_some(reply_to_profile_id),
            )
            .map_err(err)
    }

    /// Ответы на комментарий: JSON-массив.
    pub fn comment_replies(&self, comment_id: i64) -> FfiResult<String> {
        js(&self.client().comment_replies(comment_id).map_err(err)?)
    }

    pub fn comment_vote(&self, comment_id: i64, vote: i32) -> FfiResult<()> {
        self.client().comment_vote(comment_id, vote).map_err(err)
    }

    pub fn profile_comments(&self, profile_id: i64, kind: String, page_no: i32) -> FfiResult<String> {
        page(
            self.client()
                .profile_comments(profile_id, &kind, page_no)
                .map_err(err)?,
        )
    }

    pub fn profile_collections(&self, profile_id: i64, page_no: i32) -> FfiResult<String> {
        self.collection_page(
            self.client()
                .profile_collections(profile_id, page_no)
                .map_err(err)?,
        )
    }

    pub fn collection_releases(&self, collection_id: i64, page_no: i32) -> FfiResult<String> {
        page(
            self.client()
                .collection_releases(collection_id, page_no)
                .map_err(err)?,
        )
    }

    // ───────── Вкладка «Коллекции» ─────────

    /// Общий список. `sort`: 1 — популярные, 2 — за год, 3 — за сезон, 4 — за неделю, 5 — новые, 6 — случайные.
    pub fn collections(&self, sort: i32, page_no: i32) -> FfiResult<String> {
        let sort = CollectionSort::from_id(sort).unwrap_or(CollectionSort::Popular);
        self.collection_page(self.client().collections(sort, page_no).map_err(err)?)
    }

    pub fn search_collections(&self, query: String, page_no: i32) -> FfiResult<String> {
        self.collection_page(
            self.client()
                .search_collections(query.trim(), page_no)
                .map_err(err)?,
        )
    }

    /// Свои коллекции. Без входа в аккаунт — пустая страница.
    pub fn my_collections(&self, page_no: i32) -> FfiResult<String> {
        let me = self.st().profile_id;
        let client = self.client();
        if me <= 0 || !client.is_authorized() {
            return self.collection_page(Page::default());
        }
        self.collection_page(client.profile_collections(me, page_no).map_err(err)?)
    }

    /// Избранные коллекции. Без входа в аккаунт — пустая страница.
    pub fn favorite_collections(&self, page_no: i32) -> FfiResult<String> {
        let client = self.client();
        if !client.is_authorized() {
            return self.collection_page(Page::default());
        }
        self.collection_page(client.collection_favorites(page_no).map_err(err)?)
    }

    pub fn collection(&self, id: i64) -> FfiResult<String> {
        let collection = self.client().collection(id).map_err(err)?;
        js(&self.collection_json(&collection)?)
    }

    pub fn set_collection_favorite(&self, id: i64, on: bool) -> FfiResult<()> {
        let c = self.client();
        if !c.is_authorized() {
            return Err(err("Войдите в аккаунт"));
        }
        if on {
            c.collection_favorite_add(id)
        } else {
            c.collection_favorite_remove(id)
        }
        .map_err(err)
    }

    pub fn delete_collection(&self, id: i64) -> FfiResult<()> {
        self.client().collection_delete(id).map_err(err)
    }

    /// Все релизы своей коллекции (для редактора): JSON-массив.
    pub fn my_collection_releases(&self, id: i64) -> FfiResult<String> {
        js(&self.client().my_collection_releases(id).map_err(err)?)
    }

    /// Поиск аниме для редактора коллекции — в отличие от `search`, не пишет в историю поиска.
    pub fn search_collection_releases(&self, query: String) -> FfiResult<String> {
        page(
            self.client()
                .search_releases(query.trim(), 0)
                .map_err(err)?,
        )
    }

    /// Создаёт (`id = 0`) или сохраняет свою коллекцию. Возвращает её id (`0`, если сервер его не прислал).
    pub fn save_collection(
        &self,
        id: i64,
        title: String,
        description: String,
        is_private: bool,
        release_ids: Vec<i64>,
    ) -> FfiResult<i64> {
        let (title, description) = (title.trim(), description.trim());
        if title.is_empty() {
            return Err(err("Введите название коллекции"));
        }
        if release_ids.is_empty() {
            return Err(err("Добавьте в коллекцию хотя бы одно аниме"));
        }
        let c = self.client();
        if !c.is_authorized() {
            return Err(err("Войдите в аккаунт, чтобы создавать коллекции"));
        }
        let saved = if id > 0 {
            c.collection_edit(id, title, description, is_private, &release_ids)
        } else {
            c.collection_create(title, description, is_private, &release_ids)
        }
        .map_err(err)?;
        Ok(if id > 0 { id } else { saved.id })
    }

    // ───────── Комментарии к коллекциям ─────────

    pub fn collection_comments(&self, id: i64, page_no: i32) -> FfiResult<String> {
        page(
            self.client()
                .collection_comments(id, page_no)
                .map_err(err)?,
        )
    }

    /// `parent_id` / `reply_to_profile_id` = 0 — обычный комментарий.
    pub fn reply_collection_comment(
        &self,
        collection_id: i64,
        message: String,
        spoiler: bool,
        parent_id: i64,
        reply_to_profile_id: i64,
    ) -> FfiResult<()> {
        self.client()
            .scoped_reply(
                CommentScope::Collection,
                collection_id,
                &message,
                spoiler,
                (parent_id > 0).then_some(parent_id),
                (reply_to_profile_id > 0).then_some(reply_to_profile_id),
            )
            .map_err(err)
    }

    pub fn collection_comment_replies(&self, comment_id: i64) -> FfiResult<String> {
        js(&self
            .client()
            .scoped_replies(CommentScope::Collection, comment_id)
            .map_err(err)?)
    }

    pub fn collection_comment_vote(&self, comment_id: i64, vote: i32) -> FfiResult<()> {
        self.client()
            .scoped_comment_vote(CommentScope::Collection, comment_id, vote)
            .map_err(err)
    }

    // ───────── Лента и каналы ─────────

    pub fn article_vote(&self, id: i64, vote: i32) -> FfiResult<()> {
        self.client().article_vote(id, vote).map_err(err)
    }

    pub fn article_comments(&self, id: i64, page_no: i32) -> FfiResult<String> {
        page(self.client().article_comments(id, page_no).map_err(err)?)
    }

    /// Новый комментарий к посту ленты (статье). Нужен вход в аккаунт.
    pub fn add_article_comment(&self, article_id: i64, message: String) -> FfiResult<()> {
        let message = message.trim();
        if message.is_empty() {
            return Err(err("Введите текст комментария"));
        }
        let client = self.client();
        if !client.is_authorized() {
            return Err(err("Войдите в аккаунт, чтобы писать комментарии"));
        }
        client
            .add_article_comment(article_id, message, false, None, None)
            .map_err(err)
    }

    pub fn channel(&self, id: i64) -> FfiResult<String> {
        js(&self.client().channel(id).map_err(err)?)
    }

    pub fn channel_articles(&self, id: i64, page_no: i32) -> FfiResult<String> {
        let p = self.client().channel_articles(id, page_no).map_err(err)?;
        let has_next = p.has_next();
        let items: Vec<Value> = p.items.iter().map(article_json).collect::<FfiResult<_>>()?;
        js(
            &json!({"items": items, "page": p.page, "total_pages": p.total_pages, "total_count": p.total_count, "has_next": has_next}),
        )
    }

    pub fn channel_subscribe(&self, id: i64, on: bool) -> FfiResult<()> {
        let c = self.client();
        if on {
            c.channel_subscribe(id)
        } else {
            c.channel_unsubscribe(id)
        }
        .map_err(err)
    }

    pub fn channels_subscribed(&self, page_no: i32) -> FfiResult<String> {
        page(self.client().channels_subscribed(page_no).map_err(err)?)
    }

    pub fn channels_recommended(&self, page_no: i32) -> FfiResult<String> {
        page(self.client().channels_recommended(page_no).map_err(err)?)
    }

    // ───────── Главная, релиз ─────────

    pub fn discover_watching(&self, page_no: i32) -> FfiResult<String> {
        page(self.client().discover_watching(page_no).map_err(err)?)
    }

    pub fn discover_discussing(&self) -> FfiResult<String> {
        page(self.client().discover_discussing().map_err(err)?)
    }

    pub fn release_videos(&self, id: i64) -> FfiResult<String> {
        js(&self.client().release_videos(id).map_err(err)?)
    }

    pub fn mark_all_watched(&self, release_id: i64, source_id: i64) -> FfiResult<()> {
        self.client()
            .mark_all_watched(release_id, source_id)
            .map_err(err)
    }

    pub fn unmark_watched(&self, release_id: i64, source_id: i64, position: i32) -> FfiResult<()> {
        self.client()
            .unmark_watched(release_id, source_id, position)
            .map_err(err)
    }

    // ───────── Обновления ─────────

    /// `{configured, current, is_newer, tag, name, notes, page_url, asset_url, asset_name}`.
    pub fn check_update(&self) -> FfiResult<String> {
        let current = anilot_core::APP_VERSION;
        let Some(repo) = update::update_repo() else {
            return js(&json!({"configured": false, "current": current}));
        };
        let info = update::check(&self.http_slow, repo, current).map_err(err)?;
        {
            let mut st = self.st();
            st.settings.last_update_check = anilot_core::storage::now_secs();
            st.settings.save(&self.storage);
        }
        js(&json!({
            "configured": true,
            "current": current,
            "is_newer": info.is_newer,
            "tag": info.tag,
            "name": info.name,
            "notes": info.notes,
            "page_url": info.page_url,
            "asset_url": info.asset_url,
            "asset_name": info.asset_name,
        }))
    }
}

#[cfg(test)]
mod collection_tests {
    use super::*;

    fn engine(name: &str) -> Arc<Engine> {
        let dir = std::env::temp_dir().join(format!("anilot-ffi-{name}-{}", std::process::id()));
        Engine::new(dir.to_string_lossy().into_owned())
    }

    #[test]
    fn guests_get_empty_personal_lists() {
        let e = engine("collections-guest");
        for json in [e.my_collections(0).unwrap(), e.favorite_collections(0).unwrap()] {
            let v: Value = serde_json::from_str(&json).unwrap();
            assert_eq!((v["items"].as_array().map(Vec::len), v["has_next"].as_bool()), (Some(0), Some(false)));
        }
    }

    #[test]
    fn save_is_validated_before_any_request() {
        let e = engine("collections-save");
        let message = |title: &str, ids: Vec<i64>| {
            e.save_collection(0, title.into(), String::new(), false, ids)
                .unwrap_err()
                .to_string()
        };
        assert_eq!(message("  ", vec![1]), "Введите название коллекции");
        assert_eq!(message("Лучшее", vec![]), "Добавьте в коллекцию хотя бы одно аниме");
        assert_eq!(message("Лучшее", vec![1]), "Войдите в аккаунт, чтобы создавать коллекции");
    }

    #[test]
    fn collection_json_adds_cover_and_ownership() {
        let e = engine("collections-json");
        let c: Collection = serde_json::from_value(json!({
            "id": 5, "title": "t",
            "creator": {"id": 2, "login": "neko", "is_me": true},
            "releases_preview": [{"id": 1, "image": "poster.jpg"}],
        }))
        .unwrap();
        let v = e.collection_json(&c).unwrap();
        assert_eq!((v["cover"].as_str(), v["is_mine"].as_bool()), (Some("poster.jpg"), Some(true)));
    }
}
