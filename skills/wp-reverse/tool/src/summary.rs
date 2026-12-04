//! Compact summary of a full map: names and flags only, for a first read by an agent.

use serde_json::{json, Value};

fn arr<'v>(v: &'v Value, path: &[&str]) -> Vec<&'v Value> {
    let mut cur = v;
    for p in path {
        cur = match cur.get(p) {
            Some(x) => x,
            None => return Vec::new(),
        };
    }
    cur.as_array().map(|a| a.iter().collect()).unwrap_or_default()
}

fn st(v: &Value, k: &str) -> Value {
    v.get(k).cloned().unwrap_or(Value::Null)
}

pub fn summarize(map: &Value) -> Value {
    let mut hooks_used: Vec<String> = arr(map, &["hooks", "registered"]).iter().filter_map(|h| h["hook"].as_str().map(|s| s.to_string())).collect();
    hooks_used.sort();
    hooks_used.dedup();
    let mut hooks_defined: Vec<String> = arr(map, &["hooks", "defined"]).iter().filter_map(|h| h["hook"].as_str().map(|s| format!("{} ({})", s, h["type"].as_str().unwrap_or("")))).collect();
    hooks_defined.sort();
    hooks_defined.dedup();
    json!({
        "tool": map["tool"],
        "header": map["meta"]["header"],
        "kind": map["meta"]["kind"],
        "summary": map["summary"],
        "hooks_registered_unique": hooks_used,
        "hooks_defined_unique": hooks_defined,
        "post_types": arr(map, &["post_types"]).iter().map(|p| st(p, "name")).collect::<Vec<_>>(),
        "taxonomies": arr(map, &["taxonomies"]).iter().map(|p| st(p, "name")).collect::<Vec<_>>(),
        "meta_keys": arr(map, &["meta_keys"]).iter().map(|m| json!({ "object": m["object"], "key": m["key"], "type": m["wprust_type"], "wp_type": m["wp_type"], "ops": m["ops"] })).collect::<Vec<_>>(),
        "options": arr(map, &["options", "keys"]).iter().map(|m| json!({ "key": m["key"], "type": m["wprust_type"], "wp_type": m["wp_type"], "ops": m["ops"] })).collect::<Vec<_>>(),
        "settings_api": arr(map, &["options", "settings_api"]).iter().map(|s| json!({ "kind": s["kind"], "id": s.get("id").or(s.get("option")) })).collect::<Vec<_>>(),
        "settings_fields_arrays": arr(map, &["options", "settings_fields_arrays"]).iter().map(|s| json!({ "id": s["id"], "type": s["type"] })).collect::<Vec<_>>(),
        "admin_pages": arr(map, &["admin", "pages"]).iter().map(|p| json!({ "slug": p["slug"], "parent": p["parent"], "capability": p["capability"] })).collect::<Vec<_>>(),
        "metaboxes": arr(map, &["admin", "metaboxes"]).iter().map(|p| json!({ "id": p["id"], "screen": p["screen"] })).collect::<Vec<_>>(),
        "shortcodes": arr(map, &["shortcodes"]).iter().map(|s| json!({ "tag": s["tag"], "attributes": s["attributes"].as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()), "attributes_read_directly": s["attributes_read_directly"] })).collect::<Vec<_>>(),
        "widgets": arr(map, &["widgets", "classes"]).iter().map(|w| json!({ "class": w["class"], "id_base": w["id_base"] })).collect::<Vec<_>>(),
        "rest": arr(map, &["rest"]).iter().map(|r| json!({ "route": format!("{}{}", r["namespace"].as_str().unwrap_or(""), r["route"].as_str().unwrap_or("")), "endpoints": r["endpoints"].as_array().map(|e| e.iter().map(|x| json!({ "methods": x["methods"], "public": x["public"], "permission_missing": x["permission_missing"] })).collect::<Vec<_>>()) })).collect::<Vec<_>>(),
        "ajax": arr(map, &["ajax"]).iter().map(|a| json!({ "action": a["action"], "nopriv": a["nopriv"], "nonce": a["nonce_check"], "cap": a["capability_check"], "writes": a["writes"] })).collect::<Vec<_>>(),
        "cron": arr(map, &["cron", "events"]).iter().map(|c| json!({ "op": c["op"], "hook": c["hook"], "recurrence": c.get("recurrence") })).collect::<Vec<_>>(),
        "cron_intervals": arr(map, &["cron", "intervals"]).iter().map(|c| json!({ "name": c["name"], "interval": c["interval"] })).collect::<Vec<_>>(),
        "transients": arr(map, &["transients"]).iter().map(|t| json!({ "key": t["key"], "expirations": t["expirations"] })).collect::<Vec<_>>(),
        "tables": arr(map, &["database", "tables"]).iter().map(|t| json!({ "name": t["resolved_name"], "columns": t["columns"].as_array().map(|c| c.iter().map(|x| format!("{} {}", x["name"].as_str().unwrap_or(""), x["sql_type"].as_str().unwrap_or(""))).collect::<Vec<_>>()) })).collect::<Vec<_>>(),
        "db": { "sql_kinds": map["database"]["sql_kinds"], "tables_referenced": map["database"]["tables_referenced"] },
        "scripts": arr(map, &["assets", "scripts"]).iter().map(|s| json!({ "handle": s["handle"], "op": s["op"], "entry_hooks": s["entry_hooks"] })).collect::<Vec<_>>(),
        "styles": arr(map, &["assets", "styles"]).iter().map(|s| json!({ "handle": s["handle"], "op": s["op"] })).collect::<Vec<_>>(),
        "localized": arr(map, &["assets", "localized"]).iter().map(|s| json!({ "handle": s["handle"], "object": s["object"], "keys": s["keys"] })).collect::<Vec<_>>(),
        "dependencies": { "woocommerce_required": map["dependencies"]["woocommerce"]["required"], "woocommerce_hooks_used": map["dependencies"]["woocommerce"]["woocommerce_hooks_used"], "detected_plugins": arr(map, &["dependencies", "detected_plugins"]).iter().map(|d| d["plugin"].clone()).collect::<Vec<_>>(), "framework_classes": map["dependencies"]["framework_classes"] },
        "external_hosts": map["external"]["hosts"],
        "security_findings": map["security"]["findings"],
        "dangerous": arr(map, &["security", "dangerous"]).iter().map(|d| json!({ "fn": d["fn"], "severity": d["severity"], "loc": d["loc"] })).collect::<Vec<_>>(),
        "parse_errors": map["parse_errors"],
    })
}
