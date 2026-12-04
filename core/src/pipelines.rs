//! The `price` pipeline: base -> rules -> currency_conversion -> rounding ->
//! tax -> display. The core runs its own handler of each stage first, then
//! the plugins registered on that stage in load order. Between stages the
//! core checks the currency invariant: until `currency_conversion` the price
//! is in the base currency, after it in the target currency.

use crate::app::App;
use crate::currency;
use anyhow::{anyhow, bail, Result};
use wprust_types::hooks::PriceContext;
use wprust_types::{Currency, Money};
use serde_json::Value as Json;

pub const PRICE_STAGES: [&str; 6] = ["base", "rules", "currency_conversion", "rounding", "tax", "display"];

/// Product price meta keys read by the core `base` stage (typed `money`).
pub const PRICE_KEY: &str = "price";
pub const SALE_PRICE_KEY: &str = "sale_price";

pub async fn price(app: &App, mut ctx: PriceContext) -> Result<PriceContext> {
    let base = currency::base(app);
    let target = Currency::parse(&ctx.target_currency).map_err(|e| anyhow!("{e}"))?;
    if !currency::list(app).contains(&target) {
        bail!("currency {target} is not enabled");
    }
    if ctx.price.currency() != base {
        bail!("the price pipeline starts in the base currency {base}; got {}", ctx.price.currency());
    }
    for stage in PRICE_STAGES {
        ctx = core_stage(app, stage, ctx).await?;
        let handlers = app.plugins().stage_handlers("price", stage);
        if !handlers.is_empty() {
            let mut doc = serde_json::to_value(&ctx)?;
            for id in handlers {
                let d = doc.clone();
                doc = crate::hooks::blocking(|| {
                    app.plugins().call_sync(&id, "stage", &serde_json::json!({"pipeline": "price", "stage": stage, "ctx": d}))
                })?;
            }
            ctx = serde_json::from_value(doc).map_err(|e| anyhow!("price stage '{stage}' returned an invalid context: {e}"))?;
        }
        let before_conversion = PRICE_STAGES.iter().position(|s| *s == stage) < PRICE_STAGES.iter().position(|s| *s == "currency_conversion");
        let expected = if before_conversion { base } else { target };
        if ctx.price.currency() != expected {
            bail!("after stage '{stage}' the price must be in {expected} but is in {}", ctx.price.currency());
        }
    }
    Ok(ctx)
}

async fn core_stage(app: &App, stage: &str, mut ctx: PriceContext) -> Result<PriceContext> {
    match stage {
        "base" => {
            if ctx.product_id > 0 && ctx.price.is_zero() {
                if let Some(p) = crate::content::get(app, ctx.product_id).await? {
                    let db = crate::content::db_for(app, &p.ptype);
                    let obj = crate::meta::Obj::post(&p.ptype, p.id);
                    let regular = money_meta(crate::meta::get(app, &db, &obj, PRICE_KEY, None).await?);
                    let sale = money_meta(crate::meta::get(app, &db, &obj, SALE_PRICE_KEY, None).await?);
                    if let Some(r) = regular {
                        ctx.regular = Some(r);
                        ctx.price = r;
                    }
                    if let (Some(s), Some(r)) = (sale, regular) {
                        if s.checked_cmp(&r).map(|o| o.is_lt()).unwrap_or(false) && !s.is_negative() {
                            ctx.price = s;
                        }
                    }
                }
            }
            if ctx.regular.is_none() {
                ctx.regular = Some(ctx.price);
            }
            Ok(ctx)
        }
        "currency_conversion" => {
            let target = Currency::parse(&ctx.target_currency).map_err(|e| anyhow!("{e}"))?;
            let r = currency::rate(app, ctx.price.currency(), target)?;
            ctx.price = ctx.price.convert(&r)?;
            if let Some(reg) = ctx.regular {
                ctx.regular = Some(reg.convert(&r)?);
            }
            Ok(ctx)
        }
        // A fixed price in the target currency (currency-switcher) is shown as entered.
        "rounding" if ctx.notes.get("price_fixed").and_then(|v| v.as_bool()).unwrap_or(false) => Ok(ctx),
        "rounding" => {
            ctx.price = currency::round(app, &ctx.price);
            if let Some(reg) = ctx.regular {
                ctx.regular = Some(currency::round(app, &reg));
            }
            Ok(ctx)
        }
        "display" => {
            let shown = crate::hooks::apply_filters(app, "product_price_display", serde_json::to_value(ctx.price)?, &serde_json::json!({"product_id": ctx.product_id})).await?;
            let m: Money = serde_json::from_value(shown)?;
            ctx.display = Some(currency::format(app, &m.times(ctx.quantity)?));
            Ok(ctx)
        }
        _ => Ok(ctx),
    }
}

fn money_meta(v: Json) -> Option<Money> {
    serde_json::from_value(v).ok()
}
