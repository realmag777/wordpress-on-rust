//! URL parameters of a form -> filters of the core query (the main archive query and MCP),
//! and the facet counts of a form for a query.

use wprust_sdk::prelude::*;
use std::str::FromStr;

/// Values of a URL parameter: "a,b" or a repeated parameter (array).
pub fn values(query: &Json, key: &str) -> Vec<String> {
    let raw: Vec<String> = match &query[key] {
        Json::String(s) => vec![s.clone()],
        Json::Array(a) => a.iter().filter_map(|v| v.as_str().map(String::from)).collect(),
        _ => vec![],
    };
    let mut out: Vec<String> = raw.iter().flat_map(|s| s.split(',')).map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty() && s.len() <= 200).collect();
    out.sort();
    out.dedup();
    out.truncate(50);
    out
}

pub fn number(query: &Json, key: &str) -> Option<f64> {
    let v = match &query[key] {
        Json::String(s) => s.clone(),
        Json::Array(a) => a.last().and_then(|v| v.as_str()).unwrap_or("").to_string(),
        Json::Number(n) => n.to_string(),
        _ => return None,
    };
    v.trim().replace(',', ".").parse::<f64>().ok().filter(|f| f.is_finite() && *f >= 0.0)
}

pub fn flag(query: &Json, key: &str) -> bool {
    values(query, key).first().map(|v| v == "1" || v == "yes" || v == "on").unwrap_or(false)
}

/// Base-currency amount of an amount shown in `currency` (rates of the core, rate+ included).
pub fn to_base(info: &Json, currency: &str, amount: f64) -> f64 {
    if currency.is_empty() || info["base"].as_str() == Some(currency) {
        return amount;
    }
    let rate = info["currencies"].as_array().and_then(|l| l.iter().find(|c| c["code"].as_str() == Some(currency))).and_then(|c| c["settings"]["rate"].as_str()).and_then(|r| r.parse::<f64>().ok()).filter(|r| *r > 0.0).unwrap_or(1.0);
    amount / rate
}

pub fn from_base(info: &Json, currency: &str, amount: f64) -> f64 {
    if currency.is_empty() || info["base"].as_str() == Some(currency) {
        return amount;
    }
    let rate = info["currencies"].as_array().and_then(|l| l.iter().find(|c| c["code"].as_str() == Some(currency))).and_then(|c| c["settings"]["rate"].as_str()).and_then(|r| r.parse::<f64>().ok()).filter(|r| *r > 0.0).unwrap_or(1.0);
    amount * rate
}

fn money(base: &str, v: f64) -> Json {
    json!({"amount": format!("{v:.2}"), "currency": base})
}

/// Adds the filters of the form items found in the URL to a query spec.
pub fn apply(host: &Host, mut spec: Json, items: &[Json], query: &Json, currency: &str) -> Json {
    let mut tax = spec["tax"].as_array().cloned().unwrap_or_default();
    let mut meta = spec["meta"].as_array().cloned().unwrap_or_default();
    let info = host.call("currency.info", &json!({})).unwrap_or(Json::Null);
    let base = info["base"].as_str().unwrap_or("EUR").to_string();
    for it in items {
        let key = it["key"].as_str().unwrap_or("");
        match it["source"].as_str().unwrap_or("") {
            "tax" => {
                let mut vals = values(query, key);
                // Chained drop-downs send every level: only the deepest choice filters.
                if it["view"] == "hierarchy" && vals.len() > 1 {
                    vals = deepest(host, key, &vals);
                }
                if !vals.is_empty() {
                    let op = match it["logic"].as_str() {
                        Some("and") => "and",
                        Some("not_in") => "not_in",
                        _ => "in",
                    };
                    tax.push(json!({"taxonomy": key, "terms": vals, "op": op, "include_children": true}));
                }
            }
            "price" => {
                if let Some(min) = number(query, "min_price") {
                    meta.push(json!({"key": "active_price", "op": "gte", "value": money(&base, (to_base(&info, currency, min) * 100.0).floor() / 100.0)}));
                }
                if let Some(max) = number(query, "max_price") {
                    meta.push(json!({"key": "active_price", "op": "lte", "value": money(&base, (to_base(&info, currency, max) * 100.0).ceil() / 100.0)}));
                }
            }
            "meta" => {
                if let Some(min) = number(query, &format!("{key}_min")) {
                    meta.push(json!({"key": key, "op": "gte", "value": min.to_string()}));
                }
                if let Some(max) = number(query, &format!("{key}_max")) {
                    meta.push(json!({"key": key, "op": "lte", "value": max.to_string()}));
                }
            }
            "author" => {
                let ids: Vec<i64> = values(query, key).iter().filter_map(|v| v.parse::<i64>().ok()).filter(|i| *i > 0).collect();
                if !ids.is_empty() {
                    spec["authors"] = json!(ids);
                }
            }
            "stock" if flag(query, key) => meta.push(json!({"key": "stock_status", "op": "ne", "value": "outofstock"})),
            "sale" if flag(query, key) => meta.push(json!({"key": "on_sale", "op": "eq", "value": true})),
            "featured" if flag(query, key) => meta.push(json!({"key": "featured", "op": "eq", "value": true})),
            "search" => {
                if let Some(q) = query[key].as_str().map(str::trim).filter(|q| !q.is_empty()) {
                    spec["search"] = json!(q.chars().take(100).collect::<String>());
                }
            }
            _ => {}
        }
    }
    spec["tax"] = json!(tax);
    spec["meta"] = json!(meta);
    spec
}

/// The selected slugs that are not an ancestor of another selected slug.
fn deepest(host: &Host, taxonomy: &str, vals: &[String]) -> Vec<String> {
    let terms = host.call("terms.list", &json!({"taxonomy": taxonomy})).ok().and_then(|v| v.as_array().cloned()).unwrap_or_default();
    let id_of = |slug: &str| terms.iter().find(|t| t["slug"].as_str().map(|s| s.eq_ignore_ascii_case(slug)).unwrap_or(false)).and_then(|t| t["id"].as_i64());
    let parent_of = |id: i64| terms.iter().find(|t| t["id"].as_i64() == Some(id)).and_then(|t| t["parent_id"].as_i64()).unwrap_or(0);
    let mut ancestors = Vec::new();
    for v in vals {
        let mut p = id_of(v).map(parent_of).unwrap_or(0);
        let mut guard = 0;
        while p > 0 && guard < 20 {
            ancestors.push(p);
            p = parent_of(p);
            guard += 1;
        }
    }
    vals.iter().filter(|v| id_of(v).map(|id| !ancestors.contains(&id)).unwrap_or(true)).cloned().collect()
}

/// Facet counts of the tax items, and (min, max) of the numeric items, for a query spec.
pub fn facets(host: &Host, spec: &Json, items: &[Json]) -> PResult<(serde_json::Map<String, Json>, serde_json::Map<String, Json>)> {
    let mut s = spec.clone();
    s["limit"] = json!(1);
    s["page"] = json!(1);
    let facet_specs: Vec<Json> = items.iter().filter(|i| i["source"] == "tax").map(|i| json!({"kind": "tax", "key": i["key"], "limit": 200})).collect();
    s["facets"] = json!(facet_specs);
    let q: QuerySpec = serde_json::from_value(s.clone()).map_err(|e| format!("facet query: {e}"))?;
    let counts = host.query(&q)?.facets;
    // Ranges: min/max over the query without the item's own bounds (two ordered queries).
    let mut ranges = serde_json::Map::new();
    for it in items.iter().filter(|i| i["source"] == "price" || i["source"] == "meta") {
        let key = if it["source"] == "price" { "active_price".to_string() } else { it["key"].as_str().unwrap_or("").to_string() };
        let mut base = spec.clone();
        if let Some(m) = base["meta"].as_array_mut() {
            m.retain(|f| f["key"].as_str() != Some(key.as_str()));
        }
        base["limit"] = json!(1);
        base["page"] = json!(1);
        if let Some(m) = base["meta"].as_array_mut() {
            m.push(json!({"key": key, "op": "exists"}));
        }
        let mut edge = |dir: &str| -> Option<f64> {
            base["order"] = json!(format!("meta.{key}_{dir}"));
            let q: QuerySpec = serde_json::from_value(base.clone()).ok()?;
            let item = host.query(&q).ok()?.items.into_iter().next()?;
            let v = &item["meta"][key.as_str()];
            v["amount"].as_str().and_then(|a| f64::from_str(a).ok()).or_else(|| v.as_str().and_then(|a| f64::from_str(a).ok())).or_else(|| v.as_f64())
        };
        if let (Some(min), Some(max)) = (edge("asc"), edge("desc")) {
            ranges.insert(it["key"].as_str().unwrap_or("").to_string(), json!({"min": min, "max": max}));
        }
    }
    Ok((counts, ranges))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_values() {
        let q = json!({"pa_color": "Red,blue", "pa_size": ["m", "l,m"], "x": 5});
        assert_eq!(values(&q, "pa_color"), vec!["blue", "red"]);
        assert_eq!(values(&q, "pa_size"), vec!["l", "m"]);
        assert!(values(&q, "x").is_empty());
        assert_eq!(number(&json!({"min_price": "10,5"}), "min_price"), Some(10.5));
        assert_eq!(number(&json!({"min_price": "-3"}), "min_price"), None);
        assert!(flag(&json!({"stock": "1"}), "stock"));
    }

    #[test]
    fn currency_bounds() {
        let info = json!({"base": "EUR", "currencies": [{"code": "UAH", "settings": {"rate": "50"}}]});
        assert_eq!(to_base(&info, "UAH", 500.0), 10.0);
        assert_eq!(from_base(&info, "UAH", 10.0), 500.0);
        assert_eq!(to_base(&info, "EUR", 7.0), 7.0);
    }
}
