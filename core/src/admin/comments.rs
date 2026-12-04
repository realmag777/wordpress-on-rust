//! Comments: edit-comments.php (list, views, bulk actions), comment.php (row actions without
//! JavaScript, the Edit Comment screen) and the admin-ajax actions of WordPress'
//! edit-comments.js (dim-comment, delete-comment, replyto-comment, edit-comment, get-comments).

use super::screens::{asset, render_fragment, require, Ctx, Out, Screen, R};
use crate::comments::{self, Comment, ListArgs};
use crate::util::html_escape as e;
use axum::http::{HeaderValue, StatusCode};
use axum::response::IntoResponse;
use serde_json::{json, Value as Json};

/// URL status names (edit-comments.php?comment_status=) -> stored status.
fn stored_status(view: &str) -> &str {
    match view {
        "moderated" => "hold",
        "approved" => "approved",
        "spam" => "spam",
        "trash" => "trash",
        _ => "all",
    }
}

/// WordPress' comment_approved values, used by its scripts: 1, 0, spam, trash.
fn wp_status(s: &str) -> &str {
    match s {
        "approved" => "1",
        "hold" => "0",
        other => other,
    }
}

/// The comment count bubbles of a post (Comments column of the lists, "In response to").
pub fn count_bubble(c: &Ctx<'_>, post_id: i64, approved: i64, pending: i64) -> String {
    let app = c.app;
    let mut s = format!("<div class=\"post-com-count-wrapper post-com-count-{post_id}\">");
    if approved > 0 {
        s.push_str(&format!(
            "<a href=\"{}\" class=\"post-com-count post-com-count-approved\"><span class=\"comment-count-approved\" aria-hidden=\"true\">{approved}</span><span class=\"screen-reader-text\">{}</span></a>",
            c.url(&format!("edit-comments?p={post_id}&comment_status=approved")),
            e(&app.i18n.tn("%s comment", "%s comments", approved, "default", &c.locale).replace("%s", &approved.to_string()))
        ));
    } else {
        s.push_str(&format!(
            "<span class=\"post-com-count post-com-count-no-comments\"><span class=\"comment-count comment-count-no-comments\" aria-hidden=\"true\">{approved}</span><span class=\"screen-reader-text\">{}</span></span>",
            e(&c.t("No comments"))
        ));
    }
    if pending > 0 {
        s.push_str(&format!(
            "<a href=\"{}\" class=\"post-com-count post-com-count-pending\"><span class=\"comment-count-pending\" aria-hidden=\"true\">{pending}</span><span class=\"screen-reader-text\">{}</span></a>",
            c.url(&format!("edit-comments?p={post_id}&comment_status=moderated")),
            e(&app.i18n.tn("%s pending comment", "%s pending comments", pending, "default", &c.locale).replace("%s", &pending.to_string()))
        ));
    } else {
        s.push_str(&format!(
            "<span class=\"post-com-count post-com-count-pending post-com-count-no-pending\"><span class=\"comment-count comment-count-no-pending\" aria-hidden=\"true\">0</span><span class=\"screen-reader-text\">{}</span></span>",
            e(&c.t("No pending comments"))
        ));
    }
    s.push_str("</div>");
    s
}

/// One row of the comments table, ready for comment-row.html.
async fn row(c: &Ctx<'_>, v: &Json) -> Json {
    let id = v["id"].as_i64().unwrap_or(0);
    let status = v["status"].as_str().unwrap_or("").to_string();
    let approve_nonce = c.nonce(&format!("approve-comment_{id}"));
    let del_nonce = c.nonce(&format!("delete-comment_{id}"));
    let link = v["post"]["link"].as_str().unwrap_or("").to_string();
    let content = crate::util::autop(v["content"].as_str().unwrap_or(""));
    let parent_link = match (v["parent_id"].as_i64().unwrap_or(0), v["parent_author"].as_str()) {
        (p, Some(a)) if p > 0 => format!("{} <a href=\"{link}#comment-{p}\">{}</a>.", e(&c.t("In reply to")), e(a)),
        _ => String::new(),
    };
    json!({
        "id": id,
        "post_id": v["post_id"],
        "status": status,
        "wp_status": wp_status(&status),
        "row_class": match status.as_str() { "approved" => "approved", "hold" => "unapproved", s => s },
        "author": v["author"], "author_email": v["author_email"], "author_url": v["author_url"], "author_ip": v["author_ip"],
        "author_url_text": v["author_url"].as_str().unwrap_or("").trim_start_matches("https://").trim_start_matches("http://").trim_end_matches('/'),
        "content_html": content,
        "content_raw": v["content"],
        "parent_link": parent_link,
        "post_title": v["post"]["title"],
        "post_edit": c.url(&format!("post?post={}&action=edit", v["post_id"])),
        "post_link": link,
        "bubble": count_bubble(c, v["post_id"].as_i64().unwrap_or(0), v["post_approved"].as_i64().unwrap_or(0), v["post_pending"].as_i64().unwrap_or(0)),
        "date": crate::i18n::format_date(v["created"].as_str().unwrap_or(""), "Y/m/d \\a\\t g:i a"),
        "approve_url": format!("comment?action=approvecomment&c={id}&_wpnonce={approve_nonce}"),
        "unapprove_url": format!("comment?action=unapprovecomment&c={id}&_wpnonce={approve_nonce}"),
        "spam_url": format!("comment?action=spamcomment&c={id}&_wpnonce={del_nonce}"),
        "unspam_url": format!("comment?action=unspamcomment&c={id}&_wpnonce={del_nonce}"),
        "trash_url": format!("comment?action=trashcomment&c={id}&_wpnonce={del_nonce}"),
        "untrash_url": format!("comment?action=untrashcomment&c={id}&_wpnonce={del_nonce}"),
        "delete_url": format!("comment?action=deletecomment&c={id}&_wpnonce={del_nonce}"),
        "edit_url": format!("comment?action=editcomment&c={id}"),
    })
}

/// One rendered comment row (compact: the Comments box of the editor).
pub async fn row_for(c: &Ctx<'_>, v: &Json, compact: bool) -> anyhow::Result<String> {
    let r = row(c, v).await;
    render_fragment(c.app, &c.locale, "comment-row.html", &json!({"r": r, "can_moderate": c.can("moderate_comments"), "compact": compact}))
}

/// Custom fields of the editor (WordPress postcustom box), stored as untyped string meta.
pub async fn update_custom_field(app: &crate::app::App, db: &crate::db::Db, post_id: i64, meta_id: i64, key: &str, value: &str) -> anyhow::Result<()> {
    let key = key.trim();
    if key.is_empty() || key.starts_with('_') || key.len() > 191 {
        return Ok(());
    }
    db.execute(
        "UPDATE bs_meta SET meta_key = ?, v_string = ?, value_type = 'string', v_json = NULL WHERE id = ? AND object_type = 'post' AND object_id = ?",
        &[key.into(), value.into(), meta_id.into(), post_id.into()],
    )
    .await?;
    let _ = app;
    Ok(())
}

async fn rows(c: &Ctx<'_>, list: &[Comment]) -> anyhow::Result<Vec<Json>> {
    let mut out = vec![];
    for v in comments::admin_views(c.app, list).await? {
        out.push(row(c, &v).await);
    }
    Ok(out)
}

/// Applies a moderation action; "untrash" and "unspam" restore the previous status.
async fn apply(c: &Ctx<'_>, id: i64, action: &str) -> anyhow::Result<()> {
    let app = c.app;
    match action {
        "approve" => comments::set_status(app, id, "approved").await?,
        "unapprove" => comments::set_status(app, id, "hold").await?,
        "spam" => comments::set_status(app, id, "spam").await?,
        "trash" => comments::set_status(app, id, "trash").await?,
        "unspam" | "untrash" => comments::restore(app, id).await?,
        "delete" => comments::delete(app, id).await?,
        other => anyhow::bail!("unknown comment action {other}"),
    }
    if action == "approve" {
        comments::notify(app, id).await;
    }
    Ok(())
}

pub async fn list(c: &Ctx<'_>) -> R {
    require(c, "edit_posts")?;
    let app = c.app;
    let view = c.q("comment_status").unwrap_or_else(|| "all".into());
    if let Some(action) = c.bulk_action() {
        require(c, "moderate_comments")?;
        if !c.check_nonce("bulk-comments") {
            anyhow::bail!("forbidden: nonce");
        }
        let ids: Vec<i64> = c.req.query.iter().filter(|(k, _)| k == "delete_comments[]").filter_map(|(_, v)| v.parse().ok()).collect();
        let action = if action == "delete_all" { "delete".to_string() } else { action };
        for id in &ids {
            apply(c, *id, &action).await?;
        }
        let key = match action.as_str() {
            "approve" => "approved",
            "unapprove" => "unapproved",
            "spam" => "spammed",
            "unspam" => "unspammed",
            "trash" => "trashed",
            "untrash" => "untrashed",
            _ => "deleted",
        };
        return Ok(Out::Redirect(format!("edit-comments?comment_status={view}&{key}={}", ids.len())));
    }
    // "Empty Spam" / "Empty Trash".
    if c.q("delete_all").is_some() || c.q("delete_all2").is_some() {
        require(c, "moderate_comments")?;
        if !c.check_nonce("bulk-comments") {
            anyhow::bail!("forbidden: nonce");
        }
        let st = if view == "spam" { "spam" } else { "trash" };
        let (all, _) = comments::list(app, &ListArgs { status: Some(st.into()), per_page: Some(1000), ..Default::default() }).await?;
        for cm in &all {
            comments::delete(app, cm.id).await?;
        }
        return Ok(Out::Redirect(format!("edit-comments?comment_status={view}&deleted={}", all.len())));
    }
    let search = c.q("s").filter(|s| !s.is_empty());
    let post_id: Option<i64> = c.q("p").and_then(|p| p.parse().ok()).filter(|p| *p > 0);
    let ctype = c.q("comment_type").filter(|t| !t.is_empty());
    let paged: u32 = c.q("paged").and_then(|p| p.parse().ok()).unwrap_or(1).max(1);
    let per_page = c.per_page("edit_comments_per_page", 20);
    let args = ListArgs {
        post_id,
        status: Some(if view == "mine" { "all".into() } else { stored_status(&view).into() }),
        ctype: ctype.clone(),
        search: search.clone(),
        user_id: if view == "mine" { Some(c.user.id) } else { None },
        page: Some(paged),
        per_page: Some(per_page),
        order: c.q("order"),
        orderby: c.q("orderby"),
    };
    let (list, total) = comments::list(app, &args).await?;
    let counts = comments::counts(app, post_id).await?;
    let n = |k: &str| counts.get(k).copied().unwrap_or(0);
    let (_, mine_total) = comments::list(app, &ListArgs { user_id: Some(c.user.id), post_id, per_page: Some(1), ..Default::default() }).await?;
    let pq = post_id.map(|p| format!("&p={p}")).unwrap_or_default();
    let views: Vec<Json> = [
        ("all", c.tx("All", "comments"), n("approved") + n("hold")),
        ("mine", c.tx("Mine", "comments"), mine_total),
        ("moderated", c.tx("Pending", "comments"), n("hold")),
        ("approved", c.tx("Approved", "comments"), n("approved")),
        ("spam", c.tx("Spam", "comments"), n("spam")),
        ("trash", c.tx("Trash", "comments"), n("trash")),
    ]
    .into_iter()
    .map(|(k, label, cnt)| {
        let href = if k == "mine" { format!("edit-comments?comment_status=mine&user_id={}{pq}", c.user.id) } else { format!("edit-comments?comment_status={k}{pq}") };
        json!({"key": k, "label": label, "count": cnt, "href": href, "current": view == k, "count_class": match k { "moderated" => "pending-count".to_string(), other => format!("{other}-count") }})
    })
    .collect();
    let bulk: Vec<(&str, String)> = match view.as_str() {
        "spam" => vec![("unspam", c.t("Not Spam")), ("delete", c.t("Delete Permanently"))],
        "trash" => vec![("untrash", c.t("Restore")), ("delete", c.t("Delete Permanently"))],
        "approved" => vec![("unapprove", c.t("Unapprove")), ("spam", c.t("Mark as spam")), ("trash", c.t("Move to Trash"))],
        "moderated" => vec![("approve", c.t("Approve")), ("spam", c.t("Mark as spam")), ("trash", c.t("Move to Trash"))],
        _ => vec![("unapprove", c.t("Unapprove")), ("approve", c.t("Approve")), ("spam", c.t("Mark as spam")), ("trash", c.t("Move to Trash"))],
    };
    let pages = ((total as f64) / (per_page as f64)).ceil().max(1.0) as u32;
    let post_title = match post_id {
        Some(p) => crate::content::get(app, p).await?.map(|p| p.title),
        None => None,
    };
    let order_desc = c.q("order").as_deref() != Some("asc");
    let sort = |key: &str| {
        let cur = c.q("orderby").as_deref() == Some(key) || (key == "comment_date" && c.q("orderby").is_none());
        let next = if cur && !order_desc { "desc" } else if cur { "asc" } else { "asc" };
        json!({"href": format!("edit-comments?comment_status={view}{pq}&orderby={key}&order={next}"), "class": if cur { format!("sorted {}", if order_desc { "desc" } else { "asc" }) } else { "sortable desc".to_string() }})
    };
    let mut s = Screen::new(
        &c.t("Comments"),
        "edit-comments.html",
        json!({
            "rows": rows(c, &list).await?, "views": views, "view": view, "total": total, "per_page": per_page, "paged": paged, "pages": pages,
            "search": search, "post_id": post_id, "post_title": post_title, "comment_type": ctype,
            "bulk": bulk.iter().map(|(k, l)| json!({"key": k, "label": l})).collect::<Vec<_>>(),
            "bulk_nonce": c.nonce("bulk-comments"), "fetch_nonce": c.nonce("fetch-list-WP_Comments_List_Table"),
            "reply_nonce": c.nonce("replyto-comment"), "can_moderate": c.can("moderate_comments"),
            "items_label": app.i18n.tn("%s item", "%s items", total, "default", &c.locale).replace("%s", &total.to_string()),
            "sort_author": sort("comment_author"), "sort_post": sort("comment_post_ID"), "sort_date": sort("comment_date"),
            "empty_label": if view == "spam" { c.t("Empty Spam") } else { c.t("Empty Trash") },
            "now": crate::util::now(),
        }),
    )
    .current("edit-comments", "edit-comments")
    .class("edit-comments-php")
    .pagenow("edit-comments")
    .columns(vec![("author", c.t("Author")), ("response", c.t("In response to")), ("date", c.t("Submitted on"))])
    .per_page("edit_comments_per_page", 20);
    s.scripts.extend([asset("wp-includes/js/jquery/jquery.query.js"), asset("wp-includes/js/quicktags.min.js"), asset("wp-admin/js/edit-comments.min.js")]);
    s.pre_js = format!(
        "{}\nvar adminCommentsSettings = {{\"hotkeys_highlight_first\":\"\",\"hotkeys_highlight_last\":\"\"}};\nvar list_args = {{\"class\":\"WP_Comments_List_Table\",\"screen\":{{\"id\":\"edit-comments\",\"base\":\"edit-comments\"}}}};",
        editor_l10n(c)
    );
    s.inline_js = "if (window.quicktags) { quicktags({\"id\":\"replycontent\",\"buttons\":\"strong,em,link,block,del,ins,img,ul,ol,li,code,close\"}); }".into();
    for (k, msg) in [
        ("approved", "%s comment approved."),
        ("unapproved", "%s comment unapproved."),
        ("spammed", "%s comment marked as spam."),
        ("unspammed", "%s comment restored from the spam."),
        ("trashed", "%s comment moved to the Trash."),
        ("untrashed", "%s comment restored from the Trash."),
        ("deleted", "%s comment permanently deleted."),
    ] {
        if let Some(n) = c.q(k).and_then(|v| v.parse::<i64>().ok()).filter(|n| *n > 0) {
            s.notices.push(("success".into(), e(&c.t(msg).replace("%s", &n.to_string()))));
        }
    }
    Ok(Out::Page(s))
}

/// comment.php: row actions as links (approvecomment, trashcomment, ...) and the Edit Comment screen.
pub async fn action(c: &Ctx<'_>) -> R {
    let app = c.app;
    let id: i64 = c.q("c").or_else(|| c.form.get("comment_ID").cloned()).and_then(|v| v.parse().ok()).unwrap_or(0);
    let action = c.q("action").or_else(|| c.form.get("action").cloned()).unwrap_or_else(|| "editcomment".into());
    let Some(cm) = comments::get(app, id).await? else { anyhow::bail!("404: Invalid comment ID.") };
    if action == "editedcomment" && c.post() {
        require(c, "moderate_comments")?;
        // The form nonce (bs-comment) was checked by the dispatcher.
        let status = match c.f("comment_status").as_str() {
            "1" => "approved",
            "0" => "hold",
            "spam" => "spam",
            _ => cm.status.as_str(),
        }
        .to_string();
        let created = format!("{}-{:0>2}-{:0>2} {:0>2}:{:0>2}:{:0>2}", c.f("aa"), c.f("mm"), c.f("jj"), c.f("hh"), c.f("mn"), c.f("ss"));
        comments::update(
            app,
            id,
            comments::CommentEdit {
                author: Some(c.f("newcomment_author")),
                author_email: Some(c.f("newcomment_author_email")),
                author_url: Some(c.f("newcomment_author_url")),
                content: Some(c.f("content")),
                status: Some(status),
                created: Some(created).filter(|d| crate::util::parse_dt(d).is_some()),
            },
        )
        .await?;
        return Ok(Out::Redirect(format!("comment?action=editcomment&c={id}&updated=1")));
    }
    let row_action = action.trim_end_matches("comment");
    if ["approve", "unapprove", "spam", "unspam", "trash", "untrash", "delete"].contains(&row_action) && action != "editcomment" {
        require(c, "moderate_comments")?;
        let nonce_action = if row_action == "approve" || row_action == "unapprove" { format!("approve-comment_{id}") } else { format!("delete-comment_{id}") };
        let n = c.q("_wpnonce").unwrap_or_default();
        if !crate::users::verify_nonce(app, &n, &nonce_action, c.user.id, c.req.session.as_deref().unwrap_or("")) {
            anyhow::bail!("forbidden: nonce");
        }
        apply(c, id, row_action).await?;
        let back = c.req.headers.get(http::header::REFERER).and_then(|v| v.to_str().ok()).filter(|r| r.contains("/edit-comments")).map(|r| r.split('?').nth(1).unwrap_or("").to_string());
        let key = match row_action {
            "approve" => "approved",
            "unapprove" => "unapproved",
            "spam" => "spammed",
            "unspam" => "unspammed",
            "trash" => "trashed",
            "untrash" => "untrashed",
            _ => "deleted",
        };
        let q: String = back.unwrap_or_default().split('&').filter(|p| !p.is_empty() && !["approved", "unapproved", "spammed", "unspammed", "trashed", "untrashed", "deleted"].iter().any(|k| p.starts_with(&format!("{k}=")))).collect::<Vec<_>>().join("&");
        return Ok(Out::Redirect(format!("edit-comments?{}{}{key}=1", q, if q.is_empty() { "" } else { "&" })));
    }
    // Edit Comment screen.
    require(c, "moderate_comments")?;
    let views = comments::admin_views(app, std::slice::from_ref(&cm)).await?;
    let v = &views[0];
    let r = row(c, v).await;
    let d = crate::util::parse_dt(&cm.created);
    let part = |f: &str| d.map(|d| d.format(f).to_string()).unwrap_or_default();
    let months: Vec<Json> = (1..=12)
        .map(|m| {
            let name = chrono::NaiveDate::from_ymd_opt(2000, m, 1).map(|d| d.format("%b").to_string()).unwrap_or_default();
            json!({"value": format!("{m:02}"), "label": format!("{m:02}-{}", c.t(&name))})
        })
        .collect();
    let mut s = Screen::new(
        &c.t("Edit Comment"),
        "comment.html",
        json!({
            "c": r, "status": cm.status,
            "date_text": crate::i18n::format_date(&cm.created, "M j, Y \\a\\t g:i a"),
            "aa": part("%Y"), "mm": part("%m"), "jj": part("%d"), "hh": part("%H"), "mn": part("%M"), "ss": part("%S"), "months": months,
            "in_reply_to": v["parent_author"], "parent_id": cm.parent_id,
        }),
    )
    .current("edit-comments", "edit-comments")
    .class("comment-php")
    .pagenow("comment");
    s.scripts.extend([asset("wp-includes/js/quicktags.min.js"), asset("wp-admin/js/comment.min.js")]);
    s.inline_js = "if (window.quicktags) { quicktags({\"id\":\"content\",\"buttons\":\"strong,em,link,block,del,ins,img,ul,ol,li,code,close\"}); }".into();
    s.pre_js = format!("{}\nvar commentL10n = {{\"submittedOn\":{},\"dateFormat\":\"%1$s %2$s, %3$s at %4$s:%5$s\"}};", editor_l10n(c), json!(c.t("Submitted on:")));
    if c.q("updated").is_some() {
        s.notices.push(("success".into(), e(&c.t("Comment updated."))));
    }
    Ok(Out::Page(s))
}

/// Script globals of the editor (wpAjax, quicktagsL10n...), printed before the scripts as in posts.rs.
fn editor_l10n(c: &Ctx<'_>) -> String {
    super::Assets::get("wprust/editor-l10n.js").map(|f| String::from_utf8_lossy(&f.data).into_owned()).unwrap_or_default().replace("__ADMIN__", &c.base)
}

fn xml(s: String) -> R {
    let mut r = (StatusCode::OK, s).into_response();
    r.headers_mut().insert(http::header::CONTENT_TYPE, HeaderValue::from_static("text/xml; charset=UTF-8"));
    Ok(Out::Raw(r))
}
fn die(s: &str) -> R {
    let mut r = (StatusCode::OK, s.to_string()).into_response();
    r.headers_mut().insert(http::header::CONTENT_TYPE, HeaderValue::from_static("text/html; charset=UTF-8"));
    Ok(Out::Raw(r))
}

fn cdata(s: &str) -> String {
    format!("<![CDATA[{}]]>", s.replace("]]>", "]]]]><![CDATA[>"))
}

/// A WP_Ajax_Response document.
fn ajax_response(action: &str, what: &str, id: i64, position: &str, data: &str, supplemental: &[(&str, String)]) -> String {
    let sup: String = supplemental.iter().map(|(k, v)| format!("<{k}>{}</{k}>", cdata(v))).collect();
    format!(
        "<?xml version='1.0' encoding='UTF-8' standalone='yes'?><wp_ajax><response action='{action}_{id}'><{what} id='{id}' position='{position}'><response_data>{}</response_data><supplemental>{sup}</supplemental></{what}></response></wp_ajax>",
        cdata(data)
    )
}

async fn moderation_supplemental(c: &Ctx<'_>) -> Vec<(&'static str, String)> {
    let counts = comments::counts(c.app, None).await.unwrap_or_default();
    let held = counts.get("hold").copied().unwrap_or(0);
    let approved = counts.get("approved").copied().unwrap_or(0);
    vec![
        ("in_moderation", held.to_string()),
        ("i18n_comments_text", c.app.i18n.tn("%s Comment", "%s Comments", approved, "default", &c.locale).replace("%s", &approved.to_string())),
        ("i18n_moderation_text", c.app.i18n.tn("%s Comment in moderation", "%s Comments in moderation", held, "default", &c.locale).replace("%s", &held.to_string())),
    ]
}

async fn row_html(c: &Ctx<'_>, id: i64) -> anyhow::Result<String> {
    let Some(cm) = comments::get(c.app, id).await? else { return Ok(String::new()) };
    let r = rows(c, std::slice::from_ref(&cm)).await?;
    render_fragment(c.app, &c.locale, "comment-row.html", &json!({"r": r[0], "can_moderate": c.can("moderate_comments")}))
}

/// admin-ajax actions of edit-comments.js and of the Comments box of the editor.
pub async fn ajax(c: &Ctx<'_>, action: &str) -> R {
    let app = c.app;
    // dim-comment and delete-comment send the comment as "id"; edit-comment sends it as comment_ID
    // (its "id" is the post), replyto-comment sends the parent as comment_ID.
    let id: i64 = if action == "edit-comment" { c.f("comment_ID").parse().unwrap_or(0) } else { c.f("id").parse().unwrap_or(0) };
    let session = c.req.session.as_deref().unwrap_or("").to_string();
    // WordPress sends the nonce as _ajax_nonce-<action> (adders, reply) or _ajax_nonce (row links).
    let nonce_ok = |act: &str| {
        [format!("_ajax_nonce-{act}"), "_ajax_nonce-replyto-comment".into(), "_ajax_nonce".into()]
            .iter()
            .filter_map(|k| c.form.get(k))
            .any(|n| crate::users::verify_nonce(app, n, act, c.user.id, &session))
    };
    match action {
        "dim-comment" => {
            if !c.can("moderate_comments") || !nonce_ok(&format!("approve-comment_{id}")) {
                return die("-1");
            }
            let Some(cm) = comments::get(app, id).await? else { return die("-1") };
            let to = if c.f("new") == "approved" || (c.f("new").is_empty() && cm.status == "hold") { "approve" } else { "unapprove" };
            apply(c, id, to).await?;
            delete_response(c, "dim-comment", id).await
        }
        "delete-comment" => {
            if !c.can("moderate_comments") || !nonce_ok(&format!("delete-comment_{id}")) {
                return die("-1");
            }
            let act = ["trash", "untrash", "spam", "unspam", "delete"].into_iter().find(|k| c.f(k) == "1").unwrap_or("delete");
            apply(c, id, act).await?;
            delete_response(c, "delete-comment", id).await
        }
        "replyto-comment" => {
            if !c.can("moderate_comments") || !nonce_ok("replyto-comment") {
                return die("-1");
            }
            let post_id: i64 = c.f("comment_post_ID").parse().unwrap_or(0);
            let Some(post) = crate::content::get(app, post_id).await? else { return die("-1") };
            if post.status == "draft" || post.status == "pending" {
                return die(&c.t("You cannot reply to a comment on a draft post."));
            }
            let content = c.f("content");
            if content.trim().is_empty() {
                return die(&c.t("Please type your comment text."));
            }
            let parent: i64 = c.f("comment_ID").parse().unwrap_or(0);
            if parent > 0 && c.f("approve_parent") == "1" {
                if let Some(p) = comments::get(app, parent).await? {
                    if p.status == "hold" && p.post_id == post_id {
                        apply(c, parent, "approve").await?;
                    }
                }
            }
            let new_id = comments::insert(
                app,
                comments::NewComment {
                    post_id,
                    parent_id: parent,
                    user_id: c.user.id,
                    author: c.user.display_name.clone(),
                    author_email: c.user.email.clone(),
                    author_url: c.user.url.clone(),
                    author_ip: c.req.ip.clone(),
                    content,
                    status: "approved".into(),
                    ..Default::default()
                },
            )
            .await?;
            let html = row_html(c, new_id).await?;
            let mut sup = moderation_supplemental(c).await;
            if parent > 0 && c.f("approve_parent") == "1" {
                sup.push(("parent_approved", parent.to_string()));
                sup.push(("parent_post_id", post_id.to_string()));
            }
            let pos = c.f("position");
            xml(ajax_response("replyto-comment", "comment", new_id, if pos.is_empty() { "-1" } else { &pos }, &html, &sup))
        }
        "edit-comment" => {
            if !c.can("moderate_comments") || !nonce_ok("replyto-comment") {
                return die("-1");
            }
            if c.f("content").trim().is_empty() {
                return die(&c.t("Please type your comment text."));
            }
            comments::update(
                app,
                id,
                comments::CommentEdit {
                    author: Some(c.f("newcomment_author")),
                    author_email: Some(c.f("newcomment_author_email")),
                    author_url: Some(c.f("newcomment_author_url")),
                    content: Some(c.f("content")),
                    ..Default::default()
                },
            )
            .await?;
            let html = row_html(c, id).await?;
            xml(ajax_response("edit-comment", "edit_comment", id, "-1", &html, &[]))
        }
        "add-meta" => {
            // Custom Fields box: add a field (metakeyinput) or update one in place (meta[ID][...]).
            let post_id: i64 = c.f("post_id").parse().or_else(|_| c.f("post_ID").parse()).unwrap_or(0);
            let Some(post) = crate::content::get(app, post_id).await? else { return die("0") };
            if !c.can("edit_posts") || !nonce_ok("add-meta") {
                return die("-1");
            }
            let db = crate::content::db_for(app, &post.ptype);
            let (mid, key, value) = if !c.f("metakeyinput").trim().is_empty() || !c.f("metakeyselect").is_empty() && c.f("metakeyselect") != "#NONE#" {
                let key = if c.f("metakeyinput").trim().is_empty() { c.f("metakeyselect") } else { c.f("metakeyinput").trim().to_string() };
                if key.starts_with('_') || app.reg.meta_decl(&post.ptype, &key).is_some() {
                    return die(&c.t("Please provide a custom field value."));
                }
                db.execute(
                    "INSERT INTO bs_meta (object_type, object_id, meta_key, value_type, v_string) VALUES ('post', ?, ?, 'string', ?)",
                    &[post_id.into(), key.clone().into(), c.f("metavalue").into()],
                )
                .await?;
                let mid = db.query("SELECT MAX(id) AS id FROM bs_meta WHERE object_type = 'post' AND object_id = ? AND meta_key = ?", &[post_id.into(), key.clone().into()]).await?.first().map(|r| r.i64("id")).unwrap_or(0);
                (mid, key, c.f("metavalue"))
            } else {
                let Some((k, _)) = c.form.iter().find(|(k, _)| k.starts_with("meta[") && k.ends_with("][key]")) else { return die("0") };
                let mid: i64 = k.trim_start_matches("meta[").trim_end_matches("][key]").parse().unwrap_or(0);
                let key = c.f(k);
                let value = c.f(&format!("meta[{mid}][value]"));
                update_custom_field(app, &db, post_id, mid, &key, &value).await?;
                (mid, key, value)
            };
            crate::cache::invalidate(app, crate::cache::post_tags(post_id, &post.ptype));
            let html = render_fragment(app, &c.locale, "custom-field-row.html", &json!({"f": {"id": mid, "key": key, "value": value, "del_nonce": c.nonce(&format!("delete-meta_{mid}"))}, "add_meta_nonce": c.nonce("add-meta")}))?;
            xml(ajax_response("add-meta", "meta", mid, "1", &html, &[("postid", post_id.to_string())]))
        }
        "delete-meta" => {
            if !c.can("edit_posts") || !nonce_ok(&format!("delete-meta_{id}")) {
                return die("-1");
            }
            let rows = app.db().query("SELECT object_id FROM bs_meta WHERE id = ? AND object_type = 'post'", &[id.into()]).await?;
            let Some(r) = rows.first() else { return die("1") };
            let Some(post) = crate::content::get(app, r.i64("object_id")).await? else { return die("1") };
            crate::content::db_for(app, &post.ptype).execute("DELETE FROM bs_meta WHERE id = ? AND object_type = 'post'", &[id.into()]).await?;
            crate::cache::invalidate(app, crate::cache::post_tags(post.id, &post.ptype));
            die("1")
        }
        "get-comments" => {
            // The Comments box of the post editor.
            if !c.can("edit_posts") {
                return die("-1");
            }
            let post_id: i64 = c.f("p").parse().unwrap_or(0);
            let start: u32 = c.f("start").parse().unwrap_or(0);
            let num: u32 = c.f("number").parse().unwrap_or(20).clamp(1, 100);
            let (list, _) = comments::list(app, &ListArgs { post_id: Some(post_id), page: Some(start / num + 1), per_page: Some(num), ..Default::default() }).await?;
            if list.is_empty() {
                return die("1");
            }
            let mut html = String::new();
            for r in rows(c, &list).await? {
                html.push_str(&render_fragment(app, &c.locale, "comment-row.html", &json!({"r": r, "can_moderate": c.can("moderate_comments"), "compact": true}))?);
            }
            xml(ajax_response("get-comments", "comments", 0, "-1", &html, &[]))
        }
        _ => die("0"),
    }
}

async fn delete_response(c: &Ctx<'_>, action: &str, id: i64) -> R {
    let cm = comments::get(c.app, id).await?;
    let mut sup = vec![
        ("status", cm.as_ref().map(|c| wp_status(&c.status).to_string()).unwrap_or_default()),
        ("postId", cm.as_ref().map(|c| c.post_id.to_string()).unwrap_or_default()),
        ("time", chrono::Utc::now().timestamp().to_string()),
    ];
    let total: i64 = c.f("_total").parse().unwrap_or(0);
    let per_page: i64 = c.f("_per_page").parse().unwrap_or(0);
    if total > 0 && per_page > 0 {
        let t = (total - 1).max(0);
        let pages = ((t as f64) / (per_page as f64)).ceil() as i64;
        sup.push(("total", t.to_string()));
        sup.push(("total_items_i18n", c.app.i18n.tn("%s item", "%s items", t, "default", &c.locale).replace("%s", &t.to_string())));
        sup.push(("total_pages", pages.to_string()));
        sup.push(("total_pages_i18n", pages.to_string()));
    }
    sup.extend(moderation_supplemental(c).await);
    xml(ajax_response(action, "comment", id, "-1", &id.to_string(), &sup))
}

/// Settings > Discussion.
pub async fn discussion(c: &Ctx<'_>) -> R {
    require(c, "manage_options")?;
    let app = c.app;
    let bools = [
        "require_name_email",
        "comment_registration",
        "close_comments_for_old_posts",
        "thread_comments",
        "comments_notify",
        "moderation_notify",
        "comment_moderation",
        "comment_previously_approved",
        "show_avatars",
        "page_comments",
        "show_comments_cookies_opt_in",
    ];
    if c.post() {
        require(c, "manage_options")?;
        let set = |k: &'static str, v: Json| async move { app.settings.set(app.db(), &app.reg, "discussion", k, &v).await };
        set("default_comment_status", json!(if c.f("default_comment_status") == "open" { "open" } else { "closed" })).await?;
        for k in bools {
            set(k, json!(c.f(k) == "1")).await?;
        }
        set("close_comments_days_old", json!(c.f("close_comments_days_old").parse::<i64>().unwrap_or(14).max(1))).await?;
        set("thread_comments_depth", json!(c.f("thread_comments_depth").parse::<i64>().unwrap_or(5).clamp(2, 10))).await?;
        set("comment_order", json!(if c.f("comment_order") == "desc" { "desc" } else { "asc" })).await?;
        set("comments_per_page", json!(c.f("comments_per_page").parse::<i64>().ok().filter(|n| *n > 0).unwrap_or(50))).await?;
        set("default_comments_page", json!(if c.f("default_comments_page") == "oldest" { "oldest" } else { "newest" })).await?;
        set("comment_max_links", json!(c.f("comment_max_links").parse::<i64>().unwrap_or(2).max(0))).await?;
        set("moderation_keys", json!(c.f("moderation_keys"))).await?;
        set("disallowed_keys", json!(c.f("disallowed_keys"))).await?;
        crate::cache::invalidate(app, vec!["content".into()]);
        return Ok(Out::Redirect("options-discussion?settings-updated=true".into()));
    }
    let g = |k: &str| app.settings.get(&app.reg, "discussion", k);
    let mut sv = serde_json::Map::new();
    for k in ["default_comment_status", "close_comments_days_old", "thread_comments_depth", "comment_order", "comments_per_page", "default_comments_page", "comment_max_links", "moderation_keys", "disallowed_keys"].iter().chain(bools.iter()) {
        sv.insert(k.to_string(), g(k));
    }
    let mut s = Screen::new(&c.t("Discussion Settings"), "options-discussion.html", json!({"s": sv, "depths": (2..=10).collect::<Vec<i64>>()}))
        .current("options-general", "options-discussion")
        .class("options-discussion-php")
        .pagenow("options-discussion");
    if c.q("settings-updated").is_some() {
        s.notices.push(("success".into(), e(&c.t("Settings saved."))));
    }
    Ok(Out::Page(s))
}
