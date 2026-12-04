//! My Account (stage 6): the [shop_my_account] page — the login form for guests (core /customer-login, the
//! admin address stays hidden), then Dashboard, Orders, a view of one order (own orders only: another
//! customer's order looks exactly like a missing one), Addresses, Account details and Log out.
//! Sections are chosen with ?view= (orders, view-order&order=ID, edit-address&type=billing|shipping,
//! edit-account) because pages have no endpoint sub-paths.

use crate::cart::{self, Owner};
use crate::catalog::esc;
use crate::checkout::{COUNTRIES, FIELDS};
use crate::orders;
use wprust_sdk::prelude::*;
use serde_json::Map;

fn url(host: &Host, view: &str) -> String {
    let base = crate::shop_url(host, "myaccount");
    if view.is_empty() {
        base
    } else {
        format!("{base}{}view={view}", if base.contains('?') { "&" } else { "?" })
    }
}

fn redirect(to: &str) -> Response {
    let mut r = Response::text(303, "");
    r.headers.insert("location".into(), to.to_string());
    r
}

/// Orders of a customer, newest first.
pub fn customer_orders(host: &Host, user_id: i64, limit: u32) -> PResult<Vec<Json>> {
    let spec: QuerySpec = serde_json::from_value(json!({"type": "shop_order", "status": "any", "limit": limit, "order": "date_desc", "meta": [{"key": "customer_id", "op": "eq", "value": user_id}]})).map_err(|e| e.to_string())?;
    Ok(host.query(&spec)?.items)
}

fn nav(host: &Host, current: &str) -> String {
    let items = [("", "Dashboard"), ("orders", "Orders"), ("downloads", "Downloads"), ("edit-address", "Addresses"), ("edit-account", "Account details")];
    let mut li: String = items
        .iter()
        .map(|(v, l)| format!("<li class=\"woocommerce-MyAccount-navigation-link woocommerce-MyAccount-navigation-link--{}{}\"><a href=\"{}\"{}>{l}</a></li>", if v.is_empty() { "dashboard" } else { v }, if *v == current { " is-active" } else { "" }, esc(&url(host, v)), if *v == current { " aria-current=\"page\"" } else { "" }))
        .collect();
    li.push_str(&format!(
        "<li class=\"woocommerce-MyAccount-navigation-link woocommerce-MyAccount-navigation-link--customer-logout\"><form method=\"post\" action=\"{}/customer-logout\"><input type=\"hidden\" name=\"redirect_to\" value=\"{}\"><button type=\"submit\" class=\"button-link\">Log out</button></form></li>",
        esc(&site(host)),
        esc(&url(host, ""))
    ));
    format!("<nav class=\"woocommerce-MyAccount-navigation\" aria-label=\"Account pages\"><ul>{li}</ul></nav>")
}

fn site(host: &Host) -> String {
    host.site().ok().and_then(|s| s["url"].as_str().map(|u| u.trim_end_matches('/').to_string())).unwrap_or_default()
}

fn login_form(host: &Host, ctx: &Json) -> String {
    let msg = match ctx["query"]["login"].as_str() {
        Some("failed") => "<div class=\"woocommerce-error\" role=\"alert\"><strong>Error:</strong> The username or password you entered is incorrect.</div>",
        Some("empty") => "<div class=\"woocommerce-error\" role=\"alert\"><strong>Error:</strong> Username and password are required.</div>",
        Some("locked") => "<div class=\"woocommerce-error\" role=\"alert\"><strong>Error:</strong> Too many failed login attempts. Please try again later.</div>",
        _ => "",
    };
    let out = if ctx["query"]["loggedout"].as_str().is_some() { "<div class=\"woocommerce-message\" role=\"status\">You have been logged out.</div>" } else { "" };
    format!(
        "{out}{msg}<h2>Login</h2><form class=\"woocommerce-form woocommerce-form-login login\" method=\"post\" action=\"{}/customer-login\">\
         <p class=\"woocommerce-form-row form-row\"><label for=\"username\">Username or email address <span class=\"required\">*</span></label><input type=\"text\" class=\"input-text\" name=\"username\" id=\"username\" autocomplete=\"username\" required></p>\
         <p class=\"woocommerce-form-row form-row\"><label for=\"password\">Password <span class=\"required\">*</span></label><input class=\"input-text\" type=\"password\" name=\"password\" id=\"password\" autocomplete=\"current-password\" required></p>\
         <p class=\"form-row\"><label class=\"woocommerce-form__label woocommerce-form-login__rememberme\"><input class=\"woocommerce-form__input\" name=\"rememberme\" type=\"checkbox\" id=\"rememberme\" value=\"forever\"> <span>Remember me</span></label>\
         <input type=\"hidden\" name=\"redirect_to\" value=\"{}\"><button type=\"submit\" class=\"woocommerce-button button woocommerce-form-login__submit\" name=\"login\" value=\"Log in\">Log in</button></p></form>",
        esc(&site(host)),
        esc(&url(host, ""))
    )
}

/// The [shop_my_account] page.
pub fn page(host: &Host, ctx: &Json) -> PResult<String> {
    let owner = Owner::from_ctx(ctx);
    let Some(uid) = owner.user_id else { return Ok(login_form(host, ctx)) };
    let user = host.call("users.get", &json!({"id": uid}))?;
    let view = ctx["query"]["view"].as_str().unwrap_or("");
    let notices = cart::take_notices(host, &owner)?;
    let body = match view {
        "orders" => orders_list(host, uid)?,
        "downloads" => {
            let mut html = String::new();
            for o in customer_orders(host, uid, 50)?.iter().filter(|o| ["processing", "completed"].contains(&o["meta"]["order_status"].as_str().unwrap_or(""))) {
                html.push_str(&crate::downloads::links_html(host, o["id"].as_i64().unwrap_or(0))?);
            }
            if html.is_empty() { format!("<div class=\"woocommerce-info\">No downloads available yet. <a class=\"button wc-forward\" href=\"{}\">Browse products</a></div>", esc(&crate::shop_url(host, "shop"))) } else { html }
        }
        "view-order" => view_order(host, uid, ctx["query"]["order"].as_str().and_then(|s| s.parse().ok()).unwrap_or(0))?,
        "edit-address" => match ctx["query"]["type"].as_str() {
            Some(t @ ("billing" | "shipping")) => address_form(host, uid, t)?,
            _ => addresses(host, uid)?,
        },
        "edit-account" => account_form(host, &user),
        _ => {
            let name = esc(user["display_name"].as_str().unwrap_or(""));
            format!(
                "<p>Hello <strong>{name}</strong></p><p>From your account dashboard you can view your <a href=\"{}\">recent orders</a>, manage your <a href=\"{}\">billing address</a>, and <a href=\"{}\">edit your password and account details</a>.</p>",
                esc(&url(host, "orders")),
                esc(&url(host, "edit-address")),
                esc(&url(host, "edit-account"))
            )
        }
    };
    let current = if view == "view-order" { "orders" } else { view };
    Ok(format!("<div class=\"woocommerce-account\">{}<div class=\"woocommerce-MyAccount-content\">{notices}{body}</div></div>", nav(host, current)))
}

fn orders_list(host: &Host, uid: i64) -> PResult<String> {
    let list = customer_orders(host, uid, 50)?;
    if list.is_empty() {
        return Ok(format!("<div class=\"woocommerce-info\">No order has been made yet. <a class=\"button wc-forward\" href=\"{}\">Browse products</a></div>", esc(&crate::shop_url(host, "shop"))));
    }
    let mut rows = String::new();
    for o in &list {
        let m = &o["meta"];
        let id = o["id"].as_i64().unwrap_or(0);
        let count: i64 = orders::items(host, id)?.iter().filter(|l| l["item_type"].as_str() == Some("line_item")).map(|l| l["quantity"].as_i64().unwrap_or(0)).sum();
        let view = format!("{}&order={id}", url(host, "view-order"));
        rows.push_str(&format!(
            "<tr class=\"woocommerce-orders-table__row order\"><th class=\"woocommerce-orders-table__cell-order-number\" scope=\"row\"><a href=\"{v}\">#{id}</a></th><td class=\"woocommerce-orders-table__cell-order-date\"><time>{date}</time></td><td class=\"woocommerce-orders-table__cell-order-status\">{status}</td><td class=\"woocommerce-orders-table__cell-order-total\"><span class=\"amount\">{total}</span> for {count} item{s}</td><td class=\"woocommerce-orders-table__cell-order-actions\"><a href=\"{v}\" class=\"woocommerce-button button view\">View</a></td></tr>",
            v = esc(&view),
            date = esc(o["date"].as_str().unwrap_or("")),
            status = esc(&orders::status_label(m["order_status"].as_str().unwrap_or(""))),
            total = esc(&orders::money_text(host, &m["order_total"]["amount"], m["currency"].as_str().unwrap_or("EUR"))),
            s = if count == 1 { "" } else { "s" },
        ));
    }
    Ok(format!("<table class=\"woocommerce-orders-table woocommerce-MyAccount-orders shop_table shop_table_responsive my_account_orders account-orders-table\"><thead><tr><th>Order</th><th>Date</th><th>Status</th><th>Total</th><th>Actions</th></tr></thead><tbody>{rows}</tbody></table>"))
}

/// One order of the customer; any other id (missing or someone else's) gets the same answer.
fn view_order(host: &Host, uid: i64, id: i64) -> PResult<String> {
    let invalid = format!("<div class=\"woocommerce-error\" role=\"alert\">Invalid order. <a href=\"{}\" class=\"wc-forward\">My account</a></div>", esc(&url(host, "")));
    let Some(order) = orders::get(host, id)? else { return Ok(invalid) };
    if order["meta"]["customer_id"].as_i64() != Some(uid) {
        return Ok(invalid);
    }
    let m = &order["meta"];
    let cur = m["currency"].as_str().unwrap_or("EUR");
    let mut rows = String::new();
    for l in orders::items(host, id)?.iter().filter(|l| l["item_type"].as_str() == Some("line_item")) {
        rows.push_str(&format!(
            "<tr class=\"woocommerce-table__line-item order_item\"><td class=\"product-name\">{} <strong class=\"product-quantity\">&times;&nbsp;{}</strong>{}</td><td class=\"product-total\"><span class=\"amount\">{}</span></td></tr>",
            esc(l["name"].as_str().unwrap_or("")),
            l["quantity"],
            l["meta"]["attributes"].as_str().filter(|a| !a.is_empty()).map(|a| format!("<dl class=\"variation\"><dd>{}</dd></dl>", esc(a))).unwrap_or_default(),
            esc(&orders::money_text(host, &l["total"], cur))
        ));
    }
    let refunded = orders::refunded_total(host, &order)?;
    let notes: String = orders::notes(host, id)?
        .iter()
        .filter(|n| n["to_customer"].as_bool().unwrap_or(n["to_customer"].as_i64() == Some(1)))
        .map(|n| format!("<li class=\"woocommerce-OrderUpdate comment note\"><p class=\"woocommerce-OrderUpdate-meta meta\">{}</p><div class=\"woocommerce-OrderUpdate-description description\"><p>{}</p></div></li>", esc(n["created_at"].as_str().unwrap_or("")), n["note"].as_str().unwrap_or("")))
        .collect();
    Ok(format!(
        "<p>Order #<mark class=\"order-number\">{id}</mark> was placed on <mark class=\"order-date\">{date}</mark> and is currently <mark class=\"order-status\">{status}</mark>.</p>{updates}\
         <section class=\"woocommerce-order-details\"><h2 class=\"woocommerce-order-details__title\">Order details</h2><table class=\"woocommerce-table woocommerce-table--order-details shop_table order_details\"><thead><tr><th>Product</th><th>Total</th></tr></thead><tbody>{rows}</tbody>\
         <tfoot><tr><th scope=\"row\">Subtotal:</th><td><span class=\"amount\">{sub}</span></td></tr><tr><th scope=\"row\">Payment method:</th><td>{method}</td></tr><tr><th scope=\"row\">Total:</th><td><span class=\"amount\">{total}</span></td></tr>{refund}</tfoot></table></section>",
        date = esc(order["date"].as_str().unwrap_or("")),
        status = esc(&orders::status_label(m["order_status"].as_str().unwrap_or(""))),
        updates = if notes.is_empty() { String::new() } else { format!("<h2>Order updates</h2><ol class=\"woocommerce-OrderUpdates commentlist notes\">{notes}</ol>") },
        sub = esc(&orders::money_text(host, &m["subtotal"]["amount"], cur)),
        method = esc(m["payment_method_title"].as_str().unwrap_or("")),
        total = esc(&orders::money_text(host, &m["order_total"]["amount"], cur)),
        refund = if refunded.is_zero() { String::new() } else { format!("<tr><th scope=\"row\">Refund:</th><td>&minus;<span class=\"amount\">{}</span></td></tr>", esc(&orders::money_text(host, &json!(refunded.amount().to_string()), cur))) },
    ))
}

fn address_of(host: &Host, uid: i64, kind: &str) -> Json {
    host.meta_get("user", uid, kind).ok().filter(|v| v.is_object()).unwrap_or_else(|| json!({}))
}

fn addresses(host: &Host, uid: i64) -> PResult<String> {
    let mut cols = String::new();
    for (kind, title) in [("billing", "Billing address"), ("shipping", "Shipping address")] {
        let a = address_of(host, uid, kind);
        let text = ["first_name", "last_name", "company", "address_1", "address_2", "postcode", "city", "country"].iter().filter_map(|k| a[*k].as_str().filter(|v| !v.is_empty()).map(esc)).collect::<Vec<_>>().join("<br>");
        cols.push_str(&format!(
            "<div class=\"u-column woocommerce-Address\"><header class=\"woocommerce-Address-title title\"><h2>{title}</h2><a href=\"{}&type={kind}\" class=\"edit\">{}</a></header><address>{}</address></div>",
            esc(&url(host, "edit-address")),
            if text.is_empty() { "Add" } else { "Edit" },
            if text.is_empty() { "You have not set up this type of address yet.".to_string() } else { text }
        ));
    }
    Ok(format!("<p>The following addresses will be used on the checkout page by default.</p><div class=\"u-columns woocommerce-Addresses col2-set addresses\">{cols}</div>"))
}

fn address_form(host: &Host, uid: i64, kind: &str) -> PResult<String> {
    let a = address_of(host, uid, kind);
    let mut fields = String::new();
    for (key, label, required, k) in FIELDS {
        if kind == "shipping" && matches!(*key, "email" | "phone") {
            continue;
        }
        let name = format!("{kind}_{key}");
        let v = a[*key].as_str().unwrap_or("");
        let control = if *k == "country" {
            let opts: String = COUNTRIES.iter().map(|(c, n)| format!("<option value=\"{c}\"{}>{n}</option>", if *c == v { " selected" } else { "" })).collect();
            format!("<select name=\"{name}\" id=\"{name}\"><option value=\"\">Select a country / region&hellip;</option>{opts}</select>")
        } else {
            format!("<input type=\"{}\" class=\"input-text\" name=\"{name}\" id=\"{name}\" value=\"{}\">", if *k == "email" { "email" } else if *k == "tel" { "tel" } else { "text" }, esc(v))
        };
        fields.push_str(&format!("<p class=\"form-row form-row-wide\" id=\"{name}_field\"><label for=\"{name}\">{label}{}</label>{control}</p>", if *required { " <abbr class=\"required\" title=\"required\">*</abbr>" } else { "" }));
    }
    Ok(format!(
        "<form method=\"post\" action=\"{}\"><h2>{}</h2><div class=\"woocommerce-address-fields\">{fields}<input type=\"hidden\" name=\"type\" value=\"{kind}\"><p><button type=\"submit\" class=\"button\" name=\"save_address\" value=\"Save address\">Save address</button></p></div></form>",
        esc(&crate::shop_url(host, "account_address")),
        if kind == "billing" { "Billing address" } else { "Shipping address" }
    ))
}

fn account_form(host: &Host, user: &Json) -> String {
    let v = |k: &str| esc(user[k].as_str().unwrap_or(""));
    format!(
        "<form class=\"woocommerce-EditAccountForm edit-account\" method=\"post\" action=\"{}\">\
         <p class=\"form-row form-row-first\"><label for=\"account_first_name\">First name <span class=\"required\">*</span></label><input type=\"text\" class=\"input-text\" name=\"account_first_name\" id=\"account_first_name\" autocomplete=\"given-name\" value=\"{}\"></p>\
         <p class=\"form-row form-row-last\"><label for=\"account_last_name\">Last name <span class=\"required\">*</span></label><input type=\"text\" class=\"input-text\" name=\"account_last_name\" id=\"account_last_name\" autocomplete=\"family-name\" value=\"{}\"></p>\
         <p class=\"form-row form-row-wide\"><label for=\"account_display_name\">Display name <span class=\"required\">*</span></label><input type=\"text\" class=\"input-text\" name=\"account_display_name\" id=\"account_display_name\" value=\"{}\"><span><em>This will be how your name will be displayed in the account section and in reviews</em></span></p>\
         <p class=\"form-row form-row-wide\"><label for=\"account_email\">Email address <span class=\"required\">*</span></label><input type=\"email\" class=\"input-text\" name=\"account_email\" id=\"account_email\" autocomplete=\"email\" value=\"{}\"></p>\
         <fieldset><legend>Password change</legend><p class=\"form-row\"><label for=\"password_current\">Current password (leave blank to leave unchanged)</label><input type=\"password\" class=\"input-text\" name=\"password_current\" id=\"password_current\" autocomplete=\"off\"></p>\
         <p class=\"form-row\"><label for=\"password_1\">New password (leave blank to leave unchanged)</label><input type=\"password\" class=\"input-text\" name=\"password_1\" id=\"password_1\" autocomplete=\"off\"></p>\
         <p class=\"form-row\"><label for=\"password_2\">Confirm new password</label><input type=\"password\" class=\"input-text\" name=\"password_2\" id=\"password_2\" autocomplete=\"off\"></p></fieldset>\
         <p><button type=\"submit\" class=\"woocommerce-Button button\" name=\"save_account_details\" value=\"Save changes\">Save changes</button></p></form>",
        esc(&crate::shop_url(host, "account_details")),
        v("first_name"),
        v("last_name"),
        v("display_name"),
        v("email")
    )
}

/// POST /shop/account/address — billing or shipping address of the logged-in customer.
pub fn route_address(host: &Host, req: Request) -> PResult<Response> {
    let Some(uid) = req.user_id.filter(|u| *u > 0) else { return Ok(Response::text(403, "log in first")) };
    let owner = Owner { user_id: Some(uid), visitor: req.visitor.clone() };
    let kind = if req.input["type"].as_str() == Some("shipping") { "shipping" } else { "billing" };
    let mut data = cart::load(host, &owner)?;
    let mut addr = Map::new();
    let mut errors = Vec::new();
    for (key, label, required, k) in FIELDS {
        if kind == "shipping" && matches!(*key, "email" | "phone") {
            continue;
        }
        let v = req.input[format!("{kind}_{key}")].as_str().unwrap_or("").trim().chars().take(200).collect::<String>();
        if *required && v.is_empty() {
            errors.push(format!("<strong>{label}</strong> is a required field."));
        } else if *k == "email" && !v.is_empty() && !crate::checkout::valid_email(&v) {
            errors.push(format!("<strong>{label}</strong> is not a valid email address."));
        } else if *k == "country" && !v.is_empty() && !COUNTRIES.iter().any(|(c, _)| *c == v) {
            errors.push(format!("<strong>{label}</strong> is not valid."));
        }
        addr.insert(key.to_string(), json!(v));
    }
    if errors.is_empty() {
        host.meta_set("user", uid, kind, &Json::Object(addr))?;
        cart::notice(&mut data, "success", "Address changed successfully.".into());
        cart::save(host, &owner, &data)?;
        return Ok(redirect(&url(host, "edit-address")));
    }
    for e in errors {
        cart::notice(&mut data, "error", e);
    }
    cart::save(host, &owner, &data)?;
    Ok(redirect(&format!("{}&type={kind}", url(host, "edit-address"))))
}

/// POST /shop/account/details — names, email, password change (core checks the current password).
pub fn route_details(host: &Host, req: Request) -> PResult<Response> {
    let Some(uid) = req.user_id.filter(|u| *u > 0) else { return Ok(Response::text(403, "log in first")) };
    let owner = Owner { user_id: Some(uid), visitor: req.visitor.clone() };
    let i = &req.input;
    let g = |k: &str| i[k].as_str().unwrap_or("").trim().to_string();
    let mut data = cart::load(host, &owner)?;
    let mut errors = Vec::new();
    for (k, label) in [("account_first_name", "First name"), ("account_last_name", "Last name"), ("account_display_name", "Display name"), ("account_email", "Email address")] {
        if g(k).is_empty() {
            errors.push(format!("<strong>{label}</strong> is a required field."));
        }
    }
    if !g("account_email").is_empty() && !crate::checkout::valid_email(&g("account_email")) {
        errors.push("Please provide a valid email address.".into());
    }
    let (p1, p2) = (i["password_1"].as_str().unwrap_or(""), i["password_2"].as_str().unwrap_or(""));
    if !p1.is_empty() && p1 != p2 {
        errors.push("New passwords do not match.".into());
    }
    if !p1.is_empty() && i["password_current"].as_str().unwrap_or("").is_empty() {
        errors.push("Please enter your current password.".into());
    }
    if errors.is_empty() {
        let r = host.call("users.update_account", &json!({"id": uid, "first_name": g("account_first_name"), "last_name": g("account_last_name"), "display_name": g("account_display_name"), "email": g("account_email"), "current_password": i["password_current"], "new_password": p1}));
        match r {
            Ok(_) => cart::notice(&mut data, "success", "Account details changed successfully.".into()),
            Err(e) => cart::notice(&mut data, "error", esc(e.trim_start_matches(|c: char| c.is_ascii_digit() || c == ':' || c == ' '))),
        }
    } else {
        for e in errors {
            cart::notice(&mut data, "error", e);
        }
    }
    cart::save(host, &owner, &data)?;
    Ok(redirect(&url(host, "edit-account")))
}

