//! Front-end routing like WordPress: the URL is resolved to a query, the
//! template is chosen by the WordPress template hierarchy and rendered with
//! the active theme (constitution 7.2, 8.2).

use crate::app::App;
use crate::content::{self, Post, Term};
use crate::server::Req;
use crate::themes::RenderCtx;
use anyhow::Result;
use axum::http::StatusCode;
use wprust_types::query::{OneOrMany, QuerySpec, TaxFilter};
use serde_json::{json, Value as Json};

pub enum Page {
    Html(String),
    Redirect(String),
}

/// What the URL asks for.
#[derive(Debug, Clone)]
enum Target {
    Front,
    Single(Post),
    Archive(String),
    Term(Term),
    Author(crate::users::User),
    Date(String, String),
    Search(String),
    NotFound,
}

fn strip_page(path: &str) -> (String, u32) {
    let re = regex::Regex::new(r"^(.*?)/page/(\d+)/?$").unwrap();
    if let Some(c) = re.captures(path) {
        let base = if c[1].is_empty() { "/".to_string() } else { format!("{}/", &c[1]) };
        return (base, c[2].parse().unwrap_or(1).max(1));
    }
    (path.to_string(), 1)
}

/// Splits "/es/..." into ("es", "/...") when the site has several languages.
fn split_lang(app: &App, path: &str) -> (Option<String>, String) {
    let cfg = app.cfg();
    if cfg.multilingual() {
        let seg = path.trim_start_matches('/').split('/').next().unwrap_or("");
        if cfg.site.languages.iter().any(|l| l == seg) && seg != cfg.site.default_language {
            let rest = &path[seg.len() + 1..];
            return (Some(seg.to_string()), if rest.is_empty() { "/".into() } else { rest.to_string() });
        }
    }
    (None, path.to_string())
}

fn structure_regex(structure: &str) -> Option<(regex::Regex, Vec<String>)> {
    if structure.is_empty() {
        return None;
    }
    let mut re = String::from("^");
    let mut names = Vec::new();
    let mut rest = structure.to_string();
    while let Some(start) = rest.find('%') {
        re.push_str(&regex::escape(&rest[..start]));
        let after = &rest[start + 1..];
        let Some(end) = after.find('%') else { break };
        let tok = &after[..end];
        let pat = match tok {
            "year" => r"(\d{4})",
            "monthnum" | "day" | "hour" | "minute" | "second" => r"(\d{1,2})",
            "post_id" => r"(\d+)",
            "postname" => r"([^/]+)",
            "category" => r"(.+?)",
            "author" => r"([^/]+)",
            _ => r"([^/]+)",
        };
        re.push_str(pat);
        names.push(tok.to_string());
        rest = after[end + 1..].to_string();
    }
    re.push_str(&regex::escape(&rest));
    if !re.ends_with('/') {
        re.push_str("/?");
    } else {
        re.push('?');
    }
    re.push('$');
    regex::Regex::new(&re).ok().map(|r| (r, names))
}

async fn find_page_by_path(app: &App, path: &str, lang: Option<&str>) -> Result<Option<Post>> {
    let parts: Vec<&str> = path.trim_matches('/').split('/').filter(|s| !s.is_empty()).collect();
    if parts.is_empty() {
        return Ok(None);
    }
    let mut parent = 0;
    let mut found = None;
    for part in parts {
        let p = match content::get_by_slug(app, "page", part, Some(parent)).await? {
            Some(p) => Some(p),
            None => match lang {
                Some(l) => content::get_by_i18n_slug(app, "page", part, l).await?.filter(|p| p.parent_id == parent),
                None => None,
            },
        };
        match p {
            Some(p) => {
                parent = p.id;
                found = Some(p);
            }
            None => return Ok(None),
        }
    }
    Ok(found)
}

async fn resolve(app: &App, req: &Req, path: &str, lang: Option<&str>) -> Result<Target> {
    // Query-string forms first (?p=, ?page_id=, ?s=, ?cat=, ?tag=, ?attachment_id=).
    if let Some(s) = req.q("s") {
        return Ok(Target::Search(s));
    }
    for k in ["p", "page_id", "attachment_id"] {
        if let Some(id) = req.q(k).and_then(|v| v.parse::<i64>().ok()) {
            return Ok(match content::get(app, id).await? {
                Some(p) => Target::Single(p),
                None => Target::NotFound,
            });
        }
    }
    if let Some(id) = req.q("cat").and_then(|v| v.parse::<i64>().ok()) {
        return Ok(content::term_get(app, id).await?.map(Target::Term).unwrap_or(Target::NotFound));
    }
    if let Some(slug) = req.q("tag") {
        return Ok(content::term_by_slug(app, "post_tag", &slug).await?.map(Target::Term).unwrap_or(Target::NotFound));
    }
    if path == "/" || path.is_empty() {
        let show = app.settings.get_str(&app.reg, "reading", "show_on_front");
        let front = app.settings.get_i64(&app.reg, "reading", "page_on_front");
        if show == "page" && front > 0 {
            if let Some(p) = content::get(app, front).await? {
                return Ok(Target::Single(p));
            }
        }
        return Ok(Target::Front);
    }
    let segs: Vec<&str> = path.trim_matches('/').split('/').collect();
    // Taxonomy archives: /category/slug/, /tag/slug/, /<tax-slug>/slug/
    if segs.len() >= 2 {
        let cat_base = app.settings.get_str(&app.reg, "permalinks", "category_base");
        let tag_base = app.settings.get_str(&app.reg, "permalinks", "tag_base");
        let tax = if segs[0] == if cat_base.is_empty() { "category" } else { &cat_base } {
            Some("category".to_string())
        } else if segs[0] == if tag_base.is_empty() { "tag" } else { &tag_base } {
            Some("post_tag".to_string())
        } else {
            app.reg.taxonomy_by_slug(segs[0]).map(|t| t.id.clone())
        };
        if let Some(tax) = tax {
            let slug = segs.last().copied().unwrap_or("");
            return Ok(content::term_by_slug(app, &tax, slug).await?.map(Target::Term).unwrap_or(Target::NotFound));
        }
        if segs[0] == "author" {
            let rows = app.db().query("SELECT id FROM bs_users WHERE nicename = ?", &[segs[1].into()]).await?;
            if let Some(r) = rows.first() {
                if let Some(u) = crate::users::get(app, r.i64("id")).await? {
                    return Ok(Target::Author(u));
                }
            }
            return Ok(Target::NotFound);
        }
    }
    // Content type archives and singles: /news/ and /news/slug/ (or /shop/ and /product/slug/).
    if segs.len() == 1 {
        if let Some(t) = app.reg.type_by_archive_slug(segs[0]) {
            return Ok(Target::Archive(t.id.clone()));
        }
    }
    if let Some(t) = app.reg.type_by_single_slug(segs[0]) {
        if segs.len() == 2 {
            let p = match content::get_by_slug(app, &t.id, segs[1], None).await? {
                Some(p) => Some(p),
                None => match lang {
                    Some(l) => content::get_by_i18n_slug(app, &t.id, segs[1], l).await?,
                    None => None,
                },
            };
            return Ok(p.map(Target::Single).unwrap_or(Target::NotFound));
        }
    }
    // Date archives: /2026/ and /2026/10/
    if segs.iter().all(|s| s.chars().all(|c| c.is_ascii_digit())) && segs[0].len() == 4 && segs.len() <= 2 {
        let from = if segs.len() == 2 { format!("{}-{:0>2}", segs[0], segs[1]) } else { segs[0].to_string() };
        return Ok(Target::Date(from.clone(), from));
    }
    // Pages by their full path.
    if let Some(p) = find_page_by_path(app, path, lang).await? {
        return Ok(Target::Single(p));
    }
    // Posts by the permalink structure.
    let structure = app.settings.get_str(&app.reg, "permalinks", "permalink_structure");
    if let Some((re, names)) = structure_regex(&structure) {
        if let Some(c) = re.captures(path) {
            let mut slug = None;
            let mut id = None;
            for (i, n) in names.iter().enumerate() {
                let v = c.get(i + 1).map(|m| m.as_str().to_string());
                match n.as_str() {
                    "postname" => slug = v,
                    "post_id" => id = v.and_then(|x| x.parse::<i64>().ok()),
                    _ => {}
                }
            }
            let p = match (id, slug) {
                (Some(id), _) => content::get(app, id).await?.filter(|p| p.ptype == "post"),
                (None, Some(s)) => match content::get_by_slug(app, "post", &s, None).await? {
                    Some(p) => Some(p),
                    None => match lang {
                        Some(l) => content::get_by_i18n_slug(app, "post", &s, l).await?,
                        None => None,
                    },
                },
                _ => None,
            };
            if let Some(p) = p {
                return Ok(Target::Single(p));
            }
        }
    }
    Ok(Target::NotFound)
}

fn pagination(base: &str, page: u32, pages: u32, query: &str) -> Json {
    let url = |n: u32| {
        let b = base.trim_end_matches('/');
        let u = if n <= 1 { format!("{b}/") } else { format!("{b}/page/{n}/") };
        if query.is_empty() {
            u
        } else {
            format!("{u}?{query}")
        }
    };
    json!({
        "current": page,
        "total": pages,
        "prev_url": if page > 1 { Json::String(url(page - 1)) } else { Json::Null },
        "next_url": if page < pages { Json::String(url(page + 1)) } else { Json::Null },
        "links": (1..=pages).map(|n| json!({"n": n, "url": url(n), "current": n == page})).collect::<Vec<_>>(),
    })
}

/// Whether the path resolves to live content (an automatic 410 must not hide a page or an archive
/// that took the address later, e.g. /shop/ after a deleted page "Shop").
pub async fn has_live_target(app: &App, req: &Req) -> bool {
    let (lang, path) = split_lang(app, &req.path);
    let (path, _) = strip_page(&path);
    !matches!(resolve(app, req, &path, lang.as_deref()).await, Ok(Target::NotFound) | Err(_))
}

/// Resolves and renders a front page. Returns the HTTP status and the page.
pub async fn render(app: &App, req: &Req) -> Result<(StatusCode, Page)> {
    let (lang, path) = split_lang(app, &req.path);
    // /page/1/ duplicates the first page: 301 to the main URL.
    if path.ends_with("/page/1/") || path.ends_with("/page/1") {
        let base = path.trim_end_matches('/').trim_end_matches("/page/1");
        let prefix = lang.as_ref().map(|l| format!("/{l}")).unwrap_or_default();
        return Ok((StatusCode::MOVED_PERMANENTLY, Page::Redirect(format!("{}{prefix}{}/", app.site_url(), base.trim_end_matches('/')))));
    }
    let (path, page) = strip_page(&path);
    let target = resolve(app, req, &path, lang.as_deref()).await?;
    let currency = crate::currency::current(app, req.q("currency").as_deref(), req.cookie("bs_currency").as_deref()).as_str().to_string();
    let cfg = app.cfg();
    let mut ctx = RenderCtx {
        user: req.user.clone(),
        lang: lang.clone(),
        currency,
        path: req.path.clone(),
        query: req.query.iter().cloned().collect(),
        session: req.session.clone().unwrap_or_default(),
        visitor: req.visitor.clone(),
        ..Default::default()
    };
    if crate::adminbar::shown(app, &ctx) {
        ctx.body_classes.push("admin-bar".into());
    }
    let per_page = app.settings.get_i64(&app.reg, "reading", "posts_per_page").max(1) as u32;
    let base_spec = QuerySpec { page: Some(page), limit: Some(per_page), lang: lang.clone(), ..Default::default() };
    let home = content::home_url(app, lang.as_deref());
    let mut vars = serde_json::Map::new();
    let mut status = StatusCode::OK;
    let mut seo = crate::seo::PageSeo { robots: "index, follow, max-image-preview:large".into(), og_type: "website".into(), ..Default::default() };
    let mut single_view: Option<Json> = None;
    let mut term_view: Option<Json> = None;
    let mut crumb_kind = "other";
    let (candidates, archive_spec, raw_title, base_url): (Vec<String>, Option<QuerySpec>, String, String) = match &target {
        Target::Front => {
            ctx.body_classes = vec!["home".into(), "blog".into()];
            seo.kind = "home".into();
            crumb_kind = "home";
            seo.description = app.settings.get_str(&app.reg, "general", "blogdescription");
            (vec!["front-page".into(), "home".into(), "index".into()], Some(base_spec.clone()), String::new(), home.clone())
        }
        Target::Single(p) => {
            let visible = p.status == "publish" || p.status == "inherit" || {
                let can_preview = req.user.as_ref().map(|u| app.user_can(u, "edit_posts")).unwrap_or(false);
                can_preview && p.status != "trash"
            };
            if !visible || p.ptype == "revision" || !app.reg.types.get(&p.ptype).map(|t| t.public).unwrap_or(false) {
                status = StatusCode::NOT_FOUND;
                ctx.body_classes = vec!["error404".into()];
                seo.kind = "404".into();
                (vec!["404".into(), "index".into()], None, "Page not found".into(), String::new())
            } else {
                // Old ?p=ID links go to the pretty permalink.
                if req.q("p").is_some() || req.q("page_id").is_some() {
                    let pretty = content::permalink(app, p, lang.as_deref()).await?;
                    if !pretty.contains('?') && p.status == "publish" {
                        return Ok((StatusCode::MOVED_PERMANENTLY, Page::Redirect(pretty)));
                    }
                }
                let view = content::view(app, p, lang.as_deref(), true).await?;
                let t = view["title_raw"].as_str().unwrap_or("").to_string();
                let meta = view["meta"].clone();
                seo.kind = p.ptype.clone();
                seo.og_type = if p.ptype == "page" { "website".into() } else { "article".into() };
                seo.description = meta["seo_description"].as_str().filter(|s| !s.is_empty()).map(String::from).unwrap_or_else(|| {
                    crate::seo::clip(view["excerpt_raw"].as_str().filter(|s| !s.is_empty()).unwrap_or(view["content_raw"].as_str().unwrap_or("")), 155)
                });
                if meta["seo_noindex"].as_bool().unwrap_or(false) || p.status != "publish" {
                    seo.robots = "noindex, follow".into();
                }
                if let Some(c) = meta["seo_canonical"].as_str().filter(|s| !s.is_empty()) {
                    seo.canonical = c.to_string();
                }
                let og = meta["seo_og_image"].as_i64().unwrap_or(0);
                seo.og_image = if og > 0 { crate::media::attachment_view(app, og).await? } else { None }.or_else(|| view["thumbnail"].as_object().map(|_| view["thumbnail"].clone()));
                seo.main_image = view["thumbnail"].as_object().map(|_| view["thumbnail"].clone());
                if cfg.multilingual() {
                    for l in &cfg.site.languages {
                        seo.alternates.push((l.clone(), content::permalink(app, p, Some(l)).await?));
                    }
                    seo.alternates.push(("x-default".into(), content::permalink(app, p, None).await?));
                }
                let custom_title = meta["seo_title"].as_str().filter(|s| !s.is_empty()).map(String::from);
                vars.insert("post".into(), view.clone());
                single_view = Some(view);
                crumb_kind = "single";
                let mut c = vec![];
                let is_front = app.settings.get_str(&app.reg, "reading", "show_on_front") == "page" && app.settings.get_i64(&app.reg, "reading", "page_on_front") == p.id;
                if is_front {
                    c.push("front-page".into());
                    ctx.body_classes.push("home".into());
                    crumb_kind = "home";
                }
                match p.ptype.as_str() {
                    "page" => {
                        // A page template chosen for the page (meta page_template, WordPress _wp_page_template).
                        if let Some(tpl) = meta["page_template"].as_str().filter(|t| !t.is_empty() && t.len() <= 64 && t.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')) {
                            c.push(tpl.to_string());
                            ctx.body_classes.extend(["page-template".to_string(), format!("page-template-{tpl}")]);
                        }
                        c.extend([format!("page-{}", p.slug), format!("page-{}", p.id), "page".into(), "singular".into(), "index".into()]);
                        ctx.body_classes.extend(["page".to_string(), format!("page-id-{}", p.id)]);
                    }
                    "attachment" => c.extend(["attachment".to_string(), "single".into(), "singular".into(), "index".into()]),
                    t2 => {
                        c.extend([format!("single-{t2}-{}", p.slug), format!("single-{t2}"), "single".into(), "singular".into(), "index".into()]);
                        ctx.body_classes.extend([format!("single-{t2}"), format!("postid-{}", p.id)]);
                    }
                }
                ctx.body_classes.push("singular".into());
                ctx.single = Some((p.id, p.ptype.clone()));
                if p.ptype != "attachment" {
                    let label = app.reg.types.get(&p.ptype).and_then(|t| t.singular.clone().into()).unwrap_or_default();
                    ctx.edit = Some((p.id, label));
                }
                if let Some(ct) = custom_title {
                    seo.title = ct;
                }
                (c, None, t, String::new())
            }
        }
        Target::Archive(t) => {
            let label = app.reg.types.get(t).map(|x| x.label.clone()).unwrap_or_default();
            ctx.body_classes = vec!["archive".into(), format!("post-type-archive-{t}")];
            vars.insert("archive".into(), json!({"type": t, "title": label}));
            seo.kind = "archive".into();
            (vec![format!("archive-{t}"), "archive".into(), "index".into()], Some(QuerySpec { types: Some(OneOrMany::One(t.clone())), ..base_spec.clone() }), label, content::archive_url(app, t, lang.as_deref()))
        }
        Target::Term(term) => {
            let tax = app.reg.taxonomies.get(&term.taxonomy).cloned();
            let types = tax.as_ref().map(|t| t.object_types.clone()).unwrap_or_else(|| vec!["post".into()]);
            let tv = content::term_view(app, term, lang.as_deref());
            vars.insert("term".into(), tv.clone());
            term_view = Some(tv);
            let label = tax.as_ref().map(|t| t.singular.clone()).unwrap_or_default();
            vars.insert("archive".into(), json!({"title": format!("{label}: {}", term.name), "taxonomy": term.taxonomy, "description": term.description}));
            seo.kind = "archive".into();
            crumb_kind = "term";
            let tmeta = crate::meta::load_many(app, app.db(), "term", &[(term.id, "term".to_string())].into_iter().collect(), lang.as_deref()).await?.remove(&term.id).unwrap_or_default();
            seo.description = tmeta.get("seo_description").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).map(String::from).unwrap_or_else(|| crate::seo::clip(&term.description, 155));
            if tmeta.get("seo_noindex").and_then(|v| v.as_bool()).unwrap_or(false) {
                seo.robots = "noindex, follow".into();
            }
            if let Some(t) = tmeta.get("seo_title").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                seo.title = t.to_string();
            }
            let c = match term.taxonomy.as_str() {
                "category" => vec![format!("category-{}", term.slug), format!("category-{}", term.id), "category".into(), "archive".into(), "index".into()],
                "post_tag" => vec![format!("tag-{}", term.slug), format!("tag-{}", term.id), "tag".into(), "archive".into(), "index".into()],
                t => vec![format!("taxonomy-{t}-{}", term.slug), format!("taxonomy-{t}"), "taxonomy".into(), "archive".into(), "index".into()],
            };
            ctx.body_classes = vec!["archive".into(), if term.taxonomy == "post_tag" { "tag".into() } else { term.taxonomy.clone() }, format!("{}-{}", term.taxonomy, term.slug)];
            (
                c,
                Some(QuerySpec {
                    types: Some(OneOrMany::Many(types)),
                    tax: vec![TaxFilter { taxonomy: term.taxonomy.clone(), terms: vec![json!(term.id)], op: Default::default(), include_children: true, keep_in_facets: true }],
                    ..base_spec.clone()
                }),
                term.name.clone(),
                content::term_url(app, term, lang.as_deref()),
            )
        }
        Target::Author(u) => {
            vars.insert("archive".into(), json!({"title": format!("Author: {}", u.display_name), "author": u.view()}));
            ctx.body_classes = vec!["archive".into(), "author".into()];
            seo.kind = "archive".into();
            (
                vec![format!("author-{}", u.nicename), format!("author-{}", u.id), "author".into(), "archive".into(), "index".into()],
                Some(QuerySpec { author: Some(u.id), ..base_spec.clone() }),
                u.display_name.clone(),
                format!("{}/author/{}/", app.site_url(), u.nicename),
            )
        }
        Target::Date(from, to) => {
            vars.insert("archive".into(), json!({"title": format!("Archives: {from}")}));
            ctx.body_classes = vec!["archive".into(), "date".into()];
            seo.kind = "archive".into();
            // Date archives are thin duplicates: kept out of the index.
            seo.robots = "noindex, follow".into();
            (
                vec!["date".into(), "archive".into(), "index".into()],
                Some(QuerySpec { date_from: Some(from.clone()), date_to: Some(to.clone()), ..base_spec.clone() }),
                from.clone(),
                format!("{}/{}/", app.site_url(), from.replace('-', "/")),
            )
        }
        Target::Search(s) => {
            vars.insert("search".into(), json!(s));
            ctx.body_classes = vec!["search".into()];
            seo.kind = "search".into();
            seo.robots = "noindex, follow".into();
            let mut types: Vec<String> = app.reg.types.values().filter(|t| t.public && t.id != "attachment").map(|t| t.id.clone()).collect();
            types.sort();
            // ?post_type=product narrows the search to one type and renders its archive (WooCommerce product search).
            match req.q("post_type").filter(|t| types.contains(t)) {
                Some(t) => {
                    ctx.body_classes.extend(["search-results".to_string(), "post-type-archive".to_string(), format!("post-type-archive-{t}")]);
                    vars.insert("search_type".into(), json!(t));
                    (vec![format!("search-{t}"), format!("archive-{t}"), "search".into(), "index".into()], Some(QuerySpec { types: Some(OneOrMany::One(t.clone())), search: Some(s.clone()), ..base_spec.clone() }), s.clone(), home.clone())
                }
                None => (vec!["search".into(), "index".into()], Some(QuerySpec { types: Some(OneOrMany::Many(types)), search: Some(s.clone()), ..base_spec.clone() }), s.clone(), home.clone()),
            }
        }
        Target::NotFound => {
            status = StatusCode::NOT_FOUND;
            ctx.body_classes = vec!["error404".into()];
            seo.kind = "404".into();
            (vec!["404".into(), "index".into()], None, "Page not found".into(), String::new())
        }
    };
    if status == StatusCode::NOT_FOUND {
        seo.robots = "noindex, follow".into();
    }
    if cfg.seo.noindex_paths.iter().any(|p| path.starts_with(p.as_str())) {
        seo.robots = "noindex, follow".into();
    }
    let mut list_items: Vec<Json> = Vec::new();
    if let Some(spec) = archive_spec {
        let main_args = json!({"main": true, "kind": seo.kind, "type": spec.types, "term": term_view.as_ref().map(|t| t["id"].clone()), "query": crate::security::form_to_json(&req.query), "currency": ctx.currency, "lang": lang});
        let (r, final_spec) = crate::query::run_main(app, &spec, &main_args).await?;
        ctx.main_query = serde_json::to_value(&final_spec).ok();
        if r.items.is_empty() && page > 1 {
            status = StatusCode::NOT_FOUND;
            seo.robots = "noindex, follow".into();
        }
        let qs = req.q("s").map(|s| format!("s={}", urlencoding::encode(&s))).unwrap_or_default();
        // Page links keep the other URL parameters (filters, sorting); the canonical keeps only the search.
        let keep: Vec<(String, String)> = req.query.iter().filter(|(k, _)| !["paged", "p", "page_id", "s"].contains(&k.as_str())).cloned().collect();
        let qs_all = [qs.clone(), url::form_urlencoded::Serializer::new(String::new()).extend_pairs(keep.iter()).finish()].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join("&");
        let pag = pagination(&base_url, r.page, r.pages, &qs_all);
        let canon = pagination(&base_url, r.page, r.pages, &qs);
        // Self-canonical on every page of an archive.
        if seo.canonical.is_empty() && seo.kind != "search" {
            seo.canonical = canon["links"].as_array().and_then(|l| l.iter().find(|x| x["current"] == json!(true))).and_then(|x| x["url"].as_str()).map(String::from).unwrap_or(base_url.clone());
        }
        ctx.pagination = Some(pag);
        list_items = r.items.clone();
        vars.insert("posts".into(), json!(r.items));
        vars.insert("found".into(), json!(r.total));
        if page > 1 {
            ctx.body_classes.push("paged".into());
        }
        // Filtered archives (facets): noindex + canonical to the unfiltered page unless allowed.
        if seo.kind != "search" {
            if let Some(allowed) = crate::seo::filtered(app, &req.query) {
                if !allowed {
                    seo.robots = "noindex, follow".into();
                    seo.canonical = base_url.clone();
                }
            }
        }
    }
    if seo.canonical.is_empty() && status == StatusCode::OK {
        seo.canonical = single_view.as_ref().and_then(|v| v["url"].as_str().map(String::from)).unwrap_or_else(|| home.clone());
    }
    // Title from templates (system.json seo.title_templates) unless set by the content.
    if seo.title.is_empty() {
        let key = match seo.kind.as_str() {
            "home" => "home",
            "search" => "search",
            "archive" => "archive",
            "404" => "archive",
            k => k,
        };
        seo.title = crate::seo::title_from_template(app, key, &raw_title, page);
    }
    let template = app.theme.resolve(&candidates).ok_or_else(|| anyhow::anyhow!("the theme has no template for {}", candidates.join(", ")))?;
    seo.template = template.clone();
    // Structured data.
    seo.jsonld.push(crate::seo::website_ld(app, &home));
    seo.jsonld.push(crate::seo::organization_ld(app, &home));
    ctx.breadcrumbs = crate::seo::breadcrumb_items(app, crumb_kind, single_view.as_ref(), term_view.as_ref(), &raw_title, lang.as_deref()).await;
    if ctx.breadcrumbs.len() > 1 {
        seo.jsonld.push(crate::seo::breadcrumbs_ld(&ctx.breadcrumbs));
    }
    if let Some(v) = &single_view {
        if status == StatusCode::OK {
            seo.jsonld.push(crate::seo::post_ld(app, v, &home));
        }
    } else if !list_items.is_empty() {
        seo.jsonld.push(crate::seo::item_list_ld(&list_items));
    }
    let title = crate::hooks::apply_filters(app, "document_title", Json::String(seo.title.clone()), &json!({"path": req.path})).await?;
    seo.title = title.as_str().unwrap_or("").to_string();
    vars.insert("title".into(), title);
    vars.insert("status".into(), json!(status.as_u16()));
    ctx.seo = Some(seo);
    let html = crate::hooks::blocking(|| app.theme.render(app, &template, ctx, Json::Object(vars)))?;
    Ok((status, Page::Html(html)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn structures() {
        let (re, names) = structure_regex("/%year%/%monthnum%/%postname%/").unwrap();
        let c = re.captures("/2026/10/hello-world/").unwrap();
        assert_eq!(names, vec!["year", "monthnum", "postname"]);
        assert_eq!(&c[3], "hello-world");
        let (re, _) = structure_regex("/%postname%/").unwrap();
        assert!(re.is_match("/hello/"));
        assert!(!re.is_match("/a/b/"));
    }

    #[test]
    fn paging() {
        assert_eq!(strip_page("/category/news/page/2/"), ("/category/news/".to_string(), 2));
        assert_eq!(strip_page("/page/3/"), ("/".to_string(), 3));
        assert_eq!(strip_page("/about/"), ("/about/".to_string(), 1));
    }
}
