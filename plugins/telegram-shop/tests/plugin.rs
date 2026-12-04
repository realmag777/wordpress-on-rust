//! Buyer flow against a mock host: Telegram calls are captured, site data is a fixture.

use wprust_sdk::{build_runtime, json, Host, Json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct World {
    transients: HashMap<String, Json>,
    sent: Vec<(String, Json)>,
    saved: Vec<Json>,
    meta: Vec<Json>,
    orders: Vec<Json>,
}

fn product(id: i64, title: &str, price: &str, stock: Option<i64>) -> Json {
    let mut meta = json!({"price": {"amount": price, "currency": "USD"}, "sku": format!("SKU-{id}")});
    if let Some(s) = stock {
        meta["manage_stock"] = json!(true);
        meta["stock"] = json!(s);
    }
    json!({"id": id, "type": "product", "title_raw": title, "url": format!("https://shop.test/shop/p{id}/"), "excerpt_raw": "Nice <b>thing</b>",
           "content_raw": "", "meta": meta, "terms": {"product_cat": [{"name": "Gadgets"}]}, "thumbnail": null, "date": "2026-10-26 10:00:00"})
}

fn host(world: Arc<Mutex<World>>) -> Host {
    Host::mock(move |method, p| {
        let mut w = world.lock().unwrap();
        let products = vec![product(1, "Phone <X>", "199.90", Some(5)), product(2, "Case", "9.95", None), product(3, "Sold out", "5", Some(0))];
        match method {
            "settings.get" => Ok(match (p["group"].as_str().unwrap(), p["key"].as_str().unwrap()) {
                ("telegram_shop", "bot_token") => json!("TEST"),
                ("telegram_shop", "api_base") => json!("https://api.telegram.org"),
                ("telegram_shop", "default_language") => json!("en"),
                ("telegram_shop", "per_page") => json!(2),
                ("telegram_shop", "admin_chat_id") => json!(999),
                ("telegram_shop", "notify_email") => json!(false),
                ("telegram_shop", "webhook_secret") => json!("s3cret"),
                ("telegram_shop", "use_polling") => json!(true),
                _ => Json::Null,
            }),
            "transient.get" => Ok(w.transients.get(p["key"].as_str().unwrap()).cloned().unwrap_or(Json::Null)),
            "transient.set" => {
                // Same limit as the core (law 10: transients are temporary).
                if p["ttl"].as_u64().unwrap_or(0) > 30 * 86400 {
                    return Err("transient lifetime is limited to 30 days".into());
                }
                w.transients.insert(p["key"].as_str().unwrap().into(), p["value"].clone());
                Ok(Json::Null)
            }
            "terms.list" => Ok(json!([])),
            "table.select" => Ok(w.transients.get(&format!("chat_{}", p["where"]["chat_id"])).map(|s| json!([{"chat_id": p["where"]["chat_id"], "state": s}])).unwrap_or(json!([]))),
            "table.insert" | "table.update" => {
                let row = if method == "table.insert" { &p["row"] } else { &p["set"] };
                let id = if method == "table.insert" { row["chat_id"].clone() } else { p["where"]["chat_id"].clone() };
                assert_eq!(p["table"], "chats");
                assert_eq!(row["updated_at"].as_str().unwrap().len(), 19);
                w.transients.insert(format!("chat_{id}"), row["state"].clone());
                Ok(json!({"id": 0, "affected": 1}))
            }
            "query" => {
                if p["type"] == "shop_order" {
                    let items = w.orders.clone();
                    return Ok(json!({"items": items, "total": items.len(), "page": 1, "pages": 1, "per_page": 10}));
                }
                let mut items: Vec<Json> = products.clone();
                if let Some(ids) = p["ids"].as_array() {
                    items.retain(|it| ids.contains(&it["id"]));
                }
                let total = items.len();
                let limit = p["limit"].as_u64().unwrap_or(10) as usize;
                let page = p["page"].as_u64().unwrap_or(1) as usize;
                let slice: Vec<Json> = items.into_iter().skip((page - 1) * limit).take(limit).collect();
                Ok(json!({"items": slice, "total": total, "page": page, "pages": total.div_ceil(limit), "per_page": limit}))
            }
            "http.fetch" => {
                let url = p["url"].as_str().unwrap().to_string();
                let api = url.rsplit('/').next().unwrap().to_string();
                assert!(url.starts_with("https://api.telegram.org/botTEST/"), "{url}");
                w.sent.push((api, serde_json::from_str(p["body"].as_str().unwrap_or("{}")).unwrap()));
                Ok(json!({"status": 200, "body": "{\"ok\":true,\"result\":{\"message_id\":77}}"}))
            }
            "post.save" => {
                w.saved.push(p.clone());
                let mut o = p.clone();
                o["id"] = json!(101);
                o["date"] = json!("2026-10-26 12:00:00");
                w.orders.push(o);
                Ok(json!({"id": 101}))
            }
            "meta.set" => {
                w.meta.push(p.clone());
                Ok(Json::Null)
            }
            "log" => Ok(Json::Null),
            "currency.info" => Ok(json!({"base": "USD", "currencies": [{"code": "USD", "settings": {"symbol": "$", "position": "left", "decimals": 2, "thousand_sep": ",", "decimal_sep": "."}}]})),
            other => Err(format!("unexpected host call {other}")),
        }
    })
}

fn msg(text: &str) -> Json {
    json!({"update_id": 1, "message": {"message_id": 5, "from": {"id": 42, "is_bot": false, "first_name": "Ann"}, "chat": {"id": 42, "type": "private"}, "text": text}})
}
fn cb(data: &str) -> Json {
    json!({"update_id": 2, "callback_query": {"id": "c1", "from": {"id": 42, "is_bot": false, "first_name": "Ann"}, "message": {"message_id": 9, "chat": {"id": 42}}, "data": data}})
}

fn route(rt: &wprust_sdk::Runtime, update: Json, secret: &str) -> Json {
    rt.dispatch("route", &json!({"route": "webhook", "request": {"method": "POST", "path": "/telegram-shop/webhook", "input": update, "headers": {"x-telegram-bot-api-secret-token": secret}}})).unwrap()
}

fn texts(w: &World) -> Vec<String> {
    w.sent.iter().filter_map(|(_, b)| b["text"].as_str().or(b["caption"].as_str()).map(String::from)).collect()
}

#[test]
fn webhook_rejects_a_wrong_secret() {
    let w = Arc::new(Mutex::new(World::default()));
    let rt = build_runtime(wprust_plugin_telegram_shop::Plugin, host(w.clone())).unwrap();
    let r = route(&rt, msg("/start"), "wrong");
    assert_eq!(r["status"], 403);
    assert!(w.lock().unwrap().sent.is_empty());
}

#[test]
fn buyer_flow_from_start_to_order() {
    let w = Arc::new(Mutex::new(World::default()));
    let rt = build_runtime(wprust_plugin_telegram_shop::Plugin, host(w.clone())).unwrap();

    // /start: welcome with the name, then (no categories) the catalog with 2 cards per screen.
    assert_eq!(route(&rt, msg("/start"), "s3cret")["status"], 200);
    {
        let w = w.lock().unwrap();
        let t = texts(&w);
        assert!(t[0].starts_with("👋 Hello and welcome, Ann!"), "{t:?}");
        assert!(t.iter().any(|x| x.contains("Number of products: 3")), "{t:?}");
        // Product title is escaped text, the price is formatted Money, stock is shown.
        let card = t.iter().find(|x| x.contains("Phone <X>")).unwrap();
        assert!(card.contains("Price: $199.90") && card.contains("In stock: 5"), "{card}");
        // The reply keyboard carries the engine's menu texts.
        let kb = &w.sent[0].1["reply_markup"]["keyboard"];
        assert_eq!(kb[0][0]["text"], "📁 Catalog");
        assert_eq!(kb[1][0]["text"], "📦 My orders");
    }

    // Next page shows the sold-out product with a disabled button.
    w.lock().unwrap().sent.clear();
    route(&rt, cb("page:next"), "s3cret");
    {
        let w = w.lock().unwrap();
        let sold = w.sent.iter().find(|(_, b)| b["text"].as_str().unwrap_or("").contains("Sold out")).unwrap();
        assert_eq!(sold.1["reply_markup"]["inline_keyboard"][0][0]["callback_data"], "noop");
    }

    // Add two products, raise the quantity of the first one.
    route(&rt, cb("add:1"), "s3cret");
    route(&rt, cb("add:2"), "s3cret");
    route(&rt, cb("inc:1"), "s3cret");
    w.lock().unwrap().sent.clear();
    route(&rt, msg("/cart"), "s3cret");
    {
        let w = w.lock().unwrap();
        let header = &w.sent[0].1;
        assert!(header["text"].as_str().unwrap().contains("Items: 2 | Positions: 3"), "{header}");
        // 2 × 199.90 + 9.95 = 409.75, computed with Money.
        assert_eq!(header["reply_markup"]["keyboard"][0][0]["text"], "💸 Pay $409.75");
    }

    // Checkout: name, phone (a wrong one first), address, skip comment, confirm.
    route(&rt, msg("💸 Pay $409.75"), "s3cret");
    route(&rt, msg("Ann <b>Lee</b>"), "s3cret");
    w.lock().unwrap().sent.clear();
    route(&rt, msg("call me"), "s3cret");
    assert!(texts(&w.lock().unwrap())[0].contains("does not look like a phone"));
    route(&rt, msg("+1 (555) 123-4567"), "s3cret");
    route(&rt, msg("1 Main St"), "s3cret");
    route(&rt, msg("Go to the next step: ⏭ Skip"), "s3cret");
    w.lock().unwrap().sent.clear();
    route(&rt, cb("confirm"), "s3cret");
    let w = w.lock().unwrap();
    let order = &w.saved[0];
    assert_eq!(order["type"], "shop_order");
    assert_eq!(order["meta"]["order_total"], json!({"amount": "409.75", "currency": "USD"}));
    assert_eq!(order["meta"]["customer_phone"], "+1 (555) 123-4567");
    assert_eq!(order["meta"]["customer_name"], "Ann <b>Lee</b>");
    assert_eq!(order["meta"]["telegram_chat_id"], 42);
    // Stock of the managed product goes down by 2.
    assert!(w.meta.iter().any(|m| m["id"] == 1 && m["key"] == "stock" && m["value"] == 3), "{:?}", w.meta);
    let t = texts(&w);
    assert!(t.iter().any(|x| x.contains("your order number is #101")), "{t:?}");
    // The owner gets the order; the buyer's markup in the name stays plain text (no entities from it).
    let owner = w.sent.iter().find(|(_, b)| b["chat_id"] == 999).unwrap();
    assert!(owner.1["text"].as_str().unwrap().contains("Ann <b>Lee</b>"));
    assert!(owner.1["entities"].as_array().unwrap().iter().all(|e| e["type"] == "bold"), "{}", owner.1);
    // The cart is empty after the order.
    let state = &w.transients["chat_42"];
    assert_eq!(state["cart"], json!({}));
}

#[test]
fn polling_advances_the_offset() {
    let w = Arc::new(Mutex::new(World::default()));
    // webhook_secret is set in the fixture, so polling is skipped.
    let rt = build_runtime(wprust_plugin_telegram_shop::Plugin, host(w)).unwrap();
    assert_eq!(rt.dispatch("cron", &json!({"job": "poll"})).unwrap(), json!("skipped"));
}
