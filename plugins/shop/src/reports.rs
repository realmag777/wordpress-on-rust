//! Reports, product CSV and personal data (stage 10). Sales by period (WooCommerce "Orders" report:
//! gross, net, orders, items, refunds, coupons, shipping, taxes, top sellers), the dashboard widget
//! "Shop status", the product CSV export / import (WooCommerce columns), and the personal data tools
//! (export, erase = anonymise orders and drop download permissions) with the retention job.

use crate::catalog::{self, esc};
use crate::orders;
use wprust_sdk::prelude::*;
use std::collections::BTreeMap;

const COUNTED: &[&str] = &["processing", "completed", "on-hold", "refunded"];

fn dec(v: &Json) -> Decimal {
    v.as_str().and_then(|s| s.parse::<Decimal>().ok()).or_else(|| v["amount"].as_str().and_then(|s| s.parse::<Decimal>().ok())).or_else(|| v.as_f64().and_then(|f| Decimal::try_from(f).ok())).unwrap_or_default()
}

/// Orders created in [from, to] (dates "YYYY-MM-DD"), counted statuses only.
pub fn orders_in(host: &Host, from: &str, to: &str) -> PResult<Vec<Json>> {
    let mut out = Vec::new();
    let mut page = 1;
    loop {
        let spec: QuerySpec = serde_json::from_value(json!({"type": "shop_order", "status": "any", "limit": 200, "page": page, "order": "date_asc", "date_from": format!("{from} 00:00:00"), "date_to": format!("{to} 23:59:59"), "meta": [{"key": "order_status", "op": "in", "value": COUNTED}]})).map_err(|e| e.to_string())?;
        let r = host.query(&spec)?;
        let n = r.items.len();
        out.extend(r.items);
        if n < 200 || page >= 50 {
            break;
        }
        page += 1;
    }
    Ok(out)
}

/// reports.sales {from, to}: totals of the period in the base currency's orders (other currencies are
/// summed per currency).
pub fn sales(host: &Host, from: &str, to: &str) -> PResult<Json> {
    let list = orders_in(host, from, to)?;
    let mut per_cur: BTreeMap<String, [Decimal; 6]> = BTreeMap::new();
    let mut items = 0i64;
    let mut top: BTreeMap<i64, (String, i64, Decimal)> = BTreeMap::new();
    for o in &list {
        let m = &o["meta"];
        let cur = m["currency"].as_str().unwrap_or("EUR").to_string();
        let e = per_cur.entry(cur).or_insert([Decimal::ZERO; 6]);
        let refunded = dec(&m["refunded_total"]);
        let gross = dec(&m["order_total"]);
        e[0] += gross;
        e[1] += refunded;
        e[2] += dec(&m["discount_total"]);
        e[3] += dec(&m["shipping_total"]);
        e[4] += dec(&m["total_tax"]);
        e[5] += gross - refunded - dec(&m["shipping_total"]) - dec(&m["total_tax"]);
        for l in orders::items(host, o["id"].as_i64().unwrap_or(0))?.iter().filter(|l| l["item_type"].as_str() == Some("line_item")) {
            let q = l["quantity"].as_i64().unwrap_or(0);
            items += q;
            let pid = l["product_id"].as_i64().unwrap_or(0);
            let t = top.entry(pid).or_insert((l["name"].as_str().unwrap_or("").to_string(), 0, Decimal::ZERO));
            t.1 += q;
            t.2 += dec(&l["total"]);
        }
    }
    let mut top: Vec<(i64, (String, i64, Decimal))> = top.into_iter().collect();
    top.sort_by(|a, b| b.1 .1.cmp(&a.1 .1));
    Ok(json!({
        "from": from, "to": to, "orders": list.len(), "items": items,
        "totals": per_cur.iter().map(|(c, v)| json!({"currency": c, "gross": v[0].to_string(), "refunds": v[1].to_string(), "coupons": v[2].to_string(), "shipping": v[3].to_string(), "taxes": v[4].to_string(), "net": v[5].to_string()})).collect::<Vec<_>>(),
        "top_products": top.iter().take(10).map(|(id, (n, q, t))| json!({"product_id": id, "name": n, "quantity": q, "total": t.to_string()})).collect::<Vec<_>>(),
    }))
}

fn month_start(today: &str) -> String {
    format!("{}-01", &today[..7.min(today.len())])
}

/// Dashboard widget "Shop status" (WooCommerce): sales this month, orders to process, stock alerts.
pub fn dashboard_widget(host: &Host, mut list: Json, _args: &Json) -> PResult<Json> {
    let now = crate::products::now_utc(host);
    let today = &now[..10.min(now.len())];
    let s = sales(host, &month_start(today), today)?;
    let base = catalog::base_currency(host);
    let gross = s["totals"].as_array().and_then(|a| a.iter().find(|t| t["currency"].as_str() == Some(base.as_str()))).map(|t| orders::money_text(host, &t["gross"], &base)).unwrap_or_else(|| orders::money_text(host, &json!("0"), &base));
    let count = |status: &str| -> PResult<u64> {
        let spec: QuerySpec = serde_json::from_value(json!({"type": "shop_order", "status": "any", "limit": 1, "count_only": true, "meta": [{"key": "order_status", "op": "eq", "value": status}]})).map_err(|e| e.to_string())?;
        Ok(host.query(&spec)?.total)
    };
    let stock = |op: &str, v: i64| -> PResult<u64> {
        let spec: QuerySpec = serde_json::from_value(json!({"type": ["product", "product_variation"], "status": "publish", "limit": 1, "count_only": true, "meta": [{"key": "manage_stock", "op": "eq", "value": true}, {"key": "stock", "op": op, "value": v}]})).map_err(|e| e.to_string())?;
        Ok(host.query(&spec)?.total)
    };
    let low_at = catalog::setting_i64(host, "low_stock_amount", 2);
    let none_at = catalog::setting_i64(host, "no_stock_amount", 0);
    let low = stock("lte", low_at)?.saturating_sub(stock("lte", none_at)?);
    let out = stock("lte", none_at)?;
    let html = format!(
        "<ul class=\"wc_status_list\"><li class=\"sales-this-month\"><a href=\"plugin?page=shop-reports\"><strong>{}</strong> net sales this month</a></li>\
         <li class=\"processing-orders\"><a href=\"plugin?page=shop-orders&amp;status=processing\"><strong>{} orders</strong> awaiting processing</a></li>\
         <li class=\"on-hold-orders\"><a href=\"plugin?page=shop-orders&amp;status=on-hold\"><strong>{} orders</strong> on-hold</a></li>\
         <li class=\"low-in-stock\"><strong>{low} products</strong> low in stock</li><li class=\"out-of-stock\"><strong>{out} products</strong> out of stock</li></ul>",
        esc(&gross),
        count("processing")?,
        count("on-hold")?,
    );
    if let Some(a) = list.as_array_mut() {
        a.push(json!({"title": "Shop status", "html": html}));
    }
    Ok(list)
}

pub fn admin_page(host: &Host, req: AdminPageRequest) -> PResult<AdminPageResponse> {
    let now = crate::products::now_utc(host);
    let today = now[..10.min(now.len())].to_string();
    let from = req.input["from"].as_str().filter(|s| s.len() == 10).map(String::from).unwrap_or_else(|| month_start(&today));
    let to = req.input["to"].as_str().filter(|s| s.len() == 10).map(String::from).unwrap_or(today);
    let s = sales(host, &from, &to)?;
    let totals: String = s["totals"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|t| {
            let c = t["currency"].as_str().unwrap_or("EUR");
            let m = |k: &str| esc(&orders::money_text(host, &t[k], c));
            format!("<tr><td>{c}</td><td class=\"gross\">{}</td><td class=\"net\">{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>", m("gross"), m("net"), m("refunds"), m("coupons"), m("shipping"), m("taxes"))
        })
        .collect();
    let top: String = s["top_products"].as_array().cloned().unwrap_or_default().iter().map(|p| format!("<tr><td>{}</td><td>{}</td><td>{}</td></tr>", esc(p["name"].as_str().unwrap_or("")), p["quantity"], esc(p["total"].as_str().unwrap_or("")))).collect();
    let html = format!(
        "<form method=\"get\" action=\"plugin\"><input type=\"hidden\" name=\"page\" value=\"shop-reports\"><p><label>From <input type=\"date\" name=\"from\" value=\"{from}\"></label> <label>To <input type=\"date\" name=\"to\" value=\"{to}\"></label> <button type=\"submit\" class=\"button\">Go</button></p></form>\
         <h2>Sales from {from} to {to}</h2><p><strong class=\"report-orders\">{}</strong> orders placed, <strong class=\"report-items\">{}</strong> items purchased.</p>\
         <table class=\"widefat striped\" id=\"report-totals\"><thead><tr><th>Currency</th><th>Gross sales</th><th>Net sales</th><th>Refunds</th><th>Coupons</th><th>Shipping</th><th>Taxes</th></tr></thead><tbody>{}</tbody></table>\
         <h2>Top sellers</h2><table class=\"widefat striped\"><thead><tr><th>Product</th><th>Items</th><th>Total</th></tr></thead><tbody>{}</tbody></table>",
        s["orders"],
        s["items"],
        if totals.is_empty() { "<tr><td colspan=\"7\">No sales in this period.</td></tr>".to_string() } else { totals },
        if top.is_empty() { "<tr><td colspan=\"3\">&mdash;</td></tr>".to_string() } else { top },
    );
    Ok(AdminPageResponse { html, redirect: None, notice: None })
}

// ---------------------------------------------------------------------------
// Product CSV (WooCommerce product CSV columns, simple subset)
// ---------------------------------------------------------------------------

pub const CSV_COLUMNS: &[&str] = &["ID", "Type", "SKU", "Name", "Published", "Short description", "Description", "Regular price", "Sale price", "Categories", "Tags", "In stock?", "Stock", "Weight (kg)", "Length (cm)", "Width (cm)", "Height (cm)"];

fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// Splits one CSV text into rows (quoted fields, doubled quotes, newlines inside quotes).
pub fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, quoted) {
            ('"', true) if chars.peek() == Some(&'"') => {
                field.push('"');
                chars.next();
            }
            ('"', true) => quoted = false,
            ('"', false) if field.is_empty() => quoted = true,
            (',', false) => row.push(std::mem::take(&mut field)),
            ('\n', false) => {
                row.push(std::mem::take(&mut field));
                if row.iter().any(|f| !f.trim().is_empty()) {
                    rows.push(std::mem::take(&mut row));
                } else {
                    row.clear();
                }
            }
            ('\r', false) => {}
            (c, _) => field.push(c),
        }
    }
    row.push(field);
    if row.iter().any(|f| !f.trim().is_empty()) {
        rows.push(row);
    }
    rows
}

pub fn export_csv(host: &Host) -> PResult<String> {
    let mut out = CSV_COLUMNS.join(",") + "\n";
    let mut page = 1;
    loop {
        let spec: QuerySpec = serde_json::from_value(json!({"type": "product", "status": "any", "limit": 100, "page": page, "order": "id_asc"})).map_err(|e| e.to_string())?;
        let r = host.query(&spec)?;
        for p in &r.items {
            let m = &p["meta"];
            let names = |tax: &str| p["terms"][tax].as_array().cloned().unwrap_or_default().iter().filter_map(|t| t["name"].as_str().map(String::from)).collect::<Vec<_>>().join(", ");
            let s = |k: &str| m[k].as_str().map(String::from).or_else(|| m[k].as_i64().map(|i| i.to_string())).unwrap_or_default();
            let cols = [
                p["id"].to_string(),
                catalog::product_type(p),
                s("sku"),
                p["title_raw"].as_str().unwrap_or("").to_string(),
                if p["status"].as_str() == Some("publish") { "1".into() } else { "0".into() },
                p["excerpt_raw"].as_str().unwrap_or("").to_string(),
                p["content_raw"].as_str().unwrap_or("").to_string(),
                m["price"]["amount"].as_str().unwrap_or("").to_string(),
                m["sale_price"]["amount"].as_str().unwrap_or("").to_string(),
                names("product_cat"),
                names("product_tag"),
                if m["stock_status"].as_str() == Some("outofstock") { "0".into() } else { "1".into() },
                if m["manage_stock"].as_bool().unwrap_or(false) { s("stock") } else { String::new() },
                s("weight"),
                s("length"),
                s("width"),
                s("height"),
            ];
            out.push_str(&cols.iter().map(|c| csv_field(c)).collect::<Vec<_>>().join(","));
            out.push('\n');
        }
        if r.items.len() < 100 || page >= 100 {
            break;
        }
        page += 1;
    }
    Ok(out)
}

/// Imports rows by ID, else by SKU (update), else creates (WooCommerce "Update existing products").
pub fn import_csv(host: &Host, text: &str) -> PResult<Json> {
    let rows = parse_csv(text);
    let Some(head) = rows.first() else { return Err("422: empty CSV".into()) };
    let col = |name: &str| head.iter().position(|h| h.trim().eq_ignore_ascii_case(name));
    if col("Name").is_none() && col("ID").is_none() && col("SKU").is_none() {
        return Err("422: the CSV needs an ID, SKU or Name column".into());
    }
    let (mut created, mut updated, mut errors) = (0, 0, Vec::new());
    for (n, r) in rows.iter().enumerate().skip(1) {
        let get = |name: &str| col(name).and_then(|i| r.get(i)).map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
        let mut input = json!({});
        let id = get("ID").and_then(|v| v.parse::<i64>().ok()).filter(|id| host.post_get(*id).ok().flatten().map(|p| p["type"].as_str() == Some("product")).unwrap_or(false));
        let id = id.or_else(|| {
            let sku = get("SKU")?;
            let spec: QuerySpec = serde_json::from_value(json!({"type": "product", "status": "any", "limit": 1, "meta": [{"key": "sku", "op": "eq", "value": sku}]})).ok()?;
            host.query(&spec).ok()?.items.first()?["id"].as_i64()
        });
        if let Some(id) = id {
            input["id"] = json!(id);
        }
        for (c, k) in [("Name", "title"), ("SKU", "sku"), ("Short description", "excerpt"), ("Description", "content"), ("Regular price", "price"), ("Sale price", "sale_price"), ("Weight (kg)", "weight"), ("Length (cm)", "length"), ("Width (cm)", "width"), ("Height (cm)", "height")] {
            if let Some(v) = get(c) {
                input[k] = json!(v);
            }
        }
        if let Some(t) = get("Type") {
            input["type"] = json!(t);
        }
        if let Some(p) = get("Published") {
            input["status"] = json!(if p == "1" { "publish" } else { "draft" });
        }
        if let Some(s) = get("Stock").and_then(|v| v.parse::<i64>().ok()) {
            input["manage_stock"] = json!(true);
            input["stock"] = json!(s);
        }
        if let Some(s) = get("In stock?") {
            input["stock_status"] = json!(if s == "0" { "outofstock" } else { "instock" });
        }
        for (c, k) in [("Categories", "categories"), ("Tags", "tags")] {
            if let Some(v) = get(c) {
                input[k] = json!(v.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect::<Vec<_>>());
            }
        }
        if input.get("id").is_none() && input.get("title").is_none() {
            errors.push(format!("row {}: no ID, SKU or Name", n + 1));
            continue;
        }
        match crate::products::save(host, &input) {
            Ok(_) if input.get("id").is_some() => updated += 1,
            Ok(_) => created += 1,
            Err(e) => errors.push(format!("row {}: {e}", n + 1)),
        }
    }
    Ok(json!({"created": created, "updated": updated, "errors": errors}))
}

pub fn csv_page(host: &Host, req: AdminPageRequest) -> PResult<AdminPageResponse> {
    let mut notice = None;
    if req.method == "POST" {
        notice = Some(match import_csv(host, req.input["csv"].as_str().unwrap_or("")) {
            Ok(r) => format!("Import complete: {} products created, {} updated{}.", r["created"], r["updated"], r["errors"].as_array().filter(|a| !a.is_empty()).map(|a| format!(", {} skipped ({})", a.len(), a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join("; "))).unwrap_or_default()),
            Err(e) => format!("Error: {}", e.trim_start_matches(|c: char| c.is_ascii_digit() || c == ':' || c == ' ')),
        });
    }
    let site = host.site().ok().and_then(|s| s["url"].as_str().map(|u| u.trim_end_matches('/').to_string())).unwrap_or_default();
    let html = format!(
        "<h2>Export products</h2><p>A CSV with the columns {}.</p><p><a class=\"button button-primary\" id=\"export-products\" href=\"{site}/shop/export/products.csv\">Download CSV</a></p>\
         <h2>Import products</h2><form method=\"post\"><input type=\"hidden\" name=\"_wpnonce\" value=\"{}\"><p>Paste a CSV with the same columns. Rows with an existing ID or SKU update that product; the others create products.</p><p><textarea name=\"csv\" rows=\"10\" cols=\"100\"></textarea></p><p><button type=\"submit\" class=\"button\" id=\"import-products\">Run the importer</button></p></form>",
        esc(&CSV_COLUMNS.join(", ")),
        esc(&req.nonce)
    );
    Ok(AdminPageResponse { html, redirect: None, notice })
}

/// GET /shop/export/products.csv (edit_posts): the catalog as CSV (64 KB per response: larger catalogs
/// use MCP products.export_csv).
pub fn export_route(host: &Host, _req: Request) -> PResult<Response> {
    let csv = export_csv(host)?;
    if csv.len() > 64_000 {
        return Ok(Response::text(413, "The catalog is larger than 64 KB: use the MCP tool products.export_csv."));
    }
    let mut r = Response::text(200, &csv);
    r.headers.insert("content-type".into(), "text/csv; charset=utf-8".into());
    r.headers.insert("content-disposition".into(), "attachment; filename=\"products.csv\"".into());
    r.headers.insert("cache-control".into(), "no-store".into());
    Ok(r)
}

// ---------------------------------------------------------------------------
// Personal data (GDPR): export, erase, retention
// ---------------------------------------------------------------------------

fn orders_of_email(host: &Host, email: &str) -> PResult<Vec<Json>> {
    let spec: QuerySpec = serde_json::from_value(json!({"type": "shop_order", "status": "any", "limit": 500, "meta": [{"key": "billing_email", "op": "eq", "value": email.trim().to_lowercase()}]})).map_err(|e| e.to_string())?;
    Ok(host.query(&spec)?.items)
}

/// shop.personal_data_export {email}: the orders, addresses and downloads of an email address.
pub fn personal_export(host: &Host, email: &str) -> PResult<Json> {
    let list = orders_of_email(host, email)?;
    let mut orders_out = Vec::new();
    for o in &list {
        let id = o["id"].as_i64().unwrap_or(0);
        let items: Vec<Json> = orders::items(host, id)?.iter().filter(|l| l["item_type"].as_str() == Some("line_item")).map(|l| json!({"name": l["name"], "quantity": l["quantity"], "total": l["total"]})).collect();
        orders_out.push(json!({"id": id, "date": o["date"], "status": o["meta"]["order_status"], "total": o["meta"]["order_total"]["amount"], "currency": o["meta"]["currency"], "billing": o["meta"]["billing"], "items": items}));
    }
    let user = host.call("users.find", &json!({"login": email}))?;
    let (billing, shipping) = match user["id"].as_i64() {
        Some(uid) => (host.meta_get("user", uid, "billing")?, host.meta_get("user", uid, "shipping")?),
        None => (Json::Null, Json::Null),
    };
    let downloads = host.table_select("download_permissions", &json!({"email": email.trim().to_lowercase()}), None, Some(500))?.iter().map(|p| json!({"product_id": p["product_id"], "order_id": p["order_id"], "granted_at": p["granted_at"], "download_count": p["download_count"]})).collect::<Vec<_>>();
    Ok(json!({"email": email, "orders": orders_out, "billing_address": billing, "shipping_address": shipping, "downloads": downloads}))
}

/// Replaces the personal data of an order (WooCommerce wc_anonymize_order). Totals stay for reports.
pub fn anonymize_order(host: &Host, order_id: i64) -> PResult<()> {
    let anon = json!({"first_name": "", "last_name": "", "company": "", "country": "", "address_1": "", "address_2": "", "city": "", "state": "", "postcode": "", "phone": "", "email": "deleted@site.invalid"});
    host.meta_set("post", order_id, "billing", &anon)?;
    host.meta_set("post", order_id, "shipping", &anon)?;
    host.meta_set("post", order_id, "billing_email", &json!("deleted@site.invalid"))?;
    host.meta_set("post", order_id, "billing_name", &json!(""))?;
    host.meta_set("post", order_id, "customer_note", &json!(""))?;
    host.meta_set("post", order_id, "visitor", &json!(""))?;
    host.meta_set("post", order_id, "anonymized", &json!(true))?;
    orders::add_note(host, order_id, "Personal data removed.", false, "system")?;
    Ok(())
}

/// shop.personal_data_erase {email}: orders anonymised and download permissions removed, as the
/// settings erase_orders_on_request / erase_downloads_on_request allow.
pub fn personal_erase(host: &Host, email: &str) -> PResult<Json> {
    let email = email.trim().to_lowercase();
    let flag = |k: &str| host.setting("shop_accounts", k).ok().and_then(|v| v.as_bool()).unwrap_or(false);
    let mut anonymized = 0;
    let mut retained = 0;
    for o in orders_of_email(host, &email)? {
        if flag("erase_orders_on_request") {
            anonymize_order(host, o["id"].as_i64().unwrap_or(0))?;
            anonymized += 1;
        } else {
            retained += 1;
        }
    }
    let downloads = if flag("erase_downloads_on_request") { host.table_delete("download_permissions", &json!({"email": email}))? } else { 0 };
    Ok(json!({"orders_anonymized": anonymized, "orders_retained": retained, "downloads_removed": downloads}))
}

/// "6 months" → days (WooCommerce retention settings); empty = keep.
pub fn retention_days(s: &str) -> Option<i64> {
    let mut parts = s.split_whitespace();
    let n: i64 = parts.next()?.parse().ok()?;
    let unit = parts.next().unwrap_or("days").trim_end_matches('s');
    Some(n * match unit {
        "day" => 1,
        "week" => 7,
        "month" => 30,
        "year" => 365,
        _ => return None,
    })
    .filter(|d| *d > 0)
}

/// Daily job: orders older than the retention periods are anonymised (pending / failed / cancelled /
/// completed periods of shop_accounts).
pub fn retention(host: &Host) -> PResult<String> {
    let now = crate::products::now_utc(host);
    let mut n = 0;
    for (status, key) in [("pending", "retain_pending_orders"), ("failed", "retain_failed_orders"), ("cancelled", "retain_cancelled_orders"), ("completed", "retain_completed_orders")] {
        let Some(days) = host.setting("shop_accounts", key).ok().and_then(|v| v.as_str().map(String::from)).and_then(|s| retention_days(&s)) else { continue };
        let before = crate::cart::add_seconds(&now, -days * 86400);
        let spec: QuerySpec = serde_json::from_value(json!({"type": "shop_order", "status": "any", "limit": 200, "date_to": before, "meta": [{"key": "order_status", "op": "eq", "value": status}, {"key": "anonymized", "op": "not_exists"}]})).map_err(|e| e.to_string())?;
        for o in host.query(&spec)?.items {
            anonymize_order(host, o["id"].as_i64().unwrap_or(0))?;
            n += 1;
        }
    }
    Ok(format!("{n} orders anonymised by the retention settings"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_round_trip() {
        let rows = parse_csv("ID,Name,Description\n5,\"Shirt, blue\",\"Says \"\"hi\"\"\nsecond line\"\n,Hat,\n");
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[1][1], "Shirt, blue");
        assert_eq!(rows[1][2], "Says \"hi\"\nsecond line");
        assert_eq!(rows[2], vec!["", "Hat", ""]);
        assert_eq!(csv_field("a,b"), "\"a,b\"");
        assert_eq!(csv_field("x\"y"), "\"x\"\"y\"");
    }

    #[test]
    fn retention_periods() {
        assert_eq!(retention_days("6 months"), Some(180));
        assert_eq!(retention_days("2 weeks"), Some(14));
        assert_eq!(retention_days("1 year"), Some(365));
        assert_eq!(retention_days(""), None);
        assert_eq!(retention_days("forever"), None);
    }
}
