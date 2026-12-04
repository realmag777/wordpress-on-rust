//! Posts of every content type, terms of every taxonomy, permalinks and the
//! `content_save` pipeline (validate -> sanitize -> store -> after_store).

use crate::app::App;
use crate::db::Db;
use crate::meta::{self, Obj};
use crate::users::User;
use crate::util;
use anyhow::{anyhow, bail, Result};
use wprust_data::{Row, SqlValue};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value as Json};
use std::collections::HashMap;

pub const STATUSES: &[&str] = &["publish", "draft", "pending", "private", "future", "trash", "inherit", "auto-draft"];

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Post {
    pub id: i64,
    #[serde(rename = "type")]
    pub ptype: String,
    pub status: String,
    pub author_id: i64,
    pub parent_id: i64,
    pub slug: String,
    pub title: String,
    pub content: String,
    pub excerpt: String,
    pub mime: String,
    pub menu_order: i64,
    pub password: Option<String>,
    pub created: String,
    pub modified: String,
    pub layout: Option<Json>,
}

const POST_COLS: &str =
    "id, type, status, author_id, parent_id, slug, title, content, excerpt, mime, menu_order, password, created, modified, layout";

impl Post {
    pub fn from_row(r: &Row) -> Post {
        Post {
            id: r.i64("id"),
            ptype: r.str("type"),
            status: r.str("status"),
            author_id: r.i64("author_id"),
            parent_id: r.i64("parent_id"),
            slug: r.str("slug"),
            title: r.str("title"),
            content: r.str("content"),
            excerpt: r.str("excerpt"),
            mime: r.str("mime"),
            menu_order: r.i64("menu_order"),
            password: r.opt_str("password").filter(|s| !s.is_empty()),
            created: r.str("created"),
            modified: r.str("modified"),
            layout: r.opt_str("layout").and_then(|s| serde_json::from_str(&s).ok()),
        }
    }
}

pub fn post_cols() -> &'static str {
    POST_COLS
}

pub fn db_for(app: &App, ptype: &str) -> Db {
    if let Some(p) = app.reg.types.get(ptype).and_then(|t| t.provider.clone()) {
        if let Some(db) = app.data.providers.get(&p) {
            return db.clone();
        }
    }
    app.data.for_key(ptype).clone()
}

pub async fn get(app: &App, id: i64) -> Result<Option<Post>> {
    // Posts of routed types live in other providers; try the default first.
    for db in std::iter::once(app.db()).chain(app.data.all().filter(|d| d.id() != app.db().id())) {
        let rows = db.query(&format!("SELECT {POST_COLS} FROM bs_posts WHERE id = ?"), &[id.into()]).await?;
        if let Some(r) = rows.first() {
            return Ok(Some(Post::from_row(r)));
        }
    }
    Ok(None)
}

pub async fn get_by_slug(app: &App, ptype: &str, slug: &str, parent: Option<i64>) -> Result<Option<Post>> {
    let db = db_for(app, ptype);
    let mut sql = format!("SELECT {POST_COLS} FROM bs_posts WHERE type = ? AND slug = ? AND status NOT IN ('trash','auto-draft','inherit')");
    let mut params: Vec<SqlValue> = vec![ptype.into(), slug.into()];
    if let Some(p) = parent {
        sql.push_str(" AND parent_id = ?");
        params.push(p.into());
    }
    sql.push_str(" ORDER BY id LIMIT 1");
    let rows = db.query(&sql, &params).await?;
    Ok(rows.first().map(Post::from_row))
}

/// Finds a post through its translated slug.
pub async fn get_by_i18n_slug(app: &App, ptype: &str, slug: &str, lang: &str) -> Result<Option<Post>> {
    let db = db_for(app, ptype);
    let rows = db
        .query(
            &format!(
                "SELECT {} FROM bs_posts p JOIN bs_post_i18n i ON i.post_id = p.id WHERE p.type = ? AND i.slug = ? AND i.lang = ? LIMIT 1",
                POST_COLS.split(", ").map(|c| format!("p.{c}")).collect::<Vec<_>>().join(", ")
            ),
            &[ptype.into(), slug.into(), lang.into()],
        )
        .await?;
    Ok(rows.first().map(Post::from_row))
}

pub async fn unique_slug(app: &App, ptype: &str, wanted: &str, exclude: i64, parent: i64) -> Result<String> {
    let base = if wanted.is_empty() { "post".to_string() } else { wanted.to_string() };
    let db = db_for(app, ptype);
    let hierarchical = app.reg.types.get(ptype).map(|t| t.hierarchical).unwrap_or(false);
    let mut candidate = base.clone();
    let mut n = 2;
    loop {
        let mut sql = "SELECT id FROM bs_posts WHERE type = ? AND slug = ? AND id <> ? AND status NOT IN ('trash','inherit')".to_string();
        let mut params: Vec<SqlValue> = vec![ptype.into(), candidate.clone().into(), exclude.into()];
        if hierarchical {
            sql.push_str(" AND parent_id = ?");
            params.push(parent.into());
        }
        let taken = !db.query(&sql, &params).await?.is_empty();
        // Reserved words would shadow archives (like WordPress' feed/page).
        let reserved = ["page", "feed", "admin", "login", "uploads", "category", "tag", "search"].contains(&candidate.as_str());
        if !taken && !reserved {
            return Ok(candidate);
        }
        candidate = format!("{base}-{n}");
        n += 1;
    }
}

/// Input of `save`. Missing fields keep their current value on update.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PostInput {
    #[serde(default)]
    pub id: Option<i64>,
    #[serde(default, rename = "type")]
    pub ptype: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub content: Option<String>,
    #[serde(default)]
    pub excerpt: Option<String>,
    #[serde(default)]
    pub slug: Option<String>,
    #[serde(default)]
    pub parent_id: Option<i64>,
    #[serde(default)]
    pub menu_order: Option<i64>,
    #[serde(default)]
    pub author_id: Option<i64>,
    #[serde(default)]
    pub date: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub mime: Option<String>,
    /// key -> value (Null deletes)
    #[serde(default)]
    pub meta: Map<String, Json>,
    /// taxonomy -> term ids, slugs or names (names create tags)
    #[serde(default)]
    pub terms: Map<String, Json>,
    /// Edit the translation in this language (main fields go to bs_post_i18n).
    #[serde(default)]
    pub lang: Option<String>,
    #[serde(default)]
    pub layout: Option<Json>,
}

/// Runs the `content_save` pipeline and returns the stored post id.
pub async fn save(app: &App, input: PostInput, user: Option<&User>) -> Result<i64> {
    // ---- validate
    let existing = match input.id {
        Some(id) if id > 0 => Some(get(app, id).await?.ok_or_else(|| anyhow!("post {id} does not exist"))?),
        _ => None,
    };
    let ptype = input.ptype.clone().or(existing.as_ref().map(|p| p.ptype.clone())).unwrap_or_else(|| "post".into());
    let ct = app.reg.types.get(&ptype).cloned();
    if ct.is_none() && ptype != "revision" {
        bail!("unknown content type '{ptype}'");
    }
    let mut p = existing.clone().unwrap_or_else(|| Post {
        ptype: ptype.clone(),
        status: "draft".into(),
        author_id: user.map(|u| u.id).unwrap_or(0),
        created: util::now(),
        modified: util::now(),
        ..Default::default()
    });
    let default_lang = app.cfg().site.default_language.clone();
    let lang = input.lang.clone().filter(|l| *l != default_lang);
    if let Some(l) = &lang {
        if !app.cfg().site.languages.contains(l) {
            bail!("language '{l}' is not enabled in system.json");
        }
    }
    if lang.is_none() {
        if let Some(v) = &input.title {
            p.title = v.clone();
        }
        if let Some(v) = &input.content {
            p.content = v.clone();
        }
        if let Some(v) = &input.excerpt {
            p.excerpt = v.clone();
        }
    }
    if let Some(v) = &input.status {
        if !STATUSES.contains(&v.as_str()) {
            bail!("invalid status '{v}'");
        }
        p.status = v.clone();
    }
    if let Some(v) = input.parent_id {
        if v > 0 && get(app, v).await?.is_none() {
            bail!("parent {v} does not exist");
        }
        if Some(v) == input.id {
            bail!("a post cannot be its own parent");
        }
        p.parent_id = v;
    }
    if let Some(v) = input.menu_order {
        p.menu_order = v;
    }
    if let Some(v) = input.author_id {
        p.author_id = v;
    }
    if let Some(v) = &input.mime {
        p.mime = v.clone();
    }
    if let Some(v) = &input.password {
        p.password = if v.is_empty() { None } else { Some(v.clone()) };
    }
    if let Some(d) = &input.date {
        if !d.is_empty() {
            p.created = wprust_types::meta::normalize_datetime(d).ok_or_else(|| anyhow!("invalid date '{d}'"))?;
        }
    }
    if p.status == "publish" && p.created > util::now() {
        p.status = "future".into();
    }
    if input.layout.is_some() {
        p.layout = input.layout.clone();
    }
    let mut doc = serde_json::to_value(&p)?;
    doc["meta"] = Json::Object(input.meta.clone());
    doc = run_stage(app, "validate", doc).await?;
    if let Some(errs) = doc.get("errors").and_then(|e| e.as_array()).filter(|e| !e.is_empty()) {
        bail!("{}", errs.iter().filter_map(|e| e.as_str()).collect::<Vec<_>>().join("; "));
    }

    // ---- sanitize
    let unfiltered = user.map(|u| app.user_can(u, "unfiltered_html")).unwrap_or(true);
    if !unfiltered {
        p.content = ammonia::clean(&p.content);
        p.excerpt = ammonia::clean(&p.excerpt);
    }
    p.title = if unfiltered { p.title.trim().to_string() } else { util::strip_tags(&p.title) };
    let wanted_slug = input.slug.clone().filter(|s| !s.is_empty()).map(|s| util::slugify(&s));
    if lang.is_none() {
        if let Some(s) = wanted_slug.clone() {
            p.slug = unique_slug(app, &ptype, &s, p.id, p.parent_id).await?;
        } else if p.slug.is_empty() && !p.title.is_empty() && p.status != "auto-draft" {
            p.slug = unique_slug(app, &ptype, &util::slugify(&p.title), p.id, p.parent_id).await?;
        }
    }
    let mut doc2 = serde_json::to_value(&p)?;
    doc2["meta"] = Json::Object(input.meta.clone());
    let doc2 = run_stage(app, "sanitize", doc2).await?;
    if let Ok(p2) = serde_json::from_value::<Post>(doc2.clone()) {
        p.title = p2.title;
        p.content = p2.content;
        p.excerpt = p2.excerpt;
    }

    // ---- store
    let db = db_for(app, &ptype);
    // The old public URL, to keep it alive with a 301 if the slug changes (constitution 24.5).
    let old_url = match &existing {
        Some(old) if old.status == "publish" && lang.is_none() => Some(permalink(app, old, None).await?),
        _ => None,
    };
    p.modified = util::now();
    let layout = p.layout.as_ref().map(|l| SqlValue::Text(l.to_string())).unwrap_or(SqlValue::Null);
    if p.id == 0 {
        let r = db
            .execute(
                "INSERT INTO bs_posts (type, status, author_id, parent_id, slug, title, content, excerpt, mime, menu_order, password, created, modified, layout) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                &[
                    p.ptype.clone().into(),
                    p.status.clone().into(),
                    p.author_id.into(),
                    p.parent_id.into(),
                    p.slug.clone().into(),
                    p.title.clone().into(),
                    p.content.clone().into(),
                    p.excerpt.clone().into(),
                    p.mime.clone().into(),
                    p.menu_order.into(),
                    p.password.clone().into(),
                    SqlValue::DateTime(p.created.clone()),
                    SqlValue::DateTime(p.modified.clone()),
                    layout,
                ],
            )
            .await?;
        p.id = r.last_insert_id;
    } else {
        if let Some(old) = &existing {
            let supports_rev = ct.as_ref().map(|c| c.supports("revisions")).unwrap_or(false);
            if supports_rev && lang.is_none() && (old.content != p.content || old.title != p.title) && old.status != "auto-draft" {
                save_revision(app, &db, old).await?;
            }
        }
        db.execute(
            "UPDATE bs_posts SET status = ?, author_id = ?, parent_id = ?, slug = ?, title = ?, content = ?, excerpt = ?, mime = ?, menu_order = ?, password = ?, created = ?, modified = ?, layout = ? WHERE id = ?",
            &[
                p.status.clone().into(),
                p.author_id.into(),
                p.parent_id.into(),
                p.slug.clone().into(),
                p.title.clone().into(),
                p.content.clone().into(),
                p.excerpt.clone().into(),
                p.mime.clone().into(),
                p.menu_order.into(),
                p.password.clone().into(),
                SqlValue::DateTime(p.created.clone()),
                SqlValue::DateTime(p.modified.clone()),
                layout,
                p.id.into(),
            ],
        )
        .await?;
    }
    if let Some(l) = &lang {
        let cur = i18n_get(&db, p.id, l).await?;
        let title = input.title.clone().or(cur.as_ref().map(|c| c.0.clone())).unwrap_or_default();
        let slug = match wanted_slug {
            Some(s) => s,
            None => cur.as_ref().map(|c| c.1.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| util::slugify(&title)),
        };
        let content = input.content.clone().or(cur.as_ref().map(|c| c.2.clone())).unwrap_or_default();
        let excerpt = input.excerpt.clone().or(cur.as_ref().map(|c| c.3.clone())).unwrap_or_default();
        let sql = db.dialect().upsert("bs_post_i18n", &["post_id", "lang", "title", "slug", "content", "excerpt"], &["post_id", "lang"]);
        db.execute(&sql, &[p.id.into(), l.clone().into(), title.into(), slug.into(), content.into(), excerpt.into()]).await?;
    }
    for (k, v) in &input.meta {
        meta::set(app, &db, &Obj::post(&ptype, p.id), k, v, lang.as_deref()).await?;
    }
    for (tax, v) in &input.terms {
        if !app.reg.taxonomies.contains_key(tax) {
            bail!("unknown taxonomy '{tax}'");
        }
        let ids = resolve_terms(app, tax, v).await?;
        set_object_terms(app, p.id, tax, &ids).await?;
    }
    // Default category, like WordPress: new posts without one, and posts left with none.
    let cleared = input.terms.get("category").map(|v| v.as_array().map(|a| a.is_empty()).unwrap_or(false)).unwrap_or(false);
    if ptype == "post" && ((existing.is_none() && !input.terms.contains_key("category")) || cleared) {
        // Settings > Writing > Default Post Category, or Uncategorized.
        let chosen = app.settings.get_i64(&app.reg, "writing", "default_category");
        let exists = chosen > 0 && term_get(app, chosen).await?.map(|t| t.taxonomy == "category").unwrap_or(false);
        let cat = if exists { chosen } else { ensure_term(app, "category", "Uncategorized", "uncategorized").await? };
        set_object_terms(app, p.id, "category", &[cat]).await?;
    }

    // ---- after_store
    if let Some(old_url) = old_url {
        if p.status == "publish" {
            let new_url = permalink(app, &p, None).await?;
            if new_url != old_url {
                crate::seo::slug_changed(app, &old_url, &new_url).await?;
            }
        }
    }
    crate::cache::invalidate(app, crate::cache::post_tags(p.id, &p.ptype));
    let view = view(app, &p, None, false).await?;
    run_stage(app, "after_store", view.clone()).await?;
    crate::hooks::do_action(app, "post_saved", &view).await?;
    // "Automatically add new top-level pages to this menu".
    if p.ptype == "page" && p.status == "publish" && p.parent_id == 0 && existing.as_ref().is_none_or(|o| o.status != "publish") {
        crate::menus::page_published(app, p.id).await?;
    }
    if let Some(old) = &existing {
        if old.status != p.status {
            crate::hooks::do_action(app, "post_status_changed", &json!({"id": p.id, "type": p.ptype, "from": old.status, "to": p.status})).await?;
        }
    }
    Ok(p.id)
}

async fn run_stage(app: &App, stage: &str, doc: Json) -> Result<Json> {
    app.plugins().run_stage(app, "content_save", stage, doc).await
}

async fn save_revision(app: &App, db: &Db, old: &Post) -> Result<()> {
    db.execute(
        "INSERT INTO bs_posts (type, status, author_id, parent_id, slug, title, content, excerpt, mime, menu_order, created, modified) VALUES ('revision', 'inherit', ?, ?, ?, ?, ?, ?, '', 0, ?, ?)",
        &[
            old.author_id.into(),
            old.id.into(),
            format!("{}-revision", old.id).into(),
            old.title.clone().into(),
            old.content.clone().into(),
            old.excerpt.clone().into(),
            SqlValue::DateTime(util::now()),
            SqlValue::DateTime(util::now()),
        ],
    )
    .await?;
    prune_revisions(db, old.id, app.cfg().cleanup.revisions_keep).await
}

pub async fn prune_revisions(db: &Db, post_id: i64, keep: i64) -> Result<()> {
    let rows = db
        .query("SELECT id FROM bs_posts WHERE type = 'revision' AND parent_id = ? ORDER BY id DESC", &[post_id.into()])
        .await?;
    for r in rows.iter().skip(keep.max(0) as usize) {
        db.execute("DELETE FROM bs_posts WHERE id = ?", &[r.i64("id").into()]).await?;
    }
    Ok(())
}

async fn i18n_get(db: &Db, id: i64, lang: &str) -> Result<Option<(String, String, String, String)>> {
    let rows = db
        .query("SELECT title, slug, content, excerpt FROM bs_post_i18n WHERE post_id = ? AND lang = ?", &[id.into(), lang.into()])
        .await?;
    Ok(rows.first().map(|r| (r.str("title"), r.str("slug"), r.str("content"), r.str("excerpt"))))
}

/// Applies a translation to a post in place (title, slug, content, excerpt).
pub async fn apply_lang(app: &App, p: &mut Post, lang: Option<&str>) -> Result<()> {
    let Some(l) = lang else { return Ok(()) };
    if l == app.cfg().site.default_language {
        return Ok(());
    }
    if let Some((t, s, c, e)) = i18n_get(&db_for(app, &p.ptype), p.id, l).await? {
        if !t.is_empty() {
            p.title = t;
        }
        if !s.is_empty() {
            p.slug = s;
        }
        if !c.is_empty() {
            p.content = c;
        }
        if !e.is_empty() {
            p.excerpt = e;
        }
    }
    Ok(())
}

pub async fn set_status(app: &App, id: i64, status: &str) -> Result<()> {
    let Some(p) = get(app, id).await? else { bail!("post {id} does not exist") };
    db_for(app, &p.ptype)
        .execute("UPDATE bs_posts SET status = ?, modified = ? WHERE id = ?", &[status.into(), SqlValue::DateTime(util::now()), id.into()])
        .await?;
    crate::cache::invalidate(app, crate::cache::post_tags(id, &p.ptype));
    crate::hooks::do_action(app, "post_status_changed", &json!({"id": id, "type": p.ptype, "from": p.status, "to": status})).await?;
    Ok(())
}

/// Deletes a post with its meta, term relations, translations and revisions.
pub async fn delete(app: &App, id: i64) -> Result<()> {
    let Some(p) = get(app, id).await? else { bail!("post {id} does not exist") };
    let db = db_for(app, &p.ptype);
    // Content removed for good answers 410 Gone, not a soft 404 (constitution 24.5).
    let public = app.reg.types.get(&p.ptype).map(|t| t.public && t.id != "attachment").unwrap_or(false);
    if public && (p.status == "publish" || p.status == "trash") && !p.slug.is_empty() {
        let mut live = p.clone();
        live.status = "publish".into();
        let url = permalink(app, &live, None).await?;
        if let Some(path) = url.strip_prefix(&app.site_url()) {
            if !path.contains('?') && path != "/" {
                crate::seo::save_redirect(app, path, "", 410, "automatic: deleted permanently").await?;
            }
        }
    }
    let terms: Vec<i64> = db.query("SELECT term_id FROM bs_term_rel WHERE object_id = ?", &[id.into()]).await?.iter().map(|r| r.i64("term_id")).collect();
    let revs = db.query("SELECT id FROM bs_posts WHERE type = 'revision' AND parent_id = ?", &[id.into()]).await?;
    // The file paths live in the meta deleted below: read them first.
    let files = if p.ptype == "attachment" { crate::media::files_of(app, id).await.unwrap_or_default() } else { Vec::new() };
    let mut stmts: Vec<(String, Vec<SqlValue>)> = vec![
        ("DELETE FROM bs_posts WHERE id = ?".into(), vec![id.into()]),
        ("DELETE FROM bs_meta WHERE object_type = 'post' AND object_id = ?".into(), vec![id.into()]),
        ("DELETE FROM bs_term_rel WHERE object_id = ?".into(), vec![id.into()]),
        ("DELETE FROM bs_post_i18n WHERE post_id = ?".into(), vec![id.into()]),
    ];
    for r in revs {
        stmts.push(("DELETE FROM bs_posts WHERE id = ?".into(), vec![r.i64("id").into()]));
    }
    db.batch(&stmts).await?;
    crate::comments::delete_for_post(app, id).await?;
    for f in files {
        if let Err(err) = std::fs::remove_file(&f) {
            if err.kind() != std::io::ErrorKind::NotFound {
                app.log("warn", "media", &format!("could not delete {}: {err}", f.display()));
            }
        }
    }
    recount(app, &terms).await?;
    crate::cache::invalidate(app, crate::cache::post_tags(id, &p.ptype));
    crate::hooks::do_action(app, "post_deleted", &json!({"id": id, "type": p.ptype})).await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Permalinks
// ---------------------------------------------------------------------------

fn lang_prefix(app: &App, lang: Option<&str>) -> String {
    let cfg = app.cfg();
    match lang {
        Some(l) if cfg.multilingual() && l != cfg.site.default_language => format!("/{l}"),
        _ => String::new(),
    }
}

pub fn home_url(app: &App, lang: Option<&str>) -> String {
    format!("{}{}/", app.site_url(), lang_prefix(app, lang))
}

/// Path of a hierarchical page: parent slugs joined.
pub async fn page_path(app: &App, p: &Post) -> Result<String> {
    let mut parts = vec![p.slug.clone()];
    let mut parent = p.parent_id;
    let mut guard = 0;
    while parent > 0 && guard < 20 {
        let Some(pp) = get(app, parent).await? else { break };
        parts.push(pp.slug.clone());
        parent = pp.parent_id;
        guard += 1;
    }
    parts.reverse();
    Ok(parts.join("/"))
}

pub async fn permalink(app: &App, p: &Post, lang: Option<&str>) -> Result<String> {
    let base = format!("{}{}", app.site_url(), lang_prefix(app, lang));
    let published = p.status == "publish" || p.status == "private" || (p.ptype == "attachment" && p.status == "inherit");
    let structure = app.settings.get_str(&app.reg, "permalinks", "permalink_structure");
    if !published || p.slug.is_empty() {
        return Ok(match p.ptype.as_str() {
            "page" => format!("{base}/?page_id={}", p.id),
            "post" => format!("{base}/?p={}", p.id),
            t => format!("{base}/?post_type={t}&p={}", p.id),
        });
    }
    if structure.is_empty() {
        return Ok(match p.ptype.as_str() {
            "page" => format!("{base}/?page_id={}", p.id),
            "post" => format!("{base}/?p={}", p.id),
            "attachment" => format!("{base}/?attachment_id={}", p.id),
            t => format!("{base}/?{t}={}", p.slug),
        });
    }
    Ok(match p.ptype.as_str() {
        "page" => {
            let front = app.settings.get_i64(&app.reg, "reading", "page_on_front");
            let show = app.settings.get_str(&app.reg, "reading", "show_on_front");
            if show == "page" && front == p.id {
                format!("{base}/")
            } else {
                format!("{base}/{}/", page_path(app, p).await?)
            }
        }
        "post" => {
            let dt = util::parse_dt(&p.created).unwrap_or_default();
            let mut path = structure.clone();
            let author = if path.contains("%author%") {
                crate::users::get(app, p.author_id).await?.map(|u| u.nicename).unwrap_or_default()
            } else {
                String::new()
            };
            let cat = if path.contains("%category%") {
                let terms = object_terms(app, &[p.id], Some("category")).await?;
                terms.get(&p.id).and_then(|t| t.first().map(|t| t.slug.clone())).unwrap_or_else(|| "uncategorized".into())
            } else {
                String::new()
            };
            for (tok, val) in [
                ("%year%", dt.format("%Y").to_string()),
                ("%monthnum%", dt.format("%m").to_string()),
                ("%day%", dt.format("%d").to_string()),
                ("%hour%", dt.format("%H").to_string()),
                ("%minute%", dt.format("%M").to_string()),
                ("%second%", dt.format("%S").to_string()),
                ("%post_id%", p.id.to_string()),
                ("%postname%", p.slug.clone()),
                ("%category%", cat),
                ("%author%", author),
            ] {
                path = path.replace(tok, &val);
            }
            if !path.starts_with('/') {
                path = format!("/{path}");
            }
            format!("{base}{path}")
        }
        "attachment" => format!("{base}/?attachment_id={}", p.id),
        t => {
            let slug = app.reg.types.get(t).map(|c| c.rewrite_slug.clone()).unwrap_or_else(|| t.to_string());
            format!("{base}/{slug}/{}/", p.slug)
        }
    })
}

pub fn archive_url(app: &App, ptype: &str, lang: Option<&str>) -> String {
    let slug = app.reg.types.get(ptype).map(|c| c.archive_slug.clone()).unwrap_or_else(|| ptype.to_string());
    format!("{}{}/{slug}/", app.site_url(), lang_prefix(app, lang))
}

pub fn term_url(app: &App, t: &Term, lang: Option<&str>) -> String {
    let base = format!("{}{}", app.site_url(), lang_prefix(app, lang));
    let tax = app.reg.taxonomies.get(&t.taxonomy);
    let mut slug = tax.map(|x| x.rewrite_slug.clone()).unwrap_or_else(|| t.taxonomy.clone());
    if t.taxonomy == "category" {
        let b = app.settings.get_str(&app.reg, "permalinks", "category_base");
        if !b.is_empty() {
            slug = b;
        }
    } else if t.taxonomy == "post_tag" {
        let b = app.settings.get_str(&app.reg, "permalinks", "tag_base");
        if !b.is_empty() {
            slug = b;
        }
    }
    if app.settings.get_str(&app.reg, "permalinks", "permalink_structure").is_empty() {
        return match t.taxonomy.as_str() {
            "category" => format!("{base}/?cat={}", t.id),
            "post_tag" => format!("{base}/?tag={}", t.slug),
            x => format!("{base}/?{x}={}", t.slug),
        };
    }
    format!("{base}/{slug}/{}/", t.slug)
}

// ---------------------------------------------------------------------------
// Views (the JSON shape templates, MCP and plugins see)
// ---------------------------------------------------------------------------

/// Builds the post object. `render` runs the_content/the_title filters and wpautop.
pub async fn view(app: &App, p: &Post, lang: Option<&str>, render: bool) -> Result<Json> {
    let mut v = views(app, std::slice::from_ref(p), lang, render).await?;
    Ok(v.pop().unwrap_or(Json::Null))
}

pub async fn views(app: &App, posts: &[Post], lang: Option<&str>, render: bool) -> Result<Vec<Json>> {
    if posts.is_empty() {
        return Ok(Vec::new());
    }
    let kinds: HashMap<i64, String> = posts.iter().map(|p| (p.id, p.ptype.clone())).collect();
    let ids: Vec<i64> = posts.iter().map(|p| p.id).collect();
    let db = db_for(app, &posts[0].ptype);
    let metas = meta::load_many(app, &db, "post", &kinds, lang).await?;
    let terms = object_terms(app, &ids, None).await?;
    let mut authors: HashMap<i64, Json> = HashMap::new();
    let mut out = Vec::with_capacity(posts.len());
    let date_format = app.settings.get_str(&app.reg, "general", "date_format");
    for p0 in posts {
        let mut p = p0.clone();
        apply_lang(app, &mut p, lang).await?;
        let m = metas.get(&p.id).cloned().unwrap_or_default();
        let mut tmap = Map::new();
        for t in terms.get(&p.id).cloned().unwrap_or_default() {
            let url = term_url(app, &t, lang);
            let entry = tmap.entry(t.taxonomy.clone()).or_insert_with(|| Json::Array(vec![]));
            if let Json::Array(a) = entry {
                a.push(json!({"id": t.id, "name": t.name, "slug": t.slug, "url": url, "parent_id": t.parent_id}));
            }
        }
        if let std::collections::hash_map::Entry::Vacant(e) = authors.entry(p.author_id) {
            let a = crate::users::get(app, p.author_id).await?.map(|u| {
                json!({"id": u.id, "name": u.display_name, "login": u.login, "url": format!("{}/author/{}/", app.site_url(), u.nicename)})
            });
            e.insert(a.unwrap_or(json!({"id": 0, "name": "", "url": ""})));
        }
        let thumb_id = m.get("thumbnail_id").and_then(|v| v.as_i64()).unwrap_or(0);
        let thumbnail = if thumb_id > 0 { crate::media::attachment_view(app, thumb_id).await.ok().flatten() } else { None };
        let url = permalink(app, &p, lang).await?;
        let (title, content, excerpt) = if render {
            let title = crate::hooks::apply_filters(app, "the_title", Json::String(p.title.clone()), &json!({"id": p.id})).await?;
            let content_html = crate::shortcodes::unautop(&util::autop(&p.content));
            let content_html = crate::shortcodes::render(app, &content_html, &json!({"post_id": p.id, "lang": lang}), None).await;
            // Responsive images with sizes; the first one is the main image when there is no thumbnail.
            let content_html = crate::seo::enhance_images(app, &content_html, thumbnail.is_none()).await;
            let content = crate::hooks::apply_filters(app, "the_content", Json::String(content_html), &json!({"id": p.id})).await?;
            let ex = if p.excerpt.trim().is_empty() {
                util::trim_words(&util::strip_tags(&strip_shortcodes(&p.content)), 55, " [&hellip;]")
            } else {
                p.excerpt.clone()
            };
            let excerpt = crate::hooks::apply_filters(app, "the_excerpt", Json::String(util::autop(&ex)), &json!({"id": p.id})).await?;
            (title, content, excerpt)
        } else {
            (Json::String(p.title.clone()), Json::String(p.content.clone()), Json::String(p.excerpt.clone()))
        };
        let date_display = crate::i18n::format_date(&p.created, &date_format);
        let v = json!({
            "id": p.id,
            "type": p.ptype,
            "status": p.status,
            "title": title,
            "title_raw": p.title,
            "content": content,
            "content_raw": p.content,
            "excerpt": excerpt,
            "excerpt_raw": p.excerpt,
            "slug": p.slug,
            "url": url,
            "date": p.created,
            "date_display": date_display,
            "modified": p.modified,
            "author": authors.get(&p.author_id).cloned().unwrap_or(Json::Null),
            "parent_id": p.parent_id,
            "menu_order": p.menu_order,
            "mime": p.mime,
            "has_password": p.password.is_some(),
            "meta": m,
            "terms": tmap,
            "thumbnail": thumbnail,
            "lang": lang.unwrap_or(&app.cfg().site.default_language),
        });
        let v = if render { crate::hooks::apply_filters(app, "post_view", v, &Json::Null).await? } else { v };
        out.push(v);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Terms
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Term {
    pub id: i64,
    pub taxonomy: String,
    pub name: String,
    pub slug: String,
    pub description: String,
    pub parent_id: i64,
    pub count: i64,
}

impl Term {
    fn from_row(r: &Row) -> Term {
        Term {
            id: r.i64("id"),
            taxonomy: r.str("taxonomy"),
            name: r.str("name"),
            slug: r.str("slug"),
            description: r.str("description"),
            parent_id: r.i64("parent_id"),
            count: r.i64("count"),
        }
    }
}

const TERM_COLS: &str = "id, taxonomy, name, slug, description, parent_id, count";

pub async fn term_get(app: &App, id: i64) -> Result<Option<Term>> {
    let rows = app.db().query(&format!("SELECT {TERM_COLS} FROM bs_terms WHERE id = ?"), &[id.into()]).await?;
    Ok(rows.first().map(Term::from_row))
}

pub async fn term_by_slug(app: &App, tax: &str, slug: &str) -> Result<Option<Term>> {
    let rows = app
        .db()
        .query(&format!("SELECT {TERM_COLS} FROM bs_terms WHERE taxonomy = ? AND slug = ?"), &[tax.into(), slug.into()])
        .await?;
    Ok(rows.first().map(Term::from_row))
}

pub async fn term_by_name(app: &App, tax: &str, name: &str) -> Result<Option<Term>> {
    let rows = app
        .db()
        .query(&format!("SELECT {TERM_COLS} FROM bs_terms WHERE taxonomy = ? AND name = ?"), &[tax.into(), name.into()])
        .await?;
    Ok(rows.first().map(Term::from_row))
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct TermListArgs {
    #[serde(default)]
    pub search: Option<String>,
    #[serde(default)]
    pub hide_empty: bool,
    #[serde(default)]
    pub parent: Option<i64>,
    /// "name" (default), "count", "id", "slug", "description"
    #[serde(default)]
    pub orderby: Option<String>,
    #[serde(default)]
    pub desc: bool,
}

pub async fn terms_list(app: &App, tax: &str, args: &TermListArgs) -> Result<Vec<Term>> {
    let mut sql = format!("SELECT {TERM_COLS} FROM bs_terms WHERE taxonomy = ?");
    let mut params: Vec<SqlValue> = vec![tax.into()];
    if let Some(s) = &args.search {
        sql.push_str(" AND (name LIKE ? OR slug LIKE ?)");
        let l = format!("%{}%", wprust_data::like_escape(s));
        params.push(l.clone().into());
        params.push(l.into());
    }
    if args.hide_empty {
        sql.push_str(" AND count > 0");
    }
    if let Some(p) = args.parent {
        sql.push_str(" AND parent_id = ?");
        params.push(p.into());
    }
    let ob = match args.orderby.as_deref() {
        Some("count") => "count",
        Some("id") => "id",
        Some("slug") => "slug",
        Some("description") => "description",
        _ => "name",
    };
    sql.push_str(&format!(" ORDER BY {ob} {}", if args.desc { "DESC" } else { "ASC" }));
    Ok(app.db().query(&sql, &params).await?.iter().map(Term::from_row).collect())
}

/// Terms sorted as a tree (parents before children) with their depth.
pub fn tree(terms: &[Term]) -> Vec<(Term, usize)> {
    fn walk(all: &[Term], parent: i64, depth: usize, out: &mut Vec<(Term, usize)>, seen: &mut std::collections::HashSet<i64>) {
        for t in all.iter().filter(|t| t.parent_id == parent) {
            if seen.insert(t.id) {
                out.push((t.clone(), depth));
                walk(all, t.id, depth + 1, out, seen);
            }
        }
    }
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    walk(terms, 0, 0, &mut out, &mut seen);
    // Orphans (parent missing) at top level.
    for t in terms {
        if !seen.contains(&t.id) {
            out.push((t.clone(), 0));
        }
    }
    out
}

pub async fn term_save(app: &App, id: Option<i64>, tax: &str, name: &str, slug: &str, parent: i64, description: &str) -> Result<i64> {
    if !app.reg.taxonomies.contains_key(tax) {
        bail!("unknown taxonomy '{tax}'");
    }
    let name = name.trim();
    if name.is_empty() {
        bail!("A name is required for this term.");
    }
    let mut slug = util::slugify(if slug.trim().is_empty() { name } else { slug });
    if slug.is_empty() {
        slug = format!("term-{}", util::random_hex(3));
    }
    // Unique slug inside the taxonomy.
    let base = slug.clone();
    let mut n = 2;
    while let Some(t) = term_by_slug(app, tax, &slug).await? {
        if Some(t.id) == id {
            break;
        }
        slug = format!("{base}-{n}");
        n += 1;
    }
    if let Some(id) = id {
        if parent == id {
            bail!("a term cannot be its own parent");
        }
        app.db()
            .execute(
                "UPDATE bs_terms SET name = ?, slug = ?, parent_id = ?, description = ? WHERE id = ? AND taxonomy = ?",
                &[name.into(), slug.into(), parent.into(), description.into(), id.into(), tax.into()],
            )
            .await?;
        Ok(id)
    } else {
        if let Some(t) = term_by_name(app, tax, name).await? {
            if t.parent_id == parent {
                bail!("A term with the name provided already exists with this parent.");
            }
        }
        let r = app
            .db()
            .execute(
                "INSERT INTO bs_terms (taxonomy, name, slug, description, parent_id, count, term_order) VALUES (?, ?, ?, ?, ?, 0, 0)",
                &[tax.into(), name.into(), slug.into(), description.into(), parent.into()],
            )
            .await?;
        crate::cache::invalidate(app, vec![format!("taxonomy:{tax}")]);
        Ok(r.last_insert_id)
    }
}

pub async fn ensure_term(app: &App, tax: &str, name: &str, slug: &str) -> Result<i64> {
    if let Some(t) = term_by_slug(app, tax, slug).await? {
        return Ok(t.id);
    }
    term_save(app, None, tax, name, slug, 0, "").await
}

pub async fn term_delete(app: &App, id: i64) -> Result<()> {
    let Some(t) = term_get(app, id).await? else { bail!("term {id} does not exist") };
    if t.taxonomy == "category" && t.slug == "uncategorized" {
        bail!("the default category cannot be deleted");
    }
    let objects: Vec<i64> = app.db().query("SELECT object_id FROM bs_term_rel WHERE term_id = ?", &[id.into()]).await?.iter().map(|r| r.i64("object_id")).collect();
    app.db()
        .batch(&[
            ("UPDATE bs_terms SET parent_id = ? WHERE parent_id = ?".into(), vec![t.parent_id.into(), id.into()]),
            ("DELETE FROM bs_term_rel WHERE term_id = ?".into(), vec![id.into()]),
            ("DELETE FROM bs_terms WHERE id = ?".into(), vec![id.into()]),
            ("DELETE FROM bs_meta WHERE object_type = 'term' AND object_id = ?".into(), vec![id.into()]),
        ])
        .await?;
    // Posts left without a category fall back to the default one.
    if t.taxonomy == "category" {
        for o in objects {
            let left = object_terms(app, &[o], Some("category")).await?;
            if left.get(&o).map(|v| v.is_empty()).unwrap_or(true) {
                let unc = ensure_term(app, "category", "Uncategorized", "uncategorized").await?;
                set_object_terms(app, o, "category", &[unc]).await?;
            }
        }
    }
    Ok(())
}

/// Resolves ids / slugs / names to term ids; unknown names create terms in flat taxonomies.
pub async fn resolve_terms(app: &App, tax: &str, v: &Json) -> Result<Vec<i64>> {
    let items: Vec<Json> = match v {
        Json::Array(a) => a.clone(),
        Json::String(s) => s.split(',').map(|x| Json::String(x.trim().to_string())).filter(|x| x.as_str() != Some("")).collect(),
        Json::Null => vec![],
        other => vec![other.clone()],
    };
    let mut ids = Vec::new();
    for it in items {
        if let Some(id) = it.as_i64().or_else(|| it.as_str().and_then(|s| s.parse::<i64>().ok())) {
            if term_get(app, id).await?.map(|t| t.taxonomy == tax).unwrap_or(false) {
                ids.push(id);
                continue;
            }
        }
        let s = it.as_str().unwrap_or("").trim().to_string();
        if s.is_empty() {
            continue;
        }
        if let Some(t) = term_by_slug(app, tax, &util::slugify(&s)).await? {
            ids.push(t.id);
        } else if let Some(t) = term_by_name(app, tax, &s).await? {
            ids.push(t.id);
        } else {
            ids.push(term_save(app, None, tax, &s, "", 0, "").await?);
        }
    }
    ids.sort();
    ids.dedup();
    Ok(ids)
}

pub async fn set_object_terms(app: &App, object_id: i64, tax: &str, term_ids: &[i64]) -> Result<()> {
    let db = app.db();
    let old: Vec<i64> = db
        .query("SELECT r.term_id FROM bs_term_rel r JOIN bs_terms t ON t.id = r.term_id WHERE r.object_id = ? AND t.taxonomy = ?", &[object_id.into(), tax.into()])
        .await?
        .iter()
        .map(|r| r.i64("term_id"))
        .collect();
    let mut stmts: Vec<(String, Vec<SqlValue>)> = Vec::new();
    for o in &old {
        if !term_ids.contains(o) {
            stmts.push(("DELETE FROM bs_term_rel WHERE object_id = ? AND term_id = ?".into(), vec![object_id.into(), (*o).into()]));
        }
    }
    for n in term_ids {
        if !old.contains(n) {
            stmts.push(("INSERT INTO bs_term_rel (object_id, term_id) VALUES (?, ?)".into(), vec![object_id.into(), (*n).into()]));
        }
    }
    if !stmts.is_empty() {
        db.batch(&stmts).await?;
    }
    crate::cache::invalidate(app, vec![format!("taxonomy:{tax}")]);
    let mut touched: Vec<i64> = old.clone();
    touched.extend_from_slice(term_ids);
    recount(app, &touched).await
}

/// Recomputes term counts (published objects only, like WordPress).
pub async fn recount(app: &App, ids: &[i64]) -> Result<()> {
    for id in ids {
        app.db()
            .execute(
                "UPDATE bs_terms SET count = (SELECT COUNT(*) FROM bs_term_rel r JOIN bs_posts p ON p.id = r.object_id WHERE r.term_id = ? AND p.status = 'publish') WHERE id = ?",
                &[(*id).into(), (*id).into()],
            )
            .await?;
    }
    Ok(())
}

/// Terms of several objects: object id -> terms (optionally one taxonomy).
pub async fn object_terms(app: &App, ids: &[i64], tax: Option<&str>) -> Result<HashMap<i64, Vec<Term>>> {
    let mut out: HashMap<i64, Vec<Term>> = HashMap::new();
    if ids.is_empty() {
        return Ok(out);
    }
    let ph = vec!["?"; ids.len()].join(",");
    let mut params: Vec<SqlValue> = ids.iter().map(|i| SqlValue::Int(*i)).collect();
    let mut sql = format!(
        "SELECT r.object_id, t.id, t.taxonomy, t.name, t.slug, t.description, t.parent_id, t.count FROM bs_term_rel r JOIN bs_terms t ON t.id = r.term_id WHERE r.object_id IN ({ph})"
    );
    if let Some(t) = tax {
        sql.push_str(" AND t.taxonomy = ?");
        params.push(t.into());
    }
    sql.push_str(" ORDER BY t.name");
    for r in app.db().query(&sql, &params).await? {
        out.entry(r.i64("object_id")).or_default().push(Term::from_row(&r));
    }
    Ok(out)
}

/// A term and all its descendants (for `include_children`).
pub async fn descendants(app: &App, tax: &str, id: i64) -> Result<Vec<i64>> {
    let all = terms_list(app, tax, &TermListArgs::default()).await?;
    let mut out = vec![id];
    let mut i = 0;
    while i < out.len() {
        let cur = out[i];
        for t in all.iter().filter(|t| t.parent_id == cur) {
            if !out.contains(&t.id) {
                out.push(t.id);
            }
        }
        i += 1;
    }
    Ok(out)
}

pub fn term_view(app: &App, t: &Term, lang: Option<&str>) -> Json {
    json!({
        "id": t.id, "taxonomy": t.taxonomy, "name": t.name, "slug": t.slug, "description": t.description,
        "parent_id": t.parent_id, "count": t.count, "url": term_url(app, t, lang)
    })
}

/// Removes shortcode tags from text (for automatic excerpts), like strip_shortcodes().
pub fn strip_shortcodes(s: &str) -> String {
    let re = regex::Regex::new(r"\[/?[a-z0-9_-]+(?:\s[^\]]*)?\]").unwrap();
    re.replace_all(s, "").to_string()
}
