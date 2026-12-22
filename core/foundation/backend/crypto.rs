use crate::{Error, Result, ensure};
use aes_gcm::{
    Aes256Gcm, KeyInit, Nonce,
    aead::{Aead, Payload},
};
use argon2::{
    Argon2,
    password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use std::{collections::HashSet, sync::LazyLock};
use subtle::ConstantTimeEq;
pub fn random<const N: usize>() -> Result<[u8; N]> {
    let mut out = [0; N];
    getrandom::fill(&mut out).map_err(|_| Error::new("entropy_unavailable", 500))?;
    Ok(out)
}
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
/// Whether `value` is `length` digits of hexadecimal as `hex` writes them, in lowercase.
pub fn is_hex(value: &str, length: usize) -> bool {
    value.len() == length
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
pub fn id(prefix: &str) -> Result<String> {
    Ok(format!("{prefix}_{}", hex(&random::<16>()?)))
}
/// A DSP's custom ID: eight lowercase letters and digits, the first a letter, with no `l`, `o`,
/// `0` or `1` to misread.
pub fn custom_id() -> Result<String> {
    const LETTERS: &[u8; 24] = b"abcdefghijkmnpqrstuvwxyz";
    const ALPHABET: &[u8; 32] = b"abcdefghijkmnpqrstuvwxyz23456789";
    let random = random::<8>()?;
    Ok(random
        .into_iter()
        .enumerate()
        .map(|(index, byte)| match index {
            0 => LETTERS[usize::from(byte) % LETTERS.len()],
            _ => ALPHABET[usize::from(byte & 31)],
        } as char)
        .collect())
}
pub fn token() -> Result<String> {
    Ok(B64.encode(random::<32>()?))
}
pub fn recovery_code() -> Result<String> {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789_.";
    let random = random::<16>()?;
    let mut code = String::with_capacity(19);
    for (index, byte) in random.into_iter().enumerate() {
        if index > 0 && index % 4 == 0 {
            code.push('-');
        }
        code.push(ALPHABET[usize::from(byte & 63)] as char);
    }
    Ok(code)
}
pub fn sha(value: impl AsRef<[u8]>) -> String {
    hex(&Sha256::digest(value))
}
/// BASE64URL(SHA-256(value)), as a PKCE S256 challenge is made (RFC 7636 §4.2).
pub fn s256(value: &str) -> String {
    B64.encode(Sha256::digest(value))
}
pub fn sign(key: &[u8], value: &str) -> String {
    B64.encode(hmac(key, value))
}
/// HMAC-SHA256 of `value` under `key`.
pub fn hmac(key: &[u8], value: &str) -> Vec<u8> {
    let mut mac =
        <Hmac<Sha256> as KeyInit>::new_from_slice(key).expect("HMAC supports any key length");
    mac.update(value.as_bytes());
    mac.finalize().into_bytes().to_vec()
}
pub fn equal(a: &str, b: &str) -> bool {
    bool::from(a.as_bytes().ct_eq(b.as_bytes()))
}
pub fn hash_password(value: &str) -> Result<String> {
    ensure(
        (15..=128).contains(&value.chars().count()) && !compromised_password(value),
        "invalid_password",
        400,
    )?;
    Argon2::default()
        .hash_password_with_salt(value.as_bytes(), &random::<16>()?)
        .map(|h| h.to_string())
        .map_err(|_| Error::new("password_failed", 500))
}
/// Common passwords of 15 characters or more, in lowercase, one a line: those of SecLists'
/// `xato-net-10-million-passwords-1000000.txt` (MIT, `COMMON-PASSWORDS-LICENSE.txt`), with the
/// few Dispatch refused before it. Kept local so password material, even a derived prefix,
/// never leaves Dispatch.
static COMMON_PASSWORDS: LazyLock<HashSet<&str>> =
    LazyLock::new(|| include_str!("common-passwords.txt").lines().collect());
fn compromised_password(value: &str) -> bool {
    let folded = value.trim().to_lowercase();
    COMMON_PASSWORDS.contains(folded.as_str()) || repeated(&folded)
}
/// Whether `value` is one short run over and over, as `aaaaaaaaaaaaaaa` or `abcabcabcabcabc`.
fn repeated(value: &str) -> bool {
    let chars: Vec<char> = value.chars().collect();
    (1..=chars.len() / 2).any(|run| chars[run..].iter().zip(&chars).all(|(a, b)| a == b))
}
pub fn check_password(value: &str, encoded: &str) -> bool {
    PasswordHash::new(encoded).is_ok_and(|h| {
        Argon2::default()
            .verify_password(value.as_bytes(), &h)
            .is_ok()
    })
}
pub fn encrypt(key: &[u8], binding: &str, value: &serde_json::Value) -> Result<String> {
    let nonce = random::<12>()?;
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| Error::new("invalid_key", 500))?;
    let body = serde_json::to_vec(value)?;
    let encrypted = cipher
        .encrypt(
            &Nonce::from(nonce),
            Payload {
                msg: &body,
                aad: binding.as_bytes(),
            },
        )
        .map_err(|_| Error::new("encryption_failed", 500))?;
    Ok(format!("{}.{}", B64.encode(nonce), B64.encode(encrypted)))
}
pub fn decrypt(key: &[u8], binding: &str, value: &str) -> Result<serde_json::Value> {
    let invalid = || Error::new("credentials_unavailable", 409);
    let (nonce, body) = value.split_once('.').ok_or_else(invalid)?;
    let nonce = Nonce::try_from(B64.decode(nonce).map_err(|_| invalid())?.as_slice())
        .map_err(|_| invalid())?;
    let body = B64.decode(body).map_err(|_| invalid())?;
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| invalid())?;
    let plain = cipher
        .decrypt(
            &nonce,
            Payload {
                msg: &body,
                aad: binding.as_bytes(),
            },
        )
        .map_err(|_| invalid())?;
    Ok(serde_json::from_slice(&plain)?)
}

#[cfg(test)]
#[path = "../tests/backend/crypto.rs"]
mod tests;
