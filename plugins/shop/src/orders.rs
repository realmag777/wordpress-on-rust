//! Orders (stage 5): `shop_order` posts (private) with meta, line items in the `order_items` table and
//! notes in `order_notes`. Status changes are free for administrators (as WooCommerce) but their side
//! effects are idempotent and flag-driven: stock is reduced once (`stock_reduced`), sales recorded once
//! (`recorded_sales`), the admin "New order" mail sent once (`new_order_email_sent`).

use crate::catalog::{self, esc};
use crate::variations;
use wprust_sdk::prelude::*;

pub const STATUSES: &[(&str, &str)] = &[
    ("pending", "Pending payment"),
    ("processing", "Processing"),
    ("on-hold", "On hold"),
    ("completed", "Completed"),
    ("cancelled", "Cancelled"),
    ("refunded", "Refunded"),
    ("failed", "Failed"),
];

pub fn status_label(s: &str) -> String {
    STATUSES.iter().find(|(k, _)| *k == s).map(|(_, l)| l.to_string()).unwrap_or_else(|| s.to_string())
}

pub fn gateway_title(host: &Host, id: &str) -> String {
    host.setting(&format!("shop_gateway_{id}"), "title").ok().and_then(|v| v.as_str().map(String::from)).filter(|s| !s.is_empty()).unwrap_or_else(|| match id {
        "bacs" => "Direct bank transfer".into(),
        "cheque" => "Check payments".into(),
        "cod" => "Cash on delivery".into(),
        other => other.to_string(),
    })
}

pub fn get(host: &Host, id: i64) -> PResult<Option<Json>> {
    Ok(host.post_get(id)?.filter(|p| p["type"].as_str() == Some("shop_order")))
}

pub fn items(host: &Host, order_id: i64) -> PResult<Vec<Json>> {
    host.table_select("order_items", &json!({"order_id": order_id}), Some("id"), Some(500))
}

pub fn notes(host: &Host, order_id: i64) -> PResult<Vec<Json>> {
    host.table_select("order_notes", &json!({"order_id": order_id}), Some("id desc"), Some(200))
}

pub fn add_note(host: &Host, order_id: i64, note: &str, to_customer: bool, by: &str) -> PResult<()> {
    host.table_insert("order_notes", &json!({"order_id": order_id, "note": note, "to_customer": to_customer, "added_by": by, "created_at": crate::products::now_utc(host)}))?;
    Ok(())
}

fn flag(order: &Json, key: &str) -> bool {
    order["meta"][key].as_bool().unwrap_or(false)
}

fn site_name(host: &Host) -> String {
    host.setting("general", "blogname").ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_else(|| "Shop".into())
}

pub fn admin_email(host: &Host) -> String {
    host.setting("shop_emails", "admin_recipient").ok().and_then(|v| v.as_str().map(String::from)).filter(|s| s.contains('@'))
        .or_else(|| host.setting("general", "admin_email").ok().and_then(|v| v.as_str().map(String::from)))
        .unwrap_or_default()
}

/// Adds to an integer counter meta (total_sales) atomically, creating it when missing.
pub fn add_counter(host: &Host, id: i64, key: &str, delta: i64) -> PResult<()> {
    if host.meta_add(id, key, delta, None)?.is_none() {
        let cur = host.meta_get("post", id, key)?.as_i64().unwrap_or(0);
        host.meta_set("post", id, key, &json!((cur + delta).max(0)))?;
    }
    Ok(())
}

/// The stocked item of a line: the variation when there is one, else the product.
fn stock_item(line: &Json) -> i64 {
    line["variation_id"].as_i64().filter(|v| *v > 0).or(line["product_id"].as_i64()).unwrap_or(0)
}

/// After a stock change: keep the stock status right, mail low / out of stock (WooCommerce thresholds).
fn after_stock_change(host: &Host, item_id: i64, new_qty: i64, old_qty: i64) -> PResult<()> {
    let Some(item) = host.post_get(item_id)? else { return Ok(()) };
    let st = variations::stock_status(&item, catalog::setting_i64(host, "no_stock_amount", 0));
    if item["meta"]["stock_status"].as_str() != Some(st.as_str()) {
        host.meta_set("post", item_id, "stock_status", &json!(st))?;
    }
    if let Some(parent) = item["parent_id"].as_i64().filter(|p| *p > 0 && item["type"].as_str() == Some("product_variation")) {
        variations::sync_parent(host, parent)?;
    }
    let low = item["meta"]["low_stock_amount"].as_i64().unwrap_or_else(|| catalog::setting_i64(host, "low_stock_amount", 2));
    let none = catalog::setting_i64(host, "no_stock_amount", 0);
    let to = admin_email(host);
    let name = item["title_raw"].as_str().unwrap_or("").to_string();
    if to.contains('@') {
        if new_qty <= none && old_qty > none {
            host.mail(&to, &format!("[{}] Product out of stock", site_name(host)), &format!("{name} is out of stock."))?;
        } else if new_qty <= low && old_qty > low {
            host.mail(&to, &format!("[{}] Product low in stock", site_name(host)), &format!("{name} is low in stock. There are {new_qty} left."))?;
        }
    }
    Ok(())
}

/// Reduces stock for every line once (flag `stock_reduced`). WooCommerce wc_reduce_stock_levels.
pub fn reduce_stock(host: &Host, order: &Json, by: &str) -> PResult<()> {
    let id = order["id"].as_i64().unwrap_or(0);
    if flag(order, "stock_reduced") {
        return Ok(());
    }
    let mut changes = Vec::new();
    for line in items(host, id)?.iter().filter(|l| l["item_type"].as_str() == Some("line_item")) {
        let item_id = stock_item(line);
        let Some(item) = host.post_get(item_id)? else { continue };
        if !item["meta"]["manage_stock"].as_bool().unwrap_or(false) {
            continue;
        }
        let q = line["quantity"].as_i64().unwrap_or(0);
        let old = item["meta"]["stock"].as_i64().unwrap_or(0);
        if let Some(new) = host.meta_add(item_id, "stock", -q, None)? {
            after_stock_change(host, item_id, new, old)?;
            changes.push(format!("{} ({}&rarr;{})", item["title_raw"].as_str().unwrap_or(""), old, new));
        }
    }
    host.meta_set("post", id, "stock_reduced", &json!(true))?;
    if !changes.is_empty() {
        add_note(host, id, &format!("Stock levels reduced: {}", changes.join(", ")), false, by)?;
    }
    Ok(())
}

/// Puts stock back when a reduced order is cancelled or fails (WooCommerce wc_increase_stock_levels).
pub fn restore_stock(host: &Host, order: &Json, by: &str) -> PResult<()> {
    let id = order["id"].as_i64().unwrap_or(0);
    if !flag(order, "stock_reduced") {
        return Ok(());
    }
    let mut changes = Vec::new();
    for line in items(host, id)?.iter().filter(|l| l["item_type"].as_str() == Some("line_item")) {
        let item_id = stock_item(line);
        let Some(item) = host.post_get(item_id)? else { continue };
        if !item["meta"]["manage_stock"].as_bool().unwrap_or(false) {
            continue;
        }
        let q = line["quantity"].as_i64().unwrap_or(0) - line["meta"]["refunded_qty"].as_i64().unwrap_or(0);
        if q <= 0 {
            continue;
        }
        let old = item["meta"]["stock"].as_i64().unwrap_or(0);
        if let Some(new) = host.meta_add(item_id, "stock", q, None)? {
            after_stock_change(host, item_id, new, old)?;
            changes.push(format!("{} ({}&rarr;{})", item["title_raw"].as_str().unwrap_or(""), old, new));
        }
    }
    host.meta_set("post", id, "stock_reduced", &json!(false))?;
    if !changes.is_empty() {
        add_note(host, id, &format!("Stock levels increased: {}", changes.join(", ")), false, by)?;
    }
    Ok(())
}

fn record_sales(host: &Host, order: &Json, sign: i64) -> PResult<()> {
    let id = order["id"].as_i64().unwrap_or(0);
    for line in items(host, id)?.iter().filter(|l| l["item_type"].as_str() == Some("line_item")) {
        let pid = line["product_id"].as_i64().unwrap_or(0);
        if pid > 0 {
            add_counter(host, pid, "total_sales", sign * line["quantity"].as_i64().unwrap_or(0))?;
        }
    }
    host.meta_set("post", id, "recorded_sales", &json!(sign > 0))?;
    Ok(())
}

/// Plain-text order details for the mails.
pub fn order_text(host: &Host, order: &Json) -> PResult<String> {
    let id = order["id"].as_i64().unwrap_or(0);
    let m = &order["meta"];
    let mut t = format!("Order #{id} ({})\n\n", order["date"].as_str().unwrap_or(""));
    for l in items(host, id)?.iter().filter(|l| l["item_type"].as_str() == Some("line_item")) {
        t.push_str(&format!("{} × {} = {}\n", l["name"].as_str().unwrap_or(""), l["quantity"], money_text(host, &l["total"], m["currency"].as_str().unwrap_or("EUR"))));
    }
    for s in items(host, id)?.iter().filter(|l| l["item_type"].as_str() == Some("tax")) {
        t.push_str(&format!("{}: {}\n", s["name"].as_str().unwrap_or("Tax"), money_text(host, &s["total"], m["currency"].as_str().unwrap_or("EUR"))));
    }
    for s in items(host, id)?.iter().filter(|l| l["item_type"].as_str() == Some("shipping")) {
        t.push_str(&format!("Shipping: {} {}\n", s["name"].as_str().unwrap_or(""), money_text(host, &s["total"], m["currency"].as_str().unwrap_or("EUR"))));
    }
    t.push_str(&format!("\nSubtotal: {}\nPayment method: {}\nTotal: {}\n", money_text(host, &m["subtotal"]["amount"], m["currency"].as_str().unwrap_or("EUR")), m["payment_method_title"].as_str().unwrap_or(""), money_text(host, &m["order_total"]["amount"], m["currency"].as_str().unwrap_or("EUR"))));
    let b = &m["billing"];
    t.push_str(&format!(
        "\nBilling address\n{} {}\n{}\n{} {}\n{}\n{}\n{}\n",
        b["first_name"].as_str().unwrap_or(""),
        b["last_name"].as_str().unwrap_or(""),
        b["address_1"].as_str().unwrap_or(""),
        b["postcode"].as_str().unwrap_or(""),
        b["city"].as_str().unwrap_or(""),
        b["country"].as_str().unwrap_or(""),
        b["phone"].as_str().unwrap_or(""),
        b["email"].as_str().unwrap_or("")
    ));
    let dl = crate::downloads::links(host, id)?;
    if !dl.is_empty() {
        t.push_str("\nDownloads\n");
        for (name, url, _) in dl {
            t.push_str(&format!("{name}: {url}\n"));
        }
    }
    if let Some(note) = m["customer_note"].as_str().filter(|n| !n.is_empty()) {
        t.push_str(&format!("\nNote: {note}\n"));
    }
    Ok(t)
}

pub fn money_text(host: &Host, amount: &Json, currency: &str) -> String {
    let a = amount.as_str().map(String::from).or_else(|| amount.as_f64().map(|f| format!("{f:.2}"))).unwrap_or_else(|| "0".into());
    match Money::parse(&a, currency) {
        Ok(m) => host.call("money.format", &json!({"money": m})).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or(a),
        Err(_) => a,
    }
}

fn gateway_instructions(host: &Host, gateway: &str) -> String {
    host.setting(&format!("shop_gateway_{gateway}"), "instructions").ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default()
}

fn mail_customer(host: &Host, order: &Json, subject: &str, heading: &str) -> PResult<()> {
    let to = order["meta"]["billing_email"].as_str().unwrap_or("");
    if !to.contains('@') {
        return Ok(());
    }
    let first = order["meta"]["billing"]["first_name"].as_str().unwrap_or("");
    let instr = gateway_instructions(host, order["meta"]["payment_method"].as_str().unwrap_or(""));
    let body = format!("{heading}\n\nHi {first},\n\n{}{}\n{}", if instr.is_empty() { String::new() } else { format!("{instr}\n\n") }, order_text(host, order)?, "Thanks for shopping with us.");
    host.mail(to, subject, &body)
}

fn mail_admin(host: &Host, order: &Json, subject: &str, intro: &str) -> PResult<()> {
    let to = admin_email(host);
    if !to.contains('@') {
        return Ok(());
    }
    host.mail(&to, subject, &format!("{intro}\n\n{}", order_text(host, order)?))
}

/// Changes the status and runs its side effects (spec §4.3). `by` = "system", "admin:<id>", "mcp".
pub fn set_status(host: &Host, order_id: i64, to: &str, note: Option<&str>, by: &str) -> PResult<()> {
    if !STATUSES.iter().any(|(k, _)| *k == to) {
        return Err(format!("422: unknown order status '{to}'"));
    }
    let Some(order) = get(host, order_id)? else { return Err(format!("404: order {order_id} not found")) };
    let from = order["meta"]["order_status"].as_str().unwrap_or("pending").to_string();
    if from == to {
        return Ok(());
    }
    host.meta_set("post", order_id, "order_status", &json!(to))?;
    let order = get(host, order_id)?.unwrap_or(order);
    let site = site_name(host);
    let paid_like = ["on-hold", "processing", "completed"];
    if paid_like.contains(&to) {
        reduce_stock(host, &order, by)?;
        let order = get(host, order_id)?.unwrap_or(order.clone());
        if !flag(&order, "recorded_sales") {
            record_sales(host, &order, 1)?;
        }
        if ["pending", "failed", "cancelled"].contains(&from.as_str()) && !flag(&order, "new_order_email_sent") {
            mail_admin(host, &order, &format!("[{site}]: New order #{order_id}"), "You've received the following order:")?;
            host.meta_set("post", order_id, "new_order_email_sent", &json!(true))?;
        }
        if ["processing", "completed"].contains(&to) {
            let fresh = get(host, order_id)?.unwrap_or(order.clone());
            crate::downloads::grant(host, &fresh)?;
        }
        let order = get(host, order_id)?.unwrap_or(order.clone());
        match to {
            "on-hold" | "processing" if from != "on-hold" && from != "processing" => mail_customer(host, &order, &format!("Your {site} order has been received!"), "Thank you for your order")?,
            "completed" => {
                host.meta_set("post", order_id, "date_completed", &json!(crate::products::now_utc(host)))?;
                mail_customer(host, &order, &format!("Your {site} order is now complete"), "Thanks for shopping with us")?;
            }
            _ => {}
        }
    }
    if ["cancelled", "failed"].contains(&to) && flag(&order, "recorded_coupon_usage") {
        crate::coupons::release_usage(host, order_id)?;
        host.meta_set("post", order_id, "recorded_coupon_usage", &json!(false))?;
    }
    if ["cancelled", "failed", "pending"].contains(&to) {
        restore_stock(host, &order, by)?;
        let order = get(host, order_id)?.unwrap_or(order.clone());
        if to == "cancelled" && flag(&order, "recorded_sales") && ["completed", "processing", "on-hold"].contains(&from.as_str()) {
            record_sales(host, &order, -1)?;
        }
        if to == "cancelled" && ["processing", "on-hold", "pending"].contains(&from.as_str()) {
            mail_admin(host, &order, &format!("[{site}]: Order #{order_id} has been cancelled"), &format!("Notification to let you know &mdash; order #{order_id} belonging to the customer has been cancelled."))?;
        }
        if to == "cancelled" && ["processing", "on-hold"].contains(&from.as_str()) {
            mail_customer(host, &order, &format!("Your {site} order #{order_id} has been cancelled"), "Order Cancelled")?;
        }
        if to == "failed" && ["pending", "on-hold"].contains(&from.as_str()) {
            mail_admin(host, &order, &format!("[{site}]: Order #{order_id} has failed"), &format!("Payment for order #{order_id} has failed."))?;
        }
    }
    host.do_action("shop_order_status_changed", &json!({"order_id": order_id, "from": from, "to": to, "by": by}))?;
    let msg = format!("Order status changed from {} to {}.", status_label(&from), status_label(to));
    add_note(host, order_id, &match note {
        Some(n) if !n.is_empty() => format!("{} {msg}", esc(n)),
        _ => msg,
    }, false, by)?;
    Ok(())
}

/// Cron every 5 minutes: unpaid checkout orders older than hold_stock_minutes are cancelled.
pub fn cancel_unpaid(host: &Host) -> PResult<String> {
    let minutes = catalog::setting_i64(host, "hold_stock_minutes", 60);
    if minutes <= 0 {
        return Ok("hold stock is off".into());
    }
    let limit = crate::cart::add_seconds(&crate::products::now_utc(host), -minutes * 60);
    let spec: QuerySpec = serde_json::from_value(json!({"type": "shop_order", "status": "any", "limit": 100, "date_to": limit, "meta": [{"key": "order_status", "op": "eq", "value": "pending"}, {"key": "created_via", "op": "eq", "value": "checkout"}]})).map_err(|e| e.to_string())?;
    let mut n = 0;
    for o in host.query(&spec)?.items {
        let id = o["id"].as_i64().unwrap_or(0);
        if o["date"].as_str().map(|d| d <= limit.as_str()).unwrap_or(false) {
            set_status(host, id, "cancelled", Some("Unpaid order cancelled - time limit reached."), "system")?;
            n += 1;
        }
    }
    Ok(format!("{n} unpaid orders cancelled"))
}

// ---------------------------------------------------------------------------
// Refunds (stage 6): manual refunds with optional restock (WooCommerce wc_create_refund)
// ---------------------------------------------------------------------------

pub fn refunds(host: &Host, order_id: i64) -> PResult<Vec<Json>> {
    host.table_select("refunds", &json!({"order_id": order_id}), Some("id"), Some(200))
}

fn dec(v: &Json) -> String {
    v.as_str().map(String::from).or_else(|| v.as_f64().map(|f| f.to_string())).unwrap_or_else(|| "0".into())
}

/// Already refunded total of an order (sum of its refund rows).
pub fn refunded_total(host: &Host, order: &Json) -> PResult<Money> {
    let cur = order["meta"]["currency"].as_str().unwrap_or("EUR");
    let mut sum = Money::parse("0", cur).map_err(|e| e.to_string())?;
    for r in refunds(host, order["id"].as_i64().unwrap_or(0))? {
        let m = Money::parse(&dec(&r["amount"]), cur).map_err(|e| e.to_string())?;
        sum = sum.checked_add(&m).map_err(|e| e.to_string())?;
    }
    Ok(sum)
}

/// Refunds `lines` ([(item id, qty)]) and/or an amount. Amount empty = the value of the lines.
/// Errors "422: …" for an invalid amount or quantity (the order stays unchanged).
pub fn refund(host: &Host, order_id: i64, lines: &[(i64, i64)], amount: Option<&str>, reason: &str, restock: bool, by: &str) -> PResult<Json> {
    let Some(order) = get(host, order_id)? else { return Err(format!("404: order {order_id} not found")) };
    let m = &order["meta"];
    let cur = m["currency"].as_str().unwrap_or("EUR").to_string();
    let total = Money::parse(&dec(&m["order_total"]["amount"]), &cur).map_err(|e| e.to_string())?;
    let before = refunded_total(host, &order)?;
    let remaining = total.checked_sub(&before).map_err(|e| e.to_string())?;
    let all = items(host, order_id)?;
    let mut value = Money::parse("0", &cur).map_err(|e| e.to_string())?;
    let mut picked: Vec<(Json, i64)> = Vec::new();
    for (item_id, qty) in lines.iter().filter(|(_, q)| *q > 0) {
        let Some(line) = all.iter().find(|l| l["id"].as_i64() == Some(*item_id) && l["item_type"].as_str() == Some("line_item")) else {
            return Err(format!("422: order item {item_id} not found"));
        };
        let left = line["quantity"].as_i64().unwrap_or(0) - line["meta"]["refunded_qty"].as_i64().unwrap_or(0);
        if *qty > left {
            return Err(format!("422: Invalid refund quantity for {} ({left} left)", line["name"].as_str().unwrap_or("")));
        }
        let unit = Money::parse(&dec(&line["meta"]["unit"]), &cur).map_err(|e| e.to_string())?;
        value = value.checked_add(&unit.times(*qty).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        picked.push((line.clone(), *qty));
    }
    let amount = match amount.map(str::trim).filter(|a| !a.is_empty()) {
        Some(a) => Money::parse(&a.replace(',', "."), &cur).map_err(|_| "422: Invalid refund amount".to_string())?,
        None => value,
    };
    if amount.is_zero() || amount.is_negative() || amount.checked_cmp(&remaining).map(|o| o.is_gt()).unwrap_or(true) {
        return Err("422: Invalid refund amount".into());
    }
    let now = crate::products::now_utc(host);
    let line_json: Vec<Json> = picked.iter().map(|(l, q)| json!({"item_id": l["id"], "qty": q})).collect();
    let refund_id = host.table_insert("refunds", &json!({"order_id": order_id, "amount": amount.amount().to_string(), "reason": reason, "refunded_by": 0, "lines": line_json, "restocked": restock, "created_at": now}))?;
    for (line, q) in &picked {
        let mut meta = line["meta"].clone();
        if !meta.is_object() {
            meta = json!({});
        }
        meta["refunded_qty"] = json!(meta["refunded_qty"].as_i64().unwrap_or(0) + q);
        host.table_update("order_items", &json!({"meta": meta}), &json!({"id": line["id"]}))?;
        if restock {
            let item_id = stock_item(line);
            if let Some(item) = host.post_get(item_id)? {
                if item["meta"]["manage_stock"].as_bool().unwrap_or(false) {
                    let old = item["meta"]["stock"].as_i64().unwrap_or(0);
                    if let Some(new) = host.meta_add(item_id, "stock", *q, None)? {
                        after_stock_change(host, item_id, new, old)?;
                        add_note(host, order_id, &format!("Item #{item_id} stock increased from {old} to {new}."), false, by)?;
                    }
                }
            }
        }
    }
    let after = before.checked_add(&amount).map_err(|e| e.to_string())?;
    host.meta_set("post", order_id, "refunded_total", &serde_json::to_value(after).unwrap_or(Json::Null))?;
    let shown = money_text(host, &json!(amount.amount().to_string()), &cur);
    add_note(host, order_id, &format!("Refunded {shown}{}", if reason.trim().is_empty() { String::new() } else { format!(" &ndash; {}", esc(reason.trim())) }), false, by)?;
    host.do_action("shop_order_refunded", &json!({"order_id": order_id, "refund_id": refund_id, "amount": amount.amount().to_string()}))?;
    let site = site_name(host);
    let full = after.checked_cmp(&total).map(|o| o.is_ge()).unwrap_or(false);
    let order = get(host, order_id)?.unwrap_or(order);
    if full {
        set_status(host, order_id, "refunded", Some("Order status set to refunded."), by)?;
        mail_customer(host, &order, &format!("Your {site} order #{order_id} has been refunded"), "Order Refunded")?;
    } else {
        mail_customer(host, &order, &format!("Your {site} order #{order_id} has been partially refunded"), "Partial Refund")?;
    }
    let status = get(host, order_id)?.map(|o| o["meta"]["order_status"].as_str().unwrap_or("").to_string()).unwrap_or_default();
    Ok(json!({"refund_id": refund_id, "amount": amount.amount().to_string(), "remaining": total.checked_sub(&after).map(|r| r.amount().to_string()).unwrap_or_default(), "status": status}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels() {
        assert_eq!(status_label("on-hold"), "On hold");
        assert_eq!(status_label("pending"), "Pending payment");
        assert_eq!(status_label("weird"), "weird");
    }
}
