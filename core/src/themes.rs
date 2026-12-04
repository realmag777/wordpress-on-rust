//! Themes (constitution 8): template hierarchy like WordPress, child themes,
//! MiniJinja templates read at start (re-read on change in dev mode),
//! template functions of the core and of plugins.
//!
//! Output is escaped by default (security law 5). HTML that must pass
//! (post content, widgets, plugin HTML) goes through the core sanitizer; the
//! `safe` filter is redefined to sanitize as well.

use crate::app::App;
use crate::config::{SitePaths, ThemeManifest};
use crate::users::User;
use minijinja::value::{Enumerator, Kwargs, Object, ObjectRepr, Value};
use minijinja::{Environment, Error, ErrorKind};
use serde_json::{json, Value as Json};
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};

/// Keys whose string values are HTML produced by the core (sanitized on output).
const HTML_KEYS: &[&str] = &["content", "excerpt", "html", "description_html"];

pub struct ThemeEngine {
    /// Theme directories, child first.
    pub chain: Vec<(String, PathBuf, String)>,
    /// Template folders of enabled plugins (plugins/<id>/templates), used after the theme chain,
    /// so a theme overrides a plugin template with a file of the same name (like yourtheme/woocommerce/).
    pub plugin_templates: Vec<PathBuf>,
    dev: bool,
    env: RwLock<Option<(u64, Arc<Environment<'static>>)>>,
}

/// What a template render knows about the request.
#[derive(Clone, Default)]
pub struct RenderCtx {
    pub user: Option<User>,
    pub lang: Option<String>,
    pub currency: String,
    pub path: String,
    pub query: std::collections::HashMap<String, String>,
    pub pagination: Option<Json>,
    pub body_classes: Vec<String>,
    /// Head data computed by the core SEO layer.
    pub seo: Option<crate::seo::PageSeo>,
    pub breadcrumbs: Vec<(String, String)>,
    /// Session id of the visitor (nonces of the front toolbar).
    pub session: String,
    /// The object shown on a singular page: (id, singular label) for the toolbar "Edit" link.
    pub edit: Option<(i64, String)>,
    /// The main archive query after every query_spec filter (a product filter counts facets with it).
    pub main_query: Option<Json>,
    /// Visitor session id (cart), when the cookie exists.
    pub visitor: Option<String>,
    /// The post of a singular page: (id, content type), for plugins that render differently there.
    pub single: Option<(i64, String)>,
}

thread_local! {
    static CURRENT: RefCell<Option<(*const App, RenderCtx)>> = const { RefCell::new(None) };
}

fn with_app<T>(f: impl FnOnce(&App, &RenderCtx) -> Result<T, Error>) -> Result<T, Error> {
    CURRENT.with(|c| {
        let b = c.borrow();
        let (ptr, ctx) = b.as_ref().ok_or_else(|| Error::new(ErrorKind::InvalidOperation, "no render context"))?;
        // Safe: the pointer is set by `render` for the duration of the render only.
        let app = unsafe { &**ptr };
        f(app, ctx)
    })
}

fn err(e: impl std::fmt::Display) -> Error {
    Error::new(ErrorKind::InvalidOperation, e.to_string())
}

/// JSON -> template value; HTML keys become sanitized safe strings.
pub fn to_value(v: &Json) -> Value {
    match v {
        Json::Object(m) => {
            let mut out: std::collections::BTreeMap<String, Value> = std::collections::BTreeMap::new();
            for (k, x) in m {
                let val = match x {
                    Json::String(s) if HTML_KEYS.contains(&k.as_str()) => {
                        let clean = crate::security::sanitize_html(s);
                        // Request shortcodes ([shop_cart]) left in the content are expanded now, after the
                        // sanitizer, with this request's visitor; their output has its own declared sanitizer.
                        let clean = if k == "content" && clean.contains('[') {
                            with_app(|app, ctx| {
                                let mut rc = shortcode_ctx(ctx, "content");
                                rc["request"] = json!(true);
                                rc["request_only"] = json!(true);
                                Ok(crate::shortcodes::render_sync(app, &clean, &rc, ctx.user.as_ref()))
                            })
                            .unwrap_or_else(|_| clean.clone())
                        } else {
                            clean
                        };
                        Value::from_safe_string(clean)
                    }
                    other => to_value(other),
                };
                out.insert(k.clone(), val);
            }
            Value::from_iter(out)
        }
        Json::Array(a) => Value::from(a.iter().map(to_value).collect::<Vec<_>>()),
        other => Value::from_serialize(other),
    }
}

fn kwargs_json(kw: &Kwargs) -> Json {
    let mut m = serde_json::Map::new();
    for k in kw.args() {
        if let Ok(v) = kw.get::<Value>(k) {
            m.insert(k.to_string(), serde_json::to_value(&v).unwrap_or(Json::Null));
        }
    }
    Json::Object(m)
}

/// Result of `query(...)`: iterable like a list, with `total`, `pages`, `page`.
#[derive(Debug)]
struct QueryObj {
    items: Vec<Value>,
    total: u64,
    pages: u32,
    page: u32,
    facets: Value,
}

impl Object for QueryObj {
    fn repr(self: &Arc<Self>) -> ObjectRepr {
        ObjectRepr::Seq
    }
    fn get_value(self: &Arc<Self>, key: &Value) -> Option<Value> {
        if let Some(i) = key.as_usize() {
            return self.items.get(i).cloned();
        }
        match key.as_str()? {
            "total" => Some(Value::from(self.total)),
            "pages" => Some(Value::from(self.pages)),
            "page" => Some(Value::from(self.page)),
            "items" => Some(Value::from(self.items.clone())),
            "facets" => Some(self.facets.clone()),
            _ => None,
        }
    }
    fn enumerate(self: &Arc<Self>) -> Enumerator {
        Enumerator::Seq(self.items.len())
    }
}

/// Context of shortcodes rendered by templates, widgets and content filters.
fn shortcode_ctx(ctx: &RenderCtx, source: &str) -> Json {
    json!({"lang": ctx.lang, "source": source, "currency": ctx.currency, "query": ctx.query, "path": ctx.path, "main_query": ctx.main_query, "visitor": ctx.visitor, "user_id": ctx.user.as_ref().map(|u| u.id), "single_id": ctx.single.as_ref().map(|s| s.0), "single_type": ctx.single.as_ref().map(|s| s.1.clone())})
}

impl ThemeEngine {
    pub fn new(paths: &SitePaths, themes: &[ThemeManifest], plugin_ids: &[String], dev: bool) -> ThemeEngine {
        ThemeEngine {
            chain: themes.iter().map(|t| (t.id.clone(), paths.theme_dir(&t.id), t.version.clone())).collect(),
            plugin_templates: plugin_ids.iter().map(|id| paths.plugin_dir(id).join("templates")).filter(|d| d.is_dir()).collect(),
            dev,
            env: RwLock::new(None),
        }
    }

    fn stamp(&self) -> u64 {
        if !self.dev {
            return 0;
        }
        let mut max = 0u64;
        let dirs: Vec<PathBuf> = self.chain.iter().map(|(_, d, _)| d.join("templates")).chain(self.plugin_templates.iter().cloned()).collect();
        for dir in &dirs {
            for e in walkdir::WalkDir::new(dir).into_iter().flatten() {
                if let Some(m) = e.metadata().ok().and_then(|m| m.modified().ok()) {
                    let t = m.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
                    max = max.max(t ^ e.path().as_os_str().len() as u64);
                }
            }
        }
        max
    }

    pub fn template_exists(&self, name: &str) -> bool {
        self.chain.iter().any(|(_, d, _)| d.join("templates").join(name).is_file()) || self.plugin_templates.iter().any(|d| d.join(name).is_file())
    }

    /// First existing template among WordPress-style candidates ("single-news", "single", "index").
    pub fn resolve(&self, candidates: &[String]) -> Option<String> {
        candidates.iter().map(|c| format!("{c}.html")).find(|c| self.template_exists(c))
    }

    /// URL of a theme asset (child theme first, then the parent).
    pub fn asset_url(&self, site: &str, path: &str) -> String {
        let path = path.trim_start_matches('/');
        for (id, dir, ver) in &self.chain {
            let file = dir.join("assets").join(path);
            if file.is_file() {
                return format!("{site}/theme-assets/{id}/{path}?ver={}", crate::assets::ver(ver, &file));
            }
        }
        let (id, _, ver) = self.chain.first().cloned().unwrap_or_default();
        format!("{site}/theme-assets/{id}/{path}?ver={ver}")
    }

    fn env(&self, app: &App) -> Arc<Environment<'static>> {
        let stamp = self.stamp();
        if let Ok(g) = self.env.read() {
            if let Some((s, e)) = g.as_ref() {
                if *s == stamp {
                    return e.clone();
                }
            }
        }
        let e = Arc::new(self.build_env(app));
        if let Ok(mut g) = self.env.write() {
            *g = Some((stamp, e.clone()));
        }
        e
    }

    fn build_env(&self, app: &App) -> Environment<'static> {
        let mut env = Environment::new();
        let dirs: Vec<PathBuf> = self.chain.iter().map(|(_, d, _)| d.join("templates")).collect();
        let plugin_dirs = self.plugin_templates.clone();
        env.set_loader(move |name| {
            if name.contains("..") {
                return Ok(None);
            }
            for d in dirs.iter().chain(plugin_dirs.iter()) {
                let p = d.join(name);
                if p.is_file() {
                    return std::fs::read_to_string(&p).map(Some).map_err(|e| Error::new(ErrorKind::InvalidOperation, e.to_string()));
                }
            }
            // `{% extends "parent:index.html" %}` lets a child reuse the parent's version.
            if let Some(rest) = name.strip_prefix("parent:") {
                if let Some(d) = dirs.get(1) {
                    return std::fs::read_to_string(d.join(rest)).map(Some).map_err(|e| Error::new(ErrorKind::InvalidOperation, e.to_string()));
                }
            }
            Ok(None)
        });
        env.set_auto_escape_callback(|_| minijinja::AutoEscape::Html);
        env.add_filter("safe", |v: String| Value::from_safe_string(crate::security::sanitize_html(&v)));
        env.add_filter("sanitize", |v: String| Value::from_safe_string(crate::security::sanitize_html(&v)));
        env.add_filter("striptags", |v: String| crate::util::strip_tags(&v));
        env.add_filter("words", |v: String, n: usize| crate::util::trim_words(&crate::util::strip_tags(&v), n, "…"));
        env.add_filter("date", |v: String, fmt: Option<String>| -> Result<String, Error> {
            let fmt = match fmt {
                Some(f) => f,
                None => with_app(|app, _| Ok(app.settings.get_str(&app.reg, "general", "date_format")))?,
            };
            Ok(crate::i18n::format_date(&v, &fmt))
        });
        env.add_filter("do_shortcode", |v: String| -> Result<Value, Error> {
            with_app(|app, ctx| Ok(Value::from_safe_string(crate::shortcodes::render_sync(app, &crate::security::sanitize_html(&v), &shortcode_ctx(ctx, "content"), ctx.user.as_ref()))))
        });

        env.add_function("query", |kw: Kwargs| -> Result<Value, Error> {
            let mut spec = kwargs_json(&kw);
            kw.assert_all_used().ok();
            with_app(|app, ctx| {
                if spec.get("lang").is_none() {
                    if let Some(l) = &ctx.lang {
                        spec["lang"] = json!(l);
                    }
                }
                let spec: wprust_types::query::QuerySpec = serde_json::from_value(spec).map_err(err)?;
                let r = app.block_on(crate::query::run(app, &spec)).map_err(err)?;
                Ok(Value::from_object(QueryObj {
                    items: r.items.iter().map(to_value).collect(),
                    total: r.total,
                    pages: r.pages,
                    page: r.page,
                    facets: to_value(&Json::Object(r.facets)),
                }))
            })
        });
        env.add_function("post", |id: Option<Value>, kw: Kwargs| -> Result<Value, Error> {
            let slug: Option<String> = kw.get("slug").ok();
            let ptype: Option<String> = kw.get("type").ok();
            with_app(|app, ctx| {
                let v = app.block_on(async {
                    let p = match (id.as_ref().and_then(|v| i64::try_from(v.clone()).ok()), slug) {
                        (Some(i), _) => crate::content::get(app, i).await?,
                        (None, Some(s)) => crate::content::get_by_slug(app, ptype.as_deref().unwrap_or("post"), &s, None).await?,
                        _ => None,
                    };
                    match p {
                        Some(p) if p.status == "publish" => crate::content::view(app, &p, ctx.lang.as_deref(), true).await.map(Some),
                        _ => Ok(None),
                    }
                });
                Ok(v.map_err(err)?.map(|j| to_value(&j)).unwrap_or(Value::from(())))
            })
        });
        env.add_function("term", |id: Value, taxonomy: Option<String>| -> Result<Value, Error> {
            with_app(|app, ctx| {
                let t = app.block_on(async {
                    match i64::try_from(id.clone()) {
                        Ok(i) => crate::content::term_get(app, i).await,
                        Err(_) => crate::content::term_by_slug(app, taxonomy.as_deref().unwrap_or("category"), id.as_str().unwrap_or("")).await,
                    }
                });
                Ok(t.map_err(err)?.map(|t| to_value(&crate::content::term_view(app, &t, ctx.lang.as_deref()))).unwrap_or(Value::from(())))
            })
        });
        env.add_function("terms", |taxonomy: String, kw: Kwargs| -> Result<Value, Error> {
            let args: crate::content::TermListArgs = serde_json::from_value(kwargs_json(&kw)).unwrap_or_default();
            with_app(|app, ctx| {
                let list = app.block_on(crate::content::terms_list(app, &taxonomy, &args)).map_err(err)?;
                Ok(Value::from(list.iter().map(|t| to_value(&crate::content::term_view(app, t, ctx.lang.as_deref()))).collect::<Vec<_>>()))
            })
        });
        // comments(post): the thread and the form data of a post (see comments::thread).
        env.add_function("comments", |post: Value, kw: Kwargs| -> Result<Value, Error> {
            let ctype: String = kw.get::<Option<String>>("type").ok().flatten().filter(|t| !t.is_empty() && t.len() <= 20).unwrap_or_else(|| "comment".into());
            kw.assert_all_used().ok();
            with_app(|app, ctx| {
                let id = post.get_attr("id").ok().and_then(|v| i64::try_from(v).ok()).or_else(|| i64::try_from(post.clone()).ok()).unwrap_or(0);
                let v = app.block_on(async {
                    match crate::content::get(app, id).await? {
                        Some(p) => crate::comments::thread(app, &p, &ctx.query, ctx.user.as_ref(), ctx.lang.as_deref(), &ctype).await,
                        None => Ok(Json::Null),
                    }
                });
                Ok(to_value(&v.map_err(err)?))
            })
        });
        env.add_function("menu", |location: String| -> Result<Value, Error> { with_app(|app, ctx| Ok(to_value(&menu_items(app, ctx, &location)))) });
        env.add_function("widgets", |area: String| -> Result<Value, Error> {
            // Widgets of an area (Appearance > Widgets): [{id, type, class, title, html}].
            with_app(|app, ctx| {
                let list = app.block_on(crate::widgets::render_area(app, &area, ctx.lang.as_deref())).map_err(err)?;
                let mut out = Vec::new();
                for w in list {
                    let html = w["html"].as_str().unwrap_or("");
                    let html = if w["raw"].as_bool().unwrap_or(false) {
                        // Text and Custom HTML: author HTML is sanitized, shortcodes run.
                        crate::shortcodes::render_sync(app, &crate::security::sanitize_html(html), &shortcode_ctx(ctx, "widget"), ctx.user.as_ref())
                    } else {
                        html.to_string()
                    };
                    out.push(Value::from_iter([
                        ("id".to_string(), to_value(&w["id"])),
                        ("type".to_string(), to_value(&w["kind"])),
                        ("class".to_string(), to_value(&w["class"])),
                        ("title".to_string(), to_value(&w["title"])),
                        ("html".to_string(), Value::from_safe_string(html)),
                    ]));
                }
                Ok(Value::from(out))
            })
        });
        env.add_function("option", |key: String| -> Result<Value, Error> {
            with_app(|app, _| {
                let v = match key.split_once('.') {
                    Some((g, k)) => app.settings.get(&app.reg, g, k),
                    None => ["general", "reading", "permalinks"]
                        .iter()
                        .map(|g| app.settings.get(&app.reg, g, &key))
                        .find(|v| !v.is_null())
                        .or_else(|| app.themes.first().map(|t| app.settings.get(&app.reg, &format!("theme_{}", t.id), &key)))
                        .unwrap_or(Json::Null),
                };
                if app.reg.settings.iter().any(|((_, k), (d, _))| k == &key && d.secret) {
                    return Ok(Value::from(()));
                }
                Ok(to_value(&v))
            })
        });
        env.add_function("meta", |object: Value, key: String| -> Result<Value, Error> {
            with_app(|app, ctx| {
                let id = object.get_attr("id").ok().and_then(|v| i64::try_from(v).ok()).or_else(|| i64::try_from(object.clone()).ok()).unwrap_or(0);
                if let Ok(m) = object.get_attr("meta") {
                    if let Ok(v) = m.get_attr(&key) {
                        if !v.is_undefined() {
                            return Ok(v);
                        }
                    }
                }
                let v = app.block_on(async {
                    let Some(p) = crate::content::get(app, id).await? else { return Ok(Json::Null) };
                    crate::meta::get(app, &crate::content::db_for(app, &p.ptype), &crate::meta::Obj::post(&p.ptype, id), &key, ctx.lang.as_deref()).await
                });
                Ok(to_value(&v.map_err(err)?))
            })
        });
        env.add_function("t", |text: String, domain: Option<String>| -> Result<String, Error> {
            with_app(|app, ctx| {
                let lang = ctx.lang.clone().unwrap_or_else(|| app.cfg().site.default_language.clone());
                let domain = domain.unwrap_or_else(|| app.themes.first().map(|t| t.id.clone()).unwrap_or_else(|| "default".into()));
                Ok(app.i18n.t(&text, &domain, &app.cfg().locale_for(&lang)))
            })
        });
        env.add_function("money", |v: Value| -> Result<String, Error> {
            with_app(|app, ctx| {
                let m: wprust_types::Money = serde_json::from_value(serde_json::to_value(&v).map_err(err)?).map_err(err)?;
                let target = wprust_types::Currency::parse(&ctx.currency).unwrap_or(m.currency());
                let r = crate::currency::rate(app, m.currency(), target).map_err(err)?;
                let converted = crate::currency::round(app, &m.convert(&r).map_err(err)?);
                Ok(crate::currency::format(app, &converted))
            })
        });
        env.add_function("price", |product: Value, kw: Kwargs| -> Result<Value, Error> {
            let qty: i64 = kw.get("qty").unwrap_or(1);
            with_app(|app, ctx| {
                let id = product.get_attr("id").ok().and_then(|v| i64::try_from(v).ok()).or_else(|| i64::try_from(product.clone()).ok()).unwrap_or(0);
                let c = wprust_types::hooks::PriceContext {
                    product_id: id,
                    quantity: qty,
                    price: wprust_types::Money::zero(crate::currency::base(app)),
                    regular: None,
                    target_currency: ctx.currency.clone(),
                    display: None,
                    notes: Default::default(),
                    user_id: ctx.user.as_ref().map(|u| u.id),
                };
                let r = app.block_on(crate::pipelines::price(app, c)).map_err(err)?;
                Ok(to_value(&serde_json::to_value(&r).map_err(err)?))
            })
        });
        env.add_function("url", |path: Option<String>, kw: Kwargs| -> Result<String, Error> {
            let ptype: Option<String> = kw.get("type").ok();
            with_app(|app, ctx| {
                if let Some(t) = ptype {
                    return Ok(crate::content::archive_url(app, &t, ctx.lang.as_deref()));
                }
                let home = crate::content::home_url(app, ctx.lang.as_deref());
                Ok(match path.as_deref() {
                    None | Some("") | Some("home") | Some("/") => home,
                    Some(p) => format!("{}/{}", home.trim_end_matches('/'), p.trim_start_matches('/')),
                })
            })
        });
        env.add_function("asset", |path: String| -> Result<String, Error> { with_app(|app, _| Ok(app.theme.asset_url(&app.site_url(), &path))) });
        env.add_function("user", || -> Result<Value, Error> {
            with_app(|_, ctx| Ok(ctx.user.as_ref().map(|u| to_value(&json!({"id": u.id, "login": u.login, "display_name": u.display_name, "role": u.role}))).unwrap_or(Value::from(()))))
        });
        env.add_function("site", || -> Result<Value, Error> { with_app(|app, ctx| Ok(to_value(&site_json(app, ctx)))) });
        env.add_function("pagination", || -> Result<Value, Error> { with_app(|_, ctx| Ok(ctx.pagination.as_ref().map(to_value).unwrap_or(Value::from(())))) });
        env.add_function("body_class", || -> Result<String, Error> {
            with_app(|app, ctx| {
                let v = crate::hooks::apply_filters_sync(app, "body_class", json!(ctx.body_classes), &Json::Null).map_err(err)?;
                Ok(v.as_array().map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(" ")).unwrap_or_default())
            })
        });
        env.add_function("head", || -> Result<Value, Error> {
            with_app(|app, ctx| Ok(Value::from_safe_string(crate::seo::head_html(app, ctx).map_err(err)? + &crate::adminbar::head(app, ctx))))
        });
        let footer = || -> Result<Value, Error> {
            with_app(|app, ctx| {
                let tpl = ctx.seo.as_ref().map(|s| s.template.clone()).unwrap_or_default();
                let mut h = crate::assets::footer_tags(app, &tpl);
                let v = crate::hooks::apply_filters_sync(app, "footer_html", Json::String(String::new()), &json!({"path": ctx.path})).map_err(err)?;
                h.push_str(&crate::security::sanitize_html(v.as_str().unwrap_or("")));
                h.push_str(&crate::adminbar::footer(app, ctx));
                Ok(Value::from_safe_string(h))
            })
        };
        env.add_function("footer_scripts", footer);
        env.add_function("footer", footer);
        env.add_function("breadcrumbs", || -> Result<Value, Error> {
            with_app(|_, ctx| {
                if ctx.breadcrumbs.len() < 2 {
                    return Ok(Value::from(""));
                }
                let mut h = String::from("<nav class=\"breadcrumbs\" aria-label=\"Breadcrumb\"><ol>");
                for (i, (name, url)) in ctx.breadcrumbs.iter().enumerate() {
                    let last = i + 1 == ctx.breadcrumbs.len();
                    if url.is_empty() || last {
                        h.push_str(&format!("<li{}>{}</li>", if last { " aria-current=\"page\"" } else { "" }, crate::util::html_escape(name)));
                    } else {
                        h.push_str(&format!("<li><a href=\"{}\">{}</a></li>", crate::util::html_escape(url), crate::util::html_escape(name)));
                    }
                }
                h.push_str("</ol></nav>");
                Ok(Value::from_safe_string(h))
            })
        });
        // The same trail as data, for themes with their own breadcrumb markup.
        env.add_function("breadcrumb_items", || -> Result<Value, Error> {
            with_app(|_, ctx| Ok(to_value(&Json::Array(ctx.breadcrumbs.iter().map(|(name, url)| json!({"name": name, "url": url})).collect()))))
        });
        env.add_function("thumbnail", |post: Value, size: Option<String>, kw: Kwargs| -> Result<Value, Error> {
            let size = size.unwrap_or_else(|| "medium".into());
            let priority: bool = kw.get("priority").unwrap_or(false);
            let class: String = kw.get("class").unwrap_or_else(|_| format!("attachment-{size} wp-post-image"));
            let thumb = post.get_attr("thumbnail").unwrap_or(Value::from(()));
            if thumb.is_none() || thumb.is_undefined() {
                return Ok(Value::from(()));
            }
            let j: Json = serde_json::to_value(&thumb).map_err(err)?;
            Ok(Value::from_safe_string(crate::seo::img_tag(&j, &size, priority, &class)))
        });
        env.add_function("shortcode", |name: String, kw: Kwargs| -> Result<Value, Error> {
            let attrs = kwargs_json(&kw);
            let mut src = format!("[{name}");
            for (k, v) in attrs.as_object().cloned().unwrap_or_default() {
                let val = match v {
                    Json::String(s) => s,
                    other => other.to_string(),
                };
                src.push_str(&format!(" {k}=\"{}\"", val.replace('"', "&quot;")));
            }
            src.push(']');
            with_app(|app, ctx| {
                if !app.plugins().shortcodes.contains_key(&name) {
                    app.log("warn", "shortcodes", &format!("template asked for unknown shortcode [{name}]"));
                    return Ok(Value::from(""));
                }
                Ok(Value::from_safe_string(crate::shortcodes::render_sync(app, &src, &shortcode_ctx(ctx, "template"), ctx.user.as_ref())))
            })
        });
        // Template functions registered by plugins and by the Rust part of the theme.
        for (name, plugin) in app.plugins().template_fns.clone() {
            let pid = plugin.clone();
            let fname = name.clone();
            env.add_function(name, move |args: minijinja::value::Rest<Value>, kw: Kwargs| -> Result<Value, Error> {
                let a: Vec<Json> = args.iter().map(|v| serde_json::to_value(v).unwrap_or(Json::Null)).collect();
                let k = kwargs_json(&kw);
                with_app(|app, ctx| {
                    let v = app
                        .plugins()
                        .call_sync(&pid, "template_fn", &json!({"name": fname, "args": a, "kwargs": k, "ctx": {"lang": ctx.lang, "user_id": ctx.user.as_ref().map(|u| u.id), "currency": ctx.currency, "query": ctx.query, "path": ctx.path, "main_query": ctx.main_query, "visitor": ctx.visitor, "single_id": ctx.single.as_ref().map(|s| s.0), "single_type": ctx.single.as_ref().map(|s| s.1.clone())}}))
                        .map_err(err)?;
                    // {"html": "..."} is HTML (sanitized), {"form_html": "..."} HTML with forms; anything else is data.
                    if let Some(h) = v.as_object().filter(|o| o.len() == 1).and_then(|o| o.get("html")).and_then(|h| h.as_str()) {
                        return Ok(Value::from_safe_string(crate::security::sanitize_html(h)));
                    }
                    if let Some(h) = v.as_object().filter(|o| o.len() == 1).and_then(|o| o.get("form_html")).and_then(|h| h.as_str()) {
                        return Ok(Value::from_safe_string(crate::security::sanitize_form_html(h)));
                    }
                    Ok(to_value(&v))
                })
            });
        }
        env
    }

    /// Renders a template. Synchronous; call from a blocking context.
    pub fn render(&self, app: &App, template: &str, ctx: RenderCtx, vars: Json) -> anyhow::Result<String> {
        let env = self.env(app);
        CURRENT.with(|c| *c.borrow_mut() = Some((app as *const App, ctx.clone())));
        let res = (|| {
            let tpl = env.get_template(template)?;
            let mut root = match vars {
                Json::Object(m) => m,
                _ => serde_json::Map::new(),
            };
            root.insert("site".into(), site_json(app, &ctx));
            let mut val = std::collections::BTreeMap::new();
            for (k, v) in root {
                val.insert(k, to_value(&v));
            }
            tpl.render(Value::from_iter(val))
        })();
        CURRENT.with(|c| *c.borrow_mut() = None);
        res.map_err(|e| {
            let mut msg = format!("{e}");
            let mut src = std::error::Error::source(&e);
            while let Some(s) = src {
                msg.push_str(&format!(": {s}"));
                src = s.source();
            }
            anyhow::anyhow!("template {template}: {msg}")
        })
    }
}

fn site_json(app: &App, ctx: &RenderCtx) -> Json {
    let cfg = app.cfg();
    json!({
        "name": app.settings.get_str(&app.reg, "general", "blogname"),
        "description": app.settings.get_str(&app.reg, "general", "blogdescription"),
        "url": crate::content::home_url(app, ctx.lang.as_deref()),
        "base_url": app.site_url(),
        "language": ctx.lang.clone().unwrap_or(cfg.site.default_language.clone()),
        "languages": cfg.site.languages,
        "locale": cfg.locale_for(ctx.lang.as_deref().unwrap_or(&cfg.site.default_language)).replace('_', "-"),
        "currency": ctx.currency,
        "currencies": cfg.currencies.list,
        "path": ctx.path,
        "search": ctx.query.get("s").cloned().unwrap_or_default(),
        "query": ctx.query,
        "theme": cfg.theme,
        "blog_public": app.settings.get_bool(&app.reg, "reading", "blog_public"),
        "mods": app.settings.get(&app.reg, "theme", "mods"),
    })
}

/// Items of a navigation menu; without a configured menu, the home page and
/// published pages (like wp_page_menu).
fn menu_items(app: &App, ctx: &RenderCtx, location: &str) -> Json {
    // A menu assigned on Appearance > Menus (nested items), else the older flat list.
    let assigned = app.block_on(crate::menus::location_tree(app, location, ctx.lang.as_deref()));
    let mut items = match assigned {
        Some(tree) => Json::Array(tree),
        None => app.settings.get(&app.reg, "menus", "locations").get(location).cloned().unwrap_or(Json::Null),
    };
    if !items.is_array() {
        let pages = app
            .block_on(crate::query::run(
                app,
                &wprust_types::query::QuerySpec {
                    types: Some(wprust_types::query::OneOrMany::One("page".into())),
                    parent: Some(0),
                    order: Some("menu_order_asc".into()),
                    limit: Some(20),
                    lang: ctx.lang.clone(),
                    ..Default::default()
                },
            ))
            .map(|r| r.items)
            .unwrap_or_default();
        let mut v = vec![json!({"title": app.i18n.t("Home", "default", &app.cfg().locale_for(ctx.lang.as_deref().unwrap_or("en"))), "url": crate::content::home_url(app, ctx.lang.as_deref())})];
        for p in pages {
            v.push(json!({"title": p["title"], "url": p["url"]}));
        }
        items = Json::Array(v);
    }
    // current: this page; current_ancestor: a sub-item is this page (current-menu-ancestor in WordPress).
    fn mark(items: &mut Json, current: &str) -> bool {
        let mut any = false;
        if let Json::Array(a) = items {
            for it in a.iter_mut() {
                let url = it["url"].as_str().unwrap_or("").to_string();
                let here = url == current || (url.ends_with('/') && current == url.trim_end_matches('/'));
                let below = it.get_mut("children").map(|ch| mark(ch, current)).unwrap_or(false);
                it["current"] = json!(here);
                it["current_ancestor"] = json!(below);
                any |= here || below;
            }
        }
        any
    }
    mark(&mut items, &format!("{}{}", app.site_url(), ctx.path));
    crate::hooks::apply_filters_sync(app, "nav_menu_items", items.clone(), &json!({"location": location})).unwrap_or(items)
}


/// Build-time check of a theme (constitution 24.1): the core must own <head>
/// and the end of <body>, and <html> must carry the language.
pub fn check_theme(paths: &SitePaths, themes: &[ThemeManifest]) -> anyhow::Result<()> {
    let mut all = String::new();
    for t in themes {
        for e in walkdir::WalkDir::new(paths.theme_dir(&t.id).join("templates")).into_iter().flatten() {
            if e.path().extension().map(|x| x == "html").unwrap_or(false) {
                all.push_str(&std::fs::read_to_string(e.path()).unwrap_or_default());
                all.push('\n');
            }
        }
    }
    let id = themes.first().map(|t| t.id.clone()).unwrap_or_default();
    let compact: String = all.chars().filter(|c| !c.is_whitespace()).collect();
    let mut missing = Vec::new();
    if !compact.contains("{{head()}}") {
        missing.push("{{ head() }} inside <head>");
    }
    if !compact.contains("{{footer_scripts()}}") {
        missing.push("{{ footer_scripts() }} before </body>");
    }
    let html_lang = regex::Regex::new(r"(?i)<html[^>]*\slang=").unwrap();
    if !html_lang.is_match(&all) {
        missing.push("a lang attribute on <html> (lang=\"{{ site.locale }}\")");
    }
    if !missing.is_empty() {
        anyhow::bail!("theme '{id}' does not pass the SEO check (constitution 24.1): missing {}", missing.join(", "));
    }
    Ok(())
}
