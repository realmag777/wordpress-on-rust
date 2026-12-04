//! Variable and grouped products (stage 3): variations are `product_variation` posts with the
//! product as parent and their own price, sale, stock, SKU, image, weight and dimensions; the
//! variation attributes say which combination they are ("" = any value, WooCommerce "Any …").
//! The parent keeps min/max price, the cheapest price as active_price (sorting) and a stock
//! status derived from its variations. Grouped products do the same from their children.

use crate::catalog;
use crate::products::{active_price, now_utc};
use wprust_sdk::prelude::*;
use serde_json::Map;

/// One variation axis of a product: an attribute marked "used for variations".
#[derive(Debug, Clone, PartialEq)]
pub struct Axis {
    /// "pa_color" for a global attribute, the sanitized name for a local one ("material").
    pub key: String,
    pub label: String,
    /// (slug, name) in the product's order.
    pub options: Vec<(String, String)>,
}

/// "Size Chart" -> "size-chart" (WooCommerce sanitize_title for local attribute names).
pub fn slugify(s: &str) -> String {
    let mut out = String::new();
    for ch in s.trim().to_lowercase().chars() {
        if ch.is_alphanumeric() {
            out.push(ch);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

/// The variation axes of a product view (meta.attributes + its terms).
pub fn axes(host: &Host, product: &Json) -> Vec<Axis> {
    let mut out = Vec::new();
    for a in product["meta"]["attributes"].as_array().cloned().unwrap_or_default() {
        if !a["variation"].as_bool().unwrap_or(false) {
            continue;
        }
        if let Some(tax) = a["taxonomy"].as_str() {
            let options: Vec<(String, String)> = product["terms"][tax]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .iter()
                .filter_map(|t| Some((t["slug"].as_str()?.to_string(), t["name"].as_str().unwrap_or("").to_string())))
                .collect();
            let label = crate::attributes::label_of(host, tax).unwrap_or_else(|| tax.trim_start_matches("pa_").to_string());
            out.push(Axis { key: tax.to_string(), label, options });
        } else if let Some(name) = a["name"].as_str() {
            let options = a["values"].as_array().cloned().unwrap_or_default().iter().filter_map(|v| v.as_str()).map(|v| (v.to_string(), v.to_string())).collect();
            out.push(Axis { key: slugify(name), label: name.to_string(), options });
        }
    }
    out
}

/// Every combination of the axes' options (WooCommerce "Generate variations").
pub fn combinations(axes: &[Axis]) -> Vec<Map<String, Json>> {
    let mut out: Vec<Map<String, Json>> = vec![Map::new()];
    for a in axes {
        if a.options.is_empty() {
            continue;
        }
        let mut next = Vec::new();
        for combo in &out {
            for (slug, _) in &a.options {
                let mut c = combo.clone();
                c.insert(a.key.clone(), json!(slug));
                next.push(c);
            }
        }
        out = next;
    }
    if out.len() == 1 && out[0].is_empty() {
        return vec![];
    }
    out
}

/// Whether a variation's attributes fit the chosen ones ("" in the variation = any value).
pub fn matches(variation: &Map<String, Json>, chosen: &Map<String, Json>) -> bool {
    variation.iter().all(|(k, v)| {
        let want = v.as_str().unwrap_or("");
        want.is_empty() || chosen.get(k).and_then(|c| c.as_str()) == Some(want)
    })
}

/// Variations of a product, in their menu order. `published_only` for the front.
pub fn list(host: &Host, product_id: i64, published_only: bool) -> PResult<Vec<Json>> {
    if product_id <= 0 {
        return Ok(vec![]);
    }
    let spec: QuerySpec = serde_json::from_value(json!({"type": "product_variation", "parent": product_id, "status": if published_only { json!("publish") } else { json!(["publish", "private"]) }, "order": "menu_order_asc", "limit": 100})).map_err(|e| e.to_string())?;
    Ok(host.query(&spec)?.items)
}

/// A variation is purchasable when published, priced and its parent is published.
pub fn purchasable(v: &Json) -> bool {
    v["status"].as_str() == Some("publish") && catalog::has_price(v)
}

/// Derived stock status: managed stock decides, else the stored status.
pub fn stock_status(v: &Json, no_stock_amount: i64) -> String {
    let m = &v["meta"];
    if m["manage_stock"].as_bool().unwrap_or(false) {
        if let Some(s) = m["stock"].as_i64() {
            if s > no_stock_amount {
                return "instock".into();
            }
            return if m["backorders"].as_str().map(|b| b != "no" && !b.is_empty()).unwrap_or(false) { "onbackorder".into() } else { "outofstock".into() };
        }
    }
    m["stock_status"].as_str().filter(|s| !s.is_empty()).unwrap_or("instock").to_string()
}

/// Parent status from its parts: in stock if any part is, else on backorder if any, else out.
pub fn parent_stock_status(parts: &[String]) -> &'static str {
    if parts.iter().any(|s| s == "instock") {
        "instock"
    } else if parts.iter().any(|s| s == "onbackorder") {
        "onbackorder"
    } else if parts.is_empty() {
        "instock"
    } else {
        "outofstock"
    }
}

fn money_json(m: &Money) -> Json {
    serde_json::to_value(m).unwrap_or(Json::Null)
}

fn set_if_changed(host: &Host, id: i64, meta: &Json, key: &str, want: Json) -> PResult<()> {
    if meta[key] != want {
        host.meta_set("post", id, key, &want)?;
    }
    Ok(())
}

/// Keeps a variation's own computed meta right (active price, on sale, stock status).
pub fn sync_variation(host: &Host, id: i64) -> PResult<Option<i64>> {
    let Some(v) = host.post_get(id)? else { return Ok(None) };
    let m = &v["meta"];
    let (active, on_sale) = active_price(m, &now_utc(host));
    set_if_changed(host, id, m, "active_price", active.as_ref().map(money_json).unwrap_or(Json::Null))?;
    set_if_changed(host, id, m, "on_sale", json!(on_sale))?;
    let st = stock_status(&v, catalog::setting_i64(host, "no_stock_amount", 0));
    set_if_changed(host, id, m, "stock_status", json!(st))?;
    Ok(v["parent_id"].as_i64().filter(|p| *p > 0))
}

/// min/max price, cheapest active price, on sale and stock status of a variable or grouped product.
pub fn sync_parent(host: &Host, product_id: i64) -> PResult<()> {
    let Some(p) = host.post_get(product_id)? else { return Ok(()) };
    let ptype = catalog::product_type(&p);
    let parts: Vec<Json> = match ptype.as_str() {
        "variable" => list(host, product_id, true)?.into_iter().filter(purchasable).collect(),
        "grouped" => {
            let ids: Vec<i64> = p["meta"]["children"].as_array().cloned().unwrap_or_default().iter().filter_map(|x| x.as_i64()).collect();
            let mut v = Vec::new();
            for id in ids {
                if let Some(c) = host.post_get(id)? {
                    if c["status"].as_str() == Some("publish") && catalog::has_price(&c) {
                        v.push(c);
                    }
                }
            }
            v
        }
        _ => return Ok(()),
    };
    let now = now_utc(host);
    let mut min: Option<(Money, i64)> = None;
    let mut max: Option<(Money, i64)> = None;
    let mut any_sale = false;
    let mut statuses = Vec::new();
    let no_stock = catalog::setting_i64(host, "no_stock_amount", 0);
    for part in &parts {
        let (active, on_sale) = active_price(&part["meta"], &now);
        any_sale |= on_sale;
        statuses.push(stock_status(part, no_stock));
        let Some(a) = active else { continue };
        let id = part["id"].as_i64().unwrap_or(0);
        if min.as_ref().map(|(m, _)| a.checked_cmp(m).map(|o| o.is_lt()).unwrap_or(false)).unwrap_or(true) {
            min = Some((a, id));
        }
        if max.as_ref().map(|(m, _)| a.checked_cmp(m).map(|o| o.is_gt()).unwrap_or(false)).unwrap_or(true) {
            max = Some((a, id));
        }
    }
    let m = &p["meta"];
    set_if_changed(host, product_id, m, "min_price", min.as_ref().map(|(x, _)| money_json(x)).unwrap_or(Json::Null))?;
    set_if_changed(host, product_id, m, "max_price", max.as_ref().map(|(x, _)| money_json(x)).unwrap_or(Json::Null))?;
    set_if_changed(host, product_id, m, "active_price", min.as_ref().map(|(x, _)| money_json(x)).unwrap_or(Json::Null))?;
    set_if_changed(host, product_id, m, "price_range_ids", match (&min, &max) {
        (Some((_, a)), Some((_, b))) => json!([a, b]),
        _ => Json::Null,
    })?;
    set_if_changed(host, product_id, m, "on_sale", json!(any_sale))?;
    // A variable product with its stock managed at parent level keeps its own status.
    if !(ptype == "variable" && m["manage_stock"].as_bool().unwrap_or(false)) {
        set_if_changed(host, product_id, m, "stock_status", json!(parent_stock_status(&statuses)))?;
    }
    Ok(())
}

fn title_of(parent: &Json, attrs: &Map<String, Json>, axes: &[Axis]) -> String {
    let names: Vec<String> = axes
        .iter()
        .filter_map(|a| {
            let slug = attrs.get(&a.key)?.as_str()?;
            if slug.is_empty() {
                return None;
            }
            Some(a.options.iter().find(|(s, _)| s == slug).map(|(_, n)| n.clone()).unwrap_or_else(|| slug.to_string()))
        })
        .collect();
    let base = parent["title_raw"].as_str().or(parent["title"].as_str()).unwrap_or("");
    if names.is_empty() {
        base.to_string()
    } else {
        format!("{base} - {}", names.join(", "))
    }
}

/// Creates the combinations that do not exist yet; returns how many were created.
pub fn generate(host: &Host, product_id: i64) -> PResult<Json> {
    let Some(p) = host.post_get(product_id)? else { return Err(format!("404: product {product_id} not found")) };
    if catalog::product_type(&p) != "variable" {
        return Err("422: only variable products have variations".into());
    }
    let ax = axes(host, &p);
    if ax.is_empty() {
        return Err("422: the product has no attributes used for variations".into());
    }
    let existing: Vec<Map<String, Json>> = list(host, product_id, false)?.iter().filter_map(|v| v["meta"]["variation_attributes"].as_object().cloned()).collect();
    let mut created = 0;
    let mut order = existing.len() as i64;
    for combo in combinations(&ax).into_iter().take(50) {
        if existing.iter().any(|e| e == &combo) {
            continue;
        }
        let post = json!({"type": "product_variation", "parent_id": product_id, "status": "publish", "title": title_of(&p, &combo, &ax), "menu_order": order, "meta": {"variation_attributes": combo, "stock_status": "instock"}});
        host.post_save(&post)?;
        order += 1;
        created += 1;
    }
    sync_parent(host, product_id)?;
    Ok(json!({"created": created, "total": existing.len() + created}))
}

fn money_input(v: &Json, currency: &str) -> Option<Json> {
    match v {
        Json::Null => None,
        Json::Object(_) => Some(v.clone()),
        Json::Number(n) => Some(json!({"amount": format!("{:.2}", n.as_f64().unwrap_or(0.0)), "currency": currency})),
        Json::String(s) if s.trim().is_empty() => Some(Json::Null),
        Json::String(s) => Some(json!({"amount": s.trim(), "currency": currency})),
        _ => None,
    }
}

/// Creates or updates one variation (MCP variations.save and the admin page).
pub fn save(host: &Host, input: &Json) -> PResult<Json> {
    let base = catalog::base_currency(host);
    let (id, parent_id) = match input["id"].as_i64().filter(|i| *i > 0) {
        Some(id) => {
            let Some(v) = host.post_get(id)? else { return Err(format!("404: variation {id} not found")) };
            if v["type"].as_str() != Some("product_variation") {
                return Err(format!("422: post {id} is not a variation"));
            }
            (Some(id), v["parent_id"].as_i64().unwrap_or(0))
        }
        None => (None, input["product_id"].as_i64().unwrap_or(0)),
    };
    let Some(parent) = host.post_get(parent_id)? else { return Err("404: product not found".into()) };
    if catalog::product_type(&parent) != "variable" {
        return Err("422: only variable products have variations".into());
    }
    let ax = axes(host, &parent);
    let mut post = json!({"type": "product_variation", "parent_id": parent_id, "meta": {}});
    if let Some(id) = id {
        post["id"] = json!(id);
    } else {
        post["status"] = json!("publish");
    }
    if let Some(attrs) = input["attributes"].as_object() {
        // Only the product's axes and their options ("" = any).
        let mut clean = Map::new();
        for a in &ax {
            let v = attrs.get(&a.key).and_then(|x| x.as_str()).unwrap_or("");
            if !v.is_empty() && !a.options.iter().any(|(s, _)| s == v) {
                return Err(format!("422: '{v}' is not a value of {}", a.label));
            }
            clean.insert(a.key.clone(), json!(v));
        }
        post["title"] = json!(title_of(&parent, &clean, &ax));
        post["meta"]["variation_attributes"] = Json::Object(clean);
    } else if id.is_none() {
        return Err("422: a new variation needs its attributes".into());
    }
    if let Some(st) = input["status"].as_str() {
        if !["publish", "private"].contains(&st) {
            return Err("422: status is publish (enabled) or private (disabled)".into());
        }
        post["status"] = json!(st);
    }
    for k in ["price", "sale_price"] {
        if let Some(m) = money_input(&input[k], &base) {
            post["meta"][k] = m;
        }
    }
    for k in ["sale_from", "sale_to", "sku", "backorders", "variation_description"] {
        if !input[k].is_null() {
            post["meta"][k] = input[k].clone();
        }
    }
    if let Some(st) = input["stock_status"].as_str() {
        if !["instock", "outofstock", "onbackorder"].contains(&st) {
            return Err(format!("422: unknown stock status '{st}'"));
        }
        post["meta"]["stock_status"] = json!(st);
    }
    for k in ["weight", "length", "width", "height"] {
        match &input[k] {
            Json::Null => {}
            Json::Number(n) => post["meta"][k] = json!(n.to_string()),
            // An empty field clears the value.
            Json::String(v) if v.trim().is_empty() => post["meta"][k] = Json::Null,
            other => post["meta"][k] = other.clone(),
        }
    }
    for k in ["sku", "variation_description"] {
        if input[k].as_str().map(|v| v.trim().is_empty()).unwrap_or(false) {
            post["meta"][k] = Json::Null;
        }
    }
    if let Some(b) = input["manage_stock"].as_bool() {
        post["meta"]["manage_stock"] = json!(b);
    }
    if let Some(s) = input["stock"].as_i64() {
        post["meta"]["stock"] = json!(s);
    }
    if let Some(img) = input["image_id"].as_i64() {
        post["meta"]["thumbnail_id"] = json!(img);
    }
    if let Some(o) = input["menu_order"].as_i64() {
        post["menu_order"] = json!(o);
    }
    let vid = host.post_save(&post)?;
    sync_variation(host, vid)?;
    sync_parent(host, parent_id)?;
    Ok(json!({"id": vid, "product_id": parent_id}))
}

pub fn delete(host: &Host, id: i64) -> PResult<Json> {
    let Some(v) = host.post_get(id)? else { return Err(format!("404: variation {id} not found")) };
    if v["type"].as_str() != Some("product_variation") {
        return Err(format!("422: post {id} is not a variation"));
    }
    host.call("post.delete", &json!({"id": id}))?;
    if let Some(p) = v["parent_id"].as_i64() {
        sync_parent(host, p)?;
    }
    Ok(json!({"deleted": id}))
}

/// The data of the variable add-to-cart form: axes with options, default attributes and every
/// enabled variation with its price, stock and image. No stock numbers (spec §3.11).
pub fn matrix(host: &Host, product: &Json, currency: &str) -> PResult<Json> {
    let id = product["id"].as_i64().unwrap_or(0);
    let ax = axes(host, product);
    let no_stock = catalog::setting_i64(host, "no_stock_amount", 0);
    let mut vars = Vec::new();
    for v in list(host, id, true)? {
        let price_html = if catalog::has_price(&v) { catalog::price_html(host, &v, currency)? } else { String::new() };
        let st = stock_status(&v, no_stock);
        let img = &v["thumbnail"];
        vars.push(json!({
            "variation_id": v["id"], "attributes": v["meta"]["variation_attributes"], "price_html": price_html,
            "is_purchasable": purchasable(&v), "is_in_stock": st != "outofstock", "stock_status": st,
            "sku": v["meta"]["sku"].as_str().unwrap_or(""), "description": v["meta"]["variation_description"].as_str().unwrap_or(""),
            "image": if img.is_null() { Json::Null } else { json!({"src": img["sizes"]["large"]["url"].as_str().or(img["url"].as_str()), "alt": img["alt"]}) },
            "weight": v["meta"]["weight"], "dimensions": [v["meta"]["length"], v["meta"]["width"], v["meta"]["height"]],
        }));
    }
    let defaults = product["meta"]["default_attributes"].clone();
    Ok(json!({
        "product_id": id,
        "axes": ax.iter().map(|a| json!({"key": a.key, "label": a.label, "options": a.options.iter().map(|(s, n)| json!({"slug": s, "name": n})).collect::<Vec<_>>(), "default": defaults[&a.key].as_str().unwrap_or("")})).collect::<Vec<_>>(),
        "variations": vars,
    }))
}

/// Children of a grouped product for its form (each with its own quantity input).
pub fn grouped_children(host: &Host, product: &Json, currency: &str) -> PResult<Vec<Json>> {
    let ids: Vec<i64> = product["meta"]["children"].as_array().cloned().unwrap_or_default().iter().filter_map(|x| x.as_i64()).collect();
    let mut out = Vec::new();
    for id in ids.iter().take(50) {
        let Some(c) = host.post_get(*id)? else { continue };
        if c["status"].as_str() != Some("publish") {
            continue;
        }
        let ptype = catalog::product_type(&c);
        out.push(json!({
            "id": id, "title": c["title_raw"], "url": c["url"], "type": ptype,
            "price_html": catalog::price_html(host, &c, currency)?, "in_stock": catalog::in_stock(&c),
            "purchasable": catalog::has_price(&c) && ptype == "simple", "sold_individually": c["meta"]["sold_individually"].as_bool().unwrap_or(false),
        }));
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Admin page "Variations" (until the product data box of P6): axes, generate, edit, delete
// ---------------------------------------------------------------------------

fn arr(input: &Json, k: &str) -> Vec<String> {
    match &input[k] {
        Json::Array(a) => a.iter().map(|v| v.as_str().unwrap_or("").to_string()).collect(),
        Json::String(s) => vec![s.clone()],
        _ => vec![],
    }
}

/// Sets which attributes of a product are used for variations and its default attributes.
fn save_axes(host: &Host, product: &Json, input: &Json) -> PResult<()> {
    let id = product["id"].as_i64().unwrap_or(0);
    let used = arr(input, "axes");
    let mut attrs = product["meta"]["attributes"].as_array().cloned().unwrap_or_default();
    for a in attrs.iter_mut() {
        let key = a["taxonomy"].as_str().map(String::from).or_else(|| a["name"].as_str().map(slugify)).unwrap_or_default();
        a["variation"] = json!(used.contains(&key));
    }
    let mut defaults = Map::new();
    for (k, v) in arr(input, "default_key").iter().zip(arr(input, "default_value").iter()) {
        if !v.is_empty() && used.contains(k) {
            defaults.insert(k.clone(), json!(v));
        }
    }
    host.meta_set("post", id, "attributes", &json!(attrs))?;
    host.meta_set("post", id, "default_attributes", &Json::Object(defaults))?;
    Ok(())
}

fn save_rows(host: &Host, product: &Json, input: &Json) -> PResult<usize> {
    let ids = arr(input, "variation_id");
    let col = |k: &str| arr(input, k);
    let (price, sale, sku, stock, status, manage, enabled) = (col("price"), col("sale_price"), col("sku"), col("stock"), col("stock_status"), col("manage_stock"), col("enabled"));
    let (weight, length, width, height, desc) = (col("weight"), col("length"), col("width"), col("height"), col("description"));
    let ax = axes(host, product);
    let mut saved = 0;
    for (i, id) in ids.iter().enumerate() {
        let Ok(vid) = id.parse::<i64>() else { continue };
        let g = |v: &Vec<String>| v.get(i).cloned().unwrap_or_default();
        let mut attrs = Map::new();
        for a in &ax {
            attrs.insert(a.key.clone(), json!(arr(input, &format!("attr_{}", a.key)).get(i).cloned().unwrap_or_default()));
        }
        let mut row = json!({
            "id": vid, "attributes": attrs, "price": g(&price), "sale_price": g(&sale), "sku": g(&sku).trim(),
            "manage_stock": g(&manage) == "yes", "status": if g(&enabled) == "no" { "private" } else { "publish" },
            "weight": g(&weight).trim(), "length": g(&length).trim(), "width": g(&width).trim(), "height": g(&height).trim(),
            "variation_description": g(&desc).trim(),
        });
        let st = g(&status);
        if !st.is_empty() {
            row["stock_status"] = json!(st);
        }
        if let Ok(q) = g(&stock).trim().parse::<i64>() {
            row["stock"] = json!(q);
        }
        save(host, &row)?;
        saved += 1;
    }
    Ok(saved)
}

fn hidden(name: &str, value: &str) -> String {
    format!("<input type=\"hidden\" name=\"{name}\" value=\"{}\">", catalog::esc(value))
}

pub fn admin_page(host: &Host, req: AdminPageRequest) -> PResult<AdminPageResponse> {
    let esc = catalog::esc;
    let input = &req.input;
    let pid = input["product"].as_i64().unwrap_or(0);
    let Some(mut product) = host.post_get(pid)?.filter(|p| p["type"].as_str() == Some("product")) else {
        // Without a product: the variable products to choose from.
        let spec: QuerySpec = serde_json::from_value(json!({"type": "product", "status": "any", "limit": 100, "order": "title_asc", "meta": [{"key": "product_type", "op": "eq", "value": "variable"}]})).map_err(|e| e.to_string())?;
        let rows: String = host.query(&spec)?.items.iter().map(|p| format!("<li><a href=\"plugin?page=shop-variations&amp;product={}\">{}</a></li>", p["id"], esc(p["title_raw"].as_str().unwrap_or("")))).collect();
        let html = format!("<p>Choose a variable product (product type <code>variable</code>, set in the Fields box or with MCP <code>products.save</code>):</p><ul>{}</ul>", if rows.is_empty() { "<li>No variable products yet.</li>".to_string() } else { rows });
        return Ok(AdminPageResponse { html, redirect: None, notice: None });
    };
    let mut notice = None;
    if req.method == "POST" {
        let r: PResult<String> = match input["action"].as_str().unwrap_or("save") {
            "axes" => save_axes(host, &product, input).map(|_| "Variation attributes saved.".to_string()),
            "generate" => generate(host, pid).map(|r| format!("{} variations added.", r["created"])),
            "add" => {
                let ax = axes(host, &product);
                let attrs: Map<String, Json> = ax.iter().map(|a| (a.key.clone(), json!(""))).collect();
                save(host, &json!({"product_id": pid, "attributes": attrs})).map(|_| "Variation added.".to_string())
            }
            "delete" => delete(host, input["id"].as_i64().unwrap_or(0)).map(|_| "Variation deleted.".to_string()),
            // The Remove button of a row submits the table form with delete_id.
            _ if input["delete_id"].as_i64().is_some() => delete(host, input["delete_id"].as_i64().unwrap_or(0)).map(|_| "Variation deleted.".to_string()),
            _ => save_rows(host, &product, input).map(|n| format!("{n} variations saved.")),
        };
        notice = Some(match r {
            Ok(m) => m,
            Err(e) => format!("Error: {}", e.trim_start_matches(|c: char| c.is_ascii_digit() || c == ':' || c == ' ')),
        });
        product = host.post_get(pid)?.unwrap_or(product);
    }
    let nonce = req.nonce.clone();
    let base_fields = |action: &str| format!("{}{}{}", hidden("_wpnonce", &nonce), hidden("product", &pid.to_string()), hidden("action", action));
    let all_axes: Vec<(String, String, bool)> = product["meta"]["attributes"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter_map(|a| {
            let key = a["taxonomy"].as_str().map(String::from).or_else(|| a["name"].as_str().map(slugify))?;
            let label = a["taxonomy"].as_str().and_then(|t| crate::attributes::label_of(host, t)).or_else(|| a["name"].as_str().map(String::from)).unwrap_or_else(|| key.clone());
            Some((key, label, a["variation"].as_bool().unwrap_or(false)))
        })
        .collect();
    let ax = axes(host, &product);
    let defaults = &product["meta"]["default_attributes"];
    let axes_html: String = all_axes
        .iter()
        .map(|(k, l, on)| format!("<label style=\"margin-right:16px\"><input type=\"checkbox\" name=\"axes[]\" value=\"{}\"{}> {}</label>", esc(k), if *on { " checked" } else { "" }, esc(l)))
        .collect();
    let defaults_html: String = ax
        .iter()
        .map(|a| {
            let opts: String = a.options.iter().map(|(s, n)| format!("<option value=\"{}\"{}>{}</option>", esc(s), if defaults[&a.key].as_str() == Some(s.as_str()) { " selected" } else { "" }, esc(n))).collect();
            format!("<label style=\"margin-right:12px\">{l} {h}<select name=\"default_value[]\"><option value=\"\">No default {l}&hellip;</option>{opts}</select></label>", l = esc(&a.label), h = hidden("default_key[]", &a.key))
        })
        .collect();
    let vars = list(host, pid, false)?;
    let mut rows = String::new();
    for v in &vars {
        let m = &v["meta"];
        let attrs = &m["variation_attributes"];
        let selects: String = ax
            .iter()
            .map(|a| {
                let cur = attrs[&a.key].as_str().unwrap_or("");
                let opts: String = a.options.iter().map(|(s, n)| format!("<option value=\"{}\"{}>{}</option>", esc(s), if cur == s { " selected" } else { "" }, esc(n))).collect();
                format!("<select name=\"attr_{k}[]\" aria-label=\"{l}\"><option value=\"\">Any {l}&hellip;</option>{opts}</select> ", k = esc(&a.key), l = esc(&a.label))
            })
            .collect();
        let money = |k: &str| m[k]["amount"].as_str().unwrap_or("").to_string();
        let s = |k: &str| m[k].as_str().map(String::from).or_else(|| m[k].as_i64().map(|i| i.to_string())).unwrap_or_default();
        let st = m["stock_status"].as_str().unwrap_or("instock");
        let st_opts: String = [("instock", "In stock"), ("outofstock", "Out of stock"), ("onbackorder", "On backorder")]
            .iter()
            .map(|(val, l)| format!("<option value=\"{val}\"{}>{l}</option>", if st == *val { " selected" } else { "" }))
            .collect();
        let id = v["id"].as_i64().unwrap_or(0);
        let input = |name: &str, value: &str, size: u32, label: &str| format!("<input type=\"text\" name=\"{name}[]\" value=\"{}\" size=\"{size}\" aria-label=\"{label}\">", esc(value));
        rows.push_str(&format!(
            "<tr class=\"woocommerce_variation\" data-id=\"{id}\"><td><strong>#{id}</strong>{hid}</td><td>{selects}</td><td>{sku}</td><td>{price}</td><td>{sale}</td>\
             <td><select name=\"manage_stock[]\" aria-label=\"Manage stock\"><option value=\"no\">No</option><option value=\"yes\"{ms}>Yes</option></select> <input type=\"number\" name=\"stock[]\" value=\"{stock}\" style=\"width:70px\" aria-label=\"Stock quantity\"></td>\
             <td><select name=\"stock_status[]\" aria-label=\"Stock status\">{st_opts}</select></td><td>{w} {l}&times;{wd}&times;{h}</td>\
             <td><select name=\"enabled[]\" aria-label=\"Enabled\"><option value=\"yes\">Enabled</option><option value=\"no\"{dis}>Disabled</option></select>{desc}</td>\
             <td><button type=\"submit\" name=\"delete_id\" value=\"{id}\" class=\"button-link delete\">Remove</button></td></tr>",
            hid = hidden("variation_id[]", &id.to_string()),
            sku = input("sku", &s("sku"), 10, "SKU"),
            price = input("price", &money("price"), 7, "Regular price"),
            sale = input("sale_price", &money("sale_price"), 7, "Sale price"),
            ms = if m["manage_stock"].as_bool().unwrap_or(false) { " selected" } else { "" },
            stock = esc(&s("stock")),
            w = input("weight", &s("weight"), 4, "Weight"),
            l = input("length", &s("length"), 3, "Length"),
            wd = input("width", &s("width"), 3, "Width"),
            h = input("height", &s("height"), 3, "Height"),
            dis = if v["status"].as_str() == Some("private") { " selected" } else { "" },
            desc = hidden("description[]", &s("variation_description")),
        ));
    }
    let is_variable = catalog::product_type(&product) == "variable";
    let html = format!(
        "<p><a href=\"post?post={pid}&amp;action=edit\">&larr; {title}</a> &middot; <a href=\"{url}\" target=\"_blank\">View product</a></p>{warn}\
         <div class=\"postbox\"><div class=\"postbox-header\"><h2 class=\"hndle\">Attributes used for variations</h2></div><div class=\"inside\">\
         <form method=\"post\" id=\"axes-form\">{f_axes}<p>{axes}</p><p><strong>Default form values:</strong> {defaults}</p><p><button type=\"submit\" class=\"button\">Save attributes</button></p></form></div></div>\
         <div class=\"postbox\"><div class=\"postbox-header\"><h2 class=\"hndle\">Variations ({n})</h2></div><div class=\"inside\">\
         <p class=\"toolbar\"><form method=\"post\" style=\"display:inline\">{f_gen}<button type=\"submit\" class=\"button\" id=\"generate-variations\">Generate variations</button></form> \
         <form method=\"post\" style=\"display:inline\">{f_add}<button type=\"submit\" class=\"button\" id=\"add-variation\">Add manually</button></form></p>\
         <form method=\"post\" id=\"variations-form\">{f_save}<table class=\"widefat striped variations\"><thead><tr><th>#</th><th>Attributes</th><th>SKU</th><th>Regular price</th><th>Sale price</th><th>Manage stock / qty</th><th>Stock status</th><th>Weight / L&times;W&times;H</th><th>Status</th><th></th></tr></thead><tbody>{rows}</tbody></table>\
         <p class=\"submit\"><button type=\"submit\" class=\"button button-primary\" id=\"save-variations\">Save changes</button></p></form></div></div>",
        title = esc(product["title_raw"].as_str().unwrap_or("")),
        url = esc(product["url"].as_str().unwrap_or("")),
        warn = if is_variable { String::new() } else { "<div class=\"notice notice-warning inline\"><p>This product is not variable: set its product type to <code>variable</code> first.</p></div>".to_string() },
        f_axes = base_fields("axes"),
        f_gen = base_fields("generate"),
        f_add = base_fields("add"),
        f_save = base_fields("save"),
        axes = if axes_html.is_empty() { "The product has no attributes yet.".to_string() } else { axes_html },
        defaults = if defaults_html.is_empty() { "&mdash;".to_string() } else { defaults_html },
        n = vars.len(),
        rows = if rows.is_empty() { "<tr><td colspan=\"10\">No variations yet. Choose the attributes above, then generate the variations.</td></tr>".to_string() } else { rows },
    );
    Ok(AdminPageResponse { html, redirect: None, notice })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn axis(key: &str, opts: &[&str]) -> Axis {
        Axis { key: key.into(), label: key.into(), options: opts.iter().map(|o| (o.to_string(), o.to_string())).collect() }
    }

    #[test]
    fn all_combinations() {
        let c = combinations(&[axis("pa_color", &["red", "blue"]), axis("pa_size", &["s", "m", "l"])]);
        assert_eq!(c.len(), 6);
        assert_eq!(c[0]["pa_color"], "red");
        assert_eq!(c[0]["pa_size"], "s");
        assert_eq!(c[5]["pa_color"], "blue");
        assert_eq!(c[5]["pa_size"], "l");
        assert!(combinations(&[]).is_empty());
    }

    #[test]
    fn any_value_matches() {
        let v: Map<String, Json> = serde_json::from_value(json!({"pa_color": "red", "pa_size": ""})).unwrap();
        let chosen: Map<String, Json> = serde_json::from_value(json!({"pa_color": "red", "pa_size": "m"})).unwrap();
        assert!(matches(&v, &chosen));
        let other: Map<String, Json> = serde_json::from_value(json!({"pa_color": "blue", "pa_size": "m"})).unwrap();
        assert!(!matches(&v, &other));
    }

    #[test]
    fn parent_status() {
        assert_eq!(parent_stock_status(&["outofstock".into(), "instock".into()]), "instock");
        assert_eq!(parent_stock_status(&["outofstock".into(), "onbackorder".into()]), "onbackorder");
        assert_eq!(parent_stock_status(&["outofstock".into()]), "outofstock");
    }

    #[test]
    fn stock_from_quantity() {
        let v = json!({"meta": {"manage_stock": true, "stock": 0, "backorders": "no"}});
        assert_eq!(stock_status(&v, 0), "outofstock");
        let b = json!({"meta": {"manage_stock": true, "stock": 0, "backorders": "notify"}});
        assert_eq!(stock_status(&b, 0), "onbackorder");
        let s = json!({"meta": {"manage_stock": true, "stock": 3}});
        assert_eq!(stock_status(&s, 0), "instock");
        assert_eq!(stock_status(&json!({"meta": {"stock_status": "outofstock"}}), 0), "outofstock");
    }

    #[test]
    fn local_attribute_slugs() {
        assert_eq!(slugify("Size Chart"), "size-chart");
        assert_eq!(slugify(" Cotton/Silk "), "cotton-silk");
    }
}
