//! page-cache: full-page cache for anonymous visitors on top of the core object cache.
#![forbid(unsafe_code)]

use wprust_sdk::prelude::*;

#[derive(Default)]
pub struct Plugin;

const MAX_BODY: usize = 512 * 1024;

fn enabled(host: &Host) -> bool {
    host.setting("page_cache", "enabled").ok().and_then(|v| v.as_bool()).unwrap_or(true)
}

/// Whether a request may use the cache at all.
fn cacheable(host: &Host, doc: &Json) -> bool {
    // Logged-in users and visitors with a cart (bs_visitor) get fresh pages.
    if !enabled(host) || !doc["user_id"].is_null() || doc["visitor"].as_bool().unwrap_or(false) || doc["method"].as_str().unwrap_or("GET") != "GET" {
        return false;
    }
    if doc["query"].as_object().map(|q| !q.is_empty()).unwrap_or(false) {
        return false;
    }
    let path = doc["path"].as_str().unwrap_or("");
    let exclude = host.setting("page_cache", "exclude").ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default();
    !exclude.lines().map(str::trim).filter(|l| !l.is_empty()).any(|p| path.starts_with(p))
}

/// One cached copy per path and display currency (a visitor with bs_currency=UAH never gets the EUR page).
fn key(doc: &Json) -> String {
    format!("page:{}:{}", doc["currency"].as_str().unwrap_or(""), doc["path"].as_str().unwrap_or("/"))
}

impl wprust_sdk::Plugin for Plugin {
    fn register(&mut self, r: &mut Registrar, _host: &Host) -> PResult<()> {
        r.stage("request", "route", |host, mut doc| {
            if cacheable(host, &doc) {
                if let Some(html) = host.cache_get(&key(&doc))?.and_then(|v| v.as_str().map(String::from)) {
                    doc["response"] = json!({"status": 200, "headers": {"content-type": "text/html; charset=utf-8"}, "body": html});
                }
            }
            Ok(doc)
        });
        r.stage("request", "render", |host, doc| {
            let html = doc["html"].as_str().unwrap_or("");
            // Forms with a nonce belong to one visitor and must not be shared.
            let personal = html.contains("_wpnonce") || html.contains("name=\"nonce\"");
            if doc["status"].as_u64() == Some(200) && !personal && html.len() <= MAX_BODY && cacheable(host, &doc) {
                let ttl = host.setting("page_cache", "ttl").ok().and_then(|v| v.as_u64()).unwrap_or(600).clamp(1, 86_400);
                if let Err(e) = host.cache_set(&key(&doc), &json!(html), ttl, &["content", "page-cache:pages"]) {
                    host.warn(&format!("page not cached: {e}"));
                }
            }
            Ok(doc)
        });
        r.mcp_tool("page_cache.flush", |host, _, _| Ok(json!({"flushed": host.cache_flush(Some("pages"))?})));
        Ok(())
    }
}

wprust_sdk::export_plugin!(Plugin);
