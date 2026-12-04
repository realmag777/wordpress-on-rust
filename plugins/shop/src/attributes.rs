//! Global product attributes (WooCommerce "Products > Attributes"): rows of the `attributes`
//! table become taxonomies `pa_<name>` through the taxonomy pattern of plugin.json; a new
//! attribute is applied by a graceful restart of the site.

use crate::catalog::esc;
use wprust_sdk::prelude::*;

pub fn list(host: &Host) -> PResult<Vec<Json>> {
    host.table_select("attributes", &json!({}), Some("name"), Some(500))
}

/// Label of a global attribute taxonomy ("pa_color" -> "Color").
pub fn label_of(host: &Host, tax: &str) -> Option<String> {
    let name = tax.strip_prefix("pa_")?;
    host.table_select("attributes", &json!({"name": name}), None, Some(1)).ok()?.first()?["label"].as_str().map(String::from)
}

pub fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 28 && name.starts_with(|c: char| c.is_ascii_lowercase()) && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// Creates or renames an attribute; returns (id, created).
pub fn save(host: &Host, name: &str, label: &str, orderby: &str) -> PResult<(i64, bool)> {
    if !valid_name(name) {
        return Err("the attribute slug must be 1-28 lowercase latin letters, digits or _".into());
    }
    let label = label.trim();
    if label.is_empty() {
        return Err("the attribute name is required".into());
    }
    let orderby = if ["menu_order", "name", "name_num", "id"].contains(&orderby) { orderby } else { "menu_order" };
    match host.table_select("attributes", &json!({"name": name}), None, Some(1))?.first() {
        Some(row) => {
            let id = row["id"].as_i64().unwrap_or(0);
            host.table_update("attributes", &json!({"label": label, "orderby": orderby}), &json!({"id": id}))?;
            Ok((id, false))
        }
        None => {
            let id = host.table_insert("attributes", &json!({"name": name, "label": label, "type": "select", "orderby": orderby, "public": true}))?;
            Ok((id, true))
        }
    }
}

/// Terms of an attribute taxonomy.
pub fn terms(host: &Host, tax: &str) -> Vec<Json> {
    host.call("terms.list", &json!({"taxonomy": tax})).ok().and_then(|v| v.as_array().cloned()).unwrap_or_default()
}

/// Adds terms by name (existing names are kept).
pub fn add_terms(host: &Host, tax: &str, names: &[String]) -> PResult<usize> {
    let have: Vec<String> = terms(host, tax).iter().filter_map(|t| t["name"].as_str().map(|s| s.to_lowercase())).collect();
    let mut n = 0;
    for name in names.iter().map(|s| s.trim()).filter(|s| !s.is_empty()) {
        if have.contains(&name.to_lowercase()) {
            continue;
        }
        host.call("terms.save", &json!({"taxonomy": tax, "name": name}))?;
        n += 1;
    }
    Ok(n)
}

pub fn delete(host: &Host, id: i64) -> PResult<()> {
    let Some(row) = host.table_select("attributes", &json!({"id": id}), None, Some(1))?.into_iter().next() else { return Err("attribute not found".into()) };
    let tax = format!("pa_{}", row["name"].as_str().unwrap_or(""));
    for t in terms(host, &tax) {
        if let Some(tid) = t["id"].as_i64() {
            host.call("terms.delete", &json!({"id": tid}))?;
        }
    }
    host.table_delete("attributes", &json!({"id": id}))?;
    Ok(())
}

/// The Attributes screen (like WooCommerce): add form on the left, the table on the right.
pub fn page(host: &Host, req: AdminPageRequest) -> PResult<AdminPageResponse> {
    let input = &req.input;
    let mut notice = None;
    if req.method == "POST" {
        let r = match input["action"].as_str().unwrap_or("save") {
            "delete" => delete(host, input["id"].as_i64().unwrap_or(0)).map(|_| "Attribute deleted.".to_string()),
            _ => save(host, input["name"].as_str().unwrap_or("").trim(), input["label"].as_str().unwrap_or(""), input["orderby"].as_str().unwrap_or("menu_order")).map(|(_, created)| {
                if created {
                    "Attribute added. The site restarts in the background to register it (a few seconds), then configure its terms.".to_string()
                } else {
                    "Attribute updated.".to_string()
                }
            }),
        };
        match r {
            Ok(m) => {
                host.call("structure.reload", &json!({}))?;
                notice = Some(m);
            }
            Err(e) => notice = Some(format!("Error: {e}")),
        }
    }
    let rows = list(host)?;
    let edit = input["edit"].as_i64().and_then(|id| rows.iter().find(|r| r["id"].as_i64() == Some(id)).cloned());
    let mut table = String::new();
    for r in &rows {
        let name = r["name"].as_str().unwrap_or("");
        let tax = format!("pa_{name}");
        let tl = terms(host, &tax);
        let names: Vec<String> = tl.iter().take(12).filter_map(|t| t["name"].as_str().map(esc)).collect();
        table.push_str(&format!(
            "<tr><td class=\"column-primary\"><strong><a href=\"edit-tags?taxonomy={tax}&amp;post_type=product\">{label}</a></strong><div class=\"row-actions\"><span class=\"edit\"><a href=\"plugin?page=shop-attributes&amp;edit={id}\">Edit</a> | </span><span class=\"delete\"><form method=\"post\" style=\"display:inline\"><input type=\"hidden\" name=\"_wpnonce\" value=\"{nonce}\"><input type=\"hidden\" name=\"action\" value=\"delete\"><input type=\"hidden\" name=\"id\" value=\"{id}\"><button type=\"submit\" class=\"button-link delete\">Delete</button></form></span></div></td><td><code>{name}</code></td><td>{order}</td><td>{terms}{more} <a class=\"configure-terms\" href=\"edit-tags?taxonomy={tax}&amp;post_type=product\">Configure terms</a></td></tr>",
            label = esc(r["label"].as_str().unwrap_or("")),
            id = r["id"],
            nonce = esc(&req.nonce),
            order = esc(r["orderby"].as_str().unwrap_or("")),
            terms = names.join(", "),
            more = if tl.len() > 12 { format!(" … ({})", tl.len()) } else { String::new() },
        ));
    }
    if table.is_empty() {
        table = "<tr><td colspan=\"4\">No attributes currently exist.</td></tr>".into();
    }
    let (fname, flabel, forder, heading, button) = match &edit {
        Some(r) => (r["name"].as_str().unwrap_or("").to_string(), r["label"].as_str().unwrap_or("").to_string(), r["orderby"].as_str().unwrap_or("menu_order").to_string(), "Edit attribute", "Update"),
        None => (String::new(), String::new(), "menu_order".to_string(), "Add new attribute", "Add attribute"),
    };
    let order_opts: String = [("menu_order", "Custom ordering"), ("name", "Name"), ("name_num", "Name (numeric)"), ("id", "Term ID")]
        .iter()
        .map(|(v, l)| format!("<option value=\"{v}\"{}>{l}</option>", if forder == *v { " selected" } else { "" }))
        .collect();
    let html = format!(
        "<p>Attributes let you define extra product data, such as size or color. You can use these attributes in the shop sidebar using the product filter.</p>\
         <div id=\"col-container\" class=\"wp-clearfix\"><div id=\"col-left\"><div class=\"col-wrap\"><div class=\"form-wrap\"><h2>{heading}</h2>\
         <form method=\"post\"><input type=\"hidden\" name=\"_wpnonce\" value=\"{nonce}\"><input type=\"hidden\" name=\"action\" value=\"save\">\
         <div class=\"form-field\"><label for=\"attribute_label\">Name</label><input name=\"label\" id=\"attribute_label\" type=\"text\" value=\"{flabel}\" maxlength=\"200\" required><p class=\"description\">Name for the attribute (shown on the front-end).</p></div>\
         <div class=\"form-field\"><label for=\"attribute_name\">Slug</label><input name=\"name\" id=\"attribute_name\" type=\"text\" value=\"{fname}\" maxlength=\"28\" pattern=\"[a-z][a-z0-9_]{{0,27}}\"{ro} required><p class=\"description\">Unique slug/reference for the attribute; must be no more than 28 characters.</p></div>\
         <div class=\"form-field\"><label for=\"attribute_orderby\">Default sort order</label><select name=\"orderby\" id=\"attribute_orderby\">{order_opts}</select></div>\
         <p class=\"submit\"><button type=\"submit\" class=\"button button-primary\">{button}</button></p></form></div></div></div>\
         <div id=\"col-right\"><div class=\"col-wrap\"><table class=\"widefat attributes-table wp-list-table ui-sortable\"><thead><tr><th scope=\"col\">Name</th><th scope=\"col\">Slug</th><th scope=\"col\">Order by</th><th scope=\"col\">Terms</th></tr></thead><tbody>{table}</tbody></table></div></div></div>",
        nonce = esc(&req.nonce),
        flabel = esc(&flabel),
        fname = esc(&fname),
        ro = if edit.is_some() { " readonly" } else { "" },
    );
    Ok(AdminPageResponse { html, redirect: None, notice })
}
