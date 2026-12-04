//! Currencies (constitution 7.9). One currency by default; with two or more
//! the admin gets a currencies page modelled on WOOCS (FOX Currency Switcher).

use crate::app::App;
use anyhow::{anyhow, bail, Result};
use wprust_types::{Currency, CurrencyFormat, Decimal, ExchangeRate, Money, Rounding, SymbolPosition};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};
use std::str::FromStr;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CurrencySettings {
    /// Units of this currency for one unit of the base currency.
    #[serde(default = "one")]
    pub rate: String,
    #[serde(default)]
    pub symbol: String,
    #[serde(default)]
    pub position: SymbolPosition,
    #[serde(default = "two")]
    pub decimals: u32,
    #[serde(default = "comma")]
    pub thousand_sep: String,
    #[serde(default = "dot")]
    pub decimal_sep: String,
    #[serde(default)]
    pub rounding: Rounding,
    /// Optional rounding step ("0.05", "1", "10").
    #[serde(default)]
    pub round_step: Option<String>,
    /// Interest added on top of the fetched rate, in percent (WOOCS "rate +").
    #[serde(default)]
    pub rate_plus_percent: Option<String>,
    /// FOX "rate +": "0.15" adds an amount to the rate, "2%" adds a percent of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate_plus: Option<String>,
    /// Where the rate comes from: "ecb" (the core job), "manual", or "plugin:<id>" (a rate-source plugin).
    #[serde(default = "ecb")]
    pub source: String,
    #[serde(default = "yes")]
    pub auto_update: bool,
    /// Countries (ISO 3166 alpha-2) for which this currency is the default.
    #[serde(default)]
    pub geo: Vec<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub updated: Option<String>,
}
fn one() -> String {
    "1".into()
}
fn two() -> u32 {
    2
}
fn comma() -> String {
    ",".into()
}
fn dot() -> String {
    ".".into()
}
fn yes() -> bool {
    true
}
fn ecb() -> String {
    "ecb".into()
}

impl CurrencySettings {
    pub fn defaults(c: Currency) -> Self {
        let f = CurrencyFormat::default_for(c);
        CurrencySettings {
            rate: "1".into(),
            symbol: f.symbol,
            position: f.position,
            decimals: f.decimals,
            thousand_sep: f.thousand_sep,
            decimal_sep: f.decimal_sep,
            rounding: Rounding::HalfUp,
            round_step: None,
            rate_plus_percent: None,
            rate_plus: None,
            source: ecb(),
            auto_update: true,
            geo: vec![],
            description: String::new(),
            updated: None,
        }
    }
    pub fn format(&self) -> CurrencyFormat {
        CurrencyFormat {
            symbol: self.symbol.clone(),
            position: self.position,
            decimals: self.decimals,
            thousand_sep: self.thousand_sep.clone(),
            decimal_sep: self.decimal_sep.clone(),
        }
    }
}

pub fn base(app: &App) -> Currency {
    Currency::parse(&app.cfg().currencies.base).unwrap_or_else(|_| Currency::parse("EUR").expect("EUR"))
}

pub fn list(app: &App) -> Vec<Currency> {
    app.cfg().currencies.list.iter().filter_map(|c| Currency::parse(c).ok()).collect()
}

pub fn multi(app: &App) -> bool {
    app.cfg().currencies.list.len() > 1
}

pub fn settings_of(app: &App, c: Currency) -> CurrencySettings {
    let all = app.settings.get(&app.reg, "currencies", "settings");
    let mut s = all
        .get(c.as_str())
        .and_then(|v| serde_json::from_value::<CurrencySettings>(v.clone()).ok())
        .unwrap_or_else(|| CurrencySettings::defaults(c));
    if c == base(app) {
        s.rate = "1".into();
    }
    s
}

pub async fn save_settings(app: &App, c: Currency, s: &CurrencySettings) -> Result<()> {
    Decimal::from_str(&s.rate).map_err(|_| anyhow!("rate of {c} is not a decimal number"))?;
    if let Some(step) = &s.round_step {
        if !step.is_empty() {
            Decimal::from_str(step).map_err(|_| anyhow!("rounding step of {c} is not a decimal number"))?;
        }
    }
    let mut all = app.settings.get(&app.reg, "currencies", "settings");
    if !all.is_object() {
        all = json!({});
    }
    // Every saved rate (by hand or from the ECB) is stamped: an unstamped rate was never set.
    let mut s = s.clone();
    s.updated = Some(crate::util::now());
    all[c.as_str()] = serde_json::to_value(&s)?;
    app.settings.set(app.db(), &app.reg, "currencies", "settings", &all).await?;
    Ok(())
}

fn rate_of(app: &App, c: Currency) -> Result<Decimal> {
    let s = settings_of(app, c);
    let mut r = Decimal::from_str(&s.rate).map_err(|_| anyhow!("rate of {c} is invalid"))?;
    if let Some(p) = s.rate_plus_percent.as_ref().and_then(|p| Decimal::from_str(p).ok()) {
        r += r * p / Decimal::from(100);
    }
    if let Some(plus) = s.rate_plus.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
        match plus.strip_suffix('%') {
            Some(pc) => {
                if let Ok(p) = Decimal::from_str(pc.trim()) {
                    r += r * p / Decimal::from(100);
                }
            }
            None => {
                if let Ok(a) = Decimal::from_str(plus) {
                    r += a;
                }
            }
        }
    }
    if r.is_zero() {
        bail!("rate of {c} is zero");
    }
    Ok(r)
}

/// Explicit exchange rate between two enabled currencies (through the base).
pub fn rate(app: &App, from: Currency, to: Currency) -> Result<ExchangeRate> {
    let l = list(app);
    for c in [from, to] {
        if !l.contains(&c) {
            bail!("currency {c} is not enabled in system.json");
        }
    }
    let r = if from == to { Decimal::ONE } else { rate_of(app, to)? / rate_of(app, from)? };
    Ok(ExchangeRate { from, to, rate: r })
}

pub fn format(app: &App, m: &Money) -> String {
    m.format(&settings_of(app, m.currency()).format())
}

pub fn round(app: &App, m: &Money) -> Money {
    let s = settings_of(app, m.currency());
    match s.round_step.as_ref().and_then(|x| Decimal::from_str(x).ok()) {
        Some(step) if !step.is_zero() => m.round_to_step(step, s.rounding),
        _ => m.round(s.decimals, s.rounding),
    }
}

/// Currency chosen by the visitor (?currency=XXX or cookie), else the base.
/// A currency can be offered to visitors only when its rate was really set (ECB or by hand);
/// otherwise the default rate 1 would show wrong prices (e.g. UAH, which the ECB does not publish).
pub fn rate_ready(app: &App, c: Currency) -> bool {
    c == base(app) || settings_of(app, c).updated.is_some()
}

pub fn current(app: &App, query: Option<&str>, cookie: Option<&str>) -> Currency {
    for c in [query, cookie].into_iter().flatten() {
        if let Ok(cur) = Currency::parse(&c.to_uppercase()) {
            if list(app).contains(&cur) && rate_ready(app, cur) {
                return cur;
            }
        }
    }
    base(app)
}

/// Fetches rates from the European Central Bank (no key needed) and stores
/// them for currencies with auto update. Runs from the scheduler.
pub async fn refresh_rates(app: &App) -> Result<String> {
    if !multi(app) {
        return Ok("one currency, nothing to update".into());
    }
    let xml = app.http.get("https://www.ecb.europa.eu/stats/eurofxref/eurofxref-daily.xml").send().await?.text().await?;
    let re = regex::Regex::new(r#"currency=['"]([A-Z]{3})['"]\s+rate=['"]([0-9.]+)['"]"#).unwrap();
    let mut eur: std::collections::HashMap<String, Decimal> = re
        .captures_iter(&xml)
        .filter_map(|c| Some((c[1].to_string(), Decimal::from_str(&c[2]).ok()?)))
        .collect();
    eur.insert("EUR".into(), Decimal::ONE);
    let b = base(app);
    let base_eur = *eur.get(b.as_str()).ok_or_else(|| anyhow!("ECB has no rate for the base currency {b}"))?;
    let mut updated = Vec::new();
    let mut missing = Vec::new();
    for c in list(app) {
        if c == b {
            continue;
        }
        let mut s = settings_of(app, c);
        // Currencies fed by a rate-source plugin (NBU, Privatbank...) or by hand are not touched.
        if !s.auto_update || s.source != "ecb" {
            continue;
        }
        if let Some(x) = eur.get(c.as_str()) {
            s.rate = (*x / base_eur).round_dp(6).normalize().to_string();
            s.updated = Some(crate::util::now());
            save_settings(app, c, &s).await?;
            updated.push(format!("{c}={}", s.rate));
        } else {
            missing.push(c.as_str().to_string());
        }
    }
    if !updated.is_empty() {
        let codes: Vec<String> = updated.iter().map(|u| u.split('=').next().unwrap_or("").to_string()).collect();
        let _ = crate::hooks::do_action(app, "currency_rates_updated", &json!({"codes": codes, "source": "ecb"})).await;
    }
    let mut msg = if updated.is_empty() { "no auto-updated currencies".to_string() } else { format!("updated {}", updated.join(", ")) };
    if !missing.is_empty() {
        let text = format!("the ECB publishes no rate for {}: set it by hand in Currencies (until then the currency is not offered to visitors)", missing.join(", "));
        app.log("warn", "currency", &text);
        msg.push_str(&format!("; {text}"));
    }
    Ok(msg)
}

pub fn info(app: &App) -> Json {
    let b = base(app);
    json!({
        "base": b.as_str(),
        "multi": multi(app),
        "currencies": list(app).iter().map(|c| {
            let s = settings_of(app, *c);
            json!({"code": c.as_str(), "is_base": *c == b, "settings": s})
        }).collect::<Vec<_>>()
    })
}
