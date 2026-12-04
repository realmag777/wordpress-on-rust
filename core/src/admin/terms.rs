//! Categories, tags and every taxonomy: edit-tags.php (add form + list) and
//! term.php (edit form).

use super::screens::{require, Ctx, Out, Screen, R};
use crate::content::{self, TermListArgs};
use crate::util::html_escape as e;
use anyhow::anyhow;
use serde_json::{json, Map, Value as Json};

fn tax_of(c: &Ctx<'_>) -> String {
    c.q("taxonomy").or_else(|| c.form.get("taxonomy").cloned()).filter(|t| !t.is_empty()).unwrap_or_else(|| "category".into())
}

fn back(tax: &str, ptype: &Option<String>) -> String {
    match ptype {
        Some(p) if p != "post" => format!("edit-tags?taxonomy={tax}&post_type={p}"),
        _ => format!("edit-tags?taxonomy={tax}"),
    }
}

pub async fn list(c: &Ctx<'_>) -> R {
    require(c, "manage_categories")?;
    let app = c.app;
    let tax = tax_of(c);
    let t = app.reg.taxonomies.get(&tax).cloned().ok_or_else(|| anyhow!("Invalid taxonomy."))?;
    let ptype = c.q("post_type").filter(|p| !p.is_empty());
    let mut notices = Vec::new();
    if c.post() {
        match c.bulk_action().unwrap_or_default().as_str() {
            "add-tag" => {
                let parent: i64 = c.f("parent").parse().unwrap_or(0).max(0);
                match content::term_save(app, None, &tax, &c.f("tag-name"), &c.f("slug"), parent, &c.f("description")).await {
                    Ok(id) => {
                        save_term_seo(c, id).await?;
                        return Ok(Out::Redirect(format!("{}&message=1", back(&tax, &ptype))));
                    }
                    Err(err) => notices.push(("error".to_string(), e(&err.to_string()))),
                }
            }
            "delete" | "bulk-delete" => {
                let ids: Vec<i64> = c.form_multi.get("delete_tags").cloned().unwrap_or_default().iter().filter_map(|v| v.parse().ok()).collect();
                for id in ids {
                    content::term_delete(app, id).await?;
                }
                return Ok(Out::Redirect(format!("{}&message=6", back(&tax, &ptype))));
            }
            _ => {}
        }
    }
    if c.q("action").as_deref() == Some("delete") {
        let id: i64 = c.q("tag_ID").and_then(|v| v.parse().ok()).unwrap_or(0);
        if !c.check_nonce(&format!("delete-tag_{id}")) {
            anyhow::bail!("forbidden: nonce");
        }
        content::term_delete(app, id).await?;
        return Ok(Out::Redirect(format!("{}&message=2", back(&tax, &ptype))));
    }
    let search = c.q("s").filter(|s| !s.is_empty());
    let orderby = c.q("orderby").filter(|o| ["name", "description", "slug", "count"].contains(&o.as_str()));
    let desc = c.q("order").as_deref() == Some("desc");
    let all = content::terms_list(app, &tax, &TermListArgs { search: search.clone(), orderby: orderby.clone(), desc, ..Default::default() }).await?;
    let rows = term_rows(c, &tax, &ptype, &all, t.hierarchical && search.is_none() && orderby.is_none());
    let parents: Vec<Json> = if t.hierarchical { content::tree(&all).iter().map(|(x, d)| json!({"id": x.id, "name": format!("{}{}", "&nbsp;&nbsp;&nbsp;".repeat(*d), e(&x.name))})).collect() } else { vec![] };
    let pq = ptype.as_ref().map(|p| format!("&post_type={p}")).unwrap_or_default();
    let sort = |key: &str| {
        let cur = orderby.as_deref() == Some(key);
        let next = if cur && !desc { "desc" } else { "asc" };
        json!({"href": format!("edit-tags?taxonomy={tax}{pq}&orderby={key}&order={next}"), "class": if cur { format!("sorted {}", if desc { "desc" } else { "asc" }) } else { "sortable desc".to_string() }})
    };
    let sort = json!({"name": sort("name"), "description": sort("description"), "slug": sort("slug"), "count": sort("count")});
    if let Some(m) = c.q("message") {
        let text = match m.as_str() {
            "1" => format!("{} {}", t.singular, c.t("added.")),
            "2" => format!("{} {}", t.singular, c.t("deleted.")),
            "3" => format!("{} {}", t.singular, c.t("updated.")),
            _ => format!("{} {}", t.label, c.t("deleted.")),
        };
        notices.push(("success".into(), e(&text)));
    }
    let top = match &ptype {
        Some(p) if p != "post" => format!("edit?post_type={p}"),
        _ => "edit".into(),
    };
    let mut s = Screen::new(
        &c.t(&t.label),
        "edit-tags.html",
        json!({
            "tax": tax, "label": c.t(&t.label), "singular": c.t(&t.singular), "hierarchical": t.hierarchical, "rows": rows, "parents": parents,
            "search": search, "ptype": ptype, "total": all.len(), "sort": sort, "inline_nonce": c.nonce("taxinlineeditnonce"),
            "is_category": tax == "category",
        }),
    )
    .current(&top, &back(&tax, &ptype))
    .class(&format!("edit-tags-php taxonomy-{tax}"))
    .pagenow("edit-tags")
    .columns(vec![("description", c.t("Description")), ("slug", c.t("Slug")), ("posts", c.t("Count"))]);
    s.notices = notices;
    s.scripts.push(super::screens::asset("wp-admin/js/inline-edit-tax.min.js"));
    Ok(Out::Page(s))
}

/// Rows of the terms table (also the answer of Quick Edit).
fn term_rows(c: &Ctx<'_>, tax: &str, ptype: &Option<String>, all: &[content::Term], as_tree: bool) -> Vec<Json> {
    let app = c.app;
    let list: Vec<(content::Term, usize)> = if as_tree { content::tree(all) } else { all.iter().map(|x| (x.clone(), 0)).collect() };
    let pt = ptype.clone().unwrap_or_else(|| "post".into());
    let list_base = if pt == "post" { "edit?".to_string() } else { format!("edit?post_type={pt}&") };
    let key = if tax == "category" { "category_name" } else if tax == "post_tag" { "tag" } else { tax };
    list.iter()
        .map(|(term, depth)| {
            json!({
                "id": term.id, "name": term.name, "slug": term.slug, "description": term.description, "count": term.count, "parent": term.parent_id, "depth": depth,
                "prefix": "— ".repeat(*depth),
                "edit": c.url(&format!("term?taxonomy={tax}&tag_ID={}", term.id)),
                "delete": c.url(&format!("edit-tags?action=delete&taxonomy={tax}&tag_ID={}&_wpnonce={}", term.id, c.nonce(&format!("delete-tag_{}", term.id)))),
                "view": content::term_url(app, term, None),
                "posts": format!("{list_base}{key}={}", term.slug),
                "is_default": tax == "category" && term.slug == "uncategorized",
            })
        })
        .collect()
}

/// admin-ajax inline-save-tax: Quick Edit of a term (name, slug); answers with the new row.
pub async fn inline_save(c: &Ctx<'_>) -> R {
    let app = c.app;
    let tax = c.f("taxonomy");
    let id: i64 = c.f("tax_ID").parse().unwrap_or(0);
    let raw = |s: &str| -> R {
        let mut r = axum::response::IntoResponse::into_response(s.to_string());
        r.headers_mut().insert(http::header::CONTENT_TYPE, http::HeaderValue::from_static("text/html; charset=UTF-8"));
        Ok(Out::Raw(r))
    };
    let n = c.f("_inline_edit");
    if !c.can("manage_categories") || !crate::users::verify_nonce(app, &n, "taxinlineeditnonce", c.user.id, c.req.session.as_deref().unwrap_or("")) {
        return raw("-1");
    }
    let Some(term) = content::term_get(app, id).await? else { return raw(&c.t("Item not updated.")) };
    if term.taxonomy != tax {
        return raw(&c.t("Item not updated."));
    }
    if let Err(err) = content::term_save(app, Some(id), &tax, c.f("name").trim(), c.f("slug").trim(), term.parent_id, &term.description).await {
        return raw(&e(&err.to_string()));
    }
    let Some(saved) = content::term_get(app, id).await? else { return raw(&c.t("Item not updated.")) };
    let ptype = Some(c.f("post_type")).filter(|p| !p.is_empty());
    let rows = term_rows(c, &tax, &ptype, &[saved], false);
    let html = super::screens::render_fragment(app, &c.locale, "term-row.html", &json!({"r": rows.first()}))?;
    raw(&html)
}

async fn save_term_seo(c: &Ctx<'_>, id: i64) -> anyhow::Result<()> {
    let db = c.app.db().clone();
    let obj = crate::meta::Obj::term(id);
    for k in ["seo_title", "seo_description"] {
        if let Some(v) = c.form.get(&format!("bs_{k}")) {
            crate::meta::set(c.app, &db, &obj, k, &if v.trim().is_empty() { Json::Null } else { json!(v.trim()) }, None).await?;
        }
    }
    if c.form.contains_key("bs_seo_present") {
        crate::meta::set(c.app, &db, &obj, "seo_noindex", &json!(c.form.contains_key("bs_seo_noindex")), None).await?;
    }
    Ok(())
}

pub async fn edit(c: &Ctx<'_>) -> R {
    require(c, "manage_categories")?;
    let app = c.app;
    let tax = tax_of(c);
    let t = app.reg.taxonomies.get(&tax).cloned().ok_or_else(|| anyhow!("Invalid taxonomy."))?;
    let id: i64 = c.q("tag_ID").or_else(|| c.form.get("tag_ID").cloned()).and_then(|v| v.parse().ok()).unwrap_or(0);
    let term = content::term_get(app, id).await?.ok_or_else(|| anyhow!("You attempted to edit an item that does not exist. Perhaps it was deleted?"))?;
    if c.post() {
        let parent: i64 = c.f("parent").parse().unwrap_or(0).max(0);
        content::term_save(app, Some(id), &tax, &c.f("name"), &c.f("slug"), parent, &c.f("description")).await?;
        save_term_seo(c, id).await?;
        return Ok(Out::Redirect(format!("term?taxonomy={tax}&tag_ID={id}&message=3")));
    }
    let all = content::terms_list(app, &tax, &Default::default()).await?;
    let parents: Vec<Json> = content::tree(&all).iter().filter(|(x, _)| x.id != id).map(|(x, d)| json!({"id": x.id, "name": format!("{}{}", "&nbsp;&nbsp;&nbsp;".repeat(*d), e(&x.name))})).collect();
    let meta: Map<String, Json> = crate::meta::load_many(app, app.db(), "term", &[(id, "term".to_string())].into_iter().collect(), None).await?.remove(&id).unwrap_or_default();
    let mut s = Screen::new(
        &format!("{} {}", c.t("Edit"), t.singular),
        "term.html",
        json!({"tax": tax, "singular": c.t(&t.singular), "hierarchical": t.hierarchical, "term": {"id": term.id, "name": term.name, "slug": term.slug, "description": term.description, "parent_id": term.parent_id},
               "parents": parents, "view": content::term_url(app, &term, None), "back": back(&tax, &None),
               "seo": {"title": meta.get("seo_title").and_then(|v| v.as_str()).unwrap_or(""), "description": meta.get("seo_description").and_then(|v| v.as_str()).unwrap_or(""), "noindex": meta.get("seo_noindex").and_then(|v| v.as_bool()).unwrap_or(false)},
               "delete": c.url(&format!("edit-tags?action=delete&taxonomy={tax}&tag_ID={id}&_wpnonce={}", c.nonce(&format!("delete-tag_{id}"))))}),
    )
    .current("edit", &back(&tax, &None))
    .class(&format!("term-php taxonomy-{tax}"))
    .pagenow("term");
    if c.q("message").is_some() {
        s.notices.push(("success".into(), format!("{} <a href=\"{}\">&larr; {} {}</a>", e(&format!("{} {}", t.singular, c.t("updated."))), e(&back(&tax, &None)), e(&c.t("Go to")), e(&t.label))));
    }
    Ok(Out::Page(s))
}
