//! Comments, WordPress-like: one table for every kind (`type` "comment", or "review" for a shop),
//! the moderation rules of Settings > Discussion, threads for themes, the front form
//! (POST /comment-post, like wp-comments-post.php) and e-mail notifications.

use crate::app::App;
use crate::content::{self, Post};
use crate::server::Req;
use crate::users::User;
use crate::util;
use anyhow::{bail, Result};
use wprust_data::{Row, SqlValue};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};
use std::collections::HashMap;

/// Stored statuses ("hold" = awaiting moderation, as in WordPress' comment_approved = 0).
pub const STATUSES: &[&str] = &["approved", "hold", "spam", "trash"];

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Comment {
    pub id: i64,
    pub post_id: i64,
    pub parent_id: i64,
    pub user_id: i64,
    pub author: String,
    pub author_email: String,
    pub author_url: String,
    pub author_ip: String,
    pub agent: String,
    pub content: String,
    pub status: String,
    #[serde(rename = "type")]
    pub ctype: String,
    pub created: String,
}

const COLS: &str = "id, post_id, parent_id, user_id, author, author_email, author_url, author_ip, agent, content, status, type, created";

impl Comment {
    fn from_row(r: &Row) -> Comment {
        Comment {
            id: r.i64("id"),
            post_id: r.i64("post_id"),
            parent_id: r.i64("parent_id"),
            user_id: r.i64("user_id"),
            author: r.str("author"),
            author_email: r.str("author_email"),
            author_url: r.str("author_url"),
            author_ip: r.str("author_ip"),
            agent: r.str("agent"),
            content: r.str("content"),
            status: r.str("status"),
            ctype: r.str("type"),
            created: r.str("created"),
        }
    }
}

fn opt_bool(app: &App, key: &str) -> bool {
    app.settings.get_bool(&app.reg, "discussion", key)
}
fn opt_i64(app: &App, key: &str) -> i64 {
    app.settings.get_i64(&app.reg, "discussion", key)
}
fn opt_str(app: &App, key: &str) -> String {
    app.settings.get_str(&app.reg, "discussion", key)
}

pub async fn get(app: &App, id: i64) -> Result<Option<Comment>> {
    let rows = app.db().query(&format!("SELECT {COLS} FROM bs_comments WHERE id = ?"), &[id.into()]).await?;
    Ok(rows.first().map(Comment::from_row))
}

/// Arguments of `list`. `status`: "all" (approved + awaiting), "approved", "hold", "spam", "trash".
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ListArgs {
    pub post_id: Option<i64>,
    pub status: Option<String>,
    #[serde(rename = "type")]
    pub ctype: Option<String>,
    pub search: Option<String>,
    pub user_id: Option<i64>,
    pub page: Option<u32>,
    pub per_page: Option<u32>,
    /// "asc" or "desc" (default).
    pub order: Option<String>,
    /// comment_author, comment_post_ID or comment_date (default), as in edit-comments.php.
    pub orderby: Option<String>,
}

pub async fn list(app: &App, a: &ListArgs) -> Result<(Vec<Comment>, i64)> {
    let mut wh: Vec<String> = vec![];
    let mut p: Vec<SqlValue> = vec![];
    match a.status.as_deref().unwrap_or("all") {
        "all" | "" => wh.push("status IN ('approved','hold')".into()),
        s => {
            wh.push("status = ?".into());
            p.push(s.into());
        }
    }
    if let Some(id) = a.post_id {
        wh.push("post_id = ?".into());
        p.push(id.into());
    }
    if let Some(t) = a.ctype.as_deref().filter(|t| !t.is_empty() && *t != "all") {
        wh.push("type = ?".into());
        p.push(t.into());
    }
    if let Some(u) = a.user_id {
        wh.push("user_id = ?".into());
        p.push(u.into());
    }
    if let Some(s) = a.search.as_deref().filter(|s| !s.is_empty()) {
        let like = format!("%{}%", s.replace('%', "\\%").replace('_', "\\_"));
        wh.push("(author LIKE ? OR author_email LIKE ? OR author_url LIKE ? OR author_ip LIKE ? OR content LIKE ?)".into());
        for _ in 0..5 {
            p.push(like.clone().into());
        }
    }
    let w = format!("WHERE {}", wh.join(" AND "));
    let total = app.db().query(&format!("SELECT COUNT(*) AS n FROM bs_comments {w}"), &p).await?.first().map(|r| r.i64("n")).unwrap_or(0);
    let per = a.per_page.unwrap_or(20).clamp(1, 1000) as i64;
    let page = a.page.unwrap_or(1).max(1) as i64;
    let dir = if a.order.as_deref() == Some("asc") { "ASC" } else { "DESC" };
    let col = match a.orderby.as_deref() {
        Some("comment_author") => "author",
        Some("comment_post_ID") => "post_id",
        _ => "created",
    };
    let rows = app.db().query(&format!("SELECT {COLS} FROM bs_comments {w} ORDER BY {col} {dir}, id {dir} LIMIT {per} OFFSET {}", (page - 1) * per), &p).await?;
    Ok((rows.iter().map(Comment::from_row).collect(), total))
}

/// Number of comments per status (all types, or one post).
pub async fn counts(app: &App, post_id: Option<i64>) -> Result<HashMap<String, i64>> {
    let (w, p): (&str, Vec<SqlValue>) = match post_id {
        Some(id) => ("WHERE post_id = ?", vec![id.into()]),
        None => ("", vec![]),
    };
    let rows = app.db().query(&format!("SELECT status, COUNT(*) AS n FROM bs_comments {w} GROUP BY status"), &p).await?;
    Ok(rows.iter().map(|r| (r.str("status"), r.i64("n"))).collect())
}

/// Comments awaiting moderation (the menu bubble); 0 when the table is not there yet.
pub async fn pending_count(app: &App) -> i64 {
    app.db().query("SELECT COUNT(*) AS n FROM bs_comments WHERE status = 'hold'", &[]).await.ok().and_then(|r| r.first().map(|r| r.i64("n"))).unwrap_or(0)
}

/// (approved, awaiting) per post, for the Comments column of the post lists.
pub async fn post_counts(app: &App, ids: &[i64]) -> Result<HashMap<i64, (i64, i64)>> {
    let mut out = HashMap::new();
    if ids.is_empty() {
        return Ok(out);
    }
    let marks = vec!["?"; ids.len()].join(",");
    let p: Vec<SqlValue> = ids.iter().map(|i| (*i).into()).collect();
    for r in app.db().query(&format!("SELECT post_id, status, COUNT(*) AS n FROM bs_comments WHERE post_id IN ({marks}) AND status IN ('approved','hold') GROUP BY post_id, status"), &p).await? {
        let e = out.entry(r.i64("post_id")).or_insert((0, 0));
        if r.str("status") == "approved" {
            e.0 = r.i64("n");
        } else {
            e.1 = r.i64("n");
        }
    }
    Ok(out)
}

/// Whether new comments are accepted on a post: its own Discussion box ("comment_status" meta),
/// else the site default for types that support comments; old posts may be closed automatically.
pub async fn comments_open(app: &App, p: &Post) -> Result<bool> {
    let supports = app.reg.types.get(&p.ptype).map(|t| t.supports("comments")).unwrap_or(false);
    if !supports || p.status != "publish" {
        return Ok(false);
    }
    let own = crate::meta::get(app, &content::db_for(app, &p.ptype), &crate::meta::Obj::post(&p.ptype, p.id), "comment_status", None).await?;
    let open = match own.as_str() {
        Some("open") => true,
        Some("closed") => false,
        _ => opt_str(app, "default_comment_status") == "open",
    };
    if open && opt_bool(app, "close_comments_for_old_posts") {
        let days = opt_i64(app, "close_comments_days_old").max(1);
        if let Some(d) = util::parse_dt(&p.created) {
            if chrono::Utc::now().naive_utc() - d > chrono::Duration::days(days) {
                return Ok(false);
            }
        }
    }
    Ok(open)
}

/// A new comment, as submitted (front form, admin reply, MCP or a plugin).
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct NewComment {
    pub post_id: i64,
    #[serde(default)]
    pub parent_id: i64,
    #[serde(default)]
    pub user_id: i64,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub author_email: String,
    #[serde(default)]
    pub author_url: String,
    #[serde(default)]
    pub author_ip: String,
    #[serde(default)]
    pub agent: String,
    pub content: String,
    /// "comment" when empty.
    #[serde(default, rename = "type")]
    pub ctype: String,
    /// Decided by `moderate` when empty.
    #[serde(default)]
    pub status: String,
}

fn words_match(list: &str, hay: &[&str]) -> bool {
    list.lines().map(str::trim).filter(|w| !w.is_empty()).any(|w| {
        let w = w.to_lowercase();
        hay.iter().any(|h| h.to_lowercase().contains(&w))
    })
}

/// Status of a new comment by the rules of Settings > Discussion (check_comment + wp_allow_comment).
pub async fn moderate(app: &App, c: &NewComment, user: Option<&User>) -> Result<String> {
    if user.map(|u| app.user_can(u, "moderate_comments")).unwrap_or(false) {
        return Ok("approved".into());
    }
    let hay = [c.author.as_str(), c.author_email.as_str(), c.author_url.as_str(), c.content.as_str(), c.author_ip.as_str(), c.agent.as_str()];
    if words_match(&opt_str(app, "disallowed_keys"), &hay) {
        return Ok("spam".into());
    }
    let max_links = opt_i64(app, "comment_max_links");
    let links = c.content.to_lowercase().matches("<a ").count() as i64 + c.content.matches("http://").count() as i64 + c.content.matches("https://").count() as i64;
    if max_links > 0 && links >= max_links {
        return Ok("hold".into());
    }
    if words_match(&opt_str(app, "moderation_keys"), &hay) || opt_bool(app, "comment_moderation") {
        return Ok("hold".into());
    }
    if opt_bool(app, "comment_previously_approved") {
        let known = !c.author_email.is_empty()
            && !app
                .db()
                .query("SELECT id FROM bs_comments WHERE author_email = ? AND status = 'approved' LIMIT 1", &[c.author_email.clone().into()])
                .await?
                .is_empty();
        if !known {
            return Ok("hold".into());
        }
    }
    Ok("approved".into())
}

fn clip(s: &str, n: usize) -> String {
    s.trim().chars().take(n).collect()
}

/// Stores a comment as given (the caller has decided its status); returns the id.
pub async fn insert(app: &App, c: NewComment) -> Result<i64> {
    let Some(post) = content::get(app, c.post_id).await? else { bail!("post {} does not exist", c.post_id) };
    if c.parent_id > 0 {
        match get(app, c.parent_id).await? {
            Some(parent) if parent.post_id == post.id => {}
            _ => bail!("the parent comment does not belong to this post"),
        }
    }
    let text = crate::security::sanitize_html(&clip(&c.content, 65525));
    if text.trim().is_empty() {
        bail!("empty comment");
    }
    let status = if STATUSES.contains(&c.status.as_str()) { c.status.clone() } else { "hold".into() };
    let ctype = if c.ctype.is_empty() { "comment".to_string() } else { clip(&c.ctype, 20) };
    let r = app
        .db()
        .execute(
            "INSERT INTO bs_comments (post_id, parent_id, user_id, author, author_email, author_url, author_ip, agent, content, status, type, created) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            &[
                post.id.into(),
                c.parent_id.into(),
                c.user_id.into(),
                clip(&c.author, 245).into(),
                clip(&c.author_email, 100).into(),
                clip(&c.author_url, 200).into(),
                clip(&c.author_ip, 45).into(),
                clip(&c.agent, 255).into(),
                text.into(),
                status.into(),
                ctype.into(),
                SqlValue::DateTime(util::now()),
            ],
        )
        .await?;
    crate::cache::invalidate(app, vec![format!("post:{}", post.id), "content".into()]);
    Ok(r.last_insert_id)
}

/// Fires comment_changed (plugins recount ratings).
pub async fn changed(app: &App, id: i64) {
    let doc = match get(app, id).await {
        Ok(Some(c)) => {
            let ptype = content::get(app, c.post_id).await.ok().flatten().map(|p| p.ptype).unwrap_or_default();
            json!({"id": c.id, "post_id": c.post_id, "post_type": ptype, "type": c.ctype, "status": c.status})
        }
        _ => return,
    };
    if let Err(e) = crate::hooks::do_action(app, "comment_changed", &doc).await {
        app.log("warn", "comments", &format!("comment_changed: {e:#}"));
    }
}

/// Meta of comments (rating of reviews...), by comment id.
pub async fn comment_metas(app: &App, ids: &[i64]) -> Result<HashMap<i64, serde_json::Map<String, Json>>> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let kinds: HashMap<i64, String> = ids.iter().map(|i| (*i, "comment".to_string())).collect();
    crate::meta::load_many(app, app.db(), "comment", &kinds, None).await
}

pub async fn set_meta(app: &App, id: i64, key: &str, value: &Json) -> Result<()> {
    crate::meta::set(app, app.db(), &meta_obj(id), key, value, None).await
}

pub async fn set_status(app: &App, id: i64, status: &str) -> Result<()> {
    if !STATUSES.contains(&status) {
        bail!("unknown comment status {status}");
    }
    let Some(c) = get(app, id).await? else { bail!("comment {id} does not exist") };
    app.db().execute("UPDATE bs_comments SET status = ? WHERE id = ?", &[status.into(), id.into()]).await?;
    // The status before trash/spam is kept, so Restore / Not Spam can bring it back.
    if (status == "trash" || status == "spam") && c.status != "trash" && c.status != "spam" {
        crate::meta::set(app, app.db(), &meta_obj(id), "_previous_status", &json!(c.status), None).await?;
    }
    crate::cache::invalidate(app, vec![format!("post:{}", c.post_id), "content".into()]);
    changed(app, id).await;
    Ok(())
}

/// Restore from the trash or "Not Spam": back to the status it had before.
pub async fn restore(app: &App, id: i64) -> Result<()> {
    let prev = crate::meta::get(app, app.db(), &meta_obj(id), "_previous_status", None).await?;
    let to = prev.as_str().filter(|s| *s == "approved" || *s == "hold").unwrap_or("hold").to_string();
    set_status(app, id, &to).await
}

fn meta_obj(id: i64) -> crate::meta::Obj<'static> {
    crate::meta::Obj { table: "comment", kind: "comment", id }
}

/// Editable fields of a comment (Edit Comment screen, MCP).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct CommentEdit {
    pub author: Option<String>,
    pub author_email: Option<String>,
    pub author_url: Option<String>,
    pub content: Option<String>,
    pub status: Option<String>,
    pub created: Option<String>,
}

pub async fn update(app: &App, id: i64, e: CommentEdit) -> Result<()> {
    let Some(mut c) = get(app, id).await? else { bail!("comment {id} does not exist") };
    if let Some(v) = e.author {
        c.author = clip(&v, 245);
    }
    if let Some(v) = e.author_email {
        c.author_email = clip(&v, 100);
    }
    if let Some(v) = e.author_url {
        c.author_url = clip(&v, 200);
    }
    if let Some(v) = e.content {
        c.content = crate::security::sanitize_html(&clip(&v, 65525));
    }
    if let Some(v) = e.created.filter(|v| util::parse_dt(v).is_some()) {
        c.created = v;
    }
    app.db()
        .execute(
            "UPDATE bs_comments SET author = ?, author_email = ?, author_url = ?, content = ?, created = ? WHERE id = ?",
            &[c.author.into(), c.author_email.into(), c.author_url.into(), c.content.into(), SqlValue::DateTime(c.created), id.into()],
        )
        .await?;
    if let Some(s) = e.status.filter(|s| !s.is_empty() && *s != c.status) {
        set_status(app, id, &s).await?;
    }
    crate::cache::invalidate(app, vec![format!("post:{}", c.post_id), "content".into()]);
    changed(app, id).await;
    Ok(())
}

/// Deletes a comment for good; its replies move up to its parent, as in WordPress.
pub async fn delete(app: &App, id: i64) -> Result<()> {
    let Some(c) = get(app, id).await? else { return Ok(()) };
    app.db()
        .batch(&[
            ("UPDATE bs_comments SET parent_id = ? WHERE parent_id = ?".into(), vec![c.parent_id.into(), id.into()]),
            ("DELETE FROM bs_meta WHERE object_type = 'comment' AND object_id = ?".into(), vec![id.into()]),
            ("DELETE FROM bs_comments WHERE id = ?".into(), vec![id.into()]),
        ])
        .await?;
    crate::cache::invalidate(app, vec![format!("post:{}", c.post_id), "content".into()]);
    let ptype = content::get(app, c.post_id).await.ok().flatten().map(|p| p.ptype).unwrap_or_default();
    let _ = crate::hooks::do_action(app, "comment_changed", &json!({"id": id, "post_id": c.post_id, "post_type": ptype, "type": c.ctype, "status": "deleted"})).await;
    Ok(())
}

/// Removes every comment of a post deleted for good.
pub async fn delete_for_post(app: &App, post_id: i64) -> Result<()> {
    app.db()
        .batch(&[
            ("DELETE FROM bs_meta WHERE object_type = 'comment' AND object_id IN (SELECT id FROM bs_comments WHERE post_id = ?)".into(), vec![post_id.into()]),
            ("DELETE FROM bs_comments WHERE post_id = ?".into(), vec![post_id.into()]),
        ])
        .await?;
    Ok(())
}

/// Admin URL of the moderation queue (for notifications).
fn admin_url(app: &App, path: &str) -> String {
    format!("{}{}/{path}", app.site_url(), app.cfg().admin_base())
}

/// E-mails of Settings > Discussion: "Anyone posts a comment" (post author) and
/// "A comment is held for moderation" (site admin).
pub async fn notify(app: &App, id: i64) {
    let Ok(Some(c)) = get(app, id).await else { return };
    let Ok(Some(p)) = content::get(app, c.post_id).await else { return };
    let site = app.settings.get_str(&app.reg, "general", "blogname");
    let text = util::strip_tags(&c.content);
    if c.status == "hold" && opt_bool(app, "moderation_notify") {
        let to = app.settings.get_str(&app.reg, "general", "admin_email");
        if !to.is_empty() {
            let body = format!(
                "A new comment on the post \"{}\" is waiting for your approval\n\nAuthor: {} ({})\nComment:\n{}\n\nApprove it: {}\nModeration queue: {}\n",
                p.title,
                c.author,
                c.author_email,
                text,
                admin_url(app, &format!("comment?action=editcomment&c={}", c.id)),
                admin_url(app, "edit-comments?comment_status=moderated")
            );
            if let Err(e) = crate::mail::send_async(app, &to, &format!("[{site}] Please moderate: \"{}\"", p.title), &body).await {
                app.log("warn", "comments", &format!("moderation mail: {e:#}"));
            }
        }
    }
    if c.status == "approved" && opt_bool(app, "comments_notify") && p.author_id > 0 && p.author_id != c.user_id {
        if let Ok(Some(author)) = crate::users::get(app, p.author_id).await {
            if !author.email.is_empty() && author.email != c.author_email {
                let link = content::permalink(app, &p, None).await.unwrap_or_default();
                let body = format!("New comment on your post \"{}\"\nAuthor: {}\nComment:\n{}\n\nYou can see all comments on this post here:\n{link}#comments\n", p.title, c.author, text);
                if let Err(e) = crate::mail::send_async(app, &author.email, &format!("[{site}] Comment: \"{}\"", p.title), &body).await {
                    app.log("warn", "comments", &format!("comment mail: {e:#}"));
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Front: the form and the thread
// ---------------------------------------------------------------------------

/// Signed form token "<unix time>.<signature>": a bot that posts without loading the page,
/// or faster than a person can type, is refused; works for cached pages for a week.
pub fn form_token(app: &App, post_id: i64) -> String {
    let ts = chrono::Utc::now().timestamp();
    format!("{ts}.{}", token_sig(app, post_id, ts))
}

fn token_sig(app: &App, post_id: i64, ts: i64) -> String {
    util::sha256_hex(format!("{}|comment|{post_id}|{ts}", app.secret).as_bytes())[..16].to_string()
}

fn token_ok(app: &App, post_id: i64, token: &str) -> bool {
    let Some((ts, sig)) = token.split_once('.') else { return false };
    let Ok(ts) = ts.parse::<i64>() else { return false };
    let age = chrono::Utc::now().timestamp() - ts;
    (2..=7 * 86400).contains(&age) && token_sig(app, post_id, ts) == sig
}

/// The hash that lets a guest see their own comment while it waits for moderation.
pub fn moderation_hash(app: &App, id: i64) -> String {
    util::sha256_hex(format!("{}|unapproved|{id}", app.secret).as_bytes())[..12].to_string()
}

/// Handles POST /comment-post. Ok(redirect URL) or Err(message for the visitor).
pub async fn submit(app: &App, req: &Req, form: &HashMap<String, String>) -> std::result::Result<String, String> {
    let f = |k: &str| form.get(k).map(|s| s.trim().to_string()).unwrap_or_default();
    let post_id: i64 = f("comment_post_ID").parse().unwrap_or(0);
    let post = match content::get(app, post_id).await {
        Ok(Some(p)) if p.status == "publish" && app.reg.types.get(&p.ptype).map(|t| t.public).unwrap_or(false) => p,
        _ => return Err("Sorry, this post is not available.".into()),
    };
    if !comments_open(app, &post).await.unwrap_or(false) {
        return Err("Sorry, comments are closed for this item.".into());
    }
    // Honeypot: people do not see this field, bots fill it in.
    if !f("bs_hp").is_empty() || !token_ok(app, post_id, &f("bs_token")) {
        crate::security::event(app, "comment_refused", &req.ip, None, &format!("post {post_id}"));
        return Err("Your comment could not be accepted. Please go back, reload the page and try again.".into());
    }
    if !crate::security::limiter().allow("comment", &req.ip, opt_i64(app, "comments_per_minute").max(1) as u32) {
        return Err("You are posting comments too quickly. Slow down.".into());
    }
    let user = req.user.as_ref();
    let mut c = NewComment {
        post_id,
        parent_id: f("comment_parent").parse().unwrap_or(0),
        content: f("comment"),
        author_ip: req.ip.clone(),
        agent: req.headers.get(http::header::USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or("").to_string(),
        ..Default::default()
    };
    match user {
        Some(u) => {
            c.user_id = u.id;
            c.author = u.display_name.clone();
            c.author_email = u.email.clone();
            c.author_url = u.url.clone();
        }
        None => {
            if opt_bool(app, "comment_registration") {
                return Err("Sorry, you must be logged in to comment.".into());
            }
            c.author = f("author");
            c.author_email = f("email");
            c.author_url = f("url");
            if !c.author_url.is_empty() && !c.author_url.starts_with("http://") && !c.author_url.starts_with("https://") {
                c.author_url = format!("https://{}", c.author_url);
            }
            if opt_bool(app, "require_name_email") {
                if c.author.is_empty() || c.author_email.is_empty() {
                    return Err("Please fill the required fields (name, email).".into());
                }
                if !c.author_email.contains('@') || c.author_email.len() < 6 {
                    return Err("Please enter a valid email address.".into());
                }
            }
            if c.author.is_empty() {
                c.author = "Anonymous".into();
            }
        }
    }
    if c.content.is_empty() {
        return Err("Please type your comment text.".into());
    }
    // Duplicate detection, as in WordPress.
    let dup = app
        .db()
        .query("SELECT id FROM bs_comments WHERE post_id = ? AND content = ? AND (author_email = ? OR author = ?) LIMIT 1", &[post_id.into(), crate::security::sanitize_html(&clip(&c.content, 65525)).into(), c.author_email.clone().into(), c.author.clone().into()])
        .await
        .map(|r| !r.is_empty())
        .unwrap_or(false);
    if dup {
        return Err("Duplicate comment detected; it looks as though you have already said that!".into());
    }
    if c.parent_id > 0 && !opt_bool(app, "thread_comments") {
        c.parent_id = 0;
    }
    let form_doc: serde_json::Map<String, Json> = form.iter().filter(|(k, _)| !["bs_token", "bs_hp"].contains(&k.as_str())).map(|(k, v)| (k.clone(), json!(v))).collect();
    let pre = crate::hooks::apply_filters(app, "comment_pre_save", json!({"type": "comment", "meta": {}, "error": null}), &json!({"post_id": post.id, "post_type": post.ptype, "form": form_doc, "user_id": user.map(|u| u.id)}))
        .await
        .map_err(|e| e.to_string())?;
    if let Some(err) = pre["error"].as_str().filter(|e| !e.is_empty()) {
        return Err(err.to_string());
    }
    c.ctype = pre["type"].as_str().unwrap_or("comment").to_string();
    c.status = moderate(app, &c, user).await.map_err(|e| e.to_string())?;
    let id = insert(app, c).await.map_err(|e| {
        app.log("warn", "comments", &format!("insert: {e:#}"));
        "Your comment could not be saved.".to_string()
    })?;
    if let Some(meta) = pre["meta"].as_object() {
        for (k, v) in meta {
            if let Err(e) = crate::meta::set(app, app.db(), &meta_obj(id), k, v, None).await {
                app.log("warn", "comments", &format!("comment meta {k}: {e:#}"));
            }
        }
    }
    changed(app, id).await;
    notify(app, id).await;
    let lang = Some(f("lang")).filter(|l| !l.is_empty() && app.cfg().site.languages.contains(l));
    let link = content::permalink(app, &post, lang.as_deref()).await.unwrap_or_else(|_| app.site_url());
    let status = get(app, id).await.ok().flatten().map(|c| c.status).unwrap_or_default();
    let link = match comment_page(app, id).await {
        Ok(Some((n, default_page))) => page_url(&link, n, default_page).trim_end_matches("#comments").to_string(),
        _ => link,
    };
    let sep = if link.contains('?') { '&' } else { '?' };
    Ok(match status.as_str() {
        "approved" => format!("{link}#comment-{id}"),
        "hold" => format!("{link}{sep}unapproved={id}&moderation-hash={}#comment-{id}", moderation_hash(app, id)),
        _ => format!("{link}#respond"),
    })
}

/// URL of comment page n (the default page has no cpage parameter).
fn page_url(link: &str, n: usize, default_page: usize) -> String {
    if n == default_page {
        format!("{link}#comments")
    } else {
        format!("{link}{}cpage={n}#comments", if link.contains('?') { '&' } else { '?' })
    }
}

/// The comment page of a comment and the default page, when comments are broken into pages.
async fn comment_page(app: &App, id: i64) -> Result<Option<(usize, usize)>> {
    if !opt_bool(app, "page_comments") {
        return Ok(None);
    }
    let Some(mut top) = get(app, id).await? else { return Ok(None) };
    let threaded = opt_bool(app, "thread_comments");
    // The thread's top-level comment decides the page.
    for _ in 0..32 {
        if !threaded || top.parent_id == 0 {
            break;
        }
        match get(app, top.parent_id).await? {
            Some(p) => top = p,
            None => break,
        }
    }
    let per = opt_i64(app, "comments_per_page").max(1) as usize;
    let tops = if threaded { " AND parent_id = 0" } else { "" };
    let count = |extra: &'static str, with_pos: bool| {
        let mut p: Vec<SqlValue> = vec![top.post_id.into(), top.ctype.clone().into(), top.id.into()];
        if with_pos {
            p.extend([SqlValue::DateTime(top.created.clone()), SqlValue::DateTime(top.created.clone()), top.id.into()]);
        }
        (format!("SELECT COUNT(*) AS n FROM bs_comments WHERE post_id = ? AND type = ? AND (status = 'approved' OR id = ?){tops}{extra}"), p)
    };
    let (sql, p) = count(" AND (created < ? OR (created = ? AND id < ?))", true);
    let before = app.db().query(&sql, &p).await?.first().map(|r| r.i64("n")).unwrap_or(0) as usize;
    let (sql, p) = count("", false);
    let total = (app.db().query(&sql, &p).await?.first().map(|r| r.i64("n")).unwrap_or(1) as usize).div_ceil(per).max(1);
    let default_page = if opt_str(app, "default_comments_page") == "oldest" { 1 } else { total };
    Ok(Some((before / per + 1, default_page)))
}

/// Set-Cookie values for the comment author fields: kept with the opt-in, cleared without it
/// (wp_set_comment_cookies). Logged-in users get none.
pub fn author_cookies(app: &App, form: &HashMap<String, String>, logged_in: bool) -> Vec<String> {
    if logged_in || !opt_bool(app, "show_comments_cookies_opt_in") {
        return Vec::new();
    }
    let secure = if app.site_url().starts_with("https://") { "; Secure" } else { "" };
    let keep = form.get("wp-comment-cookies-consent").is_some_and(|v| v == "yes");
    [("bs_comment_author", "author"), ("bs_comment_author_email", "email"), ("bs_comment_author_url", "url")]
        .iter()
        .map(|(name, field)| {
            if keep {
                let v = urlencoding(form.get(*field).map(|s| s.trim()).unwrap_or(""));
                format!("{name}={v}; Path=/; Max-Age=29980800; SameSite=Lax{secure}")
            } else {
                format!("{name}=; Path=/; Max-Age=0; SameSite=Lax{secure}")
            }
        })
        .collect()
}

fn initials(name: &str) -> String {
    name.split_whitespace().filter_map(|w| w.chars().next()).take(2).collect::<String>().to_uppercase()
}

/// Everything a theme needs for the comments block of a post: `comments(post)` in templates.
/// { open, count, items: tree [{id, author, author_url, date, content, depth, pending, children}],
///   form: {action, token, post_id, require_name_email, must_log_in, login_url, user, max_depth} }
pub async fn thread(app: &App, post: &Post, req_query: &HashMap<String, String>, user: Option<&User>, lang: Option<&str>, ctype: &str) -> Result<Json> {
    let open = comments_open(app, post).await?;
    // Guests see their own comment awaiting moderation through the link they were sent back with.
    let own_pending: Option<i64> = req_query
        .get("unapproved")
        .and_then(|v| v.parse().ok())
        .filter(|id| req_query.get("moderation-hash").map(|h| *h == moderation_hash(app, *id)).unwrap_or(false));
    let mut sql = format!("SELECT {COLS} FROM bs_comments WHERE post_id = ? AND type = ? AND (status = 'approved'");
    let mut p: Vec<SqlValue> = vec![post.id.into(), ctype.into()];
    if let Some(u) = user {
        sql.push_str(" OR (status = 'hold' AND user_id = ?)");
        p.push(u.id.into());
    }
    if let Some(id) = own_pending {
        sql.push_str(" OR (status = 'hold' AND id = ?)");
        p.push(id.into());
    }
    let order = if opt_str(app, "comment_order") == "desc" { "DESC" } else { "ASC" };
    sql.push_str(&format!(") ORDER BY created {order}, id {order}"));
    let rows: Vec<Comment> = app.db().query(&sql, &p).await?.iter().map(Comment::from_row).collect();
    let max_depth = if opt_bool(app, "thread_comments") { opt_i64(app, "thread_comments_depth").clamp(1, 10) } else { 1 };
    let date_fmt = app.settings.get_str(&app.reg, "general", "date_format");
    let time_fmt = app.settings.get_str(&app.reg, "general", "time_format");
    let metas = comment_metas(app, &rows.iter().map(|c| c.id).collect::<Vec<_>>()).await?;
    let view = |c: &Comment| {
        json!({
            "meta": metas.get(&c.id).cloned().unwrap_or_default(),
            "id": c.id, "parent": c.parent_id, "author": c.author, "author_url": c.author_url,
            "initials": initials(&c.author), "by_post_author": c.user_id > 0 && c.user_id == post.author_id,
            "date": c.created, "date_text": format!("{} {}", crate::i18n::format_date(&c.created, &date_fmt), crate::i18n::format_date(&c.created, &time_fmt)),
            "content": util::autop(&c.content), "pending": c.status == "hold", "children": [],
        })
    };
    // Build the tree; replies deeper than the limit are shown at the deepest level.
    fn attach(nodes: &mut Vec<Json>, all: &[Comment], parent: i64, depth: i64, max: i64, view: &dyn Fn(&Comment) -> Json) {
        for c in all.iter().filter(|c| c.parent_id == parent) {
            let mut v = view(c);
            v["depth"] = json!(depth);
            if depth < max {
                let mut kids = vec![];
                attach(&mut kids, all, c.id, depth + 1, max, view);
                v["children"] = json!(kids);
                nodes.push(v);
            } else {
                nodes.push(v);
                attach(nodes, all, c.id, depth, max, view);
            }
        }
    }
    let ids: Vec<i64> = rows.iter().map(|c| c.id).collect();
    // Orphans (parent not visible) become top-level.
    let fixed: Vec<Comment> = rows.iter().cloned().map(|mut c| {
        if c.parent_id > 0 && !ids.contains(&c.parent_id) {
            c.parent_id = 0;
        }
        c
    }).collect();
    let mut items = vec![];
    attach(&mut items, &fixed, 0, 1, max_depth, &view);
    let count = rows.iter().filter(|c| c.status == "approved").count();
    let link = content::permalink(app, post, lang).await.unwrap_or_default();
    let login_url = format!("{}{}/login?redirect_to={}", app.site_url(), app.cfg().admin_base(), urlencoding(&link));
    // Comment pages: top-level threads, numbered oldest -> newest whatever the display order (like WordPress).
    let mut pages = Json::Null;
    if opt_bool(app, "page_comments") && !items.is_empty() {
        let per = opt_i64(app, "comments_per_page").max(1) as usize;
        let total = items.len().div_ceil(per);
        let desc = order == "DESC";
        if desc {
            items.reverse();
        }
        let default_page = if opt_str(app, "default_comments_page") == "oldest" { 1 } else { total };
        let current = req_query.get("cpage").and_then(|v| v.parse::<usize>().ok()).filter(|p| (1..=total).contains(p)).unwrap_or(default_page);
        items = items.into_iter().skip((current - 1) * per).take(per).collect();
        if desc {
            items.reverse();
        }
        if total > 1 {
            let url = |n: usize| page_url(&link, n, default_page);
            pages = json!({
                "current": current, "total": total,
                "prev": (current > 1).then(|| url(current - 1)), "next": (current < total).then(|| url(current + 1)),
                "links": (1..=total).map(|n| json!({"n": n, "url": url(n), "current": n == current})).collect::<Vec<_>>(),
            });
        }
    }
    Ok(json!({
        "open": open,
        "count": count,
        "items": items,
        "pages": pages,
        "form": {
            "action": format!("{}/comment-post", app.site_url()),
            "token": form_token(app, post.id),
            "post_id": post.id,
            "lang": lang.unwrap_or(""),
            "require_name_email": opt_bool(app, "require_name_email"),
            "must_log_in": opt_bool(app, "comment_registration") && user.is_none(),
            "login_url": login_url,
            "user": user.map(|u| json!({"name": u.display_name})),
            "max_depth": max_depth,
            "show_avatars": opt_bool(app, "show_avatars"),
            "cookies_opt_in": opt_bool(app, "show_comments_cookies_opt_in") && user.is_none(),
            "type": ctype,
        }
    }))
}

fn urlencoding(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

/// Admin row/list view of a comment with its post.
pub async fn admin_views(app: &App, list: &[Comment]) -> Result<Vec<Json>> {
    let mut posts: HashMap<i64, Json> = HashMap::new();
    for c in list {
        if posts.contains_key(&c.post_id) {
            continue;
        }
        let v = match content::get(app, c.post_id).await? {
            Some(p) => json!({"id": p.id, "title": if p.title.is_empty() { "(no title)".to_string() } else { p.title.clone() }, "type": p.ptype, "link": content::permalink(app, &p, None).await.unwrap_or_default()}),
            None => json!({"id": c.post_id, "title": "(deleted)", "type": "", "link": ""}),
        };
        posts.insert(c.post_id, v);
    }
    let counts = post_counts(app, &posts.keys().copied().collect::<Vec<_>>()).await?;
    let mut parents: HashMap<i64, String> = HashMap::new();
    for c in list.iter().filter(|c| c.parent_id > 0) {
        if let Some(p) = get(app, c.parent_id).await? {
            parents.insert(c.parent_id, p.author);
        }
    }
    Ok(list
        .iter()
        .map(|c| {
            let (a, h) = counts.get(&c.post_id).copied().unwrap_or((0, 0));
            json!({
                "id": c.id, "post_id": c.post_id, "parent_id": c.parent_id, "parent_author": parents.get(&c.parent_id),
                "author": c.author, "author_email": c.author_email, "author_url": c.author_url, "author_ip": c.author_ip,
                "content": c.content, "status": c.status, "type": c.ctype, "created": c.created, "user_id": c.user_id,
                "post": posts.get(&c.post_id), "post_approved": a, "post_pending": h,
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_lists() {
        assert!(words_match("viagra\n casino \n", &["Best CASINO here"]));
        assert!(!words_match("\n\n", &["anything"]));
        assert!(!words_match("spam", &["hello"]));
    }

    #[test]
    fn initials_of_names() {
        assert_eq!(initials("Ross Sofronov"), "RS");
        assert_eq!(initials("anna"), "A");
        assert_eq!(initials(""), "");
    }
}
