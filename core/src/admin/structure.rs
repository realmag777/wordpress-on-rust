//! Settings > Content Types and Settings > Taxonomies: create the site's own types and
//! taxonomies (like the CPT UI plugin of WordPress, but in the core). Stored in system.json.

use super::screens::{require, Ctx, Out, Screen, R};
use crate::config::{ContentTypeDecl, TaxonomyDecl};
use crate::util::html_escape as e;
use serde_json::{json, Value as Json};

const SUPPORTS: &[(&str, &str)] = &[
    ("title", "Title"),
    ("editor", "Editor"),
    ("excerpt", "Excerpt"),
    ("thumbnail", "Featured image"),
    ("author", "Author"),
    ("revisions", "Revisions"),
    ("comments", "Comments"),
    ("custom-fields", "Custom Fields"),
    ("page-attributes", "Page Attributes"),
];

const ICONS: &[&str] = &[
    "dashicons-admin-post", "dashicons-admin-page", "dashicons-cart", "dashicons-products", "dashicons-store", "dashicons-portfolio", "dashicons-format-gallery",
    "dashicons-calendar-alt", "dashicons-location", "dashicons-groups", "dashicons-businessman", "dashicons-book", "dashicons-megaphone", "dashicons-video-alt3",
    "dashicons-microphone", "dashicons-star-filled", "dashicons-heart", "dashicons-awards", "dashicons-car", "dashicons-building", "dashicons-food", "dashicons-tickets-alt",
];

fn multi(c: &Ctx<'_>, k: &str) -> Vec<String> {
    c.form_multi.get(k).cloned().unwrap_or_default().into_iter().filter(|v| !v.is_empty()).collect()
}

pub async fn content_types(c: &Ctx<'_>) -> R {
    require(c, "manage_options")?;
    let app = c.app;
    let mut notices: Vec<(String, String)> = vec![];
    let mut form: Option<Json> = None;
    if c.post() {
        match c.f("action").as_str() {
            "delete" => match crate::structure::delete_type(app, &c.f("id")) {
                Ok(()) => return Ok(Out::Redirect("content-types?message=deleted".into())),
                Err(err) => notices.push(("error".into(), e(&err.to_string()))),
            },
            _ => {
                let d = ContentTypeDecl {
                    id: c.f("id"),
                    label: c.f("label"),
                    singular: Some(c.f("singular")),
                    public: c.f("public") == "1",
                    hierarchical: c.f("hierarchical") == "1",
                    has_archive: c.f("has_archive") == "1",
                    rewrite_slug: Some(c.f("rewrite_slug")),
                    archive_slug: None,
                    supports: multi(c, "supports"),
                    taxonomies: multi(c, "taxonomies"),
                    menu_icon: Some(c.f("menu_icon")),
                    menu_position: c.f("menu_position").parse().ok().map(|p: i32| p.clamp(1, 100)),
                    show_in_menu: true,
                    provider: None,
                };
                let is_new = c.f("is_new") == "1";
                match crate::structure::save_type(app, d.clone(), is_new) {
                    Ok(()) => return Ok(Out::Redirect(format!("content-types?message={}", if is_new { "added" } else { "updated" }))),
                    Err(err) => {
                        notices.push(("error".into(), e(&err.to_string())));
                        form = Some(json!({"is_new": is_new, "id": d.id, "label": d.label, "singular": d.singular, "public": d.public, "hierarchical": d.hierarchical, "has_archive": d.has_archive,
                                            "rewrite_slug": d.rewrite_slug, "supports": d.supports, "taxonomies": d.taxonomies, "menu_icon": d.menu_icon, "menu_position": d.menu_position}));
                    }
                }
            }
        }
    }
    let all = crate::structure::types_view(app);
    if form.is_none() {
        form = Some(match c.q("edit").and_then(|id| all.iter().find(|t| t["id"] == json!(id) && t["editable"] == json!(true)).cloned()) {
            Some(mut t) => {
                t["is_new"] = json!(false);
                t
            }
            None => json!({"is_new": true, "public": true, "has_archive": true, "supports": ["title", "editor", "excerpt", "thumbnail", "author"], "taxonomies": [], "menu_icon": "dashicons-admin-post", "menu_position": 25}),
        });
    }
    message(c, &mut notices);
    let mut s = Screen::new(
        &c.t("Content Types"),
        "structure.html",
        json!({
            "kind": "types", "rows": all, "form": form,
            "supports_all": SUPPORTS.iter().map(|(k, l)| json!({"key": k, "label": c.t(l)})).collect::<Vec<_>>(),
            "taxonomies_all": crate::structure::taxonomies_view(app).iter().map(|t| json!({"id": t["id"], "label": t["label"]})).collect::<Vec<_>>(),
            "icons": ICONS,
        }),
    )
    .current("options-general", "content-types")
    .class("settings-php wprust-structure")
    .pagenow("content-types");
    s.notices = notices;
    Ok(Out::Page(s))
}

pub async fn taxonomies(c: &Ctx<'_>) -> R {
    require(c, "manage_options")?;
    let app = c.app;
    let mut notices: Vec<(String, String)> = vec![];
    let mut form: Option<Json> = None;
    if c.post() {
        match c.f("action").as_str() {
            "delete" => match crate::structure::delete_taxonomy(app, &c.f("id"), c.f("delete_terms") == "1").await {
                Ok(n) => return Ok(Out::Redirect(format!("taxonomies?message=deleted&terms={n}"))),
                Err(err) => notices.push(("error".into(), e(&err.to_string()))),
            },
            _ => {
                let d = TaxonomyDecl {
                    id: c.f("id"),
                    label: c.f("label"),
                    singular: Some(c.f("singular")),
                    hierarchical: c.f("hierarchical") == "1",
                    object_types: multi(c, "object_types"),
                    rewrite_slug: Some(c.f("rewrite_slug")),
                    public: c.f("public") == "1",
                    show_admin_column: c.f("show_admin_column") == "1",
                };
                let is_new = c.f("is_new") == "1";
                match crate::structure::save_taxonomy(app, d.clone(), is_new) {
                    Ok(()) => return Ok(Out::Redirect(format!("taxonomies?message={}", if is_new { "added" } else { "updated" }))),
                    Err(err) => {
                        notices.push(("error".into(), e(&err.to_string())));
                        form = Some(json!({"is_new": is_new, "id": d.id, "label": d.label, "singular": d.singular, "hierarchical": d.hierarchical, "object_types": d.object_types,
                                            "rewrite_slug": d.rewrite_slug, "public": d.public, "show_admin_column": d.show_admin_column}));
                    }
                }
            }
        }
    }
    let all = crate::structure::taxonomies_view(app);
    if form.is_none() {
        form = Some(match c.q("edit").and_then(|id| all.iter().find(|t| t["id"] == json!(id) && t["editable"] == json!(true)).cloned()) {
            Some(mut t) => {
                t["is_new"] = json!(false);
                t
            }
            None => json!({"is_new": true, "public": true, "show_admin_column": true, "hierarchical": true, "object_types": ["post"]}),
        });
    }
    message(c, &mut notices);
    if let Some(n) = c.q("terms").and_then(|v| v.parse::<u64>().ok()).filter(|n| *n > 0) {
        notices.push(("info".into(), e(&format!("{n} {}", c.t("terms deleted.")))));
    }
    // Term counts help to decide before deleting.
    let counts: std::collections::HashMap<String, i64> =
        app.db().query("SELECT taxonomy, COUNT(*) AS n FROM bs_terms GROUP BY taxonomy", &[]).await?.iter().map(|r| (r.str("taxonomy"), r.i64("n"))).collect();
    let rows: Vec<Json> = all
        .into_iter()
        .map(|mut t| {
            let id = t["id"].as_str().unwrap_or("").to_string();
            t["terms"] = json!(counts.get(&id).copied().unwrap_or(0));
            t
        })
        .collect();
    let mut s = Screen::new(
        &c.t("Taxonomies"),
        "structure.html",
        json!({
            "kind": "taxonomies", "rows": rows, "form": form,
            "types_all": crate::structure::types_view(app).iter().map(|t| json!({"id": t["id"], "label": t["label"]})).collect::<Vec<_>>(),
        }),
    )
    .current("options-general", "taxonomies")
    .class("settings-php wprust-structure")
    .pagenow("taxonomies");
    s.notices = notices;
    Ok(Out::Page(s))
}

fn message(c: &Ctx<'_>, notices: &mut Vec<(String, String)>) {
    let text = match c.q("message").as_deref() {
        Some("added") => c.t("Saved. The site restarts in the background to apply it: the new item appears in the menu in a few seconds."),
        Some("updated") => c.t("Updated. The site restarts in the background to apply the change."),
        Some("deleted") => c.t("Deleted from system.json. The content itself stays in the database: adding the same key again brings it back."),
        _ => return,
    };
    notices.push(("success".into(), e(&text)));
}
