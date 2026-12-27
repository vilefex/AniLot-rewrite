//! Модели ответов Anixart. Сервер нестрог в типах (число/строка/null), поэтому
//! все поля читаются «мягко» и имеют значения по умолчанию.

use serde::de::{self, Deserializer};
use serde::{Deserialize, Serialize};
use serde_json::Value;

fn de_value<'de, D: Deserializer<'de>>(d: D) -> Result<Value, D::Error> {
    Value::deserialize(d)
}

pub fn lenient_string<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(match de_value(d)? {
        Value::String(s) => s,
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        _ => String::new(),
    })
}

pub fn lenient_i64<'de, D: Deserializer<'de>>(d: D) -> Result<i64, D::Error> {
    Ok(match de_value(d)? {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)).unwrap_or(0),
        Value::String(s) => s.trim().parse().unwrap_or(0),
        Value::Bool(b) => b as i64,
        _ => 0,
    })
}

pub fn lenient_i32<'de, D: Deserializer<'de>>(d: D) -> Result<i32, D::Error> {
    lenient_i64(d).map(|v| v as i32)
}

pub fn lenient_f64<'de, D: Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
    Ok(match de_value(d)? {
        Value::Number(n) => n.as_f64().unwrap_or(0.0),
        Value::String(s) => s.trim().parse().unwrap_or(0.0),
        _ => 0.0,
    })
}

pub fn lenient_bool<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    Ok(match de_value(d)? {
        Value::Bool(b) => b,
        Value::Number(n) => n.as_i64().unwrap_or(0) != 0,
        Value::String(s) => matches!(s.as_str(), "true" | "1"),
        _ => false,
    })
}

fn lenient_strings<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    Ok(match de_value(d)? {
        Value::Array(items) => items
            .into_iter()
            .filter_map(|v| match v {
                Value::String(s) => Some(s),
                _ => None,
            })
            .collect(),
        Value::String(s) => vec![s],
        _ => Vec::new(),
    })
}

fn lenient_vec<'de, T: serde::de::DeserializeOwned, D: Deserializer<'de>>(
    d: D,
) -> Result<Vec<T>, D::Error> {
    match de_value(d)? {
        Value::Array(items) => Ok(items.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect()),
        Value::Null => Ok(Vec::new()),
        other => Err(de::Error::custom(format!("ожидался массив, получено {other}"))),
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Named {
    #[serde(deserialize_with = "lenient_i64")]
    pub id: i64,
    #[serde(deserialize_with = "lenient_string")]
    pub name: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Release {
    #[serde(deserialize_with = "lenient_i64")]
    pub id: i64,
    #[serde(deserialize_with = "lenient_string")]
    pub title_ru: String,
    #[serde(deserialize_with = "lenient_string")]
    pub title_original: String,
    #[serde(deserialize_with = "lenient_string")]
    pub title_alt: String,
    #[serde(deserialize_with = "lenient_string")]
    pub image: String,
    #[serde(deserialize_with = "lenient_string")]
    pub description: String,
    #[serde(deserialize_with = "lenient_string")]
    pub year: String,
    #[serde(deserialize_with = "lenient_i32")]
    pub season: i32,
    #[serde(deserialize_with = "lenient_i32")]
    pub episodes_total: i32,
    #[serde(deserialize_with = "lenient_i32")]
    pub episodes_released: i32,
    #[serde(deserialize_with = "lenient_string")]
    pub genres: String,
    #[serde(deserialize_with = "lenient_string")]
    pub country: String,
    #[serde(deserialize_with = "lenient_string")]
    pub studio: String,
    #[serde(deserialize_with = "lenient_string")]
    pub director: String,
    #[serde(deserialize_with = "lenient_string")]
    pub author: String,
    #[serde(deserialize_with = "lenient_string")]
    pub translators: String,
    #[serde(deserialize_with = "lenient_string")]
    pub source: String,
    #[serde(deserialize_with = "lenient_i32")]
    pub duration: i32,
    #[serde(deserialize_with = "lenient_i32")]
    pub age_rating: i32,
    #[serde(deserialize_with = "lenient_f64")]
    pub grade: f64,
    #[serde(deserialize_with = "lenient_f64")]
    pub rating: f64,
    #[serde(deserialize_with = "lenient_i32")]
    pub vote_count: i32,
    /// Сервер присылает мою оценку в поле `your_vote`.
    #[serde(alias = "your_vote", deserialize_with = "lenient_i32")]
    pub my_vote: i32,
    /// Распределение оценок: сколько пользователей поставили 1…5 звёзд.
    #[serde(deserialize_with = "lenient_i32")]
    pub vote_1_count: i32,
    #[serde(deserialize_with = "lenient_i32")]
    pub vote_2_count: i32,
    #[serde(deserialize_with = "lenient_i32")]
    pub vote_3_count: i32,
    #[serde(deserialize_with = "lenient_i32")]
    pub vote_4_count: i32,
    #[serde(deserialize_with = "lenient_i32")]
    pub vote_5_count: i32,
    #[serde(deserialize_with = "lenient_i32")]
    pub comment_count: i32,
    #[serde(alias = "favorites_count", deserialize_with = "lenient_i32")]
    pub favorite_count: i32,
    #[serde(deserialize_with = "lenient_i32")]
    pub watching_count: i32,
    #[serde(deserialize_with = "lenient_i32")]
    pub plan_count: i32,
    #[serde(deserialize_with = "lenient_i32")]
    pub completed_count: i32,
    #[serde(deserialize_with = "lenient_i32")]
    pub hold_on_count: i32,
    #[serde(deserialize_with = "lenient_i32")]
    pub dropped_count: i32,
    #[serde(deserialize_with = "lenient_i32")]
    pub profile_list_status: i32,
    #[serde(deserialize_with = "lenient_bool")]
    pub is_favorite: bool,
    #[serde(deserialize_with = "lenient_bool")]
    pub is_adult: bool,
    #[serde(deserialize_with = "lenient_bool")]
    pub is_play_disabled: bool,
    #[serde(deserialize_with = "lenient_bool")]
    pub is_view_blocked: bool,
    #[serde(deserialize_with = "lenient_i64")]
    pub aired_on_date: i64,
    pub status: Option<Named>,
    pub category: Option<Named>,
    #[serde(deserialize_with = "lenient_strings")]
    pub screenshot_images: Vec<String>,
    pub last_view_episode: Option<Episode>,
    #[serde(deserialize_with = "lenient_i64")]
    pub last_view_timestamp: i64,
    #[serde(deserialize_with = "lenient_vec")]
    pub related_releases: Vec<Release>,
    #[serde(deserialize_with = "lenient_vec")]
    pub recommended_releases: Vec<Release>,
}

impl Release {
    /// Основное название для списков: русское, иначе оригинальное.
    pub fn title(&self) -> &str {
        if !self.title_ru.is_empty() {
            &self.title_ru
        } else if !self.title_original.is_empty() {
            &self.title_original
        } else {
            &self.title_alt
        }
    }

    pub fn status_name(&self) -> String {
        self.status.as_ref().map(|s| s.name.clone()).unwrap_or_default()
    }

    pub fn category_name(&self) -> String {
        self.category.as_ref().map(|s| s.name.clone()).unwrap_or_default()
    }

    pub fn year_number(&self) -> i32 {
        self.year.trim().parse().unwrap_or(0)
    }

    /// «12 / 24 эп.»
    pub fn episodes_text(&self) -> String {
        match (self.episodes_released, self.episodes_total) {
            (r, t) if t > 0 && r > 0 => format!("{r} / {t} эп."),
            (_, t) if t > 0 => format!("{t} эп."),
            (r, _) if r > 0 => format!("{r} эп."),
            _ => String::new(),
        }
    }

    pub fn list_status(&self) -> ListStatus {
        ListStatus::from_id(self.profile_list_status)
    }
}

/// Озвучка / тип (`type` в API Anixart).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Dubber {
    #[serde(deserialize_with = "lenient_i64")]
    pub id: i64,
    #[serde(deserialize_with = "lenient_string")]
    pub name: String,
    #[serde(deserialize_with = "lenient_string")]
    pub icon: String,
    #[serde(deserialize_with = "lenient_bool")]
    pub is_sub: bool,
    #[serde(deserialize_with = "lenient_i32")]
    pub episodes_count: i32,
    #[serde(deserialize_with = "lenient_i32")]
    pub view_count: i32,
}

/// Источник воспроизведения (Kodik, Sibnet, Libria…).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Source {
    #[serde(deserialize_with = "lenient_i64")]
    pub id: i64,
    #[serde(deserialize_with = "lenient_string")]
    pub name: String,
    #[serde(deserialize_with = "lenient_i32")]
    pub episodes_count: i32,
    #[serde(deserialize_with = "lenient_bool")]
    pub is_download_disabled: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Episode {
    #[serde(deserialize_with = "lenient_i64")]
    pub id: i64,
    #[serde(deserialize_with = "lenient_i32")]
    pub position: i32,
    #[serde(deserialize_with = "lenient_string")]
    pub name: String,
    #[serde(deserialize_with = "lenient_string")]
    pub url: String,
    #[serde(deserialize_with = "lenient_bool")]
    pub iframe: bool,
    #[serde(deserialize_with = "lenient_bool")]
    pub is_filler: bool,
    #[serde(deserialize_with = "lenient_bool")]
    pub is_watched: bool,
    #[serde(deserialize_with = "lenient_i64")]
    pub playback_position: i64,
    #[serde(deserialize_with = "lenient_i64")]
    pub release_id: i64,
    #[serde(deserialize_with = "lenient_i64")]
    pub source_id: i64,
    #[serde(deserialize_with = "lenient_i64")]
    pub added_date: i64,
}

impl Episode {
    pub fn display_name(&self) -> String {
        if self.name.trim().is_empty() {
            format!("{} серия", self.position)
        } else {
            self.name.clone()
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    #[serde(deserialize_with = "lenient_i64")]
    pub id: i64,
    #[serde(deserialize_with = "lenient_string")]
    pub login: String,
    #[serde(deserialize_with = "lenient_string")]
    pub avatar: String,
    #[serde(deserialize_with = "lenient_string")]
    pub status: String,
    #[serde(deserialize_with = "lenient_i64")]
    pub register_date: i64,
    #[serde(deserialize_with = "lenient_i64")]
    pub last_activity_time: i64,
    #[serde(deserialize_with = "lenient_i32")]
    pub watching_count: i32,
    #[serde(deserialize_with = "lenient_i32")]
    pub plan_count: i32,
    #[serde(deserialize_with = "lenient_i32")]
    pub completed_count: i32,
    #[serde(deserialize_with = "lenient_i32")]
    pub hold_on_count: i32,
    #[serde(deserialize_with = "lenient_i32")]
    pub dropped_count: i32,
    #[serde(deserialize_with = "lenient_i32")]
    pub friend_count: i32,
    #[serde(deserialize_with = "lenient_i32")]
    pub comment_count: i32,
    #[serde(deserialize_with = "lenient_i32")]
    pub collection_count: i32,
    #[serde(deserialize_with = "lenient_i32")]
    pub watched_episode_count: i32,
    #[serde(deserialize_with = "lenient_i64")]
    pub watched_time: i64,
    #[serde(deserialize_with = "lenient_bool")]
    pub is_me: bool,
    #[serde(deserialize_with = "lenient_bool")]
    pub is_online: bool,
    #[serde(deserialize_with = "lenient_vec")]
    pub history: Vec<Release>,
    #[serde(deserialize_with = "lenient_vec")]
    pub votes: Vec<Release>,
    /// Отношения с текущим пользователем: `None` — никаких, `0` — заявку отправил я,
    /// `1` — заявку прислал этот человек, `2` — друзья.
    #[serde(deserialize_with = "opt_i32")]
    pub friend_status: Option<i32>,
    #[serde(deserialize_with = "lenient_i32")]
    pub favorite_count: i32,
    #[serde(deserialize_with = "lenient_i32")]
    pub video_count: i32,
    #[serde(deserialize_with = "lenient_string")]
    pub vk_page: String,
    #[serde(deserialize_with = "lenient_string")]
    pub tg_page: String,
    #[serde(deserialize_with = "lenient_string")]
    pub inst_page: String,
    #[serde(deserialize_with = "lenient_string")]
    pub tt_page: String,
    #[serde(deserialize_with = "lenient_string")]
    pub discord_page: String,
    #[serde(deserialize_with = "lenient_bool")]
    pub is_blocked: bool,
    #[serde(deserialize_with = "lenient_bool")]
    pub is_me_blocked: bool,
    #[serde(deserialize_with = "lenient_bool")]
    pub is_banned: bool,
    /// Несколько друзей для превью на странице профиля.
    #[serde(deserialize_with = "lenient_vec")]
    pub friends_preview: Vec<Profile>,
    /// Приватность: пользователь скрыл статистику / счётчики / соцсети. Без этих флагов
    /// скрытые значения выглядели как «0 серий, 0 комментариев».
    #[serde(deserialize_with = "lenient_bool")]
    pub is_private: bool,
    #[serde(deserialize_with = "lenient_bool")]
    pub is_stats_hidden: bool,
    #[serde(deserialize_with = "lenient_bool")]
    pub is_counts_hidden: bool,
    #[serde(deserialize_with = "lenient_bool")]
    pub is_social_hidden: bool,
    #[serde(deserialize_with = "lenient_bool")]
    pub is_friend_requests_disallowed: bool,
    #[serde(deserialize_with = "lenient_bool")]
    pub is_verified: bool,
    #[serde(deserialize_with = "lenient_i32")]
    pub subscription_count: i32,
}

/// Состояние дружбы (см. [`Profile::friend_status`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Friendship {
    None,
    /// Заявку отправил я — ждём ответа.
    RequestSent,
    /// Этот человек прислал заявку мне.
    RequestReceived,
    Friends,
}

impl Profile {
    /// Время просмотра в секундах. Anixart отдаёт `watched_time` в **минутах**
    /// (831 серия ≈ 20 101 мин), а не в секундах — раньше это давало «5 ч.» вместо «13 д.».
    pub fn watched_seconds(&self) -> i64 {
        self.watched_time.max(0).saturating_mul(60)
    }

    pub fn friendship(&self) -> Friendship {
        match self.friend_status {
            Some(0) => Friendship::RequestSent,
            Some(1) => Friendship::RequestReceived,
            Some(2) => Friendship::Friends,
            _ => Friendship::None,
        }
    }

    /// Ссылки на соцсети профиля (название, адрес).
    pub fn socials(&self) -> Vec<(&'static str, String)> {
        [("VK", &self.vk_page), ("Telegram", &self.tg_page), ("Instagram", &self.inst_page), ("TikTok", &self.tt_page), ("Discord", &self.discord_page)]
            .into_iter()
            .filter(|(_, v)| !v.trim().is_empty())
            .map(|(k, v)| (k, v.trim().to_string()))
            .collect()
    }
}

fn opt_i32<'de, D: Deserializer<'de>>(d: D) -> Result<Option<i32>, D::Error> {
    Ok(match de_value(d)? {
        Value::Number(n) => n.as_i64().map(|v| v as i32),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    })
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Comment {
    #[serde(deserialize_with = "lenient_i64")]
    pub id: i64,
    #[serde(deserialize_with = "lenient_string")]
    pub message: String,
    #[serde(deserialize_with = "lenient_i64")]
    pub timestamp: i64,
    #[serde(deserialize_with = "lenient_i64")]
    pub vote: i64,
    #[serde(deserialize_with = "lenient_i32")]
    pub reply_count: i32,
    #[serde(deserialize_with = "lenient_bool")]
    pub is_spoiler: bool,
    #[serde(deserialize_with = "lenient_bool")]
    pub is_deleted: bool,
    #[serde(deserialize_with = "lenient_bool")]
    pub is_edited: bool,
    /// Итоговый рейтинг комментария (лайки минус дизлайки). `vote` — мой голос: 0, 1 или 2.
    #[serde(deserialize_with = "lenient_i64")]
    pub vote_count: i64,
    #[serde(deserialize_with = "lenient_i64")]
    pub parent_comment_id: i64,
    pub profile: Option<Profile>,
    /// Куда оставлен комментарий (заполнено в списке комментариев профиля).
    #[serde(deserialize_with = "lenient_target")]
    pub release: Option<CommentTarget>,
    #[serde(deserialize_with = "lenient_target")]
    pub collection: Option<CommentTarget>,
    #[serde(deserialize_with = "lenient_target")]
    pub article: Option<CommentTarget>,
}

impl Comment {
    /// Мой голос и счётчик после нажатия «лайк» (1) / «дизлайк» (2); повторное нажатие снимает голос.
    pub fn toggled_vote(&self, pressed: i64) -> (i64, i64) {
        let weight = |v: i64| match v {
            1 => 1,
            2 => -1,
            _ => 0,
        };
        let next = if self.vote == pressed { 0 } else { pressed };
        (next, self.vote_count - weight(self.vote) + weight(next))
    }
}

/// Краткие сведения о релизе / коллекции / записи, к которым относится комментарий.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CommentTarget {
    #[serde(deserialize_with = "lenient_i64")]
    pub id: i64,
    #[serde(deserialize_with = "lenient_string")]
    pub title_ru: String,
    #[serde(deserialize_with = "lenient_string")]
    pub title: String,
    #[serde(deserialize_with = "lenient_string")]
    pub image: String,
}

fn lenient_target<'de, D: Deserializer<'de>>(d: D) -> Result<Option<CommentTarget>, D::Error> {
    let value = de_value(d)?;
    Ok(value.is_object().then(|| serde_json::from_value(value).ok()).flatten())
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Collection {
    #[serde(deserialize_with = "lenient_i64")]
    pub id: i64,
    #[serde(deserialize_with = "lenient_string")]
    pub title: String,
    #[serde(deserialize_with = "lenient_string")]
    pub description: String,
    #[serde(deserialize_with = "lenient_string")]
    pub image: String,
    #[serde(deserialize_with = "lenient_i32")]
    pub release_count: i32,
    #[serde(deserialize_with = "lenient_i32")]
    pub favorites_count: i32,
    #[serde(deserialize_with = "lenient_i32")]
    pub comment_count: i32,
    #[serde(deserialize_with = "lenient_bool")]
    pub is_private: bool,
    /// Автор. В списках сервер может прислать вместо объекта только числовую ссылку — тогда `None`.
    #[serde(deserialize_with = "lenient_profile")]
    pub creator: Option<Profile>,
    #[serde(deserialize_with = "lenient_i64")]
    pub creation_date: i64,
    #[serde(deserialize_with = "lenient_i64")]
    pub last_update_date: i64,
    #[serde(deserialize_with = "lenient_bool")]
    pub is_favorite: bool,
    #[serde(deserialize_with = "lenient_bool")]
    pub is_deleted: bool,
    /// Несколько первых обложек релизов (для превью в списке).
    #[serde(deserialize_with = "lenient_vec")]
    pub releases_preview: Vec<CollectionPreview>,
}

impl Collection {
    /// Обложка коллекции: своя, а если не загружена — постер первого релиза.
    pub fn cover(&self) -> String {
        if !self.image.trim().is_empty() {
            return self.image.clone();
        }
        self.releases_preview.iter().map(|r| r.image.clone()).find(|i| !i.trim().is_empty()).unwrap_or_default()
    }

    pub fn author_login(&self) -> String {
        self.creator.as_ref().map(|c| c.login.clone()).unwrap_or_default()
    }
}

/// Мини-описание релиза в коллекции: только id и постер.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CollectionPreview {
    #[serde(deserialize_with = "lenient_i64")]
    pub id: i64,
    #[serde(deserialize_with = "lenient_string")]
    pub image: String,
}

fn lenient_profile<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Profile>, D::Error> {
    let value = de_value(d)?;
    Ok(value.is_object().then(|| serde_json::from_value(value).ok()).flatten())
}

/// К чему относятся комментарии: у релизов и коллекций одинаковые методы API, различается префикс пути.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CommentScope {
    #[default]
    Release,
    Collection,
}

impl CommentScope {
    pub fn path(self) -> &'static str {
        match self {
            CommentScope::Release => "release",
            CommentScope::Collection => "collection",
        }
    }
}

/// Сортировка общего списка коллекций (параметр `sort` у `collection/all`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CollectionSort {
    /// Популярные за всё время.
    Popular,
    Year,
    Season,
    Week,
    /// Недавно добавленные.
    Recent,
    Random,
}

impl CollectionSort {
    pub const ALL: [CollectionSort; 6] = [
        CollectionSort::Popular,
        CollectionSort::Year,
        CollectionSort::Season,
        CollectionSort::Week,
        CollectionSort::Recent,
        CollectionSort::Random,
    ];

    pub fn id(self) -> i32 {
        match self {
            CollectionSort::Popular => 1,
            CollectionSort::Year => 2,
            CollectionSort::Season => 3,
            CollectionSort::Week => 4,
            CollectionSort::Recent => 5,
            CollectionSort::Random => 6,
        }
    }

    pub fn from_id(id: i32) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.id() == id)
    }

    pub fn label(self) -> &'static str {
        match self {
            CollectionSort::Popular => "Популярные",
            CollectionSort::Year => "За год",
            CollectionSort::Season => "За сезон",
            CollectionSort::Week => "За неделю",
            CollectionSort::Recent => "Новые",
            CollectionSort::Random => "Случайные",
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Video {
    #[serde(deserialize_with = "lenient_i64")]
    pub id: i64,
    #[serde(deserialize_with = "lenient_string")]
    pub title: String,
    #[serde(deserialize_with = "lenient_string")]
    pub image: String,
    #[serde(deserialize_with = "lenient_string")]
    pub url: String,
    #[serde(deserialize_with = "lenient_string")]
    pub player_url: String,
    pub category: Option<Named>,
    pub hosting: Option<Named>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct VideoBlock {
    pub category: Option<Named>,
    #[serde(deserialize_with = "lenient_vec")]
    pub videos: Vec<Video>,
}

/// Баннер «Интересное» (блок «Обзор» на главной).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Interesting {
    #[serde(deserialize_with = "lenient_i64")]
    pub id: i64,
    /// 1 — релиз, 2 — ссылка, 3 — коллекция.
    #[serde(rename = "type", deserialize_with = "lenient_i32")]
    pub kind: i32,
    #[serde(deserialize_with = "lenient_string")]
    pub title: String,
    #[serde(deserialize_with = "lenient_string")]
    pub description: String,
    #[serde(deserialize_with = "lenient_string")]
    pub image: String,
    #[serde(deserialize_with = "lenient_string")]
    pub action: String,
}

impl Interesting {
    /// Релиз, который открывает баннер (для ссылок и коллекций — `None`).
    pub fn release_id(&self) -> Option<i64> {
        if matches!(self.kind, 2 | 3) {
            return None;
        }
        self.action.trim().parse::<i64>().ok().filter(|id| *id > 0)
    }
}

/// Готовые выборки каталога: то, что на главной в блоках «Онгоинги», «Анонсы», «Вышедшее» и т. д.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Catalog {
    Ongoing,
    Announced,
    Finished,
    Popular,
    Movies,
    Ova,
}

impl Catalog {
    pub const ALL: [Catalog; 6] =
        [Catalog::Ongoing, Catalog::Announced, Catalog::Finished, Catalog::Popular, Catalog::Movies, Catalog::Ova];

    pub fn label(self) -> &'static str {
        match self {
            Catalog::Ongoing => "Онгоинги",
            Catalog::Announced => "Анонсы",
            Catalog::Finished => "Вышедшее",
            Catalog::Popular => "Популярное",
            Catalog::Movies => "Фильмы",
            Catalog::Ova => "OVA",
        }
    }

    /// Тело запроса `/filter/{page}` (поля как в приложении Anixart).
    pub fn filter(self) -> Value {
        // sort: 0 — по обновлению, 1 — по оценке, 2 — по году, 3 — по популярности
        let (status, category, sort, episodes) = match self {
            Catalog::Ongoing => (Some(2), None, 3, Some((1, 48))),
            Catalog::Announced => (Some(3), None, 3, None),
            Catalog::Finished => (Some(1), None, 0, None),
            Catalog::Popular => (None, None, 3, None),
            Catalog::Movies => (None, Some(2), 3, None),
            Catalog::Ova => (None, Some(3), 3, None),
        };
        serde_json::json!({
            "country": null,
            "season": null,
            "sort": sort,
            "source": null,
            "studio": null,
            "age_ratings": [],
            "category_id": category,
            "end_year": null,
            "episode_duration_from": null,
            "episode_duration_to": null,
            "episodes_from": episodes.map(|e| e.0),
            "episodes_to": episodes.map(|e| e.1),
            "genres": [],
            "is_genres_exclude_mode_enabled": false,
            "profile_list_exclusions": [],
            "start_year": null,
            "status_id": status,
            "types": [],
        })
    }
}

/// Дни недели в расписании.
#[derive(Clone, Debug, Default)]
pub struct Schedule {
    pub days: Vec<(&'static str, Vec<Release>)>,
}

/// Страница списка.
#[derive(Clone, Debug)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub page: i32,
    pub total_pages: i32,
    pub total_count: i64,
}

impl<T> Default for Page<T> {
    fn default() -> Self {
        Self { items: Vec::new(), page: 0, total_pages: 0, total_count: 0 }
    }
}

impl<T> Page<T> {
    pub fn has_next(&self) -> bool {
        self.page + 1 < self.total_pages
    }
}

/// Статусы списков (совпадают со значениями в оригинале и сопоставлением Shikimori).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ListStatus {
    None,
    Watching,
    Planned,
    Completed,
    OnHold,
    Dropped,
}

impl ListStatus {
    pub const LISTS: [ListStatus; 5] = [
        ListStatus::Watching,
        ListStatus::Planned,
        ListStatus::Completed,
        ListStatus::OnHold,
        ListStatus::Dropped,
    ];

    pub fn id(self) -> i32 {
        match self {
            ListStatus::None => 0,
            ListStatus::Watching => 1,
            ListStatus::Planned => 2,
            ListStatus::Completed => 3,
            ListStatus::OnHold => 4,
            ListStatus::Dropped => 5,
        }
    }

    pub fn from_id(id: i32) -> Self {
        match id {
            1 => ListStatus::Watching,
            2 => ListStatus::Planned,
            3 => ListStatus::Completed,
            4 => ListStatus::OnHold,
            5 => ListStatus::Dropped,
            _ => ListStatus::None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ListStatus::None => "Не в списке",
            ListStatus::Watching => "Смотрю",
            ListStatus::Planned => "В планах",
            ListStatus::Completed => "Просмотрено",
            ListStatus::OnHold => "Отложено",
            ListStatus::Dropped => "Брошено",
        }
    }

    /// Статус Shikimori.
    pub fn shikimori(self) -> Option<&'static str> {
        match self {
            ListStatus::None => None,
            ListStatus::Watching => Some("watching"),
            ListStatus::Planned => Some("planned"),
            ListStatus::Completed => Some("completed"),
            ListStatus::OnHold => Some("on_hold"),
            ListStatus::Dropped => Some("dropped"),
        }
    }

    pub fn from_shikimori(s: &str) -> Self {
        match s {
            "planned" => ListStatus::Planned,
            "watching" | "rewatching" => ListStatus::Watching,
            "completed" => ListStatus::Completed,
            "on_hold" => ListStatus::OnHold,
            "dropped" => ListStatus::Dropped,
            _ => ListStatus::None,
        }
    }
}

/// Результат авторизации.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Session {
    pub token: String,
    pub profile_id: i64,
    pub login: String,
    pub avatar: String,
}

/// Канал ленты Anixart (сообщество или личный блог).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Channel {
    #[serde(deserialize_with = "lenient_i64")]
    pub id: i64,
    #[serde(deserialize_with = "lenient_string")]
    pub title: String,
    #[serde(deserialize_with = "lenient_string")]
    pub description: String,
    #[serde(deserialize_with = "lenient_string")]
    pub avatar: String,
    #[serde(deserialize_with = "lenient_string")]
    pub cover: String,
    #[serde(deserialize_with = "lenient_i32")]
    pub subscriber_count: i32,
    #[serde(deserialize_with = "lenient_i32")]
    pub article_count: i32,
    #[serde(deserialize_with = "lenient_i64")]
    pub blog_profile_id: i64,
    #[serde(deserialize_with = "lenient_bool")]
    pub is_subscribed: bool,
    #[serde(deserialize_with = "lenient_bool")]
    pub is_verified: bool,
    #[serde(deserialize_with = "lenient_bool")]
    pub is_blog: bool,
}

/// Блок содержимого статьи (формат Editor.js, который использует Anixart).
#[derive(Clone, Debug, PartialEq)]
pub enum ArticleBlock {
    Paragraph(String),
    Header { text: String, level: u8 },
    Quote { text: String, caption: String },
    List { ordered: bool, items: Vec<String> },
    /// Картинки статьи (адреса).
    Media(Vec<String>),
    Embed { url: String, title: String },
    Delimiter,
}

/// Статья ленты.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Article {
    #[serde(deserialize_with = "lenient_i64")]
    pub id: i64,
    pub author: Option<Profile>,
    pub channel: Option<Channel>,
    #[serde(deserialize_with = "lenient_i32")]
    pub comment_count: i32,
    #[serde(deserialize_with = "lenient_i32")]
    pub repost_count: i32,
    #[serde(deserialize_with = "lenient_i64")]
    pub creation_date: i64,
    /// Мой голос: `0` — нет, `1` — «за», `2` — «против».
    #[serde(deserialize_with = "lenient_i32")]
    pub vote: i32,
    #[serde(deserialize_with = "lenient_i32")]
    pub vote_count: i32,
    #[serde(deserialize_with = "lenient_bool")]
    pub is_pinned: bool,
    #[serde(deserialize_with = "lenient_bool")]
    pub is_deleted: bool,
    #[serde(rename = "payload", deserialize_with = "blocks_from_payload", skip_serializing)]
    pub blocks: Vec<ArticleBlock>,
}

impl Article {
    /// Короткий текст для карточки ленты: первые абзацы и заголовок.
    pub fn preview(&self, max_chars: usize) -> String {
        let mut out = String::new();
        for b in &self.blocks {
            let piece = match b {
                ArticleBlock::Paragraph(t) | ArticleBlock::Quote { text: t, .. } => t.clone(),
                ArticleBlock::Header { text, .. } => text.clone(),
                ArticleBlock::List { items, .. } => items.join("; "),
                _ => continue,
            };
            if piece.trim().is_empty() {
                continue;
            }
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(piece.trim());
            if out.chars().count() >= max_chars {
                break;
            }
        }
        if out.chars().count() > max_chars {
            let cut: String = out.chars().take(max_chars).collect();
            return format!("{}…", cut.trim_end());
        }
        out
    }

    /// Первая картинка статьи (для превью в ленте).
    pub fn first_image(&self) -> Option<&str> {
        self.blocks.iter().find_map(|b| match b {
            ArticleBlock::Media(urls) => urls.first().map(String::as_str),
            _ => None,
        })
    }

    pub fn images(&self) -> Vec<String> {
        self.blocks
            .iter()
            .filter_map(|b| if let ArticleBlock::Media(u) = b { Some(u.clone()) } else { None })
            .flatten()
            .collect()
    }
}

/// Убирает HTML-теги из текста блока (Anixart хранит там `<b>`, `<a>`, `<br>`).
pub fn strip_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut tag = String::new();
    let mut in_tag = false;
    for c in text.chars() {
        match c {
            '<' => {
                in_tag = true;
                tag.clear();
            }
            '>' if in_tag => {
                in_tag = false;
                if tag.trim_start_matches('/').to_ascii_lowercase().starts_with("br") {
                    out.push('\n');
                }
            }
            _ if in_tag => tag.push(c),
            _ => out.push(c),
        }
    }
    out.replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
        .trim()
        .to_string()
}

fn blocks_from_payload<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<ArticleBlock>, D::Error> {
    let value = de_value(d)?;
    let Some(blocks) = value.get("blocks").and_then(Value::as_array) else { return Ok(Vec::new()) };
    let text = |v: &Value, k: &str| strip_html(v.get(k).and_then(Value::as_str).unwrap_or_default());
    let mut out = Vec::new();
    for block in blocks {
        let data = block.get("data").cloned().unwrap_or(Value::Null);
        match block.get("type").and_then(Value::as_str).unwrap_or_default() {
            "paragraph" => out.push(ArticleBlock::Paragraph(text(&data, "text"))),
            "header" => out.push(ArticleBlock::Header {
                text: text(&data, "text"),
                level: data.get("level").and_then(Value::as_u64).unwrap_or(2).clamp(1, 6) as u8,
            }),
            "quote" => out.push(ArticleBlock::Quote { text: text(&data, "text"), caption: text(&data, "caption") }),
            "delimiter" => out.push(ArticleBlock::Delimiter),
            "list" => {
                let items = data
                    .get("items")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(Value::as_str).map(strip_html).collect())
                    .unwrap_or_default();
                let ordered = data.get("style").and_then(Value::as_str) == Some("ordered");
                out.push(ArticleBlock::List { ordered, items });
            }
            "media" => {
                let urls: Vec<String> = data
                    .get("items")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(|m| m.get("url").and_then(Value::as_str).or_else(|| m.as_str()))
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default();
                if !urls.is_empty() {
                    out.push(ArticleBlock::Media(urls));
                }
            }
            "embed" => {
                let url = data
                    .get("url")
                    .and_then(Value::as_str)
                    .or_else(|| data.get("embed").and_then(Value::as_str))
                    .unwrap_or_default()
                    .to_string();
                if !url.is_empty() {
                    out.push(ArticleBlock::Embed { url, title: text(&data, "title") });
                }
            }
            _ => {}
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lenient_release_parsing() {
        let r: Release = serde_json::from_value(serde_json::json!({
            "id": "42", "title_ru": "Тест", "year": 2023, "episodes_total": null,
            "grade": "4.5", "is_favorite": 1, "screenshot_images": ["a", "b"],
            "status": {"id": 1, "name": "Вышел"}
        }))
        .unwrap();
        assert_eq!(r.id, 42);
        assert_eq!(r.year, "2023");
        assert_eq!(r.episodes_total, 0);
        assert!(r.is_favorite);
        assert_eq!(r.grade, 4.5);
        assert_eq!(r.status_name(), "Вышел");
        assert_eq!(r.screenshot_images.len(), 2);
    }

    #[test]
    fn collection_is_parsed_leniently() {
        let c: Collection = serde_json::from_value(serde_json::json!({
            "id": "7", "title": "Лучшее", "description": null, "image": "",
            "creator": {"id": 3, "login": "neko"}, "release_count": "12", "is_private": 0,
            "releases_preview": [{"id": 1, "image": "https://x/a.jpg"}, {"id": "x"}],
            "creation_date": 1700000000
        }))
        .unwrap();
        assert_eq!((c.id, c.release_count, c.is_private), (7, 12, false));
        assert_eq!(c.author_login(), "neko");
        assert_eq!(c.cover(), "https://x/a.jpg");
        // Числовая ссылка вместо автора не должна ломать разбор.
        let c: Collection = serde_json::from_value(serde_json::json!({"id": 1, "creator": 5})).unwrap();
        assert!(c.creator.is_none());
        assert_eq!(CollectionSort::from_id(CollectionSort::Week.id()), Some(CollectionSort::Week));
    }

    #[test]
    fn statuses_map_both_ways() {
        for s in ListStatus::LISTS {
            assert_eq!(ListStatus::from_shikimori(s.shikimori().unwrap()), s);
            assert_eq!(ListStatus::from_id(s.id()), s);
        }
        assert_eq!(ListStatus::from_shikimori("rewatching"), ListStatus::Watching);
    }

    #[test]
    fn article_payload_is_parsed_into_blocks() {
        let a: Article = serde_json::from_value(serde_json::json!({
            "id": 5, "comment_count": "3", "vote_count": 10, "creation_date": 1700000000,
            "author": {"id": 9, "login": "neko"},
            "channel": {"id": 2, "title": "Новости", "is_subscribed": 1},
            "payload": {"blocks": [
                {"type": "header", "data": {"text": "Заголовок", "level": 3}},
                {"type": "paragraph", "data": {"text": "Привет, <b>мир</b>&nbsp;&amp;<br>ещё"}},
                {"type": "media", "data": {"items": [{"url": "https://x/a.jpg"}, {"url": "https://x/b.jpg"}]}},
                {"type": "list", "data": {"style": "ordered", "items": ["раз", "<i>два</i>"]}},
                {"type": "weird", "data": {}}
            ]}
        }))
        .unwrap();
        assert_eq!(a.id, 5);
        assert_eq!(a.comment_count, 3);
        assert_eq!(a.blocks.len(), 4);
        assert_eq!(a.blocks[1], ArticleBlock::Paragraph("Привет, мир &\nещё".into()));
        assert_eq!(a.first_image(), Some("https://x/a.jpg"));
        assert_eq!(a.images().len(), 2);
        assert!(a.preview(200).starts_with("Заголовок"));
        assert!(a.channel.unwrap().is_subscribed);
    }

    #[test]
    fn profile_friendship_states() {
        let p = |v: serde_json::Value| serde_json::from_value::<Profile>(v).unwrap().friendship();
        assert_eq!(p(serde_json::json!({"id": 1})), Friendship::None);
        assert_eq!(p(serde_json::json!({"friend_status": null})), Friendship::None);
        assert_eq!(p(serde_json::json!({"friend_status": 0})), Friendship::RequestSent);
        assert_eq!(p(serde_json::json!({"friend_status": 1})), Friendship::RequestReceived);
        assert_eq!(p(serde_json::json!({"friend_status": "2"})), Friendship::Friends);
    }
    #[test]
    fn profile_watch_time_is_minutes() {
        // Реальный ответ API: 831 серия, watched_time = 20101 (минуты, ≈ 24 мин. на серию).
        let p: Profile = serde_json::from_value(serde_json::json!({
            "id": 250000, "login": "x", "watched_episode_count": 831, "watched_time": 20101,
            "is_stats_hidden": true, "is_counts_hidden": "0", "subscription_count": 2
        }))
        .unwrap();
        assert_eq!(p.watched_seconds(), 20101 * 60);
        assert!(p.is_stats_hidden && !p.is_counts_hidden);
        assert_eq!(p.subscription_count, 2);
        assert_eq!(Profile::default().watched_seconds(), 0);
    }
}
