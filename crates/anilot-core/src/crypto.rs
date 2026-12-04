//! Шифрование секретов, которые приходится хранить на устройстве (запомненные пароли).
//!
//! * Алгоритм — **AES-256-GCM** (шифрование с проверкой целостности): подмена или порча
//!   шифротекста обнаруживается и приводит к ошибке расшифровки, а не к «мусорному» паролю.
//! * Для каждой записи берётся новый случайный 96-битный nonce.
//! * Ключ — 256 случайных бит, они создаются при первом запуске и лежат **отдельным файлом**
//!   `secret.key` рядом с `store.json` (права `0600` на Unix). `store.json` без этого файла
//!   бесполезен: пароль из него в одиночку не расшифровать.
//! * Формат строки: `v2:` + base64(nonce ‖ шифротекст ‖ тег).
//!
//! Это защита «на диске»: она не спасает от вредоносной программы с доступом ко всему каталогу
//! данных приложения (там же лежит ключ). Для этого нужен системный Keychain / Keystore.

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;

/// Префикс текущего формата. Строки без него — старая XOR-обфускация (см. `settings`).
pub const PREFIX: &str = "v2:";
pub const KEY_LEN: usize = 32;
const NONCE_LEN: usize = 12;
/// Привязка шифротекста к назначению: пароль нельзя «пересадить» в другое поле.
const AAD: &[u8] = b"AniLot/saved-login/v2";

pub type Key = [u8; KEY_LEN];

/// Случайные байты из системного генератора. `None`, если ОС его не дала.
pub fn random_bytes<const N: usize>() -> Option<[u8; N]> {
    let mut buf = [0u8; N];
    getrandom::fill(&mut buf).ok()?;
    Some(buf)
}

pub fn new_key() -> Option<Key> {
    random_bytes::<KEY_LEN>()
}

/// Шифрует строку; результат пригоден для хранения в JSON.
pub fn encrypt(key: &Key, plain: &str) -> Option<String> {
    let cipher = Aes256Gcm::new_from_slice(key).ok()?;
    let nonce_bytes = random_bytes::<NONCE_LEN>()?;
    let sealed = cipher.encrypt(&Nonce::from(nonce_bytes), Payload { msg: plain.as_bytes(), aad: AAD }).ok()?;
    let mut blob = Vec::with_capacity(NONCE_LEN + sealed.len());
    blob.extend_from_slice(&nonce_bytes);
    blob.extend_from_slice(&sealed);
    Some(format!("{PREFIX}{}", base64::engine::general_purpose::STANDARD.encode(blob)))
}

/// Расшифровывает строку формата `v2:…`. `None` — другой формат, чужой ключ или повреждённые данные.
pub fn decrypt(key: &Key, text: &str) -> Option<String> {
    let body = text.strip_prefix(PREFIX)?;
    let blob = base64::engine::general_purpose::STANDARD.decode(body).ok()?;
    if blob.len() <= NONCE_LEN {
        return None;
    }
    let (nonce_bytes, sealed) = blob.split_at(NONCE_LEN);
    let mut nonce_arr = [0u8; NONCE_LEN];
    nonce_arr.copy_from_slice(nonce_bytes);
    let cipher = Aes256Gcm::new_from_slice(key).ok()?;
    let plain = cipher.decrypt(&Nonce::from(nonce_arr), Payload { msg: sealed, aad: AAD }).ok()?;
    String::from_utf8(plain).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_randomized() {
        let key = new_key().unwrap();
        let a = encrypt(&key, "p@ss вордЪ").unwrap();
        let b = encrypt(&key, "p@ss вордЪ").unwrap();
        assert!(a.starts_with(PREFIX));
        assert_ne!(a, b, "nonce должен быть новым каждый раз");
        assert!(!a.contains("p@ss"));
        assert_eq!(decrypt(&key, &a).as_deref(), Some("p@ss вордЪ"));
    }

    #[test]
    fn wrong_key_or_tampering_fails() {
        let key = new_key().unwrap();
        let other = new_key().unwrap();
        let text = encrypt(&key, "secret").unwrap();
        assert!(decrypt(&other, &text).is_none());
        // портим середину шифротекста → тег не сойдётся
        let body = text.strip_prefix(PREFIX).unwrap();
        let mut raw = base64::engine::general_purpose::STANDARD.decode(body).unwrap();
        let i = raw.len() - 1;
        raw[i] ^= 0x01;
        let broken = format!("{PREFIX}{}", base64::engine::general_purpose::STANDARD.encode(raw));
        assert!(decrypt(&key, &broken).is_none());
        assert!(decrypt(&key, "plain-text").is_none());
        assert!(decrypt(&key, "v2:").is_none());
    }
}
