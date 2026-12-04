//! Admin request handling: authentication, CSRF nonces, the WordPress-like
//! menu and admin bar, the layout, and dispatch to the screens.

use super::{ajax, misc, posts, settings, terms, users};
use crate::app::App;
use crate::server::{build_req, html, redirect, Req, S};
use crate::users::User;
use axum::body::Bytes;
use axum::extract::{ConnectInfo, Path};
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use minijinja::{Environment, Value};
use serde_json::{json, Value as Json};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, OnceLock};

/// Everything a screen handler gets.
pub struct Ctx<'a> {
    pub app: &'a App,
    pub req: Req,
    pub user: User,
    pub form: HashMap<String, String>,
    /// Repeated form fields (checkbox lists: post_category[], post[]).
    pub form_multi: HashMap<String, Vec<String>>,
    /// Screen preferences of the user (user meta screen_prefs): per_page, hidden_columns, closed, hidden_boxes.
    pub prefs: Json,
    pub body: Bytes,
    pub base: String,
    pub locale: String,
    /// Comments awaiting moderation (the menu bubble).
    pub pending_comments: i64,
}

impl Ctx<'_> {
    pub fn t(&self, s: &str) -> String {
        self.app.i18n.t(s, "default", &self.locale)
    }
    pub fn tx(&self, s: &str, c: &str) -> String {
        self.app.i18n.tx(s, c, "default", &self.locale)
    }
    pub fn q(&self, k: &str) -> Option<String> {
        self.req.q(k)
    }
    pub fn f(&self, k: &str) -> String {
        self.form.get(k).cloned().unwrap_or_default()
    }
    pub fn can(&self, cap: &str) -> bool {
        self.app.user_can(&self.user, cap)
    }
    /// Bulk action of a list table: the top select (action) or, when it is unset, the bottom one (action2).
    pub fn bulk_action(&self) -> Option<String> {
        ["action", "action2"].iter().filter_map(|k| self.q(k).or_else(|| self.form.get(*k).cloned())).find(|a| a != "-1" && !a.is_empty())
    }
    /// Items per page chosen in Screen Options (WordPress option names like edit_post_per_page).
    pub fn per_page(&self, option: &str, default: u32) -> u32 {
        self.prefs["per_page"][option].as_u64().map(|v| v.clamp(1, 999) as u32).unwrap_or(default)
    }
    pub fn nonce(&self, action: &str) -> String {
        crate::users::create_nonce(self.app, action, self.user.id, self.req.session.as_deref().unwrap_or(""))
    }
    pub fn check_nonce(&self, action: &str) -> bool {
        let n = self.form.get("_wpnonce").cloned().or_else(|| self.q("_wpnonce")).unwrap_or_default();
        crate::users::verify_nonce(self.app, &n, action, self.user.id, self.req.session.as_deref().unwrap_or(""))
    }
    pub fn url(&self, rest: &str) -> String {
        format!("{}/{}", self.base, rest.trim_start_matches('/'))
    }
    pub fn post(&self) -> bool {
        self.req.method == Method::POST
    }
}

/// A rendered admin screen.
pub struct Screen {
    pub title: String,
    pub template: String,
    pub vars: Json,
    pub body_class: String,
    /// (top-level menu href, submenu href) used to mark the current item.
    pub current: (String, String),
    pub notices: Vec<(String, String)>,
    pub scripts: Vec<String>,
    pub styles: Vec<String>,
    pub inline_js: String,
    /// Script printed before the script tags (l10n and settings objects).
    pub pre_js: String,
    /// Markup printed at the end of the body (media templates, dialogs).
    pub footer_html: String,
    pub help: Option<String>,
    pub screen_options: Vec<(String, String)>,
    /// Boxes hidden while the user has not chosen in Screen Options (WordPress' default_hidden_meta_boxes).
    pub default_hidden: Vec<String>,
    /// Toggleable list columns (id, label) for Screen Options.
    pub columns: Vec<(String, String)>,
    /// Screen Options pagination: (option name, default).
    pub per_page: Option<(String, u32)>,
    /// Admin screen id; forms of the screen post back to the URL of the same name.
    pub pagenow: String,
    pub typenow: String,
}

impl Screen {
    pub fn new(title: &str, template: &str, vars: Json) -> Screen {
        Screen {
            title: title.into(),
            template: template.into(),
            vars,
            body_class: String::new(),
            current: (String::new(), String::new()),
            notices: vec![],
            scripts: vec![],
            styles: vec![],
            inline_js: String::new(),
            pre_js: String::new(),
            footer_html: String::new(),
            help: None,
            screen_options: vec![],
            default_hidden: vec![],
            columns: vec![],
            per_page: None,
            pagenow: String::new(),
            typenow: String::new(),
        }
    }
    pub fn current(mut self, top: &str, sub: &str) -> Self {
        self.current = (top.into(), sub.into());
        self
    }
    pub fn class(mut self, c: &str) -> Self {
        self.body_class = c.into();
        self
    }
    pub fn notice(mut self, kind: &str, text: String) -> Self {
        self.notices.push((kind.into(), text));
        self
    }
    pub fn pagenow(mut self, p: &str) -> Self {
        self.pagenow = p.into();
        self
    }
    pub fn columns(mut self, cols: Vec<(&str, String)>) -> Self {
        self.columns = cols.into_iter().map(|(a, b)| (a.to_string(), b)).collect();
        self
    }
    pub fn per_page(mut self, option: &str, default: u32) -> Self {
        self.per_page = Some((option.to_string(), default));
        self
    }
    pub fn help(mut self, h: &str) -> Self {
        self.help = Some(h.into());
        self
    }
}

pub enum Out {
    Page(Screen),
    Redirect(String),
    Json(Json),
    Raw(Response),
}

pub type R = anyhow::Result<Out>;

pub fn asset(p: &str) -> String {
    format!("/bs-assets/{p}?ver={}", crate::buildlock::CORE_VERSION)
}

pub const BASE_STYLES: &[&str] = &[
    "wp-includes/css/dashicons.min.css",
    "wp-includes/css/admin-bar.min.css",
    "wp-admin/css/common.min.css",
    "wp-admin/css/forms.min.css",
    "wp-admin/css/admin-menu.min.css",
    "wp-admin/css/dashboard.min.css",
    "wp-admin/css/list-tables.min.css",
    "wp-admin/css/edit.min.css",
    "wp-admin/css/revisions.min.css",
    "wp-admin/css/media.min.css",
    "wp-admin/css/themes.min.css",
    "wp-admin/css/about.min.css",
    "wp-admin/css/nav-menus.min.css",
    "wp-includes/css/wp-pointer.min.css",
    "wp-admin/css/widgets.min.css",
    "wp-admin/css/site-icon.min.css",
    "wp-admin/css/l10n.min.css",
    "wp-includes/css/dist/base-styles/admin-schemes.min.css",
    "wp-admin/css/wp-tooltip.min.css",
    "wp-includes/css/buttons.min.css",
    "wp-includes/css/wp-auth-check.min.css",
];

pub const BASE_SCRIPTS: &[&str] = &[
    "wp-includes/js/jquery/jquery.min.js",
    "wp-includes/js/jquery/jquery-migrate.min.js",
    "wp-includes/js/utils.min.js",
    "wp-includes/js/hoverIntent.min.js",
    "wp-includes/js/dist/hooks.min.js",
    "wp-includes/js/dist/i18n.min.js",
    "wp-includes/js/dist/dom-ready.min.js",
    "wp-includes/js/dist/a11y.min.js",
    "wp-admin/js/common.min.js",
    "wp-includes/js/hoverintent-js.min.js",
    "wp-includes/js/admin-bar.min.js",
    "wp-includes/js/clipboard.min.js",
    "wp-includes/js/underscore.min.js",
    "wp-includes/js/wp-util.min.js",
    "wp-includes/js/wp-ajax-response.min.js",
    "wp-includes/js/jquery/jquery.color.min.js",
    "wp-includes/js/wp-lists.min.js",
    "wp-includes/js/jquery/ui/core.min.js",
    "wp-includes/js/jquery/ui/mouse.min.js",
    "wp-includes/js/jquery/ui/sortable.min.js",
    "wp-includes/js/wp-tooltip.min.js",
    "wp-admin/js/postbox.min.js",
    "wp-admin/js/svg-painter.js",
];

pub fn scripts_url(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| asset(s)).collect()
}

// ---------------------------------------------------------------------------
// Templates
// ---------------------------------------------------------------------------

thread_local! {
    static LOCALE: std::cell::RefCell<(String, Option<Arc<App>>)> = const { std::cell::RefCell::new((String::new(), None)) };
}

/// The running App, for translations inside admin templates.
static APP: OnceLock<Arc<App>> = OnceLock::new();

fn env() -> &'static Environment<'static> {
    static ENV: OnceLock<Environment<'static>> = OnceLock::new();
    ENV.get_or_init(|| {
        let mut env = Environment::new();
        env.set_loader(|name| Ok(super::Templates::get(name).map(|f| String::from_utf8_lossy(&f.data).into_owned())));
        env.set_auto_escape_callback(|_| minijinja::AutoEscape::Html);
        env.add_function("__", |s: String| -> String { translate(&s, None) });
        env.add_function("_x", |s: String, c: String| -> String { translate(&s, Some(&c)) });
        env.add_filter("date", |v: String, fmt: Option<String>| crate::i18n::format_date(&v, &fmt.unwrap_or_else(|| "Y/m/d \\a\\t g:i a".into())));
        env
    })
}

fn translate(s: &str, ctx: Option<&str>) -> String {
    LOCALE.with(|l| {
        let b = l.borrow();
        match &b.1 {
            Some(app) => match ctx {
                Some(c) => app.i18n.tx(s, c, "default", &b.0),
                None => app.i18n.t(s, "default", &b.0),
            },
            None => s.to_string(),
        }
    })
}

/// Renders an admin template with the given variables.
pub fn render_fragment(app: &App, locale: &str, template: &str, vars: &Json) -> anyhow::Result<String> {
    let arc = APP.get().filter(|a| std::ptr::eq(Arc::as_ptr(a), app)).cloned();
    LOCALE.with(|l| *l.borrow_mut() = (locale.to_string(), arc));
    let r = env().get_template(template).and_then(|t| t.render(Value::from_serialize(vars)));
    LOCALE.with(|l| l.borrow_mut().1 = None);
    r.map_err(|e| {
        let mut msg = format!("{e}");
        let mut src = std::error::Error::source(&e);
        while let Some(s) = src {
            msg.push_str(&format!(": {s}"));
            src = s.source();
        }
        anyhow::anyhow!("admin template {template}: {msg}")
    })
}

// ---------------------------------------------------------------------------
// Menu
// ---------------------------------------------------------------------------

struct Item {
    id: String,
    href: String,
    title: String,
    icon: String,
    cap: String,
    pos: i32,
    sub: Vec<(String, String, String)>,
    class: String,
    /// Moderation bubble (Comments).
    count: Option<i64>,
}

fn item(id: &str, href: &str, title: String, icon: &str, cap: &str, pos: i32, class: &str, sub: Vec<(String, String, String)>) -> Item {
    Item { id: id.into(), href: href.into(), title, icon: icon.into(), cap: cap.into(), pos, sub, class: class.into(), count: None }
}

fn build_menu(c: &Ctx<'_>, current: &(String, String)) -> Vec<Json> {
    let app = c.app;
    let mut items: Vec<Item> = Vec::new();
    items.push(item("menu-dashboard", "index", c.t("Dashboard"), "dashicons-dashboard", "read", 2, "menu-icon-dashboard", vec![("index".into(), c.t("Home"), "read".into())]));
    let mut types: Vec<&crate::registry::ContentType> = app.reg.types.values().filter(|t| t.show_in_menu).collect();
    types.sort_by_key(|t| t.menu_position);
    for t in types {
        let list_href = if t.id == "post" { "edit".to_string() } else { format!("edit?post_type={}", t.id) };
        let new_href = if t.id == "post" { "post-new".to_string() } else { format!("post-new?post_type={}", t.id) };
        let mut sub = vec![
            (
                list_href.clone(),
                match t.id.as_str() {
                    "post" => c.t("All Posts"),
                    "page" => c.t("All Pages"),
                    _ => format!("{} {}", c.t("All"), t.label),
                },
                "edit_posts".to_string(),
            ),
            (
                new_href,
                match t.id.as_str() {
                    "post" => c.t("Add Post"),
                    "page" => c.t("Add Page"),
                    _ => format!("{} {}", c.t("Add"), t.singular),
                },
                "edit_posts".to_string(),
            ),
        ];
        for tax in &t.taxonomies {
            if let Some(tx) = app.reg.taxonomies.get(tax) {
                let href = if t.id == "post" { format!("edit-tags?taxonomy={tax}") } else { format!("edit-tags?taxonomy={tax}&post_type={}", t.id) };
                sub.push((href, c.t(&tx.label), "manage_categories".into()));
            }
        }
        let (id, class) = match t.id.as_str() {
            "post" => ("menu-posts".to_string(), "menu-icon-post".to_string()),
            "page" => ("menu-pages".to_string(), "menu-icon-page".to_string()),
            other => (format!("menu-posts-{other}"), format!("menu-icon-{other}")),
        };
        items.push(item(&id, &list_href, c.t(&t.label), &t.menu_icon, if t.id == "page" { "edit_pages" } else { "edit_posts" }, t.menu_position, &class, sub));
    }
    items.push(item(
        "menu-media",
        "upload",
        c.t("Media"),
        "dashicons-admin-media",
        "upload_files",
        10,
        "menu-icon-media",
        vec![("upload".into(), c.t("Library"), "upload_files".into()), ("media-new".into(), c.t("Add Media File"), "upload_files".into())],
    ));
    let mut comments_item = item("menu-comments", "edit-comments", c.t("Comments"), "dashicons-admin-comments", "edit_posts", 25, "menu-icon-comments", vec![]);
    comments_item.count = Some(c.pending_comments);
    items.push(comments_item);
    let mut appearance = vec![("themes".into(), c.t("Themes"), "switch_themes".into()), ("nav-menus".into(), c.t("Menus"), "edit_theme_options".into()), ("widgets".into(), c.t("Widgets"), "edit_theme_options".into())];
    let mut settings_sub = vec![
        ("options-general".into(), c.t("General"), "manage_options".into()),
        ("options-writing".into(), c.t("Writing"), "manage_options".into()),
        ("options-reading".into(), c.t("Reading"), "manage_options".into()),
        ("options-discussion".into(), c.t("Discussion"), "manage_options".into()),
        ("options-media".into(), c.t("Media"), "manage_options".into()),
        ("options-permalink".into(), c.t("Permalinks"), "manage_options".into()),
        ("options-privacy".into(), c.t("Privacy"), "manage_options".into()),
        ("content-types".into(), c.t("Content Types"), "manage_options".into()),
        ("taxonomies".into(), c.t("Taxonomies"), "manage_options".into()),
    ];
    if crate::currency::multi(app) {
        settings_sub.push(("currencies".into(), "Currencies".into(), "manage_currencies".into()));
    }
    let mut tools_sub = vec![
        ("tools".into(), c.t("Available Tools"), "edit_posts".into()),
        ("scheduler".into(), "Scheduler".into(), "manage_scheduler".into()),
        ("redirects".into(), "Redirects".into(), "manage_options".into()),
        ("security-log".into(), "Security Log".into(), "manage_options".into()),
        ("import".into(), c.t("Import"), "import".into()),
        ("export".into(), c.t("Export"), "export".into()),
        ("site-health".into(), c.t("Site Health"), "view_site_health_checks".into()),
        ("tools?page=knowledge".into(), "Knowledge Library".into(), "read".into()),
    ];
    let mut extra_top: Vec<Item> = Vec::new();
    for (sp, pid) in &app.reg.settings_pages {
        let href = format!("plugin-settings?page={}", sp.id);
        match sp.parent.as_deref() {
            Some("options-general") | Some("settings") => settings_sub.push((href, sp.menu_title.clone(), sp.capability.clone())),
            Some("tools") => tools_sub.push((href, sp.menu_title.clone(), sp.capability.clone())),
            Some("themes") => appearance.push((href, sp.menu_title.clone(), sp.capability.clone())),
            // Under a content type menu ("edit?post_type=product"), like add_submenu_page in WordPress.
            Some(parent) if items.iter().any(|i| i.href == parent) => {
                if let Some(t) = items.iter_mut().find(|i| i.href == parent) {
                    t.sub.push((href, sp.menu_title.clone(), sp.capability.clone()));
                }
            }
            _ => extra_top.push(item(&format!("toplevel_page_{}", sp.id), &href, sp.menu_title.clone(), sp.icon.as_deref().unwrap_or("dashicons-admin-generic"), &sp.capability, sp.position.unwrap_or(80), &format!("menu-icon-{pid}"), vec![])),
        }
    }
    for (pid, a) in app.plugins().admin_pages() {
        let href = format!("plugin?page={}", a.id);
        match a.parent.as_deref() {
            Some("options-general") | Some("settings") => settings_sub.push((href, a.menu_title.clone(), a.capability.clone())),
            Some("tools") => tools_sub.push((href, a.menu_title.clone(), a.capability.clone())),
            Some(parent) if parent.starts_with("plugin?page=") || parent.starts_with("plugin-settings?page=") => {
                if let Some(t) = extra_top.iter_mut().find(|i| i.href == parent) {
                    if t.sub.is_empty() {
                        let first = (t.href.clone(), t.title.clone(), t.cap.clone());
                        t.sub.push(first);
                    }
                    t.sub.push((href, a.menu_title.clone(), a.capability.clone()));
                }
            }
            Some(parent) if items.iter().any(|i| i.href == parent) => {
                if let Some(t) = items.iter_mut().find(|i| i.href == parent) {
                    t.sub.push((href, a.menu_title.clone(), a.capability.clone()));
                }
            }
            _ => extra_top.push(item(&format!("toplevel_page_{}", a.id), &href, a.menu_title.clone(), a.icon.as_deref().unwrap_or("dashicons-admin-generic"), &a.capability, a.position.unwrap_or(80), &format!("menu-icon-{pid}"), vec![])),
        }
    }
    items.push(item("menu-appearance", "themes", c.t("Appearance"), "dashicons-admin-appearance", "switch_themes", 60, "menu-icon-appearance", appearance));
    items.push(item("menu-plugins", "plugins", c.t("Plugins"), "dashicons-admin-plugins", "activate_plugins", 65, "menu-icon-plugins", vec![("plugins".into(), c.t("Installed Plugins"), "activate_plugins".into())]));
    let users_sub = if c.can("list_users") {
        vec![("users".into(), c.t("All Users"), "list_users".into()), ("user-new".into(), c.t("Add User"), "create_users".into()), ("profile".into(), c.t("Profile"), "read".into())]
    } else {
        vec![]
    };
    items.push(item("menu-users", if c.can("list_users") { "users" } else { "profile" }, if c.can("list_users") { c.t("Users") } else { c.t("Profile") }, "dashicons-admin-users", "read", 70, "menu-icon-users", users_sub));
    items.push(item("menu-tools", "tools", c.t("Tools"), "dashicons-admin-tools", "edit_posts", 75, "menu-icon-tools", tools_sub));
    items.push(item("menu-settings", "options-general", c.t("Settings"), "dashicons-admin-settings", "manage_options", 80, "menu-icon-settings", settings_sub));
    if crate::remote::configured(app) {
        items.push(item("menu-remote", "remote", "Remote site".into(), "dashicons-admin-site-alt3", "manage_options", 3, "menu-icon-remote", vec![("remote".into(), "Overview".into(), "manage_options".into()), ("remote?view=content".into(), "Content".into(), "manage_options".into())]));
    }
    items.extend(extra_top);
    items.sort_by_key(|i| i.pos);
    let visible: Vec<Item> = items.into_iter().filter(|i| c.can(&i.cap)).collect();
    let mut out = Vec::new();
    let mut last_group = 0;
    let n = visible.len();
    for (idx, it) in visible.into_iter().enumerate() {
        let group = if it.pos < 4 { 0 } else if it.pos < 59 { 1 } else { 2 };
        if group != last_group {
            out.push(json!({"separator": true}));
            last_group = group;
        }
        let subs: Vec<&(String, String, String)> = it.sub.iter().filter(|(_, _, cap)| c.can(cap)).collect();
        let is_current = it.href == current.0 || it.sub.iter().any(|(h, _, _)| *h == current.0 || *h == current.1);
        let sub: Vec<Json> = subs
            .iter()
            .enumerate()
            .map(|(i, (href, title, _))| {
                let cur = is_current && (*href == current.1 || (current.1.is_empty() && *href == current.0));
                let mut class = if i == 0 { "wp-first-item".to_string() } else { String::new() };
                if cur {
                    class.push_str(" current");
                }
                json!({"href": href, "title": title, "class": class.trim(), "current": cur})
            })
            .collect();
        let mut li: Vec<&str> = vec![];
        if !sub.is_empty() {
            li.push("wp-has-submenu");
        }
        li.push(if is_current {
            if sub.is_empty() {
                "current"
            } else {
                "wp-has-current-submenu wp-menu-open"
            }
        } else {
            "wp-not-current-submenu"
        });
        li.push("menu-top");
        if idx == 0 {
            li.push("wp-first-item menu-top-first");
        }
        if idx + 1 == n {
            li.push("menu-top-last");
        }
        let class = format!("{} {}", li.join(" "), it.class);
        let count = it.count.map(|n| {
            json!({"n": n, "text": c.app.i18n.tn("%s Comment in moderation", "%s Comments in moderation", n, "default", &c.locale).replace("%s", &n.to_string())})
        });
        out.push(json!({"id": it.id, "href": it.href, "title": it.title, "icon": it.icon, "li_class": class, "submenu": sub, "moderation": count}));
    }
    out
}

fn avatar() -> String {
    // Gravatar is an external service: the admin uses a local placeholder.
    asset("wprust/avatar.svg")
}

// ---------------------------------------------------------------------------
// Dispatch
// ---------------------------------------------------------------------------

pub async fn dispatch_root(s: S, ci: ConnectInfo<SocketAddr>, method: Method, uri: Uri, headers: HeaderMap, body: Bytes) -> Response {
    handle(s, ci, "index".into(), method, uri, headers, body).await
}

pub async fn dispatch(s: S, ci: ConnectInfo<SocketAddr>, Path(screen): Path<String>, method: Method, uri: Uri, headers: HeaderMap, body: Bytes) -> Response {
    handle(s, ci, screen, method, uri, headers, body).await
}

async fn handle(axum::extract::State(app): S, ConnectInfo(peer): ConnectInfo<SocketAddr>, screen: String, method: Method, uri: Uri, headers: HeaderMap, body: Bytes) -> Response {
    let _ = APP.set(app.clone());
    let base = app.cfg().admin_base();
    let req = build_req(&app, method, &uri, headers, peer).await;
    let Some(user) = req.user.clone() else {
        if screen == "ajax" {
            return (StatusCode::OK, "0").into_response();
        }
        let back = format!("{}{}", uri.path(), uri.query().map(|q| format!("?{q}")).unwrap_or_default());
        return redirect(&format!("{base}/login?redirect_to={}&reauth=1", urlencoding::encode(&back)));
    };
    if !app.user_can(&user, "read") {
        return html(StatusCode::FORBIDDEN, crate::server::error_page(&app, "Error", "Sorry, you are not allowed to access this page.".into()));
    }
    let ct = req.headers.get(http::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let mut form = HashMap::new();
    let mut form_multi: HashMap<String, Vec<String>> = HashMap::new();
    if ct.starts_with("application/x-www-form-urlencoded") {
        for (k, v) in url::form_urlencoded::parse(&body).into_owned() {
            form_multi.entry(k.trim_end_matches("[]").to_string()).or_default().push(v.clone());
            form.insert(k, v);
        }
    }
    let locale = if !user.locale.is_empty() { user.locale.clone() } else { app.cfg().locale_for(&app.cfg().site.default_language) };
    let prefs = load_prefs(&app, user.id).await;
    let pending_comments = if app.user_can(&user, "edit_posts") { crate::comments::pending_count(&app).await } else { 0 };
    let c = Ctx { app: &app, req, user, form, form_multi, body, base: base.clone(), locale, prefs, pending_comments };
    // Screen Options "Apply" (items per page) posts back to the same screen with its own nonce.
    if c.post() && c.form.contains_key("screen-options-apply") {
        let n = c.form.get("screenoptionnonce").cloned().unwrap_or_default();
        if crate::users::verify_nonce(&app, &n, "screen-options-nonce", c.user.id, c.req.session.as_deref().unwrap_or("")) {
            let option = c.f("wp_screen_options[option]");
            let value: u64 = c.f("wp_screen_options[value]").parse().unwrap_or(20);
            if option.ends_with("_per_page") && option.len() < 80 && option.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-') {
                update_prefs(&app, c.user.id, |p| p["per_page"][option.as_str()] = json!(value.clamp(1, 999))).await;
            }
        }
        let back = format!("{}{}", uri.path(), uri.query().map(|q| format!("?{q}")).unwrap_or_default());
        return redirect(&back);
    }
    // CSRF (security law 3): every state-changing admin request carries a nonce.
    let multipart_screens = ["async-upload", "media-new", "import"];
    if c.post() && screen != "ajax" && !multipart_screens.contains(&screen.as_str()) && !c.check_nonce(&format!("bs-{screen}")) {
        crate::security::event(&app, "csrf_refused", &c.req.ip, Some(c.user.id), &format!("admin {screen}"));
        return html(StatusCode::FORBIDDEN, crate::server::error_page(&app, "Something went wrong", c.t("The link you followed has expired.")));
    }
    let result = match screen.as_str() {
        "index" => misc::dashboard(&c).await,
        "edit" => posts::list(&c).await,
        "post-new" => posts::edit(&c, None).await,
        "post" => posts::post(&c).await,
        "upload" => super::media::library(&c).await,
        "media-new" => super::media::upload_page(&c).await,
        "async-upload" => super::media::async_upload(&c).await,
        "edit-tags" => terms::list(&c).await,
        "term" => terms::edit(&c).await,
        "users" => users::list(&c).await,
        "user-new" => users::new_user(&c).await,
        "user-edit" | "profile" => users::profile(&c, screen == "profile").await,
        "options-general" | "options-writing" | "options-reading" | "options-media" | "options-permalink" | "options-privacy" => settings::core(&c, &screen).await,
        "options-discussion" => super::comments::discussion(&c).await,
        "content-types" => super::structure::content_types(&c).await,
        "taxonomies" => super::structure::taxonomies(&c).await,
        "edit-comments" => super::comments::list(&c).await,
        "comment" => super::comments::action(&c).await,
        "plugin-settings" => settings::plugin_page(&c).await,
        "currencies" => settings::currencies(&c).await,
        "themes" => misc::themes(&c).await,
        "plugins" => misc::plugins(&c).await,
        "tools" => misc::tools(&c).await,
        "scheduler" => misc::scheduler(&c).await,
        "redirects" => misc::redirects(&c).await,
        "security-log" => misc::security_log(&c).await,
        "site-health" => misc::site_health(&c).await,
        "export" => misc::export(&c).await,
        "import" => misc::import(&c).await,
        "nav-menus" => super::menus::screen(&c).await,
        "widgets" => super::widgets::screen(&c).await,
        "remote" => misc::remote(&c).await,
        "plugin" => misc::plugin_page(&c).await,
        "ajax" => ajax::handle(&c).await,
        "skin.css" => misc::skin_css(&c).await,
        _ => Ok(Out::Raw(html(StatusCode::NOT_FOUND, crate::server::error_page(&app, "Not found", c.t("Sorry, you are not allowed to access this page."))))),
    };
    match result {
        Ok(Out::Page(s)) => html(StatusCode::OK, layout(&c, s)),
        Ok(Out::Redirect(to)) => redirect(&if to.starts_with('/') || to.starts_with("http") { to } else { c.url(&to) }),
        Ok(Out::Json(v)) => crate::server::json_resp(StatusCode::OK, &v),
        Ok(Out::Raw(r)) => r,
        Err(err) => {
            let msg = format!("{err:#}");
            if msg.starts_with("forbidden:") {
                crate::security::event(&app, "permission_denied", &c.req.ip, Some(c.user.id), &format!("admin {screen}: {msg}"));
                return html(StatusCode::FORBIDDEN, crate::server::error_page(&app, "Error", c.t("Sorry, you are not allowed to access this page.")));
            }
            app.log("error", "admin", &format!("{screen}: {msg}"));
            html(StatusCode::INTERNAL_SERVER_ERROR, crate::server::error_page(&app, "Error", msg))
        }
    }
}

/// Screen preferences of a user (one JSON user meta).
pub async fn load_prefs(app: &App, user_id: i64) -> Json {
    match crate::meta::get(app, app.db(), &crate::meta::Obj::user(user_id), "screen_prefs", None).await {
        Ok(v) if v.is_object() => v,
        _ => json!({}),
    }
}

/// Changes the screen preferences of a user. WordPress scripts send several saves at once
/// (one per toggled box), so the read-modify-write is serialized and retried on a deadlock.
pub async fn update_prefs(app: &App, user_id: i64, change: impl FnOnce(&mut Json)) {
    static LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _guard = LOCK.lock().await;
    let mut prefs = load_prefs(app, user_id).await;
    change(&mut prefs);
    let mut last = None;
    for _ in 0..3 {
        match crate::meta::set(app, app.db(), &crate::meta::Obj::user(user_id), "screen_prefs", &prefs, None).await {
            Ok(()) => return,
            Err(e) => last = Some(e),
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    if let Some(e) = last {
        app.log("warn", "admin", &format!("screen preferences not saved: {e:#}"));
    }
}

/// The WordPress screen id (pagenow in JS): edit-post, edit-page, edit-category, post, page, upload, users...
fn screen_id(c: &Ctx<'_>, s: &Screen) -> String {
    match s.pagenow.as_str() {
        "edit" => format!("edit-{}", if s.typenow.is_empty() { "post" } else { &s.typenow }),
        "post" => if s.typenow.is_empty() { "post".into() } else { s.typenow.clone() },
        "edit-tags" => format!("edit-{}", c.q("taxonomy").unwrap_or_else(|| "category".into())),
        p => p.to_string(),
    }
}

/// Help of a screen: captured WordPress help when there is one for it.
fn help_html(c: &Ctx<'_>, s: &Screen) -> Option<String> {
    let key = match s.pagenow.as_str() {
        "edit" if s.typenow == "page" => "edit-page".to_string(),
        "post" if s.typenow == "page" => "post-page".to_string(),
        "post" if s.typenow == "attachment" => "media-new".to_string(),
        "edit-tags" if c.q("taxonomy").as_deref() == Some("post_tag") => "edit-tags-tag".to_string(),
        "user-edit" => "profile".to_string(),
        p => p.to_string(),
    };
    let f = super::Help::get(&format!("{key}.html"))?;
    Some(String::from_utf8_lossy(&f.data).replace("__ADMIN__", &c.base))
}

/// Refuses the request unless the user has the capability.
pub fn require(c: &Ctx<'_>, cap: &str) -> anyhow::Result<()> {
    if c.can(cap) {
        Ok(())
    } else {
        anyhow::bail!("forbidden: {cap}")
    }
}

pub fn layout(c: &Ctx<'_>, s: Screen) -> String {
    let app = c.app;
    let cfg = app.cfg();
    // The admin skin is chosen for the whole site (system.json admin_skin), not per user.
    let skin = cfg.admin_skin.clone();
    let mut styles: Vec<String> = BASE_STYLES.iter().map(|p| asset(p)).collect();
    styles.extend(s.styles.iter().cloned());
    if skin != "fresh" {
        styles.push(format!("{}/skin.css?skin={skin}&ver={}", c.base, crate::buildlock::CORE_VERSION));
    }
    styles.push(asset("wprust/admin.css"));
    let mut scripts = scripts_url(BASE_SCRIPTS);
    scripts.extend(s.scripts.iter().cloned());
    let menu = build_menu(c, &s.current);
    let mut new_items = vec![];
    let mut type_ids: Vec<String> = vec!["post".into(), "page".into()];
    type_ids.extend(app.reg.types.keys().filter(|k| !["post", "page", "attachment"].contains(&k.as_str())).cloned());
    for t in type_ids {
        if let Some(ct) = app.reg.types.get(&t) {
            new_items.push(json!({"id": t, "title": c.t(&ct.singular), "href": if t == "post" { c.url("post-new") } else { c.url(&format!("post-new?post_type={t}")) }}));
        }
    }
    let media_pos = 1.min(new_items.len());
    new_items.insert(media_pos, json!({"id": "media", "title": c.t("Media"), "href": c.url("media-new")}));
    if c.can("create_users") {
        new_items.push(json!({"id": "user", "title": c.t("User"), "href": c.url("user-new")}));
    }
    let session = c.req.session.clone().unwrap_or_default();
    let logout = format!("{}/logout?_wpnonce={}", c.base, crate::users::create_nonce(app, "log-out", c.user.id, &session));
    let mut vars = match s.vars.clone() {
        Json::Object(m) => m,
        _ => serde_json::Map::new(),
    };
    let remote = cfg.remote.as_ref().map(|r| format!("Remote: {}", r.name.clone().unwrap_or(r.url.clone())));
    // Screen Options state of this user for this screen.
    let sid = screen_id(c, &s);
    let hidden_boxes = c.prefs["hidden_boxes"][sid.as_str()].as_array().cloned().unwrap_or_else(|| s.default_hidden.iter().map(|b| json!(b)).collect());
    let screen_options: Vec<Json> = s.screen_options.iter().map(|(id, t)| json!({"id": id, "title": t, "hidden": hidden_boxes.contains(&json!(id))})).collect();
    let hidden_cols = c.prefs["hidden_columns"][sid.as_str()].as_array().cloned().unwrap_or_default();
    let columns: Vec<Json> = s.columns.iter().map(|(id, label)| json!({"id": id, "label": label, "hidden": hidden_cols.contains(&json!(id))})).collect();
    // Printed inside <script>: "</" must not close the tag.
    let prefs_js = json!({"hidden_columns": c.prefs["hidden_columns"][sid.as_str()], "closed": c.prefs["closed"][sid.as_str()], "hidden_boxes": hidden_boxes})
        .to_string()
        .replace("</", "<\\/");
    let globals = json!({
        "title": s.title,
        "site_name": app.settings.get_str(&app.reg, "general", "blogname"),
        "site_url": app.site_url(),
        "has_front": cfg.has_role("front"),
        "base": c.base,
        "lang_attr": c.locale.replace('_', "-"),
        "locale_class": c.locale.to_lowercase().replace('_', "-"),
        "skin": skin,
        "styles": styles,
        "scripts": scripts,
        "inline_js": s.inline_js,
        // Globals WordPress prints for its base admin scripts (wp-ajax-response, wp-util, common).
        "pre_js": format!(
            "var wpAjax = {{\"noPerm\":{},\"broken\":{}}};
var _wpUtilSettings = {{\"ajax\":{{\"url\":\"{}/ajax\"}}}};
var bulkActionObserverIds = {{\"bulk_action\":\"action\",\"changeit\":\"new_role\"}};
var wpApiSettings = {{\"root\":\"/api/\",\"nonce\":\"{}\",\"header\":\"X-BS-Nonce\"}};
{}",
            json!(c.t("Sorry, you are not allowed to do that.")),
            json!(c.t("An error occurred while processing your request. Please try again later.")),
            c.base,
            c.nonce("rest"),
            s.pre_js
        ),
        "footer_html": s.footer_html,
        "body_class": s.body_class,
        "pagenow": s.pagenow,
        "typenow": s.typenow,
        "adminpage": format!("{}-php", s.pagenow),
        "menu": menu,
        "new_items": new_items,
        "user": {"display_name": c.user.display_name, "login": c.user.login, "id": c.user.id},
        "avatar_small": avatar(),
        "avatar_big": avatar(),
        "logout_url": logout,
        "notices": s.notices.iter().map(|(k, t)| json!({"type": k, "text": t, "dismissible": true})).collect::<Vec<_>>(),
        "help": s.help,
        "screen_options": screen_options,
        "core_version": crate::buildlock::CORE_VERSION,
        "core_version_class": crate::buildlock::CORE_VERSION.replace('.', "-"),
        "instance_roles": cfg.instance.roles.join(", "),
        "remote": remote,
        "nonce": c.nonce(&format!("bs-{}", s.pagenow)),
        "screen_id": sid,
        "help_html": if s.help.is_some() { None } else { help_html(c, &s) },
        "screenoptionnonce": c.nonce("screen-options-nonce"),
        "columns": columns,
        "per_page": s.per_page.as_ref().map(|(o, d)| json!({"option": o, "value": c.per_page(o, *d)})),
        "screen_prefs_js": prefs_js,
        "toolbar_comments": if c.can("edit_posts") {
            Some(json!({"n": c.pending_comments, "text": app.i18n.tn("%s Comment in moderation", "%s Comments in moderation", c.pending_comments, "default", &c.locale).replace("%s", &c.pending_comments.to_string())}))
        } else {
            None
        },
    });
    for (k, v) in globals.as_object().cloned().unwrap_or_default() {
        vars.entry(k).or_insert(v);
    }
    vars.insert("site_icon_tags".into(), json!(crate::media::site_icon_tags(app)));
    let content = render_fragment(app, &c.locale, &s.template, &Json::Object(vars.clone()))
        .unwrap_or_else(|e| format!("<div class=\"wrap\"><div class=\"notice notice-error\"><p>{}</p></div></div>", crate::util::html_escape(&e.to_string())));
    vars.insert("content".into(), json!(content));
    render_fragment(app, &c.locale, "layout.html", &Json::Object(vars)).unwrap_or_else(|e| format!("layout error: {}", crate::util::html_escape(&e.to_string())))
}
