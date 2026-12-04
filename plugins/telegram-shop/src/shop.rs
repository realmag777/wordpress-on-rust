//! Shop data on top of site content: products, categories, the per-chat state
//! (cart, screen context, checkout) and orders.

use wprust_sdk::prelude::*;
use wprust_sdk::types::query::QuerySpec;
use wprust_sdk::types::CurrencyFormat;
use std::collections::BTreeMap;

/// A product as the bot and the public catalog tools see it.
#[derive(Debug, Clone, Default)]
pub struct Product {
    pub id: i64,
    pub title: String,
    pub url: String,
    pub sku: String,
    pub price: Option<Money>,
    pub sale: Option<Money>,
    pub manage_stock: bool,
    pub stock: i64,
    pub excerpt: String,
    pub description: String,
    pub image: String,
    pub categories: Vec<String>,
}

pub fn money(v: &Json) -> Option<Money> {
    if v.is_null() {
        return None;
    }
    serde_json::from_value::<Money>(v.clone()).ok().filter(|m| !m.is_zero() && !m.is_negative())
}

thread_local! {
    /// Currency formats of the site (core currency settings), loaded once per update.
    static FORMATS: std::cell::RefCell<std::collections::HashMap<String, CurrencyFormat>> = std::cell::RefCell::new(Default::default());
}

/// Loads the formats the owner set in the core currency settings.
pub fn load_formats(host: &Host) {
    let info = host.call("currency.info", &json!({})).unwrap_or(Json::Null);
    let mut map = std::collections::HashMap::new();
    for c in info["currencies"].as_array().cloned().unwrap_or_default() {
        if let (Some(code), Ok(f)) = (c["code"].as_str(), serde_json::from_value::<CurrencyFormat>(c["settings"].clone())) {
            map.insert(code.to_string(), f);
        }
    }
    FORMATS.with(|f| *f.borrow_mut() = map);
}

/// Money as text: the site's format for the currency, else the defaults of the core types.
pub fn fmt(m: &Money) -> String {
    let f = FORMATS.with(|f| f.borrow().get(m.currency().as_str()).cloned()).unwrap_or_else(|| CurrencyFormat::default_for(m.currency()));
    m.format(&f)
}

/// Tags out, entities kept as they are (texts go through the HTML subset later), whitespace squeezed.
pub fn plain(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Product {
    pub fn from_item(it: &Json) -> Product {
        let m = &it["meta"];
        let mut categories: Vec<String> = it["terms"]["product_cat"].as_array().map(|a| a.iter().filter_map(|t| t["name"].as_str().map(String::from)).collect()).unwrap_or_default();
        categories.truncate(20);
        Product {
            id: it["id"].as_i64().unwrap_or(0),
            title: it["title_raw"].as_str().unwrap_or("").to_string(),
            url: it["url"].as_str().unwrap_or("").to_string(),
            sku: m["sku"].as_str().unwrap_or("").to_string(),
            price: money(&m["price"]),
            sale: money(&m["sale_price"]),
            manage_stock: m["manage_stock"].as_bool().unwrap_or(false),
            stock: m["stock"].as_i64().unwrap_or(0),
            excerpt: plain(it["excerpt_raw"].as_str().unwrap_or("")),
            description: plain(it["content_raw"].as_str().unwrap_or("")),
            image: it["thumbnail"]["sizes"]["medium"]["url"].as_str().or(it["thumbnail"]["url"].as_str()).unwrap_or("").to_string(),
            categories,
        }
    }

    /// The price a buyer pays for one item: the sale price when it is lower than the regular one.
    pub fn unit(&self) -> Option<Money> {
        match (&self.price, &self.sale) {
            (Some(p), Some(s)) if s.checked_cmp(p).map(|o| o.is_lt()).unwrap_or(false) => Some(s.clone()),
            (Some(p), _) => Some(p.clone()),
            (None, Some(s)) => Some(s.clone()),
            _ => None,
        }
    }

    pub fn in_stock(&self) -> bool {
        !self.manage_stock || self.stock > 0
    }

    /// The shape of a product in the public catalog tools (declared fields only).
    pub fn public_json(&self, with_description: bool) -> Json {
        let cur = self.price.as_ref().or(self.sale.as_ref()).map(|m| m.currency().as_str().to_string()).unwrap_or_default();
        let mut v = json!({
            "id": self.id, "title": self.title, "url": self.url, "sku": self.sku,
            "price": self.price.as_ref().map(|m| m.amount().normalize().to_string()).unwrap_or_default(),
            "sale_price": self.sale.as_ref().map(|m| m.amount().normalize().to_string()).unwrap_or_default(),
            "currency": cur, "in_stock": self.in_stock(), "excerpt": self.excerpt.chars().take(300).collect::<String>(),
            "image": self.image, "categories": self.categories,
        });
        if with_description {
            v["description"] = json!(self.description.chars().take(4000).collect::<String>());
        }
        v
    }
}

fn spec(v: Json) -> PResult<QuerySpec> {
    serde_json::from_value(v).map_err(|e| e.to_string())
}

/// Published products; `term` limits to one category (with its children).
pub fn products(host: &Host, term: Option<i64>, search: Option<&str>, page: u32, per_page: u32) -> PResult<(Vec<Product>, u64, u32)> {
    let mut q = json!({"type": "product", "status": "publish", "order": "menu_order_asc", "limit": per_page, "page": page.max(1)});
    if let Some(t) = term {
        q["tax"] = json!([{"taxonomy": "product_cat", "terms": [t]}]);
    }
    if let Some(s) = search {
        q["search"] = json!(s);
    }
    let r = host.query(&spec(q)?)?;
    Ok((r.items.iter().map(Product::from_item).collect(), r.total, r.pages))
}

pub fn product(host: &Host, id: i64) -> PResult<Option<Product>> {
    let r = host.query(&spec(json!({"type": "product", "status": "publish", "ids": [id], "limit": 1}))?)?;
    Ok(r.items.first().map(Product::from_item))
}

/// Child categories of `parent` (0 = top level), including empty ones, as (id, name).
pub fn categories(host: &Host, parent: i64) -> PResult<Vec<(i64, String)>> {
    let v = host.call("terms.list", &json!({"taxonomy": "product_cat", "parent": parent, "hide_empty": false}))?;
    Ok(v.as_array().map(|a| a.iter().map(|t| (t["id"].as_i64().unwrap_or(0), t["name"].as_str().unwrap_or("").to_string())).collect()).unwrap_or_default())
}

pub fn category_parent(host: &Host, id: i64) -> i64 {
    host.call("terms.list", &json!({"taxonomy": "product_cat", "hide_empty": false}))
        .ok()
        .and_then(|v| v.as_array().and_then(|a| a.iter().find(|t| t["id"].as_i64() == Some(id)).map(|t| t["parent_id"].as_i64().unwrap_or(0))))
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Per-chat state (the engine kept it in Redis with a one-year TTL). Durable
// data, so it lives in the plugin table `chats`; the system cleaner removes
// chats idle for 365 days (retention in plugin.json, law 10).
// ---------------------------------------------------------------------------

/// UTC now as "YYYY-MM-DD HH:MM:SS" (civil date from days since 1970, H. Hinnant's algorithm).
pub fn now_utc() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let (days, rem) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}", rem / 3600, rem % 3600 / 60, rem % 60)
}

#[derive(Debug, Clone, Default)]
pub struct Chat {
    pub id: i64,
    pub lang: String,
    pub name: String,
    /// product id -> quantity
    pub cart: BTreeMap<i64, i64>,
    pub screen: String,
    pub term: i64,
    pub page: u32,
    /// Checkout: current step and the collected values.
    pub step: String,
    pub data: BTreeMap<String, String>,
}

impl Chat {
    pub fn load(host: &Host, id: i64, default_lang: &str) -> Chat {
        let row = host.table_select("chats", &json!({"chat_id": id}), None, Some(1)).ok().and_then(|r| r.into_iter().next());
        let v = row.map(|r| match &r["state"] {
            Json::String(s) => serde_json::from_str(s).unwrap_or(Json::Null),
            other => other.clone(),
        }).unwrap_or(Json::Null);
        Chat {
            id,
            lang: v["lang"].as_str().unwrap_or(default_lang).to_string(),
            name: v["name"].as_str().unwrap_or("").to_string(),
            cart: v["cart"].as_object().map(|m| m.iter().filter_map(|(k, q)| Some((k.parse().ok()?, q.as_i64()?))).collect()).unwrap_or_default(),
            screen: v["screen"].as_str().unwrap_or("").to_string(),
            term: v["term"].as_i64().unwrap_or(0),
            page: v["page"].as_u64().unwrap_or(1) as u32,
            step: v["step"].as_str().unwrap_or("").to_string(),
            data: v["data"].as_object().map(|m| m.iter().map(|(k, s)| (k.clone(), s.as_str().unwrap_or("").to_string())).collect()).unwrap_or_default(),
        }
    }

    pub fn save(&self, host: &Host) -> PResult<()> {
        let v = json!({
            "lang": self.lang, "name": self.name, "screen": self.screen, "term": self.term, "page": self.page, "step": self.step,
            "cart": self.cart.iter().map(|(k, q)| (k.to_string(), json!(q))).collect::<serde_json::Map<_, _>>(),
            "data": self.data,
        });
        let now = now_utc();
        let exists = !host.table_select("chats", &json!({"chat_id": self.id}), None, Some(1))?.is_empty();
        if exists {
            host.table_update("chats", &json!({"state": v, "updated_at": now}), &json!({"chat_id": self.id}))?;
        } else {
            host.table_insert("chats", &json!({"chat_id": self.id, "state": v, "updated_at": now}))?;
        }
        Ok(())
    }

    pub fn cart_lines(&self) -> usize {
        self.cart.len()
    }
    pub fn cart_qty(&self) -> i64 {
        self.cart.values().sum()
    }
}

/// Cart lines with current products; lines whose product is gone are dropped (ENGINE-SPEC 4.11.2).
pub fn cart_products(host: &Host, chat: &mut Chat) -> PResult<Vec<(Product, i64)>> {
    let mut out = Vec::new();
    let ids: Vec<i64> = chat.cart.keys().copied().collect();
    for id in ids {
        match product(host, id)? {
            Some(p) if p.unit().is_some() => {
                let q = chat.cart[&id];
                out.push((p, q));
            }
            _ => {
                chat.cart.remove(&id);
            }
        }
    }
    Ok(out)
}

pub fn cart_total(lines: &[(Product, i64)]) -> PResult<Option<Money>> {
    let mut total: Option<Money> = None;
    for (p, q) in lines {
        let Some(u) = p.unit() else { continue };
        let line = u.times(*q).map_err(|e| e.to_string())?;
        total = Some(match total {
            None => line,
            Some(t) => t.checked_add(&line).map_err(|e| e.to_string())?,
        });
    }
    Ok(total)
}

// ---------------------------------------------------------------------------
// Orders
// ---------------------------------------------------------------------------

pub const STATUSES: &[&str] = &["pending", "processing", "completed", "cancelled"];

pub fn status_icon(s: &str) -> &'static str {
    match s {
        "processing" => "⚙️",
        "completed" => "✅",
        "cancelled" => "❌",
        _ => "⏳",
    }
}

/// Creates a pending order from the cart and lowers the stock of managed products.
pub fn create_order(host: &Host, chat: &Chat, lines: &[(Product, i64)]) -> PResult<(i64, Money)> {
    let total = cart_total(lines)?.ok_or("the cart has no priced products")?;
    let items: Vec<Json> = lines
        .iter()
        .map(|(p, q)| json!({"product_id": p.id, "title": p.title, "qty": q, "price": p.unit().map(|m| m.amount().normalize().to_string()).unwrap_or_default()}))
        .collect();
    let d = |k: &str| chat.data.get(k).cloned().unwrap_or_default();
    let id = host.post_save(&json!({
        "type": "shop_order",
        "status": "publish",
        "title": format!("Telegram: {}", d("name")),
        "meta": {
            "order_status": "pending",
            "order_total": serde_json::to_value(&total).map_err(|e| e.to_string())?,
            "order_items": items,
            "customer_name": d("name"),
            "customer_phone": d("phone"),
            "shipping_address": d("address"),
            "customer_comments": d("comments"),
            "telegram_chat_id": chat.id,
        }
    }))?;
    for (p, q) in lines {
        if p.manage_stock {
            host.meta_set("post", p.id, "stock", &json!((p.stock - q).max(0)))?;
        }
    }
    Ok((id, total))
}

/// The orders of one chat (newest first), or of the whole shop when `chat` is None.
pub fn orders(host: &Host, chat: Option<i64>, status: Option<&str>, limit: u32, id: Option<i64>) -> PResult<Vec<Json>> {
    let mut q = json!({"type": "shop_order", "status": "any", "order": "date_desc", "limit": limit});
    let mut meta = Vec::new();
    if let Some(c) = chat {
        meta.push(json!({"key": "telegram_chat_id", "op": "eq", "value": c}));
    }
    if let Some(s) = status {
        meta.push(json!({"key": "order_status", "op": "eq", "value": s}));
    }
    q["meta"] = json!(meta);
    if let Some(i) = id {
        q["ids"] = json!([i]);
    }
    let r = host.query(&spec(q)?)?;
    Ok(r.items.iter().map(order_json).collect())
}

pub fn order_json(it: &Json) -> Json {
    let m = &it["meta"];
    let total = money(&m["order_total"]);
    json!({
        "id": it["id"], "date": it["date"], "status": m["order_status"].as_str().unwrap_or("pending"),
        "total": total.as_ref().map(|t| t.amount().normalize().to_string()).unwrap_or_default(),
        "total_display": total.as_ref().map(fmt).unwrap_or_default(),
        "currency": total.as_ref().map(|t| t.currency().as_str().to_string()).unwrap_or_default(),
        "customer_name": m["customer_name"].as_str().unwrap_or(""), "customer_phone": m["customer_phone"].as_str().unwrap_or(""),
        "shipping_address": m["shipping_address"].as_str().unwrap_or(""), "customer_comments": m["customer_comments"].as_str().unwrap_or(""),
        "items": m["order_items"].as_array().cloned().unwrap_or_default().into_iter().take(100).collect::<Vec<_>>(),
        "chat_id": m["telegram_chat_id"],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_price_prefers_lower_sale() {
        let p = Product { price: Money::parse("100", "USD").ok(), sale: Money::parse("80", "USD").ok(), ..Default::default() };
        assert_eq!(fmt(&p.unit().unwrap()), "$80.00");
        let p = Product { price: Money::parse("100", "USD").ok(), sale: Money::parse("120", "USD").ok(), ..Default::default() };
        assert_eq!(fmt(&p.unit().unwrap()), "$100.00");
    }

    #[test]
    fn totals_use_money_not_floats() {
        let a = Product { price: Money::parse("0.10", "USD").ok(), ..Default::default() };
        let b = Product { price: Money::parse("0.20", "USD").ok(), ..Default::default() };
        let t = cart_total(&[(a, 3), (b, 1)]).unwrap().unwrap();
        assert_eq!(t.amount().normalize().to_string(), "0.5");
    }

    #[test]
    fn utc_clock_format() {
        let n = now_utc();
        assert_eq!(n.len(), 19);
        assert!(n.starts_with("20"), "{n}");
    }

    #[test]
    fn plain_text() {
        assert_eq!(plain("<p>Hello <strong>world</strong></p>\n<p>x</p>"), "Hello world x");
    }
}
