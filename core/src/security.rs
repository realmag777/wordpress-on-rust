//! Security gate of the core (constitution, section 18): input validation by
//! declared schemas, the security journal, rate limits, login throttling,
//! the outgoing HTTP allowlist (SSRF), the HTML sanitizer and the security
//! headers.

use crate::app::App;
use anyhow::{anyhow, bail, Result};
use wprust_data::SqlValue;
use serde_json::{json, Map, Value as Json};
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::Instant;

/// Strings longer than this are refused unless the schema allows more.
pub const DEFAULT_MAX_STRING: usize = 65_536;

// ---------------------------------------------------------------------------
// Security journal (law 11)
// ---------------------------------------------------------------------------

pub fn event(app: &App, kind: &str, ip: &str, user_id: Option<i64>, detail: &str) {
    tracing::warn!(target: "wprust::security", "{kind} ip={ip} user={user_id:?} {detail}");
    let db = app.db().clone();
    let (k, i, d) = (kind.to_string(), ip.to_string(), detail.chars().take(2000).collect::<String>());
    app.rt.spawn(async move {
        let _ = db
            .execute(
                "INSERT INTO bs_security_log (ts, event, ip, user_id, detail) VALUES (?, ?, ?, ?, ?)",
                &[SqlValue::DateTime(crate::util::now()), k.into(), i.into(), user_id.into(), d.into()],
            )
            .await;
    });
}

pub async fn cleanup(app: &App) -> Result<u64> {
    let keep = app.cfg().security.log_keep_days;
    let r = app.db().execute("DELETE FROM bs_security_log WHERE ts < ?", &[SqlValue::DateTime(crate::util::now_minus_days(keep))]).await?;
    Ok(r.rows_affected)
}

// ---------------------------------------------------------------------------
// Input validation (law 1)
// ---------------------------------------------------------------------------

/// Converts string values (query strings, forms) to the types the schema asks for.
fn coerce(schema: &Json, v: Json) -> Json {
    let ty = schema.get("type").and_then(|t| t.as_str()).unwrap_or("");
    match (ty, v) {
        ("integer", Json::String(s)) => s.trim().parse::<i64>().map(Json::from).unwrap_or(Json::String(s)),
        ("number", Json::String(s)) => s.trim().parse::<f64>().ok().and_then(serde_json::Number::from_f64).map(Json::Number).unwrap_or(Json::String(s)),
        ("boolean", Json::String(s)) => match s.as_str() {
            "1" | "true" | "on" | "yes" => Json::Bool(true),
            "0" | "false" | "off" | "no" | "" => Json::Bool(false),
            _ => Json::String(s),
        },
        ("array", Json::String(s)) => Json::Array(vec![coerce(schema.get("items").unwrap_or(&Json::Null), Json::String(s))]),
        ("array", Json::Array(a)) => {
            let item = schema.get("items").cloned().unwrap_or(Json::Null);
            Json::Array(a.into_iter().map(|x| coerce(&item, x)).collect())
        }
        ("object", Json::Object(o)) => Json::Object(strip_and_coerce(schema, o)),
        (_, v) => v,
    }
}

/// Removes fields the schema does not describe (unless additionalProperties is
/// true or a schema) and coerces the rest.
fn strip_and_coerce(schema: &Json, o: Map<String, Json>) -> Map<String, Json> {
    let props = schema.get("properties").and_then(|p| p.as_object());
    let additional = schema.get("additionalProperties");
    // An object without declared properties is free-form (e.g. "meta" of a post): it is kept
    // unless additionalProperties is false. Public outputs may not use such objects (order.rs).
    let keep_unknown = matches!(additional, Some(Json::Bool(true))) || matches!(additional, Some(Json::Object(_))) || (props.is_none() && additional.is_none());
    let mut out = Map::new();
    for (k, v) in o {
        match props.and_then(|p| p.get(&k)) {
            Some(ps) => {
                out.insert(k, coerce(ps, v));
            }
            None if keep_unknown => {
                let s = additional.cloned().unwrap_or(Json::Null);
                out.insert(k, if s.is_object() { coerce(&s, v) } else { v });
            }
            None => {}
        }
    }
    out
}

fn check_lengths(schema: &Json, v: &Json, path: &str) -> Result<()> {
    match v {
        Json::String(s) => {
            let max = schema.get("maxLength").and_then(|m| m.as_u64()).map(|m| m as usize).unwrap_or(DEFAULT_MAX_STRING);
            if s.chars().count() > max {
                bail!("field '{path}' is longer than {max} characters");
            }
        }
        Json::Array(a) => {
            let item = schema.get("items").cloned().unwrap_or(Json::Null);
            for (i, x) in a.iter().enumerate() {
                check_lengths(&item, x, &format!("{path}[{i}]"))?;
            }
        }
        Json::Object(o) => {
            for (k, x) in o {
                let s = schema.get("properties").and_then(|p| p.get(k)).cloned().or_else(|| schema.get("additionalProperties").cloned()).unwrap_or(Json::Null);
                check_lengths(&s, x, &if path.is_empty() { k.clone() } else { format!("{path}.{k}") })?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// Parses `raw` against the declared schema: unknown fields are dropped,
/// strings are coerced to declared types, then the result is validated.
pub fn validate_input(schema: &Json, raw: Json) -> Result<Json> {
    let v = coerce(schema, raw);
    check_lengths(schema, &v, "")?;
    let validator = jsonschema::validator_for(schema).map_err(|e| anyhow!("invalid input schema: {e}"))?;
    let errors: Vec<String> = validator.iter_errors(&v).take(5).map(|e| format!("{} ({})", e, e.instance_path())).collect();
    if !errors.is_empty() {
        bail!("invalid input: {}", errors.join("; "));
    }
    Ok(v)
}

/// Query string / urlencoded form to JSON (repeated keys and "a[]" become arrays).
pub fn form_to_json(pairs: &[(String, String)]) -> Json {
    let mut m: Map<String, Json> = Map::new();
    for (k, v) in pairs {
        let (key, is_arr) = match k.strip_suffix("[]") {
            Some(b) => (b.to_string(), true),
            None => (k.clone(), false),
        };
        match m.get_mut(&key) {
            Some(Json::Array(a)) => a.push(Json::String(v.clone())),
            Some(existing) => {
                let prev = existing.take();
                *existing = Json::Array(vec![prev, Json::String(v.clone())]);
            }
            None => {
                m.insert(key, if is_arr { Json::Array(vec![Json::String(v.clone())]) } else { Json::String(v.clone()) });
            }
        }
    }
    Json::Object(m)
}

// ---------------------------------------------------------------------------
// Rate limits (law 9)
// ---------------------------------------------------------------------------

#[derive(Default)]
pub struct RateLimiter {
    buckets: Mutex<HashMap<(String, String), (Instant, u32)>>,
}

impl RateLimiter {
    /// Fixed one-minute window per (bucket, client). Returns false when over the limit.
    pub fn allow(&self, bucket: &str, client: &str, per_minute: u32) -> bool {
        let Ok(mut b) = self.buckets.lock() else { return true };
        if b.len() > 50_000 {
            b.retain(|_, (t, _)| t.elapsed().as_secs() < 60);
        }
        let e = b.entry((bucket.to_string(), client.to_string())).or_insert((Instant::now(), 0));
        if e.0.elapsed().as_secs() >= 60 {
            *e = (Instant::now(), 0);
        }
        e.1 += 1;
        e.1 <= per_minute
    }
}

pub fn limiter() -> &'static RateLimiter {
    static L: std::sync::OnceLock<RateLimiter> = std::sync::OnceLock::new();
    L.get_or_init(RateLimiter::default)
}

// ---------------------------------------------------------------------------
// Login throttling (law 8)
// ---------------------------------------------------------------------------

fn fail_keys(ip: &str, login: &str) -> [String; 2] {
    [format!("loginfail:ip:{ip}"), format!("loginfail:user:{}", login.to_lowercase())]
}

/// Err when the address or the account is locked out.
pub async fn login_allowed(app: &App, ip: &str, login: &str) -> Result<()> {
    let max = app.cfg().security.login_max_attempts as i64;
    for k in fail_keys(ip, login) {
        if let Some(v) = crate::transients::get(app.db(), &k).await? {
            if v.get("count").and_then(|c| c.as_i64()).unwrap_or(0) >= max {
                let mins = app.cfg().security.login_lockout_minutes;
                bail!("<strong>Error:</strong> Too many failed login attempts. Please try again in {mins} minutes.");
            }
        }
    }
    Ok(())
}

pub async fn login_failed(app: &App, ip: &str, login: &str) -> Result<()> {
    let sec = app.cfg().security.clone();
    for k in fail_keys(ip, login) {
        let count = crate::transients::get(app.db(), &k).await?.and_then(|v| v.get("count").and_then(|c| c.as_i64())).unwrap_or(0) + 1;
        let ttl = if count >= sec.login_max_attempts as i64 { sec.login_lockout_minutes } else { sec.login_window_minutes } * 60;
        crate::transients::set(app.db(), "core", &k, &json!({"count": count}), ttl as u64).await?;
        if count == sec.login_max_attempts as i64 {
            event(app, "login_lockout", ip, None, &format!("key {k}"));
        }
    }
    event(app, "login_failed", ip, None, &format!("login '{}'", login.chars().take(60).collect::<String>()));
    // Slow down brute force a little on every failure.
    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    Ok(())
}

pub async fn login_succeeded(app: &App, ip: &str, login: &str) -> Result<()> {
    for k in fail_keys(ip, login) {
        crate::transients::delete(app.db(), &k).await?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Outgoing HTTP allowlist and SSRF protection (law 6)
// ---------------------------------------------------------------------------

fn host_allowed(list: &[String], host: &str, port: Option<u16>) -> bool {
    let host = host.to_ascii_lowercase();
    list.iter().any(|e| {
        let (eh, ep) = match e.rsplit_once(':') {
            Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) => (h.to_string(), p.parse::<u16>().ok()),
            _ => (e.clone(), None),
        };
        if let Some(ep) = ep {
            if Some(ep) != port {
                return false;
            }
        }
        match eh.strip_prefix("*.") {
            Some(suffix) => host.ends_with(&format!(".{suffix}")) || host == suffix,
            None => host == eh,
        }
    })
}

fn is_internal(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => v.is_private() || v.is_loopback() || v.is_link_local() || v.is_unspecified() || v.is_broadcast() || v.octets()[0] == 100 && (64..128).contains(&v.octets()[1]),
        IpAddr::V6(v) => v.is_loopback() || v.is_unspecified() || (v.segments()[0] & 0xfe00) == 0xfc00 || (v.segments()[0] & 0xffc0) == 0xfe80,
    }
}

/// Whether a host matches an allowlist ("*.example.com" allows subdomains).
pub fn host_in_list(list: &[String], host: &str) -> bool {
    host_allowed(list, host, None) || host_allowed(list, host, Some(443)) || host_allowed(list, host, Some(80))
}

/// Checks a URL a plugin (or the core) wants to fetch.
pub async fn check_url(app: &App, url: &str) -> Result<url::Url> {
    let u = url::Url::parse(url).map_err(|_| anyhow!("invalid URL"))?;
    if u.scheme() != "https" && u.scheme() != "http" {
        bail!("only http(s) URLs may be fetched");
    }
    let host = u.host_str().ok_or_else(|| anyhow!("URL has no host"))?.to_string();
    let port = u.port_or_known_default();
    let list = app.cfg().security.http_allowlist.clone();
    if !host_allowed(&list, &host, u.port()) && !host_allowed(&list, &host, port) {
        bail!("host '{host}' is not in security.http_allowlist of system.json");
    }
    // An allowlisted name must still not resolve to an internal address,
    // unless the internal address itself is what the owner allowlisted.
    let literal_ip = host.parse::<IpAddr>().ok();
    let explicitly_internal = literal_ip.map(|ip| is_internal(&ip)).unwrap_or(false);
    if !explicitly_internal {
        let addrs = tokio::net::lookup_host((host.as_str(), port.unwrap_or(443))).await.map_err(|e| anyhow!("cannot resolve {host}: {e}"))?;
        for a in addrs {
            if is_internal(&a.ip()) {
                bail!("host '{host}' resolves to an internal address ({}); refused", a.ip());
            }
        }
    }
    Ok(u)
}

/// The only way plugins reach the network.
pub async fn fetch(app: &App, owner: &str, req: &Json) -> Result<Json> {
    let url = req["url"].as_str().ok_or_else(|| anyhow!("url is required"))?;
    // A plugin may call only the hosts it declared in permissions.http (26.10), on top of the allowlist.
    if owner != "core" && !owner.starts_with("theme-") {
        let host = url::Url::parse(url).ok().and_then(|u| u.host_str().map(String::from)).unwrap_or_default();
        if !host_in_list(&crate::lifecycle::permissions_of(app, owner).http, &host) {
            crate::lifecycle::violation(app, owner, &format!("HTTP to undeclared host {host}"));
            bail!("plugin '{owner}' did not declare '{host}' in permissions.http");
        }
    }
    let u = match check_url(app, url).await {
        Ok(u) => u,
        Err(e) => {
            event(app, "ssrf_refused", "-", None, &format!("{owner}: {url}: {e}"));
            return Err(e);
        }
    };
    let method = reqwest::Method::from_bytes(req["method"].as_str().unwrap_or("GET").to_uppercase().as_bytes())?;
    let timeout = req["timeout"].as_u64().unwrap_or(30).clamp(1, 120);
    // Redirects are not followed: a redirect could lead outside the allowlist.
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(timeout))
        .user_agent(concat!("WPRust/", env!("CARGO_PKG_VERSION")))
        .build()?;
    let mut rb = client.request(method, u);
    if let Some(h) = req["headers"].as_object() {
        for (k, v) in h {
            if let Some(v) = v.as_str() {
                rb = rb.header(k.as_str(), v);
            }
        }
    }
    if let Some(b) = req["body"].as_str() {
        rb = rb.body(b.to_string());
    }
    let resp = rb.send().await?;
    let status = resp.status().as_u16();
    let headers: Map<String, Json> = resp.headers().iter().map(|(k, v)| (k.to_string(), Json::String(v.to_str().unwrap_or("").to_string()))).collect();
    let bytes = resp.bytes().await?;
    if bytes.len() > 20 * 1024 * 1024 {
        bail!("response is larger than 20 MB");
    }
    Ok(json!({"status": status, "headers": headers, "body": String::from_utf8_lossy(&bytes)}))
}

/// A link target people may enter (menu items, like esc_url): http(s), mailto, tel, a site-relative path
/// or an anchor. Anything else (javascript:, data:) becomes empty.
pub fn safe_url(url: &str) -> String {
    let u = url.trim();
    let lower = u.to_ascii_lowercase();
    let ok = ["http://", "https://", "mailto:", "tel:"].iter().any(|p| lower.starts_with(p)) || (u.starts_with('/') && !u.starts_with("//")) || u.starts_with('#') || u.starts_with('?');
    if ok && !u.chars().any(|c| c.is_control()) { u.to_string() } else { String::new() }
}

/// Downloads a file for the core (WXR import attachments): the allowlist and SSRF rules of `fetch`, binary body.
pub async fn fetch_bytes(app: &App, url: &str) -> Result<Vec<u8>> {
    let u = match check_url(app, url).await {
        Ok(u) => u,
        Err(e) => {
            event(app, "ssrf_refused", "-", None, &format!("core: {url}: {e}"));
            return Err(e);
        }
    };
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(60))
        .user_agent(concat!("WPRust/", env!("CARGO_PKG_VERSION")))
        .build()?;
    let resp = client.get(u).send().await?;
    if !resp.status().is_success() {
        bail!("HTTP {}", resp.status().as_u16());
    }
    let bytes = resp.bytes().await?;
    if bytes.len() as u64 > app.cfg().media.max_upload_mb * 1024 * 1024 {
        bail!("the file is larger than the upload limit");
    }
    Ok(bytes.to_vec())
}

// ---------------------------------------------------------------------------
// Output: the HTML sanitizer (law 5)
// ---------------------------------------------------------------------------

pub fn sanitizer() -> &'static ammonia::Builder<'static> {
    static B: std::sync::OnceLock<ammonia::Builder<'static>> = std::sync::OnceLock::new();
    B.get_or_init(base_builder)
}

fn base_builder() -> ammonia::Builder<'static> {
    {
        let mut b = ammonia::Builder::default();
        b.add_tags(["figure", "figcaption", "picture", "source", "video", "audio", "track", "section", "article", "aside", "header", "footer", "nav", "main", "time", "mark", "address"]);
        b.add_generic_attributes(["class", "id", "style", "title", "lang", "dir", "aria-label", "aria-hidden", "role", "data-id"]);
        b.add_tag_attributes("img", ["src", "srcset", "sizes", "alt", "width", "height", "loading", "decoding"]);
        b.add_tag_attributes("a", ["href", "target", "rel"]);
        b.add_tag_attributes("source", ["src", "srcset", "type", "media"]);
        b.add_tag_attributes("video", ["src", "controls", "poster", "width", "height", "muted", "loop", "playsinline"]);
        b.add_tag_attributes("audio", ["src", "controls"]);
        b.add_tag_attributes("time", ["datetime"]);
        b.add_tag_attributes("td", ["colspan", "rowspan"]);
        b.add_tag_attributes("th", ["colspan", "rowspan", "scope"]);
        b.link_rel(None);
        b.url_schemes(["http", "https", "mailto", "tel", "data"].into_iter().collect());
        b
    }
}

pub fn sanitize_html(s: &str) -> String {
    sanitizer().clean(s).to_string()
}

/// Sanitizer of plugin output declared as "form" (filters, switchers): the base profile plus GET/POST
/// forms and their controls. Scripts, event attributes and javascript: URLs stay out.
pub fn sanitize_form_html(s: &str) -> String {
    static B: std::sync::OnceLock<ammonia::Builder<'static>> = std::sync::OnceLock::new();
    B.get_or_init(|| {
        let mut b = base_builder();
        b.add_tags(["form", "input", "select", "option", "optgroup", "label", "button", "fieldset", "legend", "output", "datalist", "textarea"]);
        b.add_tag_attributes("textarea", ["name", "rows", "cols", "placeholder", "maxlength", "required", "disabled", "readonly", "autocomplete"]);
        b.add_tag_attributes("form", ["action", "method", "role", "novalidate", "autocomplete"]);
        b.add_tag_attributes("input", ["type", "name", "value", "checked", "min", "max", "step", "placeholder", "autocomplete", "inputmode", "disabled", "readonly", "required", "list", "size", "maxlength"]);
        b.add_tag_attributes("select", ["name", "multiple", "disabled", "required", "size"]);
        b.add_tag_attributes("option", ["value", "selected", "disabled", "label"]);
        b.add_tag_attributes("label", ["for"]);
        b.add_tag_attributes("button", ["type", "name", "value", "disabled"]);
        b.add_tag_attributes("output", ["for", "name"]);
        b.add_generic_attributes(["tabindex", "aria-expanded", "aria-controls", "aria-pressed", "aria-live", "aria-describedby", "aria-labelledby"]);
        // data-* carry widget settings for the plugin's own script (sliders); plain values, never executed
        // (WordPress kses allows them too).
        b.add_generic_attribute_prefixes(["data-"]);
        b
    })
    .clean(s)
    .to_string()
}

// ---------------------------------------------------------------------------
// Security headers (law 9)
// ---------------------------------------------------------------------------

pub fn apply_headers(app: &App, path: &str, h: &mut http::HeaderMap) {
    use http::header::HeaderValue;
    let set = |h: &mut http::HeaderMap, k: &'static str, v: &str| {
        if !h.contains_key(k) {
            if let Ok(v) = HeaderValue::from_str(v) {
                h.insert(k, v);
            }
        }
    };
    set(h, "x-content-type-options", "nosniff");
    set(h, "x-frame-options", "SAMEORIGIN");
    set(h, "referrer-policy", "strict-origin-when-cross-origin");
    set(h, "permissions-policy", "camera=(), microphone=(), geolocation=(), payment=()");
    let sec = app.cfg().security.clone();
    if path.starts_with(&app.cfg().admin_base()) {
        set(h, "content-security-policy", &sec.admin_csp);
        set(h, "cache-control", "no-store");
    }
    if sec.hsts && app.site_url().starts_with("https://") {
        set(h, "strict-transport-security", "max-age=31536000; includeSubDomains");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn form_html_keeps_data_attributes_not_handlers() {
        let out = sanitize_form_html(r#"<div class="pf-slider" data-min="8" data-values="a,b" onclick="x()"><input type="range" min="8" onchange="y()"><a href="javascript:alert(1)">x</a></div>"#);
        assert!(out.contains(r#"data-min="8""#) && out.contains(r#"data-values="a,b""#));
        assert!(!out.contains("onclick") && !out.contains("onchange") && !out.contains("javascript:"));
        // Checkout order notes.
        assert!(sanitize_form_html(r#"<textarea name="order_comments" rows="2" onfocus="x()">a &lt;b&gt;</textarea>"#).starts_with(r#"<textarea name="order_comments" rows="2">a &lt;b&gt;</textarea>"#));
        // The content sanitizer stays strict.
        assert!(!sanitize_html(r#"<div data-min="8">x</div>"#).contains("data-min"));
    }

    #[test]
    fn input_keeps_free_form_objects_and_cuts_declared_ones() {
        let schema = serde_json::json!({"type": "object", "properties": {"title": {"type": "string"}, "meta": {"type": "object"}, "strict": {"type": "object", "properties": {"a": {"type": "integer"}}}}});
        let v = validate_input(&schema, serde_json::json!({"title": "x", "evil": 1, "meta": {"seo_title": "t"}, "strict": {"a": "5", "b": 2}})).unwrap();
        assert_eq!(v, serde_json::json!({"title": "x", "meta": {"seo_title": "t"}, "strict": {"a": 5}}));
    }

    #[test]
    fn input_is_stripped_coerced_and_validated() {
        let schema = json!({"type": "object", "required": ["id"], "properties": {"id": {"type": "integer", "minimum": 1}, "q": {"type": "string", "maxLength": 5}}, "additionalProperties": false});
        let v = validate_input(&schema, json!({"id": "7", "evil": "<script>"})).unwrap();
        assert_eq!(v, json!({"id": 7}));
        assert!(validate_input(&schema, json!({"id": "x"})).is_err());
        assert!(validate_input(&schema, json!({"id": 1, "q": "toolong"})).is_err());
        assert!(validate_input(&schema, json!({})).is_err());
    }

    #[test]
    fn allowlist_matching() {
        let l = vec!["api.telegram.org".to_string(), "*.example.com".to_string(), "127.0.0.1:9999".to_string()];
        assert!(host_allowed(&l, "api.telegram.org", None));
        assert!(host_allowed(&l, "a.example.com", None));
        assert!(!host_allowed(&l, "evil.com", None));
        assert!(host_allowed(&l, "127.0.0.1", Some(9999)));
        assert!(!host_allowed(&l, "127.0.0.1", Some(22)));
        assert!(is_internal(&"10.0.0.1".parse().unwrap()));
        assert!(is_internal(&"169.254.169.254".parse().unwrap()));
        assert!(!is_internal(&"149.154.167.220".parse().unwrap()));
    }

    #[test]
    fn sanitizer_strips_scripts() {
        let s = sanitize_html("<p class=\"x\" onclick=\"a()\">Hi<script>alert(1)</script><img src=\"/a.png\" onerror=\"x\"></p>");
        assert!(!s.contains("script") && !s.contains("onclick") && !s.contains("onerror"));
        assert!(s.contains("class=\"x\""));
    }

    #[test]
    fn rate_limiter() {
        let l = RateLimiter::default();
        assert!(l.allow("b", "ip", 2));
        assert!(l.allow("b", "ip", 2));
        assert!(!l.allow("b", "ip", 2));
        assert!(l.allow("b", "other", 2));
    }
}

/// HTML of plugin admin pages: forms are allowed, scripts and event handlers are not.
pub fn sanitize_admin_html(s: &str) -> String {
    let mut b = base_builder();
    b.add_tags(["form", "input", "select", "option", "optgroup", "textarea", "button", "label", "fieldset", "legend", "table", "thead", "tbody", "tfoot", "tr", "th", "td", "span", "div", "p", "code", "pre"]);
    b.add_tag_attributes("form", ["method", "action"]);
    b.add_tag_attributes("input", ["type", "name", "value", "checked", "placeholder", "min", "max", "step", "size", "readonly", "disabled", "required"]);
    b.add_tag_attributes("select", ["name", "multiple", "disabled"]);
    b.add_tag_attributes("option", ["value", "selected"]);
    b.add_tag_attributes("textarea", ["name", "rows", "cols", "placeholder", "readonly"]);
    b.add_tag_attributes("button", ["type", "name", "value"]);
    b.add_tag_attributes("label", ["for"]);
    b.add_tag_attributes("th", ["scope"]);
    b.clean(s).to_string()
}
