//! Проверка последнего GitHub Release (порт `AniLotUpdateChecker`).
//! Только сообщает о новой версии и даёт ссылки — ничего не устанавливает.

use crate::http::Http;
use crate::{Error, Result};
use regex::Regex;
use serde_json::Value;

/// Репозиторий для проверки. Задаётся при сборке: `ANILOT_UPDATE_REPO=owner/name`.
pub fn update_repo() -> Option<&'static str> {
    option_env!("ANILOT_UPDATE_REPO").filter(|r| r.contains('/') && !r.contains("OWNER"))
}

#[derive(Clone, Debug)]
pub struct UpdateInfo {
    pub tag: String,
    pub name: String,
    pub notes: String,
    pub page_url: String,
    /// Прямая ссылка на файл под текущую платформу (если приложен к релизу).
    pub asset_url: Option<String>,
    pub asset_name: Option<String>,
    pub is_newer: bool,
}

/// «v1.2.3», «anilot-10», «AniLot 0.4» → [1,2,3], [10], [0,4]
pub fn parse_version(text: &str) -> Vec<u64> {
    let re = Regex::new(r"(\d+(?:\.\d+)*)").unwrap();
    re.captures(text)
        .map(|c| c[1].split('.').filter_map(|p| p.parse().ok()).collect())
        .unwrap_or_default()
}

pub fn is_newer(remote: &str, local: &str) -> bool {
    let (mut a, mut b) = (parse_version(remote), parse_version(local));
    let n = a.len().max(b.len());
    a.resize(n, 0);
    b.resize(n, 0);
    a > b
}

/// Ключевые слова файла релиза для текущей платформы.
pub fn platform_asset_hints() -> &'static [&'static str] {
    if cfg!(target_os = "windows") {
        &[".msi", "windows", ".exe"]
    } else if cfg!(target_os = "macos") {
        &[".dmg", "macos", "darwin"]
    } else if cfg!(target_os = "android") {
        &[".apk"]
    } else if cfg!(target_os = "ios") {
        &[".ipa"]
    } else {
        &[".appimage", "linux", ".deb", ".tar.gz"]
    }
}

pub fn check(http: &Http, repo: &str, current: &str) -> Result<UpdateInfo> {
    let url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let resp = http.get_retry(
        &url,
        &[("Accept", "application/vnd.github+json"), ("User-Agent", "AniLot-update-check")],
        2,
    )?;
    if resp.status == 404 {
        return Err(Error::msg("релизов пока нет"));
    }
    if !resp.ok() {
        return Err(Error::Status(resp.status));
    }
    let v: Value = resp.json()?;
    let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    let tag = s("tag_name");
    let hints = platform_asset_hints();
    let assets = v.get("assets").and_then(Value::as_array).cloned().unwrap_or_default();
    let asset = hints.iter().find_map(|hint| {
        assets.iter().find(|a| {
            a.get("name").and_then(Value::as_str).map(|n| n.to_lowercase().contains(hint)).unwrap_or(false)
        })
    });
    Ok(UpdateInfo {
        is_newer: is_newer(&tag, current),
        name: if s("name").is_empty() { tag.clone() } else { s("name") },
        tag,
        notes: s("body"),
        page_url: s("html_url"),
        asset_url: asset.and_then(|a| a.get("browser_download_url")).and_then(Value::as_str).map(str::to_string),
        asset_name: asset.and_then(|a| a.get("name")).and_then(Value::as_str).map(str::to_string),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions() {
        assert!(is_newer("v0.2.0", "0.1.9"));
        assert!(is_newer("anilot-11", "10"));
        assert!(!is_newer("v1.0", "1.0.0"));
        assert!(!is_newer("v0.1.0", "0.1.0"));
        assert!(is_newer("1.0.1", "1.0"));
    }
}
