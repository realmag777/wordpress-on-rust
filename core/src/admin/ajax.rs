//! admin-ajax: the actions WordPress admin scripts call (media modal,
//! featured image, category adder, tag suggest, link dialog, permalinks).
//! Every mutating action checks a nonce (security law 3).

use super::screens::{Ctx, Out, R};
use crate::content;
use crate::util::html_escape as e;
use axum::http::{HeaderValue, StatusCode};
use axum::response::IntoResponse;
use serde_json::{json, Value as Json};

fn ok(v: Json) -> R {
    Ok(Out::Json(json!({"success": true, "data": v})))
}
fn fail(msg: &str) -> R {
    Ok(Out::Json(json!({"success": false, "data": msg})))
}
fn text(s: String) -> R {
    let mut r = (StatusCode::OK, s).into_response();
    r.headers_mut().insert(http::header::CONTENT_TYPE, HeaderValue::from_static("text/html; charset=UTF-8"));
    Ok(Out::Raw(r))
}
fn xml(s: String) -> R {
    let mut r = (StatusCode::OK, s).into_response();
    r.headers_mut().insert(http::header::CONTENT_TYPE, HeaderValue::from_static("text/xml; charset=UTF-8"));
    Ok(Out::Raw(r))
}

/// Form keys like `query[posts_per_page]`.
fn sub(c: &Ctx<'_>, prefix: &str) -> serde_json::Map<String, Json> {
    let mut m = serde_json::Map::new();
    for (k, v) in &c.form {
        if let Some(rest) = k.strip_prefix(&format!("{prefix}[")) {
            m.insert(rest.trim_end_matches(']').replace("][", "."), json!(v));
        }
    }
    m
}

fn nonce_ok(c: &Ctx<'_>, action: &str) -> bool {
    // WP field names: nonce / _ajax_nonce / _wpnonce, and _ajax_nonce-<action> for wp-lists adders.
    let n = c
        .form
        .get(&format!("_ajax_nonce-{action}"))
        .or(c.form.get("nonce"))
        .or(c.form.get("_ajax_nonce"))
        .or(c.form.get("_wpnonce"))
        .cloned()
        .or_else(|| c.q("_ajax_nonce"))
        .unwrap_or_default();
    crate::users::verify_nonce(c.app, &n, action, c.user.id, c.req.session.as_deref().unwrap_or(""))
}

pub async fn handle(c: &Ctx<'_>) -> R {
    let app = c.app;
    let action = c.form.get("action").cloned().or_else(|| c.q("action")).unwrap_or_default();
    match action.as_str() {
        "query-attachments" => {
            if !c.can("upload_files") {
                return fail("forbidden");
            }
            let q = sub(c, "query");
            let per: u32 = q.get("posts_per_page").and_then(|v| v.as_str()).and_then(|v| v.parse().ok()).unwrap_or(40).clamp(1, 100);
            let paged: u32 = q.get("paged").and_then(|v| v.as_str()).and_then(|v| v.parse().ok()).unwrap_or(1);
            let mut spec = wprust_types::query::QuerySpec {
                types: Some(wprust_types::query::OneOrMany::One("attachment".into())),
                status: Some(wprust_types::query::OneOrMany::One("inherit".into())),
                search: q.get("s").and_then(|v| v.as_str()).map(String::from),
                limit: Some(per),
                page: Some(paged),
                order: Some("date_desc".into()),
                ..Default::default()
            };
            if let Some(p) = q.get("post_parent").and_then(|v| v.as_str()).and_then(|v| v.parse::<i64>().ok()) {
                spec.parent = Some(p);
            }
            let r = crate::query::run(app, &spec).await?;
            let mut out = Vec::new();
            for it in r.items {
                if let Ok(a) = super::media::prepare_for_js(c, it["id"].as_i64().unwrap_or(0)).await {
                    out.push(a);
                }
            }
            ok(Json::Array(out))
        }
        "get-attachment" => {
            let id: i64 = c.f("id").parse().unwrap_or(0);
            ok(super::media::prepare_for_js(c, id).await?)
        }
        "save-attachment" => {
            let id: i64 = c.f("id").parse().unwrap_or(0);
            if !nonce_ok(c, &format!("update-post_{id}")) || !c.can("upload_files") {
                return fail("forbidden");
            }
            let ch = sub(c, "changes");
            let mut meta = serde_json::Map::new();
            if let Some(alt) = ch.get("alt") {
                meta.insert("alt".into(), alt.clone());
            }
            content::save(
                app,
                content::PostInput {
                    id: Some(id),
                    title: ch.get("title").and_then(|v| v.as_str()).map(String::from),
                    excerpt: ch.get("caption").and_then(|v| v.as_str()).map(String::from),
                    content: ch.get("description").and_then(|v| v.as_str()).map(String::from),
                    meta,
                    ..Default::default()
                },
                Some(&c.user),
            )
            .await?;
            ok(json!({}))
        }
        "delete-post" => {
            let id: i64 = c.f("id").parse().unwrap_or(0);
            if !nonce_ok(c, &format!("delete-post_{id}")) || !c.can("delete_posts") {
                return text("-1".into());
            }
            content::delete(app, id).await?;
            text("1".into())
        }
        "send-attachment-to-editor" => {
            if !nonce_ok(c, "media-send-to-editor") {
                return fail("forbidden");
            }
            let a = sub(c, "attachment");
            let id: i64 = a.get("id").and_then(|v| v.as_str()).and_then(|v| v.parse().ok()).unwrap_or(0);
            let att = crate::media::attachment_view(app, id).await?.ok_or_else(|| anyhow::anyhow!("attachment not found"))?;
            let size = a.get("image-size").and_then(|v| v.as_str()).unwrap_or("large").to_string();
            let align = a.get("align").and_then(|v| v.as_str()).unwrap_or("none").to_string();
            let link = a.get("url").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let mime = att["mime"].as_str().unwrap_or("");
            let html = if mime.starts_with("image/") {
                let s = if att["sizes"][&size].is_object() { &att["sizes"][&size] } else { &att["sizes"]["full"] };
                let img = format!(
                    "<img class=\"wp-image-{id} size-{size} align{align}\" src=\"{}\" alt=\"{}\" width=\"{}\" height=\"{}\" />",
                    e(s["url"].as_str().unwrap_or("")),
                    e(a.get("image_alt").and_then(|v| v.as_str()).unwrap_or(att["alt"].as_str().unwrap_or(""))),
                    s["width"],
                    s["height"]
                );
                if link.is_empty() {
                    img
                } else {
                    format!("<a href=\"{}\">{img}</a>", e(&link))
                }
            } else {
                format!("<a href=\"{}\">{}</a>", e(att["url"].as_str().unwrap_or("")), e(a.get("post_title").and_then(|v| v.as_str()).unwrap_or(att["title"].as_str().unwrap_or(""))))
            };
            ok(json!(html))
        }
        "set-post-thumbnail" | "get-post-thumbnail-html" => {
            let post_id: i64 = c.f("post_id").parse().unwrap_or(0);
            let thumb: i64 = c.f("thumbnail_id").parse().unwrap_or(-1);
            if action == "set-post-thumbnail" {
                if !nonce_ok(c, &format!("update-post_{post_id}")) && !nonce_ok(c, "set-attachment-thumbnail") {
                    return fail("forbidden");
                }
                if let Some(p) = content::get(app, post_id).await? {
                    let v = if thumb > 0 { json!(thumb) } else { Json::Null };
                    crate::meta::set(app, &content::db_for(app, &p.ptype), &crate::meta::Obj::post(&p.ptype, post_id), "thumbnail_id", &v, None).await?;
                }
            }
            let html = if thumb > 0 {
                let a = crate::media::attachment_view(app, thumb).await?.unwrap_or(Json::Null);
                format!(
                    "<p class=\"hide-if-no-js\"><a href=\"#\" id=\"set-post-thumbnail\" aria-describedby=\"set-post-thumbnail-desc\" class=\"thickbox\"><img width=\"266\" src=\"{}\" class=\"attachment-266x266 size-266x266\" alt=\"\" decoding=\"async\" /></a></p><p class=\"hide-if-no-js howto\" id=\"set-post-thumbnail-desc\">{}</p><p class=\"hide-if-no-js\"><a href=\"#\" id=\"remove-post-thumbnail\">{}</a></p><input type=\"hidden\" id=\"_thumbnail_id\" name=\"_thumbnail_id\" value=\"{thumb}\" />",
                    e(a["sizes"]["medium"]["url"].as_str().or(a["url"].as_str()).unwrap_or("")),
                    e(&c.t("Click the image to edit or update")),
                    e(&c.t("Remove featured image"))
                )
            } else {
                format!("<p class=\"hide-if-no-js\"><a href=\"#\" id=\"set-post-thumbnail\" class=\"thickbox\">{}</a></p><input type=\"hidden\" id=\"_thumbnail_id\" name=\"_thumbnail_id\" value=\"-1\" />", e(&c.t("Set featured image")))
            };
            ok(json!(html))
        }
        a if a.starts_with("add-") && a != "add-tag" && a != "add-meta" && a != "add-menu-item" => {
            // wp-lists category adder: answers with a WP_Ajax_Response XML document.
            let tax = a.trim_start_matches("add-").to_string();
            if !c.can("manage_categories") || !nonce_ok(c, &format!("add-{tax}")) {
                return text("-1".into());
            }
            let name = c.f(&format!("new{tax}"));
            let parent: i64 = c.f(&format!("new{tax}_parent")).parse().unwrap_or(0).max(0);
            let mut out = String::from("<?xml version='1.0' encoding='UTF-8' standalone='yes'?><wp_ajax>");
            for n in name.split(',').map(str::trim).filter(|n| !n.is_empty()) {
                let id = match content::term_by_name(app, &tax, n).await? {
                    Some(t) => t.id,
                    None => content::term_save(app, None, &tax, n, "", parent, "").await?,
                };
                let field = if tax == "category" { "post_category[]".to_string() } else { format!("tax_input[{tax}][]") };
                out.push_str(&format!(
                    "<response action='{a}_{id}'><{tax} id='{id}' position='-1'><response_data><![CDATA[<li id='{tax}-{id}'><label class=\"selectit\"><input value=\"{id}\" type=\"checkbox\" name=\"{field}\" id=\"in-{tax}-{id}\" checked='checked' /> {}</label></li>]]></response_data><supplemental></supplemental></{tax}></response>",
                    e(n)
                ));
            }
            out.push_str("</wp_ajax>");
            xml(out)
        }
        "ajax-tag-search" => {
            let tax = c.q("tax").or_else(|| c.form.get("tax").cloned()).unwrap_or_else(|| "post_tag".into());
            let q = c.q("q").or_else(|| c.form.get("q").cloned()).unwrap_or_default();
            let list = content::terms_list(app, &tax, &content::TermListArgs { search: Some(q), ..Default::default() }).await?;
            text(list.iter().take(20).map(|t| t.name.clone()).collect::<Vec<_>>().join("\n"))
        }
        "sample-permalink" => {
            let id: i64 = c.f("post_id").parse().unwrap_or(0);
            let slug = crate::util::slugify(&c.f("new_slug").to_string().chars().take(190).collect::<String>());
            let Some(mut p) = content::get(app, id).await? else { return text(String::new()) };
            if !slug.is_empty() {
                p.slug = slug;
            } else if p.slug.is_empty() {
                p.slug = crate::util::slugify(&c.f("new_title"));
            }
            p.status = "publish".into();
            let url = content::permalink(app, &p, None).await?;
            let base = url.trim_end_matches('/').trim_end_matches(&p.slug).to_string();
            text(format!(
                "<strong>{}</strong>\n<span id=\"sample-permalink\"><a href=\"{}\">{}<span id=\"editable-post-name\">{}</span>/</a></span>\n&lrm;<span id=\"edit-slug-buttons\"><button type=\"button\" class=\"edit-slug button button-small hide-if-no-js\">{}</button></span>\n<span id=\"editable-post-name-full\">{}</span>",
                e(&c.t("Permalink:")),
                e(&url),
                e(&base),
                e(&p.slug),
                e(&c.t("Edit")),
                e(&p.slug)
            ))
        }
        "wp-link-ajax" => {
            let search = c.form.get("search").cloned().filter(|s| s.len() >= 3);
            let page: u32 = c.f("page").parse().unwrap_or(1);
            let r = crate::query::run(
                app,
                &wprust_types::query::QuerySpec {
                    types: Some(wprust_types::query::OneOrMany::Many(app.reg.types.values().filter(|t| t.public && t.id != "attachment").map(|t| t.id.clone()).collect())),
                    search,
                    limit: Some(20),
                    page: Some(page),
                    ..Default::default()
                },
            )
            .await?;
            Ok(Out::Json(Json::Array(
                r.items.iter().map(|p| json!({"ID": p["id"], "title": p["title_raw"], "permalink": p["url"], "info": crate::i18n::format_date(p["date"].as_str().unwrap_or(""), "Y/m/d")})).collect(),
            )))
        }
        "hidden-columns" | "closed-postboxes" | "meta-box-order" => {
            let n = c.form.get("screenoptionnonce").or(c.form.get("closedpostboxesnonce")).or(c.form.get("_ajax_nonce")).cloned().unwrap_or_default();
            if !crate::users::verify_nonce(app, &n, "screen-options-nonce", c.user.id, c.req.session.as_deref().unwrap_or("")) {
                return text("-1".into());
            }
            let page = c.f("page");
            if page.is_empty() || page.len() > 80 || !page.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_') {
                return text("0".into());
            }
            let list = |k: &str| -> Json { json!(c.f(k).split(',').map(str::trim).filter(|x| !x.is_empty() && x.len() < 80).take(50).collect::<Vec<_>>()) };
            let (hidden, closed) = (list("hidden"), list("closed"));
            let order: serde_json::Map<String, Json> = c.form.iter().filter_map(|(k, v)| k.strip_prefix("order[").map(|r| (r.trim_end_matches(']').to_string(), json!(v)))).collect();
            super::screens::update_prefs(app, c.user.id, |p| match action.as_str() {
                "hidden-columns" => p["hidden_columns"][page.as_str()] = hidden,
                "closed-postboxes" => {
                    p["closed"][page.as_str()] = closed;
                    p["hidden_boxes"][page.as_str()] = hidden;
                }
                _ => p["order"][page.as_str()] = Json::Object(order),
            })
            .await;
            text("1".into())
        }
        "heartbeat" | "dashboard-widgets" | "wp-compression-test" => text("1".into()),
        "upload-attachment" => super::media::async_upload(c).await,
        "inline-save" => super::posts::inline_save(c).await,
        "inline-save-tax" => super::terms::inline_save(c).await,
        "crop-image" => super::media::crop_image(c).await,
        "add-menu-item" | "menu-quick-search" => super::menus::ajax(c, &action).await,
        "widgets-order" | "save-widget" | "delete-inactive-widgets" => super::widgets::ajax(c, &action).await,
        "find_posts" => super::media::find_posts(c).await,
        "health-check-site-status-result" => super::misc::health_result(c).await,
        "generate-password" | "destroy-sessions" | "send-password-reset" => super::users::ajax(c, &action).await,
        "dim-comment" | "delete-comment" | "replyto-comment" | "edit-comment" | "get-comments" | "add-meta" | "delete-meta" => super::comments::ajax(c, &action).await,
        _ => text("0".into()),
    }
}
