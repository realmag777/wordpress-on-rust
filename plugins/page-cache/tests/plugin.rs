use wprust_sdk::{build_runtime, json, Host, Json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

fn host(cache: Arc<Mutex<HashMap<String, Json>>>, enabled: bool) -> Host {
    Host::mock(move |method, p| {
        let mut c = cache.lock().unwrap();
        match method {
            "settings.get" => Ok(match p["key"].as_str().unwrap() {
                "enabled" => json!(enabled),
                "ttl" => json!(600),
                "exclude" => json!("/cart/\n/my-account"),
                _ => Json::Null,
            }),
            "cache.get" => Ok(c.get(p["key"].as_str().unwrap()).cloned().unwrap_or(Json::Null)),
            "cache.set" => {
                assert!(p["tags"].as_array().unwrap().contains(&json!("content")));
                c.insert(p["key"].as_str().unwrap().into(), p["value"].clone());
                Ok(Json::Null)
            }
            "cache.flush" => {
                let n = c.len();
                c.clear();
                Ok(json!(n))
            }
            "log" => Ok(Json::Null),
            other => Err(format!("unexpected {other}")),
        }
    })
}

fn stage(rt: &wprust_sdk::Runtime, s: &str, ctx: Json) -> Json {
    rt.dispatch("stage", &json!({"pipeline": "request", "stage": s, "ctx": ctx})).unwrap()
}

fn page(path: &str, user: Json, status: u64, html: &str, query: Json, method: &str) -> Json {
    json!({"path": path, "method": method, "query": query, "status": status, "html": html, "user_id": user})
}

#[test]
fn stores_and_serves_anonymous_pages() {
    let cache = Arc::new(Mutex::new(HashMap::new()));
    let rt = build_runtime(wprust_plugin_page_cache::Plugin, host(cache.clone(), true)).unwrap();
    let req = json!({"path": "/hello/", "method": "GET", "query": {}, "user_id": null});
    assert!(stage(&rt, "route", req.clone()).get("response").is_none());
    stage(&rt, "render", page("/hello/", Json::Null, 200, "<p>hi</p>", json!({}), "GET"));
    let hit = stage(&rt, "route", req);
    assert_eq!(hit["response"]["body"], "<p>hi</p>");
    assert_eq!(hit["response"]["status"], 200);
}

#[test]
fn never_caches_personal_or_special_pages() {
    let cache = Arc::new(Mutex::new(HashMap::new()));
    let rt = build_runtime(wprust_plugin_page_cache::Plugin, host(cache.clone(), true)).unwrap();
    stage(&rt, "render", page("/a/", json!(1), 200, "x", json!({}), "GET"));
    stage(&rt, "render", page("/b/", Json::Null, 404, "x", json!({}), "GET"));
    stage(&rt, "render", page("/c/", Json::Null, 200, "x", json!({"s": "q"}), "GET"));
    stage(&rt, "render", page("/d/", Json::Null, 200, "<input name=\"_wpnonce\">", json!({}), "GET"));
    stage(&rt, "render", page("/cart/", Json::Null, 200, "x", json!({}), "GET"));
    stage(&rt, "render", page("/e/", Json::Null, 200, "x", json!({}), "POST"));
    assert!(cache.lock().unwrap().is_empty(), "{:?}", cache.lock().unwrap().keys().collect::<Vec<_>>());
}

#[test]
fn disabled_cache_does_nothing_and_flush_works() {
    let cache = Arc::new(Mutex::new(HashMap::new()));
    let rt = build_runtime(wprust_plugin_page_cache::Plugin, host(cache.clone(), false)).unwrap();
    stage(&rt, "render", page("/x/", Json::Null, 200, "x", json!({}), "GET"));
    assert!(cache.lock().unwrap().is_empty());
    cache.lock().unwrap().insert("page:/y/".into(), json!("y"));
    let r = rt.dispatch("mcp", &json!({"tool": "page_cache.flush", "args": {}, "caller": {"level": "admin"}})).unwrap();
    assert_eq!(r["flushed"], 1);
}
