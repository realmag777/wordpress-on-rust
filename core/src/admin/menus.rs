//! Appearance > Menus (nav-menus.php) on WordPress' nav-menu.js: menus with nested items (drag and
//! drop), the "Add menu items" boxes (content types, taxonomies, custom links), menu locations.

use super::screens::{asset, require, scripts_url, Ctx, Out, Screen, R};
use crate::menus;
use crate::util::html_escape as e;
use wprust_types::query::{OneOrMany, QuerySpec};
use serde_json::{json, Value as Json};
use std::collections::HashMap;

/// Display data of one item for the edit list (nav-menu-items.html).
async fn item_view(c: &Ctx<'_>, it: &Json, depth: usize, position: usize, pending: bool) -> Json {
    let app = c.app;
    let ty = it["type"].as_str().unwrap_or("custom");
    let object = it["object"].as_str().unwrap_or("custom");
    let (title, url, ok) = menus::resolve(app, it, None).await;
    let type_label = match ty {
        "post_type" => app.reg.types.get(object).map(|t| c.t(&t.singular)).unwrap_or_else(|| object.to_string()),
        "taxonomy" => app.reg.taxonomies.get(object).map(|t| c.t(&t.singular)).unwrap_or_else(|| object.to_string()),
        _ => c.t("Custom Link"),
    };
    let original = if ty == "custom" { Json::Null } else { menus::resolve(app, &json!({"type": ty, "object_id": it["object_id"]}), None).await.0.into() };
    json!({
        "id": it["id"], "depth": depth, "position": position, "type": ty, "object": object,
        "object_id": if ty == "custom" { it["id"].clone() } else { it["object_id"].clone() },
        "parent": it["parent"].as_i64().unwrap_or(0), "title": if title.is_empty() { c.t("(no label)") } else { title.clone() }, "label": it["title"].as_str().filter(|t| !t.is_empty()).map(String::from).unwrap_or(title),
        "url": url, "target": it["target"], "attr_title": it["attr_title"], "classes": it["classes"], "xfn": it["xfn"], "description": it["description"],
        "type_label": if ok { type_label } else { format!("{type_label} ({})", c.t("Invalid")) }, "invalid": !ok, "original": original, "pending": pending,
        "item_class": if ty == "custom" { "custom".to_string() } else { object.to_string() },
    })
}

/// The items of a menu flattened in tree order with their depth (what nav-menu.js edits).
async fn flat_views(c: &Ctx<'_>, items: &[Json]) -> Vec<Json> {
    fn walk(items: &[Json], parent: i64, depth: usize, out: &mut Vec<(Json, usize)>) {
        for it in items.iter().filter(|i| i["parent"].as_i64().unwrap_or(0) == parent) {
            out.push((it.clone(), depth));
            if depth < 10 {
                walk(items, it["id"].as_i64().unwrap_or(0), depth + 1, out);
            }
        }
    }
    let ids: Vec<i64> = items.iter().filter_map(|i| i["id"].as_i64()).collect();
    let fixed: Vec<Json> = items.iter().cloned().map(|mut i| {
        if !ids.contains(&i["parent"].as_i64().unwrap_or(0)) {
            i["parent"] = json!(0);
        }
        i
    }).collect();
    let mut order = Vec::new();
    walk(&fixed, 0, 0, &mut order);
    let mut out = Vec::new();
    for (n, (it, depth)) in order.iter().enumerate() {
        out.push(item_view(c, it, *depth, n + 1, false).await);
    }
    out
}

/// One "Add menu items" box: a content type or a taxonomy.
async fn metaboxes(c: &Ctx<'_>) -> anyhow::Result<Vec<Json>> {
    let app = c.app;
    let mut next = 0i64;
    let mut neg = || {
        next -= 1;
        next
    };
    let mut boxes = Vec::new();
    let mut types: Vec<&crate::registry::ContentType> = app.reg.types.values().filter(|t| t.public && t.id != "attachment").collect();
    types.sort_by_key(|t| match t.id.as_str() {
        "page" => 0,
        "post" => 1,
        _ => 2,
    });
    for t in types {
        let q = |order: &str, limit: u32| QuerySpec { types: Some(OneOrMany::One(t.id.clone())), order: Some(order.into()), limit: Some(limit), ..Default::default() };
        let recent = crate::query::run(app, &q("date_desc", 5)).await?.items;
        let all = crate::query::run(app, &q(if t.id == "page" { "menu_order_asc" } else { "title_asc" }, 100)).await?.items;
        let row = |p: &Json, n: i64| json!({"n": n, "kind": "post_type", "object": t.id, "id": p["id"], "title": p["title_raw"].as_str().filter(|s| !s.is_empty()).unwrap_or("(no title)"), "url": p["url"]});
        let recent: Vec<Json> = recent.iter().map(|p| row(p, neg())).collect();
        let mut all: Vec<Json> = all.iter().map(|p| row(p, neg())).collect();
        if t.id == "page" {
            all.insert(0, json!({"n": neg(), "id": -1, "title": c.t("Home"), "url": format!("{}/", app.site_url()), "home": true}));
        }
        boxes.push(json!({"kind": "posttype", "id": t.id, "label": c.t(&t.label), "recent": recent, "all": all, "open": t.id == "page"}));
    }
    for (id, tx) in &app.reg.taxonomies {
        let terms = crate::content::terms_list(app, id, &crate::content::TermListArgs { orderby: Some("name".into()), ..Default::default() }).await?;
        let all: Vec<Json> = terms.iter().take(100).map(|t| json!({"n": neg(), "kind": "taxonomy", "object": id, "id": t.id, "title": t.name, "url": crate::content::term_url(app, t, None)})).collect();
        boxes.push(json!({"kind": "taxonomy", "id": id, "label": c.t(&tx.label), "all": all, "hidden": id == "post_tag" || id == "post_format"}));
    }
    Ok(boxes)
}

/// Posted fields: nav-menu.js sends the whole form as JSON in nav-menu-data (max_input_vars, #14134).
fn posted(c: &Ctx<'_>) -> HashMap<String, String> {
    match serde_json::from_str::<Vec<Json>>(&c.f("nav-menu-data")) {
        Ok(pairs) if !pairs.is_empty() => pairs.iter().filter_map(|p| Some((p["name"].as_str()?.to_string(), p["value"].as_str().unwrap_or("").to_string()))).collect(),
        _ => c.form.clone(),
    }
}

pub async fn screen(c: &Ctx<'_>) -> R {
    require(c, "edit_theme_options")?;
    let app = c.app;
    let locations: Vec<(String, String)> = app.themes.first().map(|t| t.menus.clone().into_iter().collect()).unwrap_or_default();
    // A POST names its action in the form (the form URL keeps ?action=edit, as in WordPress).
    let action = if c.post() { c.form.get("action").cloned().or_else(|| c.q("action")) } else { c.q("action") }.unwrap_or_default();

    // Delete a menu.
    if action == "delete" {
        let id: i64 = c.q("menu").and_then(|v| v.parse().ok()).unwrap_or(0);
        if c.check_nonce(&format!("delete-nav_menu-{id}")) {
            let rest: Vec<Json> = menus::all(app).into_iter().filter(|m| m["id"].as_i64() != Some(id)).collect();
            menus::save_all(app, &rest).await?;
            let assign = menus::assignments(app).into_iter().filter(|(_, v)| v.as_i64() != Some(id)).collect();
            menus::save_assignments(app, assign).await?;
            return Ok(Out::Redirect("nav-menus?deleted=1".into()));
        }
    }
    // Manage Locations.
    if c.post() && action == "locations" {
        let mut assign = serde_json::Map::new();
        for (loc, _) in &locations {
            if let Some(id) = c.form.get(&format!("menu-locations[{loc}]")).and_then(|v| v.parse::<i64>().ok()).filter(|v| *v > 0) {
                assign.insert(loc.clone(), json!(id));
            }
        }
        menus::save_assignments(app, assign).await?;
        return Ok(Out::Redirect("nav-menus?action=locations&locations-updated=1".into()));
    }
    // Save (or create) a menu.
    if c.post() && action == "update" {
        let f = posted(c);
        let g = |k: &str| f.get(k).cloned().unwrap_or_default();
        let mut id: i64 = g("menu").parse().unwrap_or(0);
        let name = g("menu-name").trim().to_string();
        if name.is_empty() {
            return Ok(Out::Redirect(format!("nav-menus?action=edit&menu={id}&error=name")));
        }
        let mut all = menus::all(app);
        if all.iter().any(|m| m["name"].as_str() == Some(name.as_str()) && m["id"].as_i64() != Some(id)) {
            return Ok(Out::Redirect(format!("nav-menus?action=edit&menu={id}&error=exists")));
        }
        // Items: menu-item-db-id[ID] … in the order of menu-item-position[ID].
        let mut items: Vec<(i64, Json)> = Vec::new();
        for key in f.keys().filter(|k| k.starts_with("menu-item-db-id[")) {
            let Some(iid) = key.trim_start_matches("menu-item-db-id[").trim_end_matches(']').parse::<i64>().ok().filter(|v| *v > 0) else { continue };
            let v = |field: &str| f.get(&format!("{field}[{iid}]")).cloned().unwrap_or_default();
            let ty = match v("menu-item-type").as_str() {
                "post_type" => "post_type",
                "taxonomy" => "taxonomy",
                _ => "custom",
            };
            let url = v("menu-item-url").trim().to_string();
            items.push((
                v("menu-item-position").parse().unwrap_or(0),
                json!({
                    "id": iid, "type": ty, "object": if ty == "custom" { "custom".to_string() } else { v("menu-item-object") },
                    "object_id": if ty == "custom" { 0 } else { v("menu-item-object-id").parse::<i64>().unwrap_or(0) },
                    "parent": v("menu-item-parent-id").parse::<i64>().unwrap_or(0), "title": v("menu-item-title").trim(),
                    "url": if ty == "custom" { crate::security::safe_url(&url) } else { String::new() },
                    "target": if v("menu-item-target") == "_blank" { "_blank" } else { "" }, "attr_title": v("menu-item-attr-title").trim(),
                    "classes": v("menu-item-classes").split_whitespace().filter(|c| c.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')).collect::<Vec<_>>().join(" "),
                    "xfn": v("menu-item-xfn").trim(), "description": v("menu-item-description").trim(),
                }),
            ));
        }
        items.sort_by_key(|(p, _)| *p);
        let ids: Vec<i64> = items.iter().filter_map(|(_, i)| i["id"].as_i64()).collect();
        let items: Vec<Json> = items.into_iter().map(|(_, mut i)| {
            if !ids.contains(&i["parent"].as_i64().unwrap_or(0)) {
                i["parent"] = json!(0);
            }
            i
        }).collect();
        let auto_add = f.contains_key("auto-add-pages");
        if id > 0 && all.iter().any(|m| m["id"].as_i64() == Some(id)) {
            for m in all.iter_mut().filter(|m| m["id"].as_i64() == Some(id)) {
                *m = json!({"id": id, "name": name, "auto_add": auto_add, "items": items});
            }
        } else {
            id = menus::next_ids(app, 1).await?;
            all.push(json!({"id": id, "name": name, "auto_add": auto_add, "items": items}));
        }
        menus::save_all(app, &all).await?;
        // Locations ticked under Menu Settings.
        let mut assign = menus::assignments(app);
        for (loc, _) in &locations {
            let ticked = f.get(&format!("menu-locations[{loc}]")).is_some();
            if ticked {
                assign.insert(loc.clone(), json!(id));
            } else if assign.get(loc).and_then(|v| v.as_i64()) == Some(id) {
                assign.remove(loc);
            }
        }
        menus::save_assignments(app, assign).await?;
        return Ok(Out::Redirect(format!("nav-menus?action=edit&menu={id}&updated=1")));
    }

    let all = menus::all(app);
    let assign = menus::assignments(app);
    let mut s = if action == "locations" {
        let locs: Vec<Json> = locations.iter().map(|(k, label)| json!({"id": k, "label": label, "menu": assign.get(k).and_then(|v| v.as_i64()).unwrap_or(0)})).collect();
        let mut s = Screen::new(&c.t("Menus"), "nav-menus-locations.html", json!({"locs": locs, "menus": all.iter().map(|m| json!({"id": m["id"], "name": m["name"]})).collect::<Vec<_>>()}));
        if c.q("locations-updated").is_some() {
            s.notices.push(("success".into(), format!("<strong>{}</strong>", e(&c.t("Menu locations updated.")))));
        }
        s
    } else {
        // The menu being edited: ?menu=, else the first one; menu=0 creates a new one.
        let wanted = c.q("menu").and_then(|v| v.parse::<i64>().ok());
        let menu = match wanted {
            Some(0) => None,
            Some(id) => all.iter().find(|m| m["id"].as_i64() == Some(id)).cloned(),
            None => all.first().cloned(),
        };
        let id = menu.as_ref().and_then(|m| m["id"].as_i64()).unwrap_or(0);
        let items = match &menu {
            Some(m) => flat_views(c, &m["items"].as_array().cloned().unwrap_or_default()).await,
            None => Vec::new(),
        };
        let locs: Vec<Json> = locations.iter().map(|(k, label)| {
            let other = assign.get(k).and_then(|v| v.as_i64()).filter(|v| *v != id).and_then(|v| all.iter().find(|m| m["id"].as_i64() == Some(v))).and_then(|m| m["name"].as_str().map(String::from));
            json!({"id": k, "label": label, "checked": id > 0 && assign.get(k).and_then(|v| v.as_i64()) == Some(id), "other": other})
        }).collect();
        let mut s = Screen::new(
            &c.t("Menus"),
            "nav-menus.html",
            json!({
                "menu": menu.as_ref().map(|m| json!({"id": id, "name": m["name"], "auto_add": m["auto_add"]})), "menu_id": id, "items": items,
                "menus": all.iter().map(|m| json!({"id": m["id"], "name": m["name"], "locs": locations.iter().filter(|(k, _)| assign.get(k).and_then(|v| v.as_i64()) == m["id"].as_i64()).map(|(_, l)| l.clone()).collect::<Vec<_>>()})).collect::<Vec<_>>(),
                "boxes": metaboxes(c).await?, "locs": locs, "column_nonce": c.nonce("add-menu_item"), "delete_nonce": c.nonce(&format!("delete-nav_menu-{id}")),
            }),
        );
        if c.q("updated").is_some() {
            s.notices.push(("success".into(), format!("<p><strong>{}</strong></p>", e(&c.t("Menu has been updated.")).replace("%s", ""))));
        }
        if c.q("deleted").is_some() {
            s.notices.push(("success".into(), e(&c.t("The menu has been successfully deleted."))));
        }
        match c.q("error").as_deref() {
            Some("name") => s.notices.push(("error".into(), e(&c.t("Please enter a valid menu name.")))),
            Some("exists") => s.notices.push(("error".into(), e(&c.t("The menu name is already in use.")))),
            _ => {}
        }
        s.pre_js.push_str(&format!("var menus = {};\n", json!({
            "oneThemeLocationNoMenus": "", "moveUp": c.t("Move up one"), "moveDown": c.t("Move down one"), "moveToTop": c.t("Move to the top"),
            "moveUnder": c.t("Move under %s"), "moveOutFrom": c.t("Move out from under %s"), "under": c.t("Under %s"), "outFrom": c.t("Out from under %s"),
            "menuFocus": c.t("Edit %1$s (%2$s, %3$d of %4$d)"), "subMenuFocus": c.t("Edit %1$s (%2$s, sub-item %3$d of %4$d under %5$s)"),
            "subMenuMoreDepthFocus": c.t("Edit %1$s (%2$s, sub-item %3$d of %4$d under %5$s, level %6$d)"), "menuItemDeletion": c.t("item %s"),
            "itemsDeleted": c.t("Deleted menu item: %s."), "itemAdded": c.t("Menu item added"), "itemRemoved": c.t("Menu item removed"),
            "movedUp": c.t("Menu item moved up"), "movedDown": c.t("Menu item moved down"), "movedTop": c.t("Menu item moved to the top"),
            "movedLeft": c.t("Menu item moved out of submenu"), "movedRight": c.t("Menu item is now a sub-item"), "parentUpdated": c.t("Menu parent updated"), "orderUpdated": c.t("Menu order updated"),
        })));
        s.scripts.extend(scripts_url(&["wp-includes/js/jquery/ui/draggable.min.js", "wp-includes/js/jquery/ui/droppable.min.js", "wp-admin/js/accordion.min.js", "wp-admin/js/nav-menu.min.js"]));
        s
    };
    s = s.current("themes", "nav-menus").class("nav-menus-php").pagenow("nav-menus");
    s.styles.push(asset("wp-admin/css/nav-menus.min.css"));
    Ok(Out::Page(s))
}

/// admin-ajax of nav-menu.js: add-menu-item (returns the new list items), menu-quick-search.
pub async fn ajax(c: &Ctx<'_>, action: &str) -> R {
    let app = c.app;
    let html = |s: String| {
        let mut r = axum::response::IntoResponse::into_response((http::StatusCode::OK, s));
        r.headers_mut().insert(http::header::CONTENT_TYPE, http::HeaderValue::from_static("text/html; charset=UTF-8"));
        Ok(Out::Raw(r))
    };
    let session = c.req.session.clone().unwrap_or_default();
    if !c.can("edit_theme_options") || !crate::users::verify_nonce(app, &c.f("menu-settings-column-nonce"), "add-menu_item", c.user.id, &session) {
        return html("-1".into());
    }
    match action {
        "add-menu-item" => {
            // menu-item[-N][menu-item-…] groups, in the order they were checked.
            let mut groups: Vec<i64> = c.form.keys().filter_map(|k| k.strip_prefix("menu-item[")?.split(']').next()?.parse::<i64>().ok()).collect();
            groups.sort();
            groups.dedup();
            groups.reverse(); // -1, -2, … : the order of the boxes
            let first = menus::next_ids(app, groups.len() as i64).await?;
            let mut views = Vec::new();
            for (n, g) in groups.iter().enumerate() {
                let v = |f: &str| c.f(&format!("menu-item[{g}][menu-item-{f}]"));
                let mut ty = v("type");
                let mut url = v("url");
                let object_id: i64 = v("object-id").parse().unwrap_or(0);
                if object_id < 0 && ty != "custom" {
                    // The "Home" entry of the Pages box is a custom link.
                    ty = "custom".into();
                    url = format!("{}/", app.site_url());
                }
                let it = json!({
                    "id": first + n as i64, "type": if ty == "post_type" || ty == "taxonomy" { ty.clone() } else { "custom".into() },
                    "object": if ty == "custom" { "custom".to_string() } else { v("object") }, "object_id": object_id.max(0), "parent": 0,
                    "title": v("title"), "url": if ty == "custom" { crate::security::safe_url(&url) } else { String::new() },
                    "target": "", "attr_title": "", "classes": "", "xfn": "", "description": "",
                });
                views.push(item_view(c, &it, 0, 0, true).await);
            }
            let out = super::screens::render_fragment(app, &c.locale, "nav-menu-items.html", &json!({"items": views}))?;
            html(out)
        }
        "menu-quick-search" => {
            // type = quick-search-posttype-<type> | quick-search-taxonomy-<tax>
            let ty = c.f("type");
            let q = c.f("q");
            let mut rows = Vec::new();
            if let Some(t) = ty.strip_prefix("quick-search-posttype-").filter(|t| app.reg.types.contains_key(*t)) {
                let r = crate::query::run(app, &QuerySpec { types: Some(OneOrMany::One(t.to_string())), search: Some(q), limit: Some(10), ..Default::default() }).await?;
                for (i, p) in r.items.iter().enumerate() {
                    rows.push(json!({"n": -1000 - i as i64, "kind": "post_type", "object": t, "id": p["id"], "title": p["title_raw"], "url": p["url"]}));
                }
            } else if let Some(tax) = ty.strip_prefix("quick-search-taxonomy-").filter(|t| app.reg.taxonomies.contains_key(*t)) {
                let terms = crate::content::terms_list(app, tax, &crate::content::TermListArgs { search: Some(q), ..Default::default() }).await?;
                for (i, t) in terms.iter().take(10).enumerate() {
                    rows.push(json!({"n": -1000 - i as i64, "kind": "taxonomy", "object": tax, "id": t.id, "title": t.name, "url": crate::content::term_url(app, t, None)}));
                }
            }
            if rows.is_empty() {
                return html(format!("<li><p>{}</p></li>", e(&c.t("No results found."))));
            }
            html(super::screens::render_fragment(app, &c.locale, "nav-menu-checklist.html", &json!({"rows": rows}))?)
        }
        _ => html("0".into()),
    }
}
