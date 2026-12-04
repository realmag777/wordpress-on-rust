//! Navigation menus like WordPress: several named menus with nested items (custom links, content,
//! terms), assigned to the menu locations of the theme. Stored in settings (group "menus"):
//! `menus` = [{id, name, auto_add, items: [{id, type, object, object_id, parent, title, url, target,
//! attr_title, classes, xfn, description}]}], `assign` = {location: menu id}, `next_id` for item ids.
//! The older `locations` ({location: [{title, url}]}) still renders when no menu is assigned.

use crate::app::App;
use anyhow::Result;
use serde_json::{json, Value as Json};

pub fn all(app: &App) -> Vec<Json> {
    app.settings.get(&app.reg, "menus", "menus").as_array().cloned().unwrap_or_default()
}

pub fn get(app: &App, id: i64) -> Option<Json> {
    all(app).into_iter().find(|m| m["id"].as_i64() == Some(id))
}

pub fn assignments(app: &App) -> serde_json::Map<String, Json> {
    app.settings.get(&app.reg, "menus", "assign").as_object().cloned().unwrap_or_default()
}

pub async fn save_all(app: &App, menus: &[Json]) -> Result<()> {
    app.settings.set(app.db(), &app.reg, "menus", "menus", &Json::Array(menus.to_vec())).await?;
    crate::cache::invalidate(app, vec!["content".into()]);
    Ok(())
}

pub async fn save_assignments(app: &App, assign: serde_json::Map<String, Json>) -> Result<()> {
    app.settings.set(app.db(), &app.reg, "menus", "assign", &Json::Object(assign)).await?;
    crate::cache::invalidate(app, vec!["content".into()]);
    Ok(())
}

/// Reserves `n` new ids for menus or menu items.
pub async fn next_ids(app: &App, n: i64) -> Result<i64> {
    let first = app.settings.get(&app.reg, "menus", "next_id").as_i64().unwrap_or(1).max(1);
    app.settings.set(app.db(), &app.reg, "menus", "next_id", &json!(first + n)).await?;
    Ok(first)
}

/// Title and URL of an item now: content and terms follow renames and permalink changes.
pub async fn resolve(app: &App, item: &Json, lang: Option<&str>) -> (String, String, bool) {
    let own = item["title"].as_str().unwrap_or("").to_string();
    let id = item["object_id"].as_i64().unwrap_or(0);
    match item["type"].as_str().unwrap_or("custom") {
        "post_type" => match crate::content::get(app, id).await.ok().flatten() {
            Some(p) if p.status == "publish" => {
                let url = crate::content::permalink(app, &p, lang).await.unwrap_or_default();
                (if own.is_empty() { p.title } else { own }, url, true)
            }
            _ => (own, String::new(), false),
        },
        "taxonomy" => match crate::content::term_get(app, id).await.ok().flatten() {
            Some(t) => {
                let url = crate::content::term_url(app, &t, lang);
                (if own.is_empty() { t.name } else { own }, url, true)
            }
            None => (own, String::new(), false),
        },
        _ => (own, item["url"].as_str().unwrap_or("").to_string(), true),
    }
}

/// The items of the menu at a theme location as a tree for templates:
/// [{id, title, url, target, attr_title, classes, description, children: [...]}]. None: no menu there.
pub async fn location_tree(app: &App, location: &str, lang: Option<&str>) -> Option<Vec<Json>> {
    let id = assignments(app).get(location)?.as_i64()?;
    menu_tree(app, id, lang).await
}

/// The items of one menu as a tree (the Navigation Menu widget, theme locations). None: no such menu.
pub async fn menu_tree(app: &App, id: i64, lang: Option<&str>) -> Option<Vec<Json>> {
    let menu = get(app, id)?;
    let items = menu["items"].as_array().cloned().unwrap_or_default();
    let mut flat = Vec::new();
    for it in &items {
        let (title, url, ok) = resolve(app, it, lang).await;
        if !ok {
            continue; // unpublished or deleted content is not shown
        }
        flat.push(json!({
            "id": it["id"], "parent": it["parent"], "title": title, "url": url,
            "target": it["target"], "attr_title": it["attr_title"], "classes": it["classes"], "description": it["description"],
        }));
    }
    fn kids(flat: &[Json], parent: i64, depth: usize) -> Vec<Json> {
        if depth > 10 {
            return vec![];
        }
        flat.iter()
            .filter(|i| i["parent"].as_i64().unwrap_or(0) == parent)
            .map(|i| {
                let mut v = i.clone();
                v["children"] = json!(kids(flat, i["id"].as_i64().unwrap_or(0), depth + 1));
                v
            })
            .collect()
    }
    // Items whose parent is gone move to the top level.
    let ids: Vec<i64> = flat.iter().filter_map(|i| i["id"].as_i64()).collect();
    for i in flat.iter_mut() {
        if !ids.contains(&i["parent"].as_i64().unwrap_or(0)) {
            i["parent"] = json!(0);
        }
    }
    Some(kids(&flat, 0, 0))
}

/// New top-level pages join the menus with "Automatically add new top-level pages".
pub async fn page_published(app: &App, page_id: i64) -> Result<()> {
    let mut menus = all(app);
    let mut changed = false;
    for m in menus.iter_mut().filter(|m| m["auto_add"].as_bool() == Some(true)) {
        let items = m["items"].as_array().cloned().unwrap_or_default();
        if items.iter().any(|i| i["type"] == "post_type" && i["object_id"].as_i64() == Some(page_id)) {
            continue;
        }
        let id = next_ids(app, 1).await?;
        let mut items = items;
        items.push(json!({"id": id, "type": "post_type", "object": "page", "object_id": page_id, "parent": 0, "title": "", "url": "", "target": "", "attr_title": "", "classes": "", "xfn": "", "description": ""}));
        m["items"] = json!(items);
        changed = true;
    }
    if changed {
        save_all(app, &menus).await?;
    }
    Ok(())
}
