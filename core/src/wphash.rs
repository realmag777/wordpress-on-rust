//! WordPress password hashes, so users of an implemented WordPress site log in
//! with their old passwords (constitution 11.1). Verification only; new
//! hashes are always argon2.

use base64::Engine;
use hmac::{Hmac, Mac};
use md5::{Digest, Md5};
use sha2::Sha384;

const ITOA64: &[u8] = b"./0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

pub fn verify(pw: &str, hash: &str) -> bool {
    if let Some(rest) = hash.strip_prefix("$wp") {
        // WordPress 6.8+: bcrypt over base64(HMAC-SHA384(password, "wp-sha384")).
        let Ok(mut mac) = Hmac::<Sha384>::new_from_slice(b"wp-sha384") else { return false };
        mac.update(pw.as_bytes());
        let pre = base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes());
        return bcrypt::verify(pre, rest).unwrap_or(false);
    }
    if hash.starts_with("$2y$") || hash.starts_with("$2a$") || hash.starts_with("$2b$") {
        return bcrypt::verify(pw, hash).unwrap_or(false);
    }
    if hash.starts_with("$P$") || hash.starts_with("$H$") {
        return phpass(pw, hash).map(|h| constant_eq(h.as_bytes(), hash.as_bytes())).unwrap_or(false);
    }
    if hash.len() == 32 && hash.chars().all(|c| c.is_ascii_hexdigit()) {
        return constant_eq(hex::encode(Md5::digest(pw.as_bytes())).as_bytes(), hash.to_ascii_lowercase().as_bytes());
    }
    false
}

fn constant_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Portable phpass (crypt_private) as used by WordPress before 6.8.
fn phpass(pw: &str, setting: &str) -> Option<String> {
    let s = setting.as_bytes();
    if s.len() < 12 {
        return None;
    }
    let count_log2 = ITOA64.iter().position(|c| *c == s[3])?;
    if !(7..=30).contains(&count_log2) {
        return None;
    }
    let salt = &setting[4..12];
    let mut h = Md5::digest([salt.as_bytes(), pw.as_bytes()].concat()).to_vec();
    for _ in 0..(1u64 << count_log2) {
        h = Md5::digest([h.as_slice(), pw.as_bytes()].concat()).to_vec();
    }
    Some(format!("{}{}", &setting[..12], encode64(&h, 16)))
}

fn encode64(input: &[u8], count: usize) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < count {
        let mut value = input[i] as u32;
        i += 1;
        out.push(ITOA64[(value & 0x3f) as usize] as char);
        if i < count {
            value |= (input[i] as u32) << 8;
        }
        out.push(ITOA64[((value >> 6) & 0x3f) as usize] as char);
        if i >= count {
            break;
        }
        i += 1;
        if i < count {
            value |= (input[i] as u32) << 16;
        }
        out.push(ITOA64[((value >> 12) & 0x3f) as usize] as char);
        if i >= count {
            break;
        }
        i += 1;
        out.push(ITOA64[((value >> 18) & 0x3f) as usize] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phpass_known_vector() {
        // Hash of "test" produced by WordPress' PasswordHash(8, true).
        assert!(verify("test", "$P$BQsias9kbEW4JXxEvZM0XpV1PrqYbC."), "phpass vector");
        assert!(!verify("wrong", "$P$BQsias9kbEW4JXxEvZM0XpV1PrqYbC."));
    }

    #[test]
    fn md5_legacy() {
        assert!(verify("password", "5f4dcc3b5aa765d61d8327deb882cf99"));
    }

    #[test]
    fn wp68_real_vector() {
        // wp_hash_password("secret") from WordPress 7.1.3.
        assert!(verify("secret", "$wp$2y$12$gMW/RR/4CIHk05X/Yj8TCOcgveYLtGPLdrOFUSml.7ULUUQqRbcNu"));
    }

    #[test]
    fn wp68_bcrypt() {
        let mut mac = Hmac::<Sha384>::new_from_slice(b"wp-sha384").unwrap();
        mac.update(b"secret");
        let pre = base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes());
        let h = format!("$wp{}", bcrypt::hash(pre, 4).unwrap());
        assert!(verify("secret", &h));
        assert!(!verify("nope", &h));
    }
}
