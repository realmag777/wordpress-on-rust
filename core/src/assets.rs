//! The asset pipeline (constitution 24.7): CSS and JS of the theme and of
//! plugins are declared in theme.json / plugin.json and printed by the core
//! only on the pages that need them, with versions in the URL; scripts are
//! deferred by default, fonts are preloaded. Minification and critical CSS
//! plugins hook into the `asset_tags` filter.

use crate::app::App;
use crate::config::AssetDecl;
use crate::util::html_escape as e;
use serde_json::json;

/// `?ver=` of an asset: the theme/plugin version plus a short hash of the file, so an edited file gets
/// a new URL (assets are cached for 30 days). Cached by modification time and size: pages do not re-read files.
pub fn ver(version: &str, file: &std::path::Path) -> String {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<HashMap<std::path::PathBuf, ((std::time::SystemTime, u64), String)>>> = OnceLock::new();
    let Ok(stamp) = std::fs::metadata(file).and_then(|m| Ok((m.modified()?, m.len()))) else { return version.to_string() };
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some((t, h)) = cache.lock().ok().and_then(|c| c.get(file).cloned()) {
        if t == stamp {
            return format!("{version}.{h}");
        }
    }
    let Ok(h) = crate::util::sha256_file(file) else { return version.to_string() };
    let h = h[..8].to_string();
    if let Ok(mut c) = cache.lock() {
        c.insert(file.to_path_buf(), (stamp, h.clone()));
    }
    format!("{version}.{h}")
}

fn wanted(a: &AssetDecl, template: &str) -> bool {
    a.pages.is_empty() || a.pages.iter().any(|p| p == "*" || template.trim_end_matches(".html") == p || template.trim_end_matches(".html").starts_with(&format!("{p}-")))
}

/// (url, decl) of every asset of a kind, theme first (parent before child), then plugins.
fn collect(app: &App, styles: bool) -> Vec<(String, AssetDecl)> {
    let site = app.site_url();
    let mut v = Vec::new();
    for t in app.themes.iter().rev() {
        let list = if styles { &t.assets.styles } else { &t.assets.scripts };
        for a in list {
            let src = a.src.trim_start_matches('/');
            v.push((format!("{site}/theme-assets/{}/{src}?ver={}", t.id, ver(&t.version, &app.paths.theme_dir(&t.id).join("assets").join(src))), a.clone()));
        }
    }
    let replaced: Vec<&String> = app.themes.iter().flat_map(|t| t.assets.replace_plugin_styles.iter()).collect();
    for m in &app.manifests {
        if styles && replaced.contains(&&m.id) {
            continue;
        }
        let list = if styles { &m.assets.styles } else { &m.assets.scripts };
        for a in list {
            let src = a.src.trim_start_matches('/');
            v.push((format!("{site}/plugin-assets/{}/{src}?ver={}", m.id, ver(&m.version, &app.paths.plugin_dir(&m.id).join("assets").join(src))), a.clone()));
        }
    }
    v
}

pub fn head_tags(app: &App, template: &str) -> String {
    let mut h = String::new();
    for t in app.themes.iter().rev() {
        for f in &t.assets.fonts {
            h.push_str(&format!(
                "<link rel=\"preload\" href=\"{}\" as=\"font\" type=\"font/woff2\" crossorigin>\n",
                e(&format!("{}/theme-assets/{}/{}?ver={}", app.site_url(), t.id, f.trim_start_matches('/'), ver(&t.version, &app.paths.theme_dir(&t.id).join("assets").join(f.trim_start_matches('/')))))
            ));
        }
    }
    for (url, a) in collect(app, true) {
        if wanted(&a, template) {
            h.push_str(&format!("<link rel=\"stylesheet\" id=\"{}-css\" href=\"{}\" media=\"{}\">\n", e(&a.handle), e(&url), e(a.media.as_deref().unwrap_or("all"))));
        }
    }
    crate::hooks::apply_filters_sync(app, "asset_tags", json!(h.clone()), &json!({"place": "head", "template": template})).ok().and_then(|v| v.as_str().map(sanitize_tags)).unwrap_or(h)
}

pub fn footer_tags(app: &App, template: &str) -> String {
    let mut h = String::new();
    for (url, a) in collect(app, false) {
        if wanted(&a, template) {
            let mode = match a.load.as_deref() {
                Some("async") => " async",
                Some("blocking") => "",
                _ => " defer",
            };
            h.push_str(&format!("<script id=\"{}-js\" src=\"{}\"{mode}></script>\n", e(&a.handle), e(&url)));
        }
    }
    crate::hooks::apply_filters_sync(app, "asset_tags", json!(h.clone()), &json!({"place": "footer", "template": template})).ok().and_then(|v| v.as_str().map(sanitize_tags)).unwrap_or(h)
}

/// Output of `asset_tags` filters: only <link ...> and external <script src=...></script>
/// lines survive (no inline code from plugins).
pub fn sanitize_tags(s: &str) -> String {
    let link = regex::Regex::new(r#"^<link\s+[^<>]*>$"#).unwrap();
    let script = regex::Regex::new(r#"^<script\s+[^<>]*src="[^"<>]+"[^<>]*></script>$"#).unwrap();
    s.lines()
        .map(str::trim)
        .filter(|l| (link.is_match(l) || script.is_match(l)) && !l.to_ascii_lowercase().contains(" on"))
        .map(|l| format!("{l}\n"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_follows_the_file() {
        let f = std::env::temp_dir().join(format!("bs-asset-{}.css", crate::util::random_hex(4)));
        std::fs::write(&f, "a{color:red}").unwrap();
        let v1 = ver("0.1.0", &f);
        assert!(v1.starts_with("0.1.0.") && v1.len() == "0.1.0.".len() + 8, "{v1}");
        assert_eq!(ver("0.1.0", &f), v1, "same file, same version");
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(&f, "a{color:blue}").unwrap();
        let v2 = ver("0.1.0", &f);
        let _ = std::fs::remove_file(&f);
        assert_ne!(v1, v2, "an edited file gets a new URL");
        assert_eq!(ver("0.1.0", std::path::Path::new("/no/such/file.css")), "0.1.0");
    }
}
