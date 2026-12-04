//! The filter form: a real GET form (works without JavaScript), counts, selected chips and reset.
//! Views of taxonomies: checkbox (optionally a tree with term descriptions), radio, select, color,
//! image, label, hierarchy (chained drop-downs), terms_slider (a range over ordered terms). Numbers:
//! range (two fields) and slider. Flags (stock, sale, featured) and authors are checkboxes, search is
//! a text field. Every section has a title with an optional collapse button and an info tooltip.

use crate::query::{from_base, values};
use wprust_sdk::prelude::*;

pub fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#039;")
}

fn setting(host: &Host, key: &str) -> Json {
    host.setting("product_filter", key).unwrap_or(Json::Null)
}

fn label_of(item: &Json, info: &Json) -> String {
    if let Some(l) = item["label"].as_str() {
        return l.to_string();
    }
    let key = item["key"].as_str().unwrap_or("");
    match item["source"].as_str().unwrap_or("") {
        "price" => "Price".into(),
        "stock" => "In stock".into(),
        "sale" => "On sale".into(),
        "featured" => "Featured".into(),
        "search" => "Search".into(),
        "author" => "Author".into(),
        "meta" => info["meta"].as_array().and_then(|m| m.iter().find(|x| x["key"] == key)).and_then(|m| m["label"].as_str()).map(|l| l.split(" (").next().unwrap_or(l).to_string()).unwrap_or_else(|| key.replace('_', " ")),
        _ => info["taxonomies"].as_array().and_then(|t| t.iter().find(|x| x["id"] == key)).and_then(|t| t["label"].as_str()).map(String::from).unwrap_or_else(|| key.trim_start_matches("pa_").replace('_', " ")),
    }
}

/// Selected slugs of a taxonomy: from the main query (exact) or the URL.
fn selected(main_query: &Json, query: &Json, key: &str) -> Vec<String> {
    let from_spec: Vec<String> = main_query["tax"].as_array().cloned().unwrap_or_default().iter().filter(|t| t["taxonomy"].as_str() == Some(key)).flat_map(|t| t["terms"].as_array().cloned().unwrap_or_default()).filter_map(|v| v.as_str().map(|s| s.to_lowercase())).collect();
    if from_spec.is_empty() {
        values(query, key)
    } else {
        from_spec
    }
}

/// The term of the term archive the form is on, when it belongs to `key` (the core puts it in the
/// main query by id; the visitor's choices come by slug).
fn archive_term(main_query: &Json, key: &str) -> Option<i64> {
    main_query["tax"].as_array()?.iter().filter(|t| t["taxonomy"].as_str() == Some(key)).find_map(|t| t["terms"].as_array()?.first()?.as_i64())
}

/// The descendants of `root`, its children becoming the top level (a category page lists its subcategories).
fn subtree(terms: Vec<Json>, root: i64) -> Vec<Json> {
    let mut ids = vec![root];
    let mut grew = true;
    while grew {
        grew = false;
        for t in &terms {
            let (id, parent) = (t["id"].as_i64().unwrap_or(0), t["parent_id"].as_i64().unwrap_or(0));
            if ids.contains(&parent) && !ids.contains(&id) {
                ids.push(id);
                grew = true;
            }
        }
    }
    terms
        .into_iter()
        .filter(|t| t["id"].as_i64() != Some(root) && ids.contains(&t["id"].as_i64().unwrap_or(0)))
        .map(|mut t| {
            if t["parent_id"].as_i64() == Some(root) {
                t["parent_id"] = json!(0);
            }
            t
        })
        .collect()
}

/// URL of the current page without one value of a parameter (chip "remove" links).
fn without(path: &str, query: &Json, key: &str, value: Option<&str>) -> String {
    let mut pairs: Vec<(String, String)> = Vec::new();
    if let Some(o) = query.as_object() {
        for (k, v) in o {
            if ["paged", "unapproved", "moderation-hash"].contains(&k.as_str()) {
                continue;
            }
            let vals: Vec<String> = match v {
                Json::Array(a) => a.iter().filter_map(|x| x.as_str().map(String::from)).collect(),
                Json::String(s) => vec![s.clone()],
                _ => vec![],
            };
            let mut list: Vec<String> = vals.iter().flat_map(|s| s.split(',')).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
            if k == key {
                match value {
                    Some(val) => list.retain(|x| !x.eq_ignore_ascii_case(val)),
                    None => list.clear(),
                }
            }
            if !list.is_empty() {
                pairs.push((k.clone(), list.join(",")));
            }
        }
    }
    pairs.sort();
    let qs: Vec<String> = pairs.iter().map(|(k, v)| format!("{}={}", enc(k), enc(v))).collect();
    if qs.is_empty() {
        path.to_string()
    } else {
        format!("{path}?{}", qs.join("&"))
    }
}

fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            b',' => ",".into(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// The page the form submits to: the current archive path, first page.
pub fn base_path(ctx: &Json) -> String {
    let p = ctx["path"].as_str().unwrap_or("/");
    match p.find("/page/") {
        Some(i) => p[..i + 1].to_string(),
        None => p.to_string(),
    }
}

/// Path part of an absolute URL ("https://x/shop/" -> "/shop/").
fn path_of(url: &str) -> String {
    match url.find("://") {
        Some(i) => url[i + 3..].find('/').map(|j| url[i + 3 + j..].to_string()).unwrap_or_else(|| "/".into()),
        None => url.to_string(),
    }
}

/// Image of a term: pf_image_url (a path on this site) or the media pf_image (thumbnail size).
fn term_image(host: &Host, term_id: i64) -> Option<String> {
    if let Some(u) = host.meta_get("term", term_id, "pf_image_url").ok().and_then(|v| v.as_str().map(String::from)) {
        if u.starts_with('/') && !u.starts_with("//") && u.len() <= 300 && u.chars().all(|c| c.is_ascii_alphanumeric() || "/-_.%".contains(c)) {
            return Some(u);
        }
    }
    let id = host.meta_get("term", term_id, "pf_image").ok().and_then(|v| v.as_i64()).filter(|i| *i > 0)?;
    let m = host.call("media.get", &json!({"id": id})).ok()?;
    m["sizes"]["thumbnail"]["url"].as_str().or(m["url"].as_str()).map(String::from)
}

fn term_color(host: &Host, term_id: i64, slug: &str) -> String {
    host.meta_get("term", term_id, "pf_color").ok().and_then(|c| c.as_str().map(String::from)).filter(|c| c.starts_with('#') && (c.len() == 4 || c.len() == 7) && c[1..].chars().all(|x| x.is_ascii_hexdigit())).unwrap_or_else(|| guess_color(slug))
}

/// Natural order of names: "D10%" < "D20%" < "D100%".
fn natural_key(s: &str) -> Vec<(u8, u64, String)> {
    let mut out = Vec::new();
    let mut num = String::new();
    let mut txt = String::new();
    for c in s.chars() {
        if c.is_ascii_digit() {
            if !txt.is_empty() {
                out.push((1, 0, std::mem::take(&mut txt).to_lowercase()));
            }
            num.push(c);
        } else {
            if !num.is_empty() {
                out.push((0, std::mem::take(&mut num).parse().unwrap_or(0), String::new()));
            }
            txt.push(c);
        }
    }
    if !num.is_empty() {
        out.push((0, num.parse().unwrap_or(0), String::new()));
    }
    if !txt.is_empty() {
        out.push((1, 0, txt.to_lowercase()));
    }
    out
}

#[derive(Clone, Copy)]
struct Ctx<'a> {
    host: &'a Host,
    form_id: i64,
    show_count: bool,
    hide_empty: bool,
}

fn slug_of(t: &Json) -> String {
    t["slug"].as_str().unwrap_or("").to_lowercase()
}

/// One term row (checkbox / radio / label / color / image).
fn term_row(c: &Ctx, key: &str, view: &str, t: &Json, n: i64, on: bool, show_desc: bool) -> String {
    let slug = slug_of(t);
    let name = t["name"].as_str().unwrap_or("");
    let tid = t["id"].as_i64().unwrap_or(0);
    let input_id = format!("pf-{}-{key}-{tid}", c.form_id);
    let ty = if view == "radio" { "radio" } else { "checkbox" };
    let input = format!("<input type=\"{ty}\" id=\"{input_id}\" name=\"{key}\" value=\"{}\"{}>", esc(&slug), if on { " checked" } else { "" });
    let cnt = if c.show_count { format!(" <span class=\"pf-count\">{n}</span>") } else { String::new() };
    let on_class = if on { " pf-on" } else { "" };
    let empty = if n == 0 && !on { " pf-empty" } else { "" };
    match view {
        "color" => {
            let style = match term_image(c.host, tid) {
                Some(img) => format!("background:url({}) center/cover", esc(&img)),
                None => format!("background:{}", term_color(c.host, tid, &slug)),
            };
            format!("<label class=\"pf-term pf-color{on_class}{empty}\" for=\"{input_id}\" title=\"{} ({n})\">{input}<span class=\"pf-swatch\" style=\"{style}\"></span><span class=\"pf-name\">{}</span>{cnt}</label>", esc(name), esc(name))
        }
        "image" => {
            let pic = match term_image(c.host, tid) {
                Some(img) => format!("<img src=\"{}\" alt=\"\" width=\"120\" height=\"80\">", esc(&img)),
                None => String::new(),
            };
            format!("<label class=\"pf-term pf-image{on_class}{empty}{}\" for=\"{input_id}\" title=\"{} ({n})\">{input}{pic}<span class=\"pf-name\">{}</span>{cnt}</label>", if pic.is_empty() { " pf-noimage" } else { "" }, esc(name), esc(name))
        }
        _ => {
            let desc = t["description"].as_str().map(str::trim).filter(|d| show_desc && !d.is_empty()).map(|d| format!(" <em class=\"pf-desc\">[{}]</em>", esc(&tail(d, 16)))).unwrap_or_default();
            format!("<label class=\"pf-term{}{on_class}{empty}\" for=\"{input_id}\">{input} <span class=\"pf-name\">{}</span>{cnt}{desc}</label>", if view == "label" { " pf-label" } else { "" }, esc(name))
        }
    }
}

/// Rows of a hierarchical checkbox list: (html, something selected inside).
fn branch(terms: &[Json], parent_id: i64, visible: &dyn Fn(&Json) -> bool, row_of: &dyn Fn(&Json) -> String, sel: &[String], depth: usize) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    for t in terms.iter().filter(|t| t["parent_id"].as_i64().unwrap_or(0) == parent_id && visible(t)) {
        let id = t["id"].as_i64().unwrap_or(0);
        let kids = if depth < 4 { branch(terms, id, visible, row_of, sel, depth + 1) } else { vec![] };
        let open = kids.iter().any(|(_, s)| *s);
        let mine = sel.contains(&slug_of(t));
        let html = if kids.is_empty() {
            format!("<li>{}</li>", row_of(t))
        } else {
            format!(
                "<li class=\"pf-has-children\">{}<button type=\"button\" class=\"pf-open-children\" aria-expanded=\"{open}\"><span class=\"screen-reader-text\">Show the subcategories</span></button><ul class=\"pf-children{}\">{}</ul></li>",
                row_of(t),
                if open { "" } else { " pf-hide" },
                kids.iter().map(|(h, _)| h.as_str()).collect::<String>()
            )
        };
        out.push((html, open || mine));
    }
    out
}

/// A section: title (collapse button, tooltip) + body.
fn section(c: &Ctx, it: &Json, key: &str, view: &str, label: &str, body: &str, active: bool) -> String {
    let body_id = format!("pf-{}-{}-body", c.form_id, esc(key));
    let toggle = it["toggle"].as_str().filter(|t| *t == "opened" || *t == "closed");
    let closed = toggle == Some("closed") && !active;
    let tip = it["tooltip"].as_str().filter(|t| !t.trim().is_empty()).map(|t| format!("<span class=\"pf-tip\" tabindex=\"0\" role=\"note\" aria-label=\"{0}\" data-tip=\"{0}\">i</span>", esc(t))).unwrap_or_default();
    let button = match toggle {
        Some(_) => format!("<button type=\"button\" class=\"pf-collapse\" aria-expanded=\"{}\" aria-controls=\"{body_id}\"><span class=\"screen-reader-text\">Show or hide {}</span></button>", !closed, esc(label)),
        None => String::new(),
    };
    let legend = format!("<legend class=\"pf-title\"><span class=\"pf-title-text\">{}</span>{tip}{button}</legend>", esc(label));
    format!("<fieldset class=\"pf-item pf-item--{view} pf-key--{}{}\">{legend}<div class=\"pf-body{}\" id=\"{body_id}\">{body}</div></fieldset>", esc(key), if closed { " pf-closed" } else { "" }, if closed { " pf-hide" } else { "" })
}

/// The numbers of a slider: two range inputs, value bubbles, a scale; hidden (or number) inputs carry the values.
#[allow(clippy::too_many_arguments)]
fn slider(lo: f64, hi: f64, step: f64, vmin: Option<f64>, vmax: Option<f64>, min_key: &str, max_key: &str, label: &str, prefix: &str, postfix: &str, with_inputs: bool) -> String {
    let (cur_lo, cur_hi) = (vmin.unwrap_or(lo).clamp(lo, hi), vmax.unwrap_or(hi).clamp(lo, hi));
    let (label, prefix, postfix) = (esc(label), esc(prefix), esc(postfix));
    let fields = if with_inputs {
        format!(
            "<div class=\"pf-range\"><label><span class=\"screen-reader-text\">{label} from</span><input type=\"number\" class=\"pf-num-lo\" name=\"{min_key}\" value=\"{}\" min=\"{lo}\" max=\"{hi}\" step=\"any\" placeholder=\"{lo}\" inputmode=\"decimal\"></label><label><span class=\"screen-reader-text\">{label} to</span><input type=\"number\" class=\"pf-num-hi\" name=\"{max_key}\" value=\"{}\" min=\"{lo}\" max=\"{hi}\" step=\"any\" placeholder=\"{hi}\" inputmode=\"decimal\"></label></div>",
            vmin.map(fmt_num).unwrap_or_default(),
            vmax.map(fmt_num).unwrap_or_default(),
            lo = fmt_num(lo),
            hi = fmt_num(hi)
        )
    } else {
        format!("<input type=\"hidden\" class=\"pf-num-lo\" name=\"{min_key}\" value=\"{}\"><input type=\"hidden\" class=\"pf-num-hi\" name=\"{max_key}\" value=\"{}\">", vmin.map(fmt_num).unwrap_or_default(), vmax.map(fmt_num).unwrap_or_default())
    };
    let ticks: String = (0..5).map(|i| format!("<span>{}</span>", fmt_num(((lo + (hi - lo) * i as f64 / 4.0) / step).round() * step))).collect();
    format!(
        "<div class=\"pf-slider\" data-min=\"{lo}\" data-max=\"{hi}\" data-step=\"{st}\" data-prefix=\"{prefix}\" data-postfix=\"{postfix}\">{fields}<div class=\"pf-bubbles\" aria-hidden=\"true\"><output class=\"pf-out-lo\">{prefix}{a}{postfix}</output><output class=\"pf-out-hi\">{prefix}{b}{postfix}</output></div><div class=\"pf-track\"><input type=\"range\" class=\"pf-lo\" min=\"{lo}\" max=\"{hi}\" step=\"{st}\" value=\"{a}\" aria-label=\"{label} from\"><input type=\"range\" class=\"pf-hi\" min=\"{lo}\" max=\"{hi}\" step=\"{st}\" value=\"{b}\" aria-label=\"{label} to\"></div><div class=\"pf-grid\" aria-hidden=\"true\">{ticks}</div></div>",
        lo = fmt_num(lo),
        hi = fmt_num(hi),
        st = fmt_num(step),
        a = fmt_num(cur_lo),
        b = fmt_num(cur_hi)
    )
}

/// Chained drop-downs of a hierarchical taxonomy (HUSKY select_hierarchy): level 1 = top terms,
/// each next level = the children of the choice above. Every select carries the parameter; the
/// query keeps only the deepest choice, so it works without JavaScript too.
fn hierarchy(key: &str, label: &str, it: &Json, terms: &[Json], sel: &[String], count_of: &dyn Fn(&str) -> i64, show_count: bool) -> String {
    if terms.is_empty() {
        return String::new();
    }
    let levels: Vec<String> = it["levels"].as_array().map(|l| l.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
    let depth_max = levels.len().clamp(1, 5);
    let depth_of = |t: &Json| {
        let mut d = 0;
        let mut p = t["parent_id"].as_i64().unwrap_or(0);
        while p > 0 && d < 10 {
            d += 1;
            p = terms.iter().find(|x| x["id"].as_i64() == Some(p)).and_then(|x| x["parent_id"].as_i64()).unwrap_or(0);
        }
        d
    };
    // The chosen path: the deepest selected term and its ancestors.
    let mut chain: Vec<&Json> = Vec::new();
    let mut cur = sel.iter().filter_map(|s| terms.iter().find(|t| slug_of(t) == *s)).max_by_key(|t| depth_of(t));
    while let Some(t) = cur {
        chain.insert(0, t);
        let p = t["parent_id"].as_i64().unwrap_or(0);
        cur = if p > 0 { terms.iter().find(|x| x["id"].as_i64() == Some(p)) } else { None };
    }
    let mut out = String::new();
    let mut parent = 0i64;
    for level in 0..depth_max {
        let opts: Vec<&Json> = if level > 0 && parent == 0 { vec![] } else { terms.iter().filter(|t| t["parent_id"].as_i64().unwrap_or(0) == parent && (count_of(&slug_of(t)) > 0 || sel.contains(&slug_of(t)))).collect() };
        let chosen = chain.get(level).copied();
        let name = levels.get(level).cloned().unwrap_or_else(|| label.to_string());
        let disabled = opts.is_empty();
        let options: String = opts
            .iter()
            .map(|t| format!("<option value=\"{}\"{}>{}{}</option>", esc(&slug_of(t)), if chosen.map(|c| c["id"] == t["id"]).unwrap_or(false) { " selected" } else { "" }, esc(t["name"].as_str().unwrap_or("")), if show_count { format!(" ({})", count_of(&slug_of(t))) } else { String::new() }))
            .collect();
        out.push_str(&format!("<select class=\"pf-level\" data-level=\"{level}\"{} aria-label=\"{}\"{}><option value=\"\">{}</option>{options}</select>", if disabled { String::new() } else { format!(" name=\"{key}\"") }, esc(&name), if disabled { " disabled" } else { "" }, esc(&name)));
        parent = chosen.and_then(|c| c["id"].as_i64()).unwrap_or(0);
    }
    format!("<div class=\"pf-hierarchy\">{out}</div>")
}

/// The base query of the form's content type when the page is not its archive (a product page):
/// the whole visible catalog.
fn catalog_spec(content_type: &str) -> Json {
    json!({"type": content_type, "status": "publish", "meta": [{"key": "catalog_visibility", "op": "not_in", "value": ["hidden", "search"]}]})
}

pub fn form_html(host: &Host, form: &Json, ctx: &Json) -> PResult<String> {
    let items: Vec<Json> = form["items"].as_array().cloned().unwrap_or_default();
    let content_type = form["content_type"].as_str().unwrap_or("product");
    let info = host.call("structure.type_info", &json!({"type": content_type}))?;
    let on_archive = crate::types_of(&ctx["main_query"]) == vec![content_type.to_string()];
    let main = if on_archive { ctx["main_query"].clone() } else { catalog_spec(content_type) };
    let query = if on_archive { ctx["query"].clone() } else { json!({}) };
    let path = if on_archive { base_path(ctx) } else { path_of(info["archive_url"].as_str().unwrap_or("/")) };
    let currency = ctx["currency"].as_str().unwrap_or("").to_string();
    let cinfo = host.call("currency.info", &json!({}))?;
    let (counts, ranges) = crate::query::facets(host, &main, &items)?;
    let c = Ctx { host, form_id: form["id"].as_i64().unwrap_or(0), show_count: setting(host, "show_count").as_bool().unwrap_or(true), hide_empty: setting(host, "hide_empty").as_bool().unwrap_or(true) };
    let autosubmit = setting(host, "autosubmit").as_bool().unwrap_or(true);
    let no_reload = setting(host, "no_reload").as_bool().unwrap_or(true);
    let max_default = setting(host, "max_terms_shown").as_u64().unwrap_or(10) as usize;
    let mut html = String::new();
    let mut chips: Vec<String> = Vec::new();
    for it in &items {
        let key = it["key"].as_str().unwrap_or("");
        let view = it["view"].as_str().unwrap_or("checkbox");
        let label = label_of(it, &info);
        let source = it["source"].as_str().unwrap_or("");
        let body: String;
        let active: bool;
        match source {
            "tax" => {
                let orderby = it["orderby"].as_str().unwrap_or("name");
                let mut terms = host.call("terms.list", &json!({"taxonomy": key, "orderby": if orderby == "custom" { "name" } else { orderby }}))?.as_array().cloned().unwrap_or_default();
                // "custom": the term field pf_order (WooCommerce term order), then the name.
                if orderby == "custom" {
                    let mut keyed: Vec<(i64, Json)> = terms.into_iter().map(|t| (host.meta_get("term", t["id"].as_i64().unwrap_or(0), "pf_order").ok().and_then(|v| v.as_i64()).unwrap_or(i64::MAX), t)).collect();
                    keyed.sort_by_key(|(o, _)| *o);
                    terms = keyed.into_iter().map(|(_, t)| t).collect();
                }
                // A section may show values without products (greyed) while the form hides them, or the reverse.
                let c = Ctx { hide_empty: it["hide_empty"].as_bool().unwrap_or(c.hide_empty), ..c };
                if view == "terms_slider" {
                    terms.sort_by_key(|t| natural_key(t["name"].as_str().unwrap_or("")));
                }
                // On a category page the section lists its subcategories (HUSKY); a category without
                // children leaves no section. Flat taxonomies (tags) keep all their terms.
                let hierarchical = info["taxonomies"].as_array().and_then(|l| l.iter().find(|t| t["id"].as_str() == Some(key))).and_then(|t| t["hierarchical"].as_bool()).unwrap_or(false);
                if let Some(root) = archive_term(&main, key).filter(|_| hierarchical) {
                    terms = subtree(terms, root);
                    if terms.is_empty() {
                        continue;
                    }
                }
                let sel = selected(&main, &query, key);
                active = !sel.is_empty();
                let facet: Vec<Json> = counts.get(key).and_then(|v| v.as_array().cloned()).unwrap_or_default();
                let count_of = |slug: &str| facet.iter().find(|f| f["value"].as_str() == Some(slug)).and_then(|f| f["count"].as_i64()).unwrap_or(0);
                if view != "terms_slider" {
                    for t in terms.iter().filter(|t| sel.contains(&slug_of(t))) {
                        chips.push(format!("<a class=\"pf-chip\" rel=\"nofollow\" href=\"{}\">{}: {} <span aria-hidden=\"true\">&times;</span><span class=\"screen-reader-text\">remove</span></a>", esc(&without(&path, &query, key, Some(&slug_of(t)))), esc(&label), esc(t["name"].as_str().unwrap_or(""))));
                    }
                }
                match view {
                    "hierarchy" => {
                        body = hierarchy(key, &label, it, &terms, &sel, &count_of, c.show_count);
                        if body.is_empty() {
                            continue;
                        }
                    }
                    "terms_slider" => {
                        let used: Vec<&Json> = terms.iter().filter(|t| !c.hide_empty || count_of(&slug_of(t)) > 0 || sel.contains(&slug_of(t))).collect();
                        if used.len() < 2 {
                            continue;
                        }
                        let slugs: Vec<String> = used.iter().map(|t| slug_of(t)).collect();
                        let names: Vec<String> = used.iter().map(|t| t["name"].as_str().unwrap_or("").replace('|', "/")).collect();
                        let idx: Vec<usize> = slugs.iter().enumerate().filter(|(_, s)| sel.contains(s)).map(|(i, _)| i).collect();
                        let last = slugs.len() - 1;
                        let (a, b) = (idx.first().copied().unwrap_or(0), idx.last().copied().unwrap_or(last));
                        if !idx.is_empty() {
                            chips.push(format!("<a class=\"pf-chip\" rel=\"nofollow\" href=\"{}\">{}: {}–{} <span aria-hidden=\"true\">&times;</span></a>", esc(&without(&path, &query, key, None)), esc(&label), esc(&names[a]), esc(&names[b])));
                        }
                        // At most about six scale labels (every second one of ten).
                        let every = names.len().div_ceil(6).max(1);
                        let ticks: String = names.iter().enumerate().filter(|(i, _)| i % every == 0).map(|(_, n)| format!("<span>{}</span>", esc(n))).collect();
                        body = format!(
                            "<div class=\"pf-slider pf-terms-slider\" data-min=\"0\" data-max=\"{last}\" data-step=\"1\" data-values=\"{}\" data-labels=\"{}\"><input type=\"hidden\" class=\"pf-terms-value\" name=\"{key}\" value=\"{}\"><div class=\"pf-bubbles\" aria-hidden=\"true\"><output class=\"pf-out-lo\">{}</output><output class=\"pf-out-hi\">{}</output></div><div class=\"pf-track\"><input type=\"range\" class=\"pf-lo\" min=\"0\" max=\"{last}\" step=\"1\" value=\"{a}\" aria-label=\"{lab} from\"><input type=\"range\" class=\"pf-hi\" min=\"0\" max=\"{last}\" step=\"1\" value=\"{b}\" aria-label=\"{lab} to\"></div><div class=\"pf-grid\" aria-hidden=\"true\">{ticks}</div></div>",
                            esc(&slugs.join(",")),
                            esc(&names.join("|")),
                            esc(&if idx.is_empty() { String::new() } else { slugs[a..=b].join(",") }),
                            esc(&names[a]),
                            esc(&names[b]),
                            lab = esc(&label)
                        );
                    }
                    "select" => {
                        let mut opts = String::new();
                        for t in &terms {
                            let slug = slug_of(t);
                            let n = count_of(&slug);
                            let on = sel.contains(&slug);
                            if n == 0 && !on && c.hide_empty {
                                continue;
                            }
                            opts.push_str(&format!("<option value=\"{}\"{}>{}{}</option>", esc(&slug), if on { " selected" } else { "" }, esc(t["name"].as_str().unwrap_or("")), if c.show_count { format!(" ({n})") } else { String::new() }));
                        }
                        if opts.is_empty() {
                            continue;
                        }
                        let ph = it["placeholder"].as_str().unwrap_or("Any");
                        body = format!("<select name=\"{key}\" aria-label=\"{}\"><option value=\"\">{}</option>{opts}</select>", esc(&label), esc(ph));
                    }
                    _ => {
                        // A tree for hierarchical taxonomies with "hierarchy": children open with a + button.
                        let tree = it["hierarchy"].as_bool().unwrap_or(false) && view == "checkbox";
                        let show_desc = it["show_desc"].as_bool().unwrap_or(false);
                        let visible = |t: &Json| !(c.hide_empty && count_of(&slug_of(t)) == 0 && !sel.contains(&slug_of(t)));
                        let row_of = |t: &Json| term_row(&c, key, view, t, count_of(&slug_of(t)), sel.contains(&slug_of(t)), show_desc);
                        let rows: Vec<String> = if tree { branch(&terms, 0, &visible, &row_of, &sel, 0).into_iter().map(|(h, _)| h).collect() } else { terms.iter().filter(|t| visible(t)).map(row_of).collect() };
                        if rows.is_empty() {
                            continue;
                        }
                        let max = it["max_shown"].as_u64().map(|m| m as usize).unwrap_or(max_default);
                        let (open_tag, close_tag) = if tree {
                            ("<ul class=\"pf-terms pf-tree\">", "</ul>")
                        } else if matches!(view, "label" | "color" | "image") {
                            ("<div class=\"pf-terms pf-inline\">", "</div>")
                        } else {
                            ("<div class=\"pf-terms\">", "</div>")
                        };
                        if max > 0 && rows.len() > max {
                            let (head, rest) = rows.split_at(max);
                            body = format!("{open_tag}{}{close_tag}<details class=\"pf-more\"{}><summary>Show more ({})</summary>{open_tag}{}{close_tag}</details>", head.join(""), if rest.iter().any(|r| r.contains(" checked>")) { " open" } else { "" }, rest.len(), rest.join(""));
                        } else {
                            body = format!("{open_tag}{}{close_tag}", rows.join(""));
                        }
                    }
                }
            }
            "price" | "meta" => {
                let (min_key, max_key) = if source == "price" { ("min_price".to_string(), "max_price".to_string()) } else { (format!("{key}_min"), format!("{key}_max")) };
                let r = ranges.get(key).cloned().unwrap_or(Json::Null);
                let (lo, hi) = (r["min"].as_f64().unwrap_or(0.0), r["max"].as_f64().unwrap_or(0.0));
                let symbol = cinfo["currencies"].as_array().and_then(|l| l.iter().find(|x| x["code"].as_str() == Some(currency.as_str()))).and_then(|x| x["symbol"].as_str().or(x["settings"]["symbol"].as_str())).unwrap_or(&currency).to_string();
                let (lo, hi, unit) = if source == "price" { (from_base(&cinfo, &currency, lo).floor(), from_base(&cinfo, &currency, hi).ceil(), symbol) } else { (lo.floor(), hi.ceil(), it["postfix"].as_str().unwrap_or("").to_string()) };
                let (vmin, vmax) = (crate::query::number(&query, &min_key), crate::query::number(&query, &max_key));
                active = vmin.is_some() || vmax.is_some();
                if active {
                    chips.push(format!("<a class=\"pf-chip\" rel=\"nofollow\" href=\"{}\">{}: {}–{} {} <span aria-hidden=\"true\">&times;</span></a>", esc(&without(&path, &strip(&query, &[&min_key, &max_key]), "", None)), esc(&label), vmin.map(fmt_num).unwrap_or_default(), vmax.map(fmt_num).unwrap_or_default(), esc(&unit)));
                }
                if hi <= lo && !active {
                    continue;
                }
                body = if view == "slider" {
                    let step = it["step"].as_f64().filter(|s| *s > 0.0).unwrap_or(1.0);
                    slider(lo, hi.max(lo + step), step, vmin, vmax, &min_key, &max_key, &label, it["prefix"].as_str().unwrap_or(""), &unit, it["inputs"].as_bool().unwrap_or(false))
                } else {
                    format!(
                        "<div class=\"pf-range\"><label><span class=\"screen-reader-text\">{label} from</span><input type=\"number\" name=\"{min_key}\" value=\"{}\" min=\"0\" step=\"any\" placeholder=\"{}\" inputmode=\"decimal\"></label><span class=\"pf-dash\">–</span><label><span class=\"screen-reader-text\">{label} to</span><input type=\"number\" name=\"{max_key}\" value=\"{}\" min=\"0\" step=\"any\" placeholder=\"{}\" inputmode=\"decimal\"></label>{}</div>",
                        vmin.map(fmt_num).unwrap_or_default(),
                        fmt_num(lo),
                        vmax.map(fmt_num).unwrap_or_default(),
                        fmt_num(hi),
                        if unit.is_empty() { String::new() } else { format!("<span class=\"pf-unit\">{}</span>", esc(&unit)) },
                        label = esc(&label)
                    )
                };
            }
            "author" => {
                let sel = values(&query, key);
                active = !sel.is_empty();
                let mut base = main.clone();
                if let Some(o) = base.as_object_mut() {
                    o.remove("authors");
                }
                base["limit"] = json!(500);
                base["page"] = json!(1);
                base["with_meta"] = json!([]);
                let q: QuerySpec = serde_json::from_value(base).map_err(|e| format!("author facet: {e}"))?;
                let mut authors: Vec<(i64, String, i64)> = Vec::new();
                for p in host.query(&q)?.items {
                    let id = p["author"]["id"].as_i64().unwrap_or(0);
                    if id == 0 {
                        continue;
                    }
                    match authors.iter_mut().find(|a| a.0 == id) {
                        Some(a) => a.2 += 1,
                        None => authors.push((id, p["author"]["name"].as_str().unwrap_or("").to_string(), 1)),
                    }
                }
                if authors.is_empty() {
                    continue;
                }
                authors.sort_by_key(|a| a.1.to_lowercase());
                let mut rows = String::new();
                for (id, name, n) in &authors {
                    let on = sel.contains(&id.to_string());
                    if on {
                        chips.push(format!("<a class=\"pf-chip\" rel=\"nofollow\" href=\"{}\">{}: {} <span aria-hidden=\"true\">&times;</span></a>", esc(&without(&path, &query, key, Some(&id.to_string()))), esc(&label), esc(name)));
                    }
                    let input_id = format!("pf-{}-{key}-{id}", c.form_id);
                    rows.push_str(&format!("<label class=\"pf-term{}\" for=\"{input_id}\"><input type=\"checkbox\" id=\"{input_id}\" name=\"{key}\" value=\"{id}\"{}> <span class=\"pf-name\">{}</span>{}</label>", if on { " pf-on" } else { "" }, if on { " checked" } else { "" }, esc(name), if c.show_count { format!(" <span class=\"pf-count\">{n}</span>") } else { String::new() }));
                }
                body = format!("<div class=\"pf-terms\">{rows}</div>");
            }
            "stock" | "sale" | "featured" => {
                let on = crate::query::flag(&query, key);
                if on {
                    chips.push(format!("<a class=\"pf-chip\" rel=\"nofollow\" href=\"{}\">{} <span aria-hidden=\"true\">&times;</span></a>", esc(&without(&path, &query, key, None)), esc(&label)));
                }
                // "count": true shows how many products the flag leaves (HUSKY "On sale(5)").
                let cnt = if c.show_count && it["count"].as_bool().unwrap_or(false) {
                    let mut s = crate::query::apply(host, main.clone(), std::slice::from_ref(it), &json!({ key: "1" }), &currency);
                    s["count_only"] = json!(true);
                    s["limit"] = json!(1);
                    serde_json::from_value::<QuerySpec>(s).ok().and_then(|q| host.query(&q).ok()).map(|r| format!(" <span class=\"pf-count\">{}</span>", r.total)).unwrap_or_default()
                } else {
                    String::new()
                };
                let input_id = format!("pf-{}-{key}", c.form_id);
                html.push_str(&format!("<div class=\"pf-item pf-item--toggle pf-key--{}\"><label class=\"pf-toggle\" for=\"{input_id}\"><input type=\"checkbox\" id=\"{input_id}\" name=\"{key}\" value=\"1\"{}> <span class=\"pf-name\">{}</span>{cnt}</label></div>", esc(key), if on { " checked" } else { "" }, esc(&label)));
                continue;
            }
            "search" => {
                let q = query[key].as_str().unwrap_or("");
                active = !q.is_empty();
                if active {
                    chips.push(format!("<a class=\"pf-chip\" rel=\"nofollow\" href=\"{}\">“{}” <span aria-hidden=\"true\">&times;</span></a>", esc(&without(&path, &query, key, None)), esc(q)));
                }
                body = format!("<input type=\"search\" name=\"{key}\" value=\"{}\" maxlength=\"100\" placeholder=\"{}\" aria-label=\"{}\">", esc(q), esc(&label), esc(&label));
            }
            _ => continue,
        }
        html.push_str(&section(&c, it, key, view, &label, &body, active));
    }
    let keep: String = ["orderby"].iter().filter_map(|k| query[*k].as_str().map(|v| format!("<input type=\"hidden\" name=\"{k}\" value=\"{}\">", esc(v)))).collect();
    let reset = setting(host, "reset_button_text").as_str().unwrap_or("Reset").to_string();
    let filter = setting(host, "filter_button_text").as_str().unwrap_or("Filter").to_string();
    let chips_html = if chips.is_empty() {
        String::new()
    } else {
        format!("<div class=\"pf-chips\" aria-label=\"Selected filters\">{}<a class=\"pf-reset\" rel=\"nofollow\" href=\"{}\">{}</a></div>", chips.join(""), esc(&path), esc(&reset))
    };
    // Away from the archive (a product page) the form goes to the archive with a page load.
    let classes = format!("pf-form{}{}{}", if autosubmit { " pf-autosubmit" } else { "" }, if no_reload && on_archive { " pf-noreload" } else { "" }, if on_archive { "" } else { " pf-elsewhere" });
    let selector = setting(host, "results_selector").as_str().unwrap_or("#content, #primary, main").to_string();
    Ok(format!(
        "<form method=\"get\" action=\"{}\" class=\"{classes}\" role=\"search\" aria-label=\"Product filter\"><span class=\"pf-config\" hidden title=\"{}\"></span>{chips_html}{html}{keep}<div class=\"pf-actions\"><button type=\"submit\" class=\"button pf-submit\">{}</button> <a class=\"pf-reset-link\" rel=\"nofollow\" href=\"{}\">{}</a></div></form>",
        esc(&path),
        esc(&selector),
        esc(&filter),
        esc(&path),
        esc(&reset)
    ))
}

/// The end of a text, from a word start, at most `max` characters ("…ut odio" of a long description).
fn tail(s: &str, max: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max {
        return s.to_string();
    }
    let start = chars.len() - max;
    let rest: String = chars[start..].iter().collect();
    match rest.find(' ') {
        Some(i) if i + 1 < rest.len() && start > 0 && chars[start - 1] != ' ' => rest[i + 1..].to_string(),
        _ => rest,
    }
}

fn strip(query: &Json, keys: &[&str]) -> Json {
    let mut q = query.clone();
    if let Some(o) = q.as_object_mut() {
        for k in keys {
            o.remove(*k);
        }
    }
    q
}

fn fmt_num(v: f64) -> String {
    if v.fract().abs() < 1e-9 {
        format!("{}", v as i64)
    } else {
        format!("{v:.2}")
    }
}

/// A swatch color from common color names when the term has no pf_color.
fn guess_color(slug: &str) -> String {
    let known = [("black", "#111111"), ("white", "#ffffff"), ("red", "#d32f2f"), ("blue", "#1e63d6"), ("green", "#2e7d32"), ("yellow", "#f5c400"), ("orange", "#f57c00"), ("pink", "#e91e8c"), ("purple", "#7b1fa2"), ("grey", "#8a8f98"), ("gray", "#8a8f98"), ("brown", "#795548"), ("beige", "#e8d9b5"), ("navy", "#1a2a5a"), ("violet", "#8e44ad"), ("gold", "#d4af37"), ("silver", "#c0c0c0")];
    known.iter().find(|(n, _)| slug.contains(n)).map(|(_, c)| c.to_string()).unwrap_or_else(|| "#cccccc".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remove_links() {
        let q = json!({"pa_color": "red,blue", "orderby": "price", "paged": "2"});
        assert_eq!(without("/shop/", &q, "pa_color", Some("red")), "/shop/?orderby=price&pa_color=blue");
        assert_eq!(without("/shop/", &q, "pa_color", None), "/shop/?orderby=price");
        assert_eq!(base_path(&json!({"path": "/shop/page/3/"})), "/shop/");
        assert_eq!(guess_color("dark-blue"), "#1e63d6");
        assert_eq!(path_of("https://x.test/shop/"), "/shop/");
    }

    #[test]
    fn natural_order() {
        let mut v = vec!["D100%", "D20%", "D10%", "D90%"];
        v.sort_by_key(|s| natural_key(s));
        assert_eq!(v, vec!["D10%", "D20%", "D90%", "D100%"]);
    }

    #[test]
    fn slider_keeps_values() {
        let h = slider(8.0, 292.0, 1.0, Some(20.0), None, "min_price", "max_price", "Price", "", "€", false);
        assert!(h.contains("name=\"min_price\" value=\"20\""));
        assert!(h.contains("name=\"max_price\" value=\"\""));
        assert!(h.contains("class=\"pf-hi\" min=\"8\" max=\"292\" step=\"1\" value=\"292\""));
    }

    #[test]
    fn hierarchy_chain() {
        let terms = vec![json!({"id": 1, "slug": "ua", "name": "Ukraine", "parent_id": 0}), json!({"id": 2, "slug": "kyiv", "name": "Kyiv", "parent_id": 1}), json!({"id": 3, "slug": "es", "name": "Spain", "parent_id": 0})];
        let h = hierarchy("loc", "Country", &json!({"levels": ["Country", "City", "District"]}), &terms, &["kyiv".into(), "ua".into()], &|_| 1, false);
        assert!(h.contains("<option value=\"ua\" selected>"));
        assert!(h.contains("<option value=\"kyiv\" selected>"));
        assert!(h.contains("data-level=\"2\" aria-label=\"District\" disabled"));
    }

    #[test]
    fn category_page_lists_subcategories() {
        // clothing(1) > man(2) > shirt(3), man > hat(4); jacket(5) has no children.
        let terms = vec![json!({"id": 1, "parent_id": 0}), json!({"id": 2, "parent_id": 1}), json!({"id": 3, "parent_id": 2}), json!({"id": 4, "parent_id": 2}), json!({"id": 5, "parent_id": 0})];
        let man = subtree(terms.clone(), 2);
        assert_eq!(man.iter().map(|t| (t["id"].as_i64().unwrap(), t["parent_id"].as_i64().unwrap())).collect::<Vec<_>>(), vec![(3, 0), (4, 0)]);
        assert_eq!(subtree(terms.clone(), 1).len(), 3);
        assert!(subtree(terms, 5).is_empty());
        let main = json!({"tax": [{"taxonomy": "product_cat", "terms": ["jacket"]}, {"taxonomy": "product_cat", "terms": [2]}]});
        assert_eq!(archive_term(&main, "product_cat"), Some(2));
        assert_eq!(archive_term(&main, "product_tag"), None);
    }
}
