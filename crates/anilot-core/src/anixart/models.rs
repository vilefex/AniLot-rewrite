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
    #[serde(deserialize_with = "lenient_i32")]
    pub my_vote: i32,
    #[serde(deserialize_with = "lenient_i32")]
    pub comment_count: i32,
    #[serde(deserialize_with = "lenient_i32")]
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
    pub profile: Option<Profile>,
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
    fn statuses_map_both_ways() {
        for s in ListStatus::LISTS {
            assert_eq!(ListStatus::from_shikimori(s.shikimori().unwrap()), s);
            assert_eq!(ListStatus::from_id(s.id()), s);
        }
        assert_eq!(ListStatus::from_shikimori("rewatching"), ListStatus::Watching);
    }
}
