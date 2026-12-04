//! Saving products (MCP products.save), the computed meta of WooCommerce (active_price,
//! on_sale, defaults) and the sale schedule (price.base stage + hourly job).

use wprust_sdk::prelude::*;

/// "2026-10-27 10:00:00" of now, UTC (the core stores datetimes in UTC).
pub fn now_utc(host: &Host) -> String {
    host.call("site.now", &json!({})).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default()
}

fn money_of(v: &Json) -> Option<Money> {
    serde_json::from_value::<Money>(v.clone()).ok()
}

/// Whether a scheduled sale is running at `now` ("" bounds are open).
pub fn sale_running(from: Option<&str>, to: Option<&str>, now: &str) -> bool {
    if now.is_empty() {
        return true;
    }
    let after_start = from.map(|f| f.is_empty() || f <= now).unwrap_or(true);
    let before_end = to.map(|t| t.is_empty() || now < t).unwrap_or(true);
    after_start && before_end
}

/// (active price, on sale) from regular, sale price and schedule.
pub fn active_price(meta: &Json, now: &str) -> (Option<Money>, bool) {
    let regular = money_of(&meta["price"]);
    let sale = money_of(&meta["sale_price"]);
    let running = sale_running(meta["sale_from"].as_str(), meta["sale_to"].as_str(), now);
    match (regular, sale) {
        (Some(r), Some(s)) if running && !s.is_negative() && s.checked_cmp(&r).map(|o| o.is_lt()).unwrap_or(false) => (Some(s), true),
        (Some(r), _) => (Some(r), false),
        (None, Some(s)) if running => (Some(s), true),
        _ => (None, false),
    }
}

/// After every product save: keep active_price / on_sale / defaults right (WC _price).
pub fn on_saved(host: &Host, view: &Json) -> PResult<()> {
    let id = view["id"].as_i64().unwrap_or(0);
    // A variation keeps its own computed meta and refreshes its product's range and stock.
    if view["type"].as_str() == Some("product_variation") {
        if let Some(parent) = crate::variations::sync_variation(host, id)? {
            crate::variations::sync_parent(host, parent)?;
        }
        return Ok(());
    }
    if view["type"].as_str() != Some("product") {
        return Ok(());
    }
    let Some(post) = host.post_get(id)? else { return Ok(()) };
    let meta = &post["meta"];
    let now = now_utc(host);
    let (active, on_sale) = active_price(meta, &now);
    let want_active = active.map(|m| serde_json::to_value(m).unwrap_or(Json::Null)).unwrap_or(Json::Null);
    if meta["active_price"] != want_active {
        host.meta_set("post", id, "active_price", &want_active)?;
    }
    if meta["on_sale"].as_bool() != Some(on_sale) {
        host.meta_set("post", id, "on_sale", &json!(on_sale))?;
    }
    for (key, default) in [("catalog_visibility", json!("visible")), ("stock_status", json!("instock")), ("product_type", json!("simple"))] {
        if meta[key].is_null() {
            host.meta_set("post", id, key, &default)?;
        }
    }
    // Variable and grouped products take their prices and stock from their parts.
    if matches!(meta["product_type"].as_str(), Some("variable") | Some("grouped")) {
        crate::variations::sync_parent(host, id)?;
    }
    // A simple product inside grouped products changes their ranges.
    let parents = host.query(&serde_json::from_value(json!({"type": "product", "status": "any", "limit": 20, "meta": [{"key": "product_type", "op": "eq", "value": "grouped"}]})).map_err(|e| e.to_string())?)?;
    for g in parents.items {
        let kids = g["meta"]["children"].as_array().cloned().unwrap_or_default();
        if kids.iter().any(|k| k.as_i64() == Some(id)) {
            crate::variations::sync_parent(host, g["id"].as_i64().unwrap_or(0))?;
        }
    }
    Ok(())
}

/// price.base after the core: a sale outside its schedule is not applied.
pub fn price_base(host: &Host, mut ctx: PriceContext) -> PResult<PriceContext> {
    if ctx.product_id <= 0 {
        return Ok(ctx);
    }
    // Variable / grouped: the price of the cheapest part ("From" price, WooCommerce get_price()).
    let ptype = host.meta_get("post", ctx.product_id, "product_type")?;
    if matches!(ptype.as_str(), Some("variable") | Some("grouped")) {
        if let Some(m) = serde_json::from_value::<Money>(host.meta_get("post", ctx.product_id, "min_price")?).ok() {
            ctx.price = m;
            ctx.regular = Some(m);
        }
        return Ok(ctx);
    }
    let from = host.meta_get("post", ctx.product_id, "sale_from")?;
    let to = host.meta_get("post", ctx.product_id, "sale_to")?;
    if from.is_null() && to.is_null() {
        return Ok(ctx);
    }
    if !sale_running(from.as_str(), to.as_str(), &now_utc(host)) {
        if let Some(r) = ctx.regular {
            ctx.price = r;
            ctx.notes.insert("sale_scheduled_out".into(), json!(true));
        }
    }
    Ok(ctx)
}

/// Hourly: products whose sale started or ended get their active price again.
pub fn scheduled_sales(host: &Host) -> PResult<String> {
    let spec: QuerySpec = serde_json::from_value(json!({"type": "product", "status": "any", "limit": 500, "meta": [{"key": "sale_from", "op": "exists"}]})).map_err(|e| e.to_string())?;
    let mut ids: Vec<i64> = host.query(&spec)?.items.iter().filter_map(|i| i["id"].as_i64()).collect();
    let spec2: QuerySpec = serde_json::from_value(json!({"type": "product", "status": "any", "limit": 500, "meta": [{"key": "sale_to", "op": "exists"}]})).map_err(|e| e.to_string())?;
    ids.extend(host.query(&spec2)?.items.iter().filter_map(|i| i["id"].as_i64()));
    ids.sort();
    ids.dedup();
    let mut changed = 0;
    for id in &ids {
        let before = host.meta_get("post", *id, "active_price")?;
        on_saved(host, &json!({"id": id, "type": "product"}))?;
        if host.meta_get("post", *id, "active_price")? != before {
            changed += 1;
        }
    }
    Ok(format!("{} scheduled products checked, {changed} changed", ids.len()))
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

/// products.save: one call creates or updates a product with its meta and terms.
pub fn save(host: &Host, input: &Json) -> PResult<Json> {
    let base = crate::catalog::base_currency(host);
    let mut post = json!({"type": "product", "meta": {}, "terms": {}});
    if let Some(id) = input["id"].as_i64() {
        post["id"] = json!(id);
    } else if input["title"].as_str().map(|t| t.trim().is_empty()).unwrap_or(true) {
        return Err("a new product needs a title".into());
    }
    for k in ["title", "slug", "content", "excerpt", "menu_order", "date"] {
        if !input[k].is_null() {
            post[k] = input[k].clone();
        }
    }
    post["status"] = input["status"].clone();
    if post["status"].is_null() && input["id"].is_null() {
        post["status"] = json!("publish");
    }
    let ptype = input["type"].as_str().or(input["product_type"].as_str());
    if let Some(t) = ptype {
        if !["simple", "external", "variable", "grouped"].contains(&t) {
            return Err(format!("unknown product type '{t}'"));
        }
        post["meta"]["product_type"] = json!(t);
    }
    for k in ["price", "sale_price"] {
        if let Some(m) = money_input(&input[k], &base) {
            post["meta"][k] = m;
        }
    }
    for k in ["sale_from", "sale_to", "sku", "stock_status", "backorders", "catalog_visibility", "product_url", "button_text", "tax_status", "tax_class"] {
        if !input[k].is_null() {
            post["meta"][k] = input[k].clone();
        }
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
    for k in ["manage_stock", "featured", "reviews_allowed", "virtual"] {
        if let Some(b) = input[k].as_bool() {
            post["meta"][k] = json!(b);
        }
    }
    if let Some(s) = input["stock"].as_i64() {
        post["meta"]["stock"] = json!(s);
    }
    for k in ["upsell_ids", "cross_sell_ids", "gallery"] {
        if input[k].is_array() {
            post["meta"][k] = input[k].clone();
        }
    }
    if let Some(img) = input["image_id"].as_i64() {
        post["meta"]["thumbnail_id"] = json!(img);
    }
    if let Some(st) = input["stock_status"].as_str() {
        if !["instock", "outofstock", "onbackorder"].contains(&st) {
            return Err(format!("unknown stock status '{st}'"));
        }
    }
    if let Some(v) = input["catalog_visibility"].as_str() {
        if !["visible", "catalog", "search", "hidden"].contains(&v) {
            return Err(format!("unknown catalog visibility '{v}'"));
        }
    }
    for (key, tax) in [("categories", "product_cat"), ("tags", "product_tag"), ("brands", "product_brand")] {
        if !input[key].is_null() {
            post["terms"][tax] = input[key].clone();
        }
    }
    // Global attributes: {pa_color: ["Red"]} -> terms + the attributes list (visible, used for variations: no).
    if let Some(attrs) = input["attributes"].as_object() {
        let mut list = Vec::new();
        for (tax, vals) in attrs {
            if !tax.starts_with("pa_") {
                return Err(format!("attribute '{tax}' must be a global attribute (pa_...)"));
            }
            post["terms"][tax] = vals.clone();
            list.push(json!({"taxonomy": tax, "visible": true, "variation": false}));
        }
        post["meta"]["attributes"] = json!(list);
    }
    // Attributes used for variations: ["pa_color", "pa_size"].
    if let Some(axes) = input["variation_attributes"].as_array() {
        let keys: Vec<&str> = axes.iter().filter_map(|a| a.as_str()).collect();
        let mut list = post["meta"]["attributes"].as_array().cloned().unwrap_or_else(|| {
            input["id"].as_i64().and_then(|id| host.meta_get("post", id, "attributes").ok()).and_then(|v| v.as_array().cloned()).unwrap_or_default()
        });
        for a in list.iter_mut() {
            let on = a["taxonomy"].as_str().map(|t| keys.contains(&t)).unwrap_or(false);
            a["variation"] = json!(on);
        }
        post["meta"]["attributes"] = json!(list);
    }
    // Attributes kept off the product page ("Visible on the product page" unchecked): ["pa_size"].
    // Their terms still count for filters and archives.
    if let Some(hidden) = input["hidden_attributes"].as_array() {
        let keys: Vec<&str> = hidden.iter().filter_map(|a| a.as_str()).collect();
        let mut list = post["meta"]["attributes"].as_array().cloned().unwrap_or_else(|| {
            input["id"].as_i64().and_then(|id| host.meta_get("post", id, "attributes").ok()).and_then(|v| v.as_array().cloned()).unwrap_or_default()
        });
        for a in list.iter_mut() {
            let off = a["taxonomy"].as_str().map(|t| keys.contains(&t)).unwrap_or(false);
            a["visible"] = json!(!off);
        }
        post["meta"]["attributes"] = json!(list);
    }
    if input["default_attributes"].is_object() {
        post["meta"]["default_attributes"] = input["default_attributes"].clone();
    }
    if let Some(kids) = input["children"].as_array() {
        post["meta"]["children"] = json!(kids.iter().filter_map(|k| k.as_i64()).collect::<Vec<_>>());
    }
    if let Some(b) = input["downloadable"].as_bool() {
        post["meta"]["downloadable"] = json!(b);
    }
    if let Some(list) = input["downloads"].as_array() {
        post["meta"]["downloads"] = crate::downloads::clean_downloads(host, list)?;
    }
    for k in ["download_limit", "download_expiry"] {
        if let Some(n) = input[k].as_i64() {
            post["meta"][k] = json!(n);
        }
    }
    if let Some(b) = input["sold_individually"].as_bool() {
        post["meta"]["sold_individually"] = json!(b);
    }
    let id = host.post_save(&post)?;
    let saved = host.post_get(id)?.unwrap_or(Json::Null);
    Ok(json!({"id": id, "url": saved["url"].as_str().unwrap_or("")}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schedule() {
        assert!(sale_running(None, None, "2026-10-27 10:00:00"));
        assert!(sale_running(Some("2026-10-01 00:00:00"), Some("2026-11-01 00:00:00"), "2026-10-27 10:00:00"));
        assert!(!sale_running(Some("2026-11-01 00:00:00"), None, "2026-10-27 10:00:00"));
        assert!(!sale_running(None, Some("2026-10-01 00:00:00"), "2026-10-27 10:00:00"));
    }

    #[test]
    fn active() {
        let m = json!({"price": {"amount": "20.00", "currency": "EUR"}, "sale_price": {"amount": "15.00", "currency": "EUR"}});
        let (a, s) = active_price(&m, "2026-10-27 10:00:00");
        assert_eq!(a.unwrap().amount().to_string(), "15.00");
        assert!(s);
        let m2 = json!({"price": {"amount": "20.00", "currency": "EUR"}, "sale_price": {"amount": "25.00", "currency": "EUR"}});
        assert!(!active_price(&m2, "2026-10-27 10:00:00").1);
        let m3 = json!({"price": {"amount": "20.00", "currency": "EUR"}, "sale_price": {"amount": "15.00", "currency": "EUR"}, "sale_to": "2026-10-01 00:00:00"});
        let (a3, s3) = active_price(&m3, "2026-10-27 10:00:00");
        assert_eq!(a3.unwrap().amount().to_string(), "20.00");
        assert!(!s3);
    }
}
