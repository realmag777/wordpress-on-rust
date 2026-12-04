//! Classic widgets (widgets.php): instances of widget types placed in the theme's widget areas.
//! Stored like WordPress: `widgets.sidebars` = {area: ["text-2", "recent-posts-3"], wp_inactive_widgets: [...]}
//! and `widgets.instances` = {id_base: {number: settings}}. The older `widgets.areas` (text blocks per
//! area) is read once as text widgets until the screen saves the new layout.
//!
//! No "Meta" widget: it would print the login link and the admin path is deliberately not public.

use crate::app::App;
use crate::util::html_escape as e;
use anyhow::Result;
use wprust_types::query::{OneOrMany, QuerySpec};
use serde_json::{json, Map, Value as Json};
use std::collections::HashMap;

pub const INACTIVE: &str = "wp_inactive_widgets";

pub struct Kind {
    pub id_base: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    /// CSS class of the front wrapper (WordPress' classname).
    pub class: &'static str,
}

/// The widget types, in the order of the Available Widgets list (alphabetical, as WordPress).
pub const KINDS: &[Kind] = &[
    Kind { id_base: "archives", name: "Archives", description: "A monthly archive of your site’s Posts.", class: "widget_archive" },
    Kind { id_base: "categories", name: "Categories", description: "A list or dropdown of categories.", class: "widget_categories" },
    Kind { id_base: "custom_html", name: "Custom HTML", description: "Arbitrary HTML code.", class: "widget_custom_html" },
    Kind { id_base: "nav_menu", name: "Navigation Menu", description: "Add a navigation menu to your sidebar.", class: "widget_nav_menu" },
    Kind { id_base: "pages", name: "Pages", description: "A list of your site’s Pages.", class: "widget_pages" },
    Kind { id_base: "recent-comments", name: "Recent Comments", description: "Your site’s most recent comments.", class: "widget_recent_comments" },
    Kind { id_base: "recent-posts", name: "Recent Posts", description: "Your site’s most recent Posts.", class: "widget_recent_entries" },
    Kind { id_base: "search", name: "Search", description: "A search form for your site.", class: "widget_search" },
    Kind { id_base: "tag_cloud", name: "Tag Cloud", description: "A cloud of your most used tags.", class: "widget_tag_cloud" },
    Kind { id_base: "text", name: "Text", description: "Arbitrary text.", class: "widget_text" },
];

pub fn kind(id_base: &str) -> Option<&'static Kind> {
    KINDS.iter().find(|k| k.id_base == id_base)
}

/// "recent-posts-3" → ("recent-posts", 3)
pub fn split_id(widget_id: &str) -> Option<(&str, i64)> {
    let (base, n) = widget_id.rsplit_once('-')?;
    let n = n.parse::<i64>().ok()?;
    kind(base).map(|_| (base, n))
}

#[derive(Debug, Clone, Default)]
pub struct State {
    pub sidebars: Map<String, Json>,
    pub instances: Map<String, Json>,
}

impl State {
    pub fn area(&self, id: &str) -> Vec<String> {
        self.sidebars.get(id).and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default()
    }

    pub fn set_area(&mut self, id: &str, ids: Vec<String>) {
        self.sidebars.insert(id.to_string(), json!(ids));
    }

    pub fn instance(&self, widget_id: &str) -> Option<Json> {
        let (base, n) = split_id(widget_id)?;
        self.instances.get(base)?.get(n.to_string())?.clone().into()
    }

    pub fn set_instance(&mut self, base: &str, n: i64, v: Option<Json>) {
        let entry = self.instances.entry(base.to_string()).or_insert_with(|| json!({}));
        if let Some(m) = entry.as_object_mut() {
            match v {
                Some(v) => {
                    m.insert(n.to_string(), v);
                }
                None => {
                    m.remove(&n.to_string());
                }
            }
        }
    }

    /// The next free number of a type (WordPress starts multi widgets at 2).
    pub fn next_number(&self, base: &str) -> i64 {
        let used = self.instances.get(base).and_then(|m| m.as_object()).map(|m| m.keys().filter_map(|k| k.parse::<i64>().ok()).max().unwrap_or(1)).unwrap_or(1);
        let placed = self.sidebars.values().filter_map(|v| v.as_array()).flatten().filter_map(|x| x.as_str()).filter_map(split_id).filter(|(b, _)| *b == base).map(|(_, n)| n).max().unwrap_or(1);
        used.max(placed) + 1
    }
}

/// Current layout; the old text blocks become text widgets.
pub fn load(app: &App) -> State {
    let sidebars = app.settings.get(&app.reg, "widgets", "sidebars").as_object().cloned().unwrap_or_default();
    let instances = app.settings.get(&app.reg, "widgets", "instances").as_object().cloned().unwrap_or_default();
    let mut s = State { sidebars, instances };
    if s.sidebars.is_empty() {
        let legacy = app.settings.get(&app.reg, "widgets", "areas");
        if let Some(areas) = legacy.as_object() {
            let mut n = 2;
            for (area, list) in areas {
                let mut ids = Vec::new();
                for w in list.as_array().cloned().unwrap_or_default() {
                    s.set_instance("text", n, Some(json!({"title": w["title"].as_str().unwrap_or(""), "text": w["html"].as_str().unwrap_or(""), "filter": false})));
                    ids.push(format!("text-{n}"));
                    n += 1;
                }
                s.set_area(area, ids);
            }
        }
    }
    s
}

pub async fn save(app: &App, s: &State) -> Result<()> {
    app.settings.set(app.db(), &app.reg, "widgets", "sidebars", &Json::Object(s.sidebars.clone())).await?;
    app.settings.set(app.db(), &app.reg, "widgets", "instances", &Json::Object(s.instances.clone())).await?;
    Ok(())
}

/// Content types a widget may list (public, with front URLs).
fn listed_types(app: &App) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = app.reg.types.values().filter(|t| t.public && t.id != "attachment" && t.id != "page").map(|t| (t.id.clone(), t.label.clone())).collect();
    v.sort_by_key(|(id, _)| (id != "post", id.clone()));
    v
}

fn default_type(app: &App) -> String {
    listed_types(app).first().map(|(id, _)| id.clone()).unwrap_or_else(|| "post".into())
}

fn default_taxonomy(app: &App, want: &str) -> String {
    if app.reg.taxonomies.contains_key(want) {
        return want.into();
    }
    app.reg.taxonomies.keys().next().cloned().unwrap_or_else(|| want.into())
}

/// Settings from the posted `widget-<id_base>[<n>][field]` values (field → value).
pub fn sanitize(app: &App, base: &str, f: &HashMap<String, String>) -> Json {
    let g = |k: &str| f.get(k).cloned().unwrap_or_default();
    let title = crate::util::strip_tags(g("title").trim());
    let flag = |k: &str| f.get(k).map(|v| !v.is_empty() && v != "0").unwrap_or(false);
    let num = |k: &str, d: i64, max: i64| g(k).trim().parse::<i64>().ok().filter(|v| *v > 0).unwrap_or(d).min(max);
    match base {
        "text" => json!({"title": title, "text": g("text"), "filter": flag("filter")}),
        "custom_html" => json!({"title": title, "content": g("content")}),
        "recent-posts" => {
            let t = g("post_type");
            json!({"title": title, "number": num("number", 5, 50), "show_date": flag("show_date"), "post_type": if app.reg.types.contains_key(&t) { t } else { default_type(app) }})
        }
        "categories" => {
            let t = g("taxonomy");
            json!({"title": title, "count": flag("count"), "hierarchical": flag("hierarchical"), "dropdown": flag("dropdown"), "taxonomy": if app.reg.taxonomies.contains_key(&t) { t } else { default_taxonomy(app, "category") }})
        }
        "pages" => {
            let sortby = match g("sortby").as_str() {
                "post_title" => "post_title",
                "ID" => "ID",
                _ => "menu_order",
            };
            let exclude: Vec<String> = g("exclude").split(',').filter_map(|x| x.trim().parse::<i64>().ok()).map(|x| x.to_string()).collect();
            json!({"title": title, "sortby": sortby, "exclude": exclude.join(",")})
        }
        "archives" => json!({"title": title, "count": flag("count"), "dropdown": flag("dropdown")}),
        "search" => json!({"title": title}),
        "tag_cloud" => {
            let t = g("taxonomy");
            json!({"title": title, "count": flag("count"), "taxonomy": if app.reg.taxonomies.contains_key(&t) { t } else { default_taxonomy(app, "post_tag") }})
        }
        "nav_menu" => json!({"title": title, "nav_menu": g("nav_menu").parse::<i64>().unwrap_or(0)}),
        "recent-comments" => json!({"title": title, "number": num("number", 5, 50)}),
        _ => json!({"title": title}),
    }
}

/// The form fields of one widget (the `widget-content` of the control), WordPress names and ids.
pub fn form(app: &App, t: &dyn Fn(&str) -> String, base: &str, n: &str, inst: &Json) -> String {
    let id = |f: &str| format!("widget-{base}-{n}-{f}");
    let name = |f: &str| format!("widget-{base}[{n}][{f}]");
    let s = |k: &str| inst[k].as_str().unwrap_or("").to_string();
    let b = |k: &str| inst[k].as_bool().unwrap_or(false);
    let text_input = |f: &str, label: &str, v: &str| format!("<p><label for=\"{}\">{}</label>\n<input class=\"widefat\" id=\"{}\" name=\"{}\" type=\"text\" value=\"{}\" /></p>\n", id(f), e(&t(label)), id(f), name(f), e(v));
    let check = |f: &str, label: &str, on: bool| format!("<input type=\"checkbox\" class=\"checkbox\" id=\"{}\" name=\"{}\" value=\"1\"{} />\n<label for=\"{}\">{}</label><br />\n", id(f), name(f), if on { " checked=\"checked\"" } else { "" }, id(f), e(&t(label)));
    let select = |f: &str, label: &str, cur: &str, opts: &[(String, String)]| {
        let o: String = opts.iter().map(|(v, l)| format!("<option value=\"{}\"{}>{}</option>", e(v), if v == cur { " selected=\"selected\"" } else { "" }, e(l))).collect();
        format!("<p><label for=\"{}\">{}</label>\n<select name=\"{}\" id=\"{}\" class=\"widefat\">{o}</select></p>\n", id(f), e(&t(label)), name(f), id(f))
    };
    let title = text_input("title", "Title:", &s("title"));
    match base {
        "text" => format!(
            "{title}<p><label for=\"{}\">{}</label>\n<textarea class=\"widefat\" rows=\"16\" cols=\"20\" id=\"{}\" name=\"{}\">{}</textarea></p>\n<p>{}</p>\n<p class=\"description\">{}</p>\n",
            id("text"), e(&t("Content:")), id("text"), name("text"), e(&s("text")), check("filter", "Automatically add paragraphs", b("filter")),
            e(&t("Shortcodes such as [latest_posts count=\"3\"] are allowed."))
        ),
        "custom_html" => format!("{title}<p><label for=\"{}\">{}</label>\n<textarea class=\"widefat code\" rows=\"16\" cols=\"20\" id=\"{}\" name=\"{}\">{}</textarea></p>\n", id("content"), e(&t("Content:")), id("content"), name("content"), e(&s("content"))),
        "recent-posts" => {
            let cur = inst["post_type"].as_str().map(String::from).unwrap_or_else(|| default_type(app));
            let types: Vec<(String, String)> = listed_types(app).into_iter().map(|(k, l)| (k, t(&l))).collect();
            format!(
                "{title}{}<p><label for=\"{}\">{}</label>\n<input class=\"tiny-text\" id=\"{}\" name=\"{}\" type=\"number\" step=\"1\" min=\"1\" value=\"{}\" size=\"3\" /></p>\n<p>{}</p>\n",
                select("post_type", "Content type:", &cur, &types), id("number"), e(&t("Number of posts to show:")), id("number"), name("number"),
                inst["number"].as_i64().unwrap_or(5), check("show_date", "Display post date?", b("show_date"))
            )
        }
        "categories" => {
            let cur = inst["taxonomy"].as_str().map(String::from).unwrap_or_else(|| default_taxonomy(app, "category"));
            let mut taxes: Vec<(String, String)> = app.reg.taxonomies.iter().map(|(k, x)| (k.clone(), t(&x.label))).collect();
            taxes.sort();
            format!(
                "{title}{}<p>{}{}{}</p>\n",
                select("taxonomy", "Taxonomy:", &cur, &taxes), check("dropdown", "Display as dropdown", b("dropdown")), check("count", "Show post counts", b("count")),
                check("hierarchical", "Show hierarchy", b("hierarchical"))
            )
        }
        "pages" => {
            let opts = [("post_title", "Page title"), ("menu_order", "Page order"), ("ID", "Page ID")].iter().map(|(v, l)| (v.to_string(), t(l))).collect::<Vec<_>>();
            format!(
                "{title}{}<p><label for=\"{}\">{}</label>\n<input type=\"text\" value=\"{}\" name=\"{}\" id=\"{}\" class=\"widefat\" /><br />\n<small>{}</small></p>\n",
                select("sortby", "Sort by:", inst["sortby"].as_str().unwrap_or("menu_order"), &opts), id("exclude"), e(&t("Exclude:")), e(&s("exclude")), name("exclude"), id("exclude"),
                e(&t("Page IDs, separated by commas."))
            )
        }
        "archives" => format!("{title}<p>{}{}</p>\n", check("dropdown", "Display as dropdown", b("dropdown")), check("count", "Show post counts", b("count"))),
        "tag_cloud" => {
            let cur = inst["taxonomy"].as_str().map(String::from).unwrap_or_else(|| default_taxonomy(app, "post_tag"));
            let mut taxes: Vec<(String, String)> = app.reg.taxonomies.iter().map(|(k, x)| (k.clone(), t(&x.label))).collect();
            taxes.sort();
            format!("{title}{}<p>{}</p>\n", select("taxonomy", "Taxonomy:", &cur, &taxes), check("count", "Show tag counts", b("count")))
        }
        "nav_menu" => {
            let menus = crate::menus::all(app);
            if menus.is_empty() {
                return format!("<p class=\"nav-menu-widget-no-menus-message\">{}</p>\n{title}", e(&t("No menus have been created yet.")));
            }
            let mut opts = vec![("0".to_string(), format!("— {} —", t("Select")))];
            opts.extend(menus.iter().map(|m| (m["id"].as_i64().unwrap_or(0).to_string(), m["name"].as_str().unwrap_or("").to_string())));
            format!("{title}{}", select("nav_menu", "Select Menu:", &inst["nav_menu"].as_i64().unwrap_or(0).to_string(), &opts))
        }
        "recent-comments" => format!(
            "{title}<p><label for=\"{}\">{}</label>\n<input class=\"tiny-text\" id=\"{}\" name=\"{}\" type=\"number\" step=\"1\" min=\"1\" value=\"{}\" size=\"3\" /></p>\n",
            id("number"), e(&t("Number of comments to show:")), id("number"), name("number"), inst["number"].as_i64().unwrap_or(5)
        ),
        _ => title,
    }
}

/// Default instance of a freshly added widget.
pub fn defaults(app: &App, base: &str) -> Json {
    sanitize(app, base, &HashMap::from([("filter".to_string(), if base == "text" { "1".to_string() } else { String::new() })]))
}

/// One rendered widget for themes: {id, class, title, html, kind}. Text and Custom HTML return their raw
/// HTML with `raw: true`; the caller sanitizes it and runs shortcodes.
pub async fn render_area(app: &App, area: &str, lang: Option<&str>) -> Result<Vec<Json>> {
    let s = load(app);
    let locale = app.cfg().locale_for(lang.unwrap_or(&app.cfg().site.default_language));
    let t = |x: &str| app.i18n.t(x, "default", &locale);
    let mut out = Vec::new();
    for wid in s.area(area) {
        let Some((base, _)) = split_id(&wid) else { continue };
        let Some(k) = kind(base) else { continue };
        let inst = s.instance(&wid).unwrap_or_else(|| defaults(app, base));
        let title = inst["title"].as_str().unwrap_or("").to_string();
        let default_title = match base {
            "archives" | "categories" | "pages" | "recent-comments" | "recent-posts" => t(k.name),
            "tag_cloud" => {
                let tax = inst["taxonomy"].as_str().unwrap_or("post_tag");
                app.reg.taxonomies.get(tax).map(|x| t(&x.label)).unwrap_or_else(|| t("Tags"))
            }
            _ => String::new(),
        };
        let title = if title.is_empty() { default_title } else { title };
        let (html, raw) = match render_one(app, base, &inst, lang, &t).await {
            Ok(v) => v,
            Err(err) => {
                tracing::warn!("widget {wid}: {err:#}");
                continue;
            }
        };
        if html.is_empty() && !raw {
            continue;
        }
        out.push(json!({"id": wid, "kind": base, "class": k.class, "title": title, "html": html, "raw": raw}));
    }
    Ok(out)
}

async fn render_one(app: &App, base: &str, inst: &Json, lang: Option<&str>, t: &(dyn Fn(&str) -> String + Sync)) -> Result<(String, bool)> {
    let b = |k: &str| inst[k].as_bool().unwrap_or(false);
    Ok(match base {
        "text" => {
            let text = inst["text"].as_str().unwrap_or("");
            let body = if b("filter") { crate::util::autop(text) } else { text.to_string() };
            (format!("<div class=\"textwidget\">{body}</div>"), true)
        }
        "custom_html" => (format!("<div class=\"textwidget custom-html-widget\">{}</div>", inst["content"].as_str().unwrap_or("")), true),
        "search" => (
            format!(
                "<form role=\"search\" method=\"get\" class=\"search-form\" action=\"{}\"><label><span class=\"screen-reader-text\">{}</span><input type=\"search\" class=\"search-field\" placeholder=\"{}\" value=\"\" name=\"s\" /></label><input type=\"submit\" class=\"search-submit\" value=\"{}\" /></form>",
                e(&crate::content::home_url(app, lang)), e(&t("Search for:")), e(&t("Search &hellip;")).replace("&amp;hellip;", "&hellip;"), e(&t("Search"))
            ),
            false,
        ),
        "recent-posts" => {
            let ty = inst["post_type"].as_str().map(String::from).unwrap_or_else(|| default_type(app));
            let r = crate::query::run(app, &QuerySpec { types: Some(OneOrMany::One(ty)), order: Some("date_desc".into()), limit: Some(inst["number"].as_u64().unwrap_or(5).clamp(1, 50) as u32), lang: lang.map(String::from), ..Default::default() }).await?;
            if r.items.is_empty() {
                return Ok((String::new(), false));
            }
            let li: String = r.items.iter().map(|p| {
                let date = if b("show_date") { format!(" <span class=\"post-date\">{}</span>", e(p["date_display"].as_str().unwrap_or(""))) } else { String::new() };
                format!("<li><a href=\"{}\">{}</a>{date}</li>", e(p["url"].as_str().unwrap_or("")), e(p["title_raw"].as_str().filter(|x| !x.is_empty()).unwrap_or("(no title)")))
            }).collect();
            (format!("<ul>{li}</ul>"), false)
        }
        "pages" => {
            let order = match inst["sortby"].as_str() {
                Some("post_title") => "title_asc",
                Some("ID") => "id_asc",
                _ => "menu_order_asc",
            };
            let exclude: Vec<i64> = inst["exclude"].as_str().unwrap_or("").split(',').filter_map(|x| x.trim().parse().ok()).collect();
            let r = crate::query::run(app, &QuerySpec { types: Some(OneOrMany::One("page".into())), order: Some(order.into()), limit: Some(200), lang: lang.map(String::from), ..Default::default() }).await?;
            let items: Vec<&Json> = r.items.iter().filter(|p| !exclude.contains(&p["id"].as_i64().unwrap_or(0))).collect();
            fn tree(items: &[&Json], parent: i64, depth: usize) -> String {
                let kids: Vec<&&Json> = items.iter().filter(|p| p["parent_id"].as_i64().unwrap_or(0) == parent).collect();
                kids.iter().map(|p| {
                    let id = p["id"].as_i64().unwrap_or(0);
                    let sub = if depth < 8 { tree(items, id, depth + 1) } else { String::new() };
                    let sub = if sub.is_empty() { sub } else { format!("<ul class=\"children\">{sub}</ul>") };
                    format!("<li class=\"page_item page-item-{id}{}\"><a href=\"{}\">{}</a>{sub}</li>", if sub.is_empty() { "" } else { " page_item_has_children" }, e(p["url"].as_str().unwrap_or("")), e(p["title_raw"].as_str().unwrap_or("")))
                }).collect()
            }
            // Pages whose parent is excluded or missing are shown at the top level.
            let ids: Vec<i64> = items.iter().filter_map(|p| p["id"].as_i64()).collect();
            let fixed: Vec<Json> = items.iter().map(|p| {
                let mut p = (*p).clone();
                if !ids.contains(&p["parent_id"].as_i64().unwrap_or(0)) {
                    p["parent_id"] = json!(0);
                }
                p
            }).collect();
            let refs: Vec<&Json> = fixed.iter().collect();
            let html = tree(&refs, 0, 0);
            if html.is_empty() { (String::new(), false) } else { (format!("<ul>{html}</ul>"), false) }
        }
        "categories" | "tag_cloud" => {
            let tax = inst["taxonomy"].as_str().map(String::from).unwrap_or_else(|| default_taxonomy(app, if base == "categories" { "category" } else { "post_tag" }));
            if !app.reg.taxonomies.contains_key(&tax) {
                return Ok((String::new(), false));
            }
            let terms = crate::content::terms_list(app, &tax, &crate::content::TermListArgs { hide_empty: true, orderby: Some("name".into()), ..Default::default() }).await?;
            if terms.is_empty() {
                return Ok((String::new(), false));
            }
            if base == "tag_cloud" {
                // WordPress' wp_generate_tag_cloud: 8pt..22pt by count.
                let (min, max) = terms.iter().fold((i64::MAX, 0), |(a, z), x| (a.min(x.count), z.max(x.count)));
                let spread = (max - min).max(1) as f64;
                let links: Vec<String> = terms.iter().take(45).map(|x| {
                    let size = 8.0 + (x.count - min) as f64 * 14.0 / spread;
                    let count = if b("count") { format!("<span class=\"tag-link-count\"> ({})</span>", x.count) } else { String::new() };
                    format!("<a href=\"{}\" class=\"tag-cloud-link tag-link-{}\" style=\"font-size: {:.1}pt;\" aria-label=\"{} ({})\">{}{count}</a>", e(&crate::content::term_url(app, x, lang)), x.id, size, e(&x.name), x.count, e(&x.name))
                }).collect();
                (format!("<div class=\"tagcloud\">{}</div>", links.join("\n")), false)
            } else if b("dropdown") {
                let opts: String = terms.iter().map(|x| format!("<option class=\"level-0\" value=\"{}\">{}{}</option>", e(&crate::content::term_url(app, x, lang)), e(&x.name), if b("count") { format!("&nbsp;&nbsp;({})", x.count) } else { String::new() })).collect();
                (format!("<select class=\"postform\" aria-label=\"{}\" onchange=\"if(this.value)location.href=this.value\"><option value=\"\">{}</option>{opts}</select>", e(&t("Categories")), e(&t("Select Category"))), false)
            } else {
                let ids: Vec<i64> = terms.iter().map(|x| x.id).collect();
                let hier = b("hierarchical");
                fn tree(app: &App, terms: &[crate::content::Term], ids: &[i64], parent: i64, hier: bool, count: bool, lang: Option<&str>, depth: usize) -> String {
                    terms.iter().filter(|x| !hier || (if ids.contains(&x.parent_id) { x.parent_id } else { 0 }) == parent).map(|x| {
                        let sub = if hier && depth < 8 { tree(app, terms, ids, x.id, hier, count, lang, depth + 1) } else { String::new() };
                        let sub = if sub.is_empty() { sub } else { format!("<ul class=\"children\">{sub}</ul>") };
                        format!("<li class=\"cat-item cat-item-{}\"><a href=\"{}\">{}</a>{}{sub}</li>", x.id, e(&crate::content::term_url(app, x, lang)), e(&x.name), if count { format!(" ({})", x.count) } else { String::new() })
                    }).collect()
                }
                (format!("<ul>{}</ul>", tree(app, &terms, &ids, 0, hier, b("count"), lang, 0)), false)
            }
        }
        "archives" => {
            let types: Vec<String> = app.reg.types.values().filter(|x| x.public && x.id != "page" && x.id != "attachment").map(|x| x.id.clone()).collect();
            if types.is_empty() {
                return Ok((String::new(), false));
            }
            let db = crate::content::db_for(app, &types[0]);
            let ym = db.dialect().year_month("created");
            let marks = vec!["?"; types.len()].join(",");
            let rows = db
                .query(&format!("SELECT {ym} AS ym, COUNT(*) AS c FROM bs_posts WHERE status = 'publish' AND type IN ({marks}) GROUP BY {ym} ORDER BY ym DESC LIMIT 120"), &types.iter().map(|x| x.as_str().into()).collect::<Vec<_>>())
                .await?;
            if rows.is_empty() {
                return Ok((String::new(), false));
            }
            let months = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
            let base_url = crate::content::home_url(app, lang);
            let base_url = base_url.trim_end_matches('/');
            let entries: Vec<(String, String, i64)> = rows.iter().filter_map(|r| {
                let ym = r.str("ym");
                let (y, m) = ym.split_once('-')?;
                let mi: usize = m.parse().ok()?;
                Some((format!("{base_url}/{y}/{m}/"), format!("{} {y}", t(months.get(mi.wrapping_sub(1))?)), r.i64("c")))
            }).collect();
            if b("dropdown") {
                let opts: String = entries.iter().map(|(u, l, c)| format!("<option value=\"{}\">{}{}</option>", e(u), e(l), if b("count") { format!(" &nbsp;({c})") } else { String::new() })).collect();
                (format!("<select aria-label=\"{}\" onchange=\"if(this.value)location.href=this.value\"><option value=\"\">{}</option>{opts}</select>", e(&t("Archives")), e(&t("Select Month"))), false)
            } else {
                let li: String = entries.iter().map(|(u, l, c)| format!("<li><a href=\"{}\">{}</a>{}</li>", e(u), e(l), if b("count") { format!("&nbsp;({c})") } else { String::new() })).collect();
                (format!("<ul>{li}</ul>"), false)
            }
        }
        "nav_menu" => {
            let id = inst["nav_menu"].as_i64().unwrap_or(0);
            match crate::menus::menu_tree(app, id, lang).await {
                Some(tree) if !tree.is_empty() => {
                    fn ul(items: &[Json], depth: usize) -> String {
                        items.iter().map(|it| {
                            let kids = it["children"].as_array().cloned().unwrap_or_default();
                            let sub = if kids.is_empty() || depth > 8 { String::new() } else { format!("<ul class=\"sub-menu\">{}</ul>", ul(&kids, depth + 1)) };
                            let target = if it["target"].as_str() == Some("_blank") { " target=\"_blank\" rel=\"noopener\"" } else { "" };
                            format!("<li class=\"menu-item menu-item-{}{}\"><a href=\"{}\"{target}>{}</a>{sub}</li>", it["id"], if sub.is_empty() { "" } else { " menu-item-has-children" }, e(it["url"].as_str().unwrap_or("")), e(it["title"].as_str().unwrap_or("")))
                        }).collect()
                    }
                    (format!("<div class=\"menu-container\"><ul class=\"menu\">{}</ul></div>", ul(&tree, 0)), false)
                }
                _ => (String::new(), false),
            }
        }
        "recent-comments" => {
            let n = inst["number"].as_u64().unwrap_or(5).clamp(1, 50) as u32;
            let (list, _) = crate::comments::list(app, &crate::comments::ListArgs { status: Some("approved".into()), per_page: Some(n), ..Default::default() }).await?;
            let ids: Vec<i64> = list.iter().map(|c| c.post_id).collect();
            let posts = if ids.is_empty() { vec![] } else { crate::query::run(app, &QuerySpec { ids: Some(ids), limit: Some(100), lang: lang.map(String::from), ..Default::default() }).await?.items };
            let li: String = list.iter().filter_map(|c| {
                let p = posts.iter().find(|p| p["id"].as_i64() == Some(c.post_id))?;
                let author = if c.author.is_empty() { t("Anonymous") } else { c.author.clone() };
                Some(format!(
                    "<li class=\"recentcomments\">{}</li>",
                    t("%1$s on %2$s")
                        .replace("%1$s", &format!("<span class=\"comment-author-link\">{}</span>", e(&author)))
                        .replace("%2$s", &format!("<a href=\"{}#comment-{}\">{}</a>", e(p["url"].as_str().unwrap_or("")), c.id, e(p["title_raw"].as_str().unwrap_or(""))))
                ))
            }).collect();
            if li.is_empty() { (String::new(), false) } else { (format!("<ul id=\"recentcomments\">{li}</ul>"), false) }
        }
        _ => (String::new(), false),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids() {
        assert_eq!(split_id("recent-posts-3"), Some(("recent-posts", 3)));
        assert_eq!(split_id("text-12"), Some(("text", 12)));
        assert_eq!(split_id("nope-2"), None);
        assert_eq!(split_id("text-x"), None);
    }

    #[test]
    fn next_number_counts_placed_and_stored() {
        let mut s = State::default();
        assert_eq!(s.next_number("text"), 2);
        s.set_instance("text", 4, Some(json!({})));
        s.set_area("sidebar", vec!["text-7".into()]);
        assert_eq!(s.next_number("text"), 8);
        assert_eq!(s.next_number("search"), 2);
    }
}
