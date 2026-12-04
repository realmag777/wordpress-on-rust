//! Small helpers shared by the core.

use rand::RngCore;
use sha2::{Digest, Sha256};

/// Current UTC time as "YYYY-MM-DD HH:MM:SS".
pub fn now() -> String {
    chrono::Utc::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

pub fn now_plus_secs(secs: i64) -> String {
    (chrono::Utc::now() + chrono::Duration::seconds(secs)).format("%Y-%m-%d %H:%M:%S").to_string()
}

pub fn now_minus_days(days: i64) -> String {
    (chrono::Utc::now() - chrono::Duration::days(days)).format("%Y-%m-%d %H:%M:%S").to_string()
}

pub fn parse_dt(s: &str) -> Option<chrono::NaiveDateTime> {
    chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S").ok()
}

/// Random token, hex encoded.
pub fn random_hex(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    rand::thread_rng().fill_bytes(&mut b);
    hex::encode(b)
}

pub fn sha256_hex(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

pub fn sha256_file(path: &std::path::Path) -> std::io::Result<String> {
    let bytes = std::fs::read(path)?;
    Ok(sha256_hex(&bytes))
}

/// WordPress-like `sanitize_title`: lowercase ASCII, dashes, transliterated Cyrillic.
pub fn slugify(s: &str) -> String {
    let mut out = String::new();
    for ch in s.trim().chars() {
        let lower: String = ch.to_lowercase().collect();
        for c in lower.chars() {
            let t = translit(c);
            if let Some(t) = t {
                out.push_str(t);
            } else if c.is_ascii_alphanumeric() {
                out.push(c);
            } else if c == '-' || c == '_' || c.is_whitespace() || c == '.' || c == '/' {
                out.push('-');
            }
        }
    }
    let mut collapsed = String::new();
    for c in out.chars() {
        if c == '-' && collapsed.ends_with('-') {
            continue;
        }
        collapsed.push(c);
    }
    let r = collapsed.trim_matches('-').to_string();
    if r.len() > 190 {
        r[..190].trim_end_matches('-').to_string()
    } else {
        r
    }
}

fn translit(c: char) -> Option<&'static str> {
    Some(match c {
        'а' => "a",
        'б' => "b",
        'в' => "v",
        'г' => "g",
        'д' => "d",
        'е' => "e",
        'ё' => "yo",
        'ж' => "zh",
        'з' => "z",
        'и' => "i",
        'й' => "j",
        'к' => "k",
        'л' => "l",
        'м' => "m",
        'н' => "n",
        'о' => "o",
        'п' => "p",
        'р' => "r",
        'с' => "s",
        'т' => "t",
        'у' => "u",
        'ф' => "f",
        'х' => "h",
        'ц' => "c",
        'ч' => "ch",
        'ш' => "sh",
        'щ' => "shh",
        'ъ' => "",
        'ы' => "y",
        'ь' => "",
        'э' => "e",
        'ю' => "yu",
        'я' => "ya",
        'і' => "i",
        'ї' => "yi",
        'є' => "ye",
        'ґ' => "g",
        'á' | 'à' | 'ä' | 'â' | 'ã' => "a",
        'é' | 'è' | 'ë' | 'ê' => "e",
        'í' | 'ì' | 'ï' | 'î' => "i",
        'ó' | 'ò' | 'ö' | 'ô' | 'õ' => "o",
        'ú' | 'ù' | 'ü' | 'û' => "u",
        'ñ' => "n",
        'ç' => "c",
        'ß' => "ss",
        'ł' => "l",
        'ś' => "s",
        'ż' | 'ź' => "z",
        'ć' => "c",
        'ń' => "n",
        'ę' => "e",
        'ą' => "a",
        _ => return None,
    })
}

pub fn html_escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#039;"),
            _ => o.push(c),
        }
    }
    o
}

/// Strips tags for excerpts and search snippets.
pub fn strip_tags(s: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// WordPress `wp_trim_words` (55 words by default).
pub fn trim_words(s: &str, n: usize, more: &str) -> String {
    let words: Vec<&str> = s.split_whitespace().collect();
    if words.len() <= n {
        return words.join(" ");
    }
    format!("{}{}", words[..n].join(" "), more)
}

/// WordPress `wpautop`: turns double line breaks into paragraphs.
pub fn autop(s: &str) -> String {
    let s = s.replace("\r\n", "\n");
    if s.trim().is_empty() {
        return String::new();
    }
    let block = regex::Regex::new(r"(?i)^\s*<(p|div|h[1-6]|ul|ol|li|blockquote|pre|table|figure|hr|section|article|aside|header|footer|form|iframe|img|dl)[\s>/]").unwrap();
    let mut out = String::new();
    for para in s.split("\n\n") {
        let p = para.trim();
        if p.is_empty() {
            continue;
        }
        if block.is_match(p) {
            out.push_str(p);
            out.push('\n');
        } else {
            out.push_str("<p>");
            out.push_str(&p.replace('\n', "<br />\n"));
            out.push_str("</p>\n");
        }
    }
    out
}

/// Glob match with a single `*` wildcard class (MCP profile patterns: "content.*").
pub fn glob_match(pattern: &str, name: &str) -> bool {
    if pattern == "*" {
        return true;
    }
    if let Some(prefix) = pattern.strip_suffix('*') {
        return name.starts_with(prefix);
    }
    pattern == name
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs() {
        assert_eq!(slugify("Hello, World!"), "hello-world");
        assert_eq!(slugify("Привет мир"), "privet-mir");
        assert_eq!(slugify("  --a__b--  "), "a-b");
    }

    #[test]
    fn autop_basic() {
        assert_eq!(autop("a\n\nb\nc"), "<p>a</p>\n<p>b<br />\nc</p>\n");
        assert_eq!(autop("<h2>x</h2>\n\ny"), "<h2>x</h2>\n<p>y</p>\n");
    }

    #[test]
    fn globs() {
        assert!(glob_match("content.*", "content.create"));
        assert!(!glob_match("content.*", "media.upload"));
        assert!(glob_match("media.upload", "media.upload"));
    }
}
