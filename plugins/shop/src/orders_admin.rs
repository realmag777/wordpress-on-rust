//! Admin "Orders" screen (stage 6), like WooCommerce's HPOS page (admin.php?page=wc-orders): status views
//! with counts, search, bulk status changes, and the edit view with status, billing, items, manual
//! refunds with restock, notes and order actions. A plugin admin page (no JS), until core P6/P7.

use crate::catalog::esc;
use crate::orders::{self, STATUSES};
use wprust_sdk::prelude::*;

const PER_PAGE: u32 = 20;

fn arr(input: &Json, k: &str) -> Vec<String> {
    match &input[k] {
        Json::Array(a) => a.iter().map(|v| v.as_str().map(String::from).unwrap_or_else(|| v.to_string())).collect(),
        Json::String(s) => vec![s.clone()],
        _ => vec![],
    }
}

fn hidden(name: &str, value: &str) -> String {
    format!("<input type=\"hidden\" name=\"{name}\" value=\"{}\">", esc(value))
}

fn status_mark(s: &str) -> String {
    format!("<mark class=\"order-status status-{}\"><span>{}</span></mark>", esc(s), esc(&orders::status_label(s)))
}

fn count_by_status(host: &Host) -> PResult<Vec<(String, u64)>> {
    let mut out = Vec::new();
    for (k, _) in STATUSES {
        let spec: QuerySpec = serde_json::from_value(json!({"type": "shop_order", "status": "any", "limit": 1, "count_only": true, "meta": [{"key": "order_status", "op": "eq", "value": k}]})).map_err(|e| e.to_string())?;
        out.push((k.to_string(), host.query(&spec)?.total));
    }
    Ok(out)
}

pub fn page(host: &Host, req: AdminPageRequest) -> PResult<AdminPageResponse> {
    let input = &req.input;
    if input["action"].as_str() == Some("edit") {
        return edit(host, &req);
    }
    let mut notice = None;
    // Bulk actions: one status change per order (each with its own side effects and note).
    if req.method == "POST" {
        let action = input["bulk_action"].as_str().unwrap_or("");
        if let Some(to) = action.strip_prefix("mark_") {
            let ids: Vec<i64> = arr(input, "order_ids").iter().filter_map(|s| s.parse().ok()).collect();
            let mut n = 0;
            for id in &ids {
                if orders::set_status(host, *id, to, Some("Order status changed by bulk edit:"), &format!("admin:{}", req.user_id)).is_ok() {
                    n += 1;
                }
            }
            notice = Some(format!("{n} order status changed."));
        }
    }
    let current = input["status"].as_str().filter(|s| STATUSES.iter().any(|(k, _)| k == s)).map(String::from);
    let paged = input["paged"].as_i64().unwrap_or(1).max(1) as u32;
    let search = input["s"].as_str().unwrap_or("").trim().to_string();
    let mut meta = Vec::new();
    if let Some(s) = &current {
        meta.push(json!({"key": "order_status", "op": "eq", "value": s}));
    }
    let mut spec = json!({"type": "shop_order", "status": "any", "limit": PER_PAGE, "page": paged, "order": "date_desc", "meta": meta});
    if !search.is_empty() {
        if let Ok(id) = search.trim_start_matches('#').parse::<i64>() {
            spec["ids"] = json!([id]);
        } else {
            // Billing name or email (indexed meta), like the WooCommerce order search.
            let by = if search.contains('@') { "billing_email" } else { "billing_name" };
            let mut m = spec["meta"].as_array().cloned().unwrap_or_default();
            m.push(json!({"key": by, "op": "like", "value": if by == "billing_email" { search.to_lowercase() } else { search.clone() }}));
            spec["meta"] = json!(m);
        }
    }
    let res = host.query(&serde_json::from_value(spec).map_err(|e| e.to_string())?)?;
    let counts = count_by_status(host)?;
    let all: u64 = counts.iter().map(|(_, n)| n).sum();
    let mut views = vec![format!("<li class=\"all\"><a href=\"plugin?page=shop-orders\"{}>All <span class=\"count\">({all})</span></a>", if current.is_none() { " class=\"current\" aria-current=\"page\"" } else { "" })];
    for (k, n) in &counts {
        if *n == 0 {
            continue;
        }
        views.push(format!("<li class=\"{k}\"><a href=\"plugin?page=shop-orders&amp;status={k}\"{}>{} <span class=\"count\">({n})</span></a>", if current.as_deref() == Some(k.as_str()) { " class=\"current\" aria-current=\"page\"" } else { "" }, esc(&orders::status_label(k))));
    }
    let mut rows = String::new();
    for o in &res.items {
        let m = &o["meta"];
        let id = o["id"].as_i64().unwrap_or(0);
        let st = m["order_status"].as_str().unwrap_or("pending");
        rows.push_str(&format!(
            "<tr id=\"order-{id}\" class=\"order-{id} type-shop_order status-{st}\"><th scope=\"row\" class=\"check-column\"><input type=\"checkbox\" name=\"order_ids[]\" value=\"{id}\" id=\"cb-select-{id}\"><label for=\"cb-select-{id}\" class=\"screen-reader-text\">Select order #{id}</label></th>\
             <td class=\"order_number column-order_number column-primary\"><a href=\"plugin?page=shop-orders&amp;action=edit&amp;id={id}\" class=\"order-view\"><strong>#{id} {name}</strong></a></td>\
             <td class=\"order_date column-order_date\"><time datetime=\"{date}\">{date}</time></td><td class=\"order_status column-order_status\">{mark}</td>\
             <td class=\"order_total column-order_total\"><span class=\"amount\">{total}</span></td></tr>",
            name = esc(m["billing_name"].as_str().unwrap_or("")),
            date = esc(o["date"].as_str().unwrap_or("")),
            mark = status_mark(st),
            total = esc(&orders::money_text(host, &m["order_total"]["amount"], m["currency"].as_str().unwrap_or("EUR"))),
        ));
    }
    if rows.is_empty() {
        rows = "<tr class=\"no-items\"><td class=\"colspanchange\" colspan=\"5\">No orders found.</td></tr>".into();
    }
    let bulk: String = [("mark_processing", "Change status to processing"), ("mark_on-hold", "Change status to on-hold"), ("mark_completed", "Change status to completed"), ("mark_cancelled", "Change status to cancelled")]
        .iter()
        .map(|(v, l)| format!("<option value=\"{v}\">{l}</option>"))
        .collect();
    let pages = res.pages.max(1);
    let base = format!("plugin?page=shop-orders{}{}", current.as_ref().map(|s| format!("&amp;status={s}")).unwrap_or_default(), if search.is_empty() { String::new() } else { format!("&amp;s={}", esc(&search)) });
    let pager = if pages > 1 {
        format!(
            "<span class=\"pagination-links\">{}{} <span class=\"paging-input\">{paged} of <span class=\"total-pages\">{pages}</span></span> {}</span>",
            if paged > 1 { format!("<a class=\"prev-page button\" href=\"{base}&amp;paged={}\">&lsaquo;</a>", paged - 1) } else { String::new() },
            "",
            if paged < pages { format!("<a class=\"next-page button\" href=\"{base}&amp;paged={}\">&rsaquo;</a>", paged + 1) } else { String::new() }
        )
    } else {
        String::new()
    };
    let html = format!(
        "<ul class=\"subsubsub\">{views}</ul>\
         <form method=\"get\" action=\"plugin\" class=\"search-form\">{hp}{hs}<p class=\"search-box\"><label class=\"screen-reader-text\" for=\"orders-search-input\">Search orders:</label><input type=\"search\" id=\"orders-search-input\" name=\"s\" value=\"{search}\"> <button type=\"submit\" class=\"button\" id=\"search-submit\">Search orders</button></p></form>\
         <form method=\"post\" id=\"orders-filter\">{nonce}<div class=\"tablenav top\"><div class=\"alignleft actions bulkactions\"><label for=\"bulk-action-selector-top\" class=\"screen-reader-text\">Select bulk action</label><select name=\"bulk_action\" id=\"bulk-action-selector-top\"><option value=\"\">Bulk actions</option>{bulk}</select> <button type=\"submit\" id=\"doaction\" class=\"button action\">Apply</button></div>\
         <div class=\"tablenav-pages\"><span class=\"displaying-num\">{n} items</span> {pager}</div><br class=\"clear\"></div>\
         <table class=\"wp-list-table widefat fixed striped table-view-list orders wc-orders-list-table\"><thead><tr><td id=\"cb\" class=\"manage-column column-cb check-column\"><input id=\"cb-select-all-1\" type=\"checkbox\"><label for=\"cb-select-all-1\" class=\"screen-reader-text\">Select All</label></td><th scope=\"col\" class=\"manage-column column-order_number column-primary\">Order</th><th scope=\"col\" class=\"manage-column column-order_date\">Date</th><th scope=\"col\" class=\"manage-column column-order_status\">Status</th><th scope=\"col\" class=\"manage-column column-order_total\">Total</th></tr></thead>\
         <tbody id=\"the-list\">{rows}</tbody></table></form>",
        views = views.join(" |</li>") + "</li>",
        hp = hidden("page", "shop-orders"),
        hs = current.as_ref().map(|s| hidden("status", s)).unwrap_or_default(),
        search = esc(&search),
        nonce = hidden("_wpnonce", &req.nonce),
        n = res.total,
    );
    Ok(AdminPageResponse { html, redirect: None, notice })
}

fn edit(host: &Host, req: &AdminPageRequest) -> PResult<AdminPageResponse> {
    let input = &req.input;
    let id = input["id"].as_i64().unwrap_or(0);
    let by = format!("admin:{}", req.user_id);
    let Some(mut order) = orders::get(host, id)? else {
        return Ok(AdminPageResponse { html: "<div class=\"notice notice-error\"><p>You attempted to edit an order that does not exist. Perhaps it was deleted?</p></div>".into(), redirect: None, notice: None });
    };
    let mut notice = None;
    if req.method == "POST" {
        let r: PResult<String> = match input["do"].as_str().unwrap_or("save") {
            "refund" => {
                let ids = arr(input, "refund_item");
                let qtys = arr(input, "refund_qty");
                let lines: Vec<(i64, i64)> = ids.iter().zip(qtys.iter()).filter_map(|(i, q)| Some((i.parse().ok()?, q.trim().parse().ok()?))).collect();
                orders::refund(host, id, &lines, input["refund_amount"].as_str(), input["refund_reason"].as_str().unwrap_or(""), input["restock_refunded_items"].as_str() == Some("1"), &by)
                    .map(|r| format!("Refund of {} created.", orders::money_text(host, &r["amount"], order["meta"]["currency"].as_str().unwrap_or("EUR"))))
            }
            "note" => {
                let note = input["order_note"].as_str().unwrap_or("").trim().to_string();
                if note.is_empty() {
                    Err("Please enter a note.".into())
                } else {
                    let to_customer = input["order_note_type"].as_str() == Some("customer");
                    orders::add_note(host, id, &esc(&note), to_customer, &by)?;
                    if to_customer {
                        let to = order["meta"]["billing_email"].as_str().unwrap_or("").to_string();
                        if to.contains('@') {
                            host.mail(&to, &format!("Note added to your order #{id}"), &format!("The following note has been added to your order:\n\n{note}\n\n{}", orders::order_text(host, &order)?))?;
                        }
                    }
                    Ok("Note added.".into())
                }
            }
            _ => {
                // Billing fields, then the order action, then the status (WooCommerce save order).
                let mut billing = order["meta"]["billing"].clone();
                if !billing.is_object() {
                    billing = json!({});
                }
                let mut changed = false;
                for (k, _, _, _) in crate::checkout::FIELDS {
                    if let Some(v) = input[format!("billing_{k}")].as_str() {
                        if billing[*k].as_str() != Some(v.trim()) {
                            billing[*k] = json!(v.trim().chars().take(200).collect::<String>());
                            changed = true;
                        }
                    }
                }
                if changed {
                    host.meta_set("post", id, "billing", &billing)?;
                    host.meta_set("post", id, "billing_email", &json!(billing["email"].as_str().unwrap_or("").to_lowercase()))?;
                    host.meta_set("post", id, "billing_name", &json!(format!("{} {}", billing["first_name"].as_str().unwrap_or(""), billing["last_name"].as_str().unwrap_or(""))))?;
                }
                match input["wc_order_action"].as_str().unwrap_or("") {
                    "send_order_details" => {
                        let to = billing["email"].as_str().unwrap_or("").to_string();
                        if to.contains('@') {
                            host.mail(&to, &format!("Details for order #{id} on {}", host.setting("general", "blogname").ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default()), &orders::order_text(host, &order)?)?;
                            orders::add_note(host, id, "Order details manually sent to customer.", false, &by)?;
                        }
                    }
                    "send_order_details_admin" => {
                        let to = orders::admin_email(host);
                        if to.contains('@') {
                            host.mail(&to, &format!("[{}]: New order #{id}", host.setting("general", "blogname").ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default()), &orders::order_text(host, &order)?)?;
                            orders::add_note(host, id, "Order details manually sent to admin.", false, &by)?;
                        }
                    }
                    _ => {}
                }
                if let Some(st) = input["order_status"].as_str() {
                    orders::set_status(host, id, st, Some("Order status changed by the administrator."), &by)?;
                }
                Ok("Order updated.".into())
            }
        };
        notice = Some(match r {
            Ok(m) => m,
            Err(e) => format!("Error: {}", e.trim_start_matches(|c: char| c.is_ascii_digit() || c == ':' || c == ' ')),
        });
        order = orders::get(host, id)?.unwrap_or(order);
    }
    let m = &order["meta"];
    let cur = m["currency"].as_str().unwrap_or("EUR").to_string();
    let st = m["order_status"].as_str().unwrap_or("pending");
    let nonce = hidden("_wpnonce", &req.nonce);
    let base_fields = format!("{nonce}{}{}{}", hidden("page", "shop-orders"), hidden("action", "edit"), hidden("id", &id.to_string()));
    let status_opts: String = STATUSES.iter().map(|(k, l)| format!("<option value=\"{k}\"{}>{l}</option>", if *k == st { " selected" } else { "" })).collect();
    let b = &m["billing"];
    let billing_fields: String = crate::checkout::FIELDS
        .iter()
        .map(|(k, label, _, _)| format!("<p class=\"form-field\"><label for=\"_billing_{k}\">{label}</label><input type=\"text\" class=\"short\" name=\"billing_{k}\" id=\"_billing_{k}\" value=\"{}\"></p>", esc(b[*k].as_str().unwrap_or(""))))
        .collect();
    let items = orders::items(host, id)?;
    let mut rows = String::new();
    // Refund quantities live in the refund form itself (the admin sanitizer drops form= attributes).
    let mut refund_rows = String::new();
    for l in items.iter().filter(|l| l["item_type"].as_str() == Some("line_item")) {
        let iid = l["id"].as_i64().unwrap_or(0);
        let q = l["quantity"].as_i64().unwrap_or(0);
        let refunded = l["meta"]["refunded_qty"].as_i64().unwrap_or(0);
        let attrs = l["meta"]["attributes"].as_str().unwrap_or("");
        let name = esc(l["name"].as_str().unwrap_or(""));
        rows.push_str(&format!(
            "<tr class=\"item\" data-order_item_id=\"{iid}\"><td class=\"name\">{name}{attrs}{sku}</td><td class=\"item_cost\"><span class=\"amount\">{unit}</span></td><td class=\"quantity\">&times; {q}{rq}</td><td class=\"line_cost\"><span class=\"amount\">{total}</span></td></tr>",
            attrs = if attrs.is_empty() { String::new() } else { format!("<div class=\"view\"><small>{}</small></div>", esc(attrs)) },
            sku = l["meta"]["sku"].as_str().filter(|s| !s.is_empty()).map(|s| format!("<div class=\"wc-order-item-sku\"><strong>SKU:</strong> {}</div>", esc(s))).unwrap_or_default(),
            unit = esc(&orders::money_text(host, &l["meta"]["unit"], &cur)),
            rq = if refunded > 0 { format!(" <small class=\"refunded\">&minus;{refunded}</small>") } else { String::new() },
            total = esc(&orders::money_text(host, &l["total"], &cur)),
        ));
        refund_rows.push_str(&format!(
            "<tr><td>{name}</td><td>&times; {q}{done}</td><td>{hid}<input type=\"number\" name=\"refund_qty[]\" min=\"0\" max=\"{left}\" step=\"1\" value=\"\" class=\"refund_order_item_qty\" style=\"width:70px\"></td></tr>",
            done = if refunded > 0 { format!(" (&minus;{refunded} refunded)") } else { String::new() },
            hid = hidden("refund_item[]", &iid.to_string()),
            left = q - refunded,
        ));
    }
    let refunded = orders::refunded_total(host, &order)?;
    let total_txt = orders::money_text(host, &m["order_total"]["amount"], &cur);
    let refunded_txt = if refunded.is_zero() { String::new() } else { format!("<tr><td class=\"label refunded-total\">Refunded:</td><td class=\"total refunded-total\">&minus;<span class=\"amount\">{}</span></td></tr>", esc(&orders::money_text(host, &json!(refunded.amount().to_string()), &cur))) };
    let notes: String = orders::notes(host, id)?
        .iter()
        .map(|n| {
            let customer = n["to_customer"].as_bool().unwrap_or(n["to_customer"].as_i64() == Some(1));
            format!("<li class=\"note{}\"><div class=\"note_content\"><p>{}</p></div><p class=\"meta\"><abbr class=\"exact-date\">{}</abbr> {}</p></li>", if customer { " customer-note" } else { " system-note" }, n["note"].as_str().unwrap_or(""), esc(n["created_at"].as_str().unwrap_or("")), esc(n["added_by"].as_str().unwrap_or("")))
        })
        .collect();
    let html = format!(
        "<p><a href=\"plugin?page=shop-orders\">&larr; Orders</a></p>\
         <div id=\"poststuff\"><div id=\"post-body\" class=\"metabox-holder columns-2\"><div id=\"post-body-content\">\
         <form method=\"post\" id=\"order\">{base_fields}{save}\
         <div class=\"postbox\" id=\"woocommerce-order-data\"><div class=\"inside\"><h2 class=\"woocommerce-order-data__heading\">Order #{id} details</h2><p class=\"woocommerce-order-data__meta order_number\">Payment via {method}. Customer IP: &mdash;</p>\
         <div class=\"order_data_column_container\"><div class=\"order_data_column\"><h3>General</h3><p class=\"form-field\"><label>Date created:</label> {date}</p><p class=\"form-field\"><label for=\"order_status\">Status:</label> <select id=\"order_status\" name=\"order_status\">{status_opts}</select></p><p class=\"form-field\"><label>Customer:</label> {customer}</p></div>\
         <div class=\"order_data_column\"><h3>Billing</h3>{billing_fields}</div></div></div></div>\
         <div class=\"postbox\" id=\"woocommerce-order-items\"><div class=\"postbox-header\"><h2>Items</h2></div><div class=\"inside\"><table class=\"woocommerce_order_items widefat\"><thead><tr><th>Item</th><th>Cost</th><th>Qty</th><th>Total</th></tr></thead><tbody id=\"order_line_items\">{rows}</tbody></table>\
         <table class=\"wc-order-totals\"><tr><td class=\"label\">Items Subtotal:</td><td class=\"total\"><span class=\"amount\">{sub}</span></td></tr><tr><td class=\"label\">Order Total:</td><td class=\"total\"><span class=\"amount\">{total_txt}</span></td></tr>{refunded_txt}</table></div></div>\
         <div class=\"postbox\" id=\"woocommerce-order-actions\"><div class=\"postbox-header\"><h2>Order actions</h2></div><div class=\"inside\"><select name=\"wc_order_action\"><option value=\"\">Choose an action&hellip;</option><option value=\"send_order_details\">Send order details to customer</option><option value=\"send_order_details_admin\">Resend new order notification</option></select> <button type=\"submit\" class=\"button save_order button-primary\" name=\"save\" value=\"Update\">Update</button></div></div>\
         </form>\
         <div class=\"postbox\" id=\"woocommerce-order-refund\"><div class=\"postbox-header\"><h2>Refund</h2></div><div class=\"inside\"><form method=\"post\" id=\"refund-form\">{base_fields}{do_refund}\
         <table class=\"widefat refund-items\"><thead><tr><th>Item</th><th>Qty</th><th>Refund qty</th></tr></thead><tbody>{refund_rows}</tbody></table>\
         <p><label><input type=\"checkbox\" name=\"restock_refunded_items\" value=\"1\" id=\"restock_refunded_items\" checked> Restock refunded items</label></p>\
         <p><label for=\"refund_amount\">Refund amount (empty = the selected items):</label> <input type=\"text\" id=\"refund_amount\" name=\"refund_amount\" inputmode=\"decimal\" size=\"10\"> <label for=\"refund_reason\">Reason for refund (optional):</label> <input type=\"text\" id=\"refund_reason\" name=\"refund_reason\" size=\"30\"></p>\
         <p><button type=\"submit\" class=\"button button-primary do-manual-refund\" id=\"do-manual-refund\">Refund manually</button></p></form></div></div>\
         </div><div id=\"postbox-container-1\" class=\"postbox-container\"><div class=\"postbox\" id=\"woocommerce-order-notes\"><div class=\"postbox-header\"><h2>Order notes</h2></div><div class=\"inside\"><ul class=\"order_notes\">{notes}</ul>\
         <form method=\"post\" class=\"add_note\">{base_fields}{do_note}<p><label for=\"add_order_note\">Add note</label><textarea name=\"order_note\" id=\"add_order_note\" class=\"input-text\" cols=\"20\" rows=\"5\"></textarea></p><p><label for=\"order_note_type\" class=\"screen-reader-text\">Note type</label><select name=\"order_note_type\" id=\"order_note_type\"><option value=\"\">Private note</option><option value=\"customer\">Note to customer</option></select> <button type=\"submit\" class=\"add_note button\">Add</button></p></form></div></div></div></div></div>",
        save = hidden("do", "save"),
        do_refund = hidden("do", "refund"),
        do_note = hidden("do", "note"),
        method = esc(m["payment_method_title"].as_str().unwrap_or("")),
        date = esc(order["date"].as_str().unwrap_or("")),
        customer = if m["customer_id"].as_i64().unwrap_or(0) > 0 { format!("user #{}", m["customer_id"]) } else { "Guest".to_string() },
        sub = esc(&orders::money_text(host, &m["subtotal"]["amount"], &cur)),
        total_txt = esc(&total_txt),
    );
    Ok(AdminPageResponse { html, redirect: None, notice })
}
