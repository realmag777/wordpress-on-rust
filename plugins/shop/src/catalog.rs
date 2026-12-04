//! Products as the front and MCP see them: prices through the core price pipeline,
//! stock state, attributes, sorting and the catalog query (WooCommerce's catalog rules).

use wprust_sdk::prelude::*;

pub const ORDERBY: &[&str] = &["menu_order", "popularity", "rating", "date", "price", "price-desc"];

pub fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#039;")
}

pub fn setting_i64(host: &Host, key: &str, def: i64) -> i64 {
    host.setting("shop_products", key).ok().and_then(|v| v.as_i64()).unwrap_or(def)
}

pub fn setting_str(host: &Host, key: &str, def: &str) -> String {
    host.setting("shop_products", key).ok().and_then(|v| v.as_str().map(String::from)).filter(|s| !s.is_empty()).unwrap_or_else(|| def.to_string())
}

pub fn base_currency(host: &Host) -> String {
    host.site().ok().and_then(|s| s["base_currency"].as_str().map(String::from)).unwrap_or_else(|| "EUR".into())
}

/// Display currency of the request (template/shortcode ctx), else the base currency.
pub fn currency_of(host: &Host, ctx: &Json) -> String {
    ctx["currency"].as_str().filter(|c| c.len() == 3).map(String::from).unwrap_or_else(|| base_currency(host))
}

/// The core order spec of a WooCommerce sorting option.
pub fn order_spec(orderby: &str) -> &'static str {
    match orderby {
        "popularity" => "meta.total_sales_desc",
        "rating" => "meta.average_rating_desc",
        "date" => "date_desc",
        "price" => "meta.active_price_asc",
        "price-desc" => "meta.active_price_desc",
        "rand" => "rand",
        _ => "menu_order_asc",
    }
}

pub fn product_type(item: &Json) -> String {
    item["meta"]["product_type"].as_str().filter(|t| !t.is_empty()).unwrap_or("simple").to_string()
}

pub fn in_stock(item: &Json) -> bool {
    let m = &item["meta"];
    if m["manage_stock"].as_bool().unwrap_or(false) {
        if let Some(s) = m["stock"].as_i64() {
            return s > 0 || m["backorders"].as_str().map(|b| b != "no").unwrap_or(false);
        }
    }
    m["stock_status"].as_str() != Some("outofstock")
}

pub fn has_price(item: &Json) -> bool {
    let key = if matches!(item["meta"]["product_type"].as_str(), Some("variable") | Some("grouped")) { "min_price" } else { "price" };
    item["meta"][key]["amount"].as_str().map(|a| !a.is_empty()).unwrap_or(false)
        || (key == "price" && item["meta"]["sale_price"]["amount"].as_str().map(|a| !a.is_empty()).unwrap_or(false))
}

/// Price of a product in a currency: (shown price, regular price), both formatted.
pub fn prices(host: &Host, id: i64, currency: &str) -> PResult<Option<(String, Option<String>)>> {
    let base = base_currency(host);
    let cur = Currency::parse(&base).map_err(|e| e.to_string())?;
    let ctx = PriceContext { product_id: id, quantity: 1, price: Money::zero(cur), regular: None, target_currency: currency.to_string(), display: None, notes: Default::default(), user_id: None };
    let r = host.price(&ctx)?;
    if r.price.is_zero() && r.regular.map(|g| g.is_zero()).unwrap_or(true) {
        return Ok(None);
    }
    let shown = r.display.clone().unwrap_or_default();
    let regular = match r.regular {
        Some(g) if g.checked_cmp(&r.price).map(|o| o.is_gt()).unwrap_or(false) => Some(host.call("money.format", &json!({"money": g}))?.as_str().unwrap_or("").to_string()),
        _ => None,
    };
    Ok(Some((shown, regular)))
}

/// The price block of WooCommerce: `<del>regular</del> <ins>sale</ins>` or one amount.
pub fn price_html(host: &Host, item: &Json, currency: &str) -> PResult<String> {
    let id = item["id"].as_i64().unwrap_or(0);
    if !has_price(item) {
        return Ok(String::new());
    }
    // Variable / grouped: "min – max" from the cheapest and the dearest part (WooCommerce wc_format_price_range).
    if matches!(item["meta"]["product_type"].as_str(), Some("variable") | Some("grouped")) {
        let ids: Vec<i64> = item["meta"]["price_range_ids"].as_array().cloned().unwrap_or_default().iter().filter_map(|x| x.as_i64()).collect();
        if let [lo, hi] = ids[..] {
            if lo != hi {
                let a = prices(host, lo, currency)?.map(|p| p.0).unwrap_or_default();
                let b = prices(host, hi, currency)?.map(|p| p.0).unwrap_or_default();
                if a != b {
                    return Ok(format!("<span class=\"price\"><span class=\"amount\">{}</span> <span aria-hidden=\"true\">&ndash;</span> <span class=\"screen-reader-text\">Price range: {} through {}</span><span class=\"amount\">{}</span></span>", esc(&a), esc(&a), esc(&b), esc(&b)));
                }
            }
            return price_html(host, &json!({"id": lo, "meta": {"price": {"amount": "1"}}}), currency);
        }
        return Ok(String::new());
    }
    Ok(match prices(host, id, currency)? {
        None => String::new(),
        Some((shown, Some(regular))) => format!(
            "<span class=\"price\"><del aria-hidden=\"true\"><span class=\"amount\">{}</span></del> <span class=\"screen-reader-text\">Original price was: {}.</span><ins aria-hidden=\"true\"><span class=\"amount\">{}</span></ins><span class=\"screen-reader-text\">Current price is: {}.</span></span>",
            esc(&regular),
            esc(&regular),
            esc(&shown),
            esc(&shown)
        ),
        Some((shown, None)) => format!("<span class=\"price\"><span class=\"amount\">{}</span></span>", esc(&shown)),
    } + &crate::tax::suffix(host))
}

/// Visible attributes of a product as [{label, values}] plus weight and dimensions
/// (the "Additional information" tab).
pub fn attributes_table(host: &Host, item: &Json) -> Vec<Json> {
    let mut rows = Vec::new();
    let m = &item["meta"];
    let wu = setting_str(host, "weight_unit", "kg");
    let du = setting_str(host, "dimension_unit", "cm");
    let num = |k: &str| m[k].as_str().map(String::from).or_else(|| m[k].as_f64().map(|f| f.to_string())).filter(|v| !v.is_empty() && v != "0");
    if let Some(w) = num("weight") {
        rows.push(json!({"label": "Weight", "values": [format!("{w} {wu}")]}));
    }
    let dims: Vec<String> = ["length", "width", "height"].iter().filter_map(|k| num(k)).collect();
    if dims.len() == 3 {
        rows.push(json!({"label": "Dimensions", "values": [format!("{} {du}", dims.join(" × "))]}));
    }
    let attrs = m["attributes"].as_array().cloned().unwrap_or_default();
    for a in attrs {
        if !a["visible"].as_bool().unwrap_or(true) {
            continue;
        }
        if let Some(tax) = a["taxonomy"].as_str() {
            let names: Vec<Json> = item["terms"][tax].as_array().cloned().unwrap_or_default().iter().map(|t| json!({"name": t["name"], "url": t["url"]})).collect();
            if names.is_empty() {
                continue;
            }
            let label = a["label"].as_str().map(String::from).unwrap_or_else(|| tax.trim_start_matches("pa_").replace('_', " "));
            rows.push(json!({"label": label, "terms": names, "values": names.iter().map(|n| n["name"].clone()).collect::<Vec<_>>()}));
        } else if let Some(name) = a["name"].as_str() {
            rows.push(json!({"label": name, "values": a["values"]}));
        }
    }
    rows
}

/// Public view of a product (MCP catalog tools): no stock quantities, no internal meta.
pub fn public_json(host: &Host, item: &Json, currency: &str) -> Json {
    let names = |tax: &str| -> Vec<Json> { item["terms"][tax].as_array().cloned().unwrap_or_default().iter().map(|t| t["name"].clone()).collect() };
    let id = item["id"].as_i64().unwrap_or(0);
    let (price, regular) = if has_price(item) { prices(host, id, currency).ok().flatten().unwrap_or_default() } else { (String::new(), None) };
    let attributes: Vec<Json> = item["terms"]
        .as_object()
        .map(|o| o.iter().filter(|(k, _)| k.starts_with("pa_")).map(|(k, v)| json!({"name": k, "values": v.as_array().cloned().unwrap_or_default().iter().map(|t| t["name"].clone()).collect::<Vec<_>>()})).collect())
        .unwrap_or_default();
    let ptype = product_type(item);
    json!({
        "id": id,
        "title": item["title_raw"],
        "url": item["url"],
        "sku": item["meta"]["sku"].as_str().unwrap_or(""),
        "type": ptype,
        "price": price,
        "regular_price": regular.clone().unwrap_or_default(),
        "currency": currency,
        "on_sale": regular.is_some(),
        "in_stock": in_stock(item),
        "excerpt": crate::strip_tags(item["excerpt_raw"].as_str().unwrap_or("")),
        "image": item["thumbnail"]["url"].as_str().unwrap_or(""),
        "rating": item["meta"]["average_rating"].as_f64().or_else(|| item["meta"]["average_rating"].as_str().and_then(|s| s.parse().ok())).unwrap_or(0.0),
        "review_count": item["meta"]["review_count"].as_i64().unwrap_or(0),
        "categories": names("product_cat"),
        "brands": names("product_brand"),
        "attributes": attributes,
        "buy_url": if ptype == "external" { item["meta"]["product_url"].as_str().unwrap_or("").to_string() } else { item["url"].as_str().unwrap_or("").to_string() },
    })
}

/// Catalog visibility (WooCommerce): hidden products are never listed; "search only" ones
/// only in search results, "catalog only" ones never in search.
pub fn visibility_filter(search: bool) -> Json {
    let hidden = if search { json!(["hidden", "catalog"]) } else { json!(["hidden", "search"]) };
    json!({"key": "catalog_visibility", "op": "not_in", "value": hidden})
}

/// A product query from the catalog.filter input (public tool and [products] shortcode).
pub fn filter_spec(host: &Host, input: &Json, limit: u64) -> Json {
    let page = input["page"].as_u64().unwrap_or(1).clamp(1, 1000);
    let orderby = input["orderby"].as_str().unwrap_or("menu_order");
    let search = input["q"].as_str().filter(|q| !q.is_empty());
    let mut meta = vec![visibility_filter(search.is_some())];
    let mut tax = Vec::new();
    for (key, t) in [("category", "product_cat"), ("brand", "product_brand"), ("tag", "product_tag")] {
        if let Some(v) = input[key].as_str().filter(|v| !v.is_empty()) {
            tax.push(json!({"taxonomy": t, "terms": v.split(',').map(str::trim).collect::<Vec<_>>(), "include_children": true}));
        }
    }
    if let Some(attrs) = input["attributes"].as_object() {
        for (t, vals) in attrs.iter().filter(|(t, _)| t.starts_with("pa_")) {
            tax.push(json!({"taxonomy": t, "terms": vals}));
        }
    }
    let base = base_currency(host);
    let money = |v: f64| json!({"amount": format!("{v:.2}"), "currency": base});
    if let Some(min) = input["min_price"].as_f64() {
        meta.push(json!({"key": "active_price", "op": "gte", "value": money(min)}));
    }
    if let Some(max) = input["max_price"].as_f64() {
        meta.push(json!({"key": "active_price", "op": "lte", "value": money(max)}));
    }
    for k in ["on_sale", "featured"] {
        if input[k].as_bool() == Some(true) {
            meta.push(json!({"key": k, "op": "eq", "value": true}));
        }
    }
    if input["in_stock"].as_bool() == Some(true) || host.setting("shop_products", "hide_out_of_stock").ok().and_then(|v| v.as_bool()).unwrap_or(false) {
        meta.push(json!({"key": "stock_status", "op": "ne", "value": "outofstock"}));
    }
    let mut spec = json!({"type": "product", "status": "publish", "order": order_spec(orderby), "limit": limit, "page": page, "meta": meta, "tax": tax});
    if let Some(q) = search {
        spec["search"] = json!(q);
    }
    if let Some(ids) = input["ids"].as_str().filter(|s| !s.is_empty()) {
        spec["ids"] = json!(ids.split(',').filter_map(|x| x.trim().parse::<i64>().ok()).collect::<Vec<_>>());
    }
    spec
}

pub fn run_query(host: &Host, spec: Json) -> PResult<wprust_sdk::types::query::QueryResult> {
    let s: QuerySpec = serde_json::from_value(spec).map_err(|e| format!("bad query: {e}"))?;
    host.query(&s)
}
