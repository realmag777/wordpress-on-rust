//! Media library (upload.php list mode), the upload screen (media-new.php),
//! async uploads for the media modal (async-upload.php) and the attachment
//! edit screen.

use super::screens::{asset, require, Ctx, Out, Screen, R};
use crate::content::{self, Post, PostInput};
use crate::util::html_escape as e;
use anyhow::anyhow;
use wprust_types::query::{OneOrMany, QuerySpec};
use serde_json::{json, Map, Value as Json};

/// WordPress' media type groups of the list filter (get_post_mime_types): (key, label, mime filter).
fn mime_groups(c: &Ctx<'_>) -> Vec<(&'static str, String, &'static str)> {
    vec![
        ("image", c.t("Images"), "image"),
        ("audio", c.t("Audio"), "audio"),
        ("video", c.t("Video"), "video"),
        ("document", c.t("Documents"), "application/pdf,application/msword,application/vnd.openxmlformats-officedocument.wordprocessingml.document,application/vnd.oasis.opendocument.text,application/rtf,text/plain"),
        ("spreadsheet", c.t("Spreadsheets"), "application/vnd.ms-excel,application/vnd.openxmlformats-officedocument.spreadsheetml.sheet,application/vnd.oasis.opendocument.spreadsheet,text/csv"),
        ("archive", c.t("Archives"), "application/zip,application/x-gzip,application/gzip,application/x-tar,application/x-7z-compressed,application/vnd.rar"),
    ]
}

pub async fn library(c: &Ctx<'_>) -> R {
    require(c, "upload_files")?;
    let app = c.app;
    let ids: Vec<i64> = c.req.query.iter().filter(|(k, _)| k == "media[]" || k == "media").filter_map(|(_, v)| v.parse().ok()).collect();
    // Attach (find-posts dialog: found_post_id + media[]) and Detach (parent_post_id + media[]), like WP_Media_List_Table::current_action.
    let attach_to = c.q("found_post_id").and_then(|v| v.parse::<i64>().ok());
    let detach_from = c.q("parent_post_id").and_then(|v| v.parse::<i64>().ok());
    if (attach_to.is_some() || detach_from.is_some()) && !ids.is_empty() && c.check_nonce("bulk-media") {
        require(c, "edit_posts")?;
        let parent = attach_to.unwrap_or(0);
        if parent > 0 && !content::get(app, parent).await?.is_some_and(|p| p.ptype != "attachment") {
            anyhow::bail!("Invalid parent.");
        }
        let mut n = 0;
        for id in &ids {
            let Some(p) = content::get(app, *id).await?.filter(|p| p.ptype == "attachment") else { continue };
            if attach_to.is_none() && Some(p.parent_id) != detach_from {
                continue;
            }
            content::save(app, PostInput { id: Some(*id), parent_id: Some(parent), ..Default::default() }, Some(&c.user)).await?;
            n += 1;
        }
        return Ok(Out::Redirect(if attach_to.is_some() { format!("upload?attached={n}") } else { format!("upload?detach={n}") }));
    }
    if let (Some(_), true) = (c.bulk_action().filter(|a| a == "delete"), c.check_nonce("bulk-media")) {
        require(c, "delete_posts")?;
        for id in &ids {
            content::delete(app, *id).await?;
        }
        return Ok(Out::Redirect(format!("upload?deleted={}", ids.len())));
    }
    let paged: u32 = c.q("paged").and_then(|p| p.parse().ok()).unwrap_or(1).max(1);
    let search = c.q("s").filter(|s| !s.is_empty());
    let filter = c.q("attachment-filter").unwrap_or_default();
    let groups = mime_groups(c);
    let orderby = c.q("orderby").filter(|o| ["title", "author", "parent", "date"].contains(&o.as_str())).unwrap_or_else(|| "date".into());
    let order_desc = c.q("order").as_deref() != Some("asc") && !(c.q("orderby").is_some() && c.q("order").is_none() && orderby != "date");
    let mut spec = QuerySpec {
        types: Some(OneOrMany::One("attachment".into())),
        status: Some(OneOrMany::One("inherit".into())),
        search: search.clone(),
        limit: Some(c.per_page("upload_per_page", 20)),
        page: Some(paged),
        order: Some(format!("{orderby}_{}", if order_desc { "desc" } else { "asc" })),
        ..Default::default()
    };
    match filter.as_str() {
        "detached" => spec.parent = Some(0),
        "mine" => spec.author = Some(c.user.id),
        f => {
            if let Some(g) = f.strip_prefix("post_mime_type:").and_then(|k| groups.iter().find(|g| g.0 == k)) {
                spec.mime = Some(g.2.to_string());
            }
        }
    }
    if let Some(m) = c.q("m").filter(|m| m.len() == 6) {
        let ym = format!("{}-{}", &m[..4], &m[4..]);
        spec.date_from = Some(ym.clone());
        spec.date_to = Some(ym);
    }
    let r = crate::query::run(app, &spec).await?;
    let mut rows = Vec::new();
    for it in &r.items {
        let id = it["id"].as_i64().unwrap_or(0);
        let Some(a) = crate::media::attachment_view(app, id).await? else { continue };
        let parent = it["parent_id"].as_i64().unwrap_or(0);
        let parent_title = if parent > 0 { content::get(app, parent).await?.map(|p| p.title) } else { None };
        rows.push(json!({
            "id": id, "title": a["title"], "filename": a["filename"], "mime": a["mime"], "detach_nonce": c.nonce("bulk-media"),
            "thumb": a["sizes"]["thumbnail"]["url"].as_str().or(if a["mime"].as_str().unwrap_or("").starts_with("image/") { a["url"].as_str() } else { None }),
            "author": it["author"]["name"], "parent_title": parent_title, "parent_id": parent,
            "date": crate::i18n::format_date(it["date"].as_str().unwrap_or(""), "Y/m/d"),
            "edit": c.url(&format!("post?post={id}&action=edit")),
            "delete": c.url(&format!("post?post={id}&action=delete&_wpnonce={}", c.nonce(&format!("delete-post_{id}")))),
            "url": a["url"],
        }));
    }
    let months: Vec<Json> = crate::query::months(app, "attachment")
        .await?
        .iter()
        .filter(|m| m.len() == 7)
        .map(|m| json!({"value": m.replace('-', ""), "label": crate::i18n::format_date(&format!("{m}-01 00:00:00"), "F Y")}))
        .collect();
    // Type filters list only the groups that have files (like WordPress).
    let mut type_filters = Vec::new();
    for (key, label, mime) in &groups {
        let n = crate::query::run(app, &QuerySpec { types: Some(OneOrMany::One("attachment".into())), status: Some(OneOrMany::One("inherit".into())), mime: Some(mime.to_string()), limit: Some(1), ..Default::default() }).await?.total;
        if n > 0 {
            type_filters.push(json!({"value": format!("post_mime_type:{key}"), "label": label}));
        }
    }
    let base_q = format!("{}{}{}", c.q("m").map(|m| format!("&m={m}")).unwrap_or_default(), if filter.is_empty() { String::new() } else { format!("&attachment-filter={}", urlencoding::encode(&filter)) }, search.as_deref().map(|s| format!("&s={}", urlencoding::encode(s))).unwrap_or_default());
    let sort = |key: &str| {
        let cur = orderby == key;
        let next = if cur && !order_desc { "desc" } else if cur { "asc" } else if key == "date" { "desc" } else { "asc" };
        json!({"href": format!("upload?mode=list{base_q}&orderby={key}&order={next}"), "class": if cur { format!("sorted {}", if order_desc { "desc" } else { "asc" }) } else { format!("sortable {}", if key == "date" { "asc" } else { "desc" }) }})
    };
    let mut s = Screen::new(
        &c.t("Media Library"),
        "upload.html",
        json!({
            "type_filters": type_filters, "filter": filter, "find_nonce": c.nonce("find-posts"),
            "sort_title": sort("title"), "sort_author": sort("author"), "sort_parent": sort("parent"), "sort_date": sort("date"), "base_q": base_q,
            "rows": rows, "total": r.total, "pages": r.pages.max(1), "paged": paged, "search": search, "months": months, "m": c.q("m").unwrap_or_default(),
            "prev": if paged > 1 { Some(paged - 1) } else { None }, "next": if paged < r.pages { Some(paged + 1) } else { None },
            "bulk_nonce": c.nonce("bulk-media"),
            "items_label": c.app.i18n.tn("%s item", "%s items", r.total as i64, "default", &c.locale).replace("%s", &r.total.to_string()),
        }),
    )
    .current("upload", "upload")
    .class("upload-php")
    .pagenow("upload")
    .columns(vec![("author", c.t("Author")), ("parent", c.t("Uploaded to")), ("date", c.t("Date"))])
    .per_page("upload_per_page", 20);
    if let Some(n) = c.q("deleted") {
        s.notices.push(("success".into(), e(&format!("{} {}", n, c.t("media files permanently deleted.")))));
    }
    for (key, one, many) in [("attached", "Media file attached.", "%s media files attached."), ("detach", "Media file detached.", "%s media files detached.")] {
        if let Some(n) = c.q(key).and_then(|v| v.parse::<i64>().ok()).filter(|n| *n > 0) {
            s.notices.push(("success".into(), e(&if n == 1 { c.t(one) } else { c.t(many).replace("%s", &n.to_string()) })));
        }
    }
    s.scripts.extend(super::screens::scripts_url(&["wp-includes/js/jquery/ui/draggable.min.js", "wp-admin/js/media.min.js"]));
    if c.q("uploaded").is_some() {
        s.notices.push(("success".into(), e(&c.t("Media file uploaded."))));
    }
    if let Some(err) = c.q("upload_error") {
        s.notices.push(("error".into(), e(&err)));
    }
    Ok(Out::Page(s))
}

/// The plain browser uploader (multipart form) of media-new.php.
pub async fn upload_page(c: &Ctx<'_>) -> R {
    require(c, "upload_files")?;
    if c.post() {
        let (fields, files) = parse_multipart(c).await?;
        let nonce = fields.get("_wpnonce").cloned().unwrap_or_default();
        if !crate::users::verify_nonce(c.app, &nonce, "bs-media-new", c.user.id, c.req.session.as_deref().unwrap_or("")) {
            anyhow::bail!("forbidden: nonce");
        }
        let mut last = 0;
        for (name, data) in files {
            match crate::media::upload(c.app, &name, &data, c.user.id, None).await {
                Ok(id) => {
                    last = id;
                    if let Some(alt) = fields.get("alt").filter(|a| !a.is_empty()) {
                        crate::meta::set(c.app, &content::db_for(c.app, "attachment"), &crate::meta::Obj::post("attachment", id), "alt", &json!(alt), None).await?;
                    }
                }
                Err(err) => return Ok(Out::Redirect(format!("upload?upload_error={}", urlencoding::encode(&format!("{name}: {err}"))))),
            }
        }
        let _ = last;
        return Ok(Out::Redirect("upload?uploaded=1".into()));
    }
    let cfg = c.app.cfg();
    Ok(Out::Page(
        Screen::new(
            &c.t("Upload New Media"),
            "media-new.html",
            json!({"max_mb": cfg.media.max_upload_mb, "types": cfg.media.allowed_types.join(", ")}),
        )
        .current("upload", "media-new")
        .class("media-new-php")
        .pagenow("media-new"),
    ))
}

pub(crate) async fn parse_multipart(c: &Ctx<'_>) -> anyhow::Result<(std::collections::HashMap<String, String>, Vec<(String, Vec<u8>)>)> {
    let ct = c.req.headers.get(http::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let boundary = multer::parse_boundary(&ct).map_err(|_| anyhow!("expected a multipart upload"))?;
    let body = c.body.clone();
    let stream = futures::stream::once(async move { Ok::<_, std::io::Error>(body) });
    let mut mp = multer::Multipart::new(stream, boundary);
    let mut fields = std::collections::HashMap::new();
    let mut files = Vec::new();
    while let Some(field) = mp.next_field().await? {
        let name = field.name().unwrap_or("").to_string();
        match field.file_name().map(String::from) {
            Some(fname) if !fname.is_empty() => files.push((fname, field.bytes().await?.to_vec())),
            _ => {
                fields.insert(name, field.text().await.unwrap_or_default());
            }
        }
    }
    Ok((fields, files))
}

/// async-upload.php: plupload of the media modal (action=upload-attachment).
pub async fn async_upload(c: &Ctx<'_>) -> R {
    require(c, "upload_files")?;
    let (fields, files) = parse_multipart(c).await?;
    let nonce = fields.get("_wpnonce").cloned().unwrap_or_default();
    if !crate::users::verify_nonce(c.app, &nonce, "media-form", c.user.id, c.req.session.as_deref().unwrap_or("")) {
        return Ok(Out::Json(json!({"success": false, "data": {"message": c.t("The link you followed has expired."), "filename": ""}})));
    }
    let Some((name, data)) = files.into_iter().next() else { return Ok(Out::Json(json!({"success": false, "data": {"message": "No file", "filename": ""}}))) };
    let parent = fields.get("post_id").and_then(|v| v.parse::<i64>().ok()).filter(|v| *v > 0);
    match crate::media::upload(c.app, &name, &data, c.user.id, parent).await {
        Ok(id) => Ok(Out::Json(json!({"success": true, "data": prepare_for_js(c, id).await?}))),
        Err(err) => Ok(Out::Json(json!({"success": false, "data": {"message": err.to_string(), "filename": name}}))),
    }
}

/// admin-ajax find_posts: the "Attach to existing content" dialog lists posts of every public type.
pub async fn find_posts(c: &Ctx<'_>) -> R {
    let app = c.app;
    let session = c.req.session.clone().unwrap_or_default();
    if !crate::users::verify_nonce(app, &c.f("_ajax_nonce"), "find-posts", c.user.id, &session) || !c.can("edit_posts") {
        return Ok(Out::Json(json!({"success": false, "data": c.t("Sorry, you are not allowed to do that.")})));
    }
    let types: Vec<String> = app.reg.types.values().filter(|t| t.public && t.id != "attachment").map(|t| t.id.clone()).collect();
    let ps = c.f("ps");
    let r = crate::query::run(app, &QuerySpec { types: Some(OneOrMany::Many(types)), status: Some(OneOrMany::One("any".into())), search: Some(ps).filter(|s| !s.trim().is_empty()), limit: Some(50), ..Default::default() }).await?;
    if r.items.is_empty() {
        return Ok(Out::Json(json!({"success": false, "data": c.t("No items found.")})));
    }
    let mut html = format!("<table class=\"widefat\"><thead><tr><th class=\"found-radio\"><br /></th><th>{}</th><th class=\"no-break\">{}</th><th class=\"no-break\">{}</th><th class=\"no-break\">{}</th></tr></thead><tbody>", e(&c.t("Title")), e(&c.t("Type")), e(&c.t("Date")), e(&c.t("Status")));
    for (i, it) in r.items.iter().enumerate() {
        let id = it["id"].as_i64().unwrap_or(0);
        let title = it["title_raw"].as_str().or(it["title"].as_str()).filter(|t| !t.trim().is_empty()).map(String::from).unwrap_or_else(|| c.t("(no title)"));
        let ty = it["type"].as_str().unwrap_or("");
        let label = app.reg.types.get(ty).map(|t| c.t(&t.singular)).unwrap_or_else(|| ty.to_string());
        let stat = match it["status"].as_str().unwrap_or("") {
            "publish" | "private" => c.t("Published"),
            "future" => c.t("Scheduled"),
            "pending" => c.t("Pending Review"),
            _ => c.t("Draft"),
        };
        html.push_str(&format!(
            "<tr class=\"found-posts{}\"><td class=\"found-radio\"><input type=\"radio\" id=\"found-{id}\" name=\"found_post_id\" value=\"{id}\"></td><td><label for=\"found-{id}\">{}</label></td><td class=\"no-break\">{}</td><td class=\"no-break\">{}</td><td class=\"no-break\">{} </td></tr>\n",
            if i % 2 == 0 { " alternate" } else { "" },
            e(&title),
            e(&label),
            e(&crate::i18n::format_date(it["date"].as_str().unwrap_or(""), "Y/m/d")),
            e(&stat)
        ));
    }
    html.push_str("</tbody></table>");
    Ok(Out::Json(json!({"success": true, "data": html})))
}

/// admin-ajax crop-image: the cropper of the media modal (Site Icon) makes a new cropped attachment.
pub async fn crop_image(c: &Ctx<'_>) -> R {
    let app = c.app;
    let id: i64 = c.f("id").parse().unwrap_or(0);
    let fail = |m: String| Ok(Out::Json(json!({"success": false, "data": {"message": m}})));
    let session = c.req.session.clone().unwrap_or_default();
    if !crate::users::verify_nonce(app, &c.f("nonce"), &format!("image_editor-{id}"), c.user.id, &session) || !c.can("upload_files") {
        return fail(c.t("Sorry, you are not allowed to edit this item."));
    }
    // jQuery sends cropDetails[x1]=..; values may be fractional.
    let n = |k: &str| c.f(&format!("cropDetails[{k}]")).parse::<f64>().map(|v| v.max(0.0).round() as u32).unwrap_or(0);
    match crate::media::crop(app, id, (n("x1"), n("y1"), n("width"), n("height")), (n("dst_width"), n("dst_height")), c.user.id).await {
        Ok(new_id) => {
            if !c.f("context").is_empty() {
                let db = content::db_for(app, "attachment");
                crate::meta::set(app, &db, &crate::meta::Obj::post("attachment", new_id), "attachment_context", &json!(c.f("context")), None).await?;
            }
            Ok(Out::Json(json!({"success": true, "data": prepare_for_js(c, new_id).await?})))
        }
        Err(err) => fail(err.to_string()),
    }
}

/// The attachment in the shape of wp_prepare_attachment_for_js().
pub async fn prepare_for_js(c: &Ctx<'_>, id: i64) -> anyhow::Result<Json> {
    let app = c.app;
    let a = crate::media::attachment_view(app, id).await?.ok_or_else(|| anyhow!("attachment {id} not found"))?;
    let p = content::get(app, id).await?.ok_or_else(|| anyhow!("attachment {id} not found"))?;
    let mime = a["mime"].as_str().unwrap_or("application/octet-stream").to_string();
    let (ty, sub) = mime.split_once('/').map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or((mime.clone(), String::new()));
    let ts = crate::util::parse_dt(&p.created).map(|d| d.and_utc().timestamp_millis()).unwrap_or(0);
    let mut sizes = Map::new();
    if let Some(s) = a["sizes"].as_object() {
        for (k, v) in s {
            let w = v["width"].as_i64().unwrap_or(0);
            let h = v["height"].as_i64().unwrap_or(0);
            sizes.insert(k.clone(), json!({"url": v["url"], "width": w, "height": h, "orientation": if h > w { "portrait" } else { "landscape" }}));
        }
    }
    let author = crate::users::get(app, p.author_id).await?;
    let w = a["width"].as_i64().unwrap_or(0);
    let h = a["height"].as_i64().unwrap_or(0);
    let filesize = a["filesize"].as_i64().unwrap_or(0);
    Ok(json!({
        "id": id, "title": p.title, "filename": a["filename"], "url": a["url"], "link": a["url"], "alt": a["alt"], "author": p.author_id.to_string(),
        "description": p.content, "caption": p.excerpt, "name": p.slug, "status": "inherit", "uploadedTo": p.parent_id, "date": ts, "modified": ts,
        "menuOrder": 0, "mime": mime, "type": ty, "subtype": sub, "icon": asset("wp-includes/images/media/default.svg"),
        "dateFormatted": crate::i18n::format_date(&p.created, "F j, Y"),
        "nonces": {"update": c.nonce(&format!("update-post_{id}")), "delete": c.nonce(&format!("delete-post_{id}")), "edit": c.nonce(&format!("image_editor-{id}"))},
        "editLink": c.url(&format!("post?post={id}&action=edit")), "meta": false,
        "authorName": author.map(|u| u.display_name).unwrap_or_default(), "authorLink": "",
        "filesizeInBytes": filesize, "filesizeHumanReadable": human_size(filesize),
        "context": "", "height": h, "width": w, "orientation": if h > w { "portrait" } else { "landscape" },
        "sizes": sizes, "compat": {"item": "", "meta": ""},
        "can": {"save": true, "remove": c.can("delete_posts")},
    }))
}

fn human_size(b: i64) -> String {
    if b >= 1024 * 1024 {
        format!("{:.1} MB", b as f64 / 1048576.0)
    } else if b >= 1024 {
        format!("{} KB", b / 1024)
    } else {
        format!("{b} B")
    }
}

/// Edit screen of an attachment (title, alt, caption, description).
pub async fn edit(c: &Ctx<'_>, p: Post) -> R {
    require(c, "upload_files")?;
    let a = crate::media::attachment_view(c.app, p.id).await?.unwrap_or(Json::Null);
    let mut s = Screen::new(
        &c.t("Edit Media"),
        "attachment.html",
        json!({"post": {"id": p.id, "title": p.title, "caption": p.excerpt, "content": p.content}, "a": a, "delete": c.url(&format!("post?post={}&action=delete&_wpnonce={}", p.id, c.nonce(&format!("delete-post_{}", p.id))))}),
    )
    .current("upload", "upload")
    .class("post-php post-type-attachment")
    .pagenow("post");
    if c.q("message").is_some() {
        s.notices.push(("success".into(), e(&c.t("Media file updated."))));
    }
    Ok(Out::Page(s))
}

/// Saves the attachment edit form (posted to "post" with action=editattachment).
pub async fn save(c: &Ctx<'_>, id: i64) -> R {
    require(c, "upload_files")?;
    let mut meta = Map::new();
    meta.insert("alt".into(), json!(c.f("_wp_attachment_image_alt")));
    content::save(
        c.app,
        PostInput { id: Some(id), title: Some(c.f("post_title")), excerpt: Some(c.f("excerpt")), content: Some(c.f("content")), meta, ..Default::default() },
        Some(&c.user),
    )
    .await?;
    Ok(Out::Redirect(format!("post?post={id}&action=edit&message=4")))
}
