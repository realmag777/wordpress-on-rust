//! WP Rust plugin SDK.
//!
//! A plugin implements [`Plugin`], registers its handlers through the
//! [`Registrar`] and exports itself with [`export_plugin!`]. Everything the
//! plugin registers must be declared in its `plugin.json`; the core compares
//! both and refuses to load the plugin on any difference (law 4).
//!
//! ```ignore
//! use wprust_sdk::prelude::*;
//!
//! #[derive(Default)]
//! struct Hello;
//! impl Plugin for Hello {
//!     fn register(&mut self, r: &mut Registrar) -> PResult<()> {
//!         r.filter("the_title", |_host, v, _args| Ok(v));
//!         Ok(())
//!     }
//! }
//! wprust_sdk::export_plugin!(Hello);
//! ```

pub use wprust_types as types;
pub use serde_json::{json, Value as Json};

use wprust_types::abi::{self, BsBuf, HostApi, PluginApi};
use wprust_types::hooks::PriceContext;
use wprust_types::query::{QueryResult, QuerySpec};
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::Arc;

pub const SDK_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const RUSTC_VERSION: &str = env!("WPRUST_RUSTC");

pub type PResult<T> = Result<T, String>;

pub mod prelude {
    pub use crate::{
        export_plugin, json, AdminPage, AdminPageRequest, AdminPageResponse, Host, Json, McpCaller, PResult, Plugin,
        Registrar, Request, Response,
    };
    pub use wprust_types::hooks::PriceContext;
    pub use wprust_types::query::{MetaFilter, MetaOp, QuerySpec, TaxFilter};
    pub use wprust_types::{Currency, Decimal, ExchangeRate, Money};
}

// ---------------------------------------------------------------------------
// Host handle
// ---------------------------------------------------------------------------

/// Handle to the core services. Cheap to clone, usable from any thread.
#[derive(Clone)]
pub struct Host {
    inner: Arc<HostInner>,
}

type MockFn = Box<dyn Fn(&str, &Json) -> PResult<Json> + Send + Sync>;

struct HostInner {
    api: HostApiCopy,
    /// Test double used instead of the real core.
    mock: Option<MockFn>,
}

#[derive(Clone, Copy)]
struct HostApiCopy {
    ctx: *mut c_void,
    call: abi::CallFn,
    free: abi::FreeFn,
}
// The core guarantees that the host context is thread-safe.
unsafe impl Send for HostApiCopy {}
unsafe impl Sync for HostApiCopy {}

impl Host {
    /// A host backed by a closure; for plugin unit tests.
    pub fn mock(f: impl Fn(&str, &Json) -> PResult<Json> + Send + Sync + 'static) -> Host {
        unsafe extern "C" fn nop_call(_: *mut c_void, _: *const u8, _: usize, _: *const u8, _: usize) -> BsBuf {
            BsBuf::from_vec(abi::err_json("mock"))
        }
        unsafe extern "C" fn nop_free(b: BsBuf) {
            drop(unsafe { b.into_vec() });
        }
        Host {
            inner: Arc::new(HostInner {
                api: HostApiCopy { ctx: std::ptr::null_mut(), call: nop_call, free: nop_free },
                mock: Some(Box::new(f)),
            }),
        }
    }

    /// Raw call into the core: `method` with a JSON payload.
    pub fn call(&self, method: &str, payload: &Json) -> PResult<Json> {
        if let Some(m) = &self.inner.mock {
            return m(method, payload);
        }
        let body = serde_json::to_vec(payload).map_err(|e| e.to_string())?;
        let api = self.inner.api;
        let answer = unsafe {
            let buf = (api.call)(api.ctx, method.as_ptr(), method.len(), body.as_ptr(), body.len());
            let bytes = buf.as_slice().to_vec();
            (api.free)(buf);
            bytes
        };
        abi::decode_answer(&answer)
    }

    pub fn log(&self, level: &str, msg: &str) {
        let _ = self.call("log", &json!({"level": level, "message": msg}));
    }
    pub fn info(&self, msg: &str) {
        self.log("info", msg)
    }
    pub fn warn(&self, msg: &str) {
        self.log("warn", msg)
    }

    /// Runs the core query engine.
    pub fn query(&self, spec: &QuerySpec) -> PResult<QueryResult> {
        let v = self.call("query", &serde_json::to_value(spec).map_err(|e| e.to_string())?)?;
        serde_json::from_value(v).map_err(|e| e.to_string())
    }
    pub fn post_get(&self, id: i64) -> PResult<Option<Json>> {
        let v = self.call("post.get", &json!({"id": id}))?;
        Ok(if v.is_null() { None } else { Some(v) })
    }
    pub fn post_save(&self, post: &Json) -> PResult<i64> {
        let v = self.call("post.save", post)?;
        Ok(v.get("id").and_then(|x| x.as_i64()).unwrap_or(0))
    }
    pub fn meta_get(&self, object: &str, id: i64, key: &str) -> PResult<Json> {
        self.call("meta.get", &json!({"object": object, "id": id, "key": key}))
    }
    pub fn meta_set(&self, object: &str, id: i64, key: &str, value: &Json) -> PResult<()> {
        self.call("meta.set", &json!({"object": object, "id": id, "key": key, "value": value})).map(|_| ())
    }
    pub fn setting(&self, group: &str, key: &str) -> PResult<Json> {
        self.call("settings.get", &json!({"group": group, "key": key}))
    }
    pub fn setting_set(&self, group: &str, key: &str, value: &Json) -> PResult<()> {
        self.call("settings.set", &json!({"group": group, "key": key, "value": value})).map(|_| ())
    }
    pub fn transient_get(&self, key: &str) -> PResult<Option<Json>> {
        let v = self.call("transient.get", &json!({"key": key}))?;
        Ok(if v.is_null() { None } else { Some(v) })
    }
    /// Every transient must have a lifetime (constitution 7.13).
    pub fn transient_set(&self, key: &str, value: &Json, ttl_secs: u64) -> PResult<()> {
        self.call("transient.set", &json!({"key": key, "value": value, "ttl": ttl_secs})).map(|_| ())
    }
    pub fn transient_delete(&self, key: &str) -> PResult<()> {
        self.call("transient.delete", &json!({"key": key})).map(|_| ())
    }
    /// Object cache in process memory (constitution 21). Tags: "content" (flushed by the
    /// core on any content, term or settings change) or "<plugin id>:<name>".
    pub fn cache_get(&self, key: &str) -> PResult<Option<Json>> {
        let v = self.call("cache.get", &json!({"key": key}))?;
        Ok(if v.is_null() { None } else { Some(v) })
    }
    pub fn cache_set(&self, key: &str, value: &Json, ttl_secs: u64, tags: &[&str]) -> PResult<()> {
        self.call("cache.set", &json!({"key": key, "value": value, "ttl": ttl_secs, "tags": tags})).map(|_| ())
    }
    pub fn cache_delete(&self, key: &str) -> PResult<()> {
        self.call("cache.delete", &json!({"key": key})).map(|_| ())
    }
    /// Flushes one of the plugin's tags, or everything it stored (`None`); returns the count.
    pub fn cache_flush(&self, tag: Option<&str>) -> PResult<u64> {
        Ok(self.call("cache.flush", &json!({"tag": tag}))?.as_u64().unwrap_or(0))
    }
    /// Outgoing HTTP through the core (plugins carry no TLS stack of their own).
    pub fn http(&self, method: &str, url: &str, headers: &Json, body: Option<&str>) -> PResult<HttpResponse> {
        let v = self.call(
            "http.fetch",
            &json!({"method": method, "url": url, "headers": headers, "body": body, "timeout": 30}),
        )?;
        serde_json::from_value(v).map_err(|e| e.to_string())
    }
    /// Runs the price pipeline of the core.
    pub fn price(&self, ctx: &PriceContext) -> PResult<PriceContext> {
        let v = self.call("price.compute", &serde_json::to_value(ctx).map_err(|e| e.to_string())?)?;
        serde_json::from_value(v).map_err(|e| e.to_string())
    }
    /// Translates a string through the .po/.mo files of the given text domain.
    pub fn t(&self, text: &str, domain: &str, lang: Option<&str>) -> String {
        self.call("t", &json!({"text": text, "domain": domain, "lang": lang}))
            .ok()
            .and_then(|v| v.as_str().map(String::from))
            .unwrap_or_else(|| text.to_string())
    }
    /// Structured access to the plugin's own tables (`tables` in plugin.json).
    /// There is no raw SQL: the core builds parameterised statements from the
    /// declared columns (security law 4).
    ///
    /// `filter` is `{"column": value}` (equality) or `{"column": {"op": "lt", "value": 5}}`
    /// with ops eq, ne, lt, lte, gt, gte, in, like, is_null.
    pub fn table_select(&self, table: &str, filter: &Json, order: Option<&str>, limit: Option<u32>) -> PResult<Vec<Json>> {
        let v = self.call("table.select", &json!({"table": table, "where": filter, "order": order, "limit": limit}))?;
        Ok(v.as_array().cloned().unwrap_or_default())
    }
    pub fn table_insert(&self, table: &str, row: &Json) -> PResult<i64> {
        let v = self.call("table.insert", &json!({"table": table, "row": row}))?;
        Ok(v.get("id").and_then(|x| x.as_i64()).unwrap_or(0))
    }
    /// Several rows in one transaction (all or none).
    pub fn table_insert_many(&self, table: &str, rows: &[Json]) -> PResult<u64> {
        Ok(self.call("table.insert_many", &json!({"table": table, "rows": rows}))?["inserted"].as_u64().unwrap_or(0))
    }
    /// Atomic change of an integer post meta: Ok(Some(new value)), Ok(None) when it would go below `min`.
    pub fn meta_add(&self, id: i64, key: &str, delta: i64, min: Option<i64>) -> PResult<Option<i64>> {
        let r = self.call("meta.add", &json!({"id": id, "key": key, "delta": delta, "min": min}))?;
        Ok(if r["ok"].as_bool().unwrap_or(false) { r["value"].as_i64() } else { None })
    }
    /// Random hex token of `bytes` random bytes (8..64).
    pub fn random_token(&self, bytes: u32) -> PResult<String> {
        Ok(self.call("random.token", &json!({"bytes": bytes}))?.as_str().unwrap_or("").to_string())
    }
    pub fn table_update(&self, table: &str, set: &Json, filter: &Json) -> PResult<u64> {
        let v = self.call("table.update", &json!({"table": table, "set": set, "where": filter}))?;
        Ok(v.get("affected").and_then(|x| x.as_u64()).unwrap_or(0))
    }
    pub fn table_delete(&self, table: &str, filter: &Json) -> PResult<u64> {
        let v = self.call("table.delete", &json!({"table": table, "where": filter}))?;
        Ok(v.get("affected").and_then(|x| x.as_u64()).unwrap_or(0))
    }
    /// Sends an e-mail through the core mailer.
    pub fn mail(&self, to: &str, subject: &str, body: &str) -> PResult<()> {
        self.call("mail.send", &json!({"to": to, "subject": subject, "body": body})).map(|_| ())
    }
    /// Stores a file through the core media API (type and size rules of system.json apply).
    pub fn media_upload(&self, filename: &str, base64_data: &str) -> PResult<i64> {
        let v = self.call("media.upload", &json!({"filename": filename, "data_base64": base64_data}))?;
        Ok(v.get("id").and_then(|x| x.as_i64()).unwrap_or(0))
    }
    pub fn do_action(&self, hook: &str, payload: &Json) -> PResult<()> {
        self.call("hook.action", &json!({"hook": hook, "payload": payload})).map(|_| ())
    }
    pub fn apply_filters(&self, hook: &str, value: &Json, args: &Json) -> PResult<Json> {
        self.call("hook.filter", &json!({"hook": hook, "value": value, "args": args}))
    }
    pub fn site(&self) -> PResult<Json> {
        self.call("site.info", &json!({}))
    }
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct HttpResponse {
    pub status: u16,
    #[serde(default)]
    pub headers: HashMap<String, String>,
    #[serde(default)]
    pub body: String,
}

// ---------------------------------------------------------------------------
// Requests handled by plugin routes and admin pages
// ---------------------------------------------------------------------------

/// What a plugin route receives. Never the raw HTTP request (security law 1):
/// `input` was parsed and validated by the core against the schema declared
/// in plugin.json, the capability was checked, CSRF was verified.
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize, Default)]
pub struct Request {
    pub method: String,
    pub path: String,
    /// Path placeholders ("/tg/{bot}" -> bot).
    #[serde(default)]
    pub params: HashMap<String, String>,
    /// Validated input (query string for GET, body otherwise).
    #[serde(default)]
    pub input: Json,
    /// Only the headers listed in the route declaration.
    #[serde(default)]
    pub headers: HashMap<String, String>,
    #[serde(default)]
    pub user_id: Option<i64>,
    /// Visitor session id for routes declared with "visitor" (opaque, 64 hex chars).
    #[serde(default)]
    pub visitor: Option<String>,
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct Response {
    pub status: u16,
    #[serde(default)]
    pub headers: HashMap<String, String>,
    #[serde(default)]
    pub body: String,
}

impl Response {
    pub fn json(v: &Json) -> Response {
        let mut h = HashMap::new();
        h.insert("content-type".into(), "application/json".into());
        Response { status: 200, headers: h, body: v.to_string() }
    }
    pub fn text(status: u16, s: &str) -> Response {
        let mut h = HashMap::new();
        h.insert("content-type".into(), "text/plain; charset=utf-8".into());
        Response { status, headers: h, body: s.into() }
    }
    pub fn html(s: String) -> Response {
        let mut h = HashMap::new();
        h.insert("content-type".into(), "text/html; charset=utf-8".into());
        Response { status: 200, headers: h, body: s }
    }
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct AdminPage {
    pub id: String,
    pub title: String,
    pub menu_title: String,
    /// Parent menu slug ("options-general", "tools", ...) or None for a top-level item.
    #[serde(default)]
    pub parent: Option<String>,
    pub capability: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub position: Option<i32>,
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize, Default)]
pub struct AdminPageRequest {
    pub page: String,
    pub method: String,
    /// Validated query string and posted form (schema `input` of the admin page).
    #[serde(default)]
    pub input: Json,
    #[serde(default)]
    pub user_id: i64,
    /// Nonce the page must embed in its forms as `_wpnonce`.
    #[serde(default)]
    pub nonce: String,
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize, Default)]
pub struct AdminPageResponse {
    /// Inner HTML of the `.wrap` block.
    #[serde(default)]
    pub html: String,
    #[serde(default)]
    pub redirect: Option<String>,
    /// Admin notice shown above the content.
    #[serde(default)]
    pub notice: Option<String>,
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize, Default)]
pub struct McpCaller {
    /// "admin", "executor" or "public".
    pub level: String,
    #[serde(default)]
    pub key_id: Option<i64>,
    #[serde(default)]
    pub channel: Option<String>,
}

// ---------------------------------------------------------------------------
// Registration
// ---------------------------------------------------------------------------

type ActionFn = Box<dyn Fn(&Host, &Json) -> PResult<()> + Send + Sync>;
type FilterFn = Box<dyn Fn(&Host, Json, &Json) -> PResult<Json> + Send + Sync>;
type StageFn = Box<dyn Fn(&Host, PriceContext) -> PResult<PriceContext> + Send + Sync>;
type GenericStageFn = Box<dyn Fn(&Host, Json) -> PResult<Json> + Send + Sync>;
type RouteFn = Box<dyn Fn(&Host, Request) -> PResult<Response> + Send + Sync>;
type CronFn = Box<dyn Fn(&Host) -> PResult<String> + Send + Sync>;
type McpFn = Box<dyn Fn(&Host, &Json, &McpCaller) -> PResult<Json> + Send + Sync>;
type TplFn = Box<dyn Fn(&Host, &[Json], &Json) -> PResult<Json> + Send + Sync>;
type RestFn = Box<dyn Fn(&Host, Request) -> PResult<Json> + Send + Sync>;
type MailFn = Box<dyn Fn(&Host, &Json) -> PResult<()> + Send + Sync>;
type ShortcodeFn = Box<dyn Fn(&Host, &Json, Option<&str>, &Json) -> PResult<String> + Send + Sync>;
type AdminFn = Box<dyn Fn(&Host, AdminPageRequest) -> PResult<AdminPageResponse> + Send + Sync>;

/// Collects what a plugin registers.
#[derive(Default)]
pub struct Registrar {
    actions: HashMap<String, Vec<ActionFn>>,
    filters: HashMap<String, Vec<FilterFn>>,
    price_stages: HashMap<String, StageFn>,
    stages: HashMap<(String, String), GenericStageFn>,
    routes: Vec<(String, String, String)>,
    route_fns: HashMap<String, RouteFn>,
    cron: HashMap<String, CronFn>,
    mcp: Vec<String>,
    mcp_fns: HashMap<String, McpFn>,
    tpl: HashMap<String, TplFn>,
    admin: Vec<AdminPage>,
    admin_fns: HashMap<String, AdminFn>,
    shortcodes: HashMap<String, ShortcodeFn>,
    rest: HashMap<String, RestFn>,
    mail: Option<MailFn>,
}

impl Registrar {
    pub fn action(&mut self, hook: &str, f: impl Fn(&Host, &Json) -> PResult<()> + Send + Sync + 'static) {
        self.actions.entry(hook.into()).or_default().push(Box::new(f));
    }
    /// `f(host, value, args) -> new value`
    pub fn filter(&mut self, hook: &str, f: impl Fn(&Host, Json, &Json) -> PResult<Json> + Send + Sync + 'static) {
        self.filters.entry(hook.into()).or_default().push(Box::new(f));
    }
    /// A stage of the core `price` pipeline.
    pub fn price_stage(
        &mut self,
        stage: &str,
        f: impl Fn(&Host, PriceContext) -> PResult<PriceContext> + Send + Sync + 'static,
    ) {
        self.price_stages.insert(stage.into(), Box::new(f));
    }
    /// A stage of any other pipeline (request, content_save, plugin pipelines).
    pub fn stage(&mut self, pipeline: &str, stage: &str, f: impl Fn(&Host, Json) -> PResult<Json> + Send + Sync + 'static) {
        self.stages.insert((pipeline.into(), stage.into()), Box::new(f));
    }
    /// `path` uses `{name}` placeholders: "/tg/{bot}/webhook".
    pub fn route(
        &mut self,
        id: &str,
        method: &str,
        path: &str,
        f: impl Fn(&Host, Request) -> PResult<Response> + Send + Sync + 'static,
    ) {
        self.routes.push((id.into(), method.to_uppercase(), path.into()));
        self.route_fns.insert(id.into(), Box::new(f));
    }
    pub fn cron(&mut self, id: &str, f: impl Fn(&Host) -> PResult<String> + Send + Sync + 'static) {
        self.cron.insert(id.into(), Box::new(f));
    }
    /// Description, capability and input schema of the tool live in plugin.json.
    pub fn mcp_tool(&mut self, name: &str, f: impl Fn(&Host, &Json, &McpCaller) -> PResult<Json> + Send + Sync + 'static) {
        self.mcp.push(name.into());
        self.mcp_fns.insert(name.into(), Box::new(f));
    }
    /// A function callable from theme templates: `{{ name(arg1, key=value) }}`. The request
    /// context ({lang, user_id, currency, query, path}) is in `kwargs["_ctx"]`.
    pub fn template_fn(&mut self, name: &str, f: impl Fn(&Host, &[Json], &Json) -> PResult<Json> + Send + Sync + 'static) {
        self.tpl.insert(name.into(), Box::new(f));
    }
    /// A shortcode: `f(host, attrs, content, ctx)` returns text (escaped by the core) or
    /// HTML (sanitized by the core), as declared in plugin.json. `attrs` were
    /// validated against the declared schema; `ctx` carries {post_id, user_id, lang}.
    pub fn shortcode(&mut self, name: &str, f: impl Fn(&Host, &Json, Option<&str>, &Json) -> PResult<String> + Send + Sync + 'static) {
        self.shortcodes.insert(name.into(), Box::new(f));
    }
    /// A REST endpoint under /api/ (declared in plugin.json `rest` with input and
    /// output schemas, capability and rate limit). Returns the response data.
    /// A client error is returned as `Err("404: order not found")` (also 400, 403, 409, 422);
    /// any other error answers 500 and goes to the log.
    pub fn rest(&mut self, id: &str, f: impl Fn(&Host, Request) -> PResult<Json> + Send + Sync + 'static) {
        self.rest.insert(id.into(), Box::new(f));
    }
    /// The mail transport (role mail_transport): receives {from, to, subject, body, site}.
    pub fn mail_transport(&mut self, f: impl Fn(&Host, &Json) -> PResult<()> + Send + Sync + 'static) {
        self.mail = Some(Box::new(f));
    }
    pub fn admin_page(
        &mut self,
        page: AdminPage,
        f: impl Fn(&Host, AdminPageRequest) -> PResult<AdminPageResponse> + Send + Sync + 'static,
    ) {
        self.admin_fns.insert(page.id.clone(), Box::new(f));
        self.admin.push(page);
    }

    /// What the plugin registered, in the shape the core compares with plugin.json.
    pub fn manifest(&self) -> Json {
        let mut actions: Vec<&String> = self.actions.keys().collect();
        actions.sort();
        let mut filters: Vec<&String> = self.filters.keys().collect();
        filters.sort();
        let mut stages: Vec<Json> =
            self.price_stages.keys().map(|s| json!({"pipeline": "price", "stage": s})).collect();
        stages.extend(self.stages.keys().map(|(p, s)| json!({"pipeline": p, "stage": s})));
        let mut cron: Vec<&String> = self.cron.keys().collect();
        cron.sort();
        let mut tpl: Vec<&String> = self.tpl.keys().collect();
        tpl.sort();
        let mut sc: Vec<&String> = self.shortcodes.keys().collect();
        sc.sort();
        let mut rest: Vec<&String> = self.rest.keys().collect();
        rest.sort();
        json!({
            "hooks": { "actions": actions, "filters": filters },
            "stages": stages,
            "routes": self.routes.iter().map(|(id, m, p)| json!({"id": id, "method": m, "path": p})).collect::<Vec<_>>(),
            "cron": cron,
            "mcp_tools": self.mcp.iter().map(|n| json!({"name": n})).collect::<Vec<_>>(),
            "template_functions": tpl,
            "admin_pages": self.admin,
            "shortcodes": sc,
            "rest": rest,
            "mail_transport": self.mail.is_some(),
        })
    }
}

/// The trait every plugin implements.
pub trait Plugin: Send + Sync + 'static {
    /// Called once at load time. `host` is already usable (settings, logging).
    fn register(&mut self, r: &mut Registrar, host: &Host) -> PResult<()>;
}

/// Runtime state behind the C ABI.
pub struct Runtime {
    pub host: Host,
    pub reg: Registrar,
}

impl Runtime {
    pub fn new(host: Host) -> Runtime {
        Runtime { host, reg: Registrar::default() }
    }

    /// Dispatches one call from the core. Also used directly by unit tests.
    pub fn dispatch(&self, method: &str, p: &Json) -> PResult<Json> {
        let host = &self.host;
        let reg = &self.reg;
        let s = |k: &str| p.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
        match method {
            "manifest" => Ok(reg.manifest()),
            "action" => {
                let hook = s("hook");
                let payload = p.get("payload").cloned().unwrap_or(Json::Null);
                for f in reg.actions.get(&hook).into_iter().flatten() {
                    f(host, &payload)?;
                }
                Ok(Json::Null)
            }
            "filter" => {
                let hook = s("hook");
                let mut value = p.get("value").cloned().unwrap_or(Json::Null);
                let args = p.get("args").cloned().unwrap_or(Json::Null);
                for f in reg.filters.get(&hook).into_iter().flatten() {
                    value = f(host, value, &args)?;
                }
                Ok(value)
            }
            "stage" => {
                let (pipe, stage) = (s("pipeline"), s("stage"));
                let ctx = p.get("ctx").cloned().unwrap_or(Json::Null);
                if pipe == "price" {
                    let f = reg.price_stages.get(&stage).ok_or("stage not registered")?;
                    let c: PriceContext = serde_json::from_value(ctx).map_err(|e| e.to_string())?;
                    return serde_json::to_value(f(host, c)?).map_err(|e| e.to_string());
                }
                let f = reg.stages.get(&(pipe, stage)).ok_or("stage not registered")?;
                f(host, ctx)
            }
            "route" => {
                let id = s("route");
                let f = reg.route_fns.get(&id).ok_or("route not registered")?;
                let req: Request =
                    serde_json::from_value(p.get("request").cloned().unwrap_or_default()).map_err(|e| e.to_string())?;
                serde_json::to_value(f(host, req)?).map_err(|e| e.to_string())
            }
            "cron" => {
                let id = s("job");
                let f = reg.cron.get(&id).ok_or("cron job not registered")?;
                Ok(Json::String(f(host)?))
            }
            "mcp" => {
                let tool = s("tool");
                let f = reg.mcp_fns.get(&tool).ok_or("tool not registered")?;
                let caller: McpCaller =
                    serde_json::from_value(p.get("caller").cloned().unwrap_or_default()).unwrap_or_default();
                f(host, p.get("args").unwrap_or(&Json::Null), &caller)
            }
            "template_fn" => {
                let name = s("name");
                let f = reg.tpl.get(&name).ok_or("template function not registered")?;
                let args: Vec<Json> = p.get("args").and_then(|a| a.as_array().cloned()).unwrap_or_default();
                // The request context (lang, user_id, currency, query, path) comes as kwargs["_ctx"].
                let mut kwargs = p.get("kwargs").cloned().filter(|k| k.is_object()).unwrap_or_else(|| json!({}));
                kwargs["_ctx"] = p.get("ctx").cloned().unwrap_or(Json::Null);
                f(host, &args, &kwargs)
            }
            "shortcode" => {
                let name = s("name");
                let f = reg.shortcodes.get(&name).ok_or("shortcode not registered")?;
                let content = p.get("content").and_then(|c| c.as_str());
                Ok(Json::String(f(host, p.get("attrs").unwrap_or(&Json::Null), content, p.get("ctx").unwrap_or(&Json::Null))?))
            }
            "rest" => {
                let id = s("id");
                let f = reg.rest.get(&id).ok_or("REST endpoint not registered")?;
                let req: Request = serde_json::from_value(p.get("request").cloned().unwrap_or_default()).map_err(|e| e.to_string())?;
                f(host, req)
            }
            "mail" => {
                let f = reg.mail.as_ref().ok_or("no mail transport registered")?;
                f(host, p)?;
                Ok(Json::Null)
            }
            "admin_page" => {
                let req: AdminPageRequest =
                    serde_json::from_value(p.get("request").cloned().unwrap_or_default()).map_err(|e| e.to_string())?;
                let f = reg.admin_fns.get(&req.page).ok_or("admin page not registered")?;
                serde_json::to_value(f(host, req)?).map_err(|e| e.to_string())
            }
            other => Err(format!("unknown method '{other}'")),
        }
    }
}

/// Builds a runtime around a plugin value; used by [`export_plugin!`] and tests.
pub fn build_runtime<P: Plugin>(mut plugin: P, host: Host) -> PResult<Runtime> {
    let mut rt = Runtime::new(host);
    plugin.register(&mut rt.reg, &rt.host)?;
    Ok(rt)
}

#[doc(hidden)]
pub mod ffi {
    use super::*;

    pub unsafe extern "C" fn free_buf(b: BsBuf) {
        drop(unsafe { b.into_vec() });
    }

    pub unsafe extern "C" fn call(state: *mut c_void, m: *const u8, ml: usize, p: *const u8, pl: usize) -> BsBuf {
        let rt = unsafe { &*(state as *const Runtime) };
        let method = unsafe { std::str::from_utf8(std::slice::from_raw_parts(m, ml)).unwrap_or("") };
        let payload_bytes = unsafe { std::slice::from_raw_parts(p, pl) };
        let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let payload: Json = serde_json::from_slice(payload_bytes).unwrap_or(Json::Null);
            rt.dispatch(method, &payload)
        }));
        let bytes = match out {
            Ok(Ok(v)) => abi::ok_json(&v),
            Ok(Err(e)) => abi::err_json(&e),
            Err(_) => abi::err_json("plugin panicked"),
        };
        BsBuf::from_vec(bytes)
    }

    pub unsafe extern "C" fn drop_state(state: *mut c_void) {
        if !state.is_null() {
            drop(unsafe { Box::from_raw(state as *mut Runtime) });
        }
    }

    /// # Safety
    /// `api` must point to a valid HostApi provided by the core.
    pub unsafe fn host_from_raw(api: *const HostApi) -> Host {
        let a = unsafe { &*api };
        Host {
            inner: Arc::new(HostInner { api: HostApiCopy { ctx: a.ctx, call: a.call, free: a.free }, mock: None }),
        }
    }

    /// # Safety
    /// `api` must be null or point to a valid HostApi provided by the core.
    pub unsafe fn entry<P: Plugin + Default>(api: *const HostApi) -> *mut PluginApi {
        if api.is_null() || unsafe { (*api).abi_version } != abi::ABI_VERSION {
            return std::ptr::null_mut();
        }
        let host = unsafe { host_from_raw(api) };
        let h2 = host.clone();
        let rt = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || build_runtime(P::default(), h2))) {
            Ok(Ok(rt)) => rt,
            Ok(Err(e)) => {
                host.log("error", &format!("register failed: {e}"));
                return std::ptr::null_mut();
            }
            Err(_) => {
                host.log("error", "register panicked");
                return std::ptr::null_mut();
            }
        };
        let state = Box::into_raw(Box::new(rt)) as *mut c_void;
        Box::into_raw(Box::new(PluginApi {
            abi_version: abi::ABI_VERSION,
            state,
            call,
            free: free_buf,
            drop: drop_state,
        }))
    }

    pub fn build_info() -> &'static std::ffi::CStr {
        static INFO: std::sync::OnceLock<std::ffi::CString> = std::sync::OnceLock::new();
        INFO.get_or_init(|| {
            let s = json!({"abi": abi::ABI_VERSION, "rustc": RUSTC_VERSION, "sdk": SDK_VERSION}).to_string();
            std::ffi::CString::new(s).unwrap_or_default()
        })
    }
}

/// Exports a plugin type (must implement `Plugin + Default`) through the C ABI.
#[macro_export]
macro_rules! export_plugin {
    ($t:ty) => {
        #[no_mangle]
        pub unsafe extern "C" fn wprust_plugin_entry(
            host: *const $crate::types::abi::HostApi,
        ) -> *mut $crate::types::abi::PluginApi {
            unsafe { $crate::ffi::entry::<$t>(host) }
        }
        #[no_mangle]
        pub unsafe extern "C" fn wprust_build_info() -> *const ::std::ffi::c_char {
            $crate::ffi::build_info().as_ptr()
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Demo;
    impl Plugin for Demo {
        fn register(&mut self, r: &mut Registrar, _host: &Host) -> PResult<()> {
            r.filter("the_title", |_h, v, _a| Ok(Json::String(format!("[{}]", v.as_str().unwrap_or("")))));
            r.price_stage("rules", |_h, mut c| {
                c.price = c.price.scale("0.9".parse().unwrap()).map_err(|e| e.to_string())?;
                Ok(c)
            });
            Ok(())
        }
    }

    #[test]
    fn dispatch_roundtrip() {
        let rt = build_runtime(Demo, Host::mock(|_, _| Ok(Json::Null))).unwrap();
        let v = rt.dispatch("filter", &json!({"hook": "the_title", "value": "Hi"})).unwrap();
        assert_eq!(v, json!("[Hi]"));
        let ctx = json!({"price": {"amount": "100", "currency": "EUR"}, "target_currency": "EUR"});
        let out = rt.dispatch("stage", &json!({"pipeline": "price", "stage": "rules", "ctx": ctx})).unwrap();
        assert_eq!(out["price"]["amount"], json!("90"));
        let m = rt.dispatch("manifest", &Json::Null).unwrap();
        assert_eq!(m["hooks"]["filters"], json!(["the_title"]));
    }
}
