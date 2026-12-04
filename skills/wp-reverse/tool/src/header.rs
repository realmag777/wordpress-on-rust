//! WordPress file headers: plugin main file, theme style.css and readme.txt.

use serde_json::{Map, Value};

pub const PLUGIN_KEYS: &[(&str, &str)] = &[
    ("Plugin Name", "name"),
    ("Plugin URI", "uri"),
    ("Description", "description"),
    ("Version", "version"),
    ("Requires at least", "requires_wp"),
    ("Tested up to", "tested_wp"),
    ("Requires PHP", "requires_php"),
    ("Author", "author"),
    ("Author URI", "author_uri"),
    ("Text Domain", "text_domain"),
    ("Domain Path", "domain_path"),
    ("License", "license"),
    ("Network", "network"),
    ("Update URI", "update_uri"),
    ("Requires Plugins", "requires_plugins"),
    ("WC requires at least", "wc_requires"),
    ("WC tested up to", "wc_tested"),
];

pub const THEME_KEYS: &[(&str, &str)] = &[
    ("Theme Name", "name"),
    ("Theme URI", "uri"),
    ("Description", "description"),
    ("Version", "version"),
    ("Requires at least", "requires_wp"),
    ("Tested up to", "tested_wp"),
    ("Requires PHP", "requires_php"),
    ("Author", "author"),
    ("Author URI", "author_uri"),
    ("Text Domain", "text_domain"),
    ("Domain Path", "domain_path"),
    ("Template", "parent_theme"),
    ("Tags", "tags"),
    ("License", "license"),
];

/// Reads `Key: value` header lines from the first 8 KB, like WordPress `get_file_data()`.
pub fn parse(data: &[u8], keys: &[(&str, &str)]) -> Map<String, Value> {
    let head = &data[..data.len().min(8192)];
    let text = String::from_utf8_lossy(head).replace('\r', "\n");
    let mut out = Map::new();
    for (label, key) in keys {
        for line in text.lines() {
            let l = line.trim_start().trim_start_matches(['*', '#', '@', '/']).trim_start();
            if let Some(rest) = l.strip_prefix(label) {
                let rest = rest.trim_start();
                if let Some(v) = rest.strip_prefix(':') {
                    let v = v.trim().trim_end_matches("*/").trim();
                    if !v.is_empty() {
                        out.insert((*key).to_string(), Value::String(v.to_string()));
                        break;
                    }
                }
            }
        }
    }
    out
}

/// readme.txt: `=== Name ===` plus the standard fields.
pub fn parse_readme(data: &[u8]) -> Map<String, Value> {
    let text = String::from_utf8_lossy(&data[..data.len().min(16384)]).to_string();
    let mut out = parse(
        text.as_bytes(),
        &[
            ("Contributors", "contributors"),
            ("Tags", "tags"),
            ("Requires at least", "requires_wp"),
            ("Tested up to", "tested_wp"),
            ("Requires PHP", "requires_php"),
            ("Stable tag", "stable_tag"),
            ("License", "license"),
        ],
    );
    if let Some(first) = text.lines().find(|l| l.trim_start().starts_with("===")) {
        let name = first.trim().trim_matches('=').trim();
        if !name.is_empty() {
            out.insert("name".into(), Value::String(name.to_string()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_header() {
        let src = b"<?php\n/*\n * Plugin Name: Demo Plugin\n * Version: 1.2.3\n * Requires at least: 6.0\n * Text Domain: demo\n */";
        let h = parse(src, PLUGIN_KEYS);
        assert_eq!(h["name"], "Demo Plugin");
        assert_eq!(h["version"], "1.2.3");
        assert_eq!(h["requires_wp"], "6.0");
        assert_eq!(h["text_domain"], "demo");
    }
}
