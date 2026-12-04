//! Coupons (stage 7): `shop_coupon` posts (title = code, case-insensitive) with WooCommerce's settings —
//! percent / fixed cart / fixed product discounts, expiry, minimum and maximum spend, products and
//! categories (included / excluded), sale items, email restrictions, usage limits (total, per user, items),
//! individual use. Validation follows WC_Discounts::is_coupon_valid with WooCommerce's messages; the
//! discount maths are in totals.rs. Usage is counted at checkout atomically and given back on cancel.

use crate::cart::Line;
use crate::catalog::{self, esc};
use wprust_sdk::prelude::*;

pub const TYPES: &[(&str, &str)] = &[("percent", "Percentage discount"), ("fixed_cart", "Fixed cart discount"), ("fixed_product", "Fixed product discount")];

/// WooCommerce wc_format_coupon_code: trimmed, lower case.
pub fn normalize(code: &str) -> String {
    code.trim().to_lowercase()
}

/// The published coupon with this code (case-insensitive), if any.
pub fn find(host: &Host, code: &str) -> PResult<Option<Json>> {
    let want = normalize(code);
    if want.is_empty() {
        return Ok(None);
    }
    let spec: QuerySpec = serde_json::from_value(json!({"type": "shop_coupon", "status": "publish", "search": want, "limit": 20})).map_err(|e| e.to_string())?;
    Ok(host.query(&spec)?.items.into_iter().find(|c| normalize(c["title_raw"].as_str().unwrap_or("")) == want))
}

fn ids(c: &Json, key: &str) -> Vec<i64> {
    c["meta"][key].as_array().cloned().unwrap_or_default().iter().filter_map(|x| x.as_i64().or_else(|| x.as_str().and_then(|s| s.trim().parse().ok()))).collect()
}

pub fn kind(c: &Json) -> String {
    c["meta"]["discount_type"].as_str().filter(|t| TYPES.iter().any(|(k, _)| k == t)).unwrap_or("fixed_cart").to_string()
}

pub fn amount(c: &Json) -> Decimal {
    let a = &c["meta"]["amount"];
    a.as_str().and_then(|s| s.trim().replace(',', ".").parse::<Decimal>().ok()).or_else(|| a.as_f64().and_then(|f| Decimal::try_from(f).ok())).unwrap_or_default().max(Decimal::ZERO)
}

fn categories_of(line: &Line) -> Vec<i64> {
    line.product["terms"]["product_cat"].as_array().cloned().unwrap_or_default().iter().filter_map(|t| t["id"].as_i64()).collect()
}

fn on_sale(line: &Line) -> bool {
    line.item["meta"]["on_sale"].as_bool().unwrap_or(false)
}

/// Whether a coupon may discount this line (products, categories, sale items).
pub fn line_eligible(c: &Json, line: &Line) -> bool {
    let pid = line.product["id"].as_i64().unwrap_or(0);
    let vid = if line.item["type"].as_str() == Some("product_variation") { line.item["id"].as_i64().unwrap_or(0) } else { 0 };
    let inc = ids(c, "product_ids");
    let exc = ids(c, "excluded_product_ids");
    let cats = categories_of(line);
    let inc_c = ids(c, "product_categories");
    let exc_c = ids(c, "excluded_product_categories");
    (inc.is_empty() || inc.contains(&pid) || (vid > 0 && inc.contains(&vid)))
        && !exc.contains(&pid)
        && !(vid > 0 && exc.contains(&vid))
        && (inc_c.is_empty() || cats.iter().any(|x| inc_c.contains(x)))
        && !cats.iter().any(|x| exc_c.contains(x))
        && !(c["meta"]["exclude_sale_items"].as_bool().unwrap_or(false) && on_sale(line))
}

/// A base-currency amount of the coupon settings in the cart currency (core price pipeline).
pub fn convert(host: &Host, amount: Decimal, currency: &str) -> PResult<Money> {
    let base = Currency::parse(&catalog::base_currency(host)).map_err(|e| e.to_string())?;
    let ctx = PriceContext { product_id: 0, quantity: 1, price: Money::new(amount, base), regular: None, target_currency: currency.to_string(), display: None, notes: Default::default(), user_id: None };
    Ok(host.price(&ctx)?.price)
}

fn money_dec(v: &Json) -> Option<Decimal> {
    v["amount"].as_str().or(v.as_str()).and_then(|s| s.trim().replace(',', ".").parse::<Decimal>().ok()).filter(|d| !d.is_zero())
}

fn fmt(host: &Host, m: &Money) -> String {
    host.call("money.format", &json!({"money": m})).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_else(|| m.to_string())
}

/// WooCommerce validation of a coupon against the cart (without the buyer's email; see `check_buyer`).
pub fn validate(host: &Host, c: &Json, lines: &[Line], subtotal: &Money, currency: &str) -> Result<(), String> {
    let code = c["title_raw"].as_str().unwrap_or("");
    let m = &c["meta"];
    let limit = m["usage_limit"].as_i64().unwrap_or(0);
    if limit > 0 && m["usage_count"].as_i64().unwrap_or(0) >= limit {
        return Err("Coupon usage limit has been reached.".into());
    }
    if let Some(exp) = m["date_expires"].as_str().filter(|d| !d.is_empty()) {
        if exp <= crate::products::now_utc(host).as_str() {
            return Err("This coupon has expired.".into());
        }
    }
    if let Some(min) = money_dec(&m["minimum_amount"]) {
        let min = convert(host, min, currency).map_err(|e| e.to_string())?;
        if subtotal.checked_cmp(&min).map(|o| o.is_lt()).unwrap_or(false) {
            return Err(format!("The minimum spend for this coupon is {}.", esc(&fmt(host, &min))));
        }
    }
    if let Some(max) = money_dec(&m["maximum_amount"]) {
        let max = convert(host, max, currency).map_err(|e| e.to_string())?;
        if subtotal.checked_cmp(&max).map(|o| o.is_gt()).unwrap_or(false) {
            return Err(format!("The maximum spend for this coupon is {}.", esc(&fmt(host, &max))));
        }
    }
    // Products / categories: a cart coupon needs at least one matching line (WooCommerce validate_coupon_product_ids).
    let without_sale = |l: &&Line| {
        let pid = l.product["id"].as_i64().unwrap_or(0);
        let vid = if l.item["type"].as_str() == Some("product_variation") { l.item["id"].as_i64().unwrap_or(0) } else { 0 };
        let inc = ids(c, "product_ids");
        inc.is_empty() || inc.contains(&pid) || (vid > 0 && inc.contains(&vid))
    };
    if !ids(c, "product_ids").is_empty() && !lines.iter().any(|l| without_sale(&l)) {
        return Err("Sorry, this coupon is not applicable to selected products.".into());
    }
    let inc_c = ids(c, "product_categories");
    if !inc_c.is_empty() && !lines.iter().any(|l| categories_of(l).iter().any(|x| inc_c.contains(x))) {
        return Err("Sorry, this coupon is not applicable to selected products.".into());
    }
    if m["exclude_sale_items"].as_bool().unwrap_or(false) && kind(c) != "fixed_product" && !lines.is_empty() && lines.iter().all(on_sale) {
        return Err("Sorry, this coupon is not valid for sale items.".into());
    }
    if !lines.iter().any(|l| line_eligible(c, l)) {
        return Err(format!("Sorry, coupon &quot;{}&quot; is not applicable to selected products.", esc(code)));
    }
    Ok(())
}

/// WooCommerce email wildcards: "*@example.com" matches any address of that domain.
pub fn email_allowed(patterns: &[String], email: &str) -> bool {
    if patterns.is_empty() {
        return true;
    }
    let email = email.trim().to_lowercase();
    patterns.iter().any(|p| {
        let p = p.trim().to_lowercase();
        match p.split_once('*') {
            Some((a, b)) => email.starts_with(a) && email.ends_with(b) && email.len() >= a.len() + b.len(),
            None => p == email,
        }
    })
}

fn usage_rows(host: &Host, coupon_id: i64) -> PResult<Vec<Json>> {
    host.table_select("coupon_usage", &json!({"coupon_id": coupon_id}), None, Some(1000))
}

/// Checks done at checkout with the buyer known: allowed emails, per-user limit (user id or email).
pub fn check_buyer(host: &Host, c: &Json, user_id: Option<i64>, email: &str) -> Result<(), String> {
    let code = c["title_raw"].as_str().unwrap_or("");
    let pats: Vec<String> = c["meta"]["email_restrictions"].as_array().cloned().unwrap_or_default().iter().filter_map(|x| x.as_str().map(String::from)).collect();
    let mut allowed = pats.clone();
    if let Some(s) = c["meta"]["email_restrictions"].as_str() {
        allowed.extend(s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()));
    }
    if !email_allowed(&allowed, email) {
        return Err(format!("Sorry, it seems the coupon &quot;{}&quot; is not yours.", esc(code)));
    }
    let per_user = c["meta"]["usage_limit_per_user"].as_i64().unwrap_or(0);
    if per_user > 0 {
        let id = c["id"].as_i64().unwrap_or(0);
        let email = email.trim().to_lowercase();
        let used = usage_rows(host, id).map_err(|e| e.to_string())?.iter().filter(|r| (user_id.is_some() && r["user_id"].as_i64() == user_id) || r["email"].as_str() == Some(email.as_str())).count() as i64;
        if used >= per_user {
            return Err("Coupon usage limit has been reached.".into());
        }
    }
    Ok(())
}

/// Takes one use of every coupon of an order (atomic against the total limit). On failure the uses
/// already taken go back and the error message is returned.
pub fn take_usage(host: &Host, coupons: &[Json], order_id: i64, user_id: Option<i64>, email: &str) -> Result<(), String> {
    let mut taken: Vec<i64> = Vec::new();
    let give_back = |host: &Host, taken: &[i64]| {
        for id in taken {
            let _ = host.meta_add(*id, "usage_count", -1, Some(0));
        }
    };
    for c in coupons {
        let id = c["id"].as_i64().unwrap_or(0);
        let limit = c["meta"]["usage_limit"].as_i64().unwrap_or(0);
        let ok = if limit > 0 { host.call("meta.add", &json!({"id": id, "key": "usage_count", "delta": 1, "max": limit})).map(|r| r["ok"].as_bool().unwrap_or(false)).unwrap_or(false) } else { crate::orders::add_counter(host, id, "usage_count", 1).is_ok() };
        if !ok {
            give_back(host, &taken);
            return Err("Coupon usage limit has been reached.".into());
        }
        taken.push(id);
    }
    for c in coupons {
        let _ = host.table_insert("coupon_usage", &json!({"coupon_id": c["id"], "order_id": order_id, "user_id": user_id.unwrap_or(0), "email": email.trim().to_lowercase(), "used_at": crate::products::now_utc(host)}));
    }
    Ok(())
}

/// A cancelled or failed order gives its coupon uses back (once: flag recorded_coupon_usage).
pub fn release_usage(host: &Host, order_id: i64) -> PResult<()> {
    let rows = host.table_select("coupon_usage", &json!({"order_id": order_id}), None, Some(100))?;
    for r in &rows {
        if let Some(cid) = r["coupon_id"].as_i64() {
            host.meta_add(cid, "usage_count", -1, Some(0))?;
        }
    }
    host.table_delete("coupon_usage", &json!({"order_id": order_id}))?;
    Ok(())
}

/// The applied coupons of a session, checked again (WooCommerce check_cart_coupons). Returns the
/// valid coupons and the messages for those that were removed.
pub fn applied(host: &Host, data: &mut Json, lines: &[Line], subtotal: &Money, currency: &str) -> PResult<(Vec<Json>, Vec<String>)> {
    let codes: Vec<String> = data["coupons"].as_array().cloned().unwrap_or_default().iter().filter_map(|x| x.as_str().map(String::from)).collect();
    let mut ok = Vec::new();
    let mut keep = Vec::new();
    let mut removed = Vec::new();
    for code in codes {
        match find(host, &code)? {
            Some(c) => match validate(host, &c, lines, subtotal, currency) {
                Ok(()) => {
                    keep.push(json!(code));
                    ok.push(c);
                }
                Err(e) => removed.push(format!("{e} Coupon &quot;{}&quot; has been removed.", esc(&code))),
            },
            None => removed.push(format!("Coupon &quot;{}&quot; has been removed because it does not exist.", esc(&code))),
        }
    }
    data["coupons"] = json!(keep);
    Ok((ok, removed))
}

/// coupons.save: creates or updates a coupon; a code that exists updates that coupon (codes are unique).
pub fn save(host: &Host, input: &Json) -> PResult<Json> {
    let code = input["code"].as_str().unwrap_or("").trim().to_string();
    let existing = if code.is_empty() { None } else { find_any(host, &code)? };
    let id = input["id"].as_i64().filter(|i| *i > 0).or_else(|| existing.as_ref().and_then(|c| c["id"].as_i64()));
    if let (Some(e), Some(i)) = (&existing, input["id"].as_i64()) {
        if e["id"].as_i64() != Some(i) {
            return Err("422: Coupon code already exists - customers will use the latest coupon with this code.".into());
        }
    }
    if id.is_none() && code.is_empty() {
        return Err("422: a new coupon needs a code".into());
    }
    let mut post = json!({"type": "shop_coupon", "meta": {}});
    match id {
        Some(i) => post["id"] = json!(i),
        None => {
            post["status"] = json!("publish");
            post["meta"]["usage_count"] = json!(0);
        }
    }
    if !code.is_empty() {
        post["title"] = json!(code);
    }
    if let Some(st) = input["status"].as_str() {
        post["status"] = json!(st);
    }
    if let Some(d) = input["description"].as_str() {
        post["excerpt"] = json!(d);
    }
    if let Some(t) = input["discount_type"].as_str() {
        if !TYPES.iter().any(|(k, _)| *k == t) {
            return Err(format!("422: unknown discount type '{t}'"));
        }
        post["meta"]["discount_type"] = json!(t);
    }
    for k in ["amount", "minimum_amount", "maximum_amount"] {
        match &input[k] {
            Json::Null => {}
            Json::Number(n) => post["meta"][k] = json!(n.to_string()),
            Json::String(v) if v.trim().is_empty() => post["meta"][k] = Json::Null,
            Json::String(v) => {
                if v.trim().replace(',', ".").parse::<Decimal>().is_err() {
                    return Err(format!("422: {k} must be a number"));
                }
                post["meta"][k] = json!(v.trim().replace(',', "."));
            }
            _ => return Err(format!("422: {k} must be a number")),
        }
    }
    if !input["date_expires"].is_null() {
        post["meta"]["date_expires"] = input["date_expires"].clone();
    }
    for k in ["individual_use", "exclude_sale_items", "free_shipping"] {
        if let Some(b) = input[k].as_bool() {
            post["meta"][k] = json!(b);
        }
    }
    for k in ["usage_limit", "usage_limit_per_user", "limit_usage_to_x_items"] {
        if let Some(n) = input[k].as_i64() {
            post["meta"][k] = json!(n.max(0));
        }
    }
    for k in ["product_ids", "excluded_product_ids", "product_categories", "excluded_product_categories"] {
        if let Some(a) = input[k].as_array() {
            post["meta"][k] = json!(a.iter().filter_map(|x| x.as_i64()).collect::<Vec<_>>());
        }
    }
    if let Some(a) = input["email_restrictions"].as_array() {
        post["meta"]["email_restrictions"] = json!(a.iter().filter_map(|x| x.as_str()).map(|x| x.trim().to_lowercase()).filter(|x| !x.is_empty()).collect::<Vec<_>>());
    }
    let id = host.post_save(&post)?;
    if host.meta_get("post", id, "usage_count")?.is_null() {
        host.meta_set("post", id, "usage_count", &json!(0))?;
    }
    let saved = host.post_get(id)?.unwrap_or(Json::Null);
    Ok(json!({"id": id, "code": saved["title_raw"]}))
}

/// Like find, but any status (for code uniqueness).
fn find_any(host: &Host, code: &str) -> PResult<Option<Json>> {
    let want = normalize(code);
    let spec: QuerySpec = serde_json::from_value(json!({"type": "shop_coupon", "status": "any", "search": want, "limit": 20})).map_err(|e| e.to_string())?;
    Ok(host.query(&spec)?.items.into_iter().find(|c| normalize(c["title_raw"].as_str().unwrap_or("")) == want))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn email_wildcards() {
        let p = vec!["*@example.com".to_string(), "boss@shop.ua".to_string()];
        assert!(email_allowed(&p, "Ann@Example.com"));
        assert!(email_allowed(&p, "boss@shop.ua"));
        assert!(!email_allowed(&p, "ann@example.org"));
        assert!(email_allowed(&[], "anyone@x.y"));
    }

    #[test]
    fn codes_ignore_case() {
        assert_eq!(normalize("  SUMMER10 "), "summer10");
    }
}
