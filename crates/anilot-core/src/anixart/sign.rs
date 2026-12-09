//! Заголовки мобильного клиента Anixart 11.
//!
//! Сервер ждёт от клиента `User-Agent` с версией приложения, одноразовую подпись `Sign`,
//! пустой `X-Media-Session`, `X-Codec-Profile` и (необязательно) `API-Version`.
//! Алгоритм `Sign` повторяет схему мобильного клиента из публичных исследований (проект anix-desktop, ветка 10.x);
//! для 11-й ветки в нём меняются только версия приложения и её код.
//!
//! Версию можно переопределить без пересборки переменными окружения:
//!
//! * `ANILOT_ANIXART_VERSION_NAME` — имя версии в User-Agent, например `11 BETA 3`;
//! * `ANILOT_ANIXART_VERSION_CODE` — код сборки, например `26111702` (входит в `Sign` и в User-Agent);
//! * `ANILOT_ANIXART_BETA` — `1` или `0`: параметр `is_beta` для `/config/toggles`;
//! * `ANILOT_ANIXART_API_VERSION` — `1`, `2`, `v2`…; пустое значение или `off` — не отправлять `API-Version`.

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const PACKAGE_NAME: &str = "com.swiftsoft.anixartd";
/// MD5 отпечатка сертификата официального клиента (входит в `Sign`).
pub const SIGNATURE_MD5: &str = "9aa5c7af74e8cd70c86f7f9587bde23d";
/// Версия приложения по умолчанию: Anixart 11 BETA 3 (`versionName` из манифеста).
pub const VERSION_NAME: &str = "11 BETA 3";
/// Код сборки 11 BETA 3. Совпадает с `lastVersionCode` бета-ветки в `/config/toggles?is_beta=true`.
pub const VERSION_CODE: u32 = 26111702;
pub const IS_BETA: bool = true;
pub const SDK_INT: u32 = 34;
/// Часть User-Agent с описанием устройства.
pub const DEVICE: &str = "Android 14; SDK 34; x86_64; OnePlus NE2210; ru";
/// Версия API по умолчанию — формат ответов, который разбирает AniLot.
pub const API_VERSION: &str = "v1";
/// Битовая маска состояния баннера в `X-Codec-Profile` (в приложении по умолчанию 128).
const AD_STATE: u64 = 128;

const ALNUM: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";

struct Config {
    version_name: String,
    version_code: u32,
    is_beta: bool,
    api_version: Option<String>,
    /// Версия задана через окружение: User-Agent собирается заново, а не берётся из `ANIXART_USER_AGENT`.
    overridden: bool,
}

fn env_var(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|v| v.trim().to_string())
}

fn normalize_api_version(v: &str) -> Option<String> {
    let v = v.trim().to_ascii_lowercase();
    if matches!(v.as_str(), "" | "0" | "off" | "none") {
        None
    } else if v.starts_with('v') {
        Some(v)
    } else {
        Some(format!("v{v}"))
    }
}

fn config() -> &'static Config {
    static CONFIG: OnceLock<Config> = OnceLock::new();
    CONFIG.get_or_init(|| {
        let name = env_var("ANILOT_ANIXART_VERSION_NAME").filter(|v| !v.is_empty());
        let code = env_var("ANILOT_ANIXART_VERSION_CODE").and_then(|v| v.parse::<u32>().ok());
        let beta = env_var("ANILOT_ANIXART_BETA")
            .map(|v| matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "yes"));
        let api_version = match env_var("ANILOT_ANIXART_API_VERSION") {
            None => Some(API_VERSION.to_string()),
            Some(v) => normalize_api_version(&v),
        };
        Config {
            overridden: name.is_some() || code.is_some(),
            version_name: name.unwrap_or_else(|| VERSION_NAME.to_string()),
            version_code: code.unwrap_or(VERSION_CODE),
            is_beta: beta.unwrap_or(IS_BETA),
            api_version,
        }
    })
}

/// Код сборки, под который подписываются запросы.
pub fn version_code() -> u32 {
    config().version_code
}

/// Значение параметра `is_beta` для `/config/toggles` и `/config/urls`.
pub fn is_beta() -> bool {
    config().is_beta
}

/// Версия API для заголовка `API-Version` (`None` — заголовок не отправляется).
pub fn api_version() -> Option<&'static str> {
    config().api_version.as_deref()
}

pub fn user_agent_for(name: &str, code: u32) -> String {
    format!("AnixartApp/{name}-{code} ({DEVICE})")
}

/// User-Agent запросов к API: `default_ua` (константа из `http.rs`), если версия не переопределена окружением.
pub fn user_agent(default_ua: &str) -> String {
    let c = config();
    if c.overridden {
        user_agent_for(&c.version_name, c.version_code)
    } else {
        default_ua.to_string()
    }
}

fn now() -> Duration {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default()
}

// ───────────────────────── X-Codec-Profile ─────────────────────────

static CODEC_PROFILE: Mutex<Option<String>> = Mutex::new(None);

/// Запоминает `codecProfile` из `/config/toggles` (`None` или пустая строка — сбросить).
pub fn set_codec_profile(profile: Option<&str>) {
    let value = profile.map(str::trim).filter(|p| !p.is_empty()).map(str::to_string);
    if let Ok(mut g) = CODEC_PROFILE.lock() {
        *g = value;
    }
}

fn codec_profile() -> Option<String> {
    CODEC_PROFILE.lock().ok().and_then(|g| g.clone())
}

/// Значение `X-Codec-Profile`: `major.minor.patch`, зависящие от минуты, плюс профиль с сервера, если он есть.
pub fn codec_profile_value(profile: Option<&str>, now_ms: u64) -> String {
    let i = AD_STATE;
    let t = (now_ms / 60_000) & 63;
    let x = i ^ t;
    let base = format!("{}.{}.{}", (x >> 3) + 2, x & 7, (t * 7 + i * 13 + 90) & 255);
    match profile {
        Some(p) => format!("{base}.{p}"),
        None => base,
    }
}

// ───────────────────────── Sign ─────────────────────────

fn rnd(n: u32) -> u32 {
    let mut buf = [0u8; 4];
    let r = if getrandom::fill(&mut buf).is_ok() {
        u32::from_le_bytes(buf)
    } else {
        now().subsec_nanos().wrapping_mul(2_654_435_761)
    };
    r % n
}

/// Случайное число из диапазона `from..=to`.
fn rand_range(from: u32, to: u32) -> u32 {
    from + rnd(to - from + 1)
}

fn random_string(n: usize) -> String {
    (0..n).map(|_| ALNUM[rnd(ALNUM.len() as u32) as usize] as char).collect()
}

/// Набор кодов символов: диапазоны (включительно) и отдельные значения.
fn codes(ranges: &[(u8, u8)], extra: &[u8]) -> Vec<u8> {
    let mut out: Vec<u8> = ranges.iter().flat_map(|&(a, b)| a..=b).collect();
    out.extend_from_slice(extra);
    out
}

fn pick(n: usize, set: &[u8]) -> String {
    (0..n).map(|_| set[rnd(set.len() as u32) as usize] as char).collect()
}

fn reverse(s: &str) -> String {
    s.chars().rev().collect()
}

/// Сдвигает каждую цифру назад на `k` по кругу (`0` - 1 = `9`).
fn digit_shift(k: u32, s: &str) -> String {
    s.chars()
        .map(|ch| {
            if ch.is_ascii_digit() {
                let mut c = ch as i32 - k as i32;
                if c < 48 {
                    c += 10;
                }
                c as u8 as char
            } else {
                ch
            }
        })
        .collect()
}

/// Шифр Цезаря для латинских букв.
fn caesar(k: u32, s: &str) -> String {
    let m = (k % 26) as u8;
    if m == 0 {
        return s.to_string();
    }
    s.chars()
        .map(|ch| match ch {
            'A'..='Z' => (((ch as u8 - b'A' + m) % 26) + b'A') as char,
            'a'..='z' => (((ch as u8 - b'a' + m) % 26) + b'a') as char,
            _ => ch,
        })
        .collect()
}

fn digit_count(s: &str) -> u32 {
    s.chars().filter(char::is_ascii_digit).count() as u32
}

fn b64(s: &str) -> String {
    STANDARD.encode(s.as_bytes())
}

/// Одноразовая подпись запроса для текущей версии приложения.
pub fn sign() -> String {
    sign_at(version_code(), SDK_INT, now().as_secs())
}

/// Подпись для заданных кода версии, SDK и времени (секунды Unix).
pub fn sign_at(version_code: u32, sdk_int: u32, unix_secs: u64) -> String {
    let a = random_string(4);
    let b = random_string(8);
    let k = rand_range(1, 9);
    let p1 = pick(6, &codes(&[(65, 70), (117, 122), (48, 50)], &[43, 33, 38, 60, 41]));

    // «1» + перевёрнутые секунды Unix + последние 4 цифры кода версии.
    let vc = version_code.to_string();
    let tail = |n: usize| -> i64 { vc[vc.len().saturating_sub(n)..].parse().unwrap_or(0) };
    let str4: u64 = format!("1{}", reverse(&unix_secs.to_string())).parse().unwrap_or(0);
    let ts = (str4 + tail(4) as u64).to_string();

    let mix = codes(&[(78, 90), (97, 109), (53, 57)], &[43, 33, 38, 60, 41]);
    let mut mixed = String::new();
    for d in ts.chars() {
        mixed.push(d);
        mixed.push_str(&pick(1, &mix));
    }
    let p2 = pick(7, &codes(&[(71, 76), (111, 116), (51, 52)], &[63, 94, 40, 46, 47]));
    let p3 = pick(4, &codes(&[(77, 82), (105, 110), (53, 54)], &[36, 92, 37, 125, 64]));
    let n1 = [99i64, 74, 49][rnd(3) as usize] - tail(2);
    let p4 = pick(7, &codes(&[(83, 90), (97, 104), (55, 57)], &[43, 93, 62, 123, 63]));
    let r = rand_range(10, 27);
    let str5 = format!("{p1}{mixed}{p2}{p3}{n1}{p4}{}{r}", sdk_int % 10);

    let rs = r.to_string().into_bytes();
    let first = (rs[0] - b'0') as u32;
    let last = (rs[rs.len() - 1] - b'0') as u32;
    let i5 = first + last;
    let body = if first == 1 {
        format!(
            "{}{last}{}{}",
            b64(&caesar(last, &digit_shift(i5 - 1, &str5))),
            pick(2, &codes(&[(49, 53)], &[43, 37, 60, 38, 63])),
            pick(1, &[38, 123, 93, 35, 64]),
        )
    } else {
        format!(
            "{}{last}{}{}",
            caesar(last, &digit_shift(i5, &b64(&str5))),
            pick(2, &codes(&[(54, 57)], &[33, 94, 62, 126, 47])),
            pick(1, &[37, 125, 91, 36, 94]),
        )
    };

    let sig_part = caesar(digit_count(&a) + 1, &reverse(SIGNATURE_MD5));
    let pkg_part = caesar(digit_count(&b) + 2, PACKAGE_NAME);
    let packed = digit_shift(k, &b64(&format!("{a}{body}{sig_part}{pkg_part}{b}")));
    format!("{packed}{k}{}", random_string(7))
}

/// Полный набор заголовков одного запроса к API.
///
/// `X-Media-Session` приложение отправляет пустым, а `API-Version` — только если версия задана.
pub fn api_headers(default_ua: &str) -> Vec<(&'static str, String)> {
    let mut headers = vec![
        ("User-Agent", user_agent(default_ua)),
        ("Accept", "application/json".to_string()),
        ("Sign", sign()),
        ("X-Media-Session", String::new()),
        ("X-Codec-Profile", codec_profile_value(codec_profile().as_deref(), now().as_millis() as u64)),
    ];
    if let Some(v) = api_version() {
        headers.push(("API-Version", v.to_string()));
    }
    headers
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Обратная операция к `digit_shift`.
    fn unshift(k: u32, s: &str) -> String {
        s.chars()
            .map(|ch| {
                if ch.is_ascii_digit() {
                    let mut c = ch as u32 + k;
                    if c > 57 {
                        c -= 10;
                    }
                    char::from_u32(c).unwrap()
                } else {
                    ch
                }
            })
            .collect()
    }

    #[test]
    fn user_agent_const_matches_version() {
        assert_eq!(crate::http::ANIXART_USER_AGENT, user_agent_for(VERSION_NAME, VERSION_CODE));
    }

    #[test]
    fn primitives_match_reference_values() {
        assert_eq!(caesar(1, "Az-9"), "Ba-9");
        assert_eq!(caesar(26, "abc"), "abc");
        assert_eq!(digit_shift(3, "a109"), "a876");
        assert_eq!(reverse("1234"), "4321");
        assert_eq!(digit_count("a1b22"), 3);
    }

    #[test]
    fn sign_has_expected_structure() {
        for secs in [0u64, 1_800_000_000, 1_999_999_999] {
            for _ in 0..200 {
                let s = sign_at(VERSION_CODE, SDK_INT, secs);
                assert!(
                    s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=')),
                    "в подписи недопустимые символы: {s}"
                );
                // Хвост подписи: цифра k и 7 случайных символов.
                let (body, tail) = s.split_at(s.len() - 8);
                let k = tail.chars().next().unwrap().to_digit(10).unwrap();
                assert!((1..=9).contains(&k));
                let decoded = String::from_utf8(STANDARD.decode(unshift(k, body)).unwrap()).unwrap();
                let (head, b) = decoded.split_at(decoded.len() - 8);
                let pkg = caesar(digit_count(b) + 2, PACKAGE_NAME);
                assert!(head.ends_with(&pkg));
                let a = &head[..4];
                let sig = caesar(digit_count(a) + 1, &reverse(SIGNATURE_MD5));
                assert!(head[4..].contains(&sig));
            }
        }
    }

    #[test]
    fn codec_profile_header_format() {
        assert_eq!(codec_profile_value(None, 0), "18.0.218");
        assert_eq!(codec_profile_value(None, 60_000), "18.1.225");
        assert_eq!(codec_profile_value(Some("abc"), 0), "18.0.218.abc");
    }

    #[test]
    fn api_version_is_normalized() {
        assert_eq!(normalize_api_version("2").as_deref(), Some("v2"));
        assert_eq!(normalize_api_version("V1").as_deref(), Some("v1"));
        assert_eq!(normalize_api_version("off"), None);
        assert_eq!(normalize_api_version(""), None);
    }
}
