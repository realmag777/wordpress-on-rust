//! HTTP server: the `request` pipeline (auth -> route -> handler -> render),
//! the security gate in front of every plugin route, REST endpoint and MCP
//! call, static files, and the WordPress-like front-end routing.

use crate::app::{App, AppRef};
use crate::users::User;
use anyhow::{anyhow, Result};
use axum::body::{Body, Bytes};
use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::Router;
use serde_json::{json, Value as Json};
use std::collections::HashMap;
use std::net::SocketAddr;

pub type S = State<AppRef>;

/// Everything the core knows about an incoming request.
#[derive(Clone)]
pub struct Req {
    pub method: Method,
    pub path: String,
    pub query: Vec<(String, String)>,
    pub headers: HeaderMap,
    pub ip: String,
    pub user: Option<User>,
    pub session: Option<String>,
    /// Visitor session id (cookie `bs_visitor`, 64 hex chars), set by routes declared "visitor".
    pub visitor: Option<String>,
}

pub const VISITOR_COOKIE: &str = "bs_visitor";

/// The visitor cookie: lazily created by shop routes, never on catalog views (pages stay cacheable).
pub fn visitor_cookie(app: &App, id: &str) -> HeaderValue {
    let secure = if app.site_url().starts_with("https://") { "; Secure" } else { "" };
    HeaderValue::from_str(&format!("{VISITOR_COOKIE}={id}; Path=/; HttpOnly; SameSite=Lax; Max-Age=604800{secure}")).unwrap_or(HeaderValue::from_static(""))
}

/// Same-origin check of a mutating request: Origin, else Referer, must be this site.
pub fn same_origin(app: &App, headers: &HeaderMap) -> bool {
    let site = app.site_url();
    let origin = |u: &str| url::Url::parse(u).ok().map(|x| x.origin().ascii_serialization());
    let Some(mine) = origin(&site) else { return false };
    if let Some(o) = headers.get(http::header::ORIGIN).and_then(|v| v.to_str().ok()) {
        return origin(o).as_deref() == Some(mine.as_str());
    }
    headers.get(http::header::REFERER).and_then(|v| v.to_str().ok()).and_then(origin).as_deref() == Some(mine.as_str())
}

impl Req {
    pub fn q(&self, k: &str) -> Option<String> {
        self.query.iter().find(|(a, _)| a == k).map(|(_, b)| b.clone())
    }
    pub fn cookie(&self, name: &str) -> Option<String> {
        cookie(&self.headers, name)
    }
    pub fn mutating(&self) -> bool {
        !matches!(self.method, Method::GET | Method::HEAD | Method::OPTIONS)
    }
}

pub fn cookie(h: &HeaderMap, name: &str) -> Option<String> {
    for v in h.get_all(http::header::COOKIE) {
        for part in v.to_str().unwrap_or("").split(';') {
            if let Some((k, val)) = part.trim().split_once('=') {
                if k == name {
                    return Some(val.to_string());
                }
            }
        }
    }
    None
}

pub fn client_ip(headers: &HeaderMap, peer: &SocketAddr) -> String {
    // Behind nginx on the same host, trust X-Real-IP / X-Forwarded-For.
    if peer.ip().is_loopback() || matches!(peer.ip(), std::net::IpAddr::V4(v) if v.is_private()) {
        if let Some(v) = headers.get("x-real-ip").and_then(|v| v.to_str().ok()) {
            return v.trim().to_string();
        }
        if let Some(v) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
            if let Some(first) = v.split(',').next() {
                return first.trim().to_string();
            }
        }
    }
    peer.ip().to_string()
}

pub async fn build_req(app: &App, method: Method, uri: &Uri, headers: HeaderMap, peer: SocketAddr) -> Req {
    let query: Vec<(String, String)> = uri.query().map(|q| url::form_urlencoded::parse(q.as_bytes()).into_owned().collect()).unwrap_or_default();
    let session = cookie(&headers, crate::users::SESSION_COOKIE);
    let user = match &session {
        Some(t) => crate::users::session_user(app, t).await.ok().flatten(),
        None => None,
    };
    let visitor = cookie(&headers, VISITOR_COOKIE).filter(|v| v.len() == 64 && v.chars().all(|c| c.is_ascii_hexdigit()));
    Req { method, path: uri.path().to_string(), query, ip: client_ip(&headers, &peer), headers, user, session, visitor }
}

pub fn text(status: StatusCode, body: &str) -> Response {
    (status, [(http::header::CONTENT_TYPE, "text/plain; charset=utf-8")], body.to_string()).into_response()
}

pub fn html(status: StatusCode, body: String) -> Response {
    (status, [(http::header::CONTENT_TYPE, "text/html; charset=utf-8")], body).into_response()
}

pub fn json_resp(status: StatusCode, v: &Json) -> Response {
    (status, [(http::header::CONTENT_TYPE, "application/json")], v.to_string()).into_response()
}

pub fn redirect(to: &str) -> Response {
    (StatusCode::FOUND, [(http::header::LOCATION, to.to_string())], "").into_response()
}

/// The public listener. Routes exist only for the roles of this instance
/// (constitution 25.2): without a role there is nothing but a plain 404.
pub fn router(app: AppRef) -> Router {
    let cfg = app.cfg();
    let mcp_path = cfg.mcp.endpoint.clone();
    let mut r: Router<AppRef> = Router::new().route("/health", axum::routing::get(|| async { format!("ok {}", std::process::id()) }));
    if cfg.has_role("front") || cfg.has_role("admin") {
        r = r.route("/uploads/{*path}", axum::routing::get(uploads));
    }
    if cfg.has_role("front") {
        r = r
            .route("/robots.txt", axum::routing::get(robots))
            .route("/sitemap.xml", axum::routing::get(sitemap_index))
            .route("/theme-assets/{theme}/{*path}", axum::routing::get(theme_assets))
            .route("/plugin-assets/{plugin}/{*path}", axum::routing::get(plugin_assets))
            .route(&format!("{mcp_path}/{{channel}}"), axum::routing::post(mcp_public).get(mcp_get));
    }
    if cfg.has_role("mcp") {
        r = r.route(&mcp_path, axum::routing::post(mcp_keyed).get(mcp_get));
    }
    if cfg.has_role("admin") {
        r = r.route("/bs-assets/{*path}", axum::routing::get(crate::admin::assets)).merge(crate::auth::router(&cfg.admin_base())).merge(crate::admin::router(&cfg.admin_base()));
    }
    let r = if cfg.has_role("front") { r.fallback(front) } else { r.fallback(not_found) };
    // Body size is limited by `gate` (per path: uploads, MCP, everything else); the 2 MB default
    // of axum extractors would refuse media uploads before that.
    r.layer(axum::extract::DefaultBodyLimit::disable())
        .layer(axum::middleware::from_fn_with_state(app.clone(), gate))
        .layer(tower_http::compression::CompressionLayer::new())
        .with_state(app)
}

async fn not_found() -> Response {
    text(StatusCode::NOT_FOUND, "Not Found")
}

/// The management listener (role "api", constitution 25.4): localhost only,
/// a management key in every request, the same tools and shield as MCP.
pub fn management_router(app: AppRef) -> Router {
    Router::new()
        .route("/health", axum::routing::get(|| async { format!("ok {}", std::process::id()) }))
        .route("/manage", axum::routing::post(manage))
        .fallback(not_found)
        .layer(axum::extract::DefaultBodyLimit::disable())
        .layer(axum::middleware::from_fn_with_state(app.clone(), gate))
        .with_state(app)
}

async fn manage(State(app): S, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, body: Bytes) -> Response {
    let ip = peer.ip().to_string();
    let bearer = headers.get(http::header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")).unwrap_or("").to_string();
    // Only management keys open the management API, even through an SSH tunnel.
    let caller = match crate::mcp::authenticate_management(&app, &bearer).await {
        Ok(Some(c)) => c,
        _ => {
            crate::security::event(&app, "management_auth_failed", &ip, None, "missing or invalid management key");
            return json_resp(StatusCode::UNAUTHORIZED, &json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32001, "message": "a valid management key is required"}}));
        }
    };
    mcp_dispatch(&app, caller, &ip, body).await
}

async fn sitemap_index(State(app): S) -> Response {
    match crate::seo::sitemap_index(&app).await {
        Ok(x) => (StatusCode::OK, [(http::header::CONTENT_TYPE, "application/xml; charset=utf-8")], x).into_response(),
        Err(e) => text(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

async fn plugin_assets(State(app): S, axum::extract::Path((plugin, path)): axum::extract::Path<(String, String)>) -> Response {
    if !app.manifests.iter().any(|m| m.id == plugin) {
        return text(StatusCode::NOT_FOUND, "Not found");
    }
    match crate::media::safe_join(&app.paths.plugin_dir(&plugin).join("assets"), &path) {
        Ok(p) if p.is_file() => serve_file(&p),
        _ => text(StatusCode::NOT_FOUND, "Not found"),
    }
}

/// Outer security layer: request size, timeouts, security headers (law 9).
async fn gate(State(app): S, req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let path = req.uri().path().to_string();
    let inm = req.headers().get(http::header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()).map(String::from);
    let sec = app.cfg().security.clone();
    let admin = app.cfg().admin_base();
    let is_upload = path.starts_with(&format!("{admin}/async-upload")) || path.starts_with(&format!("{admin}/media-new")) || path.starts_with(&format!("{admin}/ajax"));
    let limit = if is_upload { app.cfg().media.max_upload_mb * 1024 * 1024 + 1024 * 1024 } else if path.starts_with(&app.cfg().mcp.endpoint) || path == "/manage" { 60 * 1024 * 1024 } else { sec.max_body_kb * 1024 };
    if let Some(len) = req.headers().get(http::header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok()) {
        if len > limit {
            return text(StatusCode::PAYLOAD_TOO_LARGE, "Request body is too large.");
        }
    }
    let (parts, body) = req.into_parts();
    let body = Body::new(http_body_util::Limited::new(body, limit as usize));
    let req = axum::extract::Request::from_parts(parts, body);
    let timeout = std::time::Duration::from_secs(if is_upload || path.starts_with(&format!("{admin}/")) { sec.request_timeout_secs * 4 } else { sec.request_timeout_secs });
    let mut resp = match tokio::time::timeout(timeout, next.run(req)).await {
        Ok(r) => r,
        Err(_) => text(StatusCode::GATEWAY_TIMEOUT, "The request took too long."),
    };
    crate::security::apply_headers(&app, &path, resp.headers_mut());
    if path.starts_with(&app.cfg().admin_base()) {
        resp.headers_mut().insert("x-robots-tag", HeaderValue::from_static("noindex, nofollow"));
    }
    with_etag(resp, &inm).await
}

/// Weak ETag for HTML pages and conditional 304 answers (constitution 24.7).
async fn with_etag(resp: Response, inm: &Option<String>) -> Response {
    let is_html = resp.headers().get(http::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).map(|v| v.starts_with("text/html")).unwrap_or(false);
    if resp.status() != StatusCode::OK || !is_html {
        return resp;
    }
    let (mut parts, body) = resp.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, 16 * 1024 * 1024).await else { return text(StatusCode::INTERNAL_SERVER_ERROR, "body error") };
    let tag = format!("W/\"{}\"", &crate::util::sha256_hex(&bytes)[..20]);
    if inm.as_deref() == Some(tag.as_str()) {
        let mut r = StatusCode::NOT_MODIFIED.into_response();
        r.headers_mut().insert(http::header::ETAG, HeaderValue::from_str(&tag).unwrap_or(HeaderValue::from_static("")));
        return r;
    }
    if let Ok(v) = HeaderValue::from_str(&tag) {
        parts.headers.insert(http::header::ETAG, v);
    }
    Response::from_parts(parts, Body::from(bytes))
}

async fn robots(State(app): S) -> Response {
    text(StatusCode::OK, &crate::seo::robots_txt(&app))
}

fn serve_file(path: &std::path::Path) -> Response {
    match std::fs::read(path) {
        Ok(bytes) => {
            let mime = mime_guess::from_path(path).first_or_octet_stream().to_string();
            let mut r = (StatusCode::OK, bytes).into_response();
            r.headers_mut().insert(http::header::CONTENT_TYPE, HeaderValue::from_str(&mime).unwrap_or(HeaderValue::from_static("application/octet-stream")));
            r.headers_mut().insert(http::header::CACHE_CONTROL, HeaderValue::from_static("public, max-age=2592000"));
            r
        }
        Err(_) => text(StatusCode::NOT_FOUND, "Not found"),
    }
}

async fn uploads(State(app): S, axum::extract::Path(path): axum::extract::Path<String>) -> Response {
    match crate::media::safe_join(&app.paths.uploads(), &path) {
        Ok(p) if p.is_file() => serve_file(&p),
        _ => text(StatusCode::NOT_FOUND, "Not found"),
    }
}

async fn theme_assets(State(app): S, axum::extract::Path((theme, path)): axum::extract::Path<(String, String)>) -> Response {
    let Some((_, dir, _)) = app.theme.chain.iter().find(|(id, _, _)| *id == theme) else { return text(StatusCode::NOT_FOUND, "Not found") };
    match crate::media::safe_join(&dir.join("assets"), &path) {
        Ok(p) if p.is_file() => serve_file(&p),
        _ => text(StatusCode::NOT_FOUND, "Not found"),
    }
}

// ---------------------------------------------------------------------------
// MCP endpoint
// ---------------------------------------------------------------------------

async fn mcp_get() -> Response {
    // No server-initiated stream: the server answers POSTs with JSON only.
    (StatusCode::METHOD_NOT_ALLOWED, [(http::header::ALLOW, "POST")], "").into_response()
}

async fn mcp_dispatch(app: &App, caller: crate::mcp::Caller, ip: &str, body: Bytes) -> Response {
    let rate_key = caller.key_id().map(|k| format!("key{k}")).unwrap_or_else(|| ip.to_string());
    if !crate::security::limiter().allow("mcp", &rate_key, app.cfg().security.mcp_per_minute) {
        crate::security::event(app, "rate_limited", ip, None, "mcp");
        return json_resp(StatusCode::TOO_MANY_REQUESTS, &json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32000, "message": "rate limit exceeded"}}));
    }
    let msg: Json = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(_) => return json_resp(StatusCode::BAD_REQUEST, &json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "parse error"}})),
    };
    if let Json::Array(batch) = &msg {
        let mut out = Vec::new();
        for m in batch {
            if let Some(r) = crate::mcp::handle(app, &caller, m, ip).await {
                out.push(r);
            }
        }
        return if out.is_empty() { StatusCode::ACCEPTED.into_response() } else { json_resp(StatusCode::OK, &Json::Array(out)) };
    }
    match crate::mcp::handle(app, &caller, &msg, ip).await {
        Some(r) => json_resp(StatusCode::OK, &r),
        None => StatusCode::ACCEPTED.into_response(),
    }
}

async fn mcp_keyed(State(app): S, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, body: Bytes) -> Response {
    let ip = client_ip(&headers, &peer);
    let bearer = headers.get(http::header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")).unwrap_or("").to_string();
    let caller = match crate::mcp::authenticate(&app, &bearer).await {
        Ok(Some(c)) => c,
        _ => {
            crate::security::event(&app, "mcp_auth_failed", &ip, None, "missing or invalid key");
            let mut r = json_resp(StatusCode::UNAUTHORIZED, &json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32001, "message": "a valid MCP key is required (Authorization: Bearer ...)"}}));
            r.headers_mut().insert(http::header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
            return r;
        }
    };
    mcp_dispatch(&app, caller, &ip, body).await
}

async fn mcp_public(State(app): S, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, axum::extract::Path(channel): axum::extract::Path<String>, body: Bytes) -> Response {
    let ip = client_ip(&headers, &peer);
    let open = app.cfg().mcp.public_channels.get(&channel).map(|c| c.open).unwrap_or(false);
    if !open {
        return json_resp(StatusCode::NOT_FOUND, &json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32002, "message": "no such open channel"}}));
    }
    mcp_dispatch(&app, crate::mcp::Caller::Public { channel }, &ip, body).await
}

// ---------------------------------------------------------------------------
// Front: plugin routes, REST, permalinks
// ---------------------------------------------------------------------------

async fn front(State(app): S, ConnectInfo(peer): ConnectInfo<SocketAddr>, method: Method, uri: Uri, headers: HeaderMap, body: Bytes) -> Response {
    let req = build_req(&app, method, &uri, headers, peer).await;
    match front_inner(&app, req, body).await {
        Ok(r) => r,
        Err(e) => {
            app.log("error", "http", &format!("{} {}: {e:#}", uri.path(), uri.query().unwrap_or("")));
            html(StatusCode::INTERNAL_SERVER_ERROR, error_page(&app, "Something went wrong", if app.dev { format!("{e:#}") } else { "There has been a critical error on this website.".into() }))
        }
    }
}

pub fn error_page(app: &App, title: &str, msg: String) -> String {
    format!(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>{t} &lsaquo; {site}</title><style>body{{background:#f0f0f1;font-family:-apple-system,BlinkMacSystemFont,\"Segoe UI\",Roboto,sans-serif;color:#3c434a}}#error-page{{background:#fff;max-width:700px;margin:2em auto;padding:1em 2em;box-shadow:0 1px 1px rgba(0,0,0,.04);border:1px solid #c3c4c7}}</style></head><body id=\"error-page\"><div class=\"wp-die-message\"><p>{m}</p></div></body></html>",
        t = crate::util::html_escape(title),
        site = crate::util::html_escape(&app.settings.get_str(&app.reg, "general", "blogname")),
        m = crate::util::html_escape(&msg)
    )
}

/// Reads the input of a plugin route / REST endpoint: query string for GET,
/// JSON or urlencoded body otherwise.
fn raw_input(req: &Req, body: &Bytes) -> Result<Json> {
    if !req.mutating() {
        return Ok(crate::security::form_to_json(&req.query));
    }
    let ct = req.headers.get(http::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("");
    if body.is_empty() {
        return Ok(json!({}));
    }
    if ct.starts_with("application/json") {
        return serde_json::from_slice(body).map_err(|_| anyhow!("invalid JSON body"));
    }
    if ct.starts_with("application/x-www-form-urlencoded") {
        let pairs: Vec<(String, String)> = url::form_urlencoded::parse(body).into_owned().collect();
        return Ok(crate::security::form_to_json(&pairs));
    }
    Err(anyhow!("unsupported content type"))
}

/// Capability, CSRF, rate limit and input checks shared by plugin routes and REST.
fn gatekeep(app: &App, req: &Req, capability: &str, rate: u32, bucket: &str) -> Option<Response> {
    gatekeep_csrf(app, req, capability, rate, bucket, false)
}

/// `origin_csrf`: routes of visitor sessions (carts) accept a same-origin form post instead of a
/// nonce, for guests (who have no session to bind a nonce to) and users alike.
fn gatekeep_csrf(app: &App, req: &Req, capability: &str, rate: u32, bucket: &str, origin_csrf: bool) -> Option<Response> {
    if !crate::security::limiter().allow(bucket, &req.ip, rate) {
        crate::security::event(app, "rate_limited", &req.ip, req.user.as_ref().map(|u| u.id), bucket);
        return Some(json_resp(StatusCode::TOO_MANY_REQUESTS, &json!({"error": "rate limit exceeded"})));
    }
    if origin_csrf && req.mutating() {
        if !same_origin(app, &req.headers) {
            crate::security::event(app, "csrf_refused", &req.ip, req.user.as_ref().map(|u| u.id), &format!("{} {} (cross-origin)", req.method, req.path));
            return Some(json_resp(StatusCode::FORBIDDEN, &json!({"error": "cross-origin request refused"})));
        }
    } else if req.mutating() && req.session.is_some() {
        // CSRF: a mutating request carrying the session cookie must carry a nonce.
        let nonce = req.headers.get("x-bs-nonce").and_then(|v| v.to_str().ok()).map(String::from).or_else(|| req.q("_wpnonce")).unwrap_or_default();
        let uid = req.user.as_ref().map(|u| u.id).unwrap_or(0);
        if !crate::users::verify_nonce(app, &nonce, "rest", uid, req.session.as_deref().unwrap_or("")) {
            crate::security::event(app, "csrf_refused", &req.ip, req.user.as_ref().map(|u| u.id), &format!("{} {}", req.method, req.path));
            return Some(json_resp(StatusCode::FORBIDDEN, &json!({"error": "invalid or missing CSRF token (X-BS-Nonce)"})));
        }
    }
    if capability != "public" {
        let ok = req.user.as_ref().map(|u| app.user_can(u, capability)).unwrap_or(false);
        if !ok {
            crate::security::event(app, "permission_denied", &req.ip, req.user.as_ref().map(|u| u.id), &format!("{} {} needs {capability}", req.method, req.path));
            return Some(json_resp(if req.user.is_some() { StatusCode::FORBIDDEN } else { StatusCode::UNAUTHORIZED }, &json!({"error": "permission denied"})));
        }
    }
    None
}

fn plugin_response(v: Json) -> Response {
    let status = StatusCode::from_u16(v["status"].as_u64().unwrap_or(200) as u16).unwrap_or(StatusCode::OK);
    let body = v["body"].as_str().unwrap_or("").to_string();
    let mut r = (status, body).into_response();
    // Plugins may set only harmless headers.
    for (k, val) in v["headers"].as_object().cloned().unwrap_or_default() {
        let k = k.to_ascii_lowercase();
        if ["content-type", "cache-control", "location", "content-disposition"].contains(&k.as_str()) {
            if let (Ok(name), Some(Ok(hv))) = (http::header::HeaderName::from_bytes(k.as_bytes()), val.as_str().map(HeaderValue::from_str)) {
                r.headers_mut().insert(name, hv);
            }
        }
    }
    if !r.headers().contains_key(http::header::CONTENT_TYPE) {
        r.headers_mut().insert(http::header::CONTENT_TYPE, HeaderValue::from_static("text/plain; charset=utf-8"));
    }
    r
}

async fn plugin_route(app: &App, req: &Req, body: &Bytes) -> Option<Response> {
    let (pid, rid, params) = app.plugins().match_route(req.method.as_str(), &req.path)?;
    let decl = app.plugins().get(&pid)?.manifest.routes.iter().find(|r| r.id == rid).cloned()?;
    let rate = decl.rate_limit.unwrap_or(app.cfg().security.routes_per_minute);
    if let Some(r) = gatekeep_csrf(app, req, &decl.capability, rate, &format!("route:{pid}:{rid}"), decl.visitor.is_some()) {
        return Some(r);
    }
    // Visitor session: "start" creates it (the cookie is set on the response), "read" passes it.
    let visitor = match (decl.visitor.as_deref(), &req.visitor) {
        (Some(_), Some(v)) => Some(v.clone()),
        (Some("start"), None) => Some(crate::util::random_hex(32)),
        _ => None,
    };
    let input = match raw_input(req, body).and_then(|raw| crate::security::validate_input(&decl.input, raw)) {
        Ok(v) => v,
        Err(e) => {
            crate::security::event(app, "validation_failed", &req.ip, req.user.as_ref().map(|u| u.id), &format!("{} {}: {e}", req.method, req.path));
            return Some(json_resp(StatusCode::BAD_REQUEST, &json!({"error": format!("{e}")})));
        }
    };
    let headers: HashMap<String, String> = decl
        .headers
        .iter()
        .filter_map(|h| req.headers.get(h.as_str()).and_then(|v| v.to_str().ok()).map(|v| (h.clone(), v.to_string())))
        .collect();
    let payload = json!({"route": rid, "request": {"method": req.method.as_str(), "path": req.path, "params": params, "input": input, "headers": headers, "user_id": req.user.as_ref().map(|u| u.id), "visitor": visitor}});
    Some(match crate::hooks::blocking(|| app.plugins().call_sync(&pid, "route", &payload)) {
        Ok(mut v) => {
            // Security law 12: a JSON body is cut down to the declared output schema.
            let ct = v["headers"]["content-type"].as_str().unwrap_or("").to_string();
            let body = v["body"].as_str().unwrap_or("").to_string();
            if ct.starts_with("application/json") {
                let parsed: Json = serde_json::from_str(&body).unwrap_or(Json::Null);
                match crate::security::validate_input(&decl.output, parsed) {
                    Ok(clean) => v["body"] = Json::String(clean.to_string()),
                    Err(e) => {
                        app.log("error", &pid, &format!("route {rid} returned JSON not matching its output schema: {e}"));
                        return Some(json_resp(StatusCode::INTERNAL_SERVER_ERROR, &json!({"error": "plugin error"})));
                    }
                }
            } else if body.len() > 65536 {
                app.log("error", &pid, &format!("route {rid} returned a body over 64 KB"));
                return Some(json_resp(StatusCode::INTERNAL_SERVER_ERROR, &json!({"error": "plugin error"})));
            }
            let mut r = plugin_response(v);
            if let (Some(id), Some("start")) = (&visitor, decl.visitor.as_deref()) {
                // Created now, or renewed: the cookie lives a week after the last cart write.
                r.headers_mut().append(http::header::SET_COOKIE, visitor_cookie(app, id));
            }
            if visitor.is_some() {
                r.headers_mut().insert(http::header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            }
            r
        }
        Err(e) => {
            app.log("error", &pid, &format!("route {rid}: {e:#}"));
            json_resp(StatusCode::INTERNAL_SERVER_ERROR, &json!({"error": "plugin error"}))
        }
    })
}

/// REST endpoints (constitution 23): none by default; each one declared with
/// input/output schemas, capability and rate limit.
async fn rest_route(app: &App, req: &Req, body: &Bytes) -> Response {
    let mut found = None;
    for m in &app.manifests {
        for r in &m.rest {
            if r.method != req.method.as_str() {
                continue;
            }
            let mut router = matchit::Router::new();
            if router.insert(r.path.clone(), ()).is_ok() {
                if let Ok(mt) = router.at(&req.path) {
                    let params: HashMap<String, String> = mt.params.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
                    found = Some((m.id.clone(), r.clone(), params));
                }
            }
        }
    }
    let Some((pid, decl, params)) = found else { return json_resp(StatusCode::NOT_FOUND, &json!({"code": "rest_no_route", "message": "No route was found matching the URL and request method."})) };
    if let Some(r) = gatekeep(app, req, &decl.capability, decl.rate_limit, &format!("rest:{pid}:{}", decl.id)) {
        return r;
    }
    let input = match raw_input(req, body).and_then(|raw| crate::security::validate_input(&decl.input, raw)) {
        Ok(v) => v,
        Err(e) => {
            crate::security::event(app, "validation_failed", &req.ip, req.user.as_ref().map(|u| u.id), &format!("REST {}: {e}", decl.path));
            return json_resp(StatusCode::BAD_REQUEST, &json!({"code": "rest_invalid_param", "message": format!("{e}")}));
        }
    };
    let payload = json!({"id": decl.id, "request": {"method": req.method.as_str(), "path": req.path, "params": params, "input": input, "user_id": req.user.as_ref().map(|u| u.id)}});
    match crate::hooks::blocking(|| app.plugins().call_sync(&pid, "rest", &payload)) {
        Ok(out) => {
            // The output contract is enforced too: nothing undeclared leaves the server.
            match crate::security::validate_input(&decl.output, out) {
                Ok(v) => json_resp(StatusCode::OK, &v),
                Err(e) => {
                    app.log("error", &pid, &format!("REST {} returned data not matching its output schema: {e}", decl.path));
                    json_resp(StatusCode::INTERNAL_SERVER_ERROR, &json!({"code": "rest_output_invalid", "message": "The endpoint produced an invalid response."}))
                }
            }
        }
        Err(e) => {
            // A handler may answer with a client error: "404: order not found" (SDK convention).
            let text = format!("{e:#}");
            for (code, status) in [("400", StatusCode::BAD_REQUEST), ("403", StatusCode::FORBIDDEN), ("404", StatusCode::NOT_FOUND), ("409", StatusCode::CONFLICT), ("422", StatusCode::UNPROCESSABLE_ENTITY)] {
                if let Some((_, msg)) = text.split_once(&format!("{code}: ")) {
                    return json_resp(status, &json!({"code": format!("rest_{code}"), "message": msg.chars().take(200).collect::<String>()}));
                }
            }
            app.log("error", &pid, &format!("REST {}: {text}", decl.path));
            json_resp(StatusCode::INTERNAL_SERVER_ERROR, &json!({"code": "rest_error", "message": "Internal error."}))
        }
    }
}

async fn front_inner(app: &App, req: Req, body: Bytes) -> Result<Response> {
    // Maintenance mode: 503 with Retry-After for everyone but editors (constitution 24.5).
    if let Some(retry) = crate::seo::maintenance(app) {
        if !req.user.as_ref().map(|u| app.user_can(u, "edit_posts")).unwrap_or(false) {
            let mut r = html(StatusCode::SERVICE_UNAVAILABLE, error_page(app, "Maintenance", "Briefly unavailable for scheduled maintenance. Check back in a minute.".into()));
            r.headers_mut().insert(http::header::RETRY_AFTER, HeaderValue::from_str(&retry.to_string()).unwrap_or(HeaderValue::from_static("600")));
            return Ok(r);
        }
    }
    if req.path == "/api" || req.path.starts_with("/api/") {
        return Ok(rest_route(app, &req, &body).await);
    }
    if let Some(r) = plugin_route(app, &req, &body).await {
        return Ok(r);
    }
    // The comment form (wp-comments-post.php).
    if req.path == "/comment-post" && req.method == Method::POST {
        let form: std::collections::HashMap<String, String> = url::form_urlencoded::parse(&body).into_owned().collect();
        return Ok(match crate::comments::submit(app, &req, &form).await {
            Ok(to) => {
                let mut r = (StatusCode::SEE_OTHER, [(http::header::LOCATION, to)]).into_response();
                for c in crate::comments::author_cookies(app, &form, req.user.is_some()) {
                    if let Ok(v) = http::HeaderValue::from_str(&c) {
                        r.headers_mut().append(http::header::SET_COOKIE, v);
                    }
                }
                r
            }
            Err(msg) => html(StatusCode::BAD_REQUEST, error_page(app, "Comment Submission Failure", format!("{msg} Use the Back button of your browser to return."))),
        });
    }
    if req.method != Method::GET && req.method != Method::HEAD {
        return Ok(text(StatusCode::METHOD_NOT_ALLOWED, "Method not allowed"));
    }
    // Sitemap parts.
    if let Some(name) = req.path.strip_prefix('/').filter(|n| n.starts_with("sitemap-") && n.ends_with(".xml")) {
        return Ok(match crate::seo::sitemap_part(app, name).await? {
            Some(x) => (StatusCode::OK, [(http::header::CONTENT_TYPE, "application/xml; charset=utf-8")], x).into_response(),
            None => text(StatusCode::NOT_FOUND, "Not found"),
        });
    }
    // One URL format: anything else is 301 to the canonical form.
    if let Some(norm) = crate::seo::normalize_path(app, &req.path) {
        let q = if req.query.is_empty() { String::new() } else { format!("?{}", url::form_urlencoded::Serializer::new(String::new()).extend_pairs(req.query.iter()).finish()) };
        return Ok((StatusCode::MOVED_PERMANENTLY, [(http::header::LOCATION, format!("{}{norm}{q}", app.site_url()))]).into_response());
    }
    // Redirect manager: 301/302 or 410 for content removed for good.
    if let Some((target, code)) = crate::seo::find_redirect(app, &req.path).await? {
        if code == 410 {
            // Gone only while nothing else lives at the address.
            if !crate::front::has_live_target(app, &req).await {
                return Ok(html(StatusCode::GONE, error_page(app, "Gone", "This content has been removed permanently.".into())));
            }
        } else {
            let to = if target.starts_with('/') { format!("{}{target}", app.site_url()) } else { target };
            let status = StatusCode::from_u16(code as u16).unwrap_or(StatusCode::MOVED_PERMANENTLY);
            return Ok((status, [(http::header::LOCATION, to)]).into_response());
        }
    }
    // request pipeline, stage "route": a plugin (page cache) may answer here.
    let route_doc = json!({"path": req.path, "query": crate::security::form_to_json(&req.query), "user_id": req.user.as_ref().map(|u| u.id), "visitor": req.visitor.is_some(), "method": req.method.as_str(), "currency": crate::currency::current(app, req.q("currency").as_deref(), req.cookie("bs_currency").as_deref()).as_str()});
    let routed = app.plugins().run_stage(app, "request", "route", route_doc).await?;
    if let Some(resp) = routed.get("response").filter(|r| r.is_object()) {
        let mut r = plugin_response(resp.clone());
        r.headers_mut().insert("x-wprust-cache", HeaderValue::from_static("hit"));
        return Ok(r);
    }
    let (status, page) = crate::front::render(app, &req).await?;
    let page = match page {
        crate::front::Page::Html(h) => h,
        crate::front::Page::Redirect(to) => return Ok((status, [(http::header::LOCATION, to)]).into_response()),
    };
    if status == StatusCode::NOT_FOUND {
        let referrer = req.headers.get(http::header::REFERER).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
        crate::seo::log_404(app, &req.path, &referrer).await;
    }
    // stage "render": plugins see the final HTML (page cache stores it).
    let doc = json!({"path": req.path, "method": req.method.as_str(), "query": crate::security::form_to_json(&req.query), "status": status.as_u16(), "html": page, "user_id": req.user.as_ref().map(|u| u.id), "visitor": req.visitor.is_some(), "currency": crate::currency::current(app, req.q("currency").as_deref(), req.cookie("bs_currency").as_deref()).as_str()});
    let out = app.plugins().run_stage(app, "request", "render", doc).await?;
    let page = out.get("html").and_then(|h| h.as_str()).map(String::from).unwrap_or_default();
    let mut r = html(status, page);
    // ?currency=XXX on any page remembers the choice (switcher links work without JavaScript).
    if let Some(q) = req.q("currency") {
        let cur = crate::currency::current(app, Some(&q), None);
        if cur.as_str().eq_ignore_ascii_case(&q) {
            let secure = if app.site_url().starts_with("https://") { "; Secure" } else { "" };
            if let Ok(v) = HeaderValue::from_str(&format!("bs_currency={}; Path=/; Max-Age=31536000; SameSite=Lax{secure}", cur.as_str())) {
                r.headers_mut().append(http::header::SET_COOKIE, v);
            }
        }
    }
    if req.user.is_some() || req.visitor.is_some() {
        r.headers_mut().insert(http::header::CACHE_CONTROL, HeaderValue::from_static("no-cache, private"));
    }
    Ok(r)
}

// ---------------------------------------------------------------------------
// Serving and graceful restart
// ---------------------------------------------------------------------------

/// Asks the supervisor (`wprust serve`) for a graceful restart.
pub fn request_restart(app: &App) {
    let p = app.paths.build_dir().join("restart.request");
    let _ = std::fs::create_dir_all(app.paths.build_dir());
    let _ = std::fs::write(p, crate::util::now());
}

pub fn bind(addr: &str) -> Result<std::net::TcpListener> {
    let sa: SocketAddr = addr.parse().map_err(|e| anyhow!("bad listen address {addr}: {e}"))?;
    let s = socket2::Socket::new(socket2::Domain::for_address(sa), socket2::Type::STREAM, None)?;
    s.set_reuse_address(true)?;
    // Two workers share the port during a graceful restart.
    #[cfg(unix)]
    s.set_reuse_port(true)?;
    s.bind(&sa.into())?;
    s.listen(1024)?;
    s.set_nonblocking(true)?;
    Ok(s.into())
}

/// Runs one worker: HTTP + scheduler, until SIGTERM/ctrl-c, then drains.
pub async fn run_worker(app: AppRef) -> Result<()> {
    let addr = app.cfg().server.listen.clone();
    let listener = tokio::net::TcpListener::from_std(bind(&addr)?)?;
    let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
    let cron = tokio::spawn(crate::cron::run_loop(app.clone(), stop_rx));
    app.log("info", "core", &format!("WP Rust {} listening on {addr} ({} mode, pid {})", crate::buildlock::CORE_VERSION, if app.dev { "dev" } else { "production" }, std::process::id()));
    // Role "api": the management listener on localhost only.
    let mgmt = match (app.cfg().has_role("api"), app.cfg().management.clone()) {
        (true, Some(m)) => {
            let l = tokio::net::TcpListener::from_std(bind(&m.bind)?)?;
            app.log("info", "core", &format!("management API listening on {} (localhost only)", m.bind));
            let svc = management_router(app.clone()).into_make_service_with_connect_info::<SocketAddr>();
            Some(tokio::spawn(async move { axum::serve(l, svc).with_graceful_shutdown(shutdown_signal()).await }))
        }
        _ => None,
    };
    let svc = router(app.clone()).into_make_service_with_connect_info::<SocketAddr>();
    axum::serve(listener, svc).with_graceful_shutdown(shutdown_signal()).await?;
    if let Some(m) = mgmt {
        let _ = m.await;
    }
    let _ = stop_tx.send(true);
    let _ = cron.await;
    app.log("info", "core", "worker stopped");
    Ok(())
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).expect("signal");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = term.recv() => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}
