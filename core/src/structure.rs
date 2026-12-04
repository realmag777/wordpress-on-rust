//! Content types and taxonomies created for the site itself (system.json `content_types`,
//! `taxonomies`, owner "site"): validation, saving, deleting. The registry is built at start,
//! so a change is applied by a graceful restart of the worker (a few seconds, no rebuild).

use crate::app::App;
use crate::config::{ContentTypeDecl, TaxonomyDecl};
use anyhow::{bail, Result};
use serde_json::{json, Value as Json};

/// Names WordPress reserves for query variables and its own objects, plus WP Rust's paths.
const RESERVED: &[&str] = &[
    "attachment", "attachment_id", "author", "author_name", "calendar", "cat", "category", "category_name", "comments_per_page", "cpage", "day", "debug", "error",
    "exact", "feed", "fields", "hour", "link_category", "m", "minute", "monthnum", "more", "name", "nav_menu", "nav_menu_item", "nonce", "nopaging", "offset", "order",
    "orderby", "p", "page", "page_id", "paged", "pagename", "pb", "perm", "post", "post_format", "post_mime_type", "post_status", "post_tag", "post_type", "posts",
    "posts_per_page", "preview", "revision", "robots", "s", "search", "second", "sentence", "static", "subpost", "tag", "tag_id", "taxonomy", "tb", "term", "theme",
    "type", "w", "year", "admin", "login", "logout", "customer-login", "customer-logout", "uploads", "api", "mcp", "comment", "comments", "user", "users", "media", "sitemap", "currency", "lang",
];

fn check_id(id: &str, max: usize) -> Result<()> {
    let ok = id.len() >= 2 && id.len() <= max && id.starts_with(|c: char| c.is_ascii_lowercase()) && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if !ok {
        bail!("the key must be 2-{max} characters: lowercase latin letters, digits and _, starting with a letter");
    }
    if RESERVED.contains(&id) {
        bail!("'{id}' is a reserved name, choose another key");
    }
    Ok(())
}

fn check_slug(slug: &str) -> Result<()> {
    let ok = !slug.is_empty() && slug.len() <= 64 && slug.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') && !slug.starts_with('-');
    if !ok {
        bail!("the URL slug must be lowercase latin letters, digits and hyphens");
    }
    if RESERVED.contains(&slug) {
        bail!("the URL slug '{slug}' is reserved");
    }
    Ok(())
}

/// URL slugs already used by other types and taxonomies (registry and system.json).
fn slug_taken(app: &App, slug: &str, except_type: Option<&str>, except_tax: Option<&str>) -> Option<String> {
    let cfg = app.cfg();
    for t in app.reg.types.values().filter(|t| Some(t.id.as_str()) != except_type && t.public) {
        if t.rewrite_slug == slug && t.id != "page" && t.id != "post" {
            return Some(format!("content type '{}'", t.id));
        }
    }
    for t in cfg.content_types.iter().filter(|t| Some(t.id.as_str()) != except_type) {
        if t.rewrite_slug.as_deref().unwrap_or(&t.id) == slug {
            return Some(format!("content type '{}'", t.id));
        }
    }
    for t in app.reg.taxonomies.values().filter(|t| Some(t.id.as_str()) != except_tax) {
        if t.rewrite_slug == slug {
            return Some(format!("taxonomy '{}'", t.id));
        }
    }
    for t in cfg.taxonomies.iter().filter(|t| Some(t.id.as_str()) != except_tax) {
        if t.rewrite_slug.as_deref().unwrap_or(&t.id) == slug {
            return Some(format!("taxonomy '{}'", t.id));
        }
    }
    None
}

/// Keys that start with a plugin taxonomy pattern ("pa_") belong to that plugin.
fn pattern_prefix(app: &App, id: &str) -> Option<String> {
    app.plugins().list.iter().find(|p| p.manifest.taxonomy_patterns.iter().any(|pt| id.starts_with(&pt.prefix))).map(|p| p.id.clone())
}

fn type_exists(app: &App, id: &str) -> bool {
    app.reg.types.contains_key(id) || app.cfg().content_types.iter().any(|t| t.id == id)
}

fn taxonomy_exists(app: &App, id: &str) -> bool {
    app.reg.taxonomies.contains_key(id) || app.cfg().taxonomies.iter().any(|t| t.id == id)
}

/// Owner of a type: "core", "theme:x", a plugin id, "site", or None when unknown.
pub fn type_owner(app: &App, id: &str) -> Option<String> {
    if app.cfg().content_types.iter().any(|t| t.id == id) {
        return Some("site".into());
    }
    app.reg.types.get(id).map(|t| t.owner.clone())
}

pub fn taxonomy_owner(app: &App, id: &str) -> Option<String> {
    if app.cfg().taxonomies.iter().any(|t| t.id == id) {
        return Some("site".into());
    }
    app.reg.taxonomies.get(id).map(|t| t.owner.clone())
}

/// Creates or changes a site content type. `is_new` refuses an id that already exists.
pub fn save_type(app: &App, mut d: ContentTypeDecl, is_new: bool) -> Result<()> {
    d.id = d.id.trim().to_string();
    d.label = d.label.trim().to_string();
    check_id(&d.id, 32)?;
    if let Some(owner) = pattern_prefix(app, &d.id) {
        bail!("keys like '{}' are reserved by the plugin '{owner}'", d.id);
    }
    if d.label.is_empty() {
        bail!("the plural label is required");
    }
    match type_owner(app, &d.id) {
        Some(o) if is_new || o != "site" => bail!("content type '{}' already exists (registered by {o})", d.id),
        None if !is_new => bail!("content type '{}' does not exist", d.id),
        _ => {}
    }
    if taxonomy_exists(app, &d.id) {
        bail!("'{}' is already the key of a taxonomy", d.id);
    }
    let slug = d.rewrite_slug.clone().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| d.id.replace('_', "-"));
    check_slug(&slug)?;
    if let Some(other) = slug_taken(app, &slug, Some(&d.id), None) {
        bail!("the URL slug '{slug}' is already used by {other}");
    }
    d.rewrite_slug = Some(slug);
    for t in &d.taxonomies {
        if !taxonomy_exists(app, t) {
            bail!("taxonomy '{t}' does not exist");
        }
    }
    if d.supports.is_empty() {
        d.supports = vec!["title".into(), "editor".into()];
    }
    d.singular = d.singular.filter(|s| !s.trim().is_empty());
    d.menu_icon = d.menu_icon.filter(|s| s.starts_with("dashicons-") && s.len() < 60 && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'));
    app.update_cfg(|c| {
        match c.content_types.iter_mut().find(|t| t.id == d.id) {
            Some(t) => *t = d.clone(),
            None => c.content_types.push(d.clone()),
        }
        Ok(())
    })?;
    crate::server::request_restart(app);
    Ok(())
}

/// Removes a site content type from system.json. Its posts stay in the database (adding
/// the type again with the same key shows them again).
pub fn delete_type(app: &App, id: &str) -> Result<()> {
    if type_owner(app, id).as_deref() != Some("site") {
        bail!("only content types created for the site can be deleted here ('{id}')");
    }
    app.update_cfg(|c| {
        c.content_types.retain(|t| t.id != id);
        for t in c.taxonomies.iter_mut() {
            t.object_types.retain(|o| o != id);
        }
        Ok(())
    })?;
    crate::server::request_restart(app);
    Ok(())
}

pub fn save_taxonomy(app: &App, mut d: TaxonomyDecl, is_new: bool) -> Result<()> {
    d.id = d.id.trim().to_string();
    d.label = d.label.trim().to_string();
    check_id(&d.id, 32)?;
    if let Some(owner) = pattern_prefix(app, &d.id) {
        bail!("keys like '{}' are reserved by the plugin '{owner}'", d.id);
    }
    if d.label.is_empty() {
        bail!("the plural label is required");
    }
    match taxonomy_owner(app, &d.id) {
        Some(o) if is_new || o != "site" => bail!("taxonomy '{}' already exists (registered by {o})", d.id),
        None if !is_new => bail!("taxonomy '{}' does not exist", d.id),
        _ => {}
    }
    if type_exists(app, &d.id) {
        bail!("'{}' is already the key of a content type", d.id);
    }
    if d.object_types.is_empty() {
        bail!("choose at least one content type for the taxonomy");
    }
    for t in &d.object_types {
        if !type_exists(app, t) || t == "attachment" {
            bail!("content type '{t}' does not exist");
        }
    }
    let slug = d.rewrite_slug.clone().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| d.id.replace('_', "-"));
    check_slug(&slug)?;
    if let Some(other) = slug_taken(app, &slug, None, Some(&d.id)) {
        bail!("the URL slug '{slug}' is already used by {other}");
    }
    d.rewrite_slug = Some(slug);
    d.singular = d.singular.filter(|s| !s.trim().is_empty());
    app.update_cfg(|c| {
        match c.taxonomies.iter_mut().find(|t| t.id == d.id) {
            Some(t) => *t = d.clone(),
            None => c.taxonomies.push(d.clone()),
        }
        Ok(())
    })?;
    crate::server::request_restart(app);
    Ok(())
}

/// Removes a site taxonomy; with `delete_terms` its terms and their links go too.
pub async fn delete_taxonomy(app: &App, id: &str, delete_terms: bool) -> Result<u64> {
    if taxonomy_owner(app, id).as_deref() != Some("site") {
        bail!("only taxonomies created for the site can be deleted here ('{id}')");
    }
    let mut removed = 0;
    if delete_terms {
        let ids: Vec<i64> = app.db().query("SELECT id FROM bs_terms WHERE taxonomy = ?", &[id.into()]).await?.iter().map(|r| r.i64("id")).collect();
        for t in &ids {
            app.db()
                .batch(&[
                    ("DELETE FROM bs_term_rel WHERE term_id = ?".into(), vec![(*t).into()]),
                    ("DELETE FROM bs_meta WHERE object_type = 'term' AND object_id = ?".into(), vec![(*t).into()]),
                    ("DELETE FROM bs_terms WHERE id = ?".into(), vec![(*t).into()]),
                ])
                .await?;
        }
        removed = ids.len() as u64;
    }
    app.update_cfg(|c| {
        c.taxonomies.retain(|t| t.id != id);
        for t in c.content_types.iter_mut() {
            t.taxonomies.retain(|x| x != id);
        }
        Ok(())
    })?;
    crate::cache::invalidate(app, vec![format!("taxonomy:{id}"), "content".into()]);
    crate::server::request_restart(app);
    Ok(removed)
}

/// Every content type: registered ones and site ones waiting for the restart.
pub fn types_view(app: &App) -> Vec<Json> {
    let cfg = app.cfg();
    let mut out: Vec<Json> = app
        .reg
        .types
        .values()
        .filter(|t| t.id != "attachment")
        .map(|t| {
            let site = cfg.content_types.iter().any(|s| s.id == t.id);
            json!({"id": t.id, "label": t.label, "singular": t.singular, "public": t.public, "hierarchical": t.hierarchical, "has_archive": t.has_archive,
                   "rewrite_slug": t.rewrite_slug, "supports": t.supports, "taxonomies": t.taxonomies, "menu_icon": t.menu_icon, "menu_position": t.menu_position,
                   "owner": if site { "site".to_string() } else { t.owner.clone() }, "editable": site, "pending": false})
        })
        .collect();
    for d in cfg.content_types.iter().filter(|d| !app.reg.types.contains_key(&d.id)) {
        out.push(json!({"id": d.id, "label": d.label, "singular": d.singular.clone().unwrap_or_else(|| d.label.clone()), "public": d.public, "hierarchical": d.hierarchical,
                        "has_archive": d.has_archive, "rewrite_slug": d.rewrite_slug.clone().unwrap_or_else(|| d.id.clone()), "supports": d.supports, "taxonomies": d.taxonomies,
                        "menu_icon": d.menu_icon.clone().unwrap_or_else(|| "dashicons-admin-post".into()), "menu_position": d.menu_position.unwrap_or(25),
                        "owner": "site", "editable": true, "pending": true}));
    }
    out
}

pub fn taxonomies_view(app: &App) -> Vec<Json> {
    let cfg = app.cfg();
    let mut out: Vec<Json> = app
        .reg
        .taxonomies
        .values()
        .map(|t| {
            let site = cfg.taxonomies.iter().any(|s| s.id == t.id);
            json!({"id": t.id, "label": t.label, "singular": t.singular, "hierarchical": t.hierarchical, "object_types": t.object_types, "rewrite_slug": t.rewrite_slug,
                   "public": t.public, "show_admin_column": t.show_admin_column, "owner": if site { "site".to_string() } else { t.owner.clone() }, "editable": site, "pending": false})
        })
        .collect();
    for d in cfg.taxonomies.iter().filter(|d| !app.reg.taxonomies.contains_key(&d.id)) {
        out.push(json!({"id": d.id, "label": d.label, "singular": d.singular.clone().unwrap_or_else(|| d.label.clone()), "hierarchical": d.hierarchical, "object_types": d.object_types,
                        "rewrite_slug": d.rewrite_slug.clone().unwrap_or_else(|| d.id.clone()), "public": d.public, "show_admin_column": d.show_admin_column,
                        "owner": "site", "editable": true, "pending": true}));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_slugs() {
        assert!(check_id("locations", 32).is_ok());
        assert!(check_id("brand_2", 32).is_ok());
        assert!(check_id("Brand", 32).is_err());
        assert!(check_id("x", 32).is_err());
        assert!(check_id("2abc", 32).is_err());
        assert!(check_id("category", 32).is_err());
        assert!(check_id("a-b", 32).is_err());
        assert!(check_slug("product-brand").is_ok());
        assert!(check_slug("-x").is_err());
        assert!(check_slug("tag").is_err());
        assert!(check_slug("Bad").is_err());
    }
}
