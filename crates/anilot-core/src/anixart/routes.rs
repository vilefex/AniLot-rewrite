//! Таблица маршрутов API Anixart: **285** пар «метод + шаблон пути».
//!
//! Таблица — единственный источник правды о том, какие запросы умеет отправлять клиент. `{}` в шаблоне — один
//! сегмент пути, подставляемый вызывающим ([`Route::path`]). Токен профиля клиент добавляет параметром `token`
//! (как для остальных запросов), тело POST — JSON.
//!
//! Любой маршрут вызывается через [`crate::anixart::AnixartClient::call`]; типизированные методы клиента строятся на
//! тех же путях. Согласованность проверяют тесты `tests/routes_parity.rs`: таблица совпадает со списком
//! `tests/routes_parity.txt`, каждый маршрут уходит на локальный сервер ровно с тем методом и путём, а все пути в
//! `client.rs` присутствуют в таблице.
//!
//! Файл создан скриптом по списку `tests/routes_parity.txt`; правьте список и пересоздавайте таблицу, а не наоборот.

use std::fmt::Display;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Method {
    Get,
    Post,
}

impl Method {
    pub fn as_str(self) -> &'static str {
        match self {
            Method::Get => "GET",
            Method::Post => "POST",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Route {
    pub method: Method,
    /// Путь без ведущего `/`, сегменты-параметры — `{}`.
    pub template: &'static str,
}

impl Route {
    /// Сколько параметров подставляется в шаблон.
    pub fn arity(&self) -> usize {
        self.template.matches("{}").count()
    }

    /// Путь с подставленными параметрами и ведущим `/`. Число параметров должно совпадать с [`Route::arity`].
    /// Значения кодируются как сегмент пути (`/`, `?`, `#`, `%` и пробелы экранируются).
    pub fn path(&self, args: &[&dyn Display]) -> Result<String, String> {
        if args.len() != self.arity() {
            return Err(format!("{} {}: нужно параметров {}, передано {}", self.method.as_str(), self.template, self.arity(), args.len()));
        }
        let mut out = String::with_capacity(self.template.len() + 8);
        out.push('/');
        let mut it = args.iter();
        for (i, part) in self.template.split("{}").enumerate() {
            if i > 0 {
                out.push_str(&segment(&it.next().expect("arity проверена").to_string()));
            }
            out.push_str(part);
        }
        Ok(out)
    }
}

fn segment(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

/// Маршрут по методу и шаблону.
pub fn find(method: Method, template: &str) -> Option<&'static Route> {
    ROUTES.iter().find(|r| r.method == method && r.template == template)
}

pub const COUNT: usize = 285;

pub const POST_ARTICLE_COMMENT_ADD_X: Route = Route { method: Method::Post, template: "article/comment/add/{}" };
pub const GET_ARTICLE_COMMENT_ALL_PROFILE_X_X: Route = Route { method: Method::Get, template: "article/comment/all/profile/{}/{}" };
pub const GET_ARTICLE_COMMENT_ALL_X_POPULAR: Route = Route { method: Method::Get, template: "article/comment/all/{}/popular" };
pub const GET_ARTICLE_COMMENT_ALL_X_X: Route = Route { method: Method::Get, template: "article/comment/all/{}/{}" };
pub const GET_ARTICLE_COMMENT_DELETE_X: Route = Route { method: Method::Get, template: "article/comment/delete/{}" };
pub const POST_ARTICLE_COMMENT_EDIT_X: Route = Route { method: Method::Post, template: "article/comment/edit/{}" };
pub const POST_ARTICLE_COMMENT_PROCESS_X: Route = Route { method: Method::Post, template: "article/comment/process/{}" };
pub const POST_ARTICLE_COMMENT_REPLIES_X_X: Route = Route { method: Method::Post, template: "article/comment/replies/{}/{}" };
pub const GET_ARTICLE_COMMENT_VOTE_X_X: Route = Route { method: Method::Get, template: "article/comment/vote/{}/{}" };
pub const POST_ARTICLE_COMMENT_VOTES_X_X: Route = Route { method: Method::Post, template: "article/comment/votes/{}/{}" };
pub const GET_ARTICLE_COMMENT_X: Route = Route { method: Method::Get, template: "article/comment/{}" };
pub const POST_ARTICLE_CREATE_X: Route = Route { method: Method::Post, template: "article/create/{}" };
pub const POST_ARTICLE_DELETE_X: Route = Route { method: Method::Post, template: "article/delete/{}" };
pub const GET_ARTICLE_EDIT_PINNED_X: Route = Route { method: Method::Get, template: "article/edit/pinned/{}" };
pub const POST_ARTICLE_EDIT_X: Route = Route { method: Method::Post, template: "article/edit/{}" };
pub const POST_ARTICLE_EVENT: Route = Route { method: Method::Post, template: "article/event" };
pub const GET_ARTICLE_MUTE_X: Route = Route { method: Method::Get, template: "article/mute/{}" };
pub const GET_ARTICLE_REPOSTS_X_X: Route = Route { method: Method::Get, template: "article/reposts/{}/{}" };
pub const POST_ARTICLE_SUGGESTION_ALL_X: Route = Route { method: Method::Post, template: "article/suggestion/all/{}" };
pub const POST_ARTICLE_SUGGESTION_CREATE_X: Route = Route { method: Method::Post, template: "article/suggestion/create/{}" };
pub const POST_ARTICLE_SUGGESTION_DELETE_X: Route = Route { method: Method::Post, template: "article/suggestion/delete/{}" };
pub const POST_ARTICLE_SUGGESTION_EDIT_X: Route = Route { method: Method::Post, template: "article/suggestion/edit/{}" };
pub const POST_ARTICLE_SUGGESTION_PUBLISH_X: Route = Route { method: Method::Post, template: "article/suggestion/publish/{}" };
pub const GET_ARTICLE_UNMUTE_X: Route = Route { method: Method::Get, template: "article/unmute/{}" };
pub const GET_ARTICLE_VOTE_X_X: Route = Route { method: Method::Get, template: "article/vote/{}/{}" };
pub const POST_ARTICLE_VOTES_X_X: Route = Route { method: Method::Post, template: "article/votes/{}/{}" };
pub const GET_ARTICLE_X: Route = Route { method: Method::Get, template: "article/{}" };
pub const POST_AUTH_CHECKLOGIN: Route = Route { method: Method::Post, template: "auth/checkLogin" };
pub const POST_AUTH_FIREBASE: Route = Route { method: Method::Post, template: "auth/firebase" };
pub const POST_AUTH_GOOGLE: Route = Route { method: Method::Post, template: "auth/google" };
pub const POST_AUTH_QR_CREATE: Route = Route { method: Method::Post, template: "auth/qr/create" };
pub const POST_AUTH_QR_STATUS: Route = Route { method: Method::Post, template: "auth/qr/status" };
pub const POST_AUTH_RESEND: Route = Route { method: Method::Post, template: "auth/resend" };
pub const POST_AUTH_RESTORE: Route = Route { method: Method::Post, template: "auth/restore" };
pub const POST_AUTH_RESTORE_RESEND: Route = Route { method: Method::Post, template: "auth/restore/resend" };
pub const POST_AUTH_RESTORE_VERIFY: Route = Route { method: Method::Post, template: "auth/restore/verify" };
pub const POST_AUTH_SIGNIN: Route = Route { method: Method::Post, template: "auth/signIn" };
pub const POST_AUTH_SIGNUP: Route = Route { method: Method::Post, template: "auth/signUp" };
pub const POST_AUTH_TELEGRAM: Route = Route { method: Method::Post, template: "auth/telegram" };
pub const POST_AUTH_VERIFY: Route = Route { method: Method::Post, template: "auth/verify" };
pub const POST_AUTH_VK: Route = Route { method: Method::Post, template: "auth/vk" };
pub const POST_AUTH_YANDEX: Route = Route { method: Method::Post, template: "auth/yandex" };
pub const POST_CHANNEL_ALL_X: Route = Route { method: Method::Post, template: "channel/all/{}" };
pub const POST_CHANNEL_AVATAR_UPLOAD_X: Route = Route { method: Method::Post, template: "channel/avatar/upload/{}" };
pub const POST_CHANNEL_BLOG_CREATE: Route = Route { method: Method::Post, template: "channel/blog/create" };
pub const GET_CHANNEL_BLOG_X: Route = Route { method: Method::Get, template: "channel/blog/{}" };
pub const POST_CHANNEL_COVER_DELETE_X: Route = Route { method: Method::Post, template: "channel/cover/delete/{}" };
pub const POST_CHANNEL_COVER_UPLOAD_X: Route = Route { method: Method::Post, template: "channel/cover/upload/{}" };
pub const POST_CHANNEL_CREATE: Route = Route { method: Method::Post, template: "channel/create" };
pub const POST_CHANNEL_EDIT_X: Route = Route { method: Method::Post, template: "channel/edit/{}" };
pub const GET_CHANNEL_EDITOR_AVAILABLE_ALL: Route = Route { method: Method::Get, template: "channel/editor/available/all" };
pub const GET_CHANNEL_MUTE_ALL_X: Route = Route { method: Method::Get, template: "channel/mute/all/{}" };
pub const POST_CHANNEL_MUTE_X: Route = Route { method: Method::Post, template: "channel/mute/{}" };
pub const GET_CHANNEL_RECOMMENDATIONS_X: Route = Route { method: Method::Get, template: "channel/recommendations/{}" };
pub const POST_CHANNEL_SUBSCRIBE_X: Route = Route { method: Method::Post, template: "channel/subscribe/{}" };
pub const GET_CHANNEL_SUBSCRIPTION_ALL_X: Route = Route { method: Method::Get, template: "channel/subscription/all/{}" };
pub const GET_CHANNEL_SUBSCRIPTION_COUNT: Route = Route { method: Method::Get, template: "channel/subscription/count" };
pub const POST_CHANNEL_UNMUTE_X: Route = Route { method: Method::Post, template: "channel/unmute/{}" };
pub const POST_CHANNEL_UNSUBSCRIBE_X: Route = Route { method: Method::Post, template: "channel/unsubscribe/{}" };
pub const GET_CHANNEL_X: Route = Route { method: Method::Get, template: "channel/{}" };
pub const POST_CHANNEL_X_ARTICLE_ALL_X: Route = Route { method: Method::Post, template: "channel/{}/article/all/{}" };
pub const GET_CHANNEL_X_BLOCK_ALL_X: Route = Route { method: Method::Get, template: "channel/{}/block/all/{}" };
pub const POST_CHANNEL_X_BLOCK_MANAGE: Route = Route { method: Method::Post, template: "channel/{}/block/manage" };
pub const GET_CHANNEL_X_BLOCK_X: Route = Route { method: Method::Get, template: "channel/{}/block/{}" };
pub const GET_CHANNEL_X_EDITOR_AVAILABLE: Route = Route { method: Method::Get, template: "channel/{}/editor/available" };
pub const POST_CHANNEL_X_PERMISSION_ALL_X: Route = Route { method: Method::Post, template: "channel/{}/permission/all/{}" };
pub const POST_CHANNEL_X_PERMISSION_MANAGE: Route = Route { method: Method::Post, template: "channel/{}/permission/manage" };
pub const GET_COLLECTION_ALL_PROFILE_X_X: Route = Route { method: Method::Get, template: "collection/all/profile/{}/{}" };
pub const GET_COLLECTION_ALL_RELEASE_X_X: Route = Route { method: Method::Get, template: "collection/all/release/{}/{}" };
pub const GET_COLLECTION_ALL_X: Route = Route { method: Method::Get, template: "collection/all/{}" };
pub const POST_COLLECTION_COMMENT_ADD_X: Route = Route { method: Method::Post, template: "collection/comment/add/{}" };
pub const GET_COLLECTION_COMMENT_ALL_PROFILE_X_X: Route = Route { method: Method::Get, template: "collection/comment/all/profile/{}/{}" };
pub const GET_COLLECTION_COMMENT_ALL_X_X: Route = Route { method: Method::Get, template: "collection/comment/all/{}/{}" };
pub const GET_COLLECTION_COMMENT_DELETE_X: Route = Route { method: Method::Get, template: "collection/comment/delete/{}" };
pub const POST_COLLECTION_COMMENT_EDIT_X: Route = Route { method: Method::Post, template: "collection/comment/edit/{}" };
pub const POST_COLLECTION_COMMENT_PROCESS_X: Route = Route { method: Method::Post, template: "collection/comment/process/{}" };
pub const POST_COLLECTION_COMMENT_REPLIES_X_X: Route = Route { method: Method::Post, template: "collection/comment/replies/{}/{}" };
pub const GET_COLLECTION_COMMENT_VOTE_X_X: Route = Route { method: Method::Get, template: "collection/comment/vote/{}/{}" };
pub const GET_COLLECTION_COMMENT_VOTES_X_X: Route = Route { method: Method::Get, template: "collection/comment/votes/{}/{}" };
pub const GET_COLLECTION_COMMENT_X: Route = Route { method: Method::Get, template: "collection/comment/{}" };
pub const GET_COLLECTION_X: Route = Route { method: Method::Get, template: "collection/{}" };
pub const GET_COLLECTION_X_RELEASES_X: Route = Route { method: Method::Get, template: "collection/{}/releases/{}" };
pub const GET_COLLECTIONFAVORITE_ADD_X: Route = Route { method: Method::Get, template: "collectionFavorite/add/{}" };
pub const GET_COLLECTIONFAVORITE_ALL_X: Route = Route { method: Method::Get, template: "collectionFavorite/all/{}" };
pub const GET_COLLECTIONFAVORITE_DELETE_X: Route = Route { method: Method::Get, template: "collectionFavorite/delete/{}" };
pub const POST_COLLECTIONMY_CREATE: Route = Route { method: Method::Post, template: "collectionMy/create" };
pub const GET_COLLECTIONMY_DELETE_X: Route = Route { method: Method::Get, template: "collectionMy/delete/{}" };
pub const POST_COLLECTIONMY_EDIT_X: Route = Route { method: Method::Post, template: "collectionMy/edit/{}" };
pub const POST_COLLECTIONMY_EDITIMAGE_X: Route = Route { method: Method::Post, template: "collectionMy/editImage/{}" };
pub const GET_COLLECTIONMY_RELEASE_ADD_X: Route = Route { method: Method::Get, template: "collectionMy/release/add/{}" };
pub const GET_COLLECTIONMY_X_RELEASES: Route = Route { method: Method::Get, template: "collectionMy/{}/releases" };
pub const GET_CONFIG_ANIXPLAYER: Route = Route { method: Method::Get, template: "config/anixplayer" };
pub const GET_CONFIG_TOGGLES: Route = Route { method: Method::Get, template: "config/toggles" };
pub const GET_CONFIG_URLS: Route = Route { method: Method::Get, template: "config/urls" };
pub const GET_DISCOVER_HUB: Route = Route { method: Method::Get, template: "discover/hub" };
pub const POST_DISCOVER_RECOMMENDATIONS_X: Route = Route { method: Method::Post, template: "discover/recommendations/{}" };
pub const POST_DISCOVER_WATCHING_X: Route = Route { method: Method::Post, template: "discover/watching/{}" };
pub const GET_EPISODE_TARGET_X_X_X: Route = Route { method: Method::Get, template: "episode/target/{}/{}/{}" };
pub const POST_EPISODE_UNWATCH_X_X: Route = Route { method: Method::Post, template: "episode/unwatch/{}/{}" };
pub const POST_EPISODE_UNWATCH_X_X_X: Route = Route { method: Method::Post, template: "episode/unwatch/{}/{}/{}" };
pub const GET_EPISODE_UPDATES_X_X: Route = Route { method: Method::Get, template: "episode/updates/{}/{}" };
pub const POST_EPISODE_WATCH_X_X: Route = Route { method: Method::Post, template: "episode/watch/{}/{}" };
pub const POST_EPISODE_WATCH_X_X_X: Route = Route { method: Method::Post, template: "episode/watch/{}/{}/{}" };
pub const GET_EPISODE_X: Route = Route { method: Method::Get, template: "episode/{}" };
pub const GET_EPISODE_X_X: Route = Route { method: Method::Get, template: "episode/{}/{}" };
pub const GET_EPISODE_X_X_X: Route = Route { method: Method::Get, template: "episode/{}/{}/{}" };
pub const POST_EXPORT_BOOKMARKS: Route = Route { method: Method::Post, template: "export/bookmarks" };
pub const GET_FAVORITE_ADD_X: Route = Route { method: Method::Get, template: "favorite/add/{}" };
pub const GET_FAVORITE_ALL_X: Route = Route { method: Method::Get, template: "favorite/all/{}" };
pub const GET_FAVORITE_DELETE_X: Route = Route { method: Method::Get, template: "favorite/delete/{}" };
pub const GET_FEED_ALL_X: Route = Route { method: Method::Get, template: "feed/all/{}" };
pub const GET_FEED_LATEST: Route = Route { method: Method::Get, template: "feed/latest" };
pub const GET_FEED_LATEST_ALL_X: Route = Route { method: Method::Get, template: "feed/latest/all/{}" };
pub const POST_FILTER_X: Route = Route { method: Method::Post, template: "filter/{}" };
pub const GET_HISTORY_ADD_X_X_X: Route = Route { method: Method::Get, template: "history/add/{}/{}/{}" };
pub const GET_HISTORY_DELETE_X: Route = Route { method: Method::Get, template: "history/delete/{}" };
pub const GET_HISTORY_X: Route = Route { method: Method::Get, template: "history/{}" };
pub const POST_IMPORT_BOOKMARKS: Route = Route { method: Method::Post, template: "import/bookmarks" };
pub const POST_IMPORT_STATUS: Route = Route { method: Method::Post, template: "import/status" };
pub const GET_NOTIFICATION_ALL_X: Route = Route { method: Method::Get, template: "notification/all/{}" };
pub const GET_NOTIFICATION_ARTICLECOMMENT_DELETE_X: Route = Route { method: Method::Get, template: "notification/articleComment/delete/{}" };
pub const GET_NOTIFICATION_ARTICLE_COMMENTS_X: Route = Route { method: Method::Get, template: "notification/article/comments/{}" };
pub const GET_NOTIFICATION_ARTICLES_X: Route = Route { method: Method::Get, template: "notification/articles/{}" };
pub const GET_NOTIFICATION_COLLECTIONCOMMENT_DELETE_X: Route = Route { method: Method::Get, template: "notification/collectionComment/delete/{}" };
pub const GET_NOTIFICATION_COLLECTIONCOMMENTS_X: Route = Route { method: Method::Get, template: "notification/collectionComments/{}" };
pub const GET_NOTIFICATION_COUNT: Route = Route { method: Method::Get, template: "notification/count" };
pub const GET_NOTIFICATION_DELETE_ALL: Route = Route { method: Method::Get, template: "notification/delete/all" };
pub const GET_NOTIFICATION_EPISODE_DELETE_X: Route = Route { method: Method::Get, template: "notification/episode/delete/{}" };
pub const GET_NOTIFICATION_EPISODES_X: Route = Route { method: Method::Get, template: "notification/episodes/{}" };
pub const GET_NOTIFICATION_FRIEND_DELETE_X: Route = Route { method: Method::Get, template: "notification/friend/delete/{}" };
pub const GET_NOTIFICATION_FRIENDS_X: Route = Route { method: Method::Get, template: "notification/friends/{}" };
pub const GET_NOTIFICATION_MY_ARTICLE_COMMENT_DELETE_X: Route = Route { method: Method::Get, template: "notification/my/article/comment/delete/{}" };
pub const GET_NOTIFICATION_MY_COLLECTION_COMMENT_DELETE_X: Route = Route { method: Method::Get, template: "notification/my/collection/comment/delete/{}" };
pub const GET_NOTIFICATION_READ: Route = Route { method: Method::Get, template: "notification/read" };
pub const GET_NOTIFICATION_RELATED_RELEASE_DELETE_X: Route = Route { method: Method::Get, template: "notification/related/release/delete/{}" };
pub const GET_NOTIFICATION_RELATED_RELEASE_X: Route = Route { method: Method::Get, template: "notification/related/release/{}" };
pub const GET_NOTIFICATION_RELEASECOMMENT_DELETE_X: Route = Route { method: Method::Get, template: "notification/releaseComment/delete/{}" };
pub const GET_NOTIFICATION_RELEASECOMMENTS_X: Route = Route { method: Method::Get, template: "notification/releaseComments/{}" };
pub const GET_PROFILE_BLOCKLIST_ADD_X: Route = Route { method: Method::Get, template: "profile/blocklist/add/{}" };
pub const GET_PROFILE_BLOCKLIST_ALL_X: Route = Route { method: Method::Get, template: "profile/blocklist/all/{}" };
pub const GET_PROFILE_BLOCKLIST_REMOVE_X: Route = Route { method: Method::Get, template: "profile/blocklist/remove/{}" };
pub const POST_PROFILE_DELETION_CANCEL: Route = Route { method: Method::Post, template: "profile/deletion/cancel" };
pub const POST_PROFILE_DELETION_REQUEST: Route = Route { method: Method::Post, template: "profile/deletion/request" };
pub const GET_PROFILE_DELETION_STATUS: Route = Route { method: Method::Get, template: "profile/deletion/status" };
pub const GET_PROFILE_FRIEND_ALL_X_X: Route = Route { method: Method::Get, template: "profile/friend/all/{}/{}" };
pub const GET_PROFILE_FRIEND_RECOMMENDATIONS: Route = Route { method: Method::Get, template: "profile/friend/recommendations" };
pub const GET_PROFILE_FRIEND_REQUEST_HIDE_X: Route = Route { method: Method::Get, template: "profile/friend/request/hide/{}" };
pub const GET_PROFILE_FRIEND_REQUEST_REMOVE_X: Route = Route { method: Method::Get, template: "profile/friend/request/remove/{}" };
pub const GET_PROFILE_FRIEND_REQUEST_SEND_X: Route = Route { method: Method::Get, template: "profile/friend/request/send/{}" };
pub const GET_PROFILE_FRIEND_REQUESTS_IN_LAST: Route = Route { method: Method::Get, template: "profile/friend/requests/in/last" };
pub const GET_PROFILE_FRIEND_REQUESTS_IN_X: Route = Route { method: Method::Get, template: "profile/friend/requests/in/{}" };
pub const GET_PROFILE_FRIEND_REQUESTS_OUT_LAST: Route = Route { method: Method::Get, template: "profile/friend/requests/out/last" };
pub const GET_PROFILE_FRIEND_REQUESTS_OUT_X: Route = Route { method: Method::Get, template: "profile/friend/requests/out/{}" };
pub const GET_PROFILE_HEALTH_ENFORCEMENT_ACCOUNT_ALL_X: Route = Route { method: Method::Get, template: "profile/health/enforcement/account/all/{}" };
pub const GET_PROFILE_HEALTH_ENFORCEMENT_CONTENT_ALL_X: Route = Route { method: Method::Get, template: "profile/health/enforcement/content/all/{}" };
pub const GET_PROFILE_HEALTH_ENFORCEMENT_X: Route = Route { method: Method::Get, template: "profile/health/enforcement/{}" };
pub const POST_PROFILE_HEALTH_ENFORCEMENT_X_APPEAL: Route = Route { method: Method::Post, template: "profile/health/enforcement/{}/appeal" };
pub const GET_PROFILE_HEALTH_STATUS: Route = Route { method: Method::Get, template: "profile/health/status" };
pub const GET_PROFILE_INFO: Route = Route { method: Method::Get, template: "profile/info" };
pub const GET_PROFILE_LIST_ADD_X_X: Route = Route { method: Method::Get, template: "profile/list/add/{}/{}" };
pub const GET_PROFILE_LIST_ALL_X_X: Route = Route { method: Method::Get, template: "profile/list/all/{}/{}" };
pub const GET_PROFILE_LIST_ALL_X_X_X: Route = Route { method: Method::Get, template: "profile/list/all/{}/{}/{}" };
pub const GET_PROFILE_LIST_DELETE_X_X: Route = Route { method: Method::Get, template: "profile/list/delete/{}/{}" };
pub const GET_PROFILE_LOGIN_HISTORY_ALL_X_X: Route = Route { method: Method::Get, template: "profile/login/history/all/{}/{}" };
pub const GET_PROFILE_PREFERENCE_AVATAR_DELETE: Route = Route { method: Method::Get, template: "profile/preference/avatar/delete" };
pub const POST_PROFILE_PREFERENCE_AVATAR_EDIT: Route = Route { method: Method::Post, template: "profile/preference/avatar/edit" };
pub const GET_PROFILE_PREFERENCE_BADGE_ALL_X: Route = Route { method: Method::Get, template: "profile/preference/badge/all/{}" };
pub const GET_PROFILE_PREFERENCE_BADGE_EDIT_X: Route = Route { method: Method::Get, template: "profile/preference/badge/edit/{}" };
pub const GET_PROFILE_PREFERENCE_BADGE_REMOVE: Route = Route { method: Method::Get, template: "profile/preference/badge/remove" };
pub const POST_PROFILE_PREFERENCE_EMAIL_CHANGE: Route = Route { method: Method::Post, template: "profile/preference/email/change" };
pub const POST_PROFILE_PREFERENCE_EMAIL_RESEND: Route = Route { method: Method::Post, template: "profile/preference/email/resend" };
pub const GET_PROFILE_PREFERENCE_EMAIL_VERIFY: Route = Route { method: Method::Get, template: "profile/preference/email/verify" };
pub const POST_PROFILE_PREFERENCE_EPISODE_WIDGET_EDIT: Route = Route { method: Method::Post, template: "profile/preference/episode-widget/edit" };
pub const POST_PROFILE_PREFERENCE_GOOGLE_BIND: Route = Route { method: Method::Post, template: "profile/preference/google/bind" };
pub const POST_PROFILE_PREFERENCE_GOOGLE_UNBIND: Route = Route { method: Method::Post, template: "profile/preference/google/unbind" };
pub const POST_PROFILE_PREFERENCE_LOGIN_CHANGE: Route = Route { method: Method::Post, template: "profile/preference/login/change" };
pub const POST_PROFILE_PREFERENCE_LOGIN_INFO: Route = Route { method: Method::Post, template: "profile/preference/login/info" };
pub const GET_PROFILE_PREFERENCE_MY: Route = Route { method: Method::Get, template: "profile/preference/my" };
pub const GET_PROFILE_PREFERENCE_NOTIFICATION_ARTICLE_EDIT: Route = Route { method: Method::Get, template: "profile/preference/notification/article/edit" };
pub const GET_PROFILE_PREFERENCE_NOTIFICATION_COMMENT_EDIT: Route = Route { method: Method::Get, template: "profile/preference/notification/comment/edit" };
pub const GET_PROFILE_PREFERENCE_NOTIFICATION_EPISODE_EDIT: Route = Route { method: Method::Get, template: "profile/preference/notification/episode/edit" };
pub const GET_PROFILE_PREFERENCE_NOTIFICATION_EPISODE_FIRST_EDIT: Route = Route { method: Method::Get, template: "profile/preference/notification/episode/first/edit" };
pub const GET_PROFILE_PREFERENCE_NOTIFICATION_MY: Route = Route { method: Method::Get, template: "profile/preference/notification/my" };
pub const GET_PROFILE_PREFERENCE_NOTIFICATION_MY_ARTICLE_COMMENT_EDIT: Route = Route { method: Method::Get, template: "profile/preference/notification/my/article/comment/edit" };
pub const GET_PROFILE_PREFERENCE_NOTIFICATION_MY_COLLECTION_COMMENT_EDIT: Route = Route { method: Method::Get, template: "profile/preference/notification/my/collection/comment/edit" };
pub const GET_PROFILE_PREFERENCE_NOTIFICATION_RELATED_RELEASE_EDIT: Route = Route { method: Method::Get, template: "profile/preference/notification/related/release/edit" };
pub const GET_PROFILE_PREFERENCE_NOTIFICATION_RELEASE_ALL_X: Route = Route { method: Method::Get, template: "profile/preference/notification/release/all/{}" };
pub const POST_PROFILE_PREFERENCE_NOTIFICATION_RELEASE_TYPE_EDIT: Route = Route { method: Method::Post, template: "profile/preference/notification/release/type/edit" };
pub const GET_PROFILE_PREFERENCE_NOTIFICATION_RELEASE_TYPE_X: Route = Route { method: Method::Get, template: "profile/preference/notification/release/type/{}" };
pub const GET_PROFILE_PREFERENCE_NOTIFICATION_REPORT_PROCESS_EDIT: Route = Route { method: Method::Get, template: "profile/preference/notification/report/process/edit" };
pub const GET_PROFILE_PREFERENCE_NOTIFICATION_SELECTED_RELEASES_EDIT: Route = Route { method: Method::Get, template: "profile/preference/notification/selected/releases/edit" };
pub const POST_PROFILE_PREFERENCE_NOTIFICATION_STATUS_EDIT: Route = Route { method: Method::Post, template: "profile/preference/notification/status/edit" };
pub const POST_PROFILE_PREFERENCE_NOTIFICATION_TYPE_EDIT: Route = Route { method: Method::Post, template: "profile/preference/notification/type/edit" };
pub const POST_PROFILE_PREFERENCE_PASSWORD_CHANGE: Route = Route { method: Method::Post, template: "profile/preference/password/change" };
pub const POST_PROFILE_PREFERENCE_PRIVACY_COUNTS_EDIT: Route = Route { method: Method::Post, template: "profile/preference/privacy/counts/edit" };
pub const POST_PROFILE_PREFERENCE_PRIVACY_FRIENDREQUESTS_EDIT: Route = Route { method: Method::Post, template: "profile/preference/privacy/friendRequests/edit" };
pub const GET_PROFILE_PREFERENCE_PRIVACY_INCOGNITO_EDIT: Route = Route { method: Method::Get, template: "profile/preference/privacy/incognito/edit" };
pub const POST_PROFILE_PREFERENCE_PRIVACY_SOCIAL_EDIT: Route = Route { method: Method::Post, template: "profile/preference/privacy/social/edit" };
pub const POST_PROFILE_PREFERENCE_PRIVACY_STATS_EDIT: Route = Route { method: Method::Post, template: "profile/preference/privacy/stats/edit" };
pub const POST_PROFILE_PREFERENCE_SECTION_EDIT: Route = Route { method: Method::Post, template: "profile/preference/section/edit" };
pub const GET_PROFILE_PREFERENCE_SOCIAL: Route = Route { method: Method::Get, template: "profile/preference/social" };
pub const POST_PROFILE_PREFERENCE_SOCIAL_EDIT: Route = Route { method: Method::Post, template: "profile/preference/social/edit" };
pub const POST_PROFILE_PREFERENCE_STATUS_EDIT: Route = Route { method: Method::Post, template: "profile/preference/status/edit" };
pub const POST_PROFILE_PREFERENCE_TELEGRAM_BIND: Route = Route { method: Method::Post, template: "profile/preference/telegram/bind" };
pub const POST_PROFILE_PREFERENCE_TELEGRAM_UNBIND: Route = Route { method: Method::Post, template: "profile/preference/telegram/unbind" };
pub const POST_PROFILE_PREFERENCE_THEMES_EDIT: Route = Route { method: Method::Post, template: "profile/preference/themes/edit" };
pub const POST_PROFILE_PREFERENCE_VK_BIND: Route = Route { method: Method::Post, template: "profile/preference/vk/bind" };
pub const POST_PROFILE_PREFERENCE_VK_UNBIND: Route = Route { method: Method::Post, template: "profile/preference/vk/unbind" };
pub const POST_PROFILE_PREFERENCE_YANDEX_BIND: Route = Route { method: Method::Post, template: "profile/preference/yandex/bind" };
pub const POST_PROFILE_PREFERENCE_YANDEX_UNBIND: Route = Route { method: Method::Post, template: "profile/preference/yandex/unbind" };
pub const POST_PROFILE_PROCESS_X: Route = Route { method: Method::Post, template: "profile/process/{}" };
pub const GET_PROFILE_SOCIAL_X: Route = Route { method: Method::Get, template: "profile/social/{}" };
pub const GET_PROFILE_VOTE_RELEASE_UNVOTED_LAST: Route = Route { method: Method::Get, template: "profile/vote/release/unvoted/last" };
pub const GET_PROFILE_VOTE_RELEASE_UNVOTED_X: Route = Route { method: Method::Get, template: "profile/vote/release/unvoted/{}" };
pub const GET_PROFILE_VOTE_RELEASE_VOTED_X_X: Route = Route { method: Method::Get, template: "profile/vote/release/voted/{}/{}" };
pub const GET_PROFILE_X: Route = Route { method: Method::Get, template: "profile/{}" };
pub const GET_RELATED_X_X: Route = Route { method: Method::Get, template: "related/{}/{}" };
pub const GET_RELEASE_COLLECTION_X_RANDOM: Route = Route { method: Method::Get, template: "release/collection/{}/random" };
pub const POST_RELEASE_COMMENT_ADD_X: Route = Route { method: Method::Post, template: "release/comment/add/{}" };
pub const GET_RELEASE_COMMENT_ALL_PROFILE_X_X: Route = Route { method: Method::Get, template: "release/comment/all/profile/{}/{}" };
pub const GET_RELEASE_COMMENT_ALL_X_X: Route = Route { method: Method::Get, template: "release/comment/all/{}/{}" };
pub const GET_RELEASE_COMMENT_DELETE_X: Route = Route { method: Method::Get, template: "release/comment/delete/{}" };
pub const POST_RELEASE_COMMENT_EDIT_X: Route = Route { method: Method::Post, template: "release/comment/edit/{}" };
pub const POST_RELEASE_COMMENT_PROCESS_X: Route = Route { method: Method::Post, template: "release/comment/process/{}" };
pub const POST_RELEASE_COMMENT_REPLIES_X_X: Route = Route { method: Method::Post, template: "release/comment/replies/{}/{}" };
pub const GET_RELEASE_COMMENT_VOTE_X_X: Route = Route { method: Method::Get, template: "release/comment/vote/{}/{}" };
pub const GET_RELEASE_COMMENT_VOTES_X_X: Route = Route { method: Method::Get, template: "release/comment/votes/{}/{}" };
pub const GET_RELEASE_COMMENT_X: Route = Route { method: Method::Get, template: "release/comment/{}" };
pub const GET_RELEASE_RANDOM: Route = Route { method: Method::Get, template: "release/random" };
pub const GET_RELEASE_RANDOM_FAVORITE: Route = Route { method: Method::Get, template: "release/random/favorite" };
pub const GET_RELEASE_RANDOM_PROFILE_LIST_X_X: Route = Route { method: Method::Get, template: "release/random/profile/list/{}/{}" };
pub const GET_RELEASE_STREAMING_PLATFORM_X: Route = Route { method: Method::Get, template: "release/streaming/platform/{}" };
pub const GET_RELEASE_VOTE_ADD_X_X: Route = Route { method: Method::Get, template: "release/vote/add/{}/{}" };
pub const GET_RELEASE_VOTE_DELETE_X: Route = Route { method: Method::Get, template: "release/vote/delete/{}" };
pub const GET_RELEASE_X: Route = Route { method: Method::Get, template: "release/{}" };
pub const GET_RELEASEVIDEOFAVORITE_ADD_X: Route = Route { method: Method::Get, template: "releaseVideoFavorite/add/{}" };
pub const GET_RELEASEVIDEOFAVORITE_ALL_X_X: Route = Route { method: Method::Get, template: "releaseVideoFavorite/all/{}/{}" };
pub const GET_RELEASEVIDEOFAVORITE_DELETE_X: Route = Route { method: Method::Get, template: "releaseVideoFavorite/delete/{}" };
pub const POST_REPORT_ARTICLE: Route = Route { method: Method::Post, template: "report/article" };
pub const GET_REPORT_ARTICLE_REASONS: Route = Route { method: Method::Get, template: "report/article/reasons" };
pub const POST_REPORT_CHANNEL: Route = Route { method: Method::Post, template: "report/channel" };
pub const GET_REPORT_CHANNEL_REASONS: Route = Route { method: Method::Get, template: "report/channel/reasons" };
pub const POST_REPORT_COLLECTION: Route = Route { method: Method::Post, template: "report/collection" };
pub const GET_REPORT_COLLECTION_REASONS: Route = Route { method: Method::Get, template: "report/collection/reasons" };
pub const POST_REPORT_COMMENT_ARTICLE: Route = Route { method: Method::Post, template: "report/comment/article" };
pub const GET_REPORT_COMMENT_ARTICLE_REASONS: Route = Route { method: Method::Get, template: "report/comment/article/reasons" };
pub const POST_REPORT_COMMENT_COLLECTION: Route = Route { method: Method::Post, template: "report/comment/collection" };
pub const GET_REPORT_COMMENT_COLLECTION_REASONS: Route = Route { method: Method::Get, template: "report/comment/collection/reasons" };
pub const POST_REPORT_COMMENT_RELEASE: Route = Route { method: Method::Post, template: "report/comment/release" };
pub const GET_REPORT_COMMENT_RELEASE_REASONS: Route = Route { method: Method::Get, template: "report/comment/release/reasons" };
pub const POST_REPORT_EPISODE: Route = Route { method: Method::Post, template: "report/episode" };
pub const GET_REPORT_EPISODE_REASONS: Route = Route { method: Method::Get, template: "report/episode/reasons" };
pub const POST_REPORT_PROFILE: Route = Route { method: Method::Post, template: "report/profile" };
pub const GET_REPORT_PROFILE_REASONS: Route = Route { method: Method::Get, template: "report/profile/reasons" };
pub const POST_REPORT_RELEASE: Route = Route { method: Method::Post, template: "report/release" };
pub const GET_REPORT_RELEASE_REASONS: Route = Route { method: Method::Get, template: "report/release/reasons" };
pub const GET_ROLE_ALL_X_X: Route = Route { method: Method::Get, template: "role/all/{}/{}" };
pub const GET_SCHEDULE: Route = Route { method: Method::Get, template: "schedule" };
pub const POST_SEARCH_ARTICLES_X: Route = Route { method: Method::Post, template: "search/articles/{}" };
pub const POST_SEARCH_CHANNEL_X_SUBSCRIBERS_X: Route = Route { method: Method::Post, template: "search/channel/{}/subscribers/{}" };
pub const POST_SEARCH_CHANNELS_X: Route = Route { method: Method::Post, template: "search/channels/{}" };
pub const POST_SEARCH_COLLECTIONS_X: Route = Route { method: Method::Post, template: "search/collections/{}" };
pub const POST_SEARCH_FAVORITECOLLECTIONS_X: Route = Route { method: Method::Post, template: "search/favoriteCollections/{}" };
pub const POST_SEARCH_FAVORITES_X: Route = Route { method: Method::Post, template: "search/favorites/{}" };
pub const POST_SEARCH_FEED_X: Route = Route { method: Method::Post, template: "search/feed/{}" };
pub const POST_SEARCH_HISTORY_X: Route = Route { method: Method::Post, template: "search/history/{}" };
pub const POST_SEARCH_PROFILE_LIST_X_X: Route = Route { method: Method::Post, template: "search/profile/list/{}/{}" };
pub const POST_SEARCH_PROFILECOLLECTIONS_X_X: Route = Route { method: Method::Post, template: "search/profileCollections/{}/{}" };
pub const POST_SEARCH_PROFILES_X: Route = Route { method: Method::Post, template: "search/profiles/{}" };
pub const POST_SEARCH_RELEASES_X: Route = Route { method: Method::Post, template: "search/releases/{}" };
pub const GET_TYPE_ALL: Route = Route { method: Method::Get, template: "type/all" };
pub const GET_TYPE_PIN_X_X: Route = Route { method: Method::Get, template: "type/pin/{}/{}" };
pub const GET_TYPE_UNPIN_X_X: Route = Route { method: Method::Get, template: "type/unpin/{}/{}" };
pub const GET_TYPE_WIDGET_HIDE_X: Route = Route { method: Method::Get, template: "type/widget/hide/{}" };
pub const GET_TYPE_WIDGET_UNHIDE_X: Route = Route { method: Method::Get, template: "type/widget/unhide/{}" };
pub const GET_TYPE_X_CHANNEL: Route = Route { method: Method::Get, template: "type/{}/channel" };
pub const POST_VIDEO_APPEAL_ADD: Route = Route { method: Method::Post, template: "video/appeal/add" };
pub const POST_VIDEO_APPEAL_DELETE_X: Route = Route { method: Method::Post, template: "video/appeal/delete/{}" };
pub const GET_VIDEO_APPEAL_PROFILE_LAST: Route = Route { method: Method::Get, template: "video/appeal/profile/last" };
pub const GET_VIDEO_APPEAL_PROFILE_X: Route = Route { method: Method::Get, template: "video/appeal/profile/{}" };
pub const GET_VIDEO_PROFILE_X_X: Route = Route { method: Method::Get, template: "video/profile/{}/{}" };
pub const GET_VIDEO_RELEASE_CATEGORIES: Route = Route { method: Method::Get, template: "video/release/categories" };
pub const GET_VIDEO_RELEASE_X: Route = Route { method: Method::Get, template: "video/release/{}" };
pub const GET_VIDEO_RELEASE_X_CATEGORY_X_X: Route = Route { method: Method::Get, template: "video/release/{}/category/{}/{}" };
pub const GET_VIDEO_RELEASE_X_X: Route = Route { method: Method::Get, template: "video/release/{}/{}" };

/// Все маршруты в порядке списка `tests/routes_parity.txt`.
pub static ROUTES: [Route; COUNT] = [
    POST_ARTICLE_COMMENT_ADD_X,
    GET_ARTICLE_COMMENT_ALL_PROFILE_X_X,
    GET_ARTICLE_COMMENT_ALL_X_POPULAR,
    GET_ARTICLE_COMMENT_ALL_X_X,
    GET_ARTICLE_COMMENT_DELETE_X,
    POST_ARTICLE_COMMENT_EDIT_X,
    POST_ARTICLE_COMMENT_PROCESS_X,
    POST_ARTICLE_COMMENT_REPLIES_X_X,
    GET_ARTICLE_COMMENT_VOTE_X_X,
    POST_ARTICLE_COMMENT_VOTES_X_X,
    GET_ARTICLE_COMMENT_X,
    POST_ARTICLE_CREATE_X,
    POST_ARTICLE_DELETE_X,
    GET_ARTICLE_EDIT_PINNED_X,
    POST_ARTICLE_EDIT_X,
    POST_ARTICLE_EVENT,
    GET_ARTICLE_MUTE_X,
    GET_ARTICLE_REPOSTS_X_X,
    POST_ARTICLE_SUGGESTION_ALL_X,
    POST_ARTICLE_SUGGESTION_CREATE_X,
    POST_ARTICLE_SUGGESTION_DELETE_X,
    POST_ARTICLE_SUGGESTION_EDIT_X,
    POST_ARTICLE_SUGGESTION_PUBLISH_X,
    GET_ARTICLE_UNMUTE_X,
    GET_ARTICLE_VOTE_X_X,
    POST_ARTICLE_VOTES_X_X,
    GET_ARTICLE_X,
    POST_AUTH_CHECKLOGIN,
    POST_AUTH_FIREBASE,
    POST_AUTH_GOOGLE,
    POST_AUTH_QR_CREATE,
    POST_AUTH_QR_STATUS,
    POST_AUTH_RESEND,
    POST_AUTH_RESTORE,
    POST_AUTH_RESTORE_RESEND,
    POST_AUTH_RESTORE_VERIFY,
    POST_AUTH_SIGNIN,
    POST_AUTH_SIGNUP,
    POST_AUTH_TELEGRAM,
    POST_AUTH_VERIFY,
    POST_AUTH_VK,
    POST_AUTH_YANDEX,
    POST_CHANNEL_ALL_X,
    POST_CHANNEL_AVATAR_UPLOAD_X,
    POST_CHANNEL_BLOG_CREATE,
    GET_CHANNEL_BLOG_X,
    POST_CHANNEL_COVER_DELETE_X,
    POST_CHANNEL_COVER_UPLOAD_X,
    POST_CHANNEL_CREATE,
    POST_CHANNEL_EDIT_X,
    GET_CHANNEL_EDITOR_AVAILABLE_ALL,
    GET_CHANNEL_MUTE_ALL_X,
    POST_CHANNEL_MUTE_X,
    GET_CHANNEL_RECOMMENDATIONS_X,
    POST_CHANNEL_SUBSCRIBE_X,
    GET_CHANNEL_SUBSCRIPTION_ALL_X,
    GET_CHANNEL_SUBSCRIPTION_COUNT,
    POST_CHANNEL_UNMUTE_X,
    POST_CHANNEL_UNSUBSCRIBE_X,
    GET_CHANNEL_X,
    POST_CHANNEL_X_ARTICLE_ALL_X,
    GET_CHANNEL_X_BLOCK_ALL_X,
    POST_CHANNEL_X_BLOCK_MANAGE,
    GET_CHANNEL_X_BLOCK_X,
    GET_CHANNEL_X_EDITOR_AVAILABLE,
    POST_CHANNEL_X_PERMISSION_ALL_X,
    POST_CHANNEL_X_PERMISSION_MANAGE,
    GET_COLLECTION_ALL_PROFILE_X_X,
    GET_COLLECTION_ALL_RELEASE_X_X,
    GET_COLLECTION_ALL_X,
    POST_COLLECTION_COMMENT_ADD_X,
    GET_COLLECTION_COMMENT_ALL_PROFILE_X_X,
    GET_COLLECTION_COMMENT_ALL_X_X,
    GET_COLLECTION_COMMENT_DELETE_X,
    POST_COLLECTION_COMMENT_EDIT_X,
    POST_COLLECTION_COMMENT_PROCESS_X,
    POST_COLLECTION_COMMENT_REPLIES_X_X,
    GET_COLLECTION_COMMENT_VOTE_X_X,
    GET_COLLECTION_COMMENT_VOTES_X_X,
    GET_COLLECTION_COMMENT_X,
    GET_COLLECTION_X,
    GET_COLLECTION_X_RELEASES_X,
    GET_COLLECTIONFAVORITE_ADD_X,
    GET_COLLECTIONFAVORITE_ALL_X,
    GET_COLLECTIONFAVORITE_DELETE_X,
    POST_COLLECTIONMY_CREATE,
    GET_COLLECTIONMY_DELETE_X,
    POST_COLLECTIONMY_EDIT_X,
    POST_COLLECTIONMY_EDITIMAGE_X,
    GET_COLLECTIONMY_RELEASE_ADD_X,
    GET_COLLECTIONMY_X_RELEASES,
    GET_CONFIG_ANIXPLAYER,
    GET_CONFIG_TOGGLES,
    GET_CONFIG_URLS,
    GET_DISCOVER_HUB,
    POST_DISCOVER_RECOMMENDATIONS_X,
    POST_DISCOVER_WATCHING_X,
    GET_EPISODE_TARGET_X_X_X,
    POST_EPISODE_UNWATCH_X_X,
    POST_EPISODE_UNWATCH_X_X_X,
    GET_EPISODE_UPDATES_X_X,
    POST_EPISODE_WATCH_X_X,
    POST_EPISODE_WATCH_X_X_X,
    GET_EPISODE_X,
    GET_EPISODE_X_X,
    GET_EPISODE_X_X_X,
    POST_EXPORT_BOOKMARKS,
    GET_FAVORITE_ADD_X,
    GET_FAVORITE_ALL_X,
    GET_FAVORITE_DELETE_X,
    GET_FEED_ALL_X,
    GET_FEED_LATEST,
    GET_FEED_LATEST_ALL_X,
    POST_FILTER_X,
    GET_HISTORY_ADD_X_X_X,
    GET_HISTORY_DELETE_X,
    GET_HISTORY_X,
    POST_IMPORT_BOOKMARKS,
    POST_IMPORT_STATUS,
    GET_NOTIFICATION_ALL_X,
    GET_NOTIFICATION_ARTICLECOMMENT_DELETE_X,
    GET_NOTIFICATION_ARTICLE_COMMENTS_X,
    GET_NOTIFICATION_ARTICLES_X,
    GET_NOTIFICATION_COLLECTIONCOMMENT_DELETE_X,
    GET_NOTIFICATION_COLLECTIONCOMMENTS_X,
    GET_NOTIFICATION_COUNT,
    GET_NOTIFICATION_DELETE_ALL,
    GET_NOTIFICATION_EPISODE_DELETE_X,
    GET_NOTIFICATION_EPISODES_X,
    GET_NOTIFICATION_FRIEND_DELETE_X,
    GET_NOTIFICATION_FRIENDS_X,
    GET_NOTIFICATION_MY_ARTICLE_COMMENT_DELETE_X,
    GET_NOTIFICATION_MY_COLLECTION_COMMENT_DELETE_X,
    GET_NOTIFICATION_READ,
    GET_NOTIFICATION_RELATED_RELEASE_DELETE_X,
    GET_NOTIFICATION_RELATED_RELEASE_X,
    GET_NOTIFICATION_RELEASECOMMENT_DELETE_X,
    GET_NOTIFICATION_RELEASECOMMENTS_X,
    GET_PROFILE_BLOCKLIST_ADD_X,
    GET_PROFILE_BLOCKLIST_ALL_X,
    GET_PROFILE_BLOCKLIST_REMOVE_X,
    POST_PROFILE_DELETION_CANCEL,
    POST_PROFILE_DELETION_REQUEST,
    GET_PROFILE_DELETION_STATUS,
    GET_PROFILE_FRIEND_ALL_X_X,
    GET_PROFILE_FRIEND_RECOMMENDATIONS,
    GET_PROFILE_FRIEND_REQUEST_HIDE_X,
    GET_PROFILE_FRIEND_REQUEST_REMOVE_X,
    GET_PROFILE_FRIEND_REQUEST_SEND_X,
    GET_PROFILE_FRIEND_REQUESTS_IN_LAST,
    GET_PROFILE_FRIEND_REQUESTS_IN_X,
    GET_PROFILE_FRIEND_REQUESTS_OUT_LAST,
    GET_PROFILE_FRIEND_REQUESTS_OUT_X,
    GET_PROFILE_HEALTH_ENFORCEMENT_ACCOUNT_ALL_X,
    GET_PROFILE_HEALTH_ENFORCEMENT_CONTENT_ALL_X,
    GET_PROFILE_HEALTH_ENFORCEMENT_X,
    POST_PROFILE_HEALTH_ENFORCEMENT_X_APPEAL,
    GET_PROFILE_HEALTH_STATUS,
    GET_PROFILE_INFO,
    GET_PROFILE_LIST_ADD_X_X,
    GET_PROFILE_LIST_ALL_X_X,
    GET_PROFILE_LIST_ALL_X_X_X,
    GET_PROFILE_LIST_DELETE_X_X,
    GET_PROFILE_LOGIN_HISTORY_ALL_X_X,
    GET_PROFILE_PREFERENCE_AVATAR_DELETE,
    POST_PROFILE_PREFERENCE_AVATAR_EDIT,
    GET_PROFILE_PREFERENCE_BADGE_ALL_X,
    GET_PROFILE_PREFERENCE_BADGE_EDIT_X,
    GET_PROFILE_PREFERENCE_BADGE_REMOVE,
    POST_PROFILE_PREFERENCE_EMAIL_CHANGE,
    POST_PROFILE_PREFERENCE_EMAIL_RESEND,
    GET_PROFILE_PREFERENCE_EMAIL_VERIFY,
    POST_PROFILE_PREFERENCE_EPISODE_WIDGET_EDIT,
    POST_PROFILE_PREFERENCE_GOOGLE_BIND,
    POST_PROFILE_PREFERENCE_GOOGLE_UNBIND,
    POST_PROFILE_PREFERENCE_LOGIN_CHANGE,
    POST_PROFILE_PREFERENCE_LOGIN_INFO,
    GET_PROFILE_PREFERENCE_MY,
    GET_PROFILE_PREFERENCE_NOTIFICATION_ARTICLE_EDIT,
    GET_PROFILE_PREFERENCE_NOTIFICATION_COMMENT_EDIT,
    GET_PROFILE_PREFERENCE_NOTIFICATION_EPISODE_EDIT,
    GET_PROFILE_PREFERENCE_NOTIFICATION_EPISODE_FIRST_EDIT,
    GET_PROFILE_PREFERENCE_NOTIFICATION_MY,
    GET_PROFILE_PREFERENCE_NOTIFICATION_MY_ARTICLE_COMMENT_EDIT,
    GET_PROFILE_PREFERENCE_NOTIFICATION_MY_COLLECTION_COMMENT_EDIT,
    GET_PROFILE_PREFERENCE_NOTIFICATION_RELATED_RELEASE_EDIT,
    GET_PROFILE_PREFERENCE_NOTIFICATION_RELEASE_ALL_X,
    POST_PROFILE_PREFERENCE_NOTIFICATION_RELEASE_TYPE_EDIT,
    GET_PROFILE_PREFERENCE_NOTIFICATION_RELEASE_TYPE_X,
    GET_PROFILE_PREFERENCE_NOTIFICATION_REPORT_PROCESS_EDIT,
    GET_PROFILE_PREFERENCE_NOTIFICATION_SELECTED_RELEASES_EDIT,
    POST_PROFILE_PREFERENCE_NOTIFICATION_STATUS_EDIT,
    POST_PROFILE_PREFERENCE_NOTIFICATION_TYPE_EDIT,
    POST_PROFILE_PREFERENCE_PASSWORD_CHANGE,
    POST_PROFILE_PREFERENCE_PRIVACY_COUNTS_EDIT,
    POST_PROFILE_PREFERENCE_PRIVACY_FRIENDREQUESTS_EDIT,
    GET_PROFILE_PREFERENCE_PRIVACY_INCOGNITO_EDIT,
    POST_PROFILE_PREFERENCE_PRIVACY_SOCIAL_EDIT,
    POST_PROFILE_PREFERENCE_PRIVACY_STATS_EDIT,
    POST_PROFILE_PREFERENCE_SECTION_EDIT,
    GET_PROFILE_PREFERENCE_SOCIAL,
    POST_PROFILE_PREFERENCE_SOCIAL_EDIT,
    POST_PROFILE_PREFERENCE_STATUS_EDIT,
    POST_PROFILE_PREFERENCE_TELEGRAM_BIND,
    POST_PROFILE_PREFERENCE_TELEGRAM_UNBIND,
    POST_PROFILE_PREFERENCE_THEMES_EDIT,
    POST_PROFILE_PREFERENCE_VK_BIND,
    POST_PROFILE_PREFERENCE_VK_UNBIND,
    POST_PROFILE_PREFERENCE_YANDEX_BIND,
    POST_PROFILE_PREFERENCE_YANDEX_UNBIND,
    POST_PROFILE_PROCESS_X,
    GET_PROFILE_SOCIAL_X,
    GET_PROFILE_VOTE_RELEASE_UNVOTED_LAST,
    GET_PROFILE_VOTE_RELEASE_UNVOTED_X,
    GET_PROFILE_VOTE_RELEASE_VOTED_X_X,
    GET_PROFILE_X,
    GET_RELATED_X_X,
    GET_RELEASE_COLLECTION_X_RANDOM,
    POST_RELEASE_COMMENT_ADD_X,
    GET_RELEASE_COMMENT_ALL_PROFILE_X_X,
    GET_RELEASE_COMMENT_ALL_X_X,
    GET_RELEASE_COMMENT_DELETE_X,
    POST_RELEASE_COMMENT_EDIT_X,
    POST_RELEASE_COMMENT_PROCESS_X,
    POST_RELEASE_COMMENT_REPLIES_X_X,
    GET_RELEASE_COMMENT_VOTE_X_X,
    GET_RELEASE_COMMENT_VOTES_X_X,
    GET_RELEASE_COMMENT_X,
    GET_RELEASE_RANDOM,
    GET_RELEASE_RANDOM_FAVORITE,
    GET_RELEASE_RANDOM_PROFILE_LIST_X_X,
    GET_RELEASE_STREAMING_PLATFORM_X,
    GET_RELEASE_VOTE_ADD_X_X,
    GET_RELEASE_VOTE_DELETE_X,
    GET_RELEASE_X,
    GET_RELEASEVIDEOFAVORITE_ADD_X,
    GET_RELEASEVIDEOFAVORITE_ALL_X_X,
    GET_RELEASEVIDEOFAVORITE_DELETE_X,
    POST_REPORT_ARTICLE,
    GET_REPORT_ARTICLE_REASONS,
    POST_REPORT_CHANNEL,
    GET_REPORT_CHANNEL_REASONS,
    POST_REPORT_COLLECTION,
    GET_REPORT_COLLECTION_REASONS,
    POST_REPORT_COMMENT_ARTICLE,
    GET_REPORT_COMMENT_ARTICLE_REASONS,
    POST_REPORT_COMMENT_COLLECTION,
    GET_REPORT_COMMENT_COLLECTION_REASONS,
    POST_REPORT_COMMENT_RELEASE,
    GET_REPORT_COMMENT_RELEASE_REASONS,
    POST_REPORT_EPISODE,
    GET_REPORT_EPISODE_REASONS,
    POST_REPORT_PROFILE,
    GET_REPORT_PROFILE_REASONS,
    POST_REPORT_RELEASE,
    GET_REPORT_RELEASE_REASONS,
    GET_ROLE_ALL_X_X,
    GET_SCHEDULE,
    POST_SEARCH_ARTICLES_X,
    POST_SEARCH_CHANNEL_X_SUBSCRIBERS_X,
    POST_SEARCH_CHANNELS_X,
    POST_SEARCH_COLLECTIONS_X,
    POST_SEARCH_FAVORITECOLLECTIONS_X,
    POST_SEARCH_FAVORITES_X,
    POST_SEARCH_FEED_X,
    POST_SEARCH_HISTORY_X,
    POST_SEARCH_PROFILE_LIST_X_X,
    POST_SEARCH_PROFILECOLLECTIONS_X_X,
    POST_SEARCH_PROFILES_X,
    POST_SEARCH_RELEASES_X,
    GET_TYPE_ALL,
    GET_TYPE_PIN_X_X,
    GET_TYPE_UNPIN_X_X,
    GET_TYPE_WIDGET_HIDE_X,
    GET_TYPE_WIDGET_UNHIDE_X,
    GET_TYPE_X_CHANNEL,
    POST_VIDEO_APPEAL_ADD,
    POST_VIDEO_APPEAL_DELETE_X,
    GET_VIDEO_APPEAL_PROFILE_LAST,
    GET_VIDEO_APPEAL_PROFILE_X,
    GET_VIDEO_PROFILE_X_X,
    GET_VIDEO_RELEASE_CATEGORIES,
    GET_VIDEO_RELEASE_X,
    GET_VIDEO_RELEASE_X_CATEGORY_X_X,
    GET_VIDEO_RELEASE_X_X,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_substitutes_and_escapes() {
        assert_eq!(GET_RELEASE_X.path(&[&7]).unwrap(), "/release/7");
        assert_eq!(GET_RELEASE_X.path(&[&"a/b c"]).unwrap(), "/release/a%2Fb%20c");
        assert!(GET_RELEASE_X.path(&[]).is_err());
        assert!(GET_RELEASE_X.path(&[&1, &2]).is_err());
    }

    #[test]
    fn find_by_method_and_template() {
        assert_eq!(find(Method::Post, "auth/signIn"), Some(&POST_AUTH_SIGNIN));
        assert!(find(Method::Get, "auth/signIn").is_none());
    }
}
