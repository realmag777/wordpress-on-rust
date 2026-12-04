//! product-filter: filters for archives of products (a simplified HUSKY on the core query
//! engine): forms of items (taxonomies, price, numeric fields, stock, sale, featured, text),
//! counts, chips, real GET URLs, updates without reload. Spec: tasks/specs/product-filter.md.
#![forbid(unsafe_code)]

pub mod forms;
pub mod query;
pub mod render;

use wprust_sdk::prelude::*;
use render::esc;

#[derive(Default)]
pub struct Plugin;

pub(crate) fn types_of(spec: &Json) -> Vec<String> {
    match &spec["type"] {
        Json::String(s) => vec![s.clone()],
        Json::Array(a) => a.iter().filter_map(|x| x.as_str().map(String::from)).collect(),
        _ => vec![],
    }
}

/// The main archive query of a content type takes the filters of its forms from the URL.
fn on_query_spec(host: &Host, spec: Json, args: &Json) -> PResult<Json> {
    if args["main"].as_bool() != Some(true) || args["query"].as_object().map(|q| q.is_empty()).unwrap_or(true) {
        return Ok(spec);
    }
    let types = types_of(&spec);
    if types.len() != 1 {
        return Ok(spec);
    }
    let mut items: Vec<Json> = Vec::new();
    for f in forms::all(host)? {
        if f["content_type"].as_str() == Some(types[0].as_str()) {
            for it in f["items"].as_array().cloned().unwrap_or_default() {
                if !items.iter().any(|x| x["key"] == it["key"]) {
                    items.push(it);
                }
            }
        }
    }
    if items.is_empty() {
        return Ok(spec);
    }
    Ok(query::apply(host, spec, &items, &args["query"], args["currency"].as_str().unwrap_or("")))
}

/// The form for the current page: on archives of its content type (filtering them) and on single
/// items of that type (a product page: the form leads to the archive), like HUSKY.
fn form_for_page(host: &Host, id: i64, ctx: &Json) -> PResult<String> {
    let Some(form) = forms::get(host, id)? else {
        host.warn(&format!("[product_filter id={id}]: no such form"));
        return Ok(String::new());
    };
    let main = &ctx["main_query"];
    let ct = form["content_type"].as_str().unwrap_or("");
    let here = if main.is_null() { ctx["single_type"].as_str() == Some(ct) } else { types_of(main) == vec![ct.to_string()] };
    if !here {
        return Ok(String::new());
    }
    render::form_html(host, &form, ctx)
}

fn schema(host: &Host, id: Option<i64>) -> PResult<Json> {
    let form = match id {
        Some(i) => forms::get(host, i)?,
        None => forms::all(host)?.into_iter().next(),
    }
    .ok_or("no filter form exists yet")?;
    let ct = form["content_type"].as_str().unwrap_or("product").to_string();
    let items: Vec<Json> = form["items"].as_array().cloned().unwrap_or_default();
    let spec = json!({"type": ct, "status": "publish", "meta": [{"key": "catalog_visibility", "op": "not_in", "value": ["hidden", "search"]}]});
    let (counts, ranges) = query::facets(host, &spec, &items)?;
    let info = host.call("structure.type_info", &json!({"type": ct}))?;
    let base = host.call("currency.info", &json!({}))?["base"].as_str().unwrap_or("EUR").to_string();
    let mut filters = Vec::new();
    for it in &items {
        let key = it["key"].as_str().unwrap_or("");
        let mut f = json!({"param": if it["source"] == "price" { "min_price/max_price".to_string() } else { key.to_string() }, "source": it["source"], "label": it["label"].as_str().map(String::from).unwrap_or_else(|| info["taxonomies"].as_array().and_then(|t| t.iter().find(|x| x["id"] == key)).and_then(|t| t["label"].as_str()).unwrap_or(key).to_string()), "logic": it["logic"]});
        if it["source"] == "tax" {
            f["values"] = json!(counts.get(key).and_then(|v| v.as_array().cloned()).unwrap_or_default().iter().take(200).map(|v| json!({"value": v["value"], "label": v["label"], "count": v["count"]})).collect::<Vec<_>>());
        }
        if let Some(r) = ranges.get(key) {
            f["min"] = r["min"].clone();
            f["max"] = r["max"].clone();
        }
        filters.push(f);
    }
    Ok(json!({"form": form["id"], "filters": filters, "currency": base}))
}

fn admin_page(host: &Host, req: AdminPageRequest) -> PResult<AdminPageResponse> {
    let input = &req.input;
    let mut notice = None;
    if req.method == "POST" {
        let action = input["action"].as_str().unwrap_or("save");
        if action == "delete" {
            let id = input["id"].as_str().and_then(|s| s.parse::<i64>().ok()).or(input["id"].as_i64()).unwrap_or(0);
            forms::delete(host, id)?;
            return Ok(AdminPageResponse { html: String::new(), redirect: Some("plugin?page=product-filters".into()), notice: None });
        }
        let list = |k: &str| -> Vec<String> {
            match &input[k] {
                Json::Array(a) => a.iter().map(|v| v.as_str().unwrap_or("").to_string()).collect(),
                Json::String(s) => vec![s.clone()],
                _ => vec![],
            }
        };
        let (keys, views, labels, logics) = (list("item_key"), list("item_view"), list("item_label"), list("item_logic"));
        let removes = list("item_remove");
        let id = input["id"].as_str().and_then(|s| s.parse::<i64>().ok()).or(input["id"].as_i64());
        // Options this screen does not edit (toggle, tooltip, slider settings…) stay as they were.
        let before: Vec<Json> = match id {
            Some(i) if i > 0 => forms::get(host, i)?.and_then(|f| f["items"].as_array().cloned()).unwrap_or_default(),
            _ => vec![],
        };
        let mut items = Vec::new();
        for (i, k) in keys.iter().enumerate() {
            if k.is_empty() || removes.contains(&i.to_string()) {
                continue;
            }
            let (source, key) = k.split_once(':').unwrap_or(("tax", k.as_str()));
            let mut item = json!({"key": key, "source": source, "view": views.get(i).cloned().unwrap_or_default(), "label": labels.get(i).cloned().unwrap_or_default(), "logic": logics.get(i).cloned().unwrap_or_default()});
            if let Some(old) = before.iter().find(|b| b["key"] == key && b["source"] == source).and_then(|b| b.as_object()) {
                for (k2, v) in old {
                    if !["key", "source", "view", "label", "logic"].contains(&k2.as_str()) {
                        item[k2] = v.clone();
                    }
                }
            }
            items.push(item);
        }
        match forms::save(host, id, input["name"].as_str().unwrap_or(""), "product", &items) {
            Ok((nid, warnings)) => {
                let msg = if warnings.is_empty() { "Filter saved.".to_string() } else { format!("Filter saved. {}", warnings.join("; ")) };
                return Ok(AdminPageResponse { html: String::new(), redirect: Some(format!("plugin?page=product-filters&edit={nid}&saved=1")), notice: Some(msg) });
            }
            Err(e) => notice = Some(format!("Error: {e}")),
        }
    }
    let info = host.call("structure.type_info", &json!({"type": "product"}))?;
    let mut options: Vec<(String, String)> = info["taxonomies"].as_array().cloned().unwrap_or_default().iter().map(|t| (format!("tax:{}", t["id"].as_str().unwrap_or("")), format!("{} ({})", t["label"].as_str().unwrap_or(""), t["id"].as_str().unwrap_or("")))).collect();
    options.push(("price:price".into(), "Price".into()));
    for m in info["meta"].as_array().cloned().unwrap_or_default() {
        if ["int", "decimal"].contains(&m["type"].as_str().unwrap_or("")) && ["weight", "length", "width", "height", "stock"].contains(&m["key"].as_str().unwrap_or("")) {
            options.push((format!("meta:{}", m["key"].as_str().unwrap_or("")), format!("{} (number)", m["label"].as_str().unwrap_or(""))));
        }
    }
    options.extend([("stock:stock".to_string(), "In stock".to_string()), ("sale:on_sale".to_string(), "On sale".to_string()), ("featured:featured".to_string(), "Featured".to_string()), ("search:q".to_string(), "Text search".to_string()), ("author:by_author".to_string(), "Author".to_string())]);
    let all = forms::all(host)?;
    if let Some(eid) = input["edit"].as_str().and_then(|s| s.parse::<i64>().ok()).or(input["edit"].as_i64()).or(if input["new"].is_null() { None } else { Some(0) }) {
        let form = if eid > 0 { forms::get(host, eid)?.unwrap_or(json!({})) } else { json!({"name": "", "items": []}) };
        let mut rows = String::new();
        let mut items: Vec<Json> = form["items"].as_array().cloned().unwrap_or_default();
        items.push(json!({}));
        for (i, it) in items.iter().enumerate() {
            let cur = if it.is_null() || it.as_object().map(|o| o.is_empty()).unwrap_or(true) { String::new() } else { format!("{}:{}", it["source"].as_str().unwrap_or("tax"), it["key"].as_str().unwrap_or("")) };
            let opts: String = std::iter::once(format!("<option value=\"\">{}</option>", if cur.is_empty() { "— Add a filter —" } else { "—" })).chain(options.iter().map(|(v, l)| format!("<option value=\"{}\"{}>{}</option>", esc(v), if *v == cur { " selected" } else { "" }, esc(l)))).collect();
            let view = it["view"].as_str().unwrap_or("");
            let views: String = ["", "checkbox", "radio", "select", "color", "label", "image", "hierarchy", "terms_slider", "range", "slider", "toggle", "text"].iter().map(|v| format!("<option value=\"{v}\"{}>{}</option>", if *v == view { " selected" } else { "" }, if v.is_empty() { "auto" } else { v })).collect();
            let logic = it["logic"].as_str().unwrap_or("or");
            let logics: String = [("or", "OR"), ("and", "AND"), ("not_in", "NOT IN")].iter().map(|(v, l)| format!("<option value=\"{v}\"{}>{l}</option>", if *v == logic { " selected" } else { "" })).collect();
            rows.push_str(&format!(
                "<tr><td>{}</td><td><select name=\"item_key[]\">{opts}</select></td><td><select name=\"item_view[]\">{views}</select></td><td><input type=\"text\" name=\"item_label[]\" value=\"{}\" placeholder=\"auto\" class=\"regular-text\"></td><td><select name=\"item_logic[]\">{logics}</select></td><td>{}</td></tr>",
                i + 1,
                esc(it["label"].as_str().unwrap_or("")),
                if cur.is_empty() { String::new() } else { format!("<label><input type=\"checkbox\" name=\"item_remove[]\" value=\"{i}\"> remove</label>") }
            ));
        }
        let shortcode = if eid > 0 { format!("<p>Shortcode: <code>[product_filter id=\"{eid}\"]</code> — put it into a text widget of the shop sidebar (Appearance &gt; Widgets) or call <code>{{{{ product_filter(id={eid}) }}}}</code> in a theme template.</p>") } else { String::new() };
        let html = format!(
            "<p><a href=\"plugin?page=product-filters\">&larr; All filters</a></p>{shortcode}<form method=\"post\"><input type=\"hidden\" name=\"_wpnonce\" value=\"{}\"><input type=\"hidden\" name=\"action\" value=\"save\"><input type=\"hidden\" name=\"id\" value=\"{}\">\
             <table class=\"form-table\"><tr><th><label for=\"pf-name\">Name</label></th><td><input type=\"text\" id=\"pf-name\" name=\"name\" value=\"{}\" class=\"regular-text\" required maxlength=\"64\"></td></tr></table>\
             <table class=\"widefat striped\"><thead><tr><th>#</th><th>Filter</th><th>View</th><th>Label</th><th>Logic</th><th></th></tr></thead><tbody>{rows}</tbody></table>\
             <p class=\"description\">Choose a filter in the last row and save to add one more row. Views: taxonomies — checkbox, radio, select, color (term field pf_color or an image), label, image (pf_image / pf_image_url), hierarchy (chained drop-downs), terms_slider (a range of ordered terms); price and numbers — range, slider; flags — toggle. More options (collapse button, tooltip, tree, slider fields) are set through MCP product_filter.form_save.</p>\
             <p class=\"submit\"><button type=\"submit\" class=\"button button-primary\">Save filter</button></p></form>",
            esc(&req.nonce),
            if eid > 0 { eid.to_string() } else { String::new() },
            esc(form["name"].as_str().unwrap_or(""))
        );
        if input["saved"].is_string() {
            notice = Some("Filter saved.".into());
        }
        return Ok(AdminPageResponse { html, redirect: None, notice });
    }
    let rows: String = all
        .iter()
        .map(|f| {
            let id = f["id"].as_i64().unwrap_or(0);
            let keys: Vec<String> = f["items"].as_array().cloned().unwrap_or_default().iter().filter_map(|i| i["key"].as_str().map(String::from)).collect();
            format!(
                "<tr><td class=\"column-primary\"><strong><a class=\"row-title\" href=\"plugin?page=product-filters&amp;edit={id}\">{}</a></strong><div class=\"row-actions\"><span class=\"edit\"><a href=\"plugin?page=product-filters&amp;edit={id}\">Edit</a> | </span><span class=\"delete\"><form method=\"post\" style=\"display:inline\"><input type=\"hidden\" name=\"_wpnonce\" value=\"{}\"><input type=\"hidden\" name=\"action\" value=\"delete\"><input type=\"hidden\" name=\"id\" value=\"{id}\"><button type=\"submit\" class=\"button-link delete\">Delete</button></form></span></div></td><td>{}</td><td>{}</td><td><code>[product_filter id=\"{id}\"]</code></td><td>{}</td></tr>",
                esc(f["name"].as_str().unwrap_or("")),
                esc(&req.nonce),
                esc(f["content_type"].as_str().unwrap_or("")),
                esc(&keys.join(", ")),
                esc(f["updated_at"].as_str().unwrap_or(""))
            )
        })
        .collect();
    let html = format!(
        "<p><a href=\"plugin?page=product-filters&amp;new=1\" class=\"page-title-action\">Add New Filter</a></p><table class=\"widefat striped\"><thead><tr><th>Name</th><th>Content type</th><th>Filters</th><th>Shortcode</th><th>Modified</th></tr></thead><tbody>{}</tbody></table>",
        if rows.is_empty() { "<tr><td colspan=\"5\">No filters yet.</td></tr>".to_string() } else { rows }
    );
    Ok(AdminPageResponse { html, redirect: None, notice })
}

impl wprust_sdk::Plugin for Plugin {
    fn register(&mut self, r: &mut Registrar, _host: &Host) -> PResult<()> {
        r.filter("query_spec", on_query_spec);
        r.shortcode("product_filter", |host, attrs, _content, ctx| form_for_page(host, attrs["id"].as_i64().unwrap_or(0), ctx));
        r.template_fn("product_filter", |host, _args, kw| Ok(json!({"form_html": form_for_page(host, kw["id"].as_i64().unwrap_or(1), &kw["_ctx"])?})));
        r.mcp_tool("catalog.filter_schema", |host, input, _| schema(host, input["form"].as_i64()));
        r.mcp_tool("product_filter.forms_list", |host, _input, _| {
            Ok(json!({"forms": forms::all(host)?.iter().map(|f| json!({"id": f["id"], "name": f["name"], "content_type": f["content_type"], "items": f["items"], "shortcode": format!("[product_filter id=\"{}\"]", f["id"])})).collect::<Vec<_>>()}))
        });
        r.mcp_tool("product_filter.form_save", |host, input, _| {
            let items: Vec<Json> = input["items"].as_array().cloned().unwrap_or_default();
            let (id, warnings) = forms::save(host, input["id"].as_i64(), input["name"].as_str().unwrap_or(""), input["content_type"].as_str().unwrap_or("product"), &items)?;
            Ok(json!({"id": id, "shortcode": format!("[product_filter id=\"{id}\"]"), "warnings": warnings}))
        });
        r.mcp_tool("product_filter.form_delete", |host, input, _| Ok(json!({"deleted": forms::delete(host, input["id"].as_i64().unwrap_or(0))?})));
        r.admin_page(
            AdminPage { id: "product-filters".into(), title: "Filters".into(), menu_title: "Filters".into(), parent: Some("edit?post_type=product".into()), capability: "manage_options".into(), icon: None, position: None },
            admin_page,
        );
        Ok(())
    }
}

wprust_sdk::export_plugin!(Plugin);
