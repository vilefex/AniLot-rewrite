//! Значки интерфейса (Lucide, ISC). Все значки одного стиля: контур 2 px, скруглённые концы,
//! одинаковая сетка 24×24 — активная вкладка отличается только цветом и «таблеткой» под значком.
//!
//! * ПК: значки читаются через `AssetSource` (`Application::with_assets(Assets)`).
//! * Android / iOS: байты SVG передаются прямо в элемент, поэтому платформенному хосту
//!   (`platform/mobile`) ничего регистрировать не нужно.

use gpui::{prelude::*, px, svg, AssetSource, Hsla, Pixels, SharedString, Svg};
use std::borrow::Cow;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Home,
    Schedule,
    Search,
    Bookmarks,
    Downloads,
    Settings,
    Feed,
    Profile,
}

impl Icon {
    pub fn path(self) -> &'static str {
        match self {
            Icon::Home => "icons/home.svg",
            Icon::Schedule => "icons/schedule.svg",
            Icon::Search => "icons/search.svg",
            Icon::Bookmarks => "icons/bookmarks.svg",
            Icon::Downloads => "icons/downloads.svg",
            Icon::Settings => "icons/settings.svg",
            Icon::Feed => "icons/feed.svg",
            Icon::Profile => "icons/profile.svg",
        }
    }

    fn bytes(self) -> &'static [u8] {
        match self {
            Icon::Home => include_bytes!("../assets/icons/home.svg"),
            Icon::Schedule => include_bytes!("../assets/icons/schedule.svg"),
            Icon::Search => include_bytes!("../assets/icons/search.svg"),
            Icon::Bookmarks => include_bytes!("../assets/icons/bookmarks.svg"),
            Icon::Downloads => include_bytes!("../assets/icons/downloads.svg"),
            Icon::Settings => include_bytes!("../assets/icons/settings.svg"),
            Icon::Feed => include_bytes!("../assets/icons/feed.svg"),
            Icon::Profile => include_bytes!("../assets/icons/profile.svg"),
        }
    }

    const ALL: [Icon; 8] =
        [Icon::Home, Icon::Schedule, Icon::Search, Icon::Bookmarks, Icon::Downloads, Icon::Settings, Icon::Feed, Icon::Profile];
}

/// Нарисованный значок заданного размера и цвета.
pub fn icon(icon: Icon, size: Pixels, color: impl Into<Hsla>) -> Svg {
    #[cfg(any(target_os = "android", target_os = "ios"))]
    let el = svg().data(icon.bytes());
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    let el = svg().path(icon.path());
    el.size(size).flex_shrink_0().text_color(color)
}

/// Размер значков вкладок.
pub fn tab_icon_size() -> Pixels {
    px(24.)
}

/// Источник ресурсов для ПК.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        Ok(Icon::ALL.iter().find(|i| i.path() == path).map(|i| Cow::Borrowed(i.bytes())))
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(Icon::ALL.iter().filter(|i| i.path().starts_with(path)).map(|i| SharedString::from(i.path())).collect())
    }
}
