//! Cart totals (WooCommerce WC_Cart_Totals, spec §4.5): line subtotals → coupon discounts → total.
//! Shipping (stage 8) and taxes (stage 9) join here. Everything is Money in the cart currency; nothing
//! is stored as truth — totals are computed for every view and again when the order is placed.

use crate::cart::Line;
use crate::coupons;
use wprust_sdk::prelude::*;
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub struct CouponLine {
    pub code: String,
    pub coupon: Json,
    pub amount: Money,
}

#[derive(Debug, Clone)]
pub struct Totals {
    pub currency: String,
    pub subtotal: Money,
    pub coupons: Vec<CouponLine>,
    /// Discount per cart line key.
    pub line_discounts: HashMap<String, Money>,
    pub discount_total: Money,
    /// The cart needs shipping and the shop ships (a method is configured).
    pub needs_shipping: bool,
    pub rates: Vec<crate::shipping::Rate>,
    pub shipping: Option<crate::shipping::Rate>,
    pub shipping_total: Money,
    /// Taxes per rate (cart + shipping), their sums, and the tax of each cart line.
    pub tax_lines: Vec<crate::tax::TaxLine>,
    pub cart_tax: Money,
    pub shipping_tax: Money,
    pub line_taxes: serde_json::Map<String, Json>,
    /// Prices are entered with tax: the item amounts already contain cart_tax.
    pub prices_include_tax: bool,
    pub total: Money,
}

/// Decimals of a currency (core currency info), 2 by default.
pub fn decimals(host: &Host, currency: &str) -> u32 {
    host.call("currency.info", &json!({"code": currency})).ok().and_then(|v| v["decimals"].as_u64()).map(|d| d as u32).unwrap_or(2).min(6)
}

/// Half-down rounding of a positive amount (WooCommerce rounds discounts half-down).
pub fn round_half_down(m: Money, dp: u32) -> Money {
    let ten = Decimal::from(10i64.pow(dp));
    let scaled = m.amount() * ten;
    let floor = scaled.floor();
    let frac = scaled - floor;
    let units = if frac > Decimal::new(5, 1) { floor + Decimal::ONE } else { floor };
    Money::new(units / ten, m.currency())
}

fn minor(m: &Money, dp: u32) -> i64 {
    let ten = Decimal::from(10i64.pow(dp));
    (m.amount() * ten).round().to_string().parse::<i64>().unwrap_or(0)
}

fn from_minor(units: i64, dp: u32, cur: Currency) -> Money {
    Money::new(Decimal::new(units, dp), cur)
}

/// The discounts of the coupons on the lines. `sequential`: each coupon works on the price left
/// after the previous ones (WooCommerce "Calculate coupon discounts sequentially").
pub fn discounts(host: &Host, lines: &[Line], applied: &[Json], currency: &str, sequential: bool) -> PResult<(Vec<CouponLine>, HashMap<String, Money>)> {
    let cur = Currency::parse(currency).map_err(|e| e.to_string())?;
    let dp = decimals(host, currency);
    let mut taken: HashMap<String, i64> = lines.iter().map(|l| (l.key.clone(), 0)).collect();
    let mut out = Vec::new();
    for c in applied {
        let code = c["title_raw"].as_str().unwrap_or("").to_string();
        let amount = coupons::amount(c);
        let mut per_line: HashMap<String, i64> = HashMap::new();
        // Eligible lines; the most expensive first (WooCommerce sort_by_price) for item limits.
        let mut eligible: Vec<&Line> = lines.iter().filter(|l| coupons::line_eligible(c, l)).collect();
        eligible.sort_by(|a, b| b.unit.amount().cmp(&a.unit.amount()));
        let base = |l: &Line, taken: &HashMap<String, i64>| -> i64 {
            let full = minor(&l.total, dp);
            let used = taken.get(&l.key).copied().unwrap_or(0);
            if sequential { full - used } else { full }
        };
        let room = |l: &Line, taken: &HashMap<String, i64>| minor(&l.total, dp) - taken.get(&l.key).copied().unwrap_or(0);
        let mut items_left = c["meta"]["limit_usage_to_x_items"].as_i64().filter(|n| *n > 0).unwrap_or(i64::MAX);
        match coupons::kind(c).as_str() {
            "percent" => {
                let pct = amount.min(Decimal::from(100)) / Decimal::from(100);
                for l in &eligible {
                    let qty = l.quantity.min(items_left);
                    if qty <= 0 {
                        break;
                    }
                    items_left -= qty;
                    // In minor units: base of the discounted quantity × percent, rounded half-down.
                    let unit_base = Decimal::from(base(l, &taken)) / Decimal::from(l.quantity.max(1));
                    let x = unit_base * Decimal::from(qty) * pct;
                    let fl = x.floor();
                    let units = if x - fl > Decimal::new(5, 1) { fl + Decimal::ONE } else { fl };
                    let d = units.to_string().parse::<i64>().unwrap_or(0).min(room(l, &taken)).max(0);
                    per_line.insert(l.key.clone(), d);
                }
            }
            "fixed_product" => {
                let each = minor(&coupons::convert(host, amount, currency)?, dp);
                for l in &eligible {
                    let qty = l.quantity.min(items_left);
                    if qty <= 0 {
                        break;
                    }
                    items_left -= qty;
                    let d = (each * qty).min(base(l, &taken)).min(room(l, &taken)).max(0);
                    per_line.insert(l.key.clone(), d);
                }
            }
            _ => {
                // Fixed cart: split by line weight, remainder cents one by one in line order.
                let want = minor(&coupons::convert(host, amount, currency)?, dp);
                let bases: Vec<(&Line, i64)> = eligible.iter().map(|l| (*l, base(l, &taken).max(0))).collect();
                let sum: i64 = bases.iter().map(|(_, b)| b).sum();
                let total = want.min(sum);
                if sum > 0 && total > 0 {
                    let mut given = 0;
                    for (l, b) in &bases {
                        let share = ((*b as i128 * total as i128) / sum as i128) as i64;
                        let share = share.min(room(l, &taken));
                        per_line.insert(l.key.clone(), share);
                        given += share;
                    }
                    let mut left = total - given;
                    let mut order: Vec<&Line> = lines.iter().filter(|l| per_line.contains_key(&l.key)).collect();
                    order.sort_by(|a, b| a.key.cmp(&b.key));
                    while left > 0 {
                        let mut moved = false;
                        for l in &order {
                            if left == 0 {
                                break;
                            }
                            let cur_d = per_line[&l.key];
                            if cur_d < room(l, &taken) {
                                per_line.insert(l.key.clone(), cur_d + 1);
                                left -= 1;
                                moved = true;
                            }
                        }
                        if !moved {
                            break;
                        }
                    }
                }
            }
        }
        let mut sum = 0;
        for (k, d) in &per_line {
            *taken.entry(k.clone()).or_insert(0) += d;
            sum += d;
        }
        out.push(CouponLine { code, coupon: c.clone(), amount: from_minor(sum, dp, cur) });
    }
    let line_discounts = taken.into_iter().filter(|(_, v)| *v > 0).map(|(k, v)| (k, from_minor(v, dp, cur))).collect();
    Ok((out, line_discounts))
}

/// All totals of a cart. The applied coupons are checked again; removed ones come back as messages.
pub fn compute(host: &Host, data: &mut Json, lines: &[Line], currency: &str) -> PResult<(Totals, Vec<String>)> {
    let cur = Currency::parse(currency).map_err(|e| e.to_string())?;
    let subtotal = Money::sum(cur, lines.iter().map(|l| &l.total)).map_err(|e| e.to_string())?;
    let (applied, removed) = coupons::applied(host, data, lines, &subtotal, currency)?;
    let sequential = host.setting("shop_general", "calc_discounts_sequentially").ok().and_then(|v| v.as_bool()).unwrap_or(false);
    let (coupon_lines, line_discounts) = discounts(host, lines, &applied, currency, sequential)?;
    let discount_total = Money::sum(cur, coupon_lines.iter().map(|c| &c.amount)).map_err(|e| e.to_string())?;
    let mut items_total = subtotal.checked_sub(&discount_total).map_err(|e| e.to_string())?;
    if items_total.is_negative() {
        items_total = Money::zero(cur);
    }
    // Shipping: rates for the session destination, the chosen one counts.
    let needs_shipping = crate::shipping::needs_any(lines) && crate::shipping::configured(host)?;
    let (rates, shipping) = if needs_shipping {
        let dest = crate::shipping::destination(host, data);
        let free_coupon = applied.iter().any(|c| c["meta"]["free_shipping"].as_bool().unwrap_or(false));
        let r = crate::shipping::rates(host, lines, &dest, currency, &items_total, free_coupon)?;
        let chosen = crate::shipping::chosen(data, &r).cloned();
        (r, chosen)
    } else {
        (vec![], None)
    };
    let shipping_total = shipping.as_ref().map(|r| r.cost).unwrap_or_else(|| Money::zero(cur));
    // Taxes on the discounted lines and on shipping (WooCommerce taxes the line totals).
    let prices_include_tax = crate::tax::prices_include_tax(host);
    let (tax_lines, line_taxes) = if crate::tax::enabled(host) {
        let taxed: Vec<(String, Json, Json, Money)> = lines
            .iter()
            .map(|l| {
                let after = line_discounts.get(&l.key).and_then(|d| l.total.checked_sub(d).ok()).unwrap_or(l.total);
                (l.key.clone(), l.item.clone(), l.product.clone(), after)
            })
            .collect();
        crate::tax::cart_taxes(host, &taxed, shipping.as_ref().map(|r| &r.cost), &crate::tax::location(host, data), currency)?
    } else {
        (vec![], serde_json::Map::new())
    };
    let cart_tax = Money::sum(cur, tax_lines.iter().map(|t| &t.cart)).map_err(|e| e.to_string())?;
    let shipping_tax = Money::sum(cur, tax_lines.iter().map(|t| &t.shipping)).map_err(|e| e.to_string())?;
    let mut total = items_total.checked_add(&shipping_total).and_then(|t| t.checked_add(&shipping_tax)).map_err(|e| e.to_string())?;
    if !prices_include_tax {
        total = total.checked_add(&cart_tax).map_err(|e| e.to_string())?;
    }
    Ok((Totals { currency: currency.to_string(), subtotal, coupons: coupon_lines, line_discounts, discount_total, needs_shipping, rates, shipping, shipping_total, tax_lines, cart_tax, shipping_tax, line_taxes, prices_include_tax, total }, removed))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eur(a: &str) -> Money {
        Money::parse(a, "EUR").unwrap()
    }

    #[test]
    fn half_down() {
        let r = |a: &str| round_half_down(eur(a), 2).amount();
        assert_eq!(r("1.005"), Decimal::new(100, 2));
        assert_eq!(r("1.006"), Decimal::new(101, 2));
        assert_eq!(r("1.004"), Decimal::new(100, 2));
    }

    /// Host for the maths: EUR with 2 decimals, the base currency is EUR (conversion is identity).
    fn host() -> Host {
        Host::mock(|m, p| match m {
            "currency.info" => Ok(json!({"decimals": 2})),
            "site.info" => Ok(json!({"base_currency": "EUR"})),
            "price.compute" => Ok(p.clone()),
            _ => Ok(Json::Null),
        })
    }

    /// The fixture of the e2e test: case 19.90 × 2, headphones 89.00, T-shirt 22.00 = 150.80.
    fn lines() -> Vec<Line> {
        let line = |key: &str, id: i64, unit: &str, q: i64| Line {
            key: key.into(), product: json!({"id": id, "terms": {}}), item: json!({"id": id, "meta": {}}), quantity: q, unit: eur(unit), total: eur(unit).times(q).unwrap(),
            unit_html: String::new(), total_html: String::new(), attrs_label: String::new(), max_qty: 99, sold_individually: false,
        };
        vec![line("a", 18, "19.90", 2), line("b", 19, "89.00", 1), line("c", 20, "22.00", 1)]
    }

    fn coupon(kind: &str, amount: &str) -> Json {
        json!({"id": 1, "title_raw": kind, "meta": {"discount_type": kind, "amount": amount}})
    }

    fn total(cl: &[CouponLine]) -> Decimal {
        cl.iter().map(|c| c.amount.amount()).sum()
    }

    #[test]
    fn percent_fixed_cart_fixed_product() {
        let h = host();
        let (p, per) = discounts(&h, &lines(), &[coupon("percent", "10")], "EUR", false).unwrap();
        assert_eq!(total(&p), Decimal::new(1508, 2));
        assert_eq!(per["a"].amount(), Decimal::new(398, 2));
        let (f, per) = discounts(&h, &lines(), &[coupon("fixed_cart", "10")], "EUR", false).unwrap();
        assert_eq!(total(&f), Decimal::new(1000, 2));
        // 10.00 split by weight 39.80 : 89.00 : 22.00 → 2.63 / 5.90 / 1.45, 2 cents left go to a and b.
        assert_eq!(per["a"].amount() + per["b"].amount() + per["c"].amount(), Decimal::new(1000, 2));
        assert_eq!(per["c"].amount(), Decimal::new(145, 2));
        let (fp, _) = discounts(&h, &lines(), &[coupon("fixed_product", "3")], "EUR", false).unwrap();
        assert_eq!(total(&fp), Decimal::new(1200, 2));
    }

    #[test]
    fn sequential_changes_the_second_coupon() {
        let h = host();
        let both = [coupon("fixed_cart", "10"), coupon("percent", "10")];
        let (off, _) = discounts(&h, &lines(), &both, "EUR", false).unwrap();
        let (on, _) = discounts(&h, &lines(), &both, "EUR", true).unwrap();
        assert_eq!(total(&off), Decimal::new(2508, 2));
        assert_eq!(total(&on), Decimal::new(2408, 2));
    }

    #[test]
    fn discount_never_exceeds_the_line() {
        let h = host();
        let (d, _) = discounts(&h, &lines(), &[coupon("fixed_cart", "500")], "EUR", false).unwrap();
        assert_eq!(total(&d), Decimal::new(15080, 2));
    }
}
