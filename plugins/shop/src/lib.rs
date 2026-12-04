//! shop: products, categories, tags, brands and global attributes (pa_*), prices with a sale
//! schedule, catalog pages with WooCommerce sorting, related and upsell products, the
//! [products] shortcode and public catalog MCP tools. Stage 1 of the WooCommerce rebuild
//! (tasks/specs/woocommerce-features.md); cart, checkout and orders come next.
#![forbid(unsafe_code)]

pub mod account;
pub mod attributes;
pub mod cart;
pub mod catalog;
pub mod checkout;
pub mod coupons;
pub mod downloads;
pub mod orders;
pub mod orders_admin;
pub mod products;
pub mod reports;
pub mod totals;
pub mod reviews;
pub mod shipping;
pub mod tax;
pub mod variations;

use wprust_sdk::prelude::*;
use catalog::esc;

#[derive(Default)]
pub struct Plugin;

pub fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for ch in s.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn id_of(v: &Json) -> i64 {
    v["id"].as_i64().or_else(|| v.as_i64()).unwrap_or(0)
}

/// The product view the templates pass in (may be a bare id).
fn product_item(host: &Host, v: &Json) -> PResult<Option<Json>> {
    if v.is_object() && !v["meta"].is_null() {
        return Ok(Some(v.clone()));
    }
    host.post_get(id_of(v))
}

/// Products for related/upsell lists, rendered by the theme's loop.
fn products_by_ids(host: &Host, ids: &[i64], limit: usize) -> PResult<Vec<Json>> {
    if ids.is_empty() {
        return Ok(vec![]);
    }
    let spec = json!({"type": "product", "status": "publish", "ids": ids, "limit": limit, "meta": [catalog::visibility_filter(false)]});
    Ok(catalog::run_query(host, spec)?.items)
}

/// The main archive query of products: sorting (?orderby=), page size and visibility.
fn shape_main_query(host: &Host, mut spec: Json, args: &Json) -> Json {
    if args["main"].as_bool() != Some(true) {
        return spec;
    }
    let types: Vec<String> = match &spec["type"] {
        Json::String(s) => vec![s.clone()],
        Json::Array(a) => a.iter().filter_map(|x| x.as_str().map(String::from)).collect(),
        _ => vec![],
    };
    let search = spec["search"].as_str().map(|s| !s.is_empty()).unwrap_or(false);
    if types != ["product"] && !(search && types.contains(&"product".to_string())) {
        return spec;
    }
    if types == ["product"] {
        let def = catalog::setting_str(host, "default_orderby", "menu_order");
        let ob = args["query"]["orderby"].as_str().filter(|o| catalog::ORDERBY.contains(o)).map(String::from).unwrap_or(def);
        spec["order"] = json!(catalog::order_spec(&ob));
        spec["limit"] = json!(catalog::setting_i64(host, "per_page", 12).clamp(1, 100));
    }
    let mut meta = spec["meta"].as_array().cloned().unwrap_or_default();
    meta.push(catalog::visibility_filter(search));
    if host.setting("shop_products", "hide_out_of_stock").ok().and_then(|v| v.as_bool()).unwrap_or(false) {
        meta.push(json!({"key": "stock_status", "op": "ne", "value": "outofstock"}));
    }
    spec["meta"] = json!(meta);
    spec
}

fn related(host: &Host, item: &Json, limit: usize) -> PResult<Vec<Json>> {
    let id = id_of(item);
    let mut tax = Vec::new();
    for t in ["product_cat", "product_tag"] {
        let ids: Vec<i64> = item["terms"][t].as_array().cloned().unwrap_or_default().iter().filter_map(|x| x["id"].as_i64()).collect();
        if !ids.is_empty() {
            tax.push(json!({"taxonomy": t, "terms": ids}));
        }
    }
    if tax.is_empty() {
        return Ok(vec![]);
    }
    // Shared category OR tag: two queries merged (the query engine ANDs taxonomy filters).
    let mut out: Vec<Json> = Vec::new();
    for t in tax {
        let spec = json!({"type": "product", "status": "publish", "tax": [t], "exclude": [id], "order": "rand", "limit": limit, "meta": [catalog::visibility_filter(false)]});
        for p in catalog::run_query(host, spec)?.items {
            if !out.iter().any(|o| o["id"] == p["id"]) {
                out.push(p);
            }
        }
    }
    out.truncate(limit);
    Ok(out)
}

fn shortcode_products(host: &Host, attrs: &Json, ctx: &Json) -> PResult<String> {
    let limit = attrs["limit"].as_u64().unwrap_or(4).clamp(1, 48);
    let columns = attrs["columns"].as_u64().unwrap_or(4).clamp(1, 6);
    let mut input = attrs.clone();
    if let Some(c) = attrs["category"].as_str() {
        input["category"] = json!(c);
    }
    let r = catalog::run_query(host, catalog::filter_spec(host, &input, limit))?;
    let currency = catalog::currency_of(host, ctx);
    let mut html = format!("<div class=\"shop-products columns-{columns}\"><ul class=\"products columns-{columns}\">");
    for p in &r.items {
        let img = p["thumbnail"]["sizes"]["medium"]["url"].as_str().or(p["thumbnail"]["url"].as_str()).unwrap_or("");
        let alt = p["thumbnail"]["alt"].as_str().unwrap_or("");
        html.push_str(&format!(
            "<li class=\"product type-product\"><a href=\"{url}\" class=\"product-link\">{img}<h2 class=\"product-title\">{title}</h2>{sale}{price}</a>{button}</li>",
            url = esc(p["url"].as_str().unwrap_or("")),
            img = if img.is_empty() { String::new() } else { format!("<img src=\"{}\" alt=\"{}\" loading=\"lazy\" width=\"300\" height=\"300\">", esc(img), esc(alt)) },
            title = esc(p["title_raw"].as_str().unwrap_or("")),
            sale = if p["meta"]["on_sale"].as_bool().unwrap_or(false) { "<span class=\"onsale\">Sale!</span>" } else { "" },
            price = catalog::price_html(host, p, &currency)?,
            button = add_to_cart_html(host, p, true),
        ));
    }
    html.push_str("</ul></div>");
    Ok(html)
}

/// Site URLs of the shop: the cart routes and the shop pages (pages chosen in the shop settings).
pub fn shop_url(host: &Host, name: &str) -> String {
    let site = host.site().ok().and_then(|s| s["url"].as_str().map(|u| u.trim_end_matches('/').to_string())).unwrap_or_default();
    let page = |key: &str, fallback: &str| {
        let id = host.setting("shop_products", key).ok().and_then(|v| v.as_i64()).unwrap_or(0);
        if id > 0 {
            if let Ok(Some(p)) = host.post_get(id) {
                if let Some(u) = p["url"].as_str() {
                    return u.to_string();
                }
            }
        }
        format!("{site}/{fallback}/")
    };
    match name {
        "cart_add" => format!("{site}/shop/cart/add"),
        "cart_update" => format!("{site}/shop/cart/update"),
        "cart_remove" => format!("{site}/shop/cart/remove"),
        "cart_undo" => format!("{site}/shop/cart/undo"),
        "cart_fragment" => format!("{site}/shop/cart/fragment"),
        "cart_coupon" => format!("{site}/shop/cart/coupon"),
        "cart_shipping" => format!("{site}/shop/cart/shipping"),
        "checkout_place" => format!("{site}/shop/checkout"),
        "order_verify" => format!("{site}/shop/order/verify-email"),
        "account_address" => format!("{site}/shop/account/address"),
        "account_details" => format!("{site}/shop/account/details"),
        "cart" => page("cart_page_id", "cart"),
        "checkout" => page("checkout_page_id", "checkout"),
        "myaccount" => page("myaccount_page_id", "my-account"),
        _ => format!("{site}/shop/"),
    }
}

/// What the single-product form needs: purchasable, in stock, the stock line, the max quantity.
fn add_to_cart_state(host: &Host, item: &Json) -> Json {
    let ptype = catalog::product_type(item);
    let m = &item["meta"];
    let purchasable = ptype == "simple" && catalog::has_price(item) && item["status"].as_str() == Some("publish");
    let st = variations::stock_status(item, catalog::setting_i64(host, "no_stock_amount", 0));
    let managed = m["manage_stock"].as_bool().unwrap_or(false);
    let qty = m["stock"].as_i64().unwrap_or(0);
    let backorders = m["backorders"].as_str().map(|b| b != "no" && !b.is_empty()).unwrap_or(false);
    let (html, class) = match st.as_str() {
        "outofstock" => ("Out of stock".to_string(), "out-of-stock"),
        "onbackorder" => ("Available on backorder".to_string(), "available-on-backorder"),
        _ if managed && qty > 0 && catalog::setting_str(host, "stock_format", "") != "no_amount" => (format!("{qty} in stock"), "in-stock"),
        _ => (String::new(), "in-stock"),
    };
    let max = if m["sold_individually"].as_bool().unwrap_or(false) { 1 } else if managed && !backorders && qty > 0 { qty.min(9999) } else { 9999 };
    json!({"purchasable": purchasable, "in_stock": st != "outofstock", "stock_html": html, "stock_class": class, "max_qty": max})
}

/// The buy button: external products link to the seller (a GET form, like WooCommerce).
fn add_to_cart_html(host: &Host, item: &Json, in_loop: bool) -> String {
    let ptype = catalog::product_type(item);
    if ptype == "external" {
        let url = item["meta"]["product_url"].as_str().unwrap_or("");
        if url.is_empty() {
            return String::new();
        }
        let text = item["meta"]["button_text"].as_str().filter(|t| !t.is_empty()).map(String::from).unwrap_or_else(|| catalog::setting_str(host, "external_button_text", "Buy product"));
        return if in_loop {
            format!("<a href=\"{}\" class=\"button product_type_external\" rel=\"nofollow sponsored noopener\" target=\"_blank\">{}</a>", esc(url), esc(&text))
        } else {
            // WooCommerce uses a GET form; a link does the same and passes the HTML sanitizer.
            format!("<p class=\"cart\"><a href=\"{}\" class=\"single_add_to_cart_button button alt\" rel=\"nofollow sponsored noopener\" target=\"_blank\">{}</a></p>", esc(url), esc(&text))
        };
    }
    if in_loop && (ptype == "variable" || ptype == "grouped") {
        let text = if ptype == "variable" { "Select options" } else { "View products" };
        return format!("<a href=\"{}\" class=\"button product_type_{ptype}\" aria-label=\"{} &ldquo;{}&rdquo;\">{text}</a>", esc(item["url"].as_str().unwrap_or("")), if ptype == "variable" { "Select options for" } else { "View products in the" }, esc(item["title_raw"].as_str().unwrap_or("")));
    }
    if !catalog::in_stock(item) {
        return "<p class=\"stock out-of-stock\">Out of stock</p>".into();
    }
    // Simple and purchasable: a form posting to the cart (shop.js sends it without a page load).
    if in_loop && ptype == "simple" && catalog::has_price(item) {
        return format!(
            "<form class=\"cart loop-add-to-cart\" action=\"{}\" method=\"post\"><input type=\"hidden\" name=\"product_id\" value=\"{}\"><input type=\"hidden\" name=\"quantity\" value=\"1\"><button type=\"submit\" class=\"button product_type_simple add_to_cart_button ajax_add_to_cart\" aria-label=\"Add to cart: &ldquo;{}&rdquo;\">Add to cart</button></form>",
            esc(&shop_url(host, "cart_add")),
            id_of(item),
            esc(item["title_raw"].as_str().unwrap_or(""))
        );
    }
    if in_loop {
        format!("<a href=\"{}\" class=\"button product_type_{}\">Read more</a>", esc(item["url"].as_str().unwrap_or("")), esc(&ptype))
    } else {
        String::new()
    }
}

impl wprust_sdk::Plugin for Plugin {
    fn register(&mut self, r: &mut Registrar, _host: &Host) -> PResult<()> {
        r.action("post_saved", products::on_saved);
        r.action("comment_changed", reviews::on_changed);
        r.filter("comment_pre_save", reviews::pre_save);
        r.filter("query_spec", |host, spec, args| Ok(shape_main_query(host, spec, args)));
        r.price_stage("base", products::price_base);
        r.price_stage("tax", tax::price_stage);
        r.cron("scheduled_sales", products::scheduled_sales);
        r.cron("cleanup_sessions", cart::cleanup);

        // ---- cart (stage 4)
        r.route("cart_add", "POST", "/shop/cart/add", cart::route_add);
        r.route("cart_update", "POST", "/shop/cart/update", cart::route_update);
        r.route("cart_undo", "POST", "/shop/cart/undo", cart::route_undo);
        r.route("cart_fragment", "GET", "/shop/cart/fragment", cart::route_fragment);
        r.route("cart_coupon", "POST", "/shop/cart/coupon", cart::route_coupon);
        r.route("cart_shipping", "POST", "/shop/cart/shipping", cart::route_shipping);
        // ---- shipping (stage 8)
        r.admin_page(
            AdminPage {
                id: "shop-shipping".into(),
                title: "Shipping zones".into(),
                menu_title: "Shipping".into(),
                parent: Some("plugin?page=shop-orders".into()),
                capability: "manage_options".into(),
                icon: None,
                position: None,
            },
            shipping::admin_page,
        );
        r.mcp_tool("shipping.zones", |host, _input, _| {
            let mut list = Vec::new();
            let mut zs = shipping::zones(host)?;
            zs.push(json!({"id": 0, "name": "Locations not covered by your other zones", "regions": [], "sort": 9999}));
            for z in zs {
                let ms: Vec<Json> = shipping::methods(host, z["id"].as_i64().unwrap_or(0))?.iter().map(|m| json!({"instance_id": m["instance_id"], "method_id": m["method_id"], "enabled": m["enabled"].as_bool().unwrap_or(m["enabled"].as_i64() == Some(1)), "settings": m["settings"]})).collect();
                list.push(json!({"id": z["id"], "name": z["name"], "sort": z["sort"], "regions": z["regions"], "methods": ms}));
            }
            Ok(json!({"zones": list}))
        });
        r.mcp_tool("shipping.save_zone", |host, input, _| shipping::save_zone(host, input));
        // ---- taxes (stage 9)
        r.admin_page(
            AdminPage {
                id: "shop-tax".into(),
                title: "Tax rates".into(),
                menu_title: "Tax".into(),
                parent: Some("plugin?page=shop-orders".into()),
                capability: "manage_options".into(),
                icon: None,
                position: None,
            },
            tax::admin_page,
        );
        r.mcp_tool("tax.rates", |host, _input, _| {
            let rows: Vec<Json> = tax::rows(host)?.iter().map(|r| json!({"id": r["id"], "tax_class": r["tax_class"], "country": r["country"], "state": r["state"], "postcodes": r["postcodes"], "cities": r["cities"], "rate": r["rate"], "name": r["name"], "priority": r["priority"], "compound": r["compound"], "shipping": r["shipping"]})).collect();
            Ok(json!({"classes": tax::classes(host).iter().map(|(s, n)| json!({"slug": s, "name": n})).collect::<Vec<_>>(), "rates": rows}))
        });
        // ---- downloads, reports, CSV, personal data (stage 10)
        r.route("download", "GET", "/shop/download/{token}", downloads::route);
        r.route("export_products", "GET", "/shop/export/products.csv", reports::export_route);
        r.filter("admin_dashboard_widgets", reports::dashboard_widget);
        r.cron("retention", reports::retention);
        r.admin_page(
            AdminPage { id: "shop-reports".into(), title: "Reports".into(), menu_title: "Reports".into(), parent: Some("plugin?page=shop-orders".into()), capability: "edit_posts".into(), icon: None, position: None },
            reports::admin_page,
        );
        r.admin_page(
            AdminPage { id: "shop-csv".into(), title: "Import / Export products".into(), menu_title: "Import / Export".into(), parent: Some("edit?post_type=product".into()), capability: "edit_posts".into(), icon: None, position: None },
            reports::csv_page,
        );
        r.mcp_tool("orders.payment_complete", |host, input, caller| {
            let id = input["id"].as_i64().unwrap_or(0);
            let st = downloads::payment_complete(host, id, input["transaction_id"].as_str().unwrap_or(""), &format!("mcp:{}", caller.key_id.unwrap_or(0)))?;
            Ok(json!({"id": id, "status": st}))
        });
        r.mcp_tool("reports.sales", |host, input, _| reports::sales(host, input["from"].as_str().unwrap_or("2000-01-01"), input["to"].as_str().unwrap_or("2100-01-01")));
        r.mcp_tool("products.export_csv", |host, _input, _| Ok(json!({"csv": reports::export_csv(host)?})));
        r.mcp_tool("products.import_csv", |host, input, _| reports::import_csv(host, input["csv"].as_str().unwrap_or("")));
        r.mcp_tool("shop.personal_data_export", |host, input, _| reports::personal_export(host, input["email"].as_str().unwrap_or("")));
        r.mcp_tool("shop.personal_data_erase", |host, input, _| reports::personal_erase(host, input["email"].as_str().unwrap_or("")));
        r.mcp_tool("tax.save_rates", |host, input, _| tax::save_rates(host, input["class"].as_str().unwrap_or(""), &input["rates"].as_array().cloned().unwrap_or_default()));
        r.mcp_tool("shipping.delete_zone", |host, input, _| shipping::delete_zone(host, input["id"].as_i64().unwrap_or(0)));
        // ---- coupons (stage 7)
        r.mcp_tool("coupons.list", |host, _input, _| {
            let spec: QuerySpec = serde_json::from_value(json!({"type": "shop_coupon", "status": "any", "limit": 200, "order": "title_asc"})).map_err(|e| e.to_string())?;
            let list: Vec<Json> = host.query(&spec)?.items.iter().map(|c| json!({"id": c["id"], "code": c["title_raw"], "status": c["status"], "discount_type": coupons::kind(c), "amount": coupons::amount(c).to_string(), "usage_count": c["meta"]["usage_count"].as_i64().unwrap_or(0), "usage_limit": c["meta"]["usage_limit"].as_i64().unwrap_or(0), "date_expires": c["meta"]["date_expires"].as_str().unwrap_or("")})).collect();
            Ok(json!({"coupons": list}))
        });
        r.mcp_tool("coupons.save", |host, input, _| coupons::save(host, input));
        r.mcp_tool("coupons.delete", |host, input, _| {
            let id = input["id"].as_i64().unwrap_or(0);
            let Some(c) = host.post_get(id)?.filter(|c| c["type"].as_str() == Some("shop_coupon")) else { return Err(format!("404: coupon {id} not found")) };
            host.call("post.delete", &json!({"id": c["id"]}))?;
            Ok(json!({"deleted": id}))
        });
        r.template_fn("cart_count", |host, _args, kw| {
            let owner = cart::Owner::from_ctx(&kw["_ctx"]);
            if owner.user_id.is_none() && owner.visitor.is_none() {
                return Ok(json!(0));
            }
            Ok(json!(cart::count(&cart::load(host, &owner)?)))
        });
        r.template_fn("shop_notices", |host, _args, kw| Ok(json!({"form_html": cart::take_notices(host, &cart::Owner::from_ctx(&kw["_ctx"]))?})));
        r.shortcode("shop_cart", |host, _attrs, _content, ctx| cart::page(host, ctx));
        // ---- checkout and orders (stage 5)
        r.route("checkout_place", "POST", "/shop/checkout", checkout::route_place);
        r.route("order_verify", "POST", "/shop/order/verify-email", checkout::route_verify);
        r.shortcode("shop_checkout", |host, _attrs, _content, ctx| checkout::page(host, ctx));
        r.shortcode("woocommerce_checkout", |host, _attrs, _content, ctx| checkout::page(host, ctx));
        r.cron("cancel_unpaid", orders::cancel_unpaid);
        // ---- order admin, refunds, My Account (stage 6)
        r.admin_page(
            AdminPage {
                id: "shop-orders".into(),
                title: "Orders".into(),
                menu_title: "Orders".into(),
                parent: None,
                capability: "edit_posts".into(),
                icon: Some("dashicons-cart".into()),
                position: Some(27),
            },
            orders_admin::page,
        );
        r.mcp_tool("orders.refund", |host, input, caller| {
            let lines: Vec<(i64, i64)> = input["lines"].as_array().cloned().unwrap_or_default().iter().filter_map(|l| Some((l["item_id"].as_i64()?, l["qty"].as_i64()?))).collect();
            orders::refund(host, input["id"].as_i64().unwrap_or(0), &lines, input["amount"].as_str(), input["reason"].as_str().unwrap_or(""), input["restock"].as_bool().unwrap_or(true), &format!("mcp:{}", caller.key_id.unwrap_or(0)))
        });
        r.route("account_address", "POST", "/shop/account/address", account::route_address);
        r.route("account_details", "POST", "/shop/account/details", account::route_details);
        r.shortcode("shop_my_account", |host, _attrs, _content, ctx| account::page(host, ctx));
        r.shortcode("woocommerce_my_account", |host, _attrs, _content, ctx| account::page(host, ctx));
        r.mcp_tool("orders.get", |host, input, _| {
            let id = input["id"].as_i64().unwrap_or(0);
            let Some(o) = orders::get(host, id)? else { return Err(format!("404: order {id} not found")) };
            let m = &o["meta"];
            let items: Vec<Json> = orders::items(host, id)?.iter().map(|l| json!({"id": l["id"], "name": l["name"], "product_id": l["product_id"], "variation_id": l["variation_id"], "quantity": l["quantity"], "total": l["total"].as_str().map(String::from).unwrap_or_else(|| l["total"].to_string())})).collect();
            let notes: Vec<Json> = orders::notes(host, id)?.iter().map(|n| json!({"note": n["note"], "to_customer": n["to_customer"].as_bool().unwrap_or(n["to_customer"].as_i64() == Some(1)), "added_by": n["added_by"], "created_at": n["created_at"]})).collect();
            Ok(json!({"id": id, "status": m["order_status"], "date": o["date"], "currency": m["currency"], "total": m["order_total"]["amount"], "subtotal": m["subtotal"]["amount"], "payment_method": m["payment_method"], "billing": m["billing"], "stock_reduced": m["stock_reduced"].as_bool().unwrap_or(false), "items": items, "notes": notes}))
        });
        r.mcp_tool("orders.set_status", |host, input, caller| {
            let id = input["id"].as_i64().unwrap_or(0);
            let to = input["status"].as_str().unwrap_or("");
            orders::set_status(host, id, to, input["note"].as_str(), &format!("mcp:{}", caller.key_id.unwrap_or(0)))?;
            Ok(json!({"id": id, "status": to}))
        });
        r.shortcode("woocommerce_cart", |host, _attrs, _content, ctx| cart::page(host, ctx));

        // ---- template functions
        r.template_fn("price_html", |host, args, kw| {
            let ctx = kw["_ctx"].clone();
            let Some(item) = product_item(host, args.first().unwrap_or(&Json::Null))? else { return Ok(json!({"html": ""})) };
            let currency = catalog::currency_of(host, &ctx);
            Ok(json!({"html": catalog::price_html(host, &item, &currency)?}))
        });
        r.template_fn("rating_html", |host, args, _kw| {
            let Some(item) = product_item(host, args.first().unwrap_or(&Json::Null))? else { return Ok(json!({"html": ""})) };
            Ok(json!({"html": reviews::rating_html(&item)}))
        });
        r.template_fn("add_to_cart", |host, args, kw| {
            let Some(item) = product_item(host, args.first().unwrap_or(&Json::Null))? else { return Ok(json!({"html": ""})) };
            // Simple products in a loop get a small add-to-cart form (kept by the form sanitizer).
            Ok(json!({"form_html": add_to_cart_html(host, &item, kw["loop"].as_bool().unwrap_or(false))}))
        });
        r.template_fn("product_attributes", |host, args, _kw| {
            let Some(item) = product_item(host, args.first().unwrap_or(&Json::Null))? else { return Ok(json!([])) };
            Ok(json!(catalog::attributes_table(host, &item)))
        });
        r.template_fn("product_gallery", |host, args, _kw| {
            let Some(item) = product_item(host, args.first().unwrap_or(&Json::Null))? else { return Ok(json!([])) };
            let ids: Vec<i64> = item["meta"]["gallery"].as_array().cloned().unwrap_or_default().iter().filter_map(|v| v.as_i64()).collect();
            let mut out = Vec::new();
            for id in ids.iter().take(20) {
                let m = host.call("media.get", &json!({"id": id}))?;
                if !m.is_null() {
                    out.push(m);
                }
            }
            Ok(json!(out))
        });
        r.template_fn("related_products", |host, args, kw| {
            let Some(item) = product_item(host, args.first().unwrap_or(&Json::Null))? else { return Ok(json!([])) };
            Ok(json!(related(host, &item, kw["limit"].as_u64().unwrap_or(4).clamp(1, 12) as usize)?))
        });
        r.template_fn("upsell_products", |host, args, kw| {
            let Some(item) = product_item(host, args.first().unwrap_or(&Json::Null))? else { return Ok(json!([])) };
            let ids: Vec<i64> = item["meta"]["upsell_ids"].as_array().cloned().unwrap_or_default().iter().filter_map(|v| v.as_i64()).collect();
            Ok(json!(products_by_ids(host, &ids, kw["limit"].as_u64().unwrap_or(4).clamp(1, 12) as usize)?))
        });
        r.template_fn("shop_orderby", |host, _args, kw| {
            let ctx = kw["_ctx"].clone();
            let def = catalog::setting_str(host, "default_orderby", "menu_order");
            let current = ctx["query"]["orderby"].as_str().filter(|o| catalog::ORDERBY.contains(o)).map(String::from).unwrap_or(def);
            let options = [("menu_order", "Default sorting"), ("popularity", "Sort by popularity"), ("rating", "Sort by average rating"), ("date", "Sort by latest"), ("price", "Sort by price: low to high"), ("price-desc", "Sort by price: high to low")];
            Ok(json!({"current": current, "options": options.iter().map(|(v, l)| json!({"value": v, "label": l, "selected": *v == current})).collect::<Vec<_>>()}))
        });

        r.template_fn("variations", |host, args, kw| {
            let ctx = kw["_ctx"].clone();
            let Some(item) = product_item(host, args.first().unwrap_or(&Json::Null))? else { return Ok(Json::Null) };
            variations::matrix(host, &item, &catalog::currency_of(host, &ctx))
        });
        r.template_fn("shop_url", |host, args, _kw| Ok(json!(shop_url(host, args.first().and_then(|a| a.as_str()).unwrap_or("shop")))));
        r.template_fn("add_to_cart_state", |host, args, _kw| {
            let Some(item) = product_item(host, args.first().unwrap_or(&Json::Null))? else { return Ok(json!({"purchasable": false})) };
            Ok(add_to_cart_state(host, &item))
        });
        r.template_fn("grouped_children", |host, args, kw| {
            let ctx = kw["_ctx"].clone();
            let Some(item) = product_item(host, args.first().unwrap_or(&Json::Null))? else { return Ok(json!([])) };
            Ok(json!(variations::grouped_children(host, &item, &catalog::currency_of(host, &ctx))?))
        });

        r.shortcode("products", |host, attrs, _content, ctx| shortcode_products(host, attrs, ctx));

        // ---- MCP
        r.mcp_tool("catalog.search", |host, input, _| {
            let limit = input["limit"].as_u64().unwrap_or(10).clamp(1, 20);
            let spec = catalog::filter_spec(host, &json!({"q": input["q"]}), limit);
            let res = catalog::run_query(host, spec)?;
            let cur = catalog::base_currency(host);
            Ok(json!({"found": res.total, "page": res.page, "pages": res.pages, "products": res.items.iter().map(|p| catalog::public_json(host, p, &cur)).collect::<Vec<_>>()}))
        });
        r.mcp_tool("catalog.filter", |host, input, _| {
            let limit = input["limit"].as_u64().unwrap_or(20).clamp(1, 20);
            let res = catalog::run_query(host, catalog::filter_spec(host, input, limit))?;
            let cur = catalog::base_currency(host);
            Ok(json!({"found": res.total, "page": res.page, "pages": res.pages, "products": res.items.iter().map(|p| catalog::public_json(host, p, &cur)).collect::<Vec<_>>()}))
        });
        r.mcp_tool("catalog.product", |host, input, _| {
            let mut spec = json!({"type": "product", "status": "publish", "limit": 1, "meta": [{"key": "catalog_visibility", "op": "ne", "value": "hidden"}]});
            if let Some(id) = input["id"].as_i64() {
                spec["ids"] = json!([id]);
            } else if let Some(s) = input["slug"].as_str() {
                spec["slug"] = json!(s);
            } else {
                return Err("give id or slug".into());
            }
            let res = catalog::run_query(host, spec)?;
            let item = res.items.into_iter().next().ok_or("product not found")?;
            Ok(catalog::public_json(host, &item, &catalog::base_currency(host)))
        });
        r.mcp_tool("attributes.list", |host, _input, _| {
            let mut out = Vec::new();
            for a in attributes::list(host)? {
                let tax = format!("pa_{}", a["name"].as_str().unwrap_or(""));
                let terms: Vec<Json> = attributes::terms(host, &tax).iter().map(|t| json!({"id": t["id"], "name": t["name"], "slug": t["slug"]})).collect();
                out.push(json!({"id": a["id"], "name": a["name"], "taxonomy": tax, "label": a["label"], "terms": terms}));
            }
            Ok(json!({"attributes": out}))
        });
        r.mcp_tool("attributes.save", |host, input, _| {
            let name = input["name"].as_str().unwrap_or("");
            let (id, created) = attributes::save(host, name, input["label"].as_str().unwrap_or(""), "menu_order")?;
            let tax = format!("pa_{name}");
            let terms: Vec<String> = input["terms"].as_array().cloned().unwrap_or_default().iter().filter_map(|t| t.as_str().map(String::from)).collect();
            // A new taxonomy exists only after the restart: its terms are added by the next call.
            let n = if created { 0 } else { attributes::add_terms(host, &tax, &terms)? };
            if created {
                host.call("structure.reload", &json!({}))?;
            }
            Ok(json!({"id": id, "taxonomy": tax, "created": created, "terms": n, "restart": created}))
        });
        r.mcp_tool("products.save", |host, input, _| products::save(host, input));
        r.mcp_tool("reviews.save", |host, input, _| reviews::save(host, input));

        r.admin_page(
            AdminPage {
                id: "shop-attributes".into(),
                title: "Attributes".into(),
                menu_title: "Attributes".into(),
                parent: Some("edit?post_type=product".into()),
                capability: "manage_options".into(),
                icon: None,
                position: None,
            },
            attributes::page,
        );
        r.admin_page(
            AdminPage {
                id: "shop-variations".into(),
                title: "Variations".into(),
                menu_title: "Variations".into(),
                parent: Some("edit?post_type=product".into()),
                capability: "edit_posts".into(),
                icon: None,
                position: None,
            },
            variations::admin_page,
        );
        r.mcp_tool("variations.list", |host, input, _| {
            let pid = input["product_id"].as_i64().unwrap_or(0);
            let vars: Vec<Json> = variations::list(host, pid, false)?
                .iter()
                .map(|v| json!({"id": v["id"], "status": v["status"], "title": v["title_raw"], "attributes": v["meta"]["variation_attributes"], "price": v["meta"]["price"], "sale_price": v["meta"]["sale_price"], "sku": v["meta"]["sku"], "manage_stock": v["meta"]["manage_stock"], "stock": v["meta"]["stock"], "stock_status": v["meta"]["stock_status"]}))
                .collect();
            Ok(json!({"variations": vars}))
        });
        r.mcp_tool("variations.generate", |host, input, _| variations::generate(host, input["product_id"].as_i64().unwrap_or(0)));
        r.mcp_tool("variations.save", |host, input, _| variations::save(host, input));
        r.mcp_tool("variations.delete", |host, input, _| variations::delete(host, input["id"].as_i64().unwrap_or(0)));
        Ok(())
    }
}

wprust_sdk::export_plugin!(Plugin);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_stripped() {
        assert_eq!(strip_tags("<p>Nice <b>shirt</b></p>\n<p>Cotton</p>"), "Nice shirt Cotton");
    }

    #[test]
    fn sorting_specs() {
        assert_eq!(catalog::order_spec("price"), "meta.active_price_asc");
        assert_eq!(catalog::order_spec("price-desc"), "meta.active_price_desc");
        assert_eq!(catalog::order_spec("popularity"), "meta.total_sales_desc");
        assert_eq!(catalog::order_spec("junk"), "menu_order_asc");
    }
}
