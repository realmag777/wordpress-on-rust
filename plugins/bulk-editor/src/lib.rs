//! bulk-editor: edit many products at once — a grid with inline cells, bulk operations with a
//! preview and a confirmed count, a history with rollback, CSV export, MCP tools for agents.
//! A simplified BEAR (tasks/specs/bulk-editor.md).
#![forbid(unsafe_code)]

pub mod ops;

use wprust_sdk::prelude::*;
use ops::{display, FIELDS};

#[derive(Default)]
pub struct Plugin;

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn s<'a>(input: &'a Json, k: &str) -> &'a str {
    input[k].as_str().unwrap_or("")
}

/// The filter of the screen (query string or form).
fn filter_of(input: &Json) -> Json {
    json!({"search": s(input, "f_search"), "category": s(input, "f_category"), "status": if s(input, "f_status").is_empty() { "any" } else { s(input, "f_status") }})
}

fn filter_form(input: &Json, tab: &str, cats: &[Json]) -> String {
    let cat_opts: String = std::iter::once("<option value=\"\">All categories</option>".to_string())
        .chain(cats.iter().map(|c| {
            let slug = c["slug"].as_str().unwrap_or("");
            format!("<option value=\"{}\"{}>{}</option>", esc(slug), if s(input, "f_category") == slug { " selected" } else { "" }, esc(c["name"].as_str().unwrap_or("")))
        }))
        .collect();
    let st = s(input, "f_status");
    let st_opts: String = [("", "Any status"), ("publish", "Published"), ("draft", "Draft"), ("private", "Private")].iter().map(|(v, l)| format!("<option value=\"{v}\"{}>{l}</option>", if st == *v { " selected" } else { "" })).collect();
    format!(
        "<form method=\"get\" class=\"bulk-filter\" style=\"margin:12px 0\"><input type=\"hidden\" name=\"page\" value=\"bulk-editor\"><input type=\"hidden\" name=\"tab\" value=\"{tab}\"><input type=\"search\" name=\"f_search\" value=\"{}\" placeholder=\"Search products\"> <select name=\"f_category\">{cat_opts}</select> <select name=\"f_status\">{st_opts}</select> <button type=\"submit\" class=\"button\">Filter</button></form>",
        esc(s(input, "f_search"))
    )
}

fn tabs(cur: &str, input: &Json) -> String {
    let q = format!("&amp;f_search={}&amp;f_category={}&amp;f_status={}", esc(s(input, "f_search")), esc(s(input, "f_category")), esc(s(input, "f_status")));
    let t = |id: &str, label: &str| format!("<a href=\"plugin?page=bulk-editor&amp;tab={id}{q}\" class=\"nav-tab{}\">{label}</a>", if cur == id { " nav-tab-active" } else { "" });
    format!("<nav class=\"nav-tab-wrapper\">{}{}{}</nav>", t("grid", "Products"), t("bulk", "Bulk edit"), t("history", "History"))
}

fn page(host: &Host, req: AdminPageRequest) -> PResult<AdminPageResponse> {
    let input = &req.input;
    let tab = match s(input, "tab") {
        "bulk" | "history" => s(input, "tab").to_string(),
        _ => "grid".to_string(),
    };
    let mut notice = None;
    let body: String;
    let cats = host.call("terms.list", &json!({"taxonomy": "product_cat"}))?.as_array().cloned().unwrap_or_default();
    let nonce = esc(&req.nonce);
    let base = host.site()?["base_currency"].as_str().unwrap_or("EUR").to_string();
    match tab.as_str() {
        "grid" => {
            // Inline cells: the posted values are compared with the stored ones; only changes are written.
            if req.method == "POST" {
                let ids: Vec<i64> = match &input["row_id"] {
                    Json::Array(a) => a.iter().filter_map(|v| v.as_str().and_then(|x| x.parse().ok())).collect(),
                    Json::String(x) => x.parse().ok().into_iter().collect(),
                    _ => vec![],
                };
                let items = ops::select(host, &json!({"ids": ids, "status": "any"}))?;
                let mut all = ops::Plan { count: items.len(), changes: vec![], skipped: vec![] };
                let mut by_field: Vec<(String, ops::Plan)> = Vec::new();
                for it in &items {
                    let id = it["id"].as_i64().unwrap_or(0);
                    for key in ["title", "sku", "price", "sale_price", "stock_status", "featured"] {
                        // A checkbox after its hidden "0" field comes as ["0", "1"]: the last value wins.
                        let raw = &input[format!("c_{id}_{key}").as_str()];
                        let posted = match raw {
                            Json::Array(a) => a.last().unwrap_or(&Json::Null),
                            other => other,
                        };
                        let f = ops::field(key).ok_or("field")?;
                        let op = match (f.kind, posted) {
                            ("bool", _) => json!({"action": "set", "value": posted.as_str() == Some("1")}),
                            ("money", Json::String(v)) if v.trim().is_empty() => json!({"action": "clear"}),
                            (_, Json::String(v)) => json!({"action": "set", "value": v}),
                            _ => continue,
                        };
                        match ops::compute(f, it, &op, &base) {
                            Ok(Some(new)) => {
                                let entry = by_field.iter_mut().find(|(k, _)| k == key);
                                let plan = match entry {
                                    Some((_, p)) => p,
                                    None => {
                                        by_field.push((key.to_string(), ops::Plan { count: 0, changes: vec![], skipped: vec![] }));
                                        &mut by_field.last_mut().ok_or("plan")?.1
                                    }
                                };
                                plan.changes.push((id, String::new(), ops::current(it, key), new));
                            }
                            Ok(None) => {}
                            Err(e) => all.skipped.push((id, String::new(), format!("{key}: {e}"))),
                        }
                    }
                }
                let mut changed = 0;
                for (key, plan) in &by_field {
                    let (_, n) = ops::apply(host, &format!("Grid: {key}"), key, plan, req.user_id, "admin")?;
                    changed += n;
                }
                all.count = changed;
                notice = Some(if all.skipped.is_empty() { format!("{changed} cells saved.") } else { format!("{changed} cells saved; skipped: {}", all.skipped.iter().map(|(_, _, w)| w.clone()).collect::<Vec<_>>().join("; ")) });
            }
            let mut items = ops::select(host, &filter_of(input))?;
            let total = items.len();
            items.truncate(50);
            let mut rows = String::new();
            for it in &items {
                let id = it["id"].as_i64().unwrap_or(0);
                let m = &it["meta"];
                let amt = |k: &str| m[k]["amount"].as_str().unwrap_or("").to_string();
                let st = m["stock_status"].as_str().unwrap_or("instock");
                let st_opts: String = ["instock", "outofstock", "onbackorder"].iter().map(|v| format!("<option value=\"{v}\"{}>{v}</option>", if *v == st { " selected" } else { "" })).collect();
                rows.push_str(&format!(
                    "<tr><td>{id}<input type=\"hidden\" name=\"row_id[]\" value=\"{id}\"></td><td><input type=\"text\" name=\"c_{id}_title\" value=\"{}\" class=\"large-text\"></td><td><input type=\"text\" name=\"c_{id}_sku\" value=\"{}\" size=\"10\"></td><td><input type=\"text\" name=\"c_{id}_price\" value=\"{}\" size=\"7\" inputmode=\"decimal\"></td><td><input type=\"text\" name=\"c_{id}_sale_price\" value=\"{}\" size=\"7\" inputmode=\"decimal\"></td><td><select name=\"c_{id}_stock_status\">{st_opts}</select></td><td><input type=\"hidden\" name=\"c_{id}_featured\" value=\"0\"><input type=\"checkbox\" name=\"c_{id}_featured\" value=\"1\"{}></td><td>{}</td><td><a href=\"post?post={id}&amp;action=edit\">Edit</a></td></tr>",
                    esc(it["title_raw"].as_str().unwrap_or("")),
                    esc(m["sku"].as_str().unwrap_or("")),
                    esc(&amt("price")),
                    esc(&amt("sale_price")),
                    if m["featured"].as_bool().unwrap_or(false) { " checked" } else { "" },
                    esc(&display(&ops::current(it, "product_cat")))
                ));
            }
            body = format!(
                "{}<p>{total} products{}. Prices in {base}. Change cells and press Save: only changed cells are written, each one goes to the History.</p>\
                 <form method=\"post\"><input type=\"hidden\" name=\"_wpnonce\" value=\"{nonce}\"><input type=\"hidden\" name=\"tab\" value=\"grid\">\
                 <table class=\"widefat striped\"><thead><tr><th>ID</th><th>Title</th><th>SKU</th><th>Regular price</th><th>Sale price</th><th>Stock</th><th>Featured</th><th>Categories</th><th></th></tr></thead><tbody>{rows}</tbody></table>\
                 <p class=\"submit\"><button type=\"submit\" class=\"button button-primary\">Save changes</button> <a class=\"button\" href=\"/bulk-editor/export.csv?search={}&amp;category={}\">Export CSV</a></p></form>",
                filter_form(input, "grid", &cats),
                if total > 50 { " (the first 50 shown: narrow the filter)" } else { "" },
                esc(s(input, "f_search")),
                esc(s(input, "f_category"))
            );
        }
        "bulk" => {
            let field_opts: String = FIELDS.iter().map(|f| format!("<option value=\"{}\"{}>{} ({})</option>", f.key, if s(input, "field") == f.key { " selected" } else { "" }, f.label, f.kind)).collect();
            let actions = ["set", "clear", "increase", "decrease", "increase_percent", "decrease_percent", "sale_from_regular_percent", "append", "prepend", "replace", "add", "remove"];
            let act_opts: String = actions.iter().map(|a| format!("<option value=\"{a}\"{}>{}</option>", if s(input, "action") == *a { " selected" } else { "" }, a.replace('_', " "))).collect();
            let mut result = String::new();
            if req.method == "POST" && !s(input, "field").is_empty() {
                let op = json!({"field": s(input, "field"), "action": s(input, "action"), "value": s(input, "value"), "search": s(input, "search")});
                let filter = filter_of(input);
                let plan = ops::plan(host, &filter, &op)?;
                if s(input, "do") == "apply" {
                    let confirm: usize = s(input, "confirm_count").parse().unwrap_or(usize::MAX);
                    if confirm != plan.count {
                        notice = Some(format!("Not applied: the selection has {} products now, the preview had {confirm}. Preview again.", plan.count));
                    } else {
                        let label = format!("{} {} {} ({} products)", s(input, "field"), s(input, "action"), s(input, "value"), plan.count);
                        let (batch, n) = ops::apply(host, &label, s(input, "field"), &plan, req.user_id, "admin")?;
                        notice = Some(format!("Applied: {n} products changed (batch #{batch}, can be rolled back in History)."));
                    }
                } else {
                    let sample: String = plan.changes.iter().take(20).map(|(id, t, a, b)| format!("<tr><td>{id}</td><td>{}</td><td>{}</td><td><strong>{}</strong></td></tr>", esc(t), esc(&display(a)), esc(&display(b)))).collect();
                    let skipped: String = plan.skipped.iter().take(10).map(|(id, t, w)| format!("<li>#{id} {}: {}</li>", esc(t), esc(w))).collect();
                    result = format!(
                        "<h2>Preview</h2><p>Selection: <strong>{}</strong> products, will change: <strong>{}</strong>, skipped: {}.</p><table class=\"widefat striped\"><thead><tr><th>ID</th><th>Product</th><th>Before</th><th>After</th></tr></thead><tbody>{sample}</tbody></table>{}\
                         <form method=\"post\"><input type=\"hidden\" name=\"_wpnonce\" value=\"{nonce}\"><input type=\"hidden\" name=\"tab\" value=\"bulk\"><input type=\"hidden\" name=\"do\" value=\"apply\"><input type=\"hidden\" name=\"confirm_count\" value=\"{}\">\
                         <input type=\"hidden\" name=\"field\" value=\"{}\"><input type=\"hidden\" name=\"action\" value=\"{}\"><input type=\"hidden\" name=\"value\" value=\"{}\"><input type=\"hidden\" name=\"search\" value=\"{}\"><input type=\"hidden\" name=\"f_search\" value=\"{}\"><input type=\"hidden\" name=\"f_category\" value=\"{}\"><input type=\"hidden\" name=\"f_status\" value=\"{}\">\
                         <p class=\"submit\"><button type=\"submit\" class=\"button button-primary\">Apply to {} products</button></p></form>",
                        plan.count,
                        plan.changes.len(),
                        plan.skipped.len(),
                        if skipped.is_empty() { String::new() } else { format!("<ul>{skipped}</ul>") },
                        plan.count,
                        esc(s(input, "field")),
                        esc(s(input, "action")),
                        esc(s(input, "value")),
                        esc(s(input, "search")),
                        esc(s(input, "f_search")),
                        esc(s(input, "f_category")),
                        esc(s(input, "f_status")),
                        plan.count
                    );
                }
            }
            body = format!(
                "{}<form method=\"post\"><input type=\"hidden\" name=\"_wpnonce\" value=\"{nonce}\"><input type=\"hidden\" name=\"tab\" value=\"bulk\"><input type=\"hidden\" name=\"do\" value=\"preview\">\
                 <input type=\"hidden\" name=\"f_search\" value=\"{}\"><input type=\"hidden\" name=\"f_category\" value=\"{}\"><input type=\"hidden\" name=\"f_status\" value=\"{}\">\
                 <table class=\"form-table\"><tr><th>Field</th><td><select name=\"field\">{field_opts}</select></td></tr><tr><th>Action</th><td><select name=\"action\">{act_opts}</select></td></tr>\
                 <tr><th>Value</th><td><input type=\"text\" name=\"value\" value=\"{}\" class=\"regular-text\"><p class=\"description\">Numbers: 10 or 12.50; percents: 10 means 10%. Text: {{title}} {{id}} {{sku}} are replaced. Terms: slugs separated by commas.</p></td></tr>\
                 <tr><th>Search (replace)</th><td><input type=\"text\" name=\"search\" value=\"{}\" class=\"regular-text\"></td></tr></table>\
                 <p class=\"submit\"><button type=\"submit\" class=\"button\">Preview</button></p></form>{result}",
                filter_form(input, "bulk", &cats),
                esc(s(input, "f_search")),
                esc(s(input, "f_category")),
                esc(s(input, "f_status")),
                esc(s(input, "value")),
                esc(s(input, "search"))
            );
        }
        _ => {
            if req.method == "POST" {
                let batch: i64 = s(input, "batch").parse().unwrap_or(0);
                let n = ops::rollback(host, batch)?;
                notice = Some(format!("Batch #{batch} rolled back: {n} values restored."));
            }
            let rows: String = host
                .table_select("batches", &json!({}), Some("id DESC"), Some(50))?
                .iter()
                .map(|b| {
                    let rolled = b["rolled_back"].as_bool().unwrap_or(false) || b["rolled_back"].as_i64() == Some(1);
                    format!(
                        "<tr><td>#{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                        b["id"],
                        esc(b["created"].as_str().unwrap_or("")),
                        esc(b["label"].as_str().unwrap_or("")),
                        b["changes"],
                        esc(b["channel"].as_str().unwrap_or("")),
                        if rolled { "rolled back".to_string() } else { format!("<form method=\"post\"><input type=\"hidden\" name=\"_wpnonce\" value=\"{nonce}\"><input type=\"hidden\" name=\"tab\" value=\"history\"><input type=\"hidden\" name=\"batch\" value=\"{}\"><button type=\"submit\" class=\"button\">Roll back</button></form>", b["id"]) }
                    )
                })
                .collect();
            body = format!("<table class=\"widefat striped\"><thead><tr><th>Batch</th><th>Time (UTC)</th><th>Operation</th><th>Changes</th><th>By</th><th></th></tr></thead><tbody>{}</tbody></table>", if rows.is_empty() { "<tr><td colspan=\"6\">No changes yet.</td></tr>".to_string() } else { rows });
        }
    }
    Ok(AdminPageResponse { html: format!("{}{body}", tabs(&tab, input)), redirect: None, notice })
}

fn csv_cell(s: &str) -> String {
    if s.contains([',', '"', '\n']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

impl wprust_sdk::Plugin for Plugin {
    fn register(&mut self, r: &mut Registrar, _host: &Host) -> PResult<()> {
        r.admin_page(
            AdminPage { id: "bulk-editor".into(), title: "Bulk Edit".into(), menu_title: "Bulk Edit".into(), parent: Some("edit?post_type=product".into()), capability: "edit_posts".into(), icon: None, position: None },
            page,
        );
        r.route("export", "GET", "/bulk-editor/export.csv", |host, req| {
            let filter = json!({"search": req.input["search"].as_str().unwrap_or(""), "category": req.input["category"].as_str().unwrap_or(""), "status": req.input["status"].as_str().unwrap_or("any")});
            let items = ops::select(host, &filter)?;
            let mut out = String::from("id,title,sku,status,price,sale_price,stock_status,featured,product_cat,product_brand\n");
            for it in &items {
                let cells = [it["id"].to_string(), display(&ops::current(it, "title")), display(&ops::current(it, "sku")), display(&ops::current(it, "status")), it["meta"]["price"]["amount"].as_str().unwrap_or("").to_string(), it["meta"]["sale_price"]["amount"].as_str().unwrap_or("").to_string(), display(&ops::current(it, "stock_status")), display(&ops::current(it, "featured")), display(&ops::current(it, "product_cat")), display(&ops::current(it, "product_brand"))];
                out.push_str(&cells.iter().map(|c| csv_cell(c)).collect::<Vec<_>>().join(","));
                out.push('\n');
            }
            let mut resp = Response::text(200, &out);
            resp.headers.insert("content-type".into(), "text/csv; charset=utf-8".into());
            resp.headers.insert("content-disposition".into(), "attachment; filename=\"products.csv\"".into());
            Ok(resp)
        });
        r.mcp_tool("bulk.fields", |_host, _input, _| Ok(json!({"fields": FIELDS.iter().map(|f| json!({"key": f.key, "label": f.label, "kind": f.kind, "actions": ops::actions(f.kind), "options": f.options})).collect::<Vec<_>>()})));
        r.mcp_tool("bulk.preview", |host, input, _| {
            let plan = ops::plan(host, &input["filter"], &input["op"])?;
            let mut sample: Vec<Json> = plan.changes.iter().take(15).map(|(id, t, a, b)| json!({"id": id, "title": t, "before": a, "after": b})).collect();
            sample.extend(plan.skipped.iter().take(5).map(|(id, t, w)| json!({"id": id, "title": t, "skipped": w})));
            Ok(json!({"count": plan.count, "changed": plan.changes.len(), "sample": sample}))
        });
        r.mcp_tool("bulk.apply", |host, input, caller| {
            let plan = ops::plan(host, &input["filter"], &input["op"])?;
            let confirm = input["confirm_count"].as_u64().unwrap_or(u64::MAX) as usize;
            if confirm != plan.count {
                return Err(format!("confirm_count {confirm} does not match the selection ({} products): preview again", plan.count));
            }
            let key = input["op"]["field"].as_str().unwrap_or("");
            let label = format!("{} {} {} ({} products, MCP)", key, input["op"]["action"].as_str().unwrap_or(""), ops::display(&input["op"]["value"]), plan.count);
            let (batch, n) = ops::apply(host, &label, key, &plan, 0, if caller.level == "admin" { "mcp-admin" } else { "mcp" })?;
            Ok(json!({"batch_id": batch, "changed": n, "skipped": plan.skipped.len()}))
        });
        r.mcp_tool("bulk.rollback", |host, input, _| {
            let batch = input["batch_id"].as_i64().unwrap_or(0);
            Ok(json!({"batch_id": batch, "restored": ops::rollback(host, batch)?}))
        });
        r.mcp_tool("bulk.history", |host, input, _| {
            let rows = host.table_select("batches", &json!({}), Some("id DESC"), Some(input["limit"].as_u64().unwrap_or(20).clamp(1, 100) as u32))?;
            Ok(json!({"batches": rows.iter().map(|b| json!({"id": b["id"], "label": b["label"], "changes": b["changes"], "channel": b["channel"], "rolled_back": b["rolled_back"].as_bool().unwrap_or(b["rolled_back"].as_i64() == Some(1)), "created": b["created"]})).collect::<Vec<_>>()}))
        });
        Ok(())
    }
}

wprust_sdk::export_plugin!(Plugin);
