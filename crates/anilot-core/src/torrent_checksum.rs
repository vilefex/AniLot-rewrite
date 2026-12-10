//! Проверка контрольной суммы скачанного TorrServer (SHA-256).
//!
//! GitHub отдаёт у каждого файла релиза поле `digest` вида `sha256:<hex>`. Бинарник TorrServer запускается на машине
//! пользователя, поэтому перед установкой его хэш сверяется с этим значением. Несовпадение суммы — всегда ошибка;
//! если GitHub `digest` не вернул (старые релизы, лимит API), проверка пропускается ([`Checked::NoDigest`]), а при
//! `ANILOT_TORRSERVER_STRICT=1` отсутствие суммы тоже считается ошибкой.
//!
//! Подключение: сразу после скачивания бинарника, до записи на диск и `chmod +x`:
//!
//! ```ignore
//! torrent_checksum::verify_download(&http, None, "TorrServer-linux-amd64", &bytes)?;
//! ```

use crate::http::{Http, BROWSER_USER_AGENT};
use crate::{Error, Result};
use serde_json::Value;
use sha2::{Digest, Sha256};

const RELEASES: &str = "https://api.github.com/repos/YouROK/TorrServer/releases";

/// Результат проверки.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Checked {
    /// Сумма совпала с `digest` релиза.
    Verified,
    /// GitHub не сообщил `digest` для этого файла — проверить нечем.
    NoDigest,
}

/// SHA-256 в виде строчных hex-цифр.
pub fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

/// `sha256:ABCD…` → `abcd…`; другой алгоритм или неверная длина — `None`.
pub fn parse_digest(raw: &str) -> Option<String> {
    let hex = raw.trim().strip_prefix("sha256:")?.trim().to_ascii_lowercase();
    (hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit())).then_some(hex)
}

/// Поле `digest` файла `asset` из ответа GitHub API.
pub fn digest_from_release(release: &Value, asset: &str) -> Option<String> {
    let assets = release.get("assets")?.as_array()?;
    let found = assets.iter().find(|a| a.get("name").and_then(Value::as_str) == Some(asset))?;
    parse_digest(found.get("digest")?.as_str()?)
}

/// Ожидаемая сумма файла `asset` в релизе `tag` (`None` — последний релиз); `None` в ответе — GitHub суммы не дал.
pub fn fetch_digest(http: &Http, tag: Option<&str>, asset: &str) -> Option<String> {
    let url = match tag {
        Some(tag) => format!("{RELEASES}/tags/{tag}"),
        None => format!("{RELEASES}/latest"),
    };
    let headers = [("Accept", "application/vnd.github+json"), ("User-Agent", BROWSER_USER_AGENT)];
    let resp = http.get_retry(&url, &headers, 2).ok()?;
    if !resp.ok() {
        return None;
    }
    digest_from_release(&resp.json::<Value>().ok()?, asset)
}

/// Сверяет данные с ожидаемой суммой: несовпадение — ошибка, отсутствие суммы — [`Checked::NoDigest`].
pub fn verify(data: &[u8], expected: Option<&str>) -> Result<Checked> {
    let Some(expected) = expected else { return Ok(Checked::NoDigest) };
    let actual = sha256_hex(data);
    if actual.eq_ignore_ascii_case(expected.trim()) {
        Ok(Checked::Verified)
    } else {
        Err(Error::msg(format!("контрольная сумма TorrServer не совпала (ожидалась {expected}, получена {actual}), файл не установлен")))
    }
}

/// Проверка скачанного файла `asset` по `digest` с GitHub. `tag` — релиз, из которого он скачан (`None` — последний).
pub fn verify_download(http: &Http, tag: Option<&str>, asset: &str, data: &[u8]) -> Result<Checked> {
    let checked = verify(data, fetch_digest(http, tag, asset).as_deref())?;
    if checked == Checked::NoDigest && std::env::var("ANILOT_TORRSERVER_STRICT").is_ok_and(|v| v.trim() == "1") {
        return Err(Error::msg("GitHub не сообщил контрольную сумму TorrServer, а включён ANILOT_TORRSERVER_STRICT=1"));
    }
    Ok(checked)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    #[test]
    fn hashes_known_vector() {
        assert_eq!(sha256_hex(b"abc"), ABC);
    }

    #[test]
    fn digest_field_is_parsed() {
        assert_eq!(parse_digest(&format!("sha256:{}", ABC.to_uppercase())).as_deref(), Some(ABC));
        assert_eq!(parse_digest("sha1:abcd"), None);
        assert_eq!(parse_digest("sha256:abcd"), None);
    }

    #[test]
    fn digest_is_taken_from_the_matching_asset() {
        let release = json!({"assets": [
            {"name": "TorrServer-linux-arm64", "digest": "sha256:00"},
            {"name": "TorrServer-linux-amd64", "digest": format!("sha256:{ABC}")},
            {"name": "TorrServer-windows-amd64.exe"}
        ]});
        assert_eq!(digest_from_release(&release, "TorrServer-linux-amd64").as_deref(), Some(ABC));
        assert_eq!(digest_from_release(&release, "TorrServer-windows-amd64.exe"), None);
        assert_eq!(digest_from_release(&release, "missing"), None);
    }

    #[test]
    fn mismatch_is_an_error_and_missing_digest_is_not() {
        assert_eq!(verify(b"abc", Some(ABC)).unwrap(), Checked::Verified);
        assert!(verify(b"abd", Some(ABC)).is_err());
        assert_eq!(verify(b"abc", None).unwrap(), Checked::NoDigest);
    }
}
