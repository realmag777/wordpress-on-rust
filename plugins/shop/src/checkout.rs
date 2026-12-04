//! Checkout (stage 5): the [shop_checkout] page (billing fields, order review, offline gateways BACS /
//! cheque / COD, terms), placing the order (recomputed cart, atomic stock with rollback, order post +
//! items in one batch, gateway status, mails) and the order-received page guarded by the order key
//! (plus the billing email after 10 minutes or for another visitor).

use crate::cart::{self, Owner};
use crate::catalog::{self, esc};
use crate::orders;
use wprust_sdk::prelude::*;
use serde_json::Map;

pub const COUNTRIES: &[(&str, &str)] = &[
    ("AT", "Austria"), ("BE", "Belgium"), ("BG", "Bulgaria"), ("CA", "Canada"), ("CH", "Switzerland"), ("CY", "Cyprus"),
    ("CZ", "Czechia"), ("DE", "Germany"), ("DK", "Denmark"), ("EE", "Estonia"), ("ES", "Spain"), ("FI", "Finland"),
    ("FR", "France"), ("GB", "United Kingdom (UK)"), ("GE", "Georgia"), ("GR", "Greece"), ("HR", "Croatia"), ("HU", "Hungary"),
    ("IE", "Ireland"), ("IT", "Italy"), ("LT", "Lithuania"), ("LU", "Luxembourg"), ("LV", "Latvia"), ("MD", "Moldova"),
    ("NL", "Netherlands"), ("NO", "Norway"), ("PL", "Poland"), ("PT", "Portugal"), ("RO", "Romania"), ("SE", "Sweden"),
    ("SI", "Slovenia"), ("SK", "Slovakia"), ("UA", "Ukraine"), ("US", "United States (US)"),
];

/// Billing fields of WooCommerce: (key, label, required, kind).
pub const FIELDS: &[(&str, &str, bool, &str)] = &[
    ("first_name", "First name", true, "text"),
    ("last_name", "Last name", true, "text"),
    ("company", "Company name", false, "text"),
    ("country", "Country / Region", true, "country"),
    ("address_1", "Street address", true, "text"),
    ("address_2", "Apartment, suite, unit, etc.", false, "text"),
    ("city", "Town / City", true, "text"),
    ("state", "State / County", false, "text"),
    ("postcode", "Postcode / ZIP", true, "text"),
    ("phone", "Phone", true, "tel"),
    ("email", "Email address", true, "email"),
];

pub const GATEWAYS: &[&str] = &["bacs", "cheque", "cod"];

/// COD "Enable for shipping methods": empty = every method.
pub fn cod_allowed(host: &Host, rate: Option<&crate::shipping::Rate>) -> bool {
    let list: Vec<String> = host.setting("shop_gateway_cod", "enable_for_methods").ok().and_then(|v| v.as_array().cloned()).unwrap_or_default().iter().filter_map(|x| x.as_str().map(String::from)).collect();
    list.is_empty() || rate.map(|r| list.contains(&r.method_id)).unwrap_or(false)
}

pub fn gateway_enabled(host: &Host, id: &str) -> bool {
    host.setting(&format!("shop_gateway_{id}"), "enabled").ok().and_then(|v| v.as_bool()).unwrap_or(false)
}

fn gateway_text(host: &Host, id: &str, key: &str) -> String {
    host.setting(&format!("shop_gateway_{id}"), key).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default()
}

pub fn valid_email(s: &str) -> bool {
    let s = s.trim();
    let Some((local, domain)) = s.split_once('@') else { return false };
    !local.is_empty() && domain.contains('.') && !domain.starts_with('.') && !domain.ends_with('.') && !s.contains(char::is_whitespace) && s.len() <= 200
}

/// Validated billing data, or the WooCommerce error messages.
pub fn validate(input: &Json, terms_required: bool) -> Result<(Map<String, Json>, String, String), Vec<String>> {
    let mut billing = Map::new();
    let mut errors = Vec::new();
    for (key, label, required, kind) in FIELDS {
        let v = input[format!("billing_{key}")].as_str().unwrap_or("").trim().to_string();
        if *required && v.is_empty() {
            errors.push(format!("<strong>Billing {label}</strong> is a required field."));
            continue;
        }
        if *kind == "email" && !v.is_empty() && !valid_email(&v) {
            errors.push(format!("<strong>Billing {label}</strong> is not a valid email address."));
        }
        if *kind == "country" && !v.is_empty() && !COUNTRIES.iter().any(|(c, _)| *c == v) {
            errors.push(format!("<strong>Billing {label}</strong> is not valid."));
        }
        if *kind == "tel" && !v.is_empty() && !v.chars().all(|c| c.is_ascii_digit() || " +-().".contains(c)) {
            errors.push(format!("<strong>Billing {label}</strong> is not a valid phone number."));
        }
        billing.insert(key.to_string(), json!(v.chars().take(200).collect::<String>()));
    }
    let gateway = input["payment_method"].as_str().unwrap_or("").to_string();
    if gateway.is_empty() {
        errors.push("Please select a payment method.".into());
    }
    if terms_required && input["terms"].as_str() != Some("on") && input["terms"].as_str() != Some("1") {
        errors.push("Please read and accept the terms and conditions to proceed with your order.".into());
    }
    let note = input["order_comments"].as_str().unwrap_or("").trim().chars().take(2000).collect::<String>();
    if errors.is_empty() {
        Ok((billing, gateway, note))
    } else {
        Err(errors)
    }
}

fn redirect(to: &str) -> Response {
    let mut r = Response::text(303, "");
    r.headers.insert("location".into(), to.to_string());
    r
}

fn with_query(url: &str, q: &str) -> String {
    format!("{url}{}{q}", if url.contains('?') { "&" } else { "?" })
}

/// Constant-time comparison of keys (no early exit on the first difference).
pub fn same_key(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// POST /shop/checkout — places the order from the recomputed cart.
pub fn route_place(host: &Host, req: Request) -> PResult<Response> {
    let owner = Owner::from_request(&req);
    let input = &req.input;
    let checkout_url = crate::shop_url(host, "checkout");
    let mut data = cart::load(host, &owner)?;
    let currency = data["currency"].as_str().map(String::from).unwrap_or_else(|| catalog::base_currency(host));
    let (lines, dropped) = cart::lines(host, &mut data, &currency)?;
    let terms_required = catalog::setting_i64(host, "terms_page_id", 0) > 0;
    let fail = |host: &Host, data: &mut Json, msgs: Vec<String>| -> PResult<Response> {
        for m in msgs {
            cart::notice(data, "error", m);
        }
        // The buyer's input comes back into the form (never the prices).
        let mut keep = Map::new();
        for (k, v) in input.as_object().cloned().unwrap_or_default() {
            if k.starts_with("billing_") || k == "order_comments" || k == "payment_method" {
                keep.insert(k, v);
            }
        }
        data["checkout_form"] = Json::Object(keep);
        cart::save(host, &owner, data)?;
        Ok(redirect(&checkout_url))
    };
    if lines.is_empty() {
        let mut m = vec!["Sorry, your session has expired. <a href=\"".to_string() + &esc(&crate::shop_url(host, "shop")) + "\" class=\"wc-backward\">Return to shop</a>"];
        m.extend(dropped.iter().map(|d| format!("{} has been removed from your cart because it can no longer be purchased.", esc(d))));
        return fail(host, &mut data, m);
    }
    let (billing, gateway, note) = match validate(input, terms_required) {
        Ok(v) => v,
        Err(e) => return fail(host, &mut data, e),
    };
    if !GATEWAYS.contains(&gateway.as_str()) || !gateway_enabled(host, &gateway) {
        return fail(host, &mut data, vec!["Invalid payment method.".into()]);
    }
    // Stock: each managed line is taken atomically; a failure gives back what was taken.
    let mut taken: Vec<(i64, i64)> = Vec::new();
    for l in &lines {
        let item_id = l.item["id"].as_i64().unwrap_or(0);
        let m = &l.item["meta"];
        if !m["manage_stock"].as_bool().unwrap_or(false) {
            continue;
        }
        let backorders = m["backorders"].as_str().map(|b| b != "no" && !b.is_empty()).unwrap_or(false);
        match host.meta_add(item_id, "stock", -l.quantity, if backorders { None } else { Some(0) })? {
            Some(_) => taken.push((item_id, l.quantity)),
            None => {
                for (id, q) in &taken {
                    host.meta_add(*id, "stock", *q, None)?;
                }
                let left = host.meta_get("post", item_id, "stock")?.as_i64().unwrap_or(0).max(0);
                let name = l.item["title_raw"].as_str().unwrap_or("");
                return fail(host, &mut data, vec![format!("Sorry, we do not have enough &quot;{}&quot; in stock to fulfill your order ({left} available). We apologize for any inconvenience caused.", esc(name))]);
            }
        }
    }
    // Shipping goes to the billing address; the posted choice wins when it exists for it.
    data["customer"] = json!({"country": billing["country"], "state": billing["state"], "postcode": billing["postcode"]});
    if let Some(m) = input["shipping_method"].as_str().filter(|m| !m.is_empty()) {
        data["chosen_shipping"] = json!(m);
    }
    let (tot, removed) = crate::totals::compute(host, &mut data, &lines, &currency)?;
    let mut problems = removed;
    if tot.needs_shipping && tot.shipping.is_none() {
        problems.push("No shipping method has been selected. Please double check your address, or contact us if you need any help.".into());
    }
    if let (Some(want), Some(got)) = (input["shipping_method"].as_str().filter(|m| !m.is_empty()), tot.shipping.as_ref()) {
        if want != got.id {
            problems.push("The shipping method you chose is not available for your address. Please review the shipping options and try again.".into());
        }
    }
    if gateway == "cod" && !cod_allowed(host, tot.shipping.as_ref()) {
        problems.push("Invalid payment method.".into());
    }
    if !problems.is_empty() {
        for (id, q) in &taken {
            host.meta_add(*id, "stock", *q, None)?;
        }
        return fail(host, &mut data, problems);
    }
    let applied: Vec<Json> = tot.coupons.iter().map(|c| c.coupon.clone()).collect();
    let email = billing["email"].as_str().unwrap_or("").to_lowercase();
    for c in &applied {
        if let Err(e) = crate::coupons::check_buyer(host, c, owner.user_id, &email) {
            for (id, q) in &taken {
                host.meta_add(*id, "stock", *q, None)?;
            }
            return fail(host, &mut data, vec![e]);
        }
    }
    let subtotal = tot.subtotal;
    let key = format!("bso_{}", host.random_token(12)?);
    let now = crate::products::now_utc(host);
    let mut meta = json!({
        "order_status": "pending", "order_key": key, "customer_id": owner.user_id.unwrap_or(0), "visitor": owner.visitor.clone().unwrap_or_default(),
        "currency": currency, "base_currency": catalog::base_currency(host), "subtotal": subtotal, "order_total": tot.total, "discount_total": tot.discount_total, "shipping_total": tot.shipping_total, "cart_tax": tot.cart_tax, "shipping_tax": tot.shipping_tax, "total_tax": tot.cart_tax.checked_add(&tot.shipping_tax).unwrap_or(tot.cart_tax), "prices_include_tax": tot.prices_include_tax, "recorded_coupon_usage": !applied.is_empty(),
        "billing": billing, "shipping": billing, "billing_email": billing["email"].as_str().unwrap_or("").to_lowercase(),
        "billing_name": format!("{} {}", billing["first_name"].as_str().unwrap_or(""), billing["last_name"].as_str().unwrap_or("")),
        "payment_method": gateway, "payment_method_title": orders::gateway_title(host, &gateway), "created_via": "checkout",
        "customer_note": note, "stock_reduced": !taken.is_empty(),
    });
    if taken.is_empty() {
        meta["stock_reduced"] = json!(false);
    }
    let id = match host.post_save(&json!({"type": "shop_order", "status": "private", "title": format!("Order &ndash; {now}"), "meta": meta})) {
        Ok(id) => id,
        Err(e) => {
            for (id, q) in &taken {
                host.meta_add(*id, "stock", *q, None)?;
            }
            return Err(e);
        }
    };
    // Coupon uses are taken now, against the limits (atomic); a refusal undoes the order.
    if let Err(e) = crate::coupons::take_usage(host, &applied, id, owner.user_id, &email) {
        for (iid, q) in &taken {
            host.meta_add(*iid, "stock", *q, None)?;
        }
        host.call("post.delete", &json!({"id": id}))?;
        return fail(host, &mut data, vec![e]);
    }
    let mut rows: Vec<Json> = lines
        .iter()
        .map(|l| {
            let line_total = tot.line_discounts.get(&l.key).and_then(|d| l.total.checked_sub(d).ok()).unwrap_or(l.total);
            json!({
                "order_id": id, "item_type": "line_item", "name": l.item["title_raw"].as_str().unwrap_or(""), "product_id": l.product["id"], "variation_id": if l.item["type"].as_str() == Some("product_variation") { l.item["id"].clone() } else { json!(0) },
                "quantity": l.quantity, "subtotal": l.total.amount().to_string(), "total": line_total.amount().to_string(),
                "meta": {"total_tax": tot.line_taxes.get(&l.key).cloned().unwrap_or(json!("0")), "attributes": l.attrs_label, "unit": l.unit.amount().to_string(), "sku": l.item["meta"]["sku"].as_str().or(l.product["meta"]["sku"].as_str()).unwrap_or("")},
            })
        })
        .collect();
    for t in &tot.tax_lines {
        let amount = t.cart.checked_add(&t.shipping).unwrap_or(t.cart);
        rows.push(json!({"order_id": id, "item_type": "tax", "name": t.label, "product_id": 0, "variation_id": 0, "quantity": 1, "subtotal": amount.amount().to_string(), "total": amount.amount().to_string(), "meta": {"rate_id": t.rate_id, "compound": t.compound, "tax_amount": t.cart.amount().to_string(), "shipping_tax_amount": t.shipping.amount().to_string()}}));
    }
    if let Some(r) = &tot.shipping {
        rows.push(json!({"order_id": id, "item_type": "shipping", "name": r.label, "product_id": 0, "variation_id": 0, "quantity": 1, "subtotal": r.cost.amount().to_string(), "total": r.cost.amount().to_string(), "meta": {"method_id": r.method_id, "rate_id": r.id}}));
    }
    for c in &tot.coupons {
        rows.push(json!({"order_id": id, "item_type": "coupon", "name": c.coupon["title_raw"].as_str().unwrap_or(&c.code), "product_id": 0, "variation_id": 0, "quantity": 1, "subtotal": c.amount.amount().to_string(), "total": c.amount.amount().to_string(), "meta": {"code": c.code, "coupon_id": c.coupon["id"], "discount_type": crate::coupons::kind(&c.coupon)}}));
    }
    if let Err(e) = host.table_insert_many("order_items", &rows) {
        // No half orders: the order is marked failed and the stock goes back.
        for (iid, q) in &taken {
            host.meta_add(*iid, "stock", *q, None)?;
        }
        host.meta_set("post", id, "stock_reduced", &json!(false))?;
        host.meta_set("post", id, "order_status", &json!("failed"))?;
        return Err(e);
    }
    host.post_save(&json!({"id": id, "title": format!("Order #{id}")}))?;
    if let Some(uid) = owner.user_id {
        host.meta_set("user", uid, "billing", &Json::Object(billing.clone()))?;
    }
    if !taken.is_empty() {
        orders::add_note(host, id, &format!("Stock levels reduced: {}", lines.iter().filter(|l| taken.iter().any(|(t, _)| Some(*t) == l.item["id"].as_i64())).map(|l| format!("{} (&minus;{})", l.item["title_raw"].as_str().unwrap_or(""), l.quantity)).collect::<Vec<_>>().join(", ")), false, "system")?;
    }
    // Offline gateways: BACS and cheque wait for the payment, COD is processed (WooCommerce).
    let (status, why) = match gateway.as_str() {
        "bacs" => ("on-hold", "Awaiting BACS payment"),
        "cheque" => ("on-hold", "Awaiting check payment"),
        _ => ("processing", "Payment to be made upon delivery."),
    };
    orders::set_status(host, id, status, Some(why), "system")?;
    data["lines"] = json!({});
    data["removed"] = json!({});
    data["checkout_form"] = json!({});
    data["orders"] = json!([id]);
    cart::save(host, &owner, &data)?;
    Ok(redirect(&with_query(&checkout_url, &format!("order-received={id}&key={key}"))))
}

/// POST /shop/order/verify-email — the billing email unlocks the order-received page.
pub fn route_verify(host: &Host, req: Request) -> PResult<Response> {
    let owner = Owner::from_request(&req);
    let id = req.input["order_id"].as_i64().unwrap_or(0);
    let key = req.input["key"].as_str().unwrap_or("");
    let email = req.input["email"].as_str().unwrap_or("").trim().to_lowercase();
    let mut data = cart::load(host, &owner)?;
    let ok = orders::get(host, id)?.map(|o| same_key(o["meta"]["order_key"].as_str().unwrap_or(""), key) && o["meta"]["billing_email"].as_str() == Some(email.as_str())).unwrap_or(false);
    if ok {
        let mut list = data["orders"].as_array().cloned().unwrap_or_default();
        if !list.iter().any(|x| x.as_i64() == Some(id)) {
            list.push(json!(id));
        }
        data["orders"] = json!(list);
    } else {
        cart::notice(&mut data, "error", "We were unable to verify the email address you provided. Please try again.".into());
    }
    cart::save(host, &owner, &data)?;
    Ok(redirect(&with_query(&crate::shop_url(host, "checkout"), &format!("order-received={id}&key={}", esc(key)))))
}

fn field_html(key: &str, label: &str, required: bool, kind: &str, value: &str) -> String {
    let name = format!("billing_{key}");
    let req = if required { " <abbr class=\"required\" title=\"required\">*</abbr>" } else { " <span class=\"optional\">(optional)</span>" };
    let control = match kind {
        "country" => {
            let opts: String = COUNTRIES.iter().map(|(c, n)| format!("<option value=\"{c}\"{}>{n}</option>", if *c == value { " selected" } else { "" })).collect();
            format!("<select name=\"{name}\" id=\"{name}\" class=\"country_select\" autocomplete=\"country\"{}><option value=\"\">Select a country / region&hellip;</option>{opts}</select>", if required { " required" } else { "" })
        }
        _ => {
            let ac = match key {
                "first_name" => "given-name",
                "last_name" => "family-name",
                "company" => "organization",
                "address_1" => "address-line1",
                "address_2" => "address-line2",
                "city" => "address-level2",
                "state" => "address-level1",
                "postcode" => "postal-code",
                "phone" => "tel",
                "email" => "email",
                _ => "off",
            };
            format!("<input type=\"{kind}\" class=\"input-text\" name=\"{name}\" id=\"{name}\" value=\"{}\" autocomplete=\"{ac}\"{}>", esc(value), if required { " required" } else { "" })
        }
    };
    let wide = matches!(key, "first_name" | "last_name");
    format!("<p class=\"form-row {}{} validate-required\" id=\"{name}_field\"><label for=\"{name}\">{label}{req}</label><span class=\"woocommerce-input-wrapper\">{control}</span></p>", if wide { if key == "first_name" { "form-row-first" } else { "form-row-last" } } else { "form-row-wide" }, if required { "" } else { " optional" })
}

/// The [shop_checkout] page: the form, or the order-received page with ?order-received=ID&key=.
pub fn page(host: &Host, ctx: &Json) -> PResult<String> {
    let owner = Owner::from_ctx(ctx);
    if let Some(id) = ctx["query"]["order-received"].as_str().and_then(|s| s.parse::<i64>().ok()) {
        return received(host, ctx, &owner, id, ctx["query"]["key"].as_str().unwrap_or(""));
    }
    let currency = catalog::currency_of(host, ctx);
    let mut data = cart::load(host, &owner)?;
    let (lines, _) = cart::lines(host, &mut data, &currency)?;
    let notices = cart::take_notices(host, &owner)?;
    if lines.is_empty() {
        return Ok(format!("{notices}<div class=\"cart-empty woocommerce-info\" role=\"status\">Your cart is currently empty.</div><p class=\"return-to-shop\"><a class=\"button wc-backward\" href=\"{}\">Return to shop</a></p>", esc(&crate::shop_url(host, "shop"))));
    }
    // A logged-in customer starts from the saved billing address.
    let saved = owner.user_id.and_then(|u| host.meta_get("user", u, "billing").ok()).filter(|v| v.is_object()).unwrap_or_else(|| json!({}));
    let mut form = data["checkout_form"].clone();
    if !form.as_object().map(|f| f.keys().any(|k| k.starts_with("billing_"))).unwrap_or(false) {
        for (k, v) in saved.as_object().cloned().unwrap_or_default() {
            form[format!("billing_{k}")] = v;
        }
    }
    let form = &form;
    let default_country = host.setting("shop_general", "default_country").ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_else(|| "UA".into());
    let mut fields = String::new();
    for (key, label, required, kind) in FIELDS {
        let mut v = form[format!("billing_{key}")].as_str().unwrap_or("").to_string();
        if v.is_empty() && *key == "country" {
            v = default_country.clone();
        }
        fields.push_str(&field_html(key, label, *required, kind, &v));
    }
    let mut rows = String::new();
    for l in &lines {
        rows.push_str(&format!(
            "<tr class=\"cart_item\"><td class=\"product-name\">{}{} <strong class=\"product-quantity\">&times;&nbsp;{}</strong></td><td class=\"product-total\"><span class=\"amount\">{}</span></td></tr>",
            esc(l.product["title_raw"].as_str().unwrap_or("")),
            if l.attrs_label.is_empty() { String::new() } else { format!("<dl class=\"variation\"><dd>{}</dd></dl>", esc(&l.attrs_label)) },
            l.quantity,
            esc(&l.total_html)
        ));
    }
    let (tot, removed) = crate::totals::compute(host, &mut data, &lines, &currency)?;
    if !removed.is_empty() {
        cart::save(host, &owner, &data)?;
    }
    let money = |m: &Money| host.call("money.format", &json!({"money": m})).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default();
    let sub_html = esc(&money(&tot.subtotal));
    let total_html = esc(&money(&tot.total));
    let coupon_rows = cart::coupon_rows(host, &tot, "checkout");
    let shipping_row = cart::shipping_row(host, &tot, &data, "checkout");
    let (tax_rows, includes) = cart::tax_rows(host, &tot);
    let coupon_form = cart::coupon_form(host, "checkout");
    let removed_html: String = removed.iter().map(|r| format!("<div class=\"woocommerce-error\" role=\"alert\">{r}</div>")).collect();
    let chosen = form["payment_method"].as_str().unwrap_or("");
    let enabled: Vec<&str> = GATEWAYS.iter().copied().filter(|g| gateway_enabled(host, g) && (*g != "cod" || cod_allowed(host, tot.shipping.as_ref()))).collect();
    let gateways: String = enabled
        .iter()
        .enumerate()
        .map(|(i, g)| {
            let checked = chosen == *g || (chosen.is_empty() && i == 0);
            let desc = gateway_text(host, g, "description");
            format!(
                "<li class=\"wc_payment_method payment_method_{g}\"><input id=\"payment_method_{g}\" type=\"radio\" class=\"input-radio\" name=\"payment_method\" value=\"{g}\"{}><label for=\"payment_method_{g}\">{}</label>{}</li>",
                if checked { " checked" } else { "" },
                esc(&orders::gateway_title(host, g)),
                if desc.is_empty() { String::new() } else { format!("<div class=\"payment_box payment_method_{g}\"><p>{}</p></div>", esc(&desc)) }
            )
        })
        .collect();
    let terms_id = catalog::setting_i64(host, "terms_page_id", 0);
    let terms = if terms_id > 0 {
        let url = host.post_get(terms_id)?.and_then(|p| p["url"].as_str().map(String::from)).unwrap_or_default();
        format!("<p class=\"form-row validate-required\"><label class=\"woocommerce-form__label checkbox\"><input type=\"checkbox\" class=\"input-checkbox\" name=\"terms\" id=\"terms\" value=\"on\" required> <span>I have read and agree to the website <a href=\"{}\" target=\"_blank\">terms and conditions</a></span> <abbr class=\"required\" title=\"required\">*</abbr></label></p>", esc(&url))
    } else {
        String::new()
    };
    Ok(format!(
        "{notices}{removed_html}<div class=\"woocommerce-form-coupon-toggle\"><div class=\"woocommerce-info\">Have a coupon? <a href=\"#coupon_code\" class=\"showcoupon\">Click here to enter your code</a></div></div>{coupon_form}<form name=\"checkout\" method=\"post\" class=\"checkout woocommerce-checkout\" action=\"{action}\" novalidate>\
         <div class=\"col2-set\" id=\"customer_details\"><div class=\"col-1\"><div class=\"woocommerce-billing-fields\"><h3>Billing details</h3><div class=\"woocommerce-billing-fields__field-wrapper\">{fields}</div></div></div>\
         <div class=\"col-2\"><div class=\"woocommerce-additional-fields\"><h3>Additional information</h3><p class=\"form-row notes\" id=\"order_comments_field\"><label for=\"order_comments\">Order notes <span class=\"optional\">(optional)</span></label><span class=\"woocommerce-input-wrapper\"><textarea name=\"order_comments\" class=\"input-text\" id=\"order_comments\" placeholder=\"Notes about your order, e.g. special notes for delivery.\" rows=\"2\" cols=\"5\">{note}</textarea></span></p></div></div></div>\
         <h3 id=\"order_review_heading\">Your order</h3><div id=\"order_review\" class=\"woocommerce-checkout-review-order\"><table class=\"shop_table woocommerce-checkout-review-order-table\"><thead><tr><th class=\"product-name\">Product</th><th class=\"product-total\">Subtotal</th></tr></thead><tbody>{rows}</tbody>\
         <tfoot><tr class=\"cart-subtotal\"><th>Subtotal</th><td><span class=\"amount\">{sub_html}</span></td></tr>{coupon_rows}{shipping_row}{tax_rows}<tr class=\"order-total\"><th>Total</th><td><strong><span class=\"amount\">{total_html}</span></strong>{includes}</td></tr></tfoot></table>\
         <div id=\"payment\" class=\"woocommerce-checkout-payment\">{payments}<div class=\"form-row place-order\">{terms}<button type=\"submit\" class=\"button alt\" name=\"woocommerce_checkout_place_order\" id=\"place_order\" value=\"Place order\">Place order</button></div></div></div></form>",
        action = esc(&crate::shop_url(host, "checkout_place")),
        note = esc(form["order_comments"].as_str().unwrap_or("")),
        payments = if gateways.is_empty() { "<div class=\"woocommerce-info\">Sorry, it seems that there are no available payment methods. Please contact us if you require assistance or wish to make alternate arrangements.</div>".to_string() } else { format!("<ul class=\"wc_payment_methods payment_methods methods\">{gateways}</ul>") },
    ))
}

/// The order-received page (WooCommerce checkout/thankyou.php + order-details).
fn received(host: &Host, ctx: &Json, owner: &Owner, id: i64, key: &str) -> PResult<String> {
    let not_found = "<div class=\"woocommerce-error\" role=\"alert\">Sorry, this order is invalid and cannot be paid for.</div>".to_string();
    let Some(order) = orders::get(host, id)? else { return Ok(not_found) };
    let m = &order["meta"];
    if key.is_empty() || !same_key(m["order_key"].as_str().unwrap_or(""), key) {
        return Ok(not_found);
    }
    let data = cart::load(host, owner)?;
    let mine = owner.user_id.map(|u| m["customer_id"].as_i64() == Some(u)).unwrap_or(false) || (owner.visitor.is_some() && m["visitor"].as_str() == owner.visitor.as_deref());
    let fresh = order["date"].as_str().map(|d| cart::add_seconds(d, 600) > crate::products::now_utc(host)).unwrap_or(false);
    let verified = data["orders"].as_array().map(|a| a.iter().any(|x| x.as_i64() == Some(id))).unwrap_or(false);
    if !((mine && fresh) || verified) {
        let notices = cart::take_notices(host, owner)?;
        return Ok(format!(
            "{notices}<form class=\"woocommerce-form woocommerce-verify-email\" method=\"post\" action=\"{}\"><p>To view this page, you must either <a href=\"{}\">login</a> or verify the email address associated with the order.</p>\
             <p class=\"form-row\"><label for=\"email\">Email address <span class=\"required\">*</span></label><input type=\"email\" class=\"input-text\" name=\"email\" id=\"email\" autocomplete=\"email\" required></p>\
             <input type=\"hidden\" name=\"order_id\" value=\"{id}\"><input type=\"hidden\" name=\"key\" value=\"{}\"><p class=\"form-row\"><button type=\"submit\" class=\"button\" name=\"verify\" value=\"1\">Verify</button></p></form>",
            esc(&crate::shop_url(host, "order_verify")),
            esc(&crate::shop_url(host, "myaccount")),
            esc(key)
        ));
    }
    let _ = ctx;
    let cur = m["currency"].as_str().unwrap_or("EUR");
    let total = orders::money_text(host, &m["order_total"]["amount"], cur);
    let gateway = m["payment_method"].as_str().unwrap_or("");
    let instr = host.setting(&format!("shop_gateway_{gateway}"), "instructions").ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default();
    let mut rows = String::new();
    for l in orders::items(host, id)?.iter().filter(|l| l["item_type"].as_str() == Some("line_item")) {
        let attrs = l["meta"]["attributes"].as_str().unwrap_or("");
        rows.push_str(&format!(
            "<tr class=\"woocommerce-table__line-item order_item\"><td class=\"woocommerce-table__product-name product-name\">{}{} <strong class=\"product-quantity\">&times;&nbsp;{}</strong></td><td class=\"woocommerce-table__product-total product-total\"><span class=\"amount\">{}</span></td></tr>",
            esc(l["name"].as_str().unwrap_or("")),
            if attrs.is_empty() { String::new() } else { format!("<dl class=\"variation\"><dd>{}</dd></dl>", esc(attrs)) },
            l["quantity"],
            esc(&orders::money_text(host, &l["total"], cur))
        ));
    }
    let b = &m["billing"];
    let line = |k: &str| esc(b[k].as_str().unwrap_or(""));
    Ok(format!(
        "<div class=\"woocommerce-order\"><p class=\"woocommerce-notice woocommerce-notice--success woocommerce-thankyou-order-received\">Thank you. Your order has been received.</p>\
         <ul class=\"woocommerce-order-overview woocommerce-thankyou-order-details order_details\"><li class=\"woocommerce-order-overview__order order\">Order number: <strong>{id}</strong></li><li class=\"woocommerce-order-overview__date date\">Date: <strong>{date}</strong></li>\
         <li class=\"woocommerce-order-overview__email email\">Email: <strong>{email}</strong></li><li class=\"woocommerce-order-overview__total total\">Total: <strong><span class=\"amount\">{total}</span></strong></li><li class=\"woocommerce-order-overview__payment-method method\">Payment method: <strong>{method}</strong></li></ul>\
         {instr}{downloads}<section class=\"woocommerce-order-details\"><h2 class=\"woocommerce-order-details__title\">Order details</h2><table class=\"woocommerce-table woocommerce-table--order-details shop_table order_details\"><thead><tr><th>Product</th><th>Total</th></tr></thead><tbody>{rows}</tbody>\
         <tfoot><tr><th scope=\"row\">Subtotal:</th><td><span class=\"amount\">{sub}</span></td></tr><tr><th scope=\"row\">Payment method:</th><td>{method}</td></tr><tr><th scope=\"row\">Total:</th><td><span class=\"amount\">{total}</span></td></tr></tfoot></table></section>\
         <section class=\"woocommerce-customer-details\"><h2 class=\"woocommerce-column__title\">Billing address</h2><address>{fname} {lname}<br>{addr}<br>{pc} {city}<br>{country}<p class=\"woocommerce-customer-details--phone\">{phone}</p><p class=\"woocommerce-customer-details--email\">{email}</p></address></section></div>",
        date = esc(order["date"].as_str().unwrap_or("")),
        email = esc(m["billing_email"].as_str().unwrap_or("")),
        method = esc(m["payment_method_title"].as_str().unwrap_or("")),
        instr = if instr.is_empty() { String::new() } else { format!("<p class=\"gateway-instructions\">{}</p>", esc(&instr)) },
        downloads = if ["processing", "completed"].contains(&m["order_status"].as_str().unwrap_or("")) { crate::downloads::links_html(host, id)? } else { String::new() },
        sub = esc(&orders::money_text(host, &m["subtotal"]["amount"], cur)),
        fname = line("first_name"),
        lname = line("last_name"),
        addr = line("address_1"),
        pc = line("postcode"),
        city = line("city"),
        country = line("country"),
        phone = line("phone"),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emails() {
        assert!(valid_email("a.b@example.com"));
        assert!(!valid_email("a.b@example"));
        assert!(!valid_email("a b@example.com"));
        assert!(!valid_email("@example.com"));
    }

    #[test]
    fn keys_compare() {
        assert!(same_key("bso_abc", "bso_abc"));
        assert!(!same_key("bso_abc", "bso_abd"));
        assert!(!same_key("bso_abc", "bso_ab"));
    }

    #[test]
    fn validation_messages() {
        let input = json!({"billing_first_name": "Ann", "billing_last_name": "", "billing_country": "UA", "billing_address_1": "Main 1", "billing_city": "Kyiv", "billing_postcode": "01001", "billing_phone": "+380 44 000", "billing_email": "ann@example", "payment_method": "bacs"});
        let e = validate(&input, false).unwrap_err();
        assert!(e.iter().any(|m| m.contains("Billing Last name")));
        assert!(e.iter().any(|m| m.contains("not a valid email")));
        let mut ok = input.clone();
        ok["billing_last_name"] = json!("Bee");
        ok["billing_email"] = json!("ann@example.com");
        assert!(validate(&ok, false).is_ok());
        assert!(validate(&ok, true).is_err());
    }
}
