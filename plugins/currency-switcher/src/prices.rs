//! Fixed prices per currency (price.currency_conversion) and psychological endings
//! (price.rounding): "1 234.56 ₴ -> 1 239 ₴", "12.10 € -> 12.99 €".

use wprust_sdk::prelude::*;
use std::str::FromStr;

fn setting(host: &Host, key: &str) -> Json {
    host.setting("currency_switcher", key).unwrap_or(Json::Null)
}

fn money_in(v: &Json, currency: &str) -> Option<Money> {
    let m: Money = serde_json::from_value(v.clone()).ok()?;
    (m.currency().as_str() == currency && !m.is_negative()).then_some(m)
}

/// After the core converted the base price: a fixed price in the target currency wins.
pub fn conversion(host: &Host, mut ctx: PriceContext) -> PResult<PriceContext> {
    if ctx.product_id <= 0 || setting(host, "fixed_prices_enabled").as_bool() == Some(false) {
        return Ok(ctx);
    }
    let target = ctx.target_currency.clone();
    let fixed = host.meta_get("post", ctx.product_id, "fixed_prices")?;
    let entry = &fixed[&target];
    let Some(regular) = money_in(&entry["regular"], &target) else { return Ok(ctx) };
    let sale = money_in(&entry["sale"], &target).filter(|s| s.checked_cmp(&regular).map(|o| o.is_lt()).unwrap_or(false));
    // The shop says whether its sale window is open (price.base notes).
    let sale_window_open = !ctx.notes.get("sale_scheduled_out").and_then(|v| v.as_bool()).unwrap_or(false);
    ctx.regular = Some(regular);
    ctx.price = match sale {
        Some(s) if sale_window_open => s,
        _ => regular,
    };
    ctx.notes.insert("price_fixed".into(), json!(true));
    Ok(ctx)
}

/// `p` moved to the candidate `k*step + ending` by mode (up, down, nearest).
pub fn ending(p: Decimal, step: Decimal, end: Decimal, mode: &str) -> Decimal {
    if step <= Decimal::ZERO || end < Decimal::ZERO || end >= step || p <= Decimal::ZERO {
        return p;
    }
    let k = ((p - end) / step).floor();
    let low = k * step + end;
    let high = low + step;
    let below = if low < Decimal::ZERO { high } else { low };
    let r = match mode {
        "down" => {
            if low <= p && low >= Decimal::ZERO {
                low
            } else {
                below
            }
        }
        "nearest" => {
            if (p - below).abs() <= (high - p).abs() {
                below
            } else {
                high
            }
        }
        _ => {
            if low >= p {
                low
            } else {
                high
            }
        }
    };
    r.normalize()
}

/// After the core rounding: the endings of the target currency.
pub fn rounding(host: &Host, mut ctx: PriceContext) -> PResult<PriceContext> {
    if ctx.notes.get("price_fixed").and_then(|v| v.as_bool()).unwrap_or(false) {
        return Ok(ctx);
    }
    let target = ctx.target_currency.clone();
    let rule = setting(host, "price_endings")[&target].clone();
    if !rule.is_object() {
        return Ok(ctx);
    }
    if setting(host, "endings_apply_to").as_str() != Some("all") {
        let base = host.site().ok().and_then(|s| s["base_currency"].as_str().map(String::from)).unwrap_or_default();
        if base == target {
            return Ok(ctx);
        }
    }
    let d = |k: &str| rule[k].as_str().and_then(|s| Decimal::from_str(s).ok()).or_else(|| rule[k].as_f64().and_then(|f| Decimal::from_str(&f.to_string()).ok()));
    let (Some(step), Some(end)) = (d("step"), d("ending")) else { return Ok(ctx) };
    let mode = rule["mode"].as_str().unwrap_or("up");
    let cur = ctx.price.currency();
    let price = ending(ctx.price.amount(), step, end, mode);
    ctx.price = Money::new(price, cur);
    if let Some(reg) = ctx.regular {
        let r = ending(reg.amount(), step, end, mode);
        // A sale must stay below the regular price: then the regular price keeps its value.
        if r > price {
            ctx.regular = Some(Money::new(r, cur));
        }
    }
    Ok(ctx)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }

    #[test]
    fn endings() {
        assert_eq!(ending(d("1234.56"), d("10"), d("9"), "up").to_string(), "1239");
        assert_eq!(ending(d("12.10"), d("1"), d("0.99"), "up").to_string(), "12.99");
        assert_eq!(ending(d("12.99"), d("1"), d("0.99"), "up").to_string(), "12.99");
        assert_eq!(ending(d("1234.56"), d("10"), d("9"), "down").to_string(), "1229");
        assert_eq!(ending(d("1234.56"), d("10"), d("9"), "nearest").to_string(), "1239");
        assert_eq!(ending(d("5"), d("10"), d("9"), "down").to_string(), "9");
        assert_eq!(ending(d("12.10"), d("1"), d("1.5"), "up").to_string(), "12.10");
    }
}
