//! Downloadable products (stage 10): `downloads` = [{id, name, media_id | url}] with a download limit and an
//! expiry in days. Paid orders (processing / completed) grant one permission per file with its own random
//! token (not the order key + email as WooCommerce); `/shop/download/{token}` checks the order status,
//! the expiry and the remaining downloads, logs the download and redirects to the file (WooCommerce
//! "redirect only" method — no remote fetch on behalf of the buyer). Files: media of the site only.

use crate::catalog::esc;
use wprust_sdk::prelude::*;

pub fn is_downloadable(item: &Json) -> bool {
    item["meta"]["downloadable"].as_bool().unwrap_or(false)
}

pub fn is_virtual(item: &Json) -> bool {
    item["meta"]["virtual"].as_bool().unwrap_or(false)
}

/// Files of an item; a variation without its own files uses the product's.
fn files(item: &Json, product: &Json) -> Vec<Json> {
    let own = item["meta"]["downloads"].as_array().cloned().unwrap_or_default();
    if own.is_empty() && item["id"] != product["id"] {
        return product["meta"]["downloads"].as_array().cloned().unwrap_or_default();
    }
    own
}

/// WooCommerce needs_processing: false when every line is virtual and downloadable.
pub fn needs_processing(host: &Host, order_id: i64) -> PResult<bool> {
    for l in crate::orders::items(host, order_id)?.iter().filter(|l| l["item_type"].as_str() == Some("line_item")) {
        let id = l["variation_id"].as_i64().filter(|v| *v > 0).or(l["product_id"].as_i64()).unwrap_or(0);
        let Some(item) = host.post_get(id)? else { return Ok(true) };
        if !(is_virtual(&item) && is_downloadable(&item)) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Grants the permissions of a paid order once (flag download_permissions_granted).
pub fn grant(host: &Host, order: &Json) -> PResult<usize> {
    let oid = order["id"].as_i64().unwrap_or(0);
    if order["meta"]["download_permissions_granted"].as_bool().unwrap_or(false) {
        return Ok(0);
    }
    let now = crate::products::now_utc(host);
    let email = order["meta"]["billing_email"].as_str().unwrap_or("").to_string();
    let user = order["meta"]["customer_id"].as_i64().unwrap_or(0);
    let mut n = 0;
    for l in crate::orders::items(host, oid)?.iter().filter(|l| l["item_type"].as_str() == Some("line_item")) {
        let pid = l["product_id"].as_i64().unwrap_or(0);
        let iid = l["variation_id"].as_i64().filter(|v| *v > 0).unwrap_or(pid);
        let (Some(item), Some(product)) = (host.post_get(iid)?, host.post_get(pid)?) else { continue };
        if !is_downloadable(&item) {
            continue;
        }
        let limit = item["meta"]["download_limit"].as_i64().or(product["meta"]["download_limit"].as_i64()).filter(|v| *v > 0);
        let expiry = item["meta"]["download_expiry"].as_i64().or(product["meta"]["download_expiry"].as_i64()).filter(|v| *v > 0);
        for f in files(&item, &product) {
            let token = host.random_token(32)?;
            host.table_insert(
                "download_permissions",
                &json!({"download_id": f["id"].as_str().unwrap_or(""), "product_id": iid, "order_id": oid, "user_id": user, "email": email, "token": token,
                        "downloads_remaining": limit, "granted_at": now, "expires_at": expiry.map(|d| crate::cart::add_seconds(&now, d * 86400)), "download_count": 0}),
            )?;
            n += 1;
        }
    }
    host.meta_set("post", oid, "download_permissions_granted", &json!(true))?;
    if n > 0 {
        crate::orders::add_note(host, oid, &format!("{n} download permission(s) granted."), false, "system")?;
    }
    Ok(n)
}

/// Payment received (WooCommerce WC_Order::payment_complete): date paid, transaction id, then
/// processing — or completed when nothing needs processing (all virtual + downloadable).
pub fn payment_complete(host: &Host, order_id: i64, transaction_id: &str, by: &str) -> PResult<String> {
    let Some(order) = crate::orders::get(host, order_id)? else { return Err(format!("404: order {order_id} not found")) };
    let st = order["meta"]["order_status"].as_str().unwrap_or("pending");
    if !["pending", "on-hold", "failed"].contains(&st) {
        return Ok(st.to_string());
    }
    host.meta_set("post", order_id, "date_paid", &json!(crate::products::now_utc(host)))?;
    if !transaction_id.is_empty() {
        host.meta_set("post", order_id, "transaction_id", &json!(transaction_id))?;
    }
    let to = if needs_processing(host, order_id)? { "processing" } else { "completed" };
    crate::orders::set_status(host, order_id, to, Some("Payment complete."), by)?;
    host.do_action("shop_payment_complete", &json!({"order_id": order_id, "transaction_id": transaction_id}))?;
    Ok(to.to_string())
}

pub fn permissions_of_order(host: &Host, order_id: i64) -> PResult<Vec<Json>> {
    host.table_select("download_permissions", &json!({"order_id": order_id}), Some("id"), Some(200))
}

/// The links of an order (thank-you page, My Account, the completed mail).
pub fn links(host: &Host, order_id: i64) -> PResult<Vec<(String, String, String)>> {
    let site = host.site().ok().and_then(|s| s["url"].as_str().map(|u| u.trim_end_matches('/').to_string())).unwrap_or_default();
    let mut out = Vec::new();
    for p in permissions_of_order(host, order_id)? {
        let Some(item) = host.post_get(p["product_id"].as_i64().unwrap_or(0))? else { continue };
        let product = item["parent_id"].as_i64().filter(|x| *x > 0).and_then(|x| host.post_get(x).ok().flatten()).unwrap_or(item.clone());
        let name = files(&item, &product).iter().find(|f| f["id"].as_str() == p["download_id"].as_str()).and_then(|f| f["name"].as_str().map(String::from)).unwrap_or_else(|| "Download".into());
        let left = match p["downloads_remaining"].as_i64() {
            Some(n) => n.to_string(),
            None => "∞".into(),
        };
        out.push((name, format!("{site}/shop/download/{}", p["token"].as_str().unwrap_or("")), left));
    }
    Ok(out)
}

pub fn links_html(host: &Host, order_id: i64) -> PResult<String> {
    let l = links(host, order_id)?;
    if l.is_empty() {
        return Ok(String::new());
    }
    let rows: String = l.iter().map(|(n, u, left)| format!("<tr><td class=\"download-file\"><a href=\"{}\" class=\"woocommerce-MyAccount-downloads-file button alt\">{}</a></td><td class=\"download-remaining\">{left}</td></tr>", esc(u), esc(n))).collect();
    Ok(format!("<section class=\"woocommerce-order-downloads\"><h2 class=\"woocommerce-order-downloads__title\">Downloads</h2><table class=\"woocommerce-table woocommerce-table--order-downloads shop_table order_details\"><thead><tr><th>File</th><th>Downloads remaining</th></tr></thead><tbody>{rows}</tbody></table></section>"))
}

fn text(status: u16, s: &str) -> Response {
    Response::text(status, s)
}

/// GET /shop/download/{token}
pub fn route(host: &Host, req: Request) -> PResult<Response> {
    let token = req.params.get("token").cloned().unwrap_or_default();
    if token.len() != 64 || !token.chars().all(|c| c.is_ascii_hexdigit()) {
        return Ok(text(404, "Invalid download link."));
    }
    let Some(p) = host.table_select("download_permissions", &json!({"token": token}), None, Some(1))?.into_iter().next() else { return Ok(text(404, "Invalid download link.")) };
    let Some(order) = crate::orders::get(host, p["order_id"].as_i64().unwrap_or(0))? else { return Ok(text(404, "Invalid download link.")) };
    if !["processing", "completed"].contains(&order["meta"]["order_status"].as_str().unwrap_or("")) {
        return Ok(text(403, "Sorry, this order is not paid for yet."));
    }
    let now = crate::products::now_utc(host);
    if p["expires_at"].as_str().filter(|e| !e.is_empty()).map(|e| e <= now.as_str()).unwrap_or(false) {
        return Ok(text(403, "Sorry, this download has expired"));
    }
    let uid = p["user_id"].as_i64().unwrap_or(0);
    if uid > 0 && host.setting("shop_products", "downloads_require_login").ok().and_then(|v| v.as_bool()).unwrap_or(false) && req.user_id != Some(uid) {
        return Ok(text(403, "You must be logged in to download files."));
    }
    let id = p["id"].as_i64().unwrap_or(0);
    if let Some(left) = p["downloads_remaining"].as_i64() {
        if left <= 0 {
            return Ok(text(403, "Sorry, you have reached your download limit for this file"));
        }
        // Optimistic: only the request that still sees the same count takes a download.
        if host.table_update("download_permissions", &json!({"downloads_remaining": left - 1}), &json!({"id": id, "downloads_remaining": left}))? == 0 {
            return Ok(text(403, "Sorry, you have reached your download limit for this file"));
        }
    }
    host.table_update("download_permissions", &json!({"download_count": p["download_count"].as_i64().unwrap_or(0) + 1}), &json!({"id": id}))?;
    host.table_insert("download_log", &json!({"permission_id": id, "user_id": req.user_id.unwrap_or(0), "at": now}))?;
    let Some(item) = host.post_get(p["product_id"].as_i64().unwrap_or(0))? else { return Ok(text(404, "File not found.")) };
    let product = item["parent_id"].as_i64().filter(|x| *x > 0).and_then(|x| host.post_get(x).ok().flatten()).unwrap_or(item.clone());
    let Some(file) = files(&item, &product).into_iter().find(|f| f["id"].as_str() == p["download_id"].as_str()) else { return Ok(text(404, "File not found.")) };
    let url = match file["media_id"].as_i64() {
        Some(m) => host.call("media.get", &json!({"id": m}))?["url"].as_str().map(String::from),
        None => None,
    };
    let Some(url) = url else { return Ok(text(404, "File not found.")) };
    let mut r = Response::text(302, "");
    r.headers.insert("location".into(), url);
    r.headers.insert("cache-control".into(), "no-store".into());
    Ok(r)
}

/// products.save helper: downloads with ids (uuid-like random ids for new files).
pub fn clean_downloads(host: &Host, list: &[Json]) -> PResult<Json> {
    let mut out = Vec::new();
    for f in list.iter().take(20) {
        let media = f["media_id"].as_i64();
        if media.is_none() {
            return Err("422: a download needs media_id (files of the media library only)".into());
        }
        let id = match f["id"].as_str().filter(|s| !s.is_empty()) {
            Some(s) => s.to_string(),
            None => host.random_token(16)?,
        };
        out.push(json!({"id": id, "name": f["name"].as_str().unwrap_or("Download"), "media_id": media}));
    }
    Ok(json!(out))
}
