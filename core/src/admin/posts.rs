//! Posts, pages and every content type: the list screen (edit) and the
//! classic editor (post-new / post), like edit.php and post.php.

use super::screens::{asset, require, scripts_url, Ctx, Out, Screen, R};
use crate::content::{self, Post, PostInput};
use crate::util::html_escape as e;
use anyhow::{anyhow, bail};
use wprust_types::query::{OneOrMany, QuerySpec, TaxFilter};
use serde_json::{json, Map, Value as Json};

fn ptype_of(c: &Ctx<'_>) -> String {
    c.q("post_type").filter(|t| !t.is_empty()).unwrap_or_else(|| "post".into())
}

fn caps_for(ptype: &str) -> (&'static str, &'static str, &'static str) {
    // (edit, publish, delete), like capability_type post/page.
    if ptype == "page" {
        ("edit_pages", "publish_pages", "delete_pages")
    } else {
        ("edit_posts", "publish_posts", "delete_posts")
    }
}

fn status_label(c: &Ctx<'_>, s: &str) -> String {
    c.t(match s {
        "publish" => "Published",
        "draft" => "Draft",
        "pending" => "Pending",
        "private" => "Private",
        "future" => "Scheduled",
        "trash" => "Trash",
        _ => s,
    })
}

fn list_href(ptype: &str) -> String {
    if ptype == "post" {
        "edit".into()
    } else {
        format!("edit?post_type={ptype}")
    }
}

/// Query pairs with repeated keys ("post[]=1&post[]=2").
fn query_multi(c: &Ctx<'_>, key: &str) -> Vec<String> {
    c.req.query.iter().filter(|(k, _)| k == key || k == &format!("{key}[]")).map(|(_, v)| v.clone()).collect()
}

pub async fn list(c: &Ctx<'_>) -> R {
    let app = c.app;
    let ptype = ptype_of(c);
    let ct = app.reg.types.get(&ptype).cloned().ok_or_else(|| anyhow!("unknown content type"))?;
    let (edit_cap, _, delete_cap) = caps_for(&ptype);
    require(c, edit_cap)?;

    // Bulk Edit (the "Edit" bulk action of inline-edit-post.js submits the list form with bulk_edit).
    if c.q("bulk_edit").is_some() {
        if !c.check_nonce("bulk-posts") {
            bail!("forbidden: nonce");
        }
        let ids: Vec<i64> = query_multi(c, "post").iter().filter_map(|v| v.parse().ok()).collect();
        let n = bulk_edit(c, &ct, &ids).await?;
        return Ok(Out::Redirect(format!("{}{}updated={n}", list_href(&ptype), if ptype == "post" { "?" } else { "&" })));
    }
    // Bulk and row actions (GET with a nonce, like WordPress).
    if let Some(action) = c.bulk_action() {
        let ids: Vec<i64> = query_multi(c, "post").iter().filter_map(|v| v.parse().ok()).collect();
        if !ids.is_empty() {
            if !c.check_nonce("bulk-posts") {
                bail!("forbidden: nonce");
            }
            require(c, delete_cap)?;
            let mut n = 0;
            for id in &ids {
                match action.as_str() {
                    "trash" => content::set_status(app, *id, "trash").await?,
                    "untrash" => content::set_status(app, *id, "draft").await?,
                    "delete" => content::delete(app, *id).await?,
                    _ => continue,
                }
                n += 1;
            }
            let key = match action.as_str() {
                "trash" => "trashed",
                "untrash" => "untrashed",
                _ => "deleted",
            };
            return Ok(Out::Redirect(format!("{}{}{key}={n}", list_href(&ptype), if ptype == "post" { "?" } else { "&" })));
        }
    }
    if c.q("delete_all").is_some() && c.check_nonce("bulk-posts") {
        require(c, delete_cap)?;
        let rows = content::db_for(app, &ptype).query("SELECT id FROM bs_posts WHERE type = ? AND status = 'trash'", &[ptype.clone().into()]).await?;
        for r in rows {
            content::delete(app, r.i64("id")).await?;
        }
        return Ok(Out::Redirect(list_href(&ptype)));
    }

    let status = c.q("post_status").filter(|s| !s.is_empty() && s != "all");
    let search = c.q("s").filter(|s| !s.is_empty());
    let paged: u32 = c.q("paged").and_then(|p| p.parse().ok()).unwrap_or(1).max(1);
    let orderby = c.q("orderby").unwrap_or_else(|| if ct.hierarchical { "menu_order".into() } else { "date".into() });
    let order = c.q("order").unwrap_or_else(|| if orderby == "title" || orderby == "menu_order" { "asc".into() } else { "desc".into() });
    let mut spec = QuerySpec {
        types: Some(OneOrMany::One(ptype.clone())),
        status: Some(OneOrMany::One(status.clone().unwrap_or_else(|| "any".into()))),
        search: search.clone(),
        limit: Some(c.per_page(&format!("edit_{ptype}_per_page"), 20)),
        page: Some(paged),
        order: Some(format!("{orderby}_{}", if order == "asc" { "asc" } else { "desc" })),
        author: c.q("author").and_then(|a| a.parse().ok()),
        ..Default::default()
    };
    if let Some(m) = c.q("m").filter(|m| m.len() == 6) {
        let ym = format!("{}-{}", &m[..4], &m[4..]);
        spec.date_from = Some(ym.clone());
        spec.date_to = Some(ym);
    }
    if let Some(cat) = c.q("cat").and_then(|v| v.parse::<i64>().ok()).filter(|v| *v > 0) {
        spec.tax.push(TaxFilter { taxonomy: "category".into(), terms: vec![json!(cat)], op: Default::default(), include_children: true, keep_in_facets: false });
    }
    for tx in &ct.taxonomies {
        let key = if tx == "category" { "category_name".to_string() } else if tx == "post_tag" { "tag".to_string() } else { tx.clone() };
        if let Some(slug) = c.q(&key).filter(|v| !v.is_empty()) {
            spec.tax.push(TaxFilter { taxonomy: tx.clone(), terms: vec![json!(slug)], op: Default::default(), include_children: true, keep_in_facets: false });
        }
    }
    let result = crate::query::run(app, &spec).await?;
    let counts = crate::query::status_counts(app, &ptype).await?;
    let count = |s: &str| counts.iter().find(|(k, _)| k == s).map(|(_, n)| *n).unwrap_or(0);
    let all = counts.iter().filter(|(k, _)| k != "trash" && k != "auto-draft" && k != "inherit").map(|(_, n)| n).sum::<i64>();
    let base_href = list_href(&ptype);
    let sep = if ptype == "post" { "?" } else { "&" };
    let mut views = vec![json!({"key": "all", "label": c.t("All"), "count": all, "href": base_href.clone(), "current": status.is_none() && c.q("author").is_none()})];
    let mine = content::db_for(app, &ptype)
        .query("SELECT COUNT(*) AS c FROM bs_posts WHERE type = ? AND author_id = ? AND status NOT IN ('trash','auto-draft','inherit')", &[ptype.clone().into(), c.user.id.into()])
        .await?
        .first()
        .map(|r| r.i64("c"))
        .unwrap_or(0);
    if mine > 0 && mine != all {
        views.push(json!({"key": "mine", "label": c.t("Mine"), "count": mine, "href": format!("{base_href}{sep}author={}", c.user.id), "current": c.q("author").is_some()}));
    }
    for (s, label) in [("publish", "Published"), ("future", "Scheduled"), ("draft", "Drafts"), ("pending", "Pending"), ("private", "Private"), ("trash", "Trash")] {
        let n = count(s);
        if n > 0 {
            views.push(json!({"key": s, "label": c.t(label), "count": n, "href": format!("{base_href}{sep}post_status={s}"), "current": status.as_deref() == Some(s)}));
        }
    }
    let taxes: Vec<crate::registry::Taxonomy> = ct.taxonomies.iter().filter_map(|t| app.reg.taxonomies.get(t)).filter(|t| t.show_admin_column).cloned().collect();
    let with_comments = ct.supports("comments");
    let rows = build_rows(c, &ct, &result.items, status.as_deref()).await?;
    let months: Vec<Json> = crate::query::months(app, &ptype)
        .await?
        .iter()
        .filter(|m| m.len() == 7)
        .map(|m| json!({"value": m.replace('-', ""), "label": crate::i18n::format_date(&format!("{m}-01 00:00:00"), "F Y")}))
        .collect();
    let cats: Vec<Json> = if ct.taxonomies.iter().any(|t| t == "category") {
        content::tree(&content::terms_list(app, "category", &Default::default()).await?).iter().map(|(t, d)| json!({"id": t.id, "name": format!("{}{}", "&nbsp;&nbsp;&nbsp;".repeat(*d), e(&t.name)), "level": d})).collect()
    } else {
        vec![]
    };
    let mut notices: Vec<(String, String)> = vec![];
    for (k, single, plural) in [("updated", "%s post updated.", "%s posts updated."), ("trashed", "%s post moved to the Trash.", "%s posts moved to the Trash."), ("untrashed", "%s post restored from the Trash.", "%s posts restored from the Trash."), ("deleted", "%s post permanently deleted.", "%s posts permanently deleted.")] {
        if let Some(n) = c.q(k).and_then(|v| v.parse::<i64>().ok()) {
            let t = c.app.i18n.tn(single, plural, n, "default", &c.locale).replace("%s", &n.to_string());
            notices.push(("success".into(), e(&t)));
        }
    }
    let title = c.t(&ct.label);
    let mut s = Screen::new(
        &title,
        "edit.html",
        json!({
            "ptype": ptype,
            "label": title,
            "add_label": if ptype == "post" { c.t("Add Post") } else if ptype == "page" { c.t("Add Page") } else { format!("{} {}", c.t("Add"), ct.singular) },
            "new_href": if ptype == "post" { "post-new".to_string() } else { format!("post-new?post_type={ptype}") },
            "base_href": base_href,
            "views": views,
            "rows": rows,
            "taxes": taxes.iter().map(|t| json!({"id": t.id, "label": c.t(&t.label)})).collect::<Vec<_>>(),
            "hierarchical": ct.hierarchical,
            "search": search,
            "status": status.clone().unwrap_or_else(|| "all".into()),
            "is_trash": status.as_deref() == Some("trash"),
            "total": result.total,
            "pages": result.pages.max(1),
            "paged": paged,
            "prev": if paged > 1 { Some(paged - 1) } else { None },
            "next": if paged < result.pages { Some(paged + 1) } else { None },
            "months": months,
            "m": c.q("m").unwrap_or_default(),
            "cats": cats,
            "cat": c.q("cat").unwrap_or_default(),
            "orderby": orderby,
            "order": order,
            "bulk_nonce": c.nonce("bulk-posts"),
            "items_label": c.app.i18n.tn("%s item", "%s items", result.total as i64, "default", &c.locale).replace("%s", &result.total.to_string()),
            "search_label": format!("{} {}", c.t("Search"), title),
            "with_comments": with_comments,
            "inline": inline_form(c, &ct).await?,
        }),
    )
    .current(&list_href(&ptype), &list_href(&ptype))
    .class(&format!("edit-php post-type-{ptype}"))
    .pagenow("edit");
    s.typenow = ptype.clone();
    s.notices = notices;
    // Screen Options: the same column ids as WordPress (author, categories, tags, taxonomy-x, date).
    let mut cols: Vec<(String, String)> = vec![("author".into(), c.t("Author"))];
    for t in &taxes {
        let id = match t.id.as_str() {
            "category" => "categories".to_string(),
            "post_tag" => "tags".to_string(),
            other => format!("taxonomy-{other}"),
        };
        cols.push((id, c.t(&t.label)));
    }
    if with_comments {
        cols.push(("comments".into(), c.t("Comments")));
    }
    cols.push(("date".into(), c.t("Date")));
    s.columns = cols;
    s.per_page = Some((format!("edit_{ptype}_per_page"), 20));
    // Quick Edit uses tag suggestions (jQuery UI autocomplete), like WordPress' inline-edit-post dependencies.
    s.scripts.extend(scripts_url(&["wp-includes/js/jquery/ui/menu.min.js", "wp-includes/js/jquery/ui/autocomplete.min.js", "wp-admin/js/tags-suggest.min.js", "wp-admin/js/inline-edit-post.min.js"]));
    Ok(Out::Page(s))
}

/// Rows of a posts list (also one row for Quick Edit's answer).
async fn build_rows(c: &Ctx<'_>, ct: &crate::registry::ContentType, items: &[Json], view_status: Option<&str>) -> anyhow::Result<Vec<Json>> {
    let app = c.app;
    let ptype = ct.id.clone();
    let base_href = list_href(&ptype);
    let sep = if ptype == "post" { "?" } else { "&" };
    let taxes: Vec<crate::registry::Taxonomy> = ct.taxonomies.iter().filter_map(|t| app.reg.taxonomies.get(t)).filter(|t| t.show_admin_column).cloned().collect();
    let all_taxes: Vec<crate::registry::Taxonomy> = ct.taxonomies.iter().filter_map(|t| app.reg.taxonomies.get(t)).cloned().collect();
    let result_items = items;
    let mut rows = Vec::new();
    let with_comments = ct.supports("comments");
    let comment_counts = if with_comments {
        crate::comments::post_counts(app, &result_items.iter().filter_map(|it| it["id"].as_i64()).collect::<Vec<_>>()).await?
    } else {
        Default::default()
    };
    for it in result_items {
        let id = it["id"].as_i64().unwrap_or(0);
        let st = it["status"].as_str().unwrap_or("");
        let mut states = vec![];
        if st != "publish" && view_status != Some(st) {
            states.push(status_label(c, st));
        }
        if it["has_password"].as_bool().unwrap_or(false) {
            states.push(c.t("Password protected"));
        }
        let front = app.settings.get_str(&app.reg, "reading", "show_on_front") == "page" && app.settings.get_i64(&app.reg, "reading", "page_on_front") == id;
        if front {
            states.push(c.t("Front Page"));
        }
        if app.settings.get_i64(&app.reg, "reading", "page_for_posts") == id {
            states.push(c.t("Posts Page"));
        }
        let date_label = match st {
            "publish" | "private" => c.t("Published"),
            "future" => c.t("Scheduled"),
            _ => c.t("Last Modified"),
        };
        let date_val = if st == "draft" || st == "pending" { it["modified"].as_str().unwrap_or("") } else { it["date"].as_str().unwrap_or("") };
        let mut tax_cols = Vec::new();
        for t in &taxes {
            let list: Vec<Json> = it["terms"][&t.id]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .iter()
                .map(|x| {
                    let key = if t.id == "category" { "category_name" } else if t.id == "post_tag" { "tag" } else { t.id.as_str() };
                    json!({"name": x["name"], "href": format!("{base_href}{sep}{key}={}", x["slug"].as_str().unwrap_or(""))})
                })
                .collect();
            tax_cols.push(json!({"id": t.id, "label": c.t(&t.label), "terms": list}));
        }
        let depth = if ct.hierarchical { ancestors(app, it["parent_id"].as_i64().unwrap_or(0)).await } else { 0 };
        // Quick Edit data (WordPress get_inline_data).
        let dtq = crate::util::parse_dt(it["date"].as_str().unwrap_or("")).unwrap_or_default();
        let password = if it["has_password"].as_bool().unwrap_or(false) { content::get(app, id).await?.and_then(|p| p.password).unwrap_or_default() } else { String::new() };
        let inline_terms: Vec<Json> = all_taxes
            .iter()
            .map(|t| {
                let list = it["terms"][&t.id].as_array().cloned().unwrap_or_default();
                let value = if t.hierarchical {
                    list.iter().filter_map(|x| x["id"].as_i64()).map(|i| i.to_string()).collect::<Vec<_>>().join(",")
                } else {
                    list.iter().filter_map(|x| x["name"].as_str()).collect::<Vec<_>>().join(", ")
                };
                json!({"id": t.id, "hierarchical": t.hierarchical, "value": value})
            })
            .collect();
        let comment_status = match it["meta"]["comment_status"].as_str() {
            Some(v) => v.to_string(),
            None => app.settings.get_str(&app.reg, "discussion", "default_comment_status"),
        };
        rows.push(json!({
            "id": id,
            "title_raw": it["title_raw"],
            "slug": it["slug"],
            "password": password,
            "parent_id": it["parent_id"],
            "menu_order": it["menu_order"],
            "level": depth,
            "comment_status": comment_status,
            "inline_terms": inline_terms,
            "d": {"jj": format!("{:02}", chrono::Datelike::day(&dtq)), "mm": format!("{:02}", chrono::Datelike::month(&dtq)), "aa": chrono::Datelike::year(&dtq), "hh": format!("{:02}", chrono::Timelike::hour(&dtq)), "mn": format!("{:02}", chrono::Timelike::minute(&dtq)), "ss": format!("{:02}", chrono::Timelike::second(&dtq))},
            "title": if it["title_raw"].as_str().unwrap_or("").is_empty() { c.t("(no title)") } else { it["title_raw"].as_str().unwrap_or("").to_string() },
            "title_prefix": "— ".repeat(depth),
            "status": st,
            "states": states.join(", "),
            "author": it["author"]["name"],
            "author_id": it["author"]["id"],
            "url": it["url"],
            "date_label": date_label,
            "date": crate::i18n::format_date(date_val, "Y/m/d \\a\\t g:i a"),
            "tax": tax_cols,
            "comments": if with_comments { let (a, h) = comment_counts.get(&id).copied().unwrap_or((0, 0)); super::comments::count_bubble(c, id, a, h) } else { String::new() },
            "edit": c.url(&format!("post?post={id}&action=edit")),
            "trash": c.url(&format!("post?post={id}&action=trash&_wpnonce={}", c.nonce(&format!("trash-post_{id}")))),
            "untrash": c.url(&format!("post?post={id}&action=untrash&_wpnonce={}", c.nonce(&format!("untrash-post_{id}")))),
            "delete": c.url(&format!("post?post={id}&action=delete&_wpnonce={}", c.nonce(&format!("delete-post_{id}")))),
            "view_label": if st == "publish" { c.t("View") } else { c.t("Preview") },
            "view": if st == "publish" { it["url"].as_str().unwrap_or("").to_string() } else { format!("{}/?p={id}&preview=true", app.site_url()) },
        }));
    }
    Ok(rows)
}

/// Data of the Quick Edit / Bulk Edit rows: authors, taxonomies (checklists), statuses.
async fn inline_form(c: &Ctx<'_>, ct: &crate::registry::ContentType) -> anyhow::Result<Json> {
    let app = c.app;
    let mut taxes = vec![];
    for t in ct.taxonomies.iter().filter_map(|t| app.reg.taxonomies.get(t)) {
        if t.hierarchical {
            let all = content::terms_list(app, &t.id, &Default::default()).await?;
            let field = if t.id == "category" { "post_category[]".to_string() } else { format!("tax_input[{}][]", t.id) };
            let items: Vec<Json> = content::tree(&all).iter().map(|(x, d)| json!({"id": x.id, "name": x.name, "depth": d, "field": field})).collect();
            taxes.push(json!({"id": t.id, "label": c.t(&t.label), "hierarchical": true, "field": field, "items": items}));
        } else {
            taxes.push(json!({"id": t.id, "label": c.t(&t.label), "hierarchical": false}));
        }
    }
    let authors: Vec<Json> = if c.can("edit_others_posts") {
        let (all, _) = crate::users::list(app, &crate::users::UserListArgs { per_page: Some(500), ..Default::default() }).await?;
        all.iter().filter(|u| app.user_can(u, "edit_posts")).map(|u| json!({"id": u.id, "name": format!("{} ({})", u.display_name, u.login)})).collect()
    } else {
        vec![]
    };
    let now = chrono::Utc::now().naive_utc();
    Ok(json!({
        "nonce": c.nonce("inlineeditnonce"),
        "taxes": taxes,
        "authors": authors,
        "comments": ct.supports("comments"),
        "can_publish": c.can(caps_for(&ct.id).1),
        "months": (1..=12).map(|m| json!({"v": format!("{m:02}"), "t": crate::i18n::format_date(&format!("2026-{m:02}-01 00:00:00"), "M")})).collect::<Vec<_>>(),
        "now": {"jj": now.format("%d").to_string(), "mm": now.format("%m").to_string(), "aa": now.format("%Y").to_string(), "hh": now.format("%H").to_string(), "mn": now.format("%M").to_string(), "ss": now.format("%S").to_string()},
        "colspan": 4 + ct.taxonomies.len() + usize::from(ct.supports("comments")),
    }))
}

/// Bulk Edit: status, author, comments, and terms added to the selected posts.
async fn bulk_edit(c: &Ctx<'_>, ct: &crate::registry::ContentType, ids: &[i64]) -> anyhow::Result<usize> {
    let app = c.app;
    let status = c.q("_status").filter(|v| v != "-1" && !v.is_empty());
    if status.as_deref() == Some("publish") || status.as_deref() == Some("future") {
        require(c, caps_for(&ct.id).1)?;
    }
    let author = c.q("post_author").and_then(|v| v.parse::<i64>().ok()).filter(|v| *v > 0 && c.can("edit_others_posts"));
    let comment_status = c.q("comment_status").filter(|v| v == "open" || v == "closed");
    let mut n = 0;
    for id in ids {
        let Some(p) = content::get(app, *id).await? else { continue };
        if p.ptype != ct.id || p.status == "trash" {
            continue;
        }
        // Terms are added, never removed (as in WordPress).
        let mut terms = Map::new();
        for t in ct.taxonomies.iter().filter_map(|t| app.reg.taxonomies.get(t)) {
            let current: Vec<i64> = content::object_terms(app, &[*id], Some(&t.id)).await?.remove(id).unwrap_or_default().iter().map(|x| x.id).collect();
            let added: Vec<Json> = if t.hierarchical {
                let key = if t.id == "category" { "post_category".to_string() } else { format!("tax_input[{}]", t.id) };
                query_multi(c, &key).iter().filter_map(|v| v.parse::<i64>().ok()).filter(|v| *v > 0).map(Json::from).collect()
            } else {
                c.q(&format!("tax_input[{}]", t.id)).unwrap_or_default().split(',').map(str::trim).filter(|v| !v.is_empty()).map(Json::from).collect()
            };
            if added.is_empty() {
                continue;
            }
            let mut all: Vec<Json> = current.iter().map(|v| Json::from(*v)).collect();
            all.extend(added);
            terms.insert(t.id.clone(), Json::Array(all));
        }
        content::save(app, PostInput { id: Some(*id), ptype: Some(ct.id.clone()), status: status.clone(), author_id: author, terms, ..Default::default() }, Some(&c.user)).await?;
        if let Some(cs) = &comment_status {
            crate::meta::set(app, &content::db_for(app, &ct.id), &crate::meta::Obj::post(&ct.id, *id), "comment_status", &json!(cs), None).await?;
        }
        n += 1;
    }
    Ok(n)
}

/// admin-ajax inline-save: Quick Edit of one post; answers with the new row.
pub async fn inline_save(c: &Ctx<'_>) -> R {
    let app = c.app;
    let id: i64 = c.f("post_ID").parse().unwrap_or(0);
    let Some(p) = content::get(app, id).await? else { return Ok(super::screens::Out::Raw(axum::response::IntoResponse::into_response(c.t("Item not updated.")))) };
    let ct = app.reg.types.get(&p.ptype).cloned().ok_or_else(|| anyhow!("unknown content type"))?;
    let n = c.f("_inline_edit");
    if !crate::users::verify_nonce(app, &n, "inlineeditnonce", c.user.id, c.req.session.as_deref().unwrap_or("")) || !c.can(caps_for(&p.ptype).0) {
        return Ok(super::screens::Out::Raw(axum::response::IntoResponse::into_response("-1")));
    }
    let mut status = c.f("_status");
    if c.f("keep_private") == "private" {
        status = "private".into();
    }
    if (status == "publish" || status == "future" || status == "private") && !c.can(caps_for(&p.ptype).1) {
        status = p.status.clone();
    }
    let date = Some(format!("{}-{}-{} {}:{}:{}", c.f("aa"), c.f("mm"), c.f("jj"), c.f("hh"), c.f("mn"), if c.f("ss").is_empty() { "00".into() } else { c.f("ss") })).filter(|d| crate::util::parse_dt(d).is_some());
    let mut terms = Map::new();
    if let Some(cats) = c.form_multi.get("post_category") {
        terms.insert("category".into(), Json::Array(cats.iter().filter_map(|v| v.parse::<i64>().ok()).filter(|v| *v > 0).map(Json::from).collect()));
    }
    for tx in ct.taxonomies.iter().filter(|t| *t != "category") {
        if let Some(list) = c.form_multi.get(&format!("tax_input[{tx}]")) {
            terms.insert(tx.clone(), Json::Array(list.iter().filter(|v| *v != "0").map(|v| json!(v)).collect()));
        } else if let Some(v) = c.form.get(&format!("tax_input[{tx}]")) {
            terms.insert(tx.clone(), json!(v));
        }
    }
    let password = if status == "private" { None } else { Some(c.f("post_password")).filter(|p| !p.is_empty()) };
    let input = PostInput {
        id: Some(id),
        ptype: Some(p.ptype.clone()),
        title: Some(c.f("post_title")),
        slug: c.form.get("post_name").cloned().filter(|s| !s.is_empty()),
        status: Some(status).filter(|s| !s.is_empty()),
        author_id: c.f("post_author").parse::<i64>().ok().filter(|a| *a > 0 && c.can("edit_others_posts")),
        parent_id: c.form.get("post_parent").and_then(|v| v.parse().ok()),
        menu_order: c.form.get("menu_order").and_then(|v| v.parse().ok()),
        date,
        password: Some(password.unwrap_or_default()),
        terms,
        ..Default::default()
    };
    content::save(app, input, Some(&c.user)).await?;
    if ct.supports("comments") {
        let v = if c.f("comment_status") == "open" { "open" } else { "closed" };
        crate::meta::set(app, &content::db_for(app, &p.ptype), &crate::meta::Obj::post(&p.ptype, id), "comment_status", &json!(v), None).await?;
    }
    let spec = QuerySpec { types: Some(OneOrMany::One(p.ptype.clone())), status: Some(OneOrMany::One("any".into())), ids: Some(vec![id]), limit: Some(1), ..Default::default() };
    let items = crate::query::run(app, &spec).await?.items;
    let rows = build_rows(c, &ct, &items, None).await?;
    let html = super::screens::render_fragment(
        app,
        &c.locale,
        "post-row.html",
        &json!({"r": rows.first(), "ptype": p.ptype, "base_href": list_href(&p.ptype), "with_comments": ct.supports("comments"), "hierarchical": ct.hierarchical, "user": {"id": c.user.id}}),
    )?;
    let mut r = axum::response::IntoResponse::into_response(html);
    r.headers_mut().insert(http::header::CONTENT_TYPE, http::HeaderValue::from_static("text/html; charset=UTF-8"));
    Ok(super::screens::Out::Raw(r))
}

async fn ancestors(app: &crate::app::App, mut parent: i64) -> usize {
    let mut d = 0;
    while parent > 0 && d < 10 {
        match content::get(app, parent).await {
            Ok(Some(p)) => {
                parent = p.parent_id;
                d += 1;
            }
            _ => break,
        }
    }
    d
}

/// post?post=ID&action=edit|trash|untrash|delete, and POST saves.
pub async fn post(c: &Ctx<'_>) -> R {
    let app = c.app;
    if c.post() {
        return save(c).await;
    }
    let id: i64 = c.q("post").and_then(|v| v.parse().ok()).unwrap_or(0);
    let action = c.q("action").unwrap_or_else(|| "edit".into());
    let p = content::get(app, id).await?.ok_or_else(|| anyhow!("You attempted to edit an item that does not exist. Perhaps it was deleted?"))?;
    let (_, _, delete_cap) = caps_for(&p.ptype);
    match action.as_str() {
        "trash" | "untrash" | "delete" => {
            if !c.check_nonce(&format!("{action}-post_{id}")) {
                bail!("forbidden: nonce");
            }
            require(c, delete_cap)?;
            match action.as_str() {
                "trash" => content::set_status(app, id, "trash").await?,
                "untrash" => content::set_status(app, id, "draft").await?,
                _ => content::delete(app, id).await?,
            }
            if p.ptype == "attachment" {
                return Ok(Out::Redirect("upload?deleted=1".into()));
            }
            let key = match action.as_str() {
                "trash" => "trashed",
                "untrash" => "untrashed",
                _ => "deleted",
            };
            Ok(Out::Redirect(format!("{}{}{key}=1&ids={id}", list_href(&p.ptype), if p.ptype == "post" { "?" } else { "&" })))
        }
        _ => {
            if p.ptype == "attachment" {
                return super::media::edit(c, p).await;
            }
            edit(c, Some(p)).await
        }
    }
}

/// The classic editor for a new or an existing post.
pub async fn edit(c: &Ctx<'_>, existing: Option<Post>) -> R {
    let app = c.app;
    let (p, is_new) = match existing {
        Some(p) => (p, false),
        None => {
            let ptype = ptype_of(c);
            if ptype == "attachment" {
                return Ok(Out::Redirect("media-new".into()));
            }
            require(c, caps_for(&ptype).0)?;
            // Like WordPress: an auto-draft gives media and the featured image a parent.
            let id = content::save(
                app,
                PostInput { ptype: Some(ptype.clone()), status: Some("auto-draft".into()), title: Some(String::new()), content: Some(String::new()), author_id: Some(c.user.id), ..Default::default() },
                Some(&c.user),
            )
            .await?;
            (content::get(app, id).await?.ok_or_else(|| anyhow!("auto-draft vanished"))?, true)
        }
    };
    let ct = app.reg.types.get(&p.ptype).cloned().ok_or_else(|| anyhow!("unknown content type"))?;
    require(c, caps_for(&p.ptype).0)?;
    let db = content::db_for(app, &p.ptype);
    let meta = crate::meta::load_many(app, &db, "post", &[(p.id, p.ptype.clone())].into_iter().collect(), None).await?.remove(&p.id).unwrap_or_default();
    let terms = content::object_terms(app, &[p.id], None).await?.remove(&p.id).unwrap_or_default();
    // Taxonomy boxes.
    let mut tax_boxes = Vec::new();
    for tx in &ct.taxonomies {
        let Some(t) = app.reg.taxonomies.get(tx) else { continue };
        let selected: Vec<i64> = terms.iter().filter(|x| &x.taxonomy == tx).map(|x| x.id).collect();
        if t.hierarchical {
            let all = content::terms_list(app, tx, &Default::default()).await?;
            let mut checklist = String::new();
            let mut stack_depth = 0;
            let tree = content::tree(&all);
            for (i, (term, depth)) in tree.iter().enumerate() {
                while stack_depth > *depth {
                    checklist.push_str("</ul></li>");
                    stack_depth -= 1;
                }
                let checked = if selected.contains(&term.id) || (is_new && tx == "category" && term.slug == "uncategorized") { " checked='checked'" } else { "" };
                let field = if tx == "category" { "post_category[]".to_string() } else { format!("tax_input[{tx}][]") };
                checklist.push_str(&format!(
                    "<li id='{tx}-{id}'><label class=\"selectit\"><input value=\"{id}\" type=\"checkbox\" name=\"{field}\" id=\"in-{tx}-{id}\"{checked} /> {name}</label>",
                    id = term.id,
                    name = e(&term.name)
                ));
                let next_depth = tree.get(i + 1).map(|x| x.1).unwrap_or(0);
                if next_depth > *depth {
                    checklist.push_str("<ul class='children'>");
                    stack_depth += 1;
                } else {
                    checklist.push_str("</li>");
                }
            }
            while stack_depth > 0 {
                checklist.push_str("</ul></li>");
                stack_depth -= 1;
            }
            let parents: Vec<Json> = tree.iter().map(|(t2, d)| json!({"id": t2.id, "name": format!("{}{}", "&nbsp;&nbsp;&nbsp;".repeat(*d), e(&t2.name))})).collect();
            tax_boxes.push(json!({"id": tx, "label": c.t(&t.label), "singular": c.t(&t.singular), "hierarchical": true, "checklist": checklist, "parents": parents, "add_nonce": c.nonce(&format!("add-{tx}"))}));
        } else {
            let names: Vec<String> = terms.iter().filter(|x| &x.taxonomy == tx).map(|x| x.name.clone()).collect();
            tax_boxes.push(json!({"id": tx, "label": c.t(&t.label), "singular": c.t(&t.singular), "hierarchical": false, "value": names.join(","), "names": names}));
        }
    }
    // Typed meta fields declared for this type (plugins, theme).
    let mut fields = Vec::new();
    for d in app.reg.meta_fields_for(&p.ptype) {
        if d.key.starts_with("seo_") || d.key == "thumbnail_id" || d.object == "post" && ["attached_file", "attachment_metadata", "alt"].contains(&d.key.as_str()) {
            continue;
        }
        let v = meta.get(&d.key).cloned().unwrap_or(Json::Null);
        let (amount, currency) = if d.ty == wprust_types::meta::ValueType::Money {
            (v["amount"].as_str().unwrap_or("").to_string(), v["currency"].as_str().unwrap_or(&app.cfg().currencies.base).to_string())
        } else {
            (String::new(), String::new())
        };
        fields.push(json!({
            "key": d.key, "label": d.label.clone().unwrap_or_else(|| d.key.replace('_', " ")), "type": d.ty.as_str(),
            "value": match &v { Json::String(s) => s.clone(), Json::Null => String::new(), Json::Bool(b) => b.to_string(), other => other.to_string() },
            "checked": v.as_bool().unwrap_or(false),
            "amount": amount, "currency": currency,
        }));
    }
    let thumb_id = meta.get("thumbnail_id").and_then(|v| v.as_i64()).unwrap_or(0);
    let thumb = if thumb_id > 0 { crate::media::attachment_view(app, thumb_id).await? } else { None };
    let url = content::permalink(app, &p, None).await?;
    let mut live = p.clone();
    live.status = "publish".into();
    if live.slug.is_empty() {
        live.slug = "%postname%".into();
    }
    let sample = content::permalink(app, &live, None).await.unwrap_or_default();
    let dt = crate::util::parse_dt(&p.created).unwrap_or_default();
    use chrono::{Datelike, Timelike};
    let publish_label = if is_new || p.status == "auto-draft" || p.status == "draft" || p.status == "pending" {
        if p.created > crate::util::now() { c.t("Schedule") } else { c.t("Publish") }
    } else {
        c.t("Update")
    };
    let parents: Vec<Json> = if ct.hierarchical {
        let all = crate::query::run(app, &QuerySpec { types: Some(OneOrMany::One(p.ptype.clone())), status: Some(OneOrMany::One("any".into())), limit: Some(500), order: Some("menu_order_asc".into()), exclude: Some(vec![p.id]), ..Default::default() }).await?;
        all.items.iter().map(|x| json!({"id": x["id"], "title": x["title_raw"]})).collect()
    } else {
        vec![]
    };
    let message = c.q("message").and_then(|m| m.parse::<i32>().ok()).map(|m| match m {
        1 => format!("{} <a href=\"{}\">{}</a>", e(&c.t("Post updated.")), e(&url), e(&c.t("View post"))),
        6 => format!("{} <a href=\"{}\">{}</a>", e(&c.t("Post published.")), e(&url), e(&c.t("View post"))),
        8 => e(&c.t("Post submitted.")),
        9 => e(&c.t("Post scheduled.")),
        10 => format!("{} <a target=\"_blank\" href=\"{}\">{}</a>", e(&c.t("Post draft updated.")), e(&url), e(&c.t("Preview post"))),
        _ => e(&c.t("Post updated.")),
    });
    // Discussion and Comments boxes.
    let supports_comments = ct.supports("comments");
    let comment_open = match meta.get("comment_status").and_then(|v| v.as_str()) {
        Some(v) => v == "open",
        None => app.settings.get_str(&app.reg, "discussion", "default_comment_status") == "open",
    };
    let (comment_rows, comment_total) = if supports_comments && !is_new {
        let (list, total) = crate::comments::list(app, &crate::comments::ListArgs { post_id: Some(p.id), per_page: Some(10), ..Default::default() }).await?;
        let mut html = String::new();
        for v in crate::comments::admin_views(app, &list).await? {
            html.push_str(&super::comments::row_for(c, &v, true).await?);
        }
        (html, total)
    } else {
        (String::new(), 0)
    };
    // Author box: users who can write.
    let authors: Vec<Json> = if c.can("edit_others_posts") {
        let (all, _) = crate::users::list(app, &crate::users::UserListArgs { per_page: Some(500), ..Default::default() }).await?;
        all.iter().filter(|u| app.user_can(u, "edit_posts")).map(|u| json!({"id": u.id, "name": format!("{} ({})", u.display_name, u.login)})).collect()
    } else {
        vec![]
    };
    // Custom Fields box: meta that no plugin or theme declared (WordPress custom fields), not "_private".
    let custom_fields: Vec<Json> = if ct.supports("custom-fields") {
        db.query("SELECT id, meta_key, v_string, v_json, value_type FROM bs_meta WHERE object_type = 'post' AND object_id = ? AND lang IS NULL ORDER BY meta_key, id", &[p.id.into()])
            .await?
            .iter()
            .filter(|r| {
                let k = r.str("meta_key");
                !k.starts_with('_') && app.reg.meta_decl(&p.ptype, &k).is_none() && !["comment_status", "screen_prefs"].contains(&k.as_str())
            })
            .map(|r| {
                let v = if r.str("value_type") == "json" { r.opt_str("v_json").unwrap_or_default() } else { r.opt_str("v_string").unwrap_or_default() };
                json!({"id": r.i64("id"), "key": r.str("meta_key"), "value": v, "del_nonce": c.nonce(&format!("delete-meta_{}", r.i64("id")))})
            })
            .collect()
    } else {
        vec![]
    };
    let seo_title = meta.get("seo_title").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let seo_desc = meta.get("seo_description").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let vars = json!({
        "post": {"id": p.id, "type": p.ptype, "status": p.status, "title": p.title, "content": p.content, "excerpt": p.excerpt, "slug": p.slug,
                  "password": p.password.clone().unwrap_or_default(), "parent_id": p.parent_id, "menu_order": p.menu_order, "author_id": p.author_id, "url": url,
                  "modified": crate::i18n::format_date(&p.modified, "F j, Y \\a\\t g:i a")},
        "is_new": is_new,
        "ct": {"id": ct.id, "label": c.t(&ct.label), "singular": c.t(&ct.singular), "hierarchical": ct.hierarchical, "supports_excerpt": ct.supports("excerpt"), "supports_thumbnail": ct.supports("thumbnail"), "supports_editor": ct.supports("editor"), "supports_page_attributes": ct.supports("page-attributes") || ct.hierarchical},
        "heading": if is_new { if p.ptype == "post" { c.t("Add Post") } else if p.ptype == "page" { c.t("Add Page") } else { format!("{} {}", c.t("Add"), ct.singular) } } else if p.ptype == "post" { c.t("Edit Post") } else if p.ptype == "page" { c.t("Edit Page") } else { format!("{} {}", c.t("Edit"), ct.singular) },
        "new_href": if p.ptype == "post" { "post-new".to_string() } else { format!("post-new?post_type={}", p.ptype) },
        "sample_permalink": sample,
        "status_label": if p.status == "auto-draft" { c.t("Draft") } else { status_label(c, &p.status) },
        "visibility": if p.status == "private" { "private" } else if p.password.is_some() { "password" } else { "public" },
        "publish_label": publish_label,
        "published": p.status == "publish" || p.status == "private" || p.status == "future",
        "date": {"mm": format!("{:02}", dt.month()), "jj": format!("{:02}", dt.day()), "aa": dt.year(), "hh": format!("{:02}", dt.hour()), "mn": format!("{:02}", dt.minute()), "ss": format!("{:02}", dt.second()),
                  "label": crate::i18n::format_date(&p.created, "M j, Y \\a\\t H:i")},
        "months": (1..=12).map(|m| json!({"v": format!("{m:02}"), "t": crate::i18n::format_date(&format!("2026-{m:02}-01 00:00:00"), "M")})).collect::<Vec<_>>(),
        "tax_boxes": tax_boxes,
        "fields": fields,
        "currencies": app.cfg().currencies.list,
        "thumb": thumb,
        "thumb_id": thumb_id,
        "parents": parents,
        "seo": {"title": seo_title, "description": seo_desc, "noindex": meta.get("seo_noindex").and_then(|v| v.as_bool()).unwrap_or(false),
                 "canonical": meta.get("seo_canonical").and_then(|v| v.as_str()).unwrap_or(""), "site": app.settings.get_str(&app.reg, "general", "blogname")},
        "trash_url": c.url(&format!("post?post={}&action=trash&_wpnonce={}", p.id, c.nonce(&format!("trash-post_{}", p.id)))),
        "preview_url": format!("{}/?p={}&preview=true", app.site_url(), p.id),
        "can_publish": c.can(caps_for(&p.ptype).1),
        "supports_comments": supports_comments,
        "comment_open": comment_open,
        "comment_rows": comment_rows,
        "comment_total": comment_total,
        "reply_nonce": c.nonce("replyto-comment"),
        "authors": authors,
        "custom_fields": custom_fields,
        "supports_custom_fields": ct.supports("custom-fields"),
        "add_meta_nonce": c.nonce("add-meta"),
        "supports_author": ct.supports("author"),
    });
    let heading = vars["heading"].as_str().unwrap_or("").to_string();
    let mut s = Screen::new(&heading, "post.html", vars).current(&list_href(&p.ptype), if is_new { "" } else { "" }).class(&format!("post-php post-type-{} {}", p.ptype, if is_new { "post-new-php" } else { "" })).pagenow("post");
    s.typenow = p.ptype.clone();
    if let Some(m) = message {
        s.notices.push(("success".into(), m));
    }
    if is_new {
        s.current = (list_href(&p.ptype), if p.ptype == "post" { "post-new".into() } else { format!("post-new?post_type={}", p.ptype) });
    }
    editor_assets(c, &mut s, p.id, &p.ptype, thumb_id);
    // Boxes of Screen Options; the hidden ones are those WordPress hides by default.
    let mut boxes: Vec<(String, String)> = vec![];
    for tb in s.vars["tax_boxes"].as_array().cloned().unwrap_or_default() {
        let id = tb["id"].as_str().unwrap_or("").to_string();
        let bid = if tb["hierarchical"].as_bool().unwrap_or(false) { format!("{id}div") } else { format!("tagsdiv-{id}") };
        boxes.push((bid, tb["label"].as_str().unwrap_or("").to_string()));
    }
    if ct.supports("page-attributes") || ct.hierarchical {
        boxes.push(("pageparentdiv".into(), c.t("Page Attributes")));
    }
    if ct.supports("thumbnail") {
        boxes.push(("postimagediv".into(), c.t("Featured image")));
    }
    if ct.supports("excerpt") {
        boxes.push(("postexcerpt".into(), c.t("Excerpt")));
    }
    if ct.supports("custom-fields") {
        boxes.push(("postcustom".into(), c.t("Custom Fields")));
    }
    if ct.supports("comments") {
        boxes.push(("commentstatusdiv".into(), c.t("Discussion")));
        if !is_new {
            boxes.push(("commentsdiv".into(), c.t("Comments")));
        }
    }
    if !is_new {
        boxes.push(("slugdiv".into(), c.t("Slug")));
    }
    if ct.supports("author") && c.can("edit_others_posts") {
        boxes.push(("authordiv".into(), c.t("Author")));
    }
    boxes.push(("bs-seo".into(), "SEO".into()));
    s.screen_options = boxes;
    s.default_hidden = ["slugdiv", "trackbacksdiv", "postcustom", "postexcerpt", "commentstatusdiv", "commentsdiv", "authordiv", "revisionsdiv"].iter().map(|b| b.to_string()).collect();
    if ct.supports("comments") {
        s.scripts.push(asset("wp-admin/js/edit-comments.min.js"));
        s.pre_js.push_str("\nvar adminCommentsSettings = {\"hotkeys_highlight_first\":\"\",\"hotkeys_highlight_last\":\"\"};");
    }
    Ok(Out::Page(s))
}

/// The media modal settings (wp.media l10n, settings, models, plupload) as a script.
pub fn media_settings_js(c: &Ctx<'_>, post_id: i64, thumb_id: i64) -> String {
    let app = c.app;
    let ajax = c.url("ajax");
    let max = app.cfg().media.max_upload_mb * 1024 * 1024;
    let exts: Vec<String> = app.cfg().media.allowed_types.iter().flat_map(|m| mime_guess::get_mime_extensions_str(m).map(|x| x.to_vec()).unwrap_or_default()).map(String::from).collect();
    let l10n = super::Assets::get("wprust/editor-l10n.js").map(|f| String::from_utf8_lossy(&f.data).into_owned()).unwrap_or_default().replace("__ADMIN__", &c.base);
    let settings = json!({
        "tabs": [], "tabUrl": "", "mimeTypes": {"image": c.t("Images"), "application/pdf": c.t("Documents")},
        "captions": true,
        "nonce": {"sendToEditor": c.nonce("media-send-to-editor"), "setAttachmentThumbnail": c.nonce("set-attachment-thumbnail")},
        "post": {"id": post_id, "nonce": c.nonce(&format!("update-post_{post_id}")), "featuredImageId": if thumb_id > 0 { thumb_id } else { -1 }},
        "defaultProps": {"link": "none", "align": "", "size": ""},
        "attachmentCounts": {"audio": 0, "video": 0},
        "embedExts": [], "embedMimes": {}, "contentWidth": null, "months": [], "mediaTrash": 0, "infiniteScrolling": 1,
    });
    format!(
        "{l10n}\n_wpMediaViewsL10n.settings = {settings};\n\
         var _wpMediaModelsL10n = {{\"settings\":{{\"ajaxurl\":\"{ajax}\",\"post\":{{\"id\":{post_id}}}}}}};\n\
         var _wpPluploadSettings = {{\"defaults\":{{\"file_data_name\":\"async-upload\",\"url\":\"{upload}\",\"filters\":{{\"max_file_size\":\"{max}b\",\"mime_types\":[{{\"extensions\":\"{exts}\"}}]}},\"multipart_params\":{{\"action\":\"upload-attachment\",\"_wpnonce\":\"{unonce}\"}}}},\"browser\":{{\"mobile\":false,\"supported\":true}},\"limitExceeded\":false}};\n\
         var _wpUtilSettings = {{\"ajax\":{{\"url\":\"{ajax}\"}}}};",
        upload = c.url("async-upload"),
        exts = exts.join(","),
        unonce = c.nonce("media-form"),
    )
}

/// The Backbone templates of the media modal.
pub fn media_templates(c: &Ctx<'_>) -> String {
    super::Assets::get("wprust/media-templates.html").map(|f| String::from_utf8_lossy(&f.data).into_owned()).unwrap_or_default().replace("__ADMIN__", &c.base)
}

/// Scripts, settings and templates of the media modal alone (no editor), e.g. for the Site Icon chooser.
pub fn media_modal_assets(c: &Ctx<'_>, s: &mut Screen) {
    s.styles.push(asset("wp-includes/css/media-views.min.css"));
    s.scripts.extend(scripts_url(&[
        "wp-includes/js/plupload/moxie.min.js",
        "wp-includes/js/plupload/plupload.min.js",
        "wp-includes/js/shortcode.min.js",
        "wp-includes/js/backbone.min.js",
        "wp-includes/js/wp-backbone.min.js",
        "wp-includes/js/media-models.min.js",
        "wp-includes/js/plupload/wp-plupload.min.js",
        "wp-includes/js/api-request.min.js",
        "wp-includes/js/media-views.min.js",
        "wp-includes/js/media-editor.min.js",
        "wp-includes/js/media-audiovideo.min.js",
    ]));
    s.pre_js.push_str(&format!("var userSettings = {{\"url\":\"/\",\"uid\":\"{}\",\"time\":\"{}\",\"secure\":\"\"}};\n{}\n", c.user.id, chrono::Utc::now().timestamp(), media_settings_js(c, 0, 0)));
    s.footer_html.push_str(&media_templates(c));
}

/// Scripts, settings and templates of the classic editor and the media modal.
pub fn editor_assets(c: &Ctx<'_>, s: &mut Screen, post_id: i64, ptype: &str, thumb_id: i64) {
    s.styles.push(asset("wp-includes/css/editor.min.css"));
    s.styles.push(asset("wp-includes/css/media-views.min.css"));
    s.styles.push(asset("wp-includes/js/thickbox/thickbox.css"));
    s.styles.push(asset("wp-includes/css/jquery-ui-dialog.min.css"));
    s.scripts.extend(scripts_url(&[
        "wp-includes/js/plupload/moxie.min.js",
        "wp-includes/js/plupload/plupload.min.js",
        "wp-includes/js/quicktags.min.js",
        "wp-includes/js/jquery/jquery.query.js",
        "wp-includes/js/jquery/suggest.min.js",
        "wp-includes/js/jquery/ui/menu.min.js",
        "wp-includes/js/jquery/ui/autocomplete.min.js",
        "wp-admin/js/tags-suggest.min.js",
        "wp-admin/js/tags-box.min.js",
        "wp-admin/js/word-count.min.js",
        "wp-includes/js/wp-sanitize.min.js",
        "wp-includes/js/clipboard.min.js",
        "wp-admin/js/post.min.js",
        "wp-includes/js/thickbox/thickbox.js",
        "wp-includes/js/shortcode.min.js",
        "wp-includes/js/backbone.min.js",
        "wp-includes/js/wp-backbone.min.js",
        "wp-includes/js/media-models.min.js",
        "wp-includes/js/plupload/wp-plupload.min.js",
        "wp-includes/js/api-request.min.js",
        "wp-includes/js/media-views.min.js",
        "wp-includes/js/media-editor.min.js",
        "wp-includes/js/media-audiovideo.min.js",
        "wp-includes/js/mce-view.min.js",
        "wp-admin/js/editor.min.js",
        "wp-includes/js/wplink.min.js",
        "wp-admin/js/media-upload.min.js",
        "wp-includes/js/tinymce/tinymce.min.js",
        "wp-includes/js/tinymce/plugins/compat3x/plugin.min.js",
    ]));
    s.scripts.push(asset("wprust/tinymce-i18n.js"));
    let media = media_settings_js(c, post_id, thumb_id);
    let mce = json!({
        "content": {
            "theme": "modern", "skin": "lightgray", "language": "en",
            "formats": {"alignleft": [{"selector": "p,h1,h2,h3,h4,h5,h6,td,th,div,ul,ol,li", "styles": {"textAlign": "left"}}, {"selector": "img,table,dl.wp-caption", "classes": "alignleft"}],
                        "aligncenter": [{"selector": "p,h1,h2,h3,h4,h5,h6,td,th,div,ul,ol,li", "styles": {"textAlign": "center"}}, {"selector": "img,table,dl.wp-caption", "classes": "aligncenter"}],
                        "alignright": [{"selector": "p,h1,h2,h3,h4,h5,h6,td,th,div,ul,ol,li", "styles": {"textAlign": "right"}}, {"selector": "img,table,dl.wp-caption", "classes": "alignright"}],
                        "strikethrough": {"inline": "del"}},
            "relative_urls": false, "remove_script_host": false, "convert_urls": false, "browser_spellcheck": true, "fix_list_elements": true,
            "entities": "38,amp,60,lt,62,gt", "entity_encoding": "raw", "keep_styles": false, "cache_suffix": "wp-mce-49110-20250317", "resize": false, "menubar": false, "branding": false,
            "preview_styles": "font-family font-size font-weight font-style text-decoration text-transform", "end_container_on_empty_block": true, "wpeditimage_html5_captions": true,
            "wp_lang_attr": c.locale.replace('_', "-"),
            "content_css": format!("{},{}", asset("wp-includes/css/dashicons.min.css"), asset("wp-includes/js/tinymce/skins/wordpress/wp-content.css")),
            "plugins": "charmap,colorpicker,hr,lists,media,paste,tabfocus,textcolor,fullscreen,wordpress,wpautoresize,wpeditimage,wpemoji,wpgallery,wplink,wpdialogs,wptextpattern,wpview",
            "selector": "#content", "wpautop": true, "indent": false,
            "toolbar1": "formatselect,bold,italic,bullist,numlist,blockquote,alignleft,aligncenter,alignright,link,wp_more,spellchecker,wp_adv,dfw",
            "toolbar2": "strikethrough,hr,forecolor,pastetext,removeformat,charmap,outdent,indent,undo,redo,wp_help", "toolbar3": "", "toolbar4": "",
            "tabfocus_elements": ":prev,:next", "body_class": format!("content post-type-{ptype} locale-{}", c.locale.to_lowercase().replace('_', "-")),
            "wp_autoresize_on": true, "add_unload_trigger": false,
        }
    });
    s.pre_js = format!(
        "var userSettings = {{\"url\":\"/\",\"uid\":\"{uid}\",\"time\":\"{time}\",\"secure\":\"\"}};\n\
         var _wpColorScheme = {{\"icons\":{{\"base\":\"#f3f1f1\",\"focus\":\"#fff\",\"current\":\"#fff\"}}}};\n\
         {media}\n\
         var tagsSuggestL10n = {{\"tagDelimiter\":\",\",\"removeTerm\":\"Remove term:\",\"termSelected\":\"Term selected.\",\"termAdded\":\"Term added.\",\"termRemoved\":\"Term removed.\"}};\n\
         window.wp = window.wp || {{}};\n\
         tinyMCEPreInit = {{ baseURL: \"/bs-assets/wp-includes/js/tinymce\", suffix: \".min\", dragDropUpload: true, mceInit: {mce}, qtInit: {{'content':{{id:\"content\",buttons:\"strong,em,link,block,del,ins,img,ul,ol,li,code,more,close,dfw\"}}}}, ref: {{plugins:\"charmap,colorpicker,hr,lists,media,paste,tabfocus,textcolor,fullscreen,wordpress,wpautoresize,wpeditimage,wpemoji,wpgallery,wplink,wpdialogs,wptextpattern,wpview\",theme:\"modern\",language:\"en\"}}, load_ext: function(url,lang){{var sl=tinymce.ScriptLoader;sl.markDone(url+'/langs/'+lang+'.js');sl.markDone(url+'/langs/'+lang+'_dlg.js');}} }};\n\
         window.jQuery && (jQuery.uiBackCompat = true);",
        uid = c.user.id,
        time = chrono::Utc::now().timestamp(),
        media = media,
        mce = mce,
    );
    s.inline_js = TINYMCE_BOOT.to_string();
    let templates = media_templates(c);
    let dialog = super::Assets::get("wprust/wplink-dialog.html")
        .map(|f| String::from_utf8_lossy(&f.data).into_owned())
        .unwrap_or_default()
        .replace("__ADMIN__", &c.base)
        .replace("__LINK_NONCE__", &c.nonce("internal-linking"));
    s.footer_html = format!("{dialog}\n{templates}");
}

/// The script WordPress prints to start TinyMCE and Quicktags.
const TINYMCE_BOOT: &str = r#"( function() {
	var initialized = [];
	var initialize  = function() {
		var init, id, inPostbox, $wrap;
		var readyState = document.readyState;
		if ( readyState !== 'complete' && readyState !== 'interactive' ) { return; }
		for ( id in tinyMCEPreInit.mceInit ) {
			if ( initialized.indexOf( id ) > -1 ) { continue; }
			init = tinyMCEPreInit.mceInit[id];
			$wrap = tinymce.$( '#wp-' + id + '-wrap' );
			inPostbox = $wrap.parents( '.postbox' ).length > 0;
			if ( ! init.wp_skip_init && ( $wrap.hasClass( 'tmce-active' ) || ! tinyMCEPreInit.qtInit.hasOwnProperty( id ) ) && ( readyState === 'complete' || ( ! inPostbox && readyState === 'interactive' ) ) ) {
				tinymce.init( init );
				initialized.push( id );
				if ( ! window.wpActiveEditor ) { window.wpActiveEditor = id; }
			}
		}
	};
	if ( typeof tinymce !== 'undefined' ) {
		if ( document.readyState === 'complete' ) { initialize(); } else { document.addEventListener( 'readystatechange', initialize ); }
	}
	if ( typeof quicktags !== 'undefined' ) {
		for ( var id in tinyMCEPreInit.qtInit ) {
			quicktags( tinyMCEPreInit.qtInit[id] );
			if ( ! window.wpActiveEditor ) { window.wpActiveEditor = id; }
		}
	}
}());
jQuery( function( $ ) {
	// SEO snippet preview and counters.
	function upd() {
		var t = $('#bs_seo_title').val() || $('#title').val() || '', d = $('#bs_seo_description').val() || '';
		$('.bs-seo .snippet .t').text(t + ' – ' + ($('.bs-seo').data('site') || ''));
		$('.bs-seo .snippet .d').text(d);
		$('#bs_seo_title_count').text(t.length + ' / 60');
		$('#bs_seo_description_count').text(d.length + ' / 155');
	}
	$('#bs_seo_title, #bs_seo_description, #title').on('input', upd); upd();
});"#;

/// Saves the editor form (action=editpost).
async fn save(c: &Ctx<'_>) -> R {
    let app = c.app;
    let id: i64 = c.f("post_ID").parse().unwrap_or(0);
    if c.f("action") == "editattachment" {
        return super::media::save(c, id).await;
    }
    let existing = content::get(app, id).await?.ok_or_else(|| anyhow!("post does not exist"))?;
    let ptype = existing.ptype.clone();
    let (edit_cap, publish_cap, _) = caps_for(&ptype);
    require(c, edit_cap)?;
    if existing.author_id != c.user.id && !c.can(if ptype == "page" { "edit_others_pages" } else { "edit_others_posts" }) {
        bail!("forbidden: edit_others");
    }
    let publishing = c.form.contains_key("publish");
    let mut status = c.f("post_status");
    if status.is_empty() || status == "auto-draft" {
        status = "draft".into();
    }
    if publishing {
        status = if c.can(publish_cap) { "publish".into() } else { "pending".into() };
    }
    let visibility = c.f("visibility");
    let mut password = None;
    match visibility.as_str() {
        "private" if status == "publish" => status = "private".into(),
        "password" => password = Some(c.f("post_password")),
        _ => password = Some(String::new()),
    }
    if (status == "publish" || status == "private") && !c.can(publish_cap) {
        status = "pending".into();
    }
    let date = if !c.f("aa").is_empty() && (c.f("aa") != c.f("hidden_aa") || c.f("mm") != c.f("hidden_mm") || c.f("jj") != c.f("hidden_jj") || c.f("hh") != c.f("hidden_hh") || c.f("mn") != c.f("hidden_mn")) {
        Some(format!("{}-{}-{} {}:{}:{}", c.f("aa"), c.f("mm"), c.f("jj"), c.f("hh"), c.f("mn"), c.f("ss")))
    } else if existing.status == "auto-draft" || (publishing && existing.status != "publish") {
        Some(crate::util::now())
    } else {
        None
    };
    let mut meta = Map::new();
    if c.form.contains_key("_thumbnail_id") {
        let t: i64 = c.f("_thumbnail_id").parse().unwrap_or(-1);
        meta.insert("thumbnail_id".into(), if t > 0 { json!(t) } else { Json::Null });
    }
    for key in ["seo_title", "seo_description", "seo_canonical"] {
        if c.form.contains_key(&format!("bs_{key}")) {
            let v = c.f(&format!("bs_{key}"));
            meta.insert(key.into(), if v.trim().is_empty() { Json::Null } else { json!(v.trim()) });
        }
    }
    if c.form.contains_key("bs_seo_present") {
        meta.insert("seo_noindex".into(), json!(c.form.contains_key("bs_seo_noindex")));
    }
    // Typed fields: bs_meta[key] (+ bs_meta_currency[key] for money).
    for d in app.reg.meta_fields_for(&ptype) {
        let k = format!("bs_meta[{}]", d.key);
        if d.ty == wprust_types::meta::ValueType::Bool {
            if c.form.contains_key(&format!("bs_meta_present[{}]", d.key)) {
                meta.insert(d.key.clone(), json!(c.form.contains_key(&k)));
            }
            continue;
        }
        let Some(v) = c.form.get(&k) else { continue };
        let v = v.trim();
        let value = if v.is_empty() {
            Json::Null
        } else if d.ty == wprust_types::meta::ValueType::Money {
            json!({"amount": v, "currency": c.form.get(&format!("bs_meta_currency[{}]", d.key)).cloned().unwrap_or_else(|| app.cfg().currencies.base.clone())})
        } else if d.ty == wprust_types::meta::ValueType::Json {
            serde_json::from_str(v).map_err(|e| anyhow!("{}: invalid JSON: {e}", d.key))?
        } else {
            json!(v)
        };
        meta.insert(d.key.clone(), value);
    }
    let mut terms = Map::new();
    if let Some(cats) = c.form_multi.get("post_category") {
        let ids: Vec<Json> = cats.iter().filter_map(|v| v.parse::<i64>().ok()).filter(|v| *v > 0).map(Json::from).collect();
        terms.insert("category".into(), Json::Array(ids));
    }
    for tx in app.reg.types.get(&ptype).map(|t| t.taxonomies.clone()).unwrap_or_default() {
        if tx == "category" {
            continue;
        }
        if let Some(v) = c.form.get(&format!("tax_input[{tx}]")) {
            terms.insert(tx.clone(), json!(v));
        } else if let Some(list) = c.form_multi.get(&format!("tax_input[{tx}]")) {
            terms.insert(tx.clone(), Json::Array(list.iter().filter(|v| *v != "0").map(|v| json!(v)).collect()));
        }
    }
    let input = PostInput {
        id: Some(id),
        ptype: Some(ptype.clone()),
        status: Some(status.clone()),
        title: Some(c.f("post_title")),
        content: c.form.get("content").cloned(),
        excerpt: c.form.get("excerpt").cloned(),
        slug: c.form.get("post_name").cloned().filter(|s| !s.is_empty()),
        parent_id: c.form.get("parent_id").and_then(|v| v.parse().ok()),
        menu_order: c.form.get("menu_order").and_then(|v| v.parse().ok()),
        date,
        password,
        meta,
        terms,
        ..Default::default()
    };
    let mut input = input;
    if let Some(a) = c.form.get("post_author_override").and_then(|v| v.parse::<i64>().ok()) {
        if a > 0 && c.can("edit_others_posts") && crate::users::get(app, a).await?.is_some() {
            input.author_id = Some(a);
        }
    }
    content::save(app, input, Some(&c.user)).await?;
    let saved = content::get(app, id).await?.ok_or_else(|| anyhow!("saved post vanished"))?;
    let pdb = content::db_for(app, &saved.ptype);
    if c.form.contains_key("advanced_view") && app.reg.types.get(&saved.ptype).map(|t| t.supports("comments")).unwrap_or(false) {
        let v = if c.f("comment_status") == "open" { "open" } else { "closed" };
        crate::meta::set(app, &pdb, &crate::meta::Obj::post(&saved.ptype, id), "comment_status", &json!(v), None).await?;
    }
    // Custom fields edited in the box: meta[<row id>][key|value].
    for (k, key) in c.form.iter().filter(|(k, _)| k.starts_with("meta[") && k.ends_with("][key]")) {
        let mid: i64 = k.trim_start_matches("meta[").trim_end_matches("][key]").parse().unwrap_or(0);
        let value = c.f(&format!("meta[{mid}][value]"));
        super::comments::update_custom_field(app, &pdb, id, mid, key, &value).await?;
    }
    let message = match saved.status.as_str() {
        "publish" if existing.status != "publish" => 6,
        "future" => 9,
        "pending" => 8,
        "draft" => 10,
        _ => 1,
    };
    Ok(Out::Redirect(format!("post?post={id}&action=edit&message={message}")))
}

