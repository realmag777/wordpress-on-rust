//! Fields of products, operations on them (set, ± amount or percent, text, terms), selection by a
//! filter, apply with history, rollback.

use wprust_sdk::prelude::*;
use std::str::FromStr;

pub struct Field {
    pub key: &'static str,
    pub label: &'static str,
    /// text, money, int, decimal, bool, enum, tax
    pub kind: &'static str,
    pub options: &'static [&'static str],
}

pub const FIELDS: &[Field] = &[
    Field { key: "title", label: "Title", kind: "text", options: &[] },
    Field { key: "sku", label: "SKU", kind: "text", options: &[] },
    Field { key: "price", label: "Regular price", kind: "money", options: &[] },
    Field { key: "sale_price", label: "Sale price", kind: "money", options: &[] },
    Field { key: "stock_status", label: "Stock status", kind: "enum", options: &["instock", "outofstock", "onbackorder"] },
    Field { key: "stock", label: "Stock quantity", kind: "int", options: &[] },
    Field { key: "manage_stock", label: "Manage stock", kind: "bool", options: &[] },
    Field { key: "featured", label: "Featured", kind: "bool", options: &[] },
    Field { key: "catalog_visibility", label: "Catalog visibility", kind: "enum", options: &["visible", "catalog", "search", "hidden"] },
    Field { key: "weight", label: "Weight", kind: "decimal", options: &[] },
    Field { key: "menu_order", label: "Menu order", kind: "int", options: &[] },
    Field { key: "status", label: "Status", kind: "enum", options: &["publish", "draft", "pending", "private"] },
    Field { key: "product_cat", label: "Categories", kind: "tax", options: &[] },
    Field { key: "product_tag", label: "Tags", kind: "tax", options: &[] },
    Field { key: "product_brand", label: "Brands", kind: "tax", options: &[] },
];

pub fn field(key: &str) -> Option<&'static Field> {
    FIELDS.iter().find(|f| f.key == key)
}

pub fn actions(kind: &str) -> &'static [&'static str] {
    match kind {
        "text" => &["set", "append", "prepend", "replace", "clear"],
        "money" => &["set", "increase", "decrease", "increase_percent", "decrease_percent", "sale_from_regular_percent", "clear"],
        "int" | "decimal" => &["set", "increase", "decrease", "clear"],
        "bool" | "enum" => &["set"],
        "tax" => &["add", "remove", "set"],
        _ => &[],
    }
}

/// Current value of a field in a product view (as stored: money objects, slugs for terms).
pub fn current(item: &Json, key: &str) -> Json {
    match key {
        "title" => item["title_raw"].clone(),
        "status" => item["status"].clone(),
        "menu_order" => item["menu_order"].clone(),
        k if field(k).map(|f| f.kind == "tax").unwrap_or(false) => json!(item["terms"][k].as_array().cloned().unwrap_or_default().iter().filter_map(|t| t["slug"].as_str().map(String::from)).collect::<Vec<_>>()),
        k => item["meta"][k].clone(),
    }
}

fn dec(v: &Json) -> Option<Decimal> {
    match v {
        Json::String(s) => Decimal::from_str(s.trim().replace(',', ".").as_str()).ok(),
        Json::Number(n) => Decimal::from_str(&n.to_string()).ok(),
        _ => None,
    }
}

fn money_amount(v: &Json) -> Option<Decimal> {
    v["amount"].as_str().and_then(|a| Decimal::from_str(a).ok())
}

fn placeholders(s: &str, item: &Json) -> String {
    s.replace("{title}", item["title_raw"].as_str().unwrap_or("")).replace("{id}", &item["id"].to_string()).replace("{sku}", item["meta"]["sku"].as_str().unwrap_or(""))
}

/// New value of a field, or Ok(None) when the product does not change. Err = skipped with a reason.
pub fn compute(f: &Field, item: &Json, op: &Json, base: &str) -> Result<Option<Json>, String> {
    let action = op["action"].as_str().unwrap_or("");
    if !actions(f.kind).contains(&action) {
        return Err(format!("'{action}' does not apply to {}", f.label));
    }
    let cur = current(item, f.key);
    let value = &op["value"];
    let new = match f.kind {
        "text" => {
            let c = cur.as_str().unwrap_or("").to_string();
            let v = placeholders(value.as_str().unwrap_or(""), item);
            json!(match action {
                "set" => v,
                "append" => format!("{c}{v}"),
                "prepend" => format!("{v}{c}"),
                "replace" => {
                    let search = op["search"].as_str().unwrap_or("");
                    if search.is_empty() {
                        return Err("replace needs the text to search".into());
                    }
                    c.replace(search, &v)
                }
                _ => String::new(),
            })
        }
        "money" => {
            let amount = |d: Decimal| json!({"amount": d.max(Decimal::ZERO).round_dp(2).to_string(), "currency": base});
            let hundred = Decimal::from(100);
            match action {
                "clear" => Json::Null,
                "set" => amount(dec(value).ok_or("a number is needed")?),
                "sale_from_regular_percent" => {
                    let reg = money_amount(&item["meta"]["price"]).ok_or("no regular price")?;
                    let p = dec(value).ok_or("a percent is needed")?;
                    amount(reg - reg * p / hundred)
                }
                _ => {
                    let c = money_amount(&cur).ok_or("no current value")?;
                    let v = dec(value).ok_or("a number is needed")?;
                    amount(match action {
                        "increase" => c + v,
                        "decrease" => c - v,
                        "increase_percent" => c + c * v / hundred,
                        _ => c - c * v / hundred,
                    })
                }
            }
        }
        "int" | "decimal" => {
            if action == "clear" {
                Json::Null
            } else {
                let v = dec(value).ok_or("a number is needed")?;
                let c = dec(&cur).unwrap_or(Decimal::ZERO);
                let r = match action {
                    "increase" => c + v,
                    "decrease" => c - v,
                    _ => v,
                };
                if f.kind == "int" {
                    json!(r.round().to_string().parse::<i64>().unwrap_or(0))
                } else {
                    json!(r.normalize().to_string())
                }
            }
        }
        "bool" => json!(matches!(value, Json::Bool(true)) || value.as_str().map(|s| s == "1" || s == "true" || s == "yes").unwrap_or(false)),
        "enum" => {
            let v = value.as_str().unwrap_or("");
            if !f.options.contains(&v) {
                return Err(format!("{} must be one of {}", f.label, f.options.join(", ")));
            }
            json!(v)
        }
        "tax" => {
            let mut have: Vec<String> = cur.as_array().cloned().unwrap_or_default().iter().filter_map(|v| v.as_str().map(String::from)).collect();
            let vals: Vec<String> = match value {
                Json::Array(a) => a.iter().filter_map(|v| v.as_str().map(|s| s.trim().to_string())).collect(),
                Json::String(s) => s.split(',').map(|x| x.trim().to_string()).collect(),
                _ => vec![],
            }
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect();
            match action {
                "add" => {
                    for v in vals {
                        if !have.iter().any(|h| h.eq_ignore_ascii_case(&v)) {
                            have.push(v);
                        }
                    }
                }
                "remove" => have.retain(|h| !vals.iter().any(|v| v.eq_ignore_ascii_case(h))),
                _ => have = vals,
            }
            json!(have)
        }
        _ => return Err("unknown field".into()),
    };
    Ok(if new == cur || (new.is_null() && cur.is_null()) { None } else { Some(new) })
}

/// Writes one field of a product through the core (content pipeline, cache, hooks).
pub fn write(host: &Host, id: i64, key: &str, value: &Json) -> PResult<()> {
    // A product or one of its variations (prices of variable products live on the variations).
    let ty = host.post_get(id)?.and_then(|p| p["type"].as_str().map(String::from)).unwrap_or_else(|| "product".into());
    let mut post = json!({"id": id, "type": ty});
    match key {
        "title" => post["title"] = value.clone(),
        "status" => post["status"] = value.clone(),
        "menu_order" => post["menu_order"] = value.clone(),
        k if field(k).map(|f| f.kind == "tax").unwrap_or(false) => post["terms"] = json!({k: value}),
        k => post["meta"] = json!({k: value}),
    }
    host.post_save(&post).map(|_| ())
}

/// Product ids of a filter (frozen before the operation), at most 5000.
pub fn select(host: &Host, filter: &Json) -> PResult<Vec<Json>> {
    let mut spec = json!({"type": "product", "status": filter["status"].as_str().filter(|s| *s != "any").map(|s| json!(s)).unwrap_or(json!("any")), "order": "id_asc", "limit": 500, "tax": [], "meta": []});
    if let Some(s) = filter["search"].as_str().filter(|s| !s.is_empty()) {
        spec["search"] = json!(s);
    }
    if let Some(ids) = filter["ids"].as_array().filter(|a| !a.is_empty()) {
        spec["ids"] = json!(ids);
    }
    let mut tax = Vec::new();
    for (k, t) in [("category", "product_cat"), ("brand", "product_brand")] {
        if let Some(v) = filter[k].as_str().filter(|v| !v.is_empty()) {
            tax.push(json!({"taxonomy": t, "terms": v.split(',').map(str::trim).collect::<Vec<_>>()}));
        }
    }
    spec["tax"] = json!(tax);
    let base = host.site()?["base_currency"].as_str().unwrap_or("EUR").to_string();
    let mut meta = Vec::new();
    if let Some(v) = filter["min_price"].as_f64() {
        meta.push(json!({"key": "active_price", "op": "gte", "value": {"amount": format!("{v:.2}"), "currency": base}}));
    }
    if let Some(v) = filter["max_price"].as_f64() {
        meta.push(json!({"key": "active_price", "op": "lte", "value": {"amount": format!("{v:.2}"), "currency": base}}));
    }
    if filter["on_sale"].as_bool() == Some(true) {
        meta.push(json!({"key": "on_sale", "op": "eq", "value": true}));
    }
    if let Some(s) = filter["stock_status"].as_str() {
        meta.push(json!({"key": "stock_status", "op": "eq", "value": s}));
    }
    spec["meta"] = json!(meta);
    let mut out = Vec::new();
    for page in 1..=10 {
        spec["page"] = json!(page);
        let q: QuerySpec = serde_json::from_value(spec.clone()).map_err(|e| format!("bad filter: {e}"))?;
        let r = host.query(&q)?;
        let n = r.items.len();
        out.extend(r.items);
        if n < 500 || page >= r.pages as usize {
            break;
        }
    }
    Ok(out)
}

/// Variations of a variable product (any status but trash).
fn variations_of(host: &Host, parent: i64) -> PResult<Vec<Json>> {
    let q: QuerySpec = serde_json::from_value(json!({"type": "product_variation", "status": "any", "parent": parent, "order": "menu_order_asc", "limit": 100})).map_err(|e| e.to_string())?;
    Ok(host.query(&q)?.items)
}

pub struct Plan {
    pub count: usize,
    pub changes: Vec<(i64, String, Json, Json)>,
    pub skipped: Vec<(i64, String, String)>,
}

pub fn plan(host: &Host, filter: &Json, op: &Json) -> PResult<Plan> {
    let key = op["field"].as_str().unwrap_or("");
    let f = field(key).ok_or_else(|| format!("unknown field '{key}' (see bulk.fields)"))?;
    let base = host.site()?["base_currency"].as_str().unwrap_or("EUR").to_string();
    let items = select(host, filter)?;
    let mut p = Plan { count: 0, changes: vec![], skipped: vec![] };
    let price_field = matches!(key, "price" | "sale_price");
    for it in &items {
        let id = it["id"].as_i64().unwrap_or(0);
        let title = it["title_raw"].as_str().unwrap_or("").to_string();
        let ptype = it["meta"]["product_type"].as_str().unwrap_or("simple");
        // Like WOOBE: a variable product has no price of its own, the operation goes to its variations.
        let targets: Vec<(Json, String)> = if price_field && ptype == "variable" {
            variations_of(host, id)?.into_iter().map(|v| {
                let t = format!("{title} — {}", v["title_raw"].as_str().unwrap_or(""));
                (v, t)
            }).collect()
        } else if price_field && ptype == "grouped" {
            p.count += 1;
            p.skipped.push((id, title, "a grouped product has no price: change its products".into()));
            continue;
        } else {
            vec![(it.clone(), title)]
        };
        for (row, title) in targets {
            p.count += 1;
            let rid = row["id"].as_i64().unwrap_or(0);
            match compute(f, &row, op, &base) {
                Ok(Some(new)) => p.changes.push((rid, title, current(&row, key), new)),
                Ok(None) => {}
                Err(why) => p.skipped.push((rid, title, why)),
            }
        }
    }
    Ok(p)
}

/// Applies a plan as one batch; returns (batch id, changed).
pub fn apply(host: &Host, label: &str, key: &str, plan: &Plan, user_id: i64, channel: &str) -> PResult<(i64, usize)> {
    let now = host.call("site.now", &json!({}))?.as_str().unwrap_or("").to_string();
    let batch = host.table_insert("batches", &json!({"label": label.chars().take(200).collect::<String>(), "changes": plan.changes.len(), "user_id": user_id, "channel": channel, "rolled_back": false, "created": now}))?;
    let mut n = 0;
    for (id, _, old, new) in &plan.changes {
        // History first: a failed write leaves a row that rollback simply re-applies.
        host.table_insert("changes", &json!({"batch_id": batch, "post_id": id, "field": key, "old_value": old.to_string(), "new_value": new.to_string(), "created": now}))?;
        write(host, *id, key, new)?;
        n += 1;
    }
    Ok((batch, n))
}

pub fn rollback(host: &Host, batch: i64) -> PResult<usize> {
    let rows = host.table_select("changes", &json!({"batch_id": batch}), Some("id DESC"), Some(5000))?;
    if rows.is_empty() {
        return Err(format!("batch {batch} has no changes"));
    }
    let mut n = 0;
    for r in &rows {
        let old: Json = r["old_value"].as_str().and_then(|s| serde_json::from_str(s).ok()).unwrap_or_else(|| r["old_value"].clone());
        write(host, r["post_id"].as_i64().unwrap_or(0), r["field"].as_str().unwrap_or(""), &old)?;
        n += 1;
    }
    host.table_update("batches", &json!({"rolled_back": true}), &json!({"id": batch}))?;
    Ok(n)
}

pub fn display(v: &Json) -> String {
    match v {
        Json::Null => "—".into(),
        Json::String(s) => s.clone(),
        Json::Array(a) => a.iter().map(|x| x.as_str().map(String::from).unwrap_or_else(|| x.to_string())).collect::<Vec<_>>().join(", "),
        Json::Object(o) if o.contains_key("amount") => format!("{} {}", o["amount"].as_str().unwrap_or(""), o.get("currency").and_then(|c| c.as_str()).unwrap_or("")),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item() -> Json {
        json!({"id": 7, "title_raw": "Shirt", "status": "publish", "meta": {"price": {"amount": "20.00", "currency": "EUR"}, "sku": "S-7", "stock": 3}, "terms": {"product_cat": [{"slug": "men"}]}})
    }

    #[test]
    fn money_ops() {
        let f = field("price").unwrap();
        assert_eq!(compute(f, &item(), &json!({"action": "increase_percent", "value": "10"}), "EUR").unwrap().unwrap()["amount"], "22.00");
        assert_eq!(compute(f, &item(), &json!({"action": "decrease", "value": 25}), "EUR").unwrap().unwrap()["amount"], "0");
        let s = field("sale_price").unwrap();
        assert_eq!(compute(s, &item(), &json!({"action": "sale_from_regular_percent", "value": "15"}), "EUR").unwrap().unwrap()["amount"], "17.00");
        assert!(compute(f, &item(), &json!({"action": "set", "value": "20.00"}), "EUR").unwrap().is_none());
    }

    #[test]
    fn text_tax_int() {
        assert_eq!(compute(field("title").unwrap(), &item(), &json!({"action": "append", "value": " ({sku})"}), "EUR").unwrap().unwrap(), "Shirt (S-7)");
        assert_eq!(compute(field("product_cat").unwrap(), &item(), &json!({"action": "add", "value": "sale,men"}), "EUR").unwrap().unwrap(), json!(["men", "sale"]));
        assert_eq!(compute(field("stock").unwrap(), &item(), &json!({"action": "increase", "value": "2"}), "EUR").unwrap().unwrap(), json!(5));
        assert!(compute(field("stock_status").unwrap(), &item(), &json!({"action": "set", "value": "bad"}), "EUR").is_err());
        assert!(compute(field("title").unwrap(), &item(), &json!({"action": "increase", "value": "1"}), "EUR").is_err());
    }
}
