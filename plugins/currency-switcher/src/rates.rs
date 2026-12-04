//! Exchange rates from the National Bank of Ukraine and Privatbank (UAH-based lists),
//! guarded by a floor/ceiling and a maximum jump, written through the core
//! (`currency.set_rate`) and logged in the `rate_log` table.

use wprust_sdk::prelude::*;
use std::collections::HashMap;
use std::str::FromStr;

pub const NBU_URL: &str = "https://bank.gov.ua/NBUStatService/v1/statdirectory/exchange?json";
pub const PRIVAT_URL: &str = "https://api.privatbank.ua/p24api/pubinfo?json&exchange&coursid=5";

fn setting(host: &Host, key: &str) -> Json {
    host.setting("currency_switcher", key).unwrap_or(Json::Null)
}

/// UAH for one unit of each currency, from the NBU JSON `[{cc, rate}]`.
pub fn parse_nbu(body: &str) -> PResult<HashMap<String, Decimal>> {
    let v: Json = serde_json::from_str(body).map_err(|e| format!("NBU answer is not JSON: {e}"))?;
    let mut m = HashMap::new();
    for row in v.as_array().ok_or("NBU answer is not a list")? {
        let (Some(cc), Some(rate)) = (row["cc"].as_str(), row["rate"].as_f64().map(|r| r.to_string()).or_else(|| row["rate"].as_str().map(String::from))) else { continue };
        if let Ok(d) = Decimal::from_str(&rate) {
            if d > Decimal::ZERO {
                m.insert(cc.to_uppercase(), d);
            }
        }
    }
    m.insert("UAH".into(), Decimal::ONE);
    Ok(m)
}

/// UAH for one unit, from Privatbank `[{ccy, base_ccy: "UAH", buy, sale}]` (buy, sale or their middle).
pub fn parse_privatbank(body: &str, kind: &str) -> PResult<HashMap<String, Decimal>> {
    let v: Json = serde_json::from_str(body).map_err(|e| format!("Privatbank answer is not JSON: {e}"))?;
    let mut m = HashMap::new();
    for row in v.as_array().ok_or("Privatbank answer is not a list")? {
        if row["base_ccy"].as_str() != Some("UAH") {
            continue;
        }
        let num = |k: &str| row[k].as_str().and_then(|s| Decimal::from_str(s).ok());
        let (Some(ccy), Some(buy), Some(sale)) = (row["ccy"].as_str(), num("buy"), num("sale")) else { continue };
        let r = match kind {
            "buy" => buy,
            "mid" => (buy + sale) / Decimal::from(2),
            _ => sale,
        };
        if r > Decimal::ZERO {
            m.insert(ccy.to_uppercase(), r);
        }
    }
    m.insert("UAH".into(), Decimal::ONE);
    Ok(m)
}

/// Units of `code` for one unit of `base`, through UAH.
pub fn cross(uah_per: &HashMap<String, Decimal>, base: &str, code: &str) -> Option<Decimal> {
    let b = uah_per.get(base)?;
    let c = uah_per.get(code)?;
    if c.is_zero() {
        return None;
    }
    Some((*b / *c).round_dp(6).normalize())
}

#[derive(Debug, Clone)]
pub struct Outcome {
    pub code: String,
    pub source: String,
    pub old_rate: String,
    pub new_rate: String,
    pub change_percent: String,
    pub status: String,
    pub reason: String,
}

impl Outcome {
    pub fn json(&self) -> Json {
        json!({"code": self.code, "source": self.source, "old_rate": self.old_rate, "new_rate": self.new_rate, "change_percent": self.change_percent, "status": self.status, "reason": self.reason})
    }
}

/// Checks a fetched rate: floor, ceiling and the maximum jump from the current rate.
pub fn guard(new: Decimal, old: Option<Decimal>, floor: Option<Decimal>, ceiling: Option<Decimal>, max_jump: Decimal) -> (Decimal, Result<(), String>, Option<Decimal>) {
    let mut r = new;
    if let Some(f) = floor {
        if r < f {
            r = f;
        }
    }
    if let Some(c) = ceiling {
        if r > c {
            r = c;
        }
    }
    let change = old.filter(|o| !o.is_zero() && *o != Decimal::ONE).map(|o| ((r - o) / o * Decimal::from(100)).round_dp(2));
    if let Some(ch) = change {
        if max_jump > Decimal::ZERO && ch.abs() > max_jump {
            return (r, Err(format!("the rate changed by {ch}% (more than {max_jump}%): kept the old one")), change);
        }
    }
    (r, Ok(()), change)
}

fn map_setting(host: &Host, key: &str) -> HashMap<String, Decimal> {
    setting(host, key).as_object().map(|o| o.iter().filter_map(|(k, v)| Some((k.to_uppercase(), Decimal::from_str(v.as_str()?).ok()?))).collect()).unwrap_or_default()
}

pub fn sources(host: &Host) -> HashMap<String, String> {
    setting(host, "rate_sources").as_object().map(|o| o.iter().filter_map(|(k, v)| Some((k.to_uppercase(), v.as_str()?.to_lowercase()))).collect()).unwrap_or_default()
}

/// Minutes since 2000 of "YYYY-MM-DD HH:MM:SS" (enough to compare ages).
pub fn minutes(dt: &str) -> Option<i64> {
    let n = |a: usize, b: usize| dt.get(a..b)?.parse::<i64>().ok();
    let (y, mo, d, h, mi) = (n(0, 4)?, n(5, 7)?, n(8, 10)?, n(11, 13)?, n(14, 16)?);
    // Days from civil (Howard Hinnant), relative to 2000-03-01.
    let (y2, m2) = if mo <= 2 { (y - 1, mo + 9) } else { (y, mo - 3) };
    let days = 365 * (y2 - 2000) + (y2 - 2000).div_euclid(4) - (y2 - 2000).div_euclid(100) + (y2 - 2000).div_euclid(400) + (153 * m2 + 2) / 5 + d - 1;
    Some(days * 1440 + h * 60 + mi)
}

/// Fetches and (with `apply`) stores the rates of currencies whose source is nbu or privatbank.
/// `due_only`: the hourly job skips currencies updated less than `update_every_hours` ago.
pub fn run(host: &Host, codes: Option<&[String]>, apply: bool, due_only: bool) -> PResult<Vec<Outcome>> {
    let info = host.call("currency.info", &json!({}))?;
    let base = info["base"].as_str().unwrap_or("EUR").to_string();
    let src = sources(host);
    let floors = map_setting(host, "rate_floor");
    let ceilings = map_setting(host, "rate_ceiling");
    let max_jump = setting(host, "max_jump_percent").as_str().and_then(|s| Decimal::from_str(s).ok()).unwrap_or_else(|| Decimal::from(10));
    let every = setting(host, "update_every_hours").as_i64().unwrap_or(6).clamp(1, 168);
    let kind = setting(host, "privatbank_kind").as_str().unwrap_or("sale").to_string();
    let now = host.call("site.now", &json!({})).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default();
    let mut lists: HashMap<String, PResult<HashMap<String, Decimal>>> = HashMap::new();
    let mut out = Vec::new();
    for c in info["currencies"].as_array().cloned().unwrap_or_default() {
        let code = c["code"].as_str().unwrap_or("").to_string();
        if c["is_base"].as_bool().unwrap_or(false) || codes.map(|l| !l.contains(&code)).unwrap_or(false) {
            continue;
        }
        let source = src.get(&code).cloned().unwrap_or_else(|| "ecb".into());
        if source != "nbu" && source != "privatbank" {
            continue;
        }
        let s = &c["settings"];
        let old = s["rate"].as_str().and_then(|r| Decimal::from_str(r).ok()).filter(|_| !s["updated"].is_null());
        if due_only {
            if let (Some(u), Some(n)) = (s["updated"].as_str().and_then(minutes), minutes(&now)) {
                if s["source"].as_str().map(|x| x.starts_with("plugin:")).unwrap_or(false) && n - u < every * 60 {
                    continue;
                }
            }
        }
        let list = lists.entry(source.clone()).or_insert_with(|| {
            let url = if source == "nbu" { NBU_URL } else { PRIVAT_URL };
            let r = host.http("GET", url, &json!({"accept": "application/json"}), None)?;
            if r.status != 200 {
                return Err(format!("HTTP {}", r.status));
            }
            if source == "nbu" {
                parse_nbu(&r.body)
            } else {
                parse_privatbank(&r.body, &kind)
            }
        });
        let mut o = Outcome { code: code.clone(), source: source.clone(), old_rate: old.map(|d| d.to_string()).unwrap_or_default(), new_rate: String::new(), change_percent: String::new(), status: "ok".into(), reason: String::new() };
        match list {
            Err(e) => {
                o.status = "failed".into();
                o.reason = format!("{source}: {e}");
            }
            Ok(l) => match cross(l, &base, &code) {
                None => {
                    o.status = "failed".into();
                    o.reason = format!("{source} publishes no rate for {} or {code}", base);
                }
                Some(new) => {
                    let (r, verdict, change) = guard(new, old, floors.get(&code).copied(), ceilings.get(&code).copied(), max_jump);
                    o.new_rate = r.to_string();
                    o.change_percent = change.map(|c| c.to_string()).unwrap_or_default();
                    if let Err(why) = verdict {
                        o.status = "rejected".into();
                        o.reason = why;
                    } else if apply {
                        host.call("currency.set_rate", &json!({"code": code, "rate": o.new_rate}))?;
                    }
                }
            },
        }
        if apply {
            let row = json!({"code": o.code, "source": o.source, "old_rate": o.old_rate, "rate": o.new_rate, "status": o.status, "reason": o.reason.chars().take(200).collect::<String>(), "created": now});
            if let Err(e) = host.table_insert("rate_log", &row) {
                host.warn(&format!("rate log: {e}"));
            }
            if o.status != "ok" {
                host.warn(&format!("rate of {}: {} ({})", o.code, o.status, o.reason));
            }
        }
        out.push(o);
    }
    let applied: Vec<String> = out.iter().filter(|o| o.status == "ok").map(|o| o.code.clone()).collect();
    if apply && !applied.is_empty() {
        host.do_action("currency_rates_updated", &json!({"codes": applied, "source": "currency-switcher"}))?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nbu_cross_rates() {
        let l = parse_nbu(r#"[{"cc":"EUR","rate":44.10},{"cc":"USD","rate":41.50}]"#).unwrap();
        assert_eq!(cross(&l, "EUR", "UAH").unwrap().to_string(), "44.1");
        assert_eq!(cross(&l, "EUR", "USD").unwrap().to_string(), "1.062651");
        assert!(cross(&l, "EUR", "PLN").is_none());
    }

    #[test]
    fn privatbank_kinds() {
        let body = r#"[{"ccy":"EUR","base_ccy":"UAH","buy":"44.00","sale":"45.00"},{"ccy":"USD","base_ccy":"UAH","buy":"41.00","sale":"42.00"}]"#;
        assert_eq!(cross(&parse_privatbank(body, "sale").unwrap(), "EUR", "UAH").unwrap().to_string(), "45");
        assert_eq!(cross(&parse_privatbank(body, "mid").unwrap(), "EUR", "UAH").unwrap().to_string(), "44.5");
    }

    #[test]
    fn jump_is_rejected() {
        let d = |s: &str| Decimal::from_str(s).unwrap();
        let (_, v, ch) = guard(d("57.33"), Some(d("44.1")), None, None, d("10"));
        assert!(v.is_err());
        assert_eq!(ch.unwrap(), d("30"));
        let (r, v, _) = guard(d("39"), Some(d("44.1")), Some(d("40")), None, d("10"));
        assert_eq!(r.to_string(), "40");
        assert!(v.is_ok());
    }

    #[test]
    fn minutes_compare() {
        assert_eq!(minutes("2026-10-27 06:00:00").unwrap() - minutes("2026-10-27 00:00:00").unwrap(), 360);
        assert_eq!(minutes("2026-03-01 00:00:00").unwrap() - minutes("2026-02-28 00:00:00").unwrap(), 1440);
        assert_eq!(minutes("2027-01-01 00:00:00").unwrap() - minutes("2026-12-31 23:00:00").unwrap(), 60);
    }
}
