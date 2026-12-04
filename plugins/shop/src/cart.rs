//! The cart (stage 4): a session row per visitor (`bs_visitor` cookie of the core, created by the
//! first cart write) or per logged-in user, lines keyed by product + variation + attributes, WooCommerce
//! validation and notices, the cart page ([shop_cart]), the header count and the cleanup job.
//! Prices are never taken from the request: every view recomputes them through the core price
//! pipeline in the visitor's currency.

use crate::catalog::{self, esc};
use crate::variations;
use wprust_sdk::prelude::*;
use serde_json::Map;

pub const GUEST_SECONDS: i64 = 48 * 3600;
pub const USER_SECONDS: i64 = 7 * 24 * 3600;
pub const MAX_QTY: i64 = 9999;

// ---------------------------------------------------------------------------
// Time (UTC "YYYY-MM-DD HH:MM:SS", as the core stores datetimes)
// ---------------------------------------------------------------------------

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Adds seconds to a "YYYY-MM-DD HH:MM:SS" timestamp.
pub fn add_seconds(ts: &str, secs: i64) -> String {
    let p = |a: usize, b: usize| ts.get(a..b).and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
    let (y, mo, d, h, mi, s) = (p(0, 4), p(5, 7), p(8, 10), p(11, 13), p(14, 16), p(17, 19));
    let total = days_from_civil(y, mo, d) * 86400 + h * 3600 + mi * 60 + s + secs;
    let (days, rem) = (total.div_euclid(86400), total.rem_euclid(86400));
    let (y, mo, d) = civil_from_days(days);
    format!("{y:04}-{mo:02}-{d:02} {:02}:{:02}:{:02}", rem / 3600, rem % 3600 / 60, rem % 60)
}

// ---------------------------------------------------------------------------
// Sessions
// ---------------------------------------------------------------------------

/// Who owns the cart: a logged-in user, else the visitor cookie of the core.
#[derive(Debug, Clone, PartialEq)]
pub struct Owner {
    pub user_id: Option<i64>,
    pub visitor: Option<String>,
}

impl Owner {
    pub fn from_ctx(ctx: &Json) -> Owner {
        Owner { user_id: ctx["user_id"].as_i64().filter(|u| *u > 0), visitor: ctx["visitor"].as_str().map(String::from) }
    }
    pub fn from_request(req: &Request) -> Owner {
        Owner { user_id: req.user_id.filter(|u| *u > 0), visitor: req.visitor.clone() }
    }
    fn key(&self) -> Option<String> {
        match (self.user_id, &self.visitor) {
            (Some(u), _) => Some(format!("u:{u}")),
            (None, Some(v)) => Some(format!("v:{v}")),
            _ => None,
        }
    }
}

fn data_of(row: &Json) -> Json {
    match &row["data"] {
        Json::String(s) => serde_json::from_str(s).unwrap_or_else(|_| json!({})),
        Json::Object(_) => row["data"].clone(),
        _ => json!({}),
    }
}

fn read_row(host: &Host, key: &str) -> PResult<Option<Json>> {
    let now = crate::products::now_utc(host);
    Ok(host.table_select("sessions", &json!({"session_key": key, "expires_at": {"op": "gt", "value": now}}), None, Some(1))?.into_iter().next())
}

/// The session data of the owner (empty when there is none). A guest cart is merged into the
/// user's cart on the first request after login (same lines add up), then the guest row goes.
pub fn load(host: &Host, owner: &Owner) -> PResult<Json> {
    let Some(key) = owner.key() else { return Ok(json!({})) };
    let mut data = read_row(host, &key)?.map(|r| data_of(&r)).unwrap_or_else(|| json!({}));
    if let (Some(_), Some(v)) = (owner.user_id, &owner.visitor) {
        let gkey = format!("v:{v}");
        if let Some(g) = read_row(host, &gkey)? {
            let guest = data_of(&g);
            if guest["lines"].as_object().map(|l| !l.is_empty()).unwrap_or(false) {
                for (k, line) in guest["lines"].as_object().cloned().unwrap_or_default() {
                    let add = line["quantity"].as_i64().unwrap_or(0);
                    match data["lines"].get_mut(&k) {
                        Some(existing) => {
                            let q = existing["quantity"].as_i64().unwrap_or(0) + add;
                            existing["quantity"] = json!(q.min(MAX_QTY));
                        }
                        None => {
                            if !data["lines"].is_object() {
                                data["lines"] = json!({});
                            }
                            data["lines"][&k] = line;
                        }
                    }
                }
                save(host, owner, &data)?;
            }
            host.table_delete("sessions", &json!({"session_key": gkey}))?;
        }
    }
    Ok(data)
}

pub fn save(host: &Host, owner: &Owner, data: &Json) -> PResult<()> {
    let Some(key) = owner.key() else { return Err("no visitor session".into()) };
    let now = crate::products::now_utc(host);
    let expires = add_seconds(&now, if owner.user_id.is_some() { USER_SECONDS } else { GUEST_SECONDS });
    let row = json!({"data": data, "expires_at": expires, "updated_at": now});
    if host.table_update("sessions", &row, &json!({"session_key": key}))? == 0 {
        let mut r = row;
        r["session_key"] = json!(key);
        r["user_id"] = json!(owner.user_id);
        host.table_insert("sessions", &r)?;
    }
    Ok(())
}

/// Cron every 12 hours: expired sessions go (WooCommerce woocommerce_cleanup_sessions).
pub fn cleanup(host: &Host) -> PResult<String> {
    let n = host.table_delete("sessions", &json!({"expires_at": {"op": "lte", "value": crate::products::now_utc(host)}}))?;
    Ok(format!("{n} expired cart sessions deleted"))
}

pub fn notice(data: &mut Json, kind: &str, html: String) {
    if !data["notices"].is_array() {
        data["notices"] = json!([]);
    }
    if let Some(a) = data["notices"].as_array_mut() {
        a.push(json!({"type": kind, "html": html}));
        let len = a.len();
        if len > 10 {
            a.drain(0..len - 10);
        }
    }
}

// ---------------------------------------------------------------------------
// Lines
// ---------------------------------------------------------------------------

/// FNV-1a 64 of the canonical line identity (stable across builds, unlike the std hasher).
pub fn line_key(product_id: i64, variation_id: i64, attrs: &Map<String, Json>) -> String {
    let mut keys: Vec<&String> = attrs.keys().collect();
    keys.sort();
    let canon = format!("{product_id}|{variation_id}|{}", keys.iter().map(|k| format!("{k}={}", attrs[*k].as_str().unwrap_or(""))).collect::<Vec<_>>().join("&"));
    let mut h: u64 = 0xcbf29ce484222325;
    for b in canon.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

fn title(p: &Json) -> String {
    p["title_raw"].as_str().or(p["title"].as_str()).unwrap_or("").to_string()
}

/// Stock limit for a purchasable item: Some(n) when stock is managed without backorders.
fn stock_limit(item: &Json) -> Option<i64> {
    let m = &item["meta"];
    if m["manage_stock"].as_bool().unwrap_or(false) && !m["backorders"].as_str().map(|b| b != "no" && !b.is_empty()).unwrap_or(false) {
        return Some(m["stock"].as_i64().unwrap_or(0).max(0));
    }
    None
}

/// Validates one add-to-cart and writes it into `data` (WooCommerce messages). Ok(name) or Err(message).
pub fn add_line(host: &Host, data: &mut Json, product_id: i64, variation_id: i64, chosen: &Map<String, Json>, qty: i64) -> Result<String, String> {
    let Some(product) = host.post_get(product_id).map_err(|e| e.to_string())?.filter(|p| p["type"].as_str() == Some("product") && p["status"].as_str() == Some("publish")) else {
        return Err("Sorry, this product cannot be purchased.".into());
    };
    let ptype = catalog::product_type(&product);
    let (item, attrs, vid) = match ptype.as_str() {
        "simple" => (product.clone(), Map::new(), 0),
        "variable" => {
            let axes = variations::axes(host, &product);
            // Every axis needs a valid value; a variation id must belong to the product.
            let mut attrs = Map::new();
            let mut missing = Vec::new();
            for a in &axes {
                let v = chosen.get(&a.key).and_then(|x| x.as_str()).unwrap_or("");
                if v.is_empty() {
                    missing.push(a.label.clone());
                } else if !a.options.iter().any(|(s, _)| s == v) {
                    return Err(format!("Invalid value posted for {}", a.label));
                }
                attrs.insert(a.key.clone(), json!(v));
            }
            if !missing.is_empty() {
                return Err(format!("{} {} required", missing.join(", "), if missing.len() == 1 { "is a" } else { "are" }).replace("is a required", "is a required field").replace("are required", "are required fields"));
            }
            let vars = variations::list(host, product_id, true).map_err(|e| e.to_string())?;
            let found = if variation_id > 0 { vars.into_iter().find(|v| v["id"].as_i64() == Some(variation_id)) } else { vars.into_iter().find(|v| v["meta"]["variation_attributes"].as_object().map(|va| variations::matches(va, &attrs)).unwrap_or(false)) };
            let Some(v) = found else { return Err("Please choose product options&hellip;".into()) };
            if !v["meta"]["variation_attributes"].as_object().map(|va| variations::matches(va, &attrs)).unwrap_or(false) {
                return Err("Please choose product options&hellip;".into());
            }
            let vid = v["id"].as_i64().unwrap_or(0);
            (v, attrs, vid)
        }
        "external" | "grouped" => return Err(format!("Sorry, &quot;{}&quot; cannot be purchased.", esc(&title(&product)))),
        _ => return Err("Sorry, this product cannot be purchased.".into()),
    };
    let name = if vid > 0 { title(&item) } else { title(&product) };
    if !catalog::has_price(&item) {
        return Err(format!("Sorry, &quot;{}&quot; cannot be purchased.", esc(&name)));
    }
    if variations::stock_status(&item, catalog::setting_i64(host, "no_stock_amount", 0)) == "outofstock" {
        return Err(format!("You cannot add &quot;{}&quot; to the cart because the product is out of stock.", esc(&name)));
    }
    let key = line_key(product_id, vid, &attrs);
    if !data["lines"].is_object() {
        data["lines"] = json!({});
    }
    let in_cart = data["lines"][&key]["quantity"].as_i64().unwrap_or(0);
    if product["meta"]["sold_individually"].as_bool().unwrap_or(false) {
        if in_cart > 0 {
            return Err(format!("You cannot add another &quot;{}&quot; to your cart.", esc(&name)));
        }
    }
    let qty = if product["meta"]["sold_individually"].as_bool().unwrap_or(false) { 1 } else { qty.clamp(1, MAX_QTY) };
    if let Some(limit) = stock_limit(&item) {
        // The same item can sit in several lines only for different attributes: count them all.
        let others: i64 = data["lines"].as_object().map(|l| l.values().filter(|x| x["product_id"].as_i64() == Some(product_id) && x["variation_id"].as_i64().unwrap_or(0) == vid).map(|x| x["quantity"].as_i64().unwrap_or(0)).sum()).unwrap_or(0);
        if others + qty > limit {
            return Err(if others > 0 {
                format!("You cannot add that amount to the cart &mdash; we have {limit} in stock and you already have {others} in your cart.")
            } else {
                format!("You cannot add that amount of &quot;{}&quot; to the cart because there is not enough stock ({limit} remaining).", esc(&name))
            });
        }
    }
    data["lines"][&key] = json!({"product_id": product_id, "variation_id": vid, "attributes": attrs, "quantity": (in_cart + qty).min(MAX_QTY)});
    Ok(name)
}

/// One computed cart line for templates and the cart page.
#[derive(Debug, Clone)]
pub struct Line {
    pub key: String,
    pub product: Json,
    pub item: Json,
    pub quantity: i64,
    pub unit: Money,
    pub total: Money,
    pub unit_html: String,
    pub total_html: String,
    pub attrs_label: String,
    pub max_qty: i64,
    pub sold_individually: bool,
}

fn fmt(host: &Host, m: &Money) -> String {
    host.call("money.format", &json!({"money": m})).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_else(|| m.to_string())
}

/// Unit price of an item in a currency through the core pipeline (rounded, converted).
pub fn unit_price(host: &Host, item_id: i64, currency: &str) -> PResult<Option<Money>> {
    let base = Currency::parse(&catalog::base_currency(host)).map_err(|e| e.to_string())?;
    // context = cart: the display-only tax stage leaves the price as entered.
    let mut notes = serde_json::Map::new();
    notes.insert("context".into(), json!("cart"));
    let ctx = PriceContext { product_id: item_id, quantity: 1, price: Money::zero(base), regular: None, target_currency: currency.to_string(), display: None, notes, user_id: None };
    let r = host.price(&ctx)?;
    Ok(if r.price.is_zero() && r.regular.map(|g| g.is_zero()).unwrap_or(true) { None } else { Some(r.price) })
}

/// Lines of the cart with prices in `currency`. Lines whose product is gone or no longer
/// purchasable are dropped (WooCommerce removes them with a notice).
pub fn lines(host: &Host, data: &mut Json, currency: &str) -> PResult<(Vec<Line>, Vec<String>)> {
    let mut out = Vec::new();
    let mut dropped = Vec::new();
    let mut keep = Map::new();
    for (key, l) in data["lines"].as_object().cloned().unwrap_or_default() {
        let pid = l["product_id"].as_i64().unwrap_or(0);
        let vid = l["variation_id"].as_i64().unwrap_or(0);
        let Some(product) = host.post_get(pid)?.filter(|p| p["status"].as_str() == Some("publish")) else {
            dropped.push("A product".to_string());
            continue;
        };
        let item = if vid > 0 { host.post_get(vid)?.filter(|v| v["status"].as_str() == Some("publish") && v["parent_id"].as_i64() == Some(pid)) } else { Some(product.clone()) };
        let Some(item) = item else {
            dropped.push(title(&product));
            continue;
        };
        let Some(unit) = unit_price(host, if vid > 0 { vid } else { pid }, currency)? else {
            dropped.push(title(&item));
            continue;
        };
        let qty = l["quantity"].as_i64().unwrap_or(1).clamp(1, MAX_QTY);
        let total = unit.times(qty).map_err(|e| e.to_string())?;
        let axes = variations::axes(host, &product);
        let attrs_label = axes
            .iter()
            .filter_map(|a| {
                let v = l["attributes"][&a.key].as_str()?;
                let name = a.options.iter().find(|(s, _)| s == v).map(|(_, n)| n.clone()).unwrap_or_else(|| v.to_string());
                Some(format!("{}: {name}", a.label))
            })
            .collect::<Vec<_>>()
            .join(", ");
        let sold_individually = product["meta"]["sold_individually"].as_bool().unwrap_or(false);
        let max_qty = if sold_individually { 1 } else { stock_limit(&item).unwrap_or(MAX_QTY).clamp(1, MAX_QTY) };
        keep.insert(key.clone(), l.clone());
        out.push(Line { unit_html: fmt(host, &unit), total_html: fmt(host, &total), key, product, item, quantity: qty, unit, total, attrs_label, max_qty, sold_individually });
    }
    data["lines"] = Json::Object(keep);
    out.sort_by(|a, b| a.key.cmp(&b.key));
    Ok((out, dropped))
}

pub fn count(data: &Json) -> i64 {
    data["lines"].as_object().map(|l| l.values().map(|x| x["quantity"].as_i64().unwrap_or(0)).sum()).unwrap_or(0)
}

/// Subtotal of lines (all in one currency).
pub fn subtotal(lines: &[Line], currency: &str) -> PResult<Money> {
    let cur = Currency::parse(currency).map_err(|e| e.to_string())?;
    Money::sum(cur, lines.iter().map(|l| &l.total)).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// Routes
// ---------------------------------------------------------------------------

fn redirect(to: &str) -> Response {
    let mut r = Response::text(303, "");
    r.headers.insert("location".into(), to.to_string());
    r
}

fn added_notice(host: &Host, names: &[String]) -> String {
    let list = names.iter().map(|n| format!("&ldquo;{}&rdquo;", esc(n))).collect::<Vec<_>>().join(", ");
    let verb = if names.len() > 1 { "have been added to your cart." } else { "has been added to your cart." };
    format!("<a href=\"{}\" class=\"button wc-forward\">View cart</a> {list} {verb}", esc(&crate::shop_url(host, "cart")))
}

/// POST /shop/cart/add — product_id, variation_id, quantity, attribute_<key>, quantity[<child>] (grouped).
pub fn route_add(host: &Host, req: Request) -> PResult<Response> {
    let owner = Owner::from_request(&req);
    let input = &req.input;
    let pid = input["product_id"].as_i64().or_else(|| input["add-to-cart"].as_str().and_then(|s| s.parse().ok())).unwrap_or(0);
    let ajax = input["ajax"].as_str() == Some("1");
    let mut data = load(host, &owner)?;
    let product = host.post_get(pid)?;
    let back = product.as_ref().and_then(|p| p["url"].as_str().map(String::from)).unwrap_or_else(|| crate::shop_url(host, "shop"));
    let mut names = Vec::new();
    let mut errors = Vec::new();
    if product.as_ref().map(|p| catalog::product_type(p) == "grouped").unwrap_or(false) {
        // Grouped: quantity[<child id>] for each child the buyer filled in.
        let kids: Vec<i64> = product.as_ref().map(|p| p["meta"]["children"].as_array().cloned().unwrap_or_default().iter().filter_map(|x| x.as_i64()).collect()).unwrap_or_default();
        for (k, v) in input.as_object().cloned().unwrap_or_default() {
            let Some(child) = k.strip_prefix("quantity[").and_then(|s| s.strip_suffix(']')).and_then(|s| s.parse::<i64>().ok()) else { continue };
            let q = v.as_str().and_then(|s| s.trim().parse::<i64>().ok()).unwrap_or(0);
            if q <= 0 || !kids.contains(&child) {
                continue;
            }
            match add_line(host, &mut data, child, 0, &Map::new(), q) {
                Ok(n) => names.push(n),
                Err(e) => errors.push(e),
            }
        }
        if names.is_empty() && errors.is_empty() {
            errors.push("Please choose the quantity of items you wish to add to your cart&hellip;".into());
        }
    } else {
        let qty = input["quantity"].as_i64().or_else(|| input["quantity"].as_str().and_then(|s| s.trim().parse().ok())).unwrap_or(1);
        if qty < 1 {
            errors.push("Please choose a quantity of at least 1.".into());
        } else {
            let mut chosen = Map::new();
            for (k, v) in input.as_object().cloned().unwrap_or_default() {
                if let Some(a) = k.strip_prefix("attribute_") {
                    chosen.insert(a.to_string(), json!(v.as_str().unwrap_or("")));
                }
            }
            match add_line(host, &mut data, pid, input["variation_id"].as_i64().unwrap_or(0), &chosen, qty) {
                Ok(n) => names.push(n),
                Err(e) => errors.push(e),
            }
        }
    }
    if ajax {
        // Archive "Add to cart" without a page load: notices are not stored.
        if !names.is_empty() {
            save(host, &owner, &data)?;
        }
        let html = if names.is_empty() { errors.join(" ") } else { added_notice(host, &names) };
        return Ok(Response::json(&json!({"ok": errors.is_empty(), "count": count(&data), "message": html, "cart_url": crate::shop_url(host, "cart")})));
    }
    if !names.is_empty() {
        notice(&mut data, "success", added_notice(host, &names));
    }
    for e in errors {
        notice(&mut data, "error", e);
    }
    save(host, &owner, &data)?;
    let to_cart = !names.is_empty() && host.setting("shop_products", "cart_redirect_after_add").ok().and_then(|v| v.as_bool()).unwrap_or(false);
    Ok(redirect(&if to_cart { crate::shop_url(host, "cart") } else { back }))
}

/// POST /shop/cart/update — cart[<key>][qty] for each line; `remove` = a line key (the × button).
pub fn route_update(host: &Host, req: Request) -> PResult<Response> {
    let owner = Owner::from_request(&req);
    let input = &req.input;
    let mut data = load(host, &owner)?;
    let cart_url = crate::shop_url(host, "cart");
    if let Some(key) = input["remove"].as_str().filter(|k| !k.is_empty()) {
        remove(host, &mut data, key);
        save(host, &owner, &data)?;
        return Ok(redirect(&cart_url));
    }
    let mut changed = false;
    let currency = data["currency"].as_str().map(String::from).unwrap_or_else(|| catalog::base_currency(host));
    let (current, _) = lines(host, &mut data, &currency)?;
    for (k, v) in input.as_object().cloned().unwrap_or_default() {
        let Some(key) = k.strip_prefix("cart[").and_then(|s| s.strip_suffix("][qty]")) else { continue };
        let Some(q) = v.as_str().and_then(|s| s.trim().parse::<i64>().ok()).or_else(|| v.as_i64()) else { continue };
        let Some(line) = current.iter().find(|l| l.key == key) else { continue };
        if q <= 0 {
            remove(host, &mut data, key);
            changed = true;
            continue;
        }
        if q == line.quantity {
            continue;
        }
        let name = title(&line.item);
        if line.sold_individually && q > 1 {
            notice(&mut data, "error", format!("You can only have 1 {} in your cart.", esc(&name)));
            continue;
        }
        if q > line.max_qty {
            notice(&mut data, "error", format!("You cannot add that amount of &quot;{}&quot; to the cart because there is not enough stock ({} remaining).", esc(&name), line.max_qty));
            continue;
        }
        data["lines"][key]["quantity"] = json!(q.min(MAX_QTY));
        changed = true;
    }
    if changed {
        notice(&mut data, "success", "Cart updated.".into());
    }
    save(host, &owner, &data)?;
    Ok(redirect(&cart_url))
}

fn remove(host: &Host, data: &mut Json, key: &str) {
    let Some(line) = data["lines"].get(key).cloned().filter(|l| !l.is_null()) else { return };
    if let Some(l) = data["lines"].as_object_mut() {
        l.remove(key);
    }
    data["removed"] = json!({key: line});
    let pid = line["variation_id"].as_i64().filter(|v| *v > 0).or(line["product_id"].as_i64()).unwrap_or(0);
    let name = host.post_get(pid).ok().flatten().map(|p| title(&p)).unwrap_or_else(|| "Item".into());
    notice(
        data,
        "success",
        format!(
            "&ldquo;{}&rdquo; removed. <form method=\"post\" action=\"{}\" class=\"restore-item-form\"><input type=\"hidden\" name=\"key\" value=\"{}\"><button type=\"submit\" class=\"restore-item button-link\">Undo?</button></form>",
            esc(&name),
            esc(&crate::shop_url(host, "cart_undo")),
            esc(key)
        ),
    );
}

/// POST /shop/cart/undo — puts the last removed line back.
pub fn route_undo(host: &Host, req: Request) -> PResult<Response> {
    let owner = Owner::from_request(&req);
    let mut data = load(host, &owner)?;
    let key = req.input["key"].as_str().unwrap_or("").to_string();
    if let Some(line) = data["removed"].get(&key).cloned().filter(|l| !l.is_null()) {
        if !data["lines"].is_object() {
            data["lines"] = json!({});
        }
        data["lines"][&key] = line;
        data["removed"] = json!({});
    }
    save(host, &owner, &data)?;
    Ok(redirect(&crate::shop_url(host, "cart")))
}

/// GET /shop/cart/fragment — the header count after an ajax add (no-store, never cached).
pub fn route_fragment(host: &Host, req: Request) -> PResult<Response> {
    let owner = Owner::from_request(&req);
    let data = load(host, &owner)?;
    Ok(Response::json(&json!({"count": count(&data)})))
}

// ---------------------------------------------------------------------------
// Templates and the cart page
// ---------------------------------------------------------------------------

/// Flash notices of the owner, shown once (WooCommerce wc_print_notices).
pub fn take_notices(host: &Host, owner: &Owner) -> PResult<String> {
    if owner.key().is_none() {
        return Ok(String::new());
    }
    let mut data = load(host, owner)?;
    let list = data["notices"].as_array().cloned().unwrap_or_default();
    if list.is_empty() {
        return Ok(String::new());
    }
    data["notices"] = json!([]);
    save(host, owner, &data)?;
    let mut html = String::from("<div class=\"woocommerce-notices-wrapper\">");
    for n in list {
        let (class, role) = match n["type"].as_str() {
            Some("error") => ("woocommerce-error", "alert"),
            Some("info") => ("woocommerce-info", "status"),
            _ => ("woocommerce-message", "alert"),
        };
        html.push_str(&format!("<div class=\"{class}\" role=\"{role}\">{}</div>", n["html"].as_str().unwrap_or("")));
    }
    html.push_str("</div>");
    Ok(html)
}

/// Coupon rows of the totals table, each with its Remove button (WooCommerce cart-totals.php).
pub fn coupon_rows(host: &Host, tot: &crate::totals::Totals, from: &str) -> String {
    tot.coupons
        .iter()
        .map(|c| {
            let code = c.coupon["title_raw"].as_str().unwrap_or(&c.code).to_string();
            let slug: String = crate::coupons::normalize(&code).chars().map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' }).collect();
            format!(
                "<tr class=\"cart-discount coupon-{slug}\"><th>Coupon: {n}</th><td data-title=\"Coupon: {n}\">&minus;<span class=\"amount\">{a}</span> <form method=\"post\" action=\"{u}\" class=\"remove-coupon-form\"><input type=\"hidden\" name=\"remove_coupon\" value=\"{n}\"><input type=\"hidden\" name=\"from\" value=\"{from}\"><button type=\"submit\" class=\"woocommerce-remove-coupon button-link\">[Remove]</button></form></td></tr>",
                n = esc(&code),
                a = esc(&fmt(host, &c.amount)),
                u = esc(&crate::shop_url(host, "cart_coupon")),
            )
        })
        .collect()
}

/// The shipping row of the totals (WooCommerce cart-shipping.php): rates as radio buttons, the
/// destination and, on the cart, the calculator. Without JS the choice is sent with "Update".
pub fn shipping_row(host: &Host, tot: &crate::totals::Totals, data: &Json, from: &str) -> String {
    if !tot.needs_shipping {
        return String::new();
    }
    let dest = crate::shipping::destination(host, data);
    let country = crate::checkout::COUNTRIES.iter().find(|(c, _)| *c == dest.country).map(|(_, n)| n.to_string()).unwrap_or_else(|| dest.country.clone());
    let chosen = tot.shipping.as_ref().map(|r| r.id.clone()).unwrap_or_default();
    let options: String = tot
        .rates
        .iter()
        .map(|r| {
            let id = esc(&r.id);
            let price = if r.cost.is_zero() { String::new() } else { format!(": <span class=\"amount\">{}</span>", esc(&fmt(host, &r.cost))) };
            format!("<li><input type=\"radio\" name=\"shipping_method\" data-index=\"0\" id=\"shipping_method_0_{id}\" value=\"{id}\" class=\"shipping_method\"{}><label for=\"shipping_method_0_{id}\">{}{price}</label></li>", if r.id == chosen { " checked" } else { "" }, esc(&r.label))
        })
        .collect();
    let list = if tot.rates.is_empty() {
        format!("<p>No shipping options were found for <strong>{}</strong>.</p>", esc(&country))
    } else if from == "checkout" {
        format!("<ul id=\"shipping_method\" class=\"woocommerce-shipping-methods\">{options}</ul>")
    } else {
        format!("<form method=\"post\" action=\"{}\" class=\"shipping-choice\"><ul id=\"shipping_method\" class=\"woocommerce-shipping-methods\">{options}</ul><button type=\"submit\" class=\"button update-shipping\">Update</button></form>", esc(&crate::shop_url(host, "cart_shipping")))
    };
    let calc = if from == "cart" && host.setting("shop_shipping", "calculator_on_cart").ok().and_then(|v| v.as_bool()).unwrap_or(true) {
        let opts: String = crate::checkout::COUNTRIES.iter().map(|(c, n)| format!("<option value=\"{c}\"{}>{n}</option>", if *c == dest.country { " selected" } else { "" })).collect();
        format!(
            "<form class=\"woocommerce-shipping-calculator\" method=\"post\" action=\"{}\"><p><select name=\"calc_shipping_country\" id=\"calc_shipping_country\" aria-label=\"Country / region\">{opts}</select></p><p><input type=\"text\" class=\"input-text\" value=\"{}\" placeholder=\"State / County\" name=\"calc_shipping_state\" id=\"calc_shipping_state\"></p><p><input type=\"text\" class=\"input-text\" value=\"{}\" placeholder=\"Postcode / ZIP\" name=\"calc_shipping_postcode\" id=\"calc_shipping_postcode\"></p><p><button type=\"submit\" name=\"calc_shipping\" value=\"1\" class=\"button\">Update</button></p></form>",
            esc(&crate::shop_url(host, "cart_shipping")),
            esc(&dest.state),
            esc(&dest.postcode)
        )
    } else {
        String::new()
    };
    format!("<tr class=\"woocommerce-shipping-totals shipping\"><th>Shipping</th><td data-title=\"Shipping\">{list}<p class=\"woocommerce-shipping-destination\">Shipping to <strong>{}{}</strong>.</p>{calc}</td></tr>", esc(&country), if dest.postcode.is_empty() { String::new() } else { format!(" {}", esc(&dest.postcode)) })
}

/// POST /shop/cart/shipping — the chosen rate and/or the calculator destination.
pub fn route_shipping(host: &Host, req: Request) -> PResult<Response> {
    let owner = Owner::from_request(&req);
    let mut data = load(host, &owner)?;
    let i = &req.input;
    if let Some(m) = i["shipping_method"].as_str().filter(|m| !m.is_empty()) {
        data["chosen_shipping"] = json!(m);
    }
    if i["calc_shipping"].as_str().is_some() || i["calc_shipping_country"].as_str().is_some() {
        let country = i["calc_shipping_country"].as_str().unwrap_or("").to_string();
        if crate::checkout::COUNTRIES.iter().any(|(c, _)| *c == country) {
            data["customer"] = json!({"country": country, "state": i["calc_shipping_state"].as_str().unwrap_or("").trim(), "postcode": i["calc_shipping_postcode"].as_str().unwrap_or("").trim()});
            notice(&mut data, "success", "Shipping costs updated.".into());
        }
    }
    save(host, &owner, &data)?;
    Ok(redirect(&crate::shop_url(host, if i["from"].as_str() == Some("checkout") { "checkout" } else { "cart" })))
}

/// Tax rows of the totals: itemized per rate or one "Tax" row; with prices entered including tax the
/// total says "(includes … VAT)" instead (WooCommerce cart-totals.php).
pub fn tax_rows(host: &Host, tot: &crate::totals::Totals) -> (String, String) {
    if tot.tax_lines.is_empty() {
        return (String::new(), String::new());
    }
    let itemized = host.setting("shop_tax", "total_display").ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_else(|| "itemized".into()) != "single";
    let amount = |t: &crate::tax::TaxLine| t.cart.checked_add(&t.shipping).unwrap_or(t.cart);
    if tot.prices_include_tax {
        let parts: Vec<String> = if itemized { tot.tax_lines.iter().map(|t| format!("<span class=\"amount\">{}</span> {}", esc(&fmt(host, &amount(t))), esc(&t.label))).collect() } else { vec![format!("<span class=\"amount\">{}</span> Tax", esc(&fmt(host, &tot.cart_tax.checked_add(&tot.shipping_tax).unwrap_or(tot.cart_tax))))] };
        return (String::new(), format!(" <small class=\"includes_tax\">(includes {})</small>", parts.join(", ")));
    }
    let rows = if itemized {
        tot.tax_lines.iter().map(|t| format!("<tr class=\"tax-rate tax-rate-{}\"><th>{}</th><td data-title=\"{}\"><span class=\"amount\">{}</span></td></tr>", t.rate_id, esc(&t.label), esc(&t.label), esc(&fmt(host, &amount(t))))).collect()
    } else {
        format!("<tr class=\"tax-total\"><th>Tax</th><td data-title=\"Tax\"><span class=\"amount\">{}</span></td></tr>", esc(&fmt(host, &tot.cart_tax.checked_add(&tot.shipping_tax).unwrap_or(tot.cart_tax))))
    };
    (rows, String::new())
}

/// The "Apply coupon" form (cart and checkout), when coupons are enabled.
pub fn coupon_form(host: &Host, from: &str) -> String {
    if !host.setting("shop_general", "enable_coupons").ok().and_then(|v| v.as_bool()).unwrap_or(true) {
        return String::new();
    }
    format!(
        "<form class=\"checkout_coupon woocommerce-form-coupon\" method=\"post\" action=\"{}\"><p>If you have a coupon code, please apply it below.</p><p class=\"form-row form-row-first\"><label for=\"coupon_code\" class=\"screen-reader-text\">Coupon:</label><input type=\"text\" name=\"coupon_code\" class=\"input-text\" placeholder=\"Coupon code\" id=\"coupon_code\" value=\"\"></p><input type=\"hidden\" name=\"from\" value=\"{from}\"><p class=\"form-row form-row-last\"><button type=\"submit\" class=\"button\" name=\"apply_coupon\" value=\"Apply coupon\">Apply coupon</button></p></form>",
        esc(&crate::shop_url(host, "cart_coupon"))
    )
}

/// POST /shop/cart/coupon — apply `coupon_code` or remove `remove_coupon` (WooCommerce messages).
pub fn route_coupon(host: &Host, req: Request) -> PResult<Response> {
    let owner = Owner::from_request(&req);
    let mut data = load(host, &owner)?;
    let back = if req.input["from"].as_str() == Some("checkout") { crate::shop_url(host, "checkout") } else { crate::shop_url(host, "cart") };
    let mut codes: Vec<String> = data["coupons"].as_array().cloned().unwrap_or_default().iter().filter_map(|x| x.as_str().map(String::from)).collect();
    if let Some(rm) = req.input["remove_coupon"].as_str().filter(|c| !c.trim().is_empty()) {
        let want = crate::coupons::normalize(rm);
        codes.retain(|c| *c != want);
        data["coupons"] = json!(codes);
        notice(&mut data, "success", "Coupon has been removed.".into());
        save(host, &owner, &data)?;
        return Ok(redirect(&back));
    }
    let code = crate::coupons::normalize(req.input["coupon_code"].as_str().unwrap_or(""));
    let currency = data["currency"].as_str().map(String::from).unwrap_or_else(|| catalog::base_currency(host));
    let result: Result<String, String> = (|| {
        if code.is_empty() {
            return Err("Please enter a coupon code.".to_string());
        }
        let Some(c) = crate::coupons::find(host, &code).map_err(|e| e.to_string())? else {
            return Err(format!("Coupon &quot;{}&quot; does not exist!", esc(&code)));
        };
        if codes.contains(&code) {
            return Err("Coupon code already applied!".into());
        }
        // An individual-use coupon already applied refuses others; a new one replaces them.
        for other in &codes {
            if let Ok(Some(o)) = crate::coupons::find(host, other) {
                if o["meta"]["individual_use"].as_bool().unwrap_or(false) {
                    return Err(format!("Sorry, coupon &quot;{}&quot; has already been applied and cannot be used in conjunction with other coupons.", esc(o["title_raw"].as_str().unwrap_or(other))));
                }
            }
        }
        let (ls, _) = lines(host, &mut data, &currency).map_err(|e| e.to_string())?;
        let sub = subtotal(&ls, &currency).map_err(|e| e.to_string())?;
        crate::coupons::validate(host, &c, &ls, &sub, &currency)?;
        if c["meta"]["individual_use"].as_bool().unwrap_or(false) {
            codes.clear();
        }
        codes.push(code.clone());
        Ok("Coupon code applied successfully.".into())
    })();
    match result {
        Ok(m) => {
            data["coupons"] = json!(codes);
            notice(&mut data, "success", m);
        }
        Err(e) => notice(&mut data, "error", e),
    }
    save(host, &owner, &data)?;
    Ok(redirect(&back))
}

/// The [shop_cart] page (WooCommerce cart/cart.php + cart-totals.php, cart-empty.php).
pub fn page(host: &Host, ctx: &Json) -> PResult<String> {
    let owner = Owner::from_ctx(ctx);
    let currency = catalog::currency_of(host, ctx);
    let mut data = load(host, &owner)?;
    let before = data["lines"].clone();
    let before_coupons = data["coupons"].clone();
    let (ls, dropped) = lines(host, &mut data, &currency)?;
    for d in &dropped {
        notice(&mut data, "error", format!("{} has been removed from your cart because it can no longer be purchased.", esc(d)));
    }
    let (tot, removed) = crate::totals::compute(host, &mut data, &ls, &currency)?;
    for r in removed {
        notice(&mut data, "error", r);
    }
    if data["lines"] != before || data["coupons"] != before_coupons || data["currency"].as_str() != Some(currency.as_str()) || !dropped.is_empty() {
        data["currency"] = json!(currency);
        if owner.key().is_some() {
            save(host, &owner, &data)?;
        }
    }
    let notices = take_notices(host, &owner)?;
    if ls.is_empty() {
        return Ok(format!(
            "{notices}<div class=\"wc-empty-cart-message\"><div class=\"cart-empty woocommerce-info\" role=\"status\">Your cart is currently empty.</div></div><p class=\"return-to-shop\"><a class=\"button wc-backward\" href=\"{}\">Return to shop</a></p>",
            esc(&crate::shop_url(host, "shop"))
        ));
    }
    let mut rows = String::new();
    for l in &ls {
        let img = l.item["thumbnail"]["sizes"]["thumbnail"]["url"].as_str().or(l.product["thumbnail"]["sizes"]["thumbnail"]["url"].as_str()).or(l.product["thumbnail"]["url"].as_str()).unwrap_or("");
        let url = l.product["url"].as_str().unwrap_or("");
        let qty = if l.sold_individually {
            format!("1 <input type=\"hidden\" name=\"cart[{}][qty]\" value=\"1\">", esc(&l.key))
        } else {
            format!("<div class=\"quantity\"><label class=\"screen-reader-text\" for=\"quantity_{k}\">{n} quantity</label><input type=\"number\" id=\"quantity_{k}\" class=\"input-text qty text\" name=\"cart[{k}][qty]\" value=\"{q}\" min=\"0\" max=\"{m}\" step=\"1\" inputmode=\"numeric\"></div>", k = esc(&l.key), n = esc(&title(&l.product)), q = l.quantity, m = l.max_qty)
        };
        rows.push_str(&format!(
            "<tr class=\"woocommerce-cart-form__cart-item cart_item\"><td class=\"product-remove\"><button type=\"submit\" name=\"remove\" value=\"{k}\" class=\"remove\" aria-label=\"Remove {n} from cart\">&times;</button></td>\
             <td class=\"product-thumbnail\">{img}</td><td class=\"product-name\" data-title=\"Product\"><a href=\"{u}\">{n}</a>{attrs}</td>\
             <td class=\"product-price\" data-title=\"Price\"><span class=\"amount\">{unit}</span></td><td class=\"product-quantity\" data-title=\"Quantity\">{qty}</td>\
             <td class=\"product-subtotal\" data-title=\"Subtotal\"><span class=\"amount\">{total}</span></td></tr>",
            k = esc(&l.key),
            n = esc(&title(&l.product)),
            img = if img.is_empty() { String::new() } else { format!("<a href=\"{}\"><img src=\"{}\" alt=\"\" width=\"64\" height=\"64\" loading=\"lazy\"></a>", esc(url), esc(img)) },
            u = esc(url),
            attrs = if l.attrs_label.is_empty() { String::new() } else { format!("<dl class=\"variation\"><dd>{}</dd></dl>", esc(&l.attrs_label)) },
            unit = esc(&l.unit_html),
            total = esc(&l.total_html),
        ));
    }
    let sub_html = esc(&fmt(host, &tot.subtotal));
    let total_html = esc(&fmt(host, &tot.total));
    let coupon_rows = coupon_rows(host, &tot, "cart");
    let shipping_row = shipping_row(host, &tot, &data, "cart");
    let (tax_rows, includes) = tax_rows(host, &tot);
    let coupon_form = coupon_form(host, "cart");
    // Cross-sells of the products in the cart that are not in it yet.
    let in_cart: Vec<i64> = ls.iter().filter_map(|l| l.product["id"].as_i64()).collect();
    let mut cross: Vec<i64> = Vec::new();
    for l in &ls {
        for id in l.product["meta"]["cross_sell_ids"].as_array().cloned().unwrap_or_default().iter().filter_map(|x| x.as_i64()) {
            if !in_cart.contains(&id) && !cross.contains(&id) {
                cross.push(id);
            }
        }
    }
    let mut cross_html = String::new();
    for id in cross.iter().take(4) {
        if let Some(p) = host.post_get(*id)?.filter(|p| p["status"].as_str() == Some("publish")) {
            cross_html.push_str(&format!("<li class=\"product\"><a href=\"{}\">{}</a> {}</li>", esc(p["url"].as_str().unwrap_or("")), esc(&title(&p)), catalog::price_html(host, &p, &currency)?));
        }
    }
    Ok(format!(
        "{notices}<form class=\"woocommerce-cart-form\" action=\"{update}\" method=\"post\"><table class=\"shop_table shop_table_responsive cart woocommerce-cart-form__contents\" cellspacing=\"0\">\
         <thead><tr><th class=\"product-remove\"><span class=\"screen-reader-text\">Remove item</span></th><th class=\"product-thumbnail\"><span class=\"screen-reader-text\">Thumbnail image</span></th><th class=\"product-name\">Product</th><th class=\"product-price\">Price</th><th class=\"product-quantity\">Quantity</th><th class=\"product-subtotal\">Subtotal</th></tr></thead>\
         <tbody>{rows}<tr><td colspan=\"6\" class=\"actions\"><button type=\"submit\" class=\"button\" name=\"update_cart\" value=\"Update cart\">Update cart</button></td></tr></tbody></table></form>{coupon_form}\
         <div class=\"cart-collaterals\">{cross}<div class=\"cart_totals\"><h2>Cart totals</h2><table cellspacing=\"0\" class=\"shop_table shop_table_responsive\"><tbody>\
         <tr class=\"cart-subtotal\"><th>Subtotal</th><td data-title=\"Subtotal\"><span class=\"amount\">{sub_html}</span></td></tr>{coupon_rows}{shipping_row}{tax_rows}\
         <tr class=\"order-total\"><th>Total</th><td data-title=\"Total\"><strong><span class=\"amount\">{total_html}</span></strong>{includes}</td></tr></tbody></table>\
         <div class=\"wc-proceed-to-checkout\"><a href=\"{checkout}\" class=\"checkout-button button alt wc-forward\">Proceed to checkout</a></div></div></div>",
        update = esc(&crate::shop_url(host, "cart_update")),
        cross = if cross_html.is_empty() { String::new() } else { format!("<div class=\"cross-sells\"><h2>You may be interested in&hellip;</h2><ul class=\"products\">{cross_html}</ul></div>") },
        checkout = esc(&crate::shop_url(host, "checkout")),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_math() {
        assert_eq!(add_seconds("2026-10-27 10:00:00", 48 * 3600), "2026-10-29 10:00:00");
        assert_eq!(add_seconds("2026-12-31 23:59:30", 45), "2027-01-01 00:00:15");
        assert_eq!(add_seconds("2028-02-28 12:00:00", 86400), "2028-02-29 12:00:00");
        assert_eq!(add_seconds("2026-03-01 00:00:00", -1), "2026-02-28 23:59:59");
    }

    #[test]
    fn line_keys_are_stable_and_order_free() {
        let a: Map<String, Json> = serde_json::from_value(json!({"pa_color": "red", "pa_size": "m"})).unwrap();
        let b: Map<String, Json> = serde_json::from_value(json!({"pa_size": "m", "pa_color": "red"})).unwrap();
        assert_eq!(line_key(5, 7, &a), line_key(5, 7, &b));
        assert_ne!(line_key(5, 7, &a), line_key(5, 8, &a));
        assert_eq!(line_key(1, 0, &Map::new()).len(), 16);
    }

    #[test]
    fn counts() {
        let d = json!({"lines": {"a": {"quantity": 2}, "b": {"quantity": 3}}});
        assert_eq!(count(&d), 5);
        assert_eq!(count(&json!({})), 0);
    }
}
