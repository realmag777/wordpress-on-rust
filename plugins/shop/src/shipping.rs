//! Shipping (stage 8): zones (ordered, regions = countries, states, continents, postcodes with wildcards and
//! ranges) with method instances — flat rate (cost formulas evaluated by a small parser, never eval),
//! free shipping (minimum amount and/or coupon), local pickup — plus product shipping classes. The rates of
//! a package are computed for every view; the chosen rate id lives in the session.

use crate::cart::Line;
use crate::catalog::{self, esc};
use wprust_sdk::prelude::*;
use serde_json::Map;

pub const METHODS: &[(&str, &str)] = &[("flat_rate", "Flat rate"), ("free_shipping", "Free shipping"), ("local_pickup", "Local pickup")];

// ---------------------------------------------------------------------------
// Cost formulas: numbers, + - * / ( ), [qty], [cost], [fee percent="10" min_fee="2" max_fee="20"]
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(Decimal),
    Qty,
    Cost,
    Fee { percent: Decimal, min: Option<Decimal>, max: Option<Decimal> },
    Op(char),
    Open,
    Close,
}

fn dec(s: &str) -> Result<Decimal, String> {
    s.trim().replace(',', ".").parse::<Decimal>().map_err(|_| format!("'{s}' is not a number"))
}

fn tokens(src: &str) -> Result<Vec<Tok>, String> {
    let chars: Vec<char> = src.chars().collect();
    let mut i = 0;
    let mut out = Vec::new();
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
        } else if c.is_ascii_digit() || c == '.' || c == ',' {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.' || chars[i] == ',') {
                i += 1;
            }
            out.push(Tok::Num(dec(&chars[start..i].iter().collect::<String>())?));
        } else if "+-*/".contains(c) {
            out.push(Tok::Op(c));
            i += 1;
        } else if c == '(' {
            out.push(Tok::Open);
            i += 1;
        } else if c == ')' {
            out.push(Tok::Close);
            i += 1;
        } else if c == '[' {
            let end = chars[i..].iter().position(|x| *x == ']').map(|p| i + p).ok_or("unclosed [ in the cost")?;
            let inner: String = chars[i + 1..end].iter().collect();
            let inner = inner.trim();
            if inner == "qty" {
                out.push(Tok::Qty);
            } else if inner == "cost" {
                out.push(Tok::Cost);
            } else if let Some(args) = inner.strip_prefix("fee") {
                let mut percent = None;
                let (mut min, mut max) = (None, None);
                let re_parts: Vec<&str> = args.split_whitespace().collect();
                for p in re_parts {
                    let (k, v) = p.split_once('=').ok_or_else(|| format!("bad fee argument '{p}'"))?;
                    let v = v.trim_matches(|q| q == '"' || q == '\'');
                    match k {
                        "percent" => percent = Some(dec(v)?),
                        "min_fee" => min = Some(dec(v)?),
                        "max_fee" => max = Some(dec(v)?),
                        other => return Err(format!("unknown fee argument '{other}'")),
                    }
                }
                out.push(Tok::Fee { percent: percent.ok_or("fee needs percent=\"…\"")?, min, max });
            } else {
                return Err(format!("unknown placeholder [{inner}]"));
            }
            i = end + 1;
        } else {
            return Err(format!("unexpected '{c}' in the cost"));
        }
    }
    Ok(out)
}

struct Parser<'a> {
    t: &'a [Tok],
    i: usize,
    qty: Decimal,
    cost: Decimal,
}

impl Parser<'_> {
    fn expr(&mut self) -> Result<Decimal, String> {
        let mut v = self.term()?;
        while let Some(Tok::Op(o @ ('+' | '-'))) = self.t.get(self.i).cloned() {
            self.i += 1;
            let r = self.term()?;
            v = if o == '+' { v + r } else { v - r };
        }
        Ok(v)
    }
    fn term(&mut self) -> Result<Decimal, String> {
        let mut v = self.factor()?;
        while let Some(Tok::Op(o @ ('*' | '/'))) = self.t.get(self.i).cloned() {
            self.i += 1;
            let r = self.factor()?;
            v = if o == '*' {
                v * r
            } else {
                if r.is_zero() {
                    return Err("division by zero in the cost".into());
                }
                v / r
            };
        }
        Ok(v)
    }
    fn factor(&mut self) -> Result<Decimal, String> {
        let t = self.t.get(self.i).cloned().ok_or("the cost ends too early")?;
        self.i += 1;
        Ok(match t {
            Tok::Num(n) => n,
            Tok::Qty => self.qty,
            Tok::Cost => self.cost,
            Tok::Fee { percent, min, max } => {
                let mut f = self.cost * percent / Decimal::from(100);
                if let Some(m) = min {
                    f = f.max(m);
                }
                if let Some(m) = max {
                    f = f.min(m);
                }
                f
            }
            Tok::Op('-') => -self.factor()?,
            Tok::Open => {
                let v = self.expr()?;
                if self.t.get(self.i) != Some(&Tok::Close) {
                    return Err("missing ) in the cost".into());
                }
                self.i += 1;
                v
            }
            other => return Err(format!("unexpected {other:?} in the cost")),
        })
    }
}

/// Evaluates a cost formula (WooCommerce flat rate syntax). Empty = 0.
pub fn eval(src: &str, qty: i64, cost: Decimal) -> Result<Decimal, String> {
    if src.trim().is_empty() {
        return Ok(Decimal::ZERO);
    }
    let t = tokens(src)?;
    let mut p = Parser { t: &t, i: 0, qty: Decimal::from(qty), cost };
    let v = p.expr()?;
    if p.i != t.len() {
        return Err("unexpected text at the end of the cost".into());
    }
    Ok(v.max(Decimal::ZERO))
}

/// Checks a formula when settings are saved (unknown tokens are refused).
pub fn check(src: &str) -> Result<(), String> {
    eval(src, 1, Decimal::ONE).map(|_| ())
}

// ---------------------------------------------------------------------------
// Zones
// ---------------------------------------------------------------------------

/// Continent of a country code (the countries the checkout offers).
pub fn continent(country: &str) -> &'static str {
    match country {
        "CA" | "US" => "NA",
        "GE" | "CY" => "AS",
        _ => "EU",
    }
}

/// WooCommerce postcode rules: "650*" wildcard, "65000...65999" numeric range, else exact (case, spaces ignored).
pub fn postcode_matches(rule: &str, postcode: &str) -> bool {
    let norm = |s: &str| s.to_uppercase().replace([' ', '-'], "");
    let (rule, pc) = (norm(rule), norm(postcode));
    if pc.is_empty() {
        return false;
    }
    if let Some((a, b)) = rule.split_once("...") {
        return match (a.parse::<u64>(), b.parse::<u64>(), pc.parse::<u64>()) {
            (Ok(a), Ok(b), Ok(p)) => a <= p && p <= b,
            _ => a <= pc.as_str() && pc.as_str() <= b,
        };
    }
    match rule.strip_suffix('*') {
        Some(prefix) => pc.starts_with(prefix),
        None => rule == pc,
    }
}

#[derive(Debug, Clone, Default)]
pub struct Destination {
    pub country: String,
    pub state: String,
    pub postcode: String,
}

/// Whether a zone's regions cover the destination: one location (country / state / continent) must
/// match, and when postcodes are listed one of them too (WooCommerce zone matching).
pub fn zone_matches(regions: &[Json], d: &Destination) -> bool {
    let locs: Vec<&Json> = regions.iter().filter(|r| r["type"].as_str() != Some("postcode")).collect();
    let pcs: Vec<&str> = regions.iter().filter(|r| r["type"].as_str() == Some("postcode")).filter_map(|r| r["code"].as_str()).collect();
    let loc_ok = locs.is_empty()
        || locs.iter().any(|r| {
            let code = r["code"].as_str().unwrap_or("");
            match r["type"].as_str().unwrap_or("") {
                "country" => code == d.country,
                "state" => code == format!("{}:{}", d.country, d.state),
                "continent" => code == continent(&d.country),
                _ => false,
            }
        });
    let pc_ok = pcs.is_empty() || pcs.iter().any(|p| postcode_matches(p, &d.postcode));
    !regions.is_empty() && loc_ok && pc_ok
}

/// "UA, PL, UA:30, EU, 650*, 65000...65999" → region list (two letters = country, X:Y = state,
/// two-letter continent codes NA/EU/AS…, anything with digits or * = postcode).
pub fn parse_regions(text: &str) -> Vec<Json> {
    text.split([',', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            let up = s.to_uppercase();
            if up.contains(':') {
                json!({"type": "state", "code": up})
            } else if ["AF", "AN", "AS", "EU", "NA", "OC", "SA"].contains(&up.as_str()) && up != "AS" {
                json!({"type": "continent", "code": up})
            } else if up.len() == 2 && up.chars().all(|c| c.is_ascii_alphabetic()) {
                json!({"type": "country", "code": up})
            } else {
                json!({"type": "postcode", "code": up})
            }
        })
        .collect()
}

pub fn zones(host: &Host) -> PResult<Vec<Json>> {
    host.table_select("shipping_zones", &json!({}), Some("sort"), Some(200))
}

pub fn methods(host: &Host, zone_id: i64) -> PResult<Vec<Json>> {
    host.table_select("shipping_methods", &json!({"zone_id": zone_id}), Some("sort"), Some(100))
}

/// Any shipping method configured at all? (Without one the shop does not ship, like the demo.)
pub fn configured(host: &Host) -> PResult<bool> {
    Ok(!host.table_select("shipping_methods", &json!({"enabled": true}), None, Some(1))?.is_empty())
}

/// The zone of a destination: the first matching zone by order, else zone 0 ("rest of the world").
pub fn zone_for(host: &Host, d: &Destination) -> PResult<i64> {
    for z in zones(host)? {
        let regions = z["regions"].as_array().cloned().unwrap_or_default();
        if zone_matches(&regions, d) {
            return Ok(z["id"].as_i64().unwrap_or(0));
        }
    }
    Ok(0)
}

// ---------------------------------------------------------------------------
// Rates
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct Rate {
    pub id: String,
    pub method_id: String,
    pub label: String,
    pub cost: Money,
}

/// The shipping class slug of a cart line (variation first, then product).
fn class_of(line: &Line) -> String {
    for p in [&line.item, &line.product] {
        if let Some(t) = p["terms"]["product_shipping_class"].as_array().and_then(|a| a.first()) {
            if let Some(s) = t["slug"].as_str() {
                return s.to_string();
            }
        }
    }
    String::new()
}

fn needs_shipping(line: &Line) -> bool {
    !(line.item["meta"]["virtual"].as_bool().unwrap_or(false) || line.product["meta"]["virtual"].as_bool().unwrap_or(false))
}

pub fn needs_any(lines: &[Line]) -> bool {
    lines.iter().any(needs_shipping)
}

fn setting_str(m: &Json, k: &str) -> String {
    m["settings"][k].as_str().unwrap_or("").to_string()
}

/// Flat rate cost in the base currency (WooCommerce WC_Shipping_Flat_Rate::calculate_shipping):
/// the method cost + the class costs (each class with its own quantity and cost, or only the most
/// expensive class when calc_type = "order").
pub fn flat_rate_cost(m: &Json, lines: &[(String, i64, Decimal)]) -> Result<Decimal, String> {
    let qty: i64 = lines.iter().map(|l| l.1).sum();
    let cost: Decimal = lines.iter().map(|l| l.2).sum();
    let mut total = eval(&setting_str(m, "cost"), qty, cost)?;
    let mut classes: Vec<String> = lines.iter().map(|l| l.0.clone()).collect();
    classes.sort();
    classes.dedup();
    let mut class_costs = Vec::new();
    for c in &classes {
        let formula = if c.is_empty() { setting_str(m, "no_class_cost") } else { m["settings"]["class_costs"][c].as_str().unwrap_or("").to_string() };
        if formula.trim().is_empty() {
            continue;
        }
        let q: i64 = lines.iter().filter(|l| &l.0 == c).map(|l| l.1).sum();
        let k: Decimal = lines.iter().filter(|l| &l.0 == c).map(|l| l.2).sum();
        class_costs.push(eval(&formula, q, k)?);
    }
    if !class_costs.is_empty() {
        if m["settings"]["calc_type"].as_str() == Some("order") {
            total += class_costs.iter().copied().max().unwrap_or_default();
        } else {
            total += class_costs.iter().copied().sum::<Decimal>();
        }
    }
    Ok(total)
}

/// Rates for the cart lines and destination. `discounted` = subtotal after coupons (cart currency),
/// `free_coupon` = an applied coupon grants free shipping.
pub fn rates(host: &Host, lines: &[Line], d: &Destination, currency: &str, discounted: &Money, free_coupon: bool) -> PResult<Vec<Rate>> {
    let ship: Vec<&Line> = lines.iter().filter(|l| needs_shipping(l)).collect();
    if ship.is_empty() {
        return Ok(vec![]);
    }
    let zone = zone_for(host, d)?;
    let base = catalog::base_currency(host);
    // Contents in the base currency for formulas ([cost], fees): (class, qty, line cost).
    let mut contents = Vec::new();
    for l in &ship {
        let id = l.item["id"].as_i64().unwrap_or(0);
        let unit = crate::cart::unit_price(host, id, &base)?.map(|m| m.amount()).unwrap_or_default();
        contents.push((class_of(l), l.quantity, unit * Decimal::from(l.quantity)));
    }
    let mut out = Vec::new();
    for m in methods(host, zone)?.iter().filter(|m| m["enabled"].as_bool().unwrap_or(m["enabled"].as_i64() == Some(1))) {
        let mid = m["method_id"].as_str().unwrap_or("");
        let iid = m["instance_id"].as_i64().or(m["id"].as_i64()).unwrap_or(0);
        let label = setting_str(m, "title");
        let label = if label.is_empty() { METHODS.iter().find(|(k, _)| *k == mid).map(|(_, l)| l.to_string()).unwrap_or_default() } else { label };
        let cost_base = match mid {
            "flat_rate" => match flat_rate_cost(m, &contents) {
                Ok(c) => c,
                Err(e) => {
                    host.warn(&format!("flat rate {iid}: {e}"));
                    continue;
                }
            },
            "local_pickup" => eval(&setting_str(m, "cost"), contents.iter().map(|c| c.1).sum(), contents.iter().map(|c| c.2).sum()).unwrap_or_default(),
            "free_shipping" => {
                let min = setting_str(m, "min_amount").replace(',', ".").parse::<Decimal>().ok().filter(|x| !x.is_zero());
                let min_ok = match min {
                    Some(x) => {
                        let threshold = crate::coupons::convert(host, x, currency)?;
                        discounted.checked_cmp(&threshold).map(|o| o.is_ge()).unwrap_or(false)
                    }
                    None => false,
                };
                let ok = match setting_str(m, "requires").as_str() {
                    "coupon" => free_coupon,
                    "min_amount" => min_ok,
                    "either" => free_coupon || min_ok,
                    "both" => free_coupon && min_ok,
                    _ => true,
                };
                if !ok {
                    continue;
                }
                Decimal::ZERO
            }
            _ => continue,
        };
        let cost = crate::coupons::convert(host, cost_base, currency)?;
        out.push(Rate { id: format!("{mid}:{iid}"), method_id: mid.to_string(), label, cost });
    }
    if host.setting("shop_shipping", "hide_rates_when_free").ok().and_then(|v| v.as_bool()).unwrap_or(false) && out.iter().any(|r| r.method_id == "free_shipping") {
        out.retain(|r| r.method_id == "free_shipping");
    }
    Ok(out)
}

/// Destination of the session (calculator or checkout), else the default country.
pub fn destination(host: &Host, data: &Json) -> Destination {
    let c = &data["customer"];
    let country = c["country"].as_str().filter(|s| !s.is_empty()).map(String::from).unwrap_or_else(|| host.setting("shop_general", "default_country").ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_else(|| "UA".into()));
    Destination { country, state: c["state"].as_str().unwrap_or("").to_string(), postcode: c["postcode"].as_str().unwrap_or("").to_string() }
}

/// The chosen rate of the session, else the first one (WooCommerce default).
pub fn chosen<'a>(data: &Json, rates: &'a [Rate]) -> Option<&'a Rate> {
    let want = data["chosen_shipping"].as_str().unwrap_or("");
    rates.iter().find(|r| r.id == want).or_else(|| rates.first())
}

// ---------------------------------------------------------------------------
// Admin: zones and methods (WooCommerce Settings > Shipping)
// ---------------------------------------------------------------------------

/// Validates and normalizes a method's settings (formulas checked: unknown tokens refused).
pub fn method_settings(method_id: &str, s: &Json) -> Result<Json, String> {
    let g = |k: &str| s[k].as_str().unwrap_or("").trim().to_string();
    let mut out = Map::new();
    out.insert("title".into(), json!(g("title")));
    match method_id {
        "flat_rate" | "local_pickup" => {
            check(&g("cost")).map_err(|e| format!("Cost: {e}"))?;
            out.insert("cost".into(), json!(g("cost")));
            if method_id == "flat_rate" {
                check(&g("no_class_cost")).map_err(|e| format!("No shipping class cost: {e}"))?;
                out.insert("no_class_cost".into(), json!(g("no_class_cost")));
                let mut classes = Map::new();
                for (k, v) in s["class_costs"].as_object().cloned().unwrap_or_default() {
                    let f = v.as_str().unwrap_or("").trim().to_string();
                    check(&f).map_err(|e| format!("Class \"{k}\" cost: {e}"))?;
                    if !f.is_empty() {
                        classes.insert(k, json!(f));
                    }
                }
                out.insert("class_costs".into(), Json::Object(classes));
                out.insert("calc_type".into(), json!(if g("calc_type") == "order" { "order" } else { "class" }));
            }
        }
        "free_shipping" => {
            let req = g("requires");
            if !["", "coupon", "min_amount", "either", "both"].contains(&req.as_str()) {
                return Err(format!("unknown requirement '{req}'"));
            }
            out.insert("requires".into(), json!(req));
            let min = g("min_amount").replace(',', ".");
            if !min.is_empty() && min.parse::<Decimal>().is_err() {
                return Err("Minimum order amount must be a number".into());
            }
            out.insert("min_amount".into(), json!(min));
        }
        other => return Err(format!("unknown shipping method '{other}'")),
    }
    Ok(Json::Object(out))
}

/// shipping.save_zone: {id?, name, sort?, regions: "UA, 650*" | [...], methods?: [{instance_id?, method_id, enabled?, settings}]}.
pub fn save_zone(host: &Host, input: &Json) -> PResult<Json> {
    let id = input["id"].as_i64().unwrap_or(-1);
    // Validate the methods first: a bad formula changes nothing at all.
    let mut clean = Vec::new();
    if let Some(list) = input["methods"].as_array() {
        for (n, m) in list.iter().enumerate() {
            let mid = m["method_id"].as_str().unwrap_or("");
            let settings = method_settings(mid, &m["settings"]).map_err(|e| format!("422: {e}"))?;
            clean.push((m["instance_id"].as_i64(), mid.to_string(), m["enabled"].as_bool().unwrap_or(true), settings, n as i64));
        }
    }
    let regions = match &input["regions"] {
        Json::String(s) => Some(parse_regions(s)),
        Json::Array(a) => Some(a.clone()),
        _ => None,
    };
    let name = input["name"].as_str().map(|n| n.trim().to_string());
    let zone_id = if id == 0 {
        0
    } else if id > 0 {
        // Only the fields given change.
        let mut set = Map::new();
        if let Some(n) = &name {
            set.insert("name".into(), json!(n));
        }
        if let Some(r) = &regions {
            set.insert("regions".into(), json!(r));
        }
        if let Some(o) = input["sort"].as_i64() {
            set.insert("sort".into(), json!(o));
        }
        if !set.is_empty() {
            host.table_update("shipping_zones", &Json::Object(set), &json!({"id": id}))?;
        }
        id
    } else {
        let name = name.filter(|n| !n.is_empty()).ok_or("422: Zone name is required.")?;
        host.table_insert("shipping_zones", &json!({"name": name, "regions": regions.unwrap_or_default(), "sort": input["sort"].as_i64().unwrap_or(zones(host)?.len() as i64)}))?
    };
    if input["methods"].is_array() {
        let keep: Vec<i64> = clean.iter().filter_map(|c| c.0).collect();
        for old in methods(host, zone_id)? {
            let iid = old["instance_id"].as_i64().unwrap_or(0);
            if !keep.contains(&iid) {
                host.table_delete("shipping_methods", &json!({"instance_id": iid}))?;
            }
        }
        for (iid, mid, enabled, settings, sort) in clean {
            let row = json!({"zone_id": zone_id, "method_id": mid, "enabled": enabled, "settings": settings, "sort": sort});
            match iid {
                Some(i) => {
                    host.table_update("shipping_methods", &row, &json!({"instance_id": i}))?;
                }
                None => {
                    host.table_insert("shipping_methods", &row)?;
                }
            }
        }
    }
    Ok(json!({"id": zone_id, "methods": methods(host, zone_id)?.len()}))
}

pub fn delete_zone(host: &Host, id: i64) -> PResult<Json> {
    if id <= 0 {
        return Err("422: the rest-of-the-world zone cannot be deleted".into());
    }
    host.table_delete("shipping_methods", &json!({"zone_id": id}))?;
    host.table_delete("shipping_zones", &json!({"id": id}))?;
    Ok(json!({"deleted": id}))
}

fn regions_text(regions: &Json) -> String {
    regions.as_array().cloned().unwrap_or_default().iter().filter_map(|r| r["code"].as_str().map(String::from)).collect::<Vec<_>>().join(", ")
}

fn hidden(name: &str, value: &str) -> String {
    format!("<input type=\"hidden\" name=\"{name}\" value=\"{}\">", esc(value))
}

/// The Shipping zones admin page (WooCommerce Settings > Shipping > Zones), no JS.
pub fn admin_page(host: &Host, req: AdminPageRequest) -> PResult<AdminPageResponse> {
    let i = &req.input;
    let mut notice = None;
    if req.method == "POST" {
        let r: PResult<String> = match i["do"].as_str().unwrap_or("") {
            "save_zone" => save_zone(host, &json!({"id": i["zone"].as_i64().unwrap_or(-1), "name": i["zone_name"], "regions": i["zone_regions"].as_str().unwrap_or(""), "sort": i["zone_sort"].as_i64().unwrap_or(0)})).map(|_| "Zone saved.".to_string()),
            "delete_zone" => delete_zone(host, i["zone"].as_i64().unwrap_or(0)).map(|_| "Zone deleted.".into()),
            "add_method" => {
                let zid = i["zone"].as_i64().unwrap_or(0);
                let mid = i["method_id"].as_str().unwrap_or("flat_rate");
                method_settings(mid, &json!({})).map_err(|e| e.to_string())?;
                host.table_insert("shipping_methods", &json!({"zone_id": zid, "method_id": mid, "enabled": true, "settings": method_settings(mid, &json!({}))?, "sort": methods(host, zid)?.len()}))?;
                Ok("Shipping method added.".into())
            }
            "save_method" => {
                let iid = i["instance_id"].as_i64().unwrap_or(0);
                let Some(m) = host.table_select("shipping_methods", &json!({"instance_id": iid}), None, Some(1))?.into_iter().next() else { return Err("404: method not found".into()) };
                let mid = m["method_id"].as_str().unwrap_or("").to_string();
                let mut s = json!({"title": i["title"], "cost": i["cost"], "no_class_cost": i["no_class_cost"], "calc_type": i["calc_type"], "requires": i["requires"], "min_amount": i["min_amount"], "class_costs": {}});
                for (k, v) in i.as_object().cloned().unwrap_or_default() {
                    if let Some(slug) = k.strip_prefix("class_cost_") {
                        s["class_costs"][slug] = v;
                    }
                }
                match method_settings(&mid, &s) {
                    Ok(clean) => {
                        host.table_update("shipping_methods", &json!({"settings": clean, "enabled": i["enabled"].as_str() == Some("1")}), &json!({"instance_id": iid}))?;
                        Ok("Shipping method saved.".into())
                    }
                    Err(e) => Err(format!("422: {e}")),
                }
            }
            "delete_method" => {
                host.table_delete("shipping_methods", &json!({"instance_id": i["instance_id"].as_i64().unwrap_or(0)}))?;
                Ok("Shipping method deleted.".into())
            }
            _ => Ok(String::new()),
        };
        notice = Some(match r {
            Ok(m) => m,
            Err(e) => format!("Error: {}", e.trim_start_matches(|c: char| c.is_ascii_digit() || c == ':' || c == ' ')),
        })
        .filter(|m| !m.is_empty());
    }
    let nonce = hidden("_wpnonce", &req.nonce);
    let classes: Vec<Json> = host.call("terms.list", &json!({"taxonomy": "product_shipping_class"}))?.as_array().cloned().unwrap_or_default();
    let method_label = |mid: &str| METHODS.iter().find(|(k, _)| *k == mid).map(|(_, l)| l.to_string()).unwrap_or_else(|| mid.to_string());
    let mut zones_html = String::new();
    let mut all = zones(host)?;
    all.push(json!({"id": 0, "name": "Locations not covered by your other zones", "regions": []}));
    for z in &all {
        let zid = z["id"].as_i64().unwrap_or(0);
        let mut ms = String::new();
        for m in methods(host, zid)? {
            let iid = m["instance_id"].as_i64().unwrap_or(0);
            let mid = m["method_id"].as_str().unwrap_or("");
            let st = &m["settings"];
            let v = |k: &str| esc(st[k].as_str().unwrap_or(""));
            let on = m["enabled"].as_bool().unwrap_or(m["enabled"].as_i64() == Some(1));
            let specific = match mid {
                "flat_rate" => {
                    let cls: String = classes.iter().map(|c| { let slug = c["slug"].as_str().unwrap_or(""); format!("<label>\"{}\" class cost <input type=\"text\" name=\"class_cost_{slug}\" value=\"{}\" size=\"14\"></label> ", esc(c["name"].as_str().unwrap_or(slug)), esc(st["class_costs"][slug].as_str().unwrap_or(""))) }).collect();
                    format!("<label>Cost <input type=\"text\" name=\"cost\" value=\"{}\" size=\"18\" placeholder=\"10 + [qty] * 2\"></label> {cls}<label>No shipping class cost <input type=\"text\" name=\"no_class_cost\" value=\"{}\" size=\"10\"></label> <label>Calculation type <select name=\"calc_type\"><option value=\"class\">Per class</option><option value=\"order\"{}>Per order</option></select></label>", v("cost"), v("no_class_cost"), if st["calc_type"].as_str() == Some("order") { " selected" } else { "" })
                }
                "local_pickup" => format!("<label>Cost <input type=\"text\" name=\"cost\" value=\"{}\" size=\"10\"></label>", v("cost")),
                _ => {
                    let req = st["requires"].as_str().unwrap_or("");
                    let opts: String = [("", "N/A"), ("coupon", "A valid free shipping coupon"), ("min_amount", "A minimum order amount"), ("either", "A minimum order amount OR a coupon"), ("both", "A minimum order amount AND a coupon")].iter().map(|(k, l)| format!("<option value=\"{k}\"{}>{l}</option>", if *k == req { " selected" } else { "" })).collect();
                    format!("<label>Free shipping requires <select name=\"requires\">{opts}</select></label> <label>Minimum order amount <input type=\"text\" name=\"min_amount\" value=\"{}\" size=\"8\"></label>", v("min_amount"))
                }
            };
            ms.push_str(&format!(
                "<tr><td><strong>{}</strong></td><td><form method=\"post\">{nonce}{}{}<label>Title <input type=\"text\" name=\"title\" value=\"{}\" size=\"16\"></label> {specific} <label><input type=\"checkbox\" name=\"enabled\" value=\"1\"{}> Enabled</label> <button type=\"submit\" class=\"button\">Save</button></form>\
                 <form method=\"post\">{nonce}{}{}<button type=\"submit\" class=\"button-link delete\">Delete</button></form></td></tr>",
                esc(&method_label(mid)), hidden("do", "save_method"), hidden("instance_id", &iid.to_string()), v("title"), if on { " checked" } else { "" }, hidden("do", "delete_method"), hidden("instance_id", &iid.to_string())
            ));
        }
        let add: String = METHODS.iter().map(|(k, l)| format!("<option value=\"{k}\">{l}</option>")).collect();
        let head = if zid == 0 {
            format!("<h2>{}</h2><p class=\"description\">This zone is used for addresses that are not in any other zone.</p>", esc(z["name"].as_str().unwrap_or("")))
        } else {
            format!(
                "<form method=\"post\" class=\"zone-form\">{nonce}{}{}<p><label>Zone name <input type=\"text\" name=\"zone_name\" value=\"{}\"></label> <label>Zone regions <input type=\"text\" name=\"zone_regions\" value=\"{}\" size=\"40\" placeholder=\"UA, PL, UA:30, 650*, 65000...65999\"></label> <label>Order <input type=\"number\" name=\"zone_sort\" value=\"{}\" style=\"width:60px\"></label> <button type=\"submit\" class=\"button\">Save zone</button></p></form>\
                 <form method=\"post\">{nonce}{}{}<button type=\"submit\" class=\"button-link delete\">Delete zone</button></form>",
                hidden("do", "save_zone"), hidden("zone", &zid.to_string()), esc(z["name"].as_str().unwrap_or("")), esc(&regions_text(&z["regions"])), z["sort"].as_i64().unwrap_or(0), hidden("do", "delete_zone"), hidden("zone", &zid.to_string())
            )
        };
        zones_html.push_str(&format!(
            "<div class=\"postbox wc-shipping-zone\" id=\"zone-{zid}\"><div class=\"inside\">{head}<table class=\"widefat wc-shipping-zone-methods\"><tbody>{}</tbody></table>\
             <form method=\"post\">{nonce}{}{}<p><select name=\"method_id\">{add}</select> <button type=\"submit\" class=\"button\">Add shipping method</button></p></form></div></div>",
            if ms.is_empty() { "<tr><td colspan=\"2\">You can add multiple shipping methods within this zone. Only customers within the zone will see them.</td></tr>".to_string() } else { ms },
            hidden("do", "add_method"),
            hidden("zone", &zid.to_string())
        ));
    }
    let html = format!(
        "<p>A shipping zone consists of the region(s) you'd like to ship to and the shipping method(s) offered to customers in that zone. Zones are matched in order; regions: country codes (UA), states (UA:30), continents (EU), postcodes (650*, 65000...65999).</p>\
         <form method=\"post\" class=\"zone-form\">{nonce}{}{}<h2>Add zone</h2><p><label>Zone name <input type=\"text\" name=\"zone_name\" required></label> <label>Zone regions <input type=\"text\" name=\"zone_regions\" size=\"40\" placeholder=\"UA, PL\"></label> <button type=\"submit\" class=\"button button-primary\">Add zone</button></p></form>{zones_html}\
         <p>Shipping classes: <a href=\"edit-tags?taxonomy=product_shipping_class&amp;post_type=product\">Products &rarr; Shipping classes</a>. Cost placeholders: <code>[qty]</code>, <code>[cost]</code>, <code>[fee percent=\"10\" min_fee=\"2\" max_fee=\"20\"]</code>.</p>",
        hidden("do", "save_zone"),
        hidden("zone", "-1"),
    );
    Ok(AdminPageResponse { html, redirect: None, notice })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> Decimal {
        s.parse().unwrap()
    }

    #[test]
    fn formulas() {
        assert_eq!(eval("10 + [qty] * 2", 3, d("50")).unwrap(), d("16"));
        assert_eq!(eval("[fee percent=\"10\" min_fee=\"2\"]", 1, d("15")).unwrap(), d("2"));
        assert_eq!(eval("[fee percent=\"10\" min_fee=\"2\"]", 1, d("50")).unwrap(), d("5"));
        assert_eq!(eval("5 + [fee percent=\"10\" max_fee=\"3\"]", 1, d("100")).unwrap(), d("8"));
        assert_eq!(eval("(2 + 3) * [qty]", 2, d("0")).unwrap(), d("10"));
        assert_eq!(eval("", 2, d("0")).unwrap(), d("0"));
        assert_eq!(eval("2,50 * [qty]", 2, d("0")).unwrap(), d("5"));
    }

    #[test]
    fn bad_formulas_are_refused() {
        assert!(check("10 + [weight]").is_err());
        assert!(check("system('x')").is_err());
        assert!(check("10 +").is_err());
        assert!(check("(1 + 2").is_err());
        assert!(check("[fee min_fee=\"2\"]").is_err());
        assert!(check("10 / 0").is_err());
    }

    #[test]
    fn postcodes() {
        assert!(postcode_matches("650*", "65012"));
        assert!(!postcode_matches("650*", "66012"));
        assert!(postcode_matches("65000...65999", "65432"));
        assert!(!postcode_matches("65000...65999", "64999"));
        assert!(postcode_matches("SW1A 1AA", "sw1a1aa"));
        assert!(!postcode_matches("650*", ""));
    }

    #[test]
    fn zones_match_country_state_postcode() {
        let dest = |c: &str, s: &str, p: &str| Destination { country: c.into(), state: s.into(), postcode: p.into() };
        let odesa = parse_regions("UA, 650*");
        assert!(zone_matches(&odesa, &dest("UA", "", "65012")));
        assert!(!zone_matches(&odesa, &dest("UA", "", "01001")));
        assert!(!zone_matches(&odesa, &dest("PL", "", "65012")));
        let eu = parse_regions("EU");
        assert!(zone_matches(&eu, &dest("PL", "", "")));
        assert!(!zone_matches(&eu, &dest("US", "", "")));
        let state = parse_regions("UA:30");
        assert!(zone_matches(&state, &dest("UA", "30", "")));
        assert!(!zone_matches(&state, &dest("UA", "46", "")));
        assert!(!zone_matches(&[], &dest("UA", "", "")));
    }

    #[test]
    fn class_costs_per_class_and_per_order() {
        let m = json!({"settings": {"cost": "5", "class_costs": {"bulky": "10 * [qty]", "small": "1"}, "no_class_cost": "", "calc_type": "class"}});
        let lines = vec![("bulky".to_string(), 2, d("40")), ("small".to_string(), 3, d("9")), (String::new(), 1, d("10"))];
        assert_eq!(flat_rate_cost(&m, &lines).unwrap(), d("26"));
        let mut per_order = m.clone();
        per_order["settings"]["calc_type"] = json!("order");
        assert_eq!(flat_rate_cost(&per_order, &lines).unwrap(), d("25"));
    }
}
