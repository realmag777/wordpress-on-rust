//! Filter forms (table `forms`): a content type and an ordered list of items
//! `{key, source, view, label, logic, max_shown}`.

use wprust_sdk::prelude::*;

/// URL parameters the core and themes use: a filter key must not take them.
pub const RESERVED: &[&str] = &["s", "q", "currency", "page", "paged", "p", "page_id", "cat", "tag", "preview", "orderby", "order", "lang", "min_price", "max_price", "unapproved", "moderation-hash"];

pub fn all(host: &Host) -> PResult<Vec<Json>> {
    let rows = host.table_select("forms", &json!({}), Some("id"), Some(100))?;
    Ok(rows.into_iter().map(normalize).collect())
}

pub fn get(host: &Host, id: i64) -> PResult<Option<Json>> {
    Ok(host.table_select("forms", &json!({"id": id}), None, Some(1))?.into_iter().next().map(normalize))
}

fn normalize(mut row: Json) -> Json {
    if let Some(s) = row["items"].as_str() {
        row["items"] = serde_json::from_str(s).unwrap_or(json!([]));
    }
    if !row["items"].is_array() {
        row["items"] = json!([]);
    }
    row
}

/// The views each source allows (the first is the default).
pub fn views_for(source: &str) -> &'static [&'static str] {
    match source {
        "tax" => &["checkbox", "radio", "select", "color", "label", "image", "hierarchy", "terms_slider"],
        "price" | "meta" => &["range", "slider"],
        "stock" | "sale" | "featured" => &["toggle"],
        "search" => &["text"],
        "author" => &["checkbox"],
        _ => &[],
    }
}

/// Validates the items against the registry of the site: taxonomies of the content type,
/// declared numeric meta. Returns (clean items, warnings).
pub fn validate(host: &Host, content_type: &str, items: &[Json]) -> PResult<(Vec<Json>, Vec<String>)> {
    let info = host.call("structure.type_info", &json!({"type": content_type}))?;
    let taxes: Vec<String> = info["taxonomies"].as_array().cloned().unwrap_or_default().iter().filter_map(|t| t["id"].as_str().map(String::from)).collect();
    let numeric: Vec<String> = info["meta"].as_array().cloned().unwrap_or_default().iter().filter(|m| ["int", "decimal"].contains(&m["type"].as_str().unwrap_or(""))).filter_map(|m| m["key"].as_str().map(String::from)).collect();
    let mut out = Vec::new();
    let mut warnings = Vec::new();
    let mut keys: Vec<String> = Vec::new();
    for it in items {
        let key = it["key"].as_str().unwrap_or("").trim().to_string();
        let source = it["source"].as_str().unwrap_or("tax").to_string();
        if key.is_empty() || RESERVED.contains(&key.as_str()) && source != "price" && source != "search" {
            warnings.push(format!("'{key}' cannot be a filter key"));
            continue;
        }
        if keys.contains(&key) {
            warnings.push(format!("'{key}' is in the form twice: the second is dropped"));
            continue;
        }
        let allowed = views_for(&source);
        if allowed.is_empty() {
            warnings.push(format!("unknown source '{source}'"));
            continue;
        }
        if source == "tax" && !taxes.contains(&key) {
            warnings.push(format!("'{key}' is not a taxonomy of {content_type}"));
            continue;
        }
        if source == "meta" && !numeric.contains(&key) {
            warnings.push(format!("'{key}' is not a numeric field of {content_type}"));
            continue;
        }
        let view = it["view"].as_str().filter(|v| allowed.contains(v)).unwrap_or(allowed[0]).to_string();
        let logic = it["logic"].as_str().filter(|l| ["or", "and", "not_in"].contains(l)).unwrap_or("or").to_string();
        let mut clean = json!({"key": key, "source": source, "view": view, "logic": logic});
        if let Some(l) = it["label"].as_str().filter(|l| !l.trim().is_empty()) {
            clean["label"] = json!(l.trim().chars().take(100).collect::<String>());
        }
        if let Some(n) = it["max_shown"].as_u64() {
            clean["max_shown"] = json!(n.min(500));
        }
        // Look and behaviour options (HUSKY): collapse button, tooltip, tree, term descriptions,
        // level names of chained drop-downs, slider step / number fields / prefix / postfix, counts.
        if let Some(t) = it["toggle"].as_str().filter(|t| ["opened", "closed"].contains(t)) {
            clean["toggle"] = json!(t);
        }
        let text = |k: &str, max: usize| it[k].as_str().map(str::trim).filter(|v| !v.is_empty()).map(|v| v.chars().take(max).collect::<String>());
        for (k, max) in [("tooltip", 300), ("placeholder", 100), ("prefix", 10), ("postfix", 10)] {
            if let Some(v) = text(k, max) {
                clean[k] = json!(v);
            }
        }
        if let Some(o) = it["orderby"].as_str().filter(|o| ["name", "id", "count", "slug", "custom"].contains(o)) {
            clean["orderby"] = json!(o);
        }
        for k in ["hierarchy", "show_desc", "inputs", "count", "hide_empty"] {
            if let Some(b) = it[k].as_bool() {
                clean[k] = json!(b);
            }
        }
        if let Some(s) = it["step"].as_f64().filter(|s| *s > 0.0 && *s <= 1_000_000.0) {
            clean["step"] = json!(s);
        }
        if let Some(l) = it["levels"].as_array() {
            clean["levels"] = json!(l.iter().filter_map(|x| x.as_str()).map(|x| x.trim().chars().take(60).collect::<String>()).filter(|x| !x.is_empty()).take(5).collect::<Vec<_>>());
        }
        keys.push(key);
        out.push(clean);
    }
    Ok((out, warnings))
}

pub fn save(host: &Host, id: Option<i64>, name: &str, content_type: &str, items: &[Json]) -> PResult<(i64, Vec<String>)> {
    let name = name.trim();
    if name.is_empty() {
        return Err("the form needs a name".into());
    }
    let (clean, warnings) = validate(host, content_type, items)?;
    let now = host.call("site.now", &json!({}))?.as_str().unwrap_or("").to_string();
    let row = json!({"name": name.chars().take(64).collect::<String>(), "content_type": content_type, "items": serde_json::to_string(&clean).unwrap_or_else(|_| "[]".into()), "updated_at": now});
    let id = match id.filter(|i| *i > 0) {
        Some(i) => {
            host.table_update("forms", &row, &json!({"id": i}))?;
            i
        }
        None => host.table_insert("forms", &row)?,
    };
    host.cache_flush(Some("content"))?;
    Ok((id, warnings))
}

pub fn delete(host: &Host, id: i64) -> PResult<bool> {
    Ok(host.table_delete("forms", &json!({"id": id}))? > 0)
}
