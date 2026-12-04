//! Taxes (stage 9): tax rates per class (table `tax_rates`, classes standard / reduced-rate / zero-rate),
//! matched by location like WC_Tax::find_rates (country, state, postcode, city; one rate per priority),
//! calculated like WC_Tax::calc_exclusive_tax / calc_inclusive_tax with compound rates, rounded per line
//! (half-up, half-down for inclusive prices) or once at the subtotal. Display incl./excl. in the shop
//! goes through the core price pipeline (stage "tax").

use crate::catalog::esc;
use wprust_sdk::prelude::*;
use serde_json::Map;

#[derive(Debug, Clone, PartialEq)]
pub struct Rate {
    pub id: i64,
    pub rate: Decimal,
    pub name: String,
    pub priority: i64,
    pub compound: bool,
    pub shipping: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Location {
    pub country: String,
    pub state: String,
    pub postcode: String,
    pub city: String,
}

fn dec(v: &Json) -> Decimal {
    v.as_str().and_then(|s| s.trim().replace(',', ".").parse::<Decimal>().ok()).or_else(|| v.as_f64().and_then(|f| Decimal::try_from(f).ok())).unwrap_or_default()
}

pub fn enabled(host: &Host) -> bool {
    host.setting("shop_tax", "enabled").ok().and_then(|v| v.as_bool()).unwrap_or(false)
}

pub fn prices_include_tax(host: &Host) -> bool {
    host.setting("shop_tax", "prices_include_tax").ok().and_then(|v| v.as_bool()).unwrap_or(false)
}

fn setting_str(host: &Host, k: &str, def: &str) -> String {
    host.setting("shop_tax", k).ok().and_then(|v| v.as_str().map(String::from)).filter(|s| !s.is_empty()).unwrap_or_else(|| def.to_string())
}

/// Tax classes: (slug, name); "" = Standard.
pub fn classes(host: &Host) -> Vec<(String, String)> {
    let mut out = vec![(String::new(), "Standard".to_string())];
    let list = host.setting("shop_tax", "classes").ok().and_then(|v| v.as_array().cloned()).unwrap_or_else(|| vec![json!("Reduced rate"), json!("Zero rate")]);
    for c in list.iter().filter_map(|c| c.as_str()) {
        out.push((crate::variations::slugify(c), c.to_string()));
    }
    out
}

fn list_of(v: &Json) -> Vec<String> {
    match v {
        Json::Array(a) => a.iter().filter_map(|x| x.as_str()).map(|s| s.trim().to_uppercase()).filter(|s| !s.is_empty()).collect(),
        Json::String(s) => s.split(';').map(|x| x.trim().to_uppercase()).filter(|x| !x.is_empty()).collect(),
        _ => vec![],
    }
}

/// Whether a stored rate row applies to the location (empty fields match everything).
pub fn row_matches(row: &Json, loc: &Location) -> bool {
    let country = row["country"].as_str().unwrap_or("").trim().to_uppercase();
    let state = row["state"].as_str().unwrap_or("").trim().to_uppercase();
    let pcs = list_of(&row["postcodes"]);
    let cities = list_of(&row["cities"]);
    (country.is_empty() || country == loc.country.to_uppercase())
        && (state.is_empty() || state == loc.state.to_uppercase())
        && (pcs.is_empty() || pcs.iter().any(|p| crate::shipping::postcode_matches(p, &loc.postcode)))
        && (cities.is_empty() || cities.contains(&loc.city.trim().to_uppercase()))
}

/// The rates of a tax class at a location: ordered by priority, the first matching rate of each
/// priority only (WooCommerce find_rates). Specific rows (country, state, postcode) win inside a priority.
pub fn find_rates(rows: &[Json], loc: &Location, class: &str) -> Vec<Rate> {
    let mut m: Vec<&Json> = rows.iter().filter(|r| r["tax_class"].as_str().unwrap_or("") == class && row_matches(r, loc)).collect();
    let specificity = |r: &Json| -> i64 {
        (!r["country"].as_str().unwrap_or("").is_empty()) as i64 * 4 + (!r["state"].as_str().unwrap_or("").is_empty()) as i64 * 2 + (!list_of(&r["postcodes"]).is_empty()) as i64 + (!list_of(&r["cities"]).is_empty()) as i64
    };
    m.sort_by(|a, b| {
        a["priority"].as_i64().unwrap_or(1).cmp(&b["priority"].as_i64().unwrap_or(1)).then(specificity(b).cmp(&specificity(a))).then(a["sort"].as_i64().unwrap_or(0).cmp(&b["sort"].as_i64().unwrap_or(0)))
    });
    let mut out: Vec<Rate> = Vec::new();
    for r in m {
        let p = r["priority"].as_i64().unwrap_or(1);
        if out.iter().any(|x| x.priority == p) {
            continue;
        }
        out.push(Rate { id: r["id"].as_i64().unwrap_or(0), rate: dec(&r["rate"]), name: r["name"].as_str().unwrap_or("Tax").to_string(), priority: p, compound: r["compound"].as_bool().unwrap_or(r["compound"].as_i64() == Some(1)), shipping: r["shipping"].as_bool().unwrap_or(r["shipping"].as_i64() != Some(0)) });
    }
    out
}

/// WC_Tax::calc_exclusive_tax: regular rates on the price, compound rates on price + earlier taxes.
pub fn calc_exclusive(price: Decimal, rates: &[Rate]) -> Vec<(i64, Decimal)> {
    let hundred = Decimal::from(100);
    let mut taxes: Vec<(i64, Decimal)> = rates.iter().filter(|r| !r.compound).map(|r| (r.id, price * r.rate / hundred)).collect();
    let mut pre: Decimal = taxes.iter().map(|t| t.1).sum();
    for r in rates.iter().filter(|r| r.compound) {
        let t = (price + pre) * r.rate / hundred;
        taxes.push((r.id, t));
        pre += t;
    }
    taxes
}

/// WC_Tax::calc_inclusive_tax: compound rates come out first (last to first), then the regular ones share
/// what is left in proportion to their rates.
pub fn calc_inclusive(price: Decimal, rates: &[Rate]) -> Vec<(i64, Decimal)> {
    let hundred = Decimal::from(100);
    let mut taxes: Vec<(i64, Decimal)> = Vec::new();
    let mut non_compound = price;
    for r in rates.iter().filter(|r| r.compound).rev() {
        let t = non_compound - non_compound / (Decimal::ONE + r.rate / hundred);
        taxes.push((r.id, t));
        non_compound -= t;
    }
    let regular: Vec<&Rate> = rates.iter().filter(|r| !r.compound).collect();
    let regular_rate = Decimal::ONE + regular.iter().map(|r| r.rate).sum::<Decimal>() / hundred;
    for r in regular {
        let the_rate = (r.rate / hundred) / regular_rate;
        let net = price - the_rate * non_compound;
        taxes.push((r.id, price - net));
    }
    // Back to the rates' order.
    taxes.sort_by_key(|(id, _)| rates.iter().position(|r| r.id == *id).unwrap_or(0));
    taxes
}

pub fn calc(price: Decimal, rates: &[Rate], inclusive: bool) -> Vec<(i64, Decimal)> {
    if inclusive {
        calc_inclusive(price, rates)
    } else {
        calc_exclusive(price, rates)
    }
}

/// Rounds to currency decimals: half-up, or half-down for inclusive prices (WooCommerce).
pub fn round(v: Decimal, dp: u32, inclusive: bool) -> Decimal {
    let ten = Decimal::from(10i64.pow(dp));
    let x = v * ten;
    let fl = x.floor();
    let frac = x - fl;
    let half = Decimal::new(5, 1);
    let units = if frac > half || (frac == half && !inclusive) { fl + Decimal::ONE } else { fl };
    units / ten
}

pub fn rows(host: &Host) -> PResult<Vec<Json>> {
    host.table_select("tax_rates", &json!({}), Some("sort"), Some(1000))
}

/// Where taxes are calculated: shipping / billing address of the session, or the shop base.
pub fn location(host: &Host, data: &Json) -> Location {
    let base = || Location { country: host.setting("shop_general", "store_country").ok().and_then(|v| v.as_str().map(String::from)).filter(|s| !s.is_empty()).or_else(|| host.setting("shop_general", "default_country").ok().and_then(|v| v.as_str().map(String::from))).unwrap_or_else(|| "UA".into()), ..Default::default() };
    if setting_str(host, "based_on", "shipping") == "base" {
        return base();
    }
    let c = &data["customer"];
    match c["country"].as_str().filter(|s| !s.is_empty()) {
        Some(country) => Location { country: country.into(), state: c["state"].as_str().unwrap_or("").into(), postcode: c["postcode"].as_str().unwrap_or("").into(), city: c["city"].as_str().unwrap_or("").into() },
        None => base(),
    }
}

pub fn base_location(host: &Host) -> Location {
    location(host, &json!({}))
}

/// Tax class of an item ("" = standard; variations may say "parent").
pub fn class_of(item: &Json, product: &Json) -> String {
    let c = item["meta"]["tax_class"].as_str().unwrap_or("");
    if c == "parent" { product["meta"]["tax_class"].as_str().unwrap_or("").to_string() } else { c.to_string() }
}

pub fn taxable(product: &Json) -> bool {
    !matches!(product["meta"]["tax_status"].as_str(), Some("none") | Some("shipping"))
}

/// One tax line of the totals (per rate).
#[derive(Debug, Clone)]
pub struct TaxLine {
    pub rate_id: i64,
    pub label: String,
    pub compound: bool,
    pub cart: Money,
    pub shipping: Money,
}

/// price.tax: shop display incl./excl. tax when it differs from how prices are entered, at the shop
/// base location (WooCommerce wc_get_price_to_display). Cart maths ask with notes.context = "cart".
pub fn price_stage(host: &Host, mut ctx: PriceContext) -> PResult<PriceContext> {
    if !enabled(host) || ctx.product_id <= 0 || ctx.notes.get("context").and_then(|v| v.as_str()) == Some("cart") {
        return Ok(ctx);
    }
    let incl_stored = prices_include_tax(host);
    let incl_shown = setting_str(host, "display_shop", "excl") == "incl";
    if incl_stored == incl_shown {
        return Ok(ctx);
    }
    let Some(item) = host.post_get(ctx.product_id)? else { return Ok(ctx) };
    let product = match item["parent_id"].as_i64().filter(|p| *p > 0 && item["type"].as_str() == Some("product_variation")) {
        Some(p) => host.post_get(p)?.unwrap_or(item.clone()),
        None => item.clone(),
    };
    if !taxable(&product) {
        return Ok(ctx);
    }
    let rates = find_rates(&rows(host)?, &base_location(host), &class_of(&item, &product));
    if rates.is_empty() {
        return Ok(ctx);
    }
    let adjust = |m: Money| -> Money {
        let taxes: Decimal = calc(m.amount(), &rates, incl_stored).iter().map(|t| t.1).sum();
        Money::new(if incl_stored { m.amount() - taxes } else { m.amount() + taxes }, m.currency())
    };
    ctx.price = adjust(ctx.price);
    ctx.regular = ctx.regular.map(adjust);
    ctx.notes.insert("tax_display".into(), json!(if incl_shown { "incl" } else { "excl" }));
    Ok(ctx)
}

/// The price suffix of the shop ("incl. VAT"), when taxes are on.
pub fn suffix(host: &Host) -> String {
    if !enabled(host) {
        return String::new();
    }
    let s = setting_str(host, "price_suffix", "");
    if s.is_empty() { String::new() } else { format!(" <small class=\"woocommerce-price-suffix\">{}</small>", esc(&s)) }
}

// ---------------------------------------------------------------------------
// Admin: rates per class + CSV import (WooCommerce Settings > Tax > class)
// ---------------------------------------------------------------------------

/// Validated rate row from input (WooCommerce columns).
pub fn clean_row(r: &Json, class: &str, sort: i64) -> Result<Json, String> {
    let country = r["country"].as_str().unwrap_or("").trim().to_uppercase();
    if !country.is_empty() && (country.len() != 2 || !country.chars().all(|c| c.is_ascii_alphabetic())) {
        return Err(format!("country '{country}' must be a two-letter code"));
    }
    let rate = r["rate"].as_str().map(|s| s.trim().replace(',', ".")).or_else(|| r["rate"].as_f64().map(|f| f.to_string())).unwrap_or_default();
    let rd: Decimal = rate.parse().map_err(|_| format!("rate '{rate}' is not a number"))?;
    if rd.is_sign_negative() || rd > Decimal::from(100) {
        return Err(format!("rate {rate} must be between 0 and 100"));
    }
    let flag = |k: &str, def: bool| r[k].as_bool().or_else(|| r[k].as_str().map(|s| s == "1" || s.eq_ignore_ascii_case("yes"))).or_else(|| r[k].as_i64().map(|i| i == 1)).unwrap_or(def);
    Ok(json!({
        "country": country, "state": r["state"].as_str().unwrap_or("").trim().to_uppercase(),
        "postcodes": list_of(&r["postcodes"]), "cities": list_of(&r["cities"]),
        "rate": rd.round_dp(4).to_string(), "name": r["name"].as_str().unwrap_or("Tax").trim(), "priority": r["priority"].as_i64().or_else(|| r["priority"].as_str().and_then(|s| s.trim().parse().ok())).unwrap_or(1).max(1),
        "compound": flag("compound", false), "shipping": flag("shipping", true), "sort": sort, "tax_class": class,
    }))
}

/// "Country code,State code,Postcode / ZIP,City,Rate %,Tax name,Priority,Compound,Shipping,Tax class" lines.
pub fn parse_csv(text: &str) -> Result<Vec<Json>, String> {
    let mut out = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || (n == 0 && line.to_lowercase().starts_with("country")) {
            continue;
        }
        let cols: Vec<String> = line.split(',').map(|c| c.trim().trim_matches('"').to_string()).collect();
        if cols.len() < 5 {
            return Err(format!("line {}: expected at least 5 columns", n + 1));
        }
        let c = |i: usize| cols.get(i).cloned().unwrap_or_default();
        out.push(json!({"country": c(0), "state": c(1), "postcodes": c(2), "cities": c(3), "rate": c(4), "name": c(5), "priority": c(6), "compound": c(7), "shipping": if c(8).is_empty() { "1".to_string() } else { c(8) }, "tax_class": c(9)}));
    }
    Ok(out)
}

/// tax.save_rates: replaces the rates of a class ({class, rates: [...]}) after validating all of them.
pub fn save_rates(host: &Host, class: &str, input: &[Json]) -> PResult<Json> {
    if !classes(host).iter().any(|(s, _)| s == class) {
        return Err(format!("422: unknown tax class '{class}'"));
    }
    let mut clean = Vec::new();
    for (i, r) in input.iter().enumerate() {
        clean.push(clean_row(r, class, i as i64).map_err(|e| format!("422: row {}: {e}", i + 1))?);
    }
    host.table_delete("tax_rates", &json!({"tax_class": class}))?;
    if !clean.is_empty() {
        host.table_insert_many("tax_rates", &clean)?;
    }
    Ok(json!({"class": class, "rates": clean.len()}))
}

fn hidden(name: &str, value: &str) -> String {
    format!("<input type=\"hidden\" name=\"{name}\" value=\"{}\">", esc(value))
}

pub fn admin_page(host: &Host, req: AdminPageRequest) -> PResult<AdminPageResponse> {
    let i = &req.input;
    let cls = classes(host);
    let class = i["section"].as_str().filter(|c| cls.iter().any(|(s, _)| s == *c)).unwrap_or("").to_string();
    let mut notice = None;
    if req.method == "POST" {
        let r: PResult<Json> = match i["do"].as_str().unwrap_or("save") {
            "import" => parse_csv(i["csv"].as_str().unwrap_or("")).map_err(|e| format!("422: {e}")).and_then(|mut rows| {
                let mut existing: Vec<Json> = rows_of_class(host, &class)?;
                for r in rows.iter_mut() {
                    if r["tax_class"].as_str().map(crate::variations::slugify).unwrap_or_default() != class && !r["tax_class"].as_str().unwrap_or("").is_empty() {
                        continue;
                    }
                    existing.push(r.clone());
                }
                save_rates(host, &class, &existing)
            }),
            _ => {
                let col = |k: &str| match &i[k] {
                    Json::Array(a) => a.iter().map(|v| v.as_str().unwrap_or("").to_string()).collect::<Vec<_>>(),
                    Json::String(s) => vec![s.clone()],
                    _ => vec![],
                };
                let (c, s, p, ci, r, n, pr, co, sh) = (col("country"), col("state"), col("postcode"), col("city"), col("rate"), col("name"), col("priority"), col("compound"), col("shipping"));
                let mut list = Vec::new();
                for k in 0..r.len() {
                    if r[k].trim().is_empty() && c.get(k).map(|x| x.trim().is_empty()).unwrap_or(true) {
                        continue;
                    }
                    let g = |v: &Vec<String>| v.get(k).cloned().unwrap_or_default();
                    list.push(json!({"country": g(&c), "state": g(&s), "postcodes": g(&p), "cities": g(&ci), "rate": g(&r), "name": g(&n), "priority": g(&pr), "compound": g(&co) == "yes", "shipping": g(&sh) != "no"}));
                }
                save_rates(host, &class, &list)
            }
        };
        notice = Some(match r {
            Ok(v) => format!("{} tax rates saved.", v["rates"]),
            Err(e) => format!("Error: {}", e.trim_start_matches(|c: char| c.is_ascii_digit() || c == ':' || c == ' ')),
        });
    }
    let nav: String = cls.iter().map(|(s, n)| format!("<a href=\"plugin?page=shop-tax&amp;section={s}\" class=\"nav-tab{}\">{} rates</a>", if *s == class { " nav-tab-active" } else { "" }, esc(n))).collect();
    let mut rows_html = String::new();
    let mut rows_now = rows_of_class(host, &class)?;
    rows_now.push(json!({"rate": "", "priority": 1, "shipping": true}));
    for r in &rows_now {
        let v = |k: &str| esc(r[k].as_str().unwrap_or(""));
        let joined = |k: &str| esc(&list_of(&r[k]).join("; "));
        let yes = |k: &str, def: bool| r[k].as_bool().unwrap_or(r[k].as_i64().map(|i| i == 1).unwrap_or(def));
        rows_html.push_str(&format!(
            "<tr><td><input type=\"text\" name=\"country[]\" value=\"{}\" size=\"3\" placeholder=\"*\" aria-label=\"Country code\"></td><td><input type=\"text\" name=\"state[]\" value=\"{}\" size=\"6\" placeholder=\"*\" aria-label=\"State code\"></td><td><input type=\"text\" name=\"postcode[]\" value=\"{}\" size=\"14\" placeholder=\"*\" aria-label=\"Postcode\"></td><td><input type=\"text\" name=\"city[]\" value=\"{}\" size=\"10\" placeholder=\"*\" aria-label=\"City\"></td>\
             <td><input type=\"text\" name=\"rate[]\" value=\"{}\" size=\"6\" placeholder=\"0\" aria-label=\"Rate %\"></td><td><input type=\"text\" name=\"name[]\" value=\"{}\" size=\"10\" aria-label=\"Tax name\"></td><td><input type=\"number\" name=\"priority[]\" value=\"{}\" style=\"width:55px\" aria-label=\"Priority\"></td>\
             <td><select name=\"compound[]\" aria-label=\"Compound\"><option value=\"no\">No</option><option value=\"yes\"{}>Yes</option></select></td><td><select name=\"shipping[]\" aria-label=\"Shipping\"><option value=\"yes\">Yes</option><option value=\"no\"{}>No</option></select></td></tr>",
            v("country"), v("state"), joined("postcodes"), joined("cities"), v("rate"), v("name"), r["priority"].as_i64().unwrap_or(1), if yes("compound", false) { " selected" } else { "" }, if !yes("shipping", true) { " selected" } else { "" }
        ));
    }
    let nonce = hidden("_wpnonce", &req.nonce);
    let html = format!(
        "<nav class=\"nav-tab-wrapper\">{nav}</nav><p>Taxes are {}. Settings: <code>shop_tax</code> (enabled, prices entered with tax, calculate based on, rounding at subtotal, display in shop / cart, price suffix, totals itemized or single).</p>\
         <form method=\"post\">{nonce}{}{}<table class=\"wc_tax_rates widefat\"><thead><tr><th>Country code</th><th>State code</th><th>Postcode / ZIP</th><th>City</th><th>Rate %</th><th>Tax name</th><th>Priority</th><th>Compound</th><th>Shipping</th></tr></thead><tbody>{rows_html}</tbody></table>\
         <p class=\"description\">An empty row adds a rate; clear the rate and the country to delete one. Postcodes and cities: separated by \";\", wildcards 650* and ranges 65000...65999.</p><p class=\"submit\"><button type=\"submit\" class=\"button button-primary\" id=\"save-tax-rates\">Save changes</button></p></form>\
         <h2>Import CSV</h2><form method=\"post\">{nonce}{}{}<p><textarea name=\"csv\" rows=\"6\" cols=\"90\" placeholder=\"Country code,State code,Postcode / ZIP,City,Rate %,Tax name,Priority,Compound,Shipping,Tax class\"></textarea></p><p><button type=\"submit\" class=\"button\" id=\"import-tax-rates\">Import CSV</button></p></form>",
        if enabled(host) { "on" } else { "off" },
        hidden("section", &class),
        hidden("do", "save"),
        hidden("section", &class),
        hidden("do", "import"),
    );
    Ok(AdminPageResponse { html, redirect: None, notice })
}

fn rows_of_class(host: &Host, class: &str) -> PResult<Vec<Json>> {
    host.table_select("tax_rates", &json!({"tax_class": class}), Some("sort"), Some(1000))
}

/// The cart taxes: per line (rounded per line unless round_at_subtotal) and on shipping.
/// Returns the tax lines and the tax per cart line key.
pub fn cart_taxes(host: &Host, lines: &[(String, Json, Json, Money)], shipping: Option<&Money>, loc: &Location, currency: &str) -> PResult<(Vec<TaxLine>, Map<String, Json>)> {
    let cur = Currency::parse(currency).map_err(|e| e.to_string())?;
    let dp = crate::totals::decimals(host, currency);
    let incl = prices_include_tax(host);
    let at_subtotal = host.setting("shop_tax", "round_at_subtotal").ok().and_then(|v| v.as_bool()).unwrap_or(false);
    let all = rows(host)?;
    let mut per_rate: Vec<(Rate, Decimal, Decimal)> = Vec::new();
    let mut per_line = Map::new();
    let add = |r: &Rate, amount: Decimal, ship: bool, per_rate: &mut Vec<(Rate, Decimal, Decimal)>| {
        match per_rate.iter_mut().find(|x| x.0.id == r.id) {
            Some(x) => {
                if ship {
                    x.2 += amount
                } else {
                    x.1 += amount
                }
            }
            None => per_rate.push((r.clone(), if ship { Decimal::ZERO } else { amount }, if ship { amount } else { Decimal::ZERO })),
        }
    };
    let mut item_classes = Vec::new();
    for (key, item, product, total) in lines {
        if !taxable(product) {
            continue;
        }
        let class = class_of(item, product);
        item_classes.push(class.clone());
        let rates = find_rates(&all, loc, &class);
        let mut line_tax = Decimal::ZERO;
        for (rid, t) in calc(total.amount(), &rates, incl) {
            let t = if at_subtotal { t } else { round(t, dp, incl) };
            line_tax += t;
            if let Some(r) = rates.iter().find(|r| r.id == rid) {
                add(r, t, false, &mut per_rate);
            }
        }
        per_line.insert(key.clone(), json!(round(line_tax, dp, incl).to_string()));
    }
    if let Some(cost) = shipping.filter(|c| !c.is_zero()) {
        // Shipping tax class: inherit = the standard class unless every item uses one other class.
        let ship_class = match setting_str(host, "shipping_tax_class", "inherit").as_str() {
            "inherit" => {
                let mut u = item_classes.clone();
                u.sort();
                u.dedup();
                if u.len() == 1 { u[0].clone() } else { String::new() }
            }
            other => if other == "standard" { String::new() } else { other.to_string() },
        };
        let rates: Vec<Rate> = find_rates(&all, loc, &ship_class).into_iter().filter(|r| r.shipping).collect();
        // Shipping costs are entered without tax (WooCommerce): exclusive maths.
        for (rid, t) in calc_exclusive(cost.amount(), &rates) {
            if let Some(r) = rates.iter().find(|r| r.id == rid) {
                add(r, round(t, dp, false), true, &mut per_rate);
            }
        }
    }
    let lines_out = per_rate
        .into_iter()
        .map(|(r, cart, ship)| TaxLine { rate_id: r.id, label: r.name.clone(), compound: r.compound, cart: Money::new(round(cart, dp, incl), cur), shipping: Money::new(round(ship, dp, false), cur) })
        .filter(|t| !t.cart.is_zero() || !t.shipping.is_zero())
        .collect();
    Ok((lines_out, per_line))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> Decimal {
        s.parse().unwrap()
    }
    fn rate(id: i64, r: &str, priority: i64, compound: bool) -> Rate {
        Rate { id, rate: d(r), name: format!("T{id}"), priority, compound, shipping: true }
    }
    fn sum(t: &[(i64, Decimal)]) -> Decimal {
        t.iter().map(|x| x.1).sum()
    }

    // Fixtures of WooCommerce's tests (tests/legacy/unit-tests/tax/tax.php).
    #[test]
    fn exclusive_and_inclusive_single_rate() {
        let r = [rate(1, "20", 1, false)];
        assert_eq!(sum(&calc_exclusive(d("9.99"), &r)), d("1.998"));
        assert_eq!(round(sum(&calc_inclusive(d("9.99"), &r)), 4, true), d("1.665"));
    }

    #[test]
    fn compound_rates() {
        let r = [rate(1, "20", 1, false), rate(2, "10", 2, true)];
        let ex = calc_exclusive(d("100"), &r);
        assert_eq!(ex, vec![(1, d("20")), (2, d("12"))]);
        let inc = calc_inclusive(d("100"), &r);
        assert_eq!(round(inc[0].1, 4, false), d("15.1515"));
        assert_eq!(round(inc[1].1, 4, false), d("9.0909"));
    }

    #[test]
    fn rounding_modes() {
        assert_eq!(round(d("1.005"), 2, false), d("1.01"));
        assert_eq!(round(d("1.005"), 2, true), d("1.00"));
        assert_eq!(round(d("1.0049"), 2, false), d("1.00"));
    }

    #[test]
    fn one_rate_per_priority_and_location() {
        let rows = vec![
            json!({"id": 1, "country": "UA", "state": "", "postcodes": [], "cities": [], "rate": "20", "name": "PDV", "priority": 1, "compound": false, "shipping": true, "tax_class": "", "sort": 0}),
            json!({"id": 2, "country": "", "state": "", "postcodes": [], "cities": [], "rate": "5", "name": "World", "priority": 1, "compound": false, "shipping": true, "tax_class": "", "sort": 1}),
            json!({"id": 3, "country": "UA", "state": "", "postcodes": ["650*"], "cities": [], "rate": "1", "name": "Odesa levy", "priority": 2, "compound": false, "shipping": false, "tax_class": "", "sort": 2}),
            json!({"id": 4, "country": "UA", "state": "", "postcodes": [], "cities": [], "rate": "7", "name": "Reduced", "priority": 1, "compound": false, "shipping": true, "tax_class": "reduced-rate", "sort": 3}),
        ];
        let kyiv = Location { country: "UA".into(), postcode: "01001".into(), ..Default::default() };
        let odesa = Location { country: "UA".into(), postcode: "65012".into(), ..Default::default() };
        let pl = Location { country: "PL".into(), ..Default::default() };
        assert_eq!(find_rates(&rows, &kyiv, "").iter().map(|r| r.id).collect::<Vec<_>>(), vec![1]);
        assert_eq!(find_rates(&rows, &odesa, "").iter().map(|r| r.id).collect::<Vec<_>>(), vec![1, 3]);
        assert_eq!(find_rates(&rows, &pl, "").iter().map(|r| r.id).collect::<Vec<_>>(), vec![2]);
        assert_eq!(find_rates(&rows, &kyiv, "reduced-rate").iter().map(|r| r.id).collect::<Vec<_>>(), vec![4]);
    }

    #[test]
    fn csv_import() {
        let rows = parse_csv("Country code,State code,Postcode / ZIP,City,Rate %,Tax name,Priority,Compound,Shipping,Tax class\nUA,,,,20.0000,PDV,1,0,1,\nPL,,00*;01*,Warszawa,23,VAT,1,0,1,").unwrap();
        assert_eq!(rows.len(), 2);
        let r = clean_row(&rows[1], "", 0).unwrap();
        assert_eq!(r["postcodes"], json!(["00*", "01*"]));
        assert_eq!(r["cities"], json!(["WARSZAWA"]));
        assert!(clean_row(&json!({"country": "UKR", "rate": "20"}), "", 0).is_err());
        assert!(clean_row(&json!({"country": "UA", "rate": "abc"}), "", 0).is_err());
    }
}
