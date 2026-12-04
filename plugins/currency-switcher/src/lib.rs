//! currency-switcher: the front switcher of the core currencies (dropdown, links, flags,
//! first-visit detection), rates from the NBU and Privatbank, fixed product prices per
//! currency and psychological endings. A simplified FOX (tasks/specs/currency-switcher.md).
#![forbid(unsafe_code)]

pub mod prices;
pub mod rates;

use wprust_sdk::prelude::*;

#[derive(Default)]
pub struct Plugin;

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Emoji flag of a currency (its first two letters are the ISO country, EUR -> EU).
pub fn flag(code: &str) -> String {
    code.chars().take(2).filter_map(|c| c.is_ascii_uppercase().then(|| char::from_u32(0x1F1E6 + (c as u32 - 'A' as u32))).flatten()).collect()
}

/// Currencies a visitor may choose: enabled, rate really set (core rate_ready), not hidden.
pub fn offered(host: &Host) -> PResult<Vec<Json>> {
    let info = host.call("currency.info", &json!({}))?;
    let hidden: Vec<String> = host.setting("currency_switcher", "hidden_currencies").ok().and_then(|v| v.as_array().cloned()).unwrap_or_default().iter().filter_map(|v| v.as_str().map(|s| s.to_uppercase())).collect();
    Ok(info["currencies"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|c| {
            let code = c["code"].as_str().unwrap_or("");
            let ready = c["is_base"].as_bool().unwrap_or(false) || !c["settings"]["updated"].is_null();
            ready && !hidden.iter().any(|h| h == code)
        })
        .map(|c| {
            let code = c["code"].as_str().unwrap_or("").to_string();
            json!({"code": code, "flag": flag(&code), "symbol": c["settings"]["symbol"], "description": c["settings"]["description"], "rate": c["settings"]["rate"], "is_base": c["is_base"]})
        })
        .collect())
}

fn current(host: &Host, ctx: &Json) -> String {
    ctx["currency"].as_str().filter(|c| c.len() == 3).map(String::from).or_else(|| host.site().ok().and_then(|s| s["base_currency"].as_str().map(String::from))).unwrap_or_default()
}

/// The switcher markup. Links work without JavaScript (?currency=XXX sets the core cookie);
/// the dropdown is a <details> list of the same links.
pub fn switcher_html(host: &Host, view: &str, flags: bool, current_code: &str) -> PResult<String> {
    let list = offered(host)?;
    if list.len() < 2 {
        return Ok(String::new());
    }
    let detect = host.setting("currency_switcher", "detect_on_first_visit").ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default();
    let label = |c: &Json| {
        let code = c["code"].as_str().unwrap_or("");
        match view {
            "flags" => format!("<span class=\"cs-flag\" aria-hidden=\"true\">{}</span><span class=\"screen-reader-text\">{}</span>", c["flag"].as_str().unwrap_or(""), esc(code)),
            _ if flags => format!("<span class=\"cs-flag\" aria-hidden=\"true\">{}</span> <span class=\"cs-code\">{}</span>", c["flag"].as_str().unwrap_or(""), esc(code)),
            _ => format!("<span class=\"cs-code\">{}</span>", esc(code)),
        }
    };
    let items: String = list
        .iter()
        .map(|c| {
            let code = c["code"].as_str().unwrap_or("");
            let cur = code == current_code;
            format!(
                "<li class=\"cs-item{}\"><a href=\"?currency={code}\" rel=\"nofollow\" title=\"{}\"{}>{}</a></li>",
                if cur { " cs-current" } else { "" },
                esc(c["description"].as_str().filter(|d| !d.is_empty()).unwrap_or(code)),
                if cur { " aria-current=\"true\"" } else { "" },
                label(c)
            )
        })
        .collect();
    let classes = format!("currency-switcher cs-{view}{}", if detect == "browser" { " cs-detect-browser" } else { "" });
    Ok(if view == "dropdown" {
        let cur = list.iter().find(|c| c["code"].as_str() == Some(current_code)).cloned().unwrap_or_else(|| list[0].clone());
        format!("<details class=\"{classes}\"><summary aria-label=\"Currency\">{}</summary><ul class=\"cs-list\" role=\"list\">{items}</ul></details>", label(&cur))
    } else {
        format!("<nav class=\"{classes}\" aria-label=\"Currency\"><ul class=\"cs-list\" role=\"list\">{items}</ul></nav>")
    })
}

fn view_setting(host: &Host, given: Option<&str>) -> String {
    given.map(String::from).or_else(|| host.setting("currency_switcher", "switcher_view").ok().and_then(|v| v.as_str().map(String::from))).filter(|v| ["dropdown", "links", "flags"].contains(&v.as_str())).unwrap_or_else(|| "dropdown".into())
}

fn flags_setting(host: &Host, given: Option<bool>) -> bool {
    given.or_else(|| host.setting("currency_switcher", "show_flags").ok().and_then(|v| v.as_bool())).unwrap_or(true)
}

/// Currency rates screen: sources, current rates, preview (dry run) and apply, the log.
fn rates_page(host: &Host, req: AdminPageRequest) -> PResult<AdminPageResponse> {
    let mut notice = None;
    let mut preview = String::new();
    if req.method == "POST" {
        let apply = req.input["action"].as_str() == Some("apply");
        let res = rates::run(host, None, apply, false)?;
        if res.is_empty() {
            notice = Some("No currency takes its rate from the NBU or Privatbank: set rate_sources in Settings > Currency switcher.".into());
        } else {
            notice = Some(if apply { "Rates fetched and applied where they passed the checks.".into() } else { "Dry run: nothing was saved.".into() });
            let rows: String = res.iter().map(|o| format!("<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td><strong>{}</strong> {}</td></tr>", esc(&o.code), esc(&o.source), esc(&o.old_rate), esc(&o.new_rate), esc(&o.change_percent), esc(&o.status), esc(&o.reason))).collect();
            preview = format!("<h2>{}</h2><table class=\"widefat striped\"><thead><tr><th>Currency</th><th>Source</th><th>Current rate</th><th>New rate</th><th>Change, %</th><th>Status</th></tr></thead><tbody>{rows}</tbody></table>", if apply { "Fetched" } else { "Preview" });
        }
    }
    let info = host.call("currency.info", &json!({}))?;
    let src = rates::sources(host);
    let base = info["base"].as_str().unwrap_or("");
    let rows: String = info["currencies"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter(|c| !c["is_base"].as_bool().unwrap_or(false))
        .map(|c| {
            let code = c["code"].as_str().unwrap_or("");
            format!(
                "<tr><td><strong>{}</strong> {}</td><td>{}</td><td>1 {base} = {} {code}</td><td>{}</td><td>{}</td></tr>",
                flag(code),
                esc(code),
                esc(src.get(code).map(String::as_str).unwrap_or("ecb (core)")),
                esc(c["settings"]["rate"].as_str().unwrap_or("")),
                esc(c["settings"]["updated"].as_str().unwrap_or("never")),
                esc(c["settings"]["source"].as_str().unwrap_or(""))
            )
        })
        .collect();
    let log = host.table_select("rate_log", &json!({}), Some("id DESC"), Some(30)).unwrap_or_default();
    let log_rows: String = log.iter().map(|r| format!("<tr><td>{}</td><td>{}</td><td>{}</td><td>{} → {}</td><td>{}</td><td>{}</td></tr>", esc(r["created"].as_str().unwrap_or("")), esc(r["code"].as_str().unwrap_or("")), esc(r["source"].as_str().unwrap_or("")), esc(r["old_rate"].as_str().unwrap_or("")), esc(r["rate"].as_str().unwrap_or("")), esc(r["status"].as_str().unwrap_or("")), esc(r["reason"].as_str().unwrap_or("")))).collect();
    let form = |action: &str, label: &str, primary: bool| format!("<form method=\"post\" style=\"display:inline-block;margin-right:6px\"><input type=\"hidden\" name=\"_wpnonce\" value=\"{}\"><input type=\"hidden\" name=\"action\" value=\"{action}\"><button type=\"submit\" class=\"button{}\">{label}</button></form>", esc(&req.nonce), if primary { " button-primary" } else { "" });
    let html = format!(
        "<p>Rates are units of each currency for 1 {base}. Sources are set per currency in <a href=\"plugin-settings?page=currency-switcher\">Settings &gt; Currency switcher</a> (rate_sources: ecb, nbu, privatbank, manual); the ECB part is fetched by the core.</p>\
         <table class=\"widefat striped\"><thead><tr><th>Currency</th><th>Source</th><th>Rate</th><th>Updated</th><th>Set by</th></tr></thead><tbody>{rows}</tbody></table>\
         <p>{}{}</p>{preview}<h2>Log</h2><table class=\"widefat striped\"><thead><tr><th>Time (UTC)</th><th>Currency</th><th>Source</th><th>Rate</th><th>Status</th><th>Reason</th></tr></thead><tbody>{}</tbody></table>",
        form("preview", "Preview fetch", false),
        form("apply", "Fetch and apply", true),
        if log_rows.is_empty() { "<tr><td colspan=\"6\">—</td></tr>".to_string() } else { log_rows }
    );
    Ok(AdminPageResponse { html, redirect: None, notice })
}

impl wprust_sdk::Plugin for Plugin {
    fn register(&mut self, r: &mut Registrar, _host: &Host) -> PResult<()> {
        r.price_stage("currency_conversion", prices::conversion);
        r.price_stage("rounding", prices::rounding);
        r.cron("fetch_rates", |host| {
            let res = rates::run(host, None, true, true)?;
            Ok(format!("{} currencies: {}", res.len(), res.iter().map(|o| format!("{}={} {}", o.code, o.new_rate, o.status)).collect::<Vec<_>>().join(", ")))
        });
        // New rates: cached pages with old prices go.
        r.action("currency_rates_updated", |host, _doc| host.cache_flush(Some("content")).map(|_| ()));

        r.shortcode("currency_switcher", |host, attrs, _content, ctx| {
            let view = view_setting(host, attrs["view"].as_str());
            switcher_html(host, &view, flags_setting(host, attrs["flags"].as_bool()), &current(host, ctx))
        });
        r.shortcode("current_currency", |host, attrs, _content, ctx| {
            let code = current(host, ctx);
            let list = offered(host)?;
            let c = list.iter().find(|c| c["code"].as_str() == Some(code.as_str())).cloned().unwrap_or(json!({"code": code}));
            let fmt = attrs["format"].as_str().unwrap_or("{code}");
            Ok(fmt.replace("{flag}", c["flag"].as_str().unwrap_or("")).replace("{code}", &code).replace("{symbol}", c["symbol"].as_str().unwrap_or("")).replace("{description}", c["description"].as_str().unwrap_or("")))
        });
        r.template_fn("currency_switcher", |host, _args, kw| {
            let view = view_setting(host, kw["view"].as_str());
            Ok(json!({"html": switcher_html(host, &view, flags_setting(host, kw["flags"].as_bool()), &current(host, &kw["_ctx"]))?}))
        });
        r.template_fn("currencies", |host, _args, kw| {
            let cur = current(host, &kw["_ctx"]);
            Ok(json!(offered(host)?.into_iter().map(|mut c| {
                c["current"] = json!(c["code"].as_str() == Some(cur.as_str()));
                c["url"] = json!(format!("?currency={}", c["code"].as_str().unwrap_or("")));
                c
            }).collect::<Vec<_>>()))
        });

        r.mcp_tool("currency_switcher.rates_fetch", |host, input, _| {
            let codes: Option<Vec<String>> = input["codes"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect());
            let res = rates::run(host, codes.as_deref(), input["apply"].as_bool().unwrap_or(false), false)?;
            Ok(json!({"results": res.iter().map(|o| o.json()).collect::<Vec<_>>()}))
        });
        r.mcp_tool("currency_switcher.rate_log", |host, input, _| {
            let filter = match input["code"].as_str() {
                Some(c) => json!({"code": c}),
                None => json!({}),
            };
            let rows = host.table_select("rate_log", &filter, Some("id DESC"), Some(input["limit"].as_u64().unwrap_or(20).clamp(1, 100) as u32))?;
            Ok(json!({"entries": rows.iter().map(|r| json!({"code": r["code"], "source": r["source"], "old_rate": r["old_rate"], "rate": r["rate"], "status": r["status"], "reason": r["reason"], "created": r["created"]})).collect::<Vec<_>>()}))
        });
        r.mcp_tool("currency_switcher.fixed_prices_set", |host, input, _| {
            let id = input["id"].as_i64().unwrap_or(0);
            let code = input["currency"].as_str().unwrap_or("").to_string();
            let info = host.call("currency.info", &json!({}))?;
            if info["base"].as_str() == Some(code.as_str()) || !info["currencies"].as_array().map(|l| l.iter().any(|c| c["code"].as_str() == Some(code.as_str()))).unwrap_or(false) {
                return Err(format!("{code} is the base currency or not enabled"));
            }
            let post = host.post_get(id)?.ok_or("product not found")?;
            if !["product", "product_variation"].contains(&post["type"].as_str().unwrap_or("")) {
                return Err("not a product".into());
            }
            let mut fp = host.meta_get("post", id, "fixed_prices")?;
            if !fp.is_object() {
                fp = json!({});
            }
            match input["regular"].as_str() {
                None => {
                    if let Some(o) = fp.as_object_mut() {
                        o.remove(&code);
                    }
                }
                Some(reg) => {
                    let mut e = json!({"regular": {"amount": reg, "currency": code}});
                    if let Some(s) = input["sale"].as_str() {
                        let (rs, ss): (f64, f64) = (reg.parse().unwrap_or(0.0), s.parse().unwrap_or(0.0));
                        if ss >= rs {
                            return Err("the sale price must be lower than the regular price".into());
                        }
                        e["sale"] = json!({"amount": s, "currency": code});
                    }
                    fp[&code] = e;
                }
            }
            host.meta_set("post", id, "fixed_prices", &fp)?;
            let prices: serde_json::Map<String, Json> = fp.as_object().cloned().unwrap_or_default().into_iter().map(|(k, v)| (k, json!({"regular": v["regular"]["amount"], "sale": v["sale"]["amount"].as_str().unwrap_or("")}))).collect();
            Ok(json!({"id": id, "prices": prices}))
        });
        r.mcp_tool("catalog.currencies", |host, _input, _| {
            let info = host.call("currency.info", &json!({}))?;
            Ok(json!({"base": info["base"], "currencies": offered(host)?.iter().map(|c| json!({"code": c["code"], "symbol": c["symbol"], "description": c["description"], "rate": c["rate"]})).collect::<Vec<_>>()}))
        });
        r.mcp_tool("catalog.prices", |host, input, _| {
            let code = input["currency"].as_str().unwrap_or("");
            if !offered(host)?.iter().any(|c| c["code"].as_str() == Some(code)) {
                return Err(format!("currency {code} is not offered"));
            }
            let base = host.site()?["base_currency"].as_str().unwrap_or("EUR").to_string();
            let cur = Currency::parse(&base).map_err(|e| e.to_string())?;
            let mut items = Vec::new();
            for id in input["ids"].as_array().cloned().unwrap_or_default().iter().filter_map(|v| v.as_i64()).take(20) {
                let p = host.post_get(id)?;
                if p.as_ref().map(|p| p["type"].as_str() != Some("product") || p["status"].as_str() != Some("publish")).unwrap_or(true) {
                    continue;
                }
                let r = host.price(&PriceContext { product_id: id, quantity: 1, price: Money::zero(cur), regular: None, target_currency: code.into(), display: None, notes: Default::default(), user_id: None })?;
                items.push(json!({"id": id, "price": r.price.amount().to_string(), "regular": r.regular.map(|g| g.amount().to_string()).unwrap_or_default(), "currency": code, "display": r.display.unwrap_or_default()}));
            }
            Ok(json!({"items": items}))
        });
        r.admin_page(
            AdminPage { id: "currency-rates".into(), title: "Currency rates".into(), menu_title: "Currency rates".into(), parent: Some("options-general".into()), capability: "manage_currencies".into(), icon: None, position: None },
            rates_page,
        );
        Ok(())
    }
}

wprust_sdk::export_plugin!(Plugin);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags() {
        assert_eq!(flag("UAH"), "🇺🇦");
        assert_eq!(flag("EUR"), "🇪🇺");
        assert_eq!(flag("usd"), "");
    }
}
