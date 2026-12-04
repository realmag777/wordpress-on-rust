//! Log in, log out, lost password, password reset and registration screens,
//! carried over from wp-login.php with the WP Rust logo (constitution 7.3).

use crate::app::{App, AppRef};
use crate::server::{build_req, html, redirect, Req, S};
use crate::util::html_escape as e;
use axum::body::Bytes;
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::Router;
use serde_json::json;
use std::collections::HashMap;
use std::net::SocketAddr;

/// Log in lives inside the admin path (constitution 25.3): /<admin_path>/login.
pub fn router(base: &str) -> Router<AppRef> {
    Router::new()
        .route(&format!("{base}/login"), axum::routing::get(login).post(login))
        .route(&format!("{base}/logout"), axum::routing::get(logout))
        .route("/customer-login", axum::routing::post(customer_login))
        .route("/customer-logout", axum::routing::post(customer_logout))
}

/// Where a customer form goes back to: a same-site URL from the form, else the home page.
fn customer_back(app: &App, to: &str, flag: &str) -> Response {
    let site = app.site_url();
    let base = if to.starts_with(&format!("{site}/")) || to == site { to.to_string() } else { format!("{site}/") };
    let url = if flag.is_empty() { base } else { format!("{base}{}{flag}", if base.contains('?') { "&" } else { "?" }) };
    redirect(&url)
}

/// Front login of customers (shop "My account"): the checks of the admin login, for accounts without
/// editing rights only — the hidden admin address never shows on the site and staff passwords cannot
/// be tried here. Same-origin form post; failures look the same whatever the reason.
async fn customer_login(axum::extract::State(app): S, ConnectInfo(peer): ConnectInfo<SocketAddr>, method: Method, uri: Uri, headers: HeaderMap, body: Bytes) -> Response {
    let req = build_req(&app, method, &uri, headers, peer).await;
    let form: HashMap<String, String> = url::form_urlencoded::parse(&body).into_owned().collect();
    let back = form.get("redirect_to").cloned().unwrap_or_default();
    if !crate::server::same_origin(&app, &req.headers) {
        crate::security::event(&app, "csrf_refused", &req.ip, None, "POST /customer-login (cross-origin)");
        return (StatusCode::FORBIDDEN, "cross-origin request refused").into_response();
    }
    let log = form.get("username").or_else(|| form.get("log")).cloned().unwrap_or_default();
    let pwd = form.get("password").or_else(|| form.get("pwd")).cloned().unwrap_or_default();
    if log.trim().is_empty() || pwd.is_empty() {
        return customer_back(&app, &back, "login=empty");
    }
    if crate::security::login_allowed(&app, &req.ip, &log).await.is_err() {
        return customer_back(&app, &back, "login=locked");
    }
    match crate::users::authenticate(&app, &log, &pwd).await {
        Ok(u) if !app.user_can(&u, "edit_posts") => {
            let _ = crate::security::login_succeeded(&app, &req.ip, &log).await;
            if let Some(old) = &req.session {
                let _ = crate::users::session_destroy(&app, old).await;
            }
            let ua = req.headers.get(http::header::USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or("");
            match crate::users::session_create(&app, u.id, form.contains_key("rememberme"), &req.ip, ua).await {
                Ok((token, secs)) => {
                    let _ = crate::hooks::do_action(&app, "user_login", &json!({"id": u.id, "login": u.login})).await;
                    let mut r = customer_back(&app, &back, "");
                    r.headers_mut().insert(http::header::SET_COOKIE, session_cookie(&app, &token, secs));
                    r
                }
                Err(_) => customer_back(&app, &back, "login=failed"),
            }
        }
        _ => {
            let _ = crate::security::login_failed(&app, &req.ip, &log).await;
            customer_back(&app, &back, "login=failed")
        }
    }
}

/// Front logout (a same-origin POST, like the shop's "Log out" button).
async fn customer_logout(axum::extract::State(app): S, ConnectInfo(peer): ConnectInfo<SocketAddr>, method: Method, uri: Uri, headers: HeaderMap, body: Bytes) -> Response {
    let req = build_req(&app, method, &uri, headers, peer).await;
    let form: HashMap<String, String> = url::form_urlencoded::parse(&body).into_owned().collect();
    if !crate::server::same_origin(&app, &req.headers) {
        return (StatusCode::FORBIDDEN, "cross-origin request refused").into_response();
    }
    if let Some(token) = &req.session {
        let _ = crate::users::session_destroy(&app, token).await;
    }
    let mut r = customer_back(&app, form.get("redirect_to").map(String::as_str).unwrap_or(""), "loggedout=1");
    r.headers_mut().insert(http::header::SET_COOKIE, session_cookie(&app, "", 0));
    r
}

fn base(app: &App) -> String {
    app.cfg().admin_base()
}

fn to(app: &App, rest: &str) -> Response {
    redirect(&format!("{}{}", base(app), rest))
}

fn locale(app: &App, req: &Req) -> String {
    if let Some(u) = &req.user {
        if !u.locale.is_empty() {
            return u.locale.clone();
        }
    }
    let cfg = app.cfg();
    cfg.locale_for(&cfg.site.default_language)
}

pub fn session_cookie(app: &App, token: &str, max_age: i64) -> HeaderValue {
    let secure = if app.site_url().starts_with("https://") { "; Secure" } else { "" };
    HeaderValue::from_str(&format!("{}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age}{secure}", crate::users::SESSION_COOKIE)).unwrap_or(HeaderValue::from_static(""))
}

fn safe_redirect(app: &App, to: &str) -> String {
    // Only same-site redirects (no open redirect).
    let site = app.site_url();
    if to.starts_with('/') && !to.starts_with("//") {
        return format!("{site}{to}");
    }
    if to.starts_with(&format!("{site}/")) || to == site {
        return to.to_string();
    }
    format!("{site}{}/", app.cfg().admin_base())
}

struct Screen<'a> {
    action: &'a str,
    title: String,
    body: String,
    messages: Vec<String>,
    errors: Vec<String>,
    shake: bool,
}

fn page(app: &App, req: &Req, s: Screen) -> String {
    let loc = locale(app, req);
    let t = |x: &str| app.i18n.t(x, "default", &loc);
    let site = app.settings.get_str(&app.reg, "general", "blogname");
    let skin = app.cfg().admin_skin.clone();
    let a = |p: &str| format!("/bs-assets/{p}?ver={}", crate::buildlock::CORE_VERSION);
    let mut notices = String::new();
    if !s.errors.is_empty() {
        notices.push_str(&format!("<div id=\"login_error\" class=\"notice notice-error\"><p>{}</p></div>", s.errors.join("<br />\n")));
    }
    for m in &s.messages {
        notices.push_str(&format!("<div id=\"login-message\" class=\"notice notice-info message\"><p>{m}</p></div>"));
    }
    let nav = match s.action {
        "login" => {
            let mut v = vec![];
            if app.settings.get_bool(&app.reg, "general", "users_can_register") {
                v.push(format!("<a href=\"/login?action=register\">{}</a>", t("Register")));
            }
            v.push(format!("<a class=\"wp-login-lost-password\" href=\"/login?action=lostpassword\">{}</a>", t("Lost your password?")));
            v.join(" | ")
        }
        _ => {
            let mut v = vec![format!("<a class=\"wp-login-log-in\" href=\"/login\">{}</a>", t("Log in"))];
            if s.action != "register" && app.settings.get_bool(&app.reg, "general", "users_can_register") {
                v.push(format!("<a class=\"wp-login-register\" href=\"/login?action=register\">{}</a>", t("Register")));
            }
            v.join(" | ")
        }
    };
    let locale_class = loc.to_lowercase().replace('_', "-");
    let lang_attr = loc.replace('_', "-");
    format!(
        r#"<!DOCTYPE html>
<html lang="{lang_attr}">
<head>
<meta http-equiv="Content-Type" content="text/html; charset=UTF-8" />
<title>{title} &lsaquo; {site} &#8212; WP Rust</title>
<meta name='robots' content='max-image-preview:large, noindex, noarchive' />
<link rel='stylesheet' href='{dashicons}' media='all' />
<link rel='stylesheet' href='{buttons}' media='all' />
<link rel='stylesheet' href='{forms}' media='all' />
<link rel='stylesheet' href='{l10n}' media='all' />
<link rel='stylesheet' href='{base}' media='all' />
<link rel='stylesheet' href='{tooltip}' media='all' />
<link rel='stylesheet' href='{login}' media='all' />
<link rel='stylesheet' href='{bslogin}' media='all' />
<meta name='referrer' content='strict-origin-when-cross-origin' />
<meta name="viewport" content="width=device-width, initial-scale=1.0" />
</head>
<body class="login no-js login-action-{action} wp-core-ui admin-color-{skin} locale-{locale_class}">
<script>document.body.className = document.body.className.replace('no-js','js');</script>
<h1 class="screen-reader-text">{title}</h1>
<div id="login">
<h1 role="presentation" class="wp-login-logo"><a href="https://github.com/realmag777/wordpress-on-rust">Powered by WP Rust</a></h1>
{notices}
{body}
<p id="nav">{nav}</p>
<script>
function wp_attempt_focus() {{setTimeout( function() {{try {{d = document.getElementById( "user_login" );d.focus(); d.select();}} catch( er ) {{}}}}, 200);}}
wp_attempt_focus();
</script>
<p id="backtoblog"><a href="/">&larr; {goto}</a></p>
</div>
{shake}
<script src="{jquery}"></script>
<script src="{hooks}"></script>
<script src="{i18n}"></script>
<script>var pwsL10n = {{"unknown":"Password strength unknown","short":"Very weak","bad":"Weak","good":"Medium","strong":"Strong","mismatch":"Mismatch"}};</script>
<script>var _zxcvbnSettings = {{"src":"{zxcvbnfull}"}};</script>
<script src="{zxcvbn}"></script>
<script src="{pwmeter}"></script>
<script src="{underscore}"></script>
<script>var _wpUtilSettings = {{"ajax":{{"url":"{ajaxurl}"}}}};</script>
<script src="{wputil}"></script>
<script src="{domready}"></script>
<script src="{a11y}"></script>
<script>var userProfileL10n = {{"user_id":"0","nonce":""}};</script>
<script src="{clipboard}"></script>
<script src="{userprofile}"></script>
<script src="{tooltipjs}"></script>
</body>
</html>"#,
        title = e(&s.title),
        site = e(&site),
        dashicons = a("wp-includes/css/dashicons.min.css"),
        buttons = a("wp-includes/css/buttons.min.css"),
        forms = a("wp-admin/css/forms.min.css"),
        l10n = a("wp-admin/css/l10n.min.css"),
        base = a("wp-includes/css/dist/base-styles/admin-schemes.min.css"),
        tooltip = a("wp-admin/css/wp-tooltip.min.css"),
        login = a("wp-admin/css/login.min.css"),
        bslogin = a("wprust/login.css"),
        action = e(s.action),
        body = s.body,
        goto = e(&format!("{} {}", t("Go to"), site)).replace("Go to ", &format!("{} ", t("Go to"))),
        shake = if s.shake { "<script>document.querySelector('#login form') && document.querySelector('#login form').classList.add('shake');</script>" } else { "" },
        jquery = a("wp-includes/js/jquery/jquery.min.js"),
        hooks = a("wp-includes/js/dist/hooks.min.js"),
        i18n = a("wp-includes/js/dist/i18n.min.js"),
        zxcvbn = a("wp-includes/js/zxcvbn-async.min.js"),
        pwmeter = a("wp-admin/js/password-strength-meter.min.js"),
        underscore = a("wp-includes/js/underscore.min.js"),
        wputil = a("wp-includes/js/wp-util.min.js"),
        domready = a("wp-includes/js/dist/dom-ready.min.js"),
        a11y = a("wp-includes/js/dist/a11y.min.js"),
        userprofile = a("wp-admin/js/user-profile.min.js"),
        clipboard = a("wp-includes/js/clipboard.min.js"),
        zxcvbnfull = a("wp-includes/js/zxcvbn.min.js"),
        ajaxurl = format!("{}/ajax", app.cfg().admin_base()),
        tooltipjs = a("wp-includes/js/wp-tooltip.min.js"),
    )
    .replace("\"/login", &format!("\"{}/login", app.cfg().admin_base()))
    .replace("\"/admin/ajax\"", &format!("\"{}/ajax\"", app.cfg().admin_base()))
}

fn login_form(app: &App, loc: &str, log: &str, redirect_to: &str) -> String {
    let t = |x: &str| app.i18n.t(x, "default", loc);
    format!(
        r#"<form name="loginform" id="loginform" action="{base}/login" method="post">
<p>
<label for="user_login">{u}</label>
<input type="text" name="log" id="user_login" class="input ltr" value="{log}" size="20" autocapitalize="off" autocomplete="username" required="required" />
</p>
<div class="user-pass-wrap">
<label for="user_pass">{p}</label>
<div class="wp-pwd">
<input type="password" name="pwd" id="user_pass" class="input password-input ltr" value="" size="20" autocomplete="current-password" spellcheck="false" required="required" />
<button type="button" class="button button-secondary wp-hide-pw hide-if-no-js" data-toggle="0" aria-label="{show}">
<span class="dashicons dashicons-visibility" aria-hidden="true"></span>
</button>
</div>
</div>
<p class="forgetmenot"><input name="rememberme" type="checkbox" id="rememberme" value="forever" /> <label for="rememberme">{rem}</label></p>
<p class="submit">
<input type="submit" name="wp-submit" id="wp-submit" class="button button-primary button-large" value="{li}" />
<input type="hidden" name="redirect_to" value="{rt}" />
<input type="hidden" name="testcookie" value="1" />
</p>
</form>"#,
        u = e(&t("Username or Email Address")),
        p = e(&t("Password")),
        show = e(&t("Show password")),
        rem = e(&t("Remember Me")),
        li = e(&t("Log In")),
        log = e(log),
        rt = e(redirect_to),
        base = app.cfg().admin_base(),
    )
}

async fn login(axum::extract::State(app): S, ConnectInfo(peer): ConnectInfo<SocketAddr>, method: Method, uri: Uri, headers: HeaderMap, body: Bytes) -> Response {
    let req = build_req(&app, method.clone(), &uri, headers, peer).await;
    let form: HashMap<String, String> = url::form_urlencoded::parse(&body).into_owned().collect();
    let action = req.q("action").unwrap_or_else(|| "login".into());
    let loc = locale(&app, &req);
    let t = |x: &str| app.i18n.t(x, "default", &loc);
    match action.as_str() {
        "lostpassword" | "retrievepassword" => {
            let mut errors = vec![];
            if method == Method::POST {
                let who = form.get("user_login").cloned().unwrap_or_default();
                if who.trim().is_empty() {
                    errors.push(format!("<strong>{}</strong> {}", t("Error:"), t("Please enter a username or email address.")));
                } else {
                    if let Ok(Some(u)) = crate::users::by_login_or_email(&app, &who).await {
                        if let Ok(key) = crate::users::reset_key_create(&app, &u).await {
                            let link = format!("{}{}/login?action=rp&key={key}&login={}", app.site_url(), base(&app), urlencoding::encode(&u.login));
                            let vars = json!({"site": app.settings.get_str(&app.reg, "general", "blogname"), "login": u.login, "link": link, "ip": req.ip});
                            if let Ok((subj, text)) = crate::mail::render(&app, "password_reset", &vars, &loc) {
                                let _ = crate::mail::send_async(&app, &u.email, &subj, &text).await;
                            }
                        }
                    }
                    // Same answer whether the account exists or not (no user enumeration).
                    return to(&app, "/login?checkemail=confirm");
                }
            }
            let body = format!(
                r#"<form name="lostpasswordform" id="lostpasswordform" action="/login?action=lostpassword" method="post">
<p><label for="user_login">{l}</label>
<input type="text" name="user_login" id="user_login" class="input" value="" size="20" autocapitalize="off" autocomplete="username" required="required" /></p>
<input type="hidden" name="redirect_to" value="" />
<p class="submit"><input type="submit" name="wp-submit" id="wp-submit" class="button button-primary button-large" value="{b}" /></p>
</form>"#,
                l = e(&t("Username or Email Address")),
                b = e(&t("Get New Password"))
            );
            html(
                StatusCode::OK,
                page(&app, &req, Screen { action: "lostpassword", title: t("Lost Password"), body, messages: vec![t("Please enter your username or email address. You will receive an email message with instructions on how to reset your password.")], shake: !errors.is_empty(), errors }),
            )
        }
        "rp" | "resetpass" => {
            let key = req.q("key").or_else(|| form.get("rp_key").cloned()).unwrap_or_default();
            let login_name = req.q("login").or_else(|| form.get("rp_login").cloned()).unwrap_or_default();
            let user = match crate::users::reset_key_check(&app, &login_name, &key).await {
                Ok(u) => u,
                Err(_) => return to(&app, "/login?action=lostpassword&error=invalidkey"),
            };
            let mut errors = vec![];
            if method == Method::POST {
                let p1 = form.get("pass1").cloned().unwrap_or_default();
                if p1.len() < 8 {
                    errors.push(format!("<strong>{}</strong> {}", t("Error:"), "Please use a password of at least 8 characters."));
                } else {
                    let _ = crate::users::update(&app, user.id, crate::users::UserInput { password: Some(p1), ..Default::default() }).await;
                    let _ = crate::users::reset_key_consume(&app, &user).await;
                    let body = String::new();
                    return html(
                        StatusCode::OK,
                        page(&app, &req, Screen { action: "resetpass", title: t("Password Reset"), body, messages: vec![format!("{} <a href=\"/login\">{}</a>", t("Your password has been reset."), t("Log in"))], errors: vec![], shake: false }),
                    );
                }
            }
            let suggested = crate::users::generate_password();
            let body = format!(
                r#"<form name="resetpassform" id="resetpassform" action="/login?action=resetpass" method="post" autocomplete="off">
<input type="hidden" id="user_login" value="{login}" autocomplete="off" />
<div class="user-pass1-wrap">
<p><label for="pass1">{np}</label></p>
<div class="wp-pwd">
<input type="password" name="pass1" id="pass1" class="input password-input" size="24" value="{sugg}" autocomplete="new-password" spellcheck="false" data-reveal="1" data-pw="{sugg}" aria-describedby="pass-strength-result" />
<button type="button" class="button button-secondary wp-hide-pw hide-if-no-js" data-toggle="0" aria-label="Hide password"><span class="dashicons dashicons-hidden" aria-hidden="true"></span></button>
<div id="pass-strength-result" class="hide-if-no-js" aria-live="polite">Strength indicator</div>
</div>
</div>
<p class="description indicator-hint">{hint}</p>
<input type="hidden" name="rp_key" value="{key}" />
<input type="hidden" name="rp_login" value="{login}" />
<p class="submit reset-pass-submit">
<button type="button" class="button wp-generate-pw hide-if-no-js skip-aria-expanded">{gen}</button>
<input type="submit" name="wp-submit" id="wp-submit" class="button button-primary button-large" value="{save}" />
</p>
</form>"#,
                login = e(&user.login),
                np = e(&t("New password")),
                sugg = e(&suggested),
                key = e(&key),
                hint = e(&t("Hint: The password should be at least twelve characters long. To make it stronger, use upper and lower case letters, numbers, and symbols like ! \" ? $ % ^ & ).")),
                gen = e(&t("Generate Password")),
                save = e(&t("Save Password")),
            );
            html(StatusCode::OK, page(&app, &req, Screen { action: "resetpass", title: t("Reset Password"), body, messages: vec![t("Enter your new password below or generate one.")], shake: !errors.is_empty(), errors }))
        }
        "register" => {
            if !app.settings.get_bool(&app.reg, "general", "users_can_register") {
                return to(&app, "/login?registration=disabled");
            }
            let mut errors = vec![];
            let (ul, ue) = (form.get("user_login").cloned().unwrap_or_default(), form.get("user_email").cloned().unwrap_or_default());
            if method == Method::POST {
                if !crate::security::limiter().allow("register", &req.ip, 10) {
                    errors.push("Too many registrations from your address. Please try again later.".to_string());
                } else {
                    match crate::users::create(&app, crate::users::UserInput { login: Some(ul.clone()), email: Some(ue.clone()), ..Default::default() }).await {
                        Ok(id) => {
                            if let Ok(Some(u)) = crate::users::get(&app, id).await {
                                if let Ok(key) = crate::users::reset_key_create(&app, &u).await {
                                    let link = format!("{}{}/login?action=rp&key={key}&login={}", app.site_url(), base(&app), urlencoding::encode(&u.login));
                                    let vars = json!({"site": app.settings.get_str(&app.reg, "general", "blogname"), "login": u.login, "link": link, "login_url": format!("{}{}/login", app.site_url(), base(&app))});
                                    if let Ok((subj, text)) = crate::mail::render(&app, "new_user", &vars, &loc) {
                                        let _ = crate::mail::send_async(&app, &u.email, &subj, &text).await;
                                    }
                                }
                            }
                            return to(&app, "/login?checkemail=registered");
                        }
                        Err(err) => errors.push(format!("<strong>{}</strong> {}", t("Error:"), e(&err.to_string()))),
                    }
                }
            }
            let body = format!(
                r#"<form name="registerform" id="registerform" action="/login?action=register" method="post" novalidate="novalidate">
<p><label for="user_login">{u}</label>
<input type="text" name="user_login" id="user_login" class="input" value="{ul}" size="20" autocapitalize="off" autocomplete="username" required="required" /></p>
<p><label for="user_email">{em}</label>
<input type="email" name="user_email" id="user_email" class="input" value="{ue}" size="25" autocomplete="email" required="required" /></p>
<p id="reg_passmail">{pm}</p>
<br class="clear" />
<input type="hidden" name="redirect_to" value="" />
<p class="submit"><input type="submit" name="wp-submit" id="wp-submit" class="button button-primary button-large" value="{r}" /></p>
</form>"#,
                u = e(&t("Username")),
                em = e(&t("Email")),
                ul = e(&ul),
                ue = e(&ue),
                pm = e(&t("Registration confirmation will be emailed to you.")),
                r = e(&t("Register"))
            );
            html(StatusCode::OK, page(&app, &req, Screen { action: "register", title: t("Registration Form"), body, messages: vec![t("Register For This Site")], shake: !errors.is_empty(), errors }))
        }
        _ => {
            let redirect_to = form.get("redirect_to").cloned().or_else(|| req.q("redirect_to")).unwrap_or_else(|| format!("{}/", base(&app)));
            let mut errors = vec![];
            let mut messages = vec![];
            if method == Method::POST {
                let log = form.get("log").cloned().unwrap_or_default();
                let pwd = form.get("pwd").cloned().unwrap_or_default();
                if log.trim().is_empty() || pwd.is_empty() {
                    if log.trim().is_empty() {
                        errors.push(format!("<strong>{}</strong> {}", t("Error:"), t("The username field is empty.")));
                    }
                    if pwd.is_empty() {
                        errors.push(format!("<strong>{}</strong> {}", t("Error:"), t("The password field is empty.")));
                    }
                } else if let Err(err) = crate::security::login_allowed(&app, &req.ip, &log).await {
                    errors.push(err.to_string());
                } else {
                    match crate::users::authenticate(&app, &log, &pwd).await {
                        Ok(u) => {
                            let _ = crate::security::login_succeeded(&app, &req.ip, &log).await;
                            // Session rotation: the old session (if any) dies, a new token is issued.
                            if let Some(old) = &req.session {
                                let _ = crate::users::session_destroy(&app, old).await;
                            }
                            let remember = form.get("rememberme").is_some();
                            let ua = req.headers.get(http::header::USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or("");
                            match crate::users::session_create(&app, u.id, remember, &req.ip, ua).await {
                                Ok((token, secs)) => {
                                    let _ = crate::hooks::do_action(&app, "user_login", &json!({"id": u.id, "login": u.login})).await;
                                    let to = crate::hooks::apply_filters(&app, "login_redirect", json!(safe_redirect(&app, &redirect_to)), &json!({"user_id": u.id})).await.ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_else(|| format!("{}{}/", app.site_url(), base(&app)));
                                    let to = if app.user_can(&u, "edit_posts") { to } else { format!("{}{}/profile", app.site_url(), base(&app)) };
                                    let mut r = redirect(&safe_redirect(&app, &to));
                                    r.headers_mut().insert(http::header::SET_COOKIE, session_cookie(&app, &token, if remember { secs } else { secs }));
                                    return r;
                                }
                                Err(err) => errors.push(e(&err.to_string())),
                            }
                        }
                        Err(err) => {
                            let _ = crate::security::login_failed(&app, &req.ip, &log).await;
                            errors.push(format!("{} <a href=\"/login?action=lostpassword\">{}</a>", err, t("Lost your password?")));
                        }
                    }
                }
                let body = login_form(&app, &loc, &log, &redirect_to);
                return html(StatusCode::OK, page(&app, &req, Screen { action: "login", title: t("Log In"), body, messages, shake: true, errors }));
            }
            if req.q("loggedout").is_some() {
                messages.push(t("You are now logged out."));
            }
            match req.q("checkemail").as_deref() {
                Some("confirm") => messages.push(t("Check your email for the confirmation link, then visit the <a href=\"/login\">login page</a>.").replace("<a href=\"/login\">", "<a href=\"/login\">")),
                Some("registered") => messages.push(t("Registration complete. Please check your email, then visit the <a href=\"/login\">login page</a>.")),
                _ => {}
            }
            if req.q("registration").as_deref() == Some("disabled") {
                errors.push(t("User registration is currently not allowed."));
            }
            if req.user.is_some() && req.q("reauth").is_none() && messages.is_empty() {
                return redirect(&safe_redirect(&app, &redirect_to));
            }
            let body = login_form(&app, &loc, "", &redirect_to);
            html(StatusCode::OK, page(&app, &req, Screen { action: "login", title: t("Log In"), body, messages, shake: false, errors }))
        }
    }
}

async fn logout(axum::extract::State(app): S, ConnectInfo(peer): ConnectInfo<SocketAddr>, method: Method, uri: Uri, headers: HeaderMap) -> Response {
    let req = build_req(&app, method, &uri, headers, peer).await;
    let (Some(token), Some(u)) = (req.session.clone(), req.user.clone()) else { return to(&app, "/login?loggedout=true") };
    // Logging out is a state change: it needs the nonce, like wp_logout_url().
    let nonce = req.q("_wpnonce").unwrap_or_default();
    if !crate::users::verify_nonce(&app, &nonce, "log-out", u.id, &token) {
        let t = |x: &str| app.i18n.t(x, "default", &locale(&app, &req));
        return html(
            StatusCode::FORBIDDEN,
            crate::server::error_page(&app, "Something went wrong", format!("{} {}", t("You are attempting to log out of"), app.settings.get_str(&app.reg, "general", "blogname"))),
        );
    }
    let _ = crate::users::session_destroy(&app, &token).await;
    let mut r = to(&app, "/login?loggedout=true");
    r.headers_mut().insert(http::header::SET_COOKIE, session_cookie(&app, "", 0));
    r.into_response()
}
