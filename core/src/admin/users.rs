//! Users: users.php, user-new.php, profile.php / user-edit.php (with the
//! language; the admin skin is a site setting, not chosen per user).

use super::screens::{require, Ctx, Out, Screen, R};
use crate::users::{self, UserInput, UserListArgs};
use crate::util::html_escape as e;
use anyhow::anyhow;
use serde_json::json;

pub async fn list(c: &Ctx<'_>) -> R {
    require(c, "list_users")?;
    let app = c.app;
    // "Change role to…" (top or bottom select), like users.php.
    let new_role = c.q("changeit").and(c.q("new_role")).or_else(|| c.q("changeit2").and(c.q("new_role2"))).filter(|r| !r.is_empty());
    if let Some(role) = new_role {
        require(c, "promote_users")?;
        if !c.check_nonce("bulk-users") {
            anyhow::bail!("forbidden: nonce");
        }
        if !app.roles.read().map(|r| r.names().iter().any(|(k, _)| k == &role)).unwrap_or(false) {
            anyhow::bail!("unknown role");
        }
        let ids: Vec<i64> = c.req.query.iter().filter(|(k, _)| k == "users[]").filter_map(|(_, v)| v.parse().ok()).collect();
        for id in ids {
            // An administrator cannot change their own role here (no lock-out), as in WordPress.
            if id == c.user.id {
                continue;
            }
            users::update(app, id, crate::users::UserInput { role: Some(role.clone()), ..Default::default() }).await?;
        }
        return Ok(Out::Redirect("users?update=promote".into()));
    }
    if let Some(action) = c.bulk_action().filter(|a| a == "delete") {
        let _ = action;
        require(c, "delete_users")?;
        if !c.check_nonce("bulk-users") {
            anyhow::bail!("forbidden: nonce");
        }
        let ids: Vec<i64> = c.req.query.iter().filter(|(k, _)| k == "users[]" || k == "user").filter_map(|(_, v)| v.parse().ok()).collect();
        let mut n = 0;
        for id in ids {
            if id == c.user.id {
                continue;
            }
            users::delete(app, id, Some(c.user.id)).await?;
            n += 1;
        }
        return Ok(Out::Redirect(format!("users?update=del&delete_count={n}")));
    }
    let role = c.q("role").filter(|r| !r.is_empty());
    let search = c.q("s").filter(|s| !s.is_empty());
    let paged: u32 = c.q("paged").and_then(|p| p.parse().ok()).unwrap_or(1).max(1);
    let (list, total) = users::list(app, &UserListArgs { role: role.clone(), search: search.clone(), page: Some(paged), per_page: Some(c.per_page("users_per_page", 20)), orderby: c.q("orderby"), desc: c.q("order").as_deref() == Some("desc") }).await?;
    let counts = users::role_counts(app).await?;
    let all: i64 = counts.iter().map(|(_, n)| n).sum();
    let names = app.roles.read().map(|r| r.names()).unwrap_or_default();
    let mut views = vec![json!({"key": "all", "label": c.t("All"), "count": all, "href": "users", "current": role.is_none()})];
    for (k, n) in &names {
        let cnt = counts.iter().find(|(r, _)| r == k).map(|(_, x)| *x).unwrap_or(0);
        if cnt > 0 {
            views.push(json!({"key": k, "label": c.tx(n, "User role"), "count": cnt, "href": format!("users?role={k}"), "current": role.as_deref() == Some(k)}));
        }
    }
    let mut rows = Vec::new();
    for u in &list {
        let posts = app.db().query("SELECT COUNT(*) AS c FROM bs_posts WHERE author_id = ? AND type IN ('post','page','news') AND status = 'publish'", &[u.id.into()]).await?.first().map(|r| r.i64("c")).unwrap_or(0);
        let fname = crate::meta::get(app, app.db(), &crate::meta::Obj::user(u.id), "first_name", None).await?;
        let lname = crate::meta::get(app, app.db(), &crate::meta::Obj::user(u.id), "last_name", None).await?;
        rows.push(json!({
            "id": u.id, "login": u.login, "email": u.email,
            "name": format!("{} {}", fname.as_str().unwrap_or(""), lname.as_str().unwrap_or("")).trim().to_string(),
            "role": names.iter().find(|(k, _)| k == &u.role).map(|(_, n)| c.tx(n, "User role")).unwrap_or_else(|| u.role.clone()),
            "role_id": u.role, "posts": posts, "self": u.id == c.user.id,
            "edit": if u.id == c.user.id { c.url("profile") } else { c.url(&format!("user-edit?user_id={}", u.id)) },
            "delete": c.url(&format!("users?action=delete&user={}&_wpnonce={}", u.id, c.nonce("bulk-users"))),
        }));
    }
    let mut s = Screen::new(
        &c.t("Users"),
        "users.html",
        json!({"rows": rows, "views": views, "total": total, "sort": {
                   "login": user_sort(c, "login"), "name": user_sort(c, "name"), "email": user_sort(c, "email") }, "search": search, "bulk_nonce": c.nonce("bulk-users"), "can_create": c.can("create_users"),
               "roles": if c.can("promote_users") { app.roles.read().map(|r| r.names()).unwrap_or_default().iter().map(|(k, n)| json!({"id": k, "name": c.tx(n, "User role")})).collect::<Vec<_>>() } else { vec![] },
               "items_label": c.app.i18n.tn("%s item", "%s items", total, "default", &c.locale).replace("%s", &total.to_string())}),
    )
    .current("users", "users")
    .class("users-php")
    .pagenow("users")
    .columns(vec![("name", c.t("Name")), ("email", c.t("Email")), ("role", c.t("Role")), ("posts", c.t("Posts"))])
    .per_page("users_per_page", 20);
    match c.q("update").as_deref() {
        Some("promote") => s.notices.push(("success".into(), e(&c.t("Changed roles.")))),
        Some("del") => s.notices.push(("success".into(), e(&format!("{} {}", c.q("delete_count").unwrap_or_default(), c.t("users deleted."))))),
        Some("add") => s.notices.push(("success".into(), e(&c.t("New user created.")))),
        _ => {}
    }
    Ok(Out::Page(s))
}

/// Sorting link of a users table column (orderby=login|name|email).
fn user_sort(c: &Ctx<'_>, key: &str) -> serde_json::Value {
    let cur = c.q("orderby").as_deref() == Some(key) || (key == "login" && c.q("orderby").is_none());
    let desc = c.q("order").as_deref() == Some("desc");
    let next = if cur && !desc { "desc" } else { "asc" };
    let role = c.q("role").map(|r| format!("&role={r}")).unwrap_or_default();
    json!({"href": format!("users?orderby={key}&order={next}{role}"), "class": if cur { format!("sorted {}", if desc { "desc" } else { "asc" }) } else { "sortable desc".to_string() }})
}

pub async fn new_user(c: &Ctx<'_>) -> R {
    require(c, "create_users")?;
    let app = c.app;
    let names = app.roles.read().map(|r| r.names()).unwrap_or_default();
    let mut error = None;
    if c.post() {
        let role = c.f("role");
        if role == "administrator" && !c.can("promote_users") {
            anyhow::bail!("forbidden: promote_users");
        }
        match users::create(
            app,
            UserInput {
                login: Some(c.f("user_login")),
                email: Some(c.f("email")),
                password: Some(c.f("pass1")).filter(|p| !p.is_empty()),
                first_name: Some(c.f("first_name")),
                last_name: Some(c.f("last_name")),
                url: Some(c.f("url")),
                role: Some(role),
                ..Default::default()
            },
        )
        .await
        {
            Ok(new_id) => {
                // "Send the new user an email about their account" (a set-password link, like WordPress).
                if c.form.contains_key("send_user_notification") {
                    if let Ok(Some(u)) = users::get(app, new_id).await {
                        if let Ok(key) = users::reset_key_create(app, &u).await {
                            let login_url = format!("{}{}/login", app.site_url(), app.cfg().admin_base());
                            let vars = json!({"site": app.settings.get_str(&app.reg, "general", "blogname"), "login": u.login, "link": format!("{login_url}?action=rp&key={key}&login={}", urlencoding::encode(&u.login)), "login_url": login_url});
                            if let Ok((subj, text)) = crate::mail::render(app, "new_user", &vars, &c.locale) {
                                if let Err(e) = crate::mail::send_async(app, &u.email, &subj, &text).await {
                                    app.log("warn", "admin", &format!("new user mail: {e:#}"));
                                }
                            }
                        }
                    }
                }
                return Ok(Out::Redirect("users?update=add".into()));
            }
            Err(err) => error = Some(err.to_string()),
        }
    }
    let default_role = app.settings.get_str(&app.reg, "general", "default_role");
    let mut s = Screen::new(
        &c.t("Add User"),
        "user-new.html",
        json!({"roles": names.iter().map(|(k, n)| json!({"id": k, "name": c.tx(n, "User role")})).collect::<Vec<_>>(), "default_role": default_role, "form": c.form, "suggested": users::generate_password()}),
    )
    .current("users", "user-new")
    .class("user-new-php")
    .pagenow("user-new");
    password_scripts(c, &mut s, 0);
    if let Some(err) = error {
        s.notices.push(("error".into(), format!("<strong>{}</strong> {}", e(&c.t("Error:")), e(&err))));
    }
    Ok(Out::Page(s))
}

/// WordPress' password UI: zxcvbn strength meter + user-profile.js (generate, show/hide, weak confirm).
fn password_scripts(c: &Ctx<'_>, s: &mut Screen, user_id: i64) {
    use super::screens::asset;
    s.pre_js.push_str(&format!(
        "var pwsL10n = {};\nvar _zxcvbnSettings = {};\nvar userProfileL10n = {};\n",
        json!({"unknown": c.t("Password strength unknown"), "short": c.t("Very weak"), "bad": c.t("Weak"), "good": c.tx("Medium", "password strength"), "strong": c.t("Strong"), "mismatch": c.t("Mismatch")}),
        json!({"src": asset("wp-includes/js/zxcvbn.min.js")}),
        json!({"user_id": user_id.to_string(), "nonce": c.nonce(&format!("reset-password-for-{user_id}"))}),
    ));
    s.scripts.extend([asset("wp-includes/js/zxcvbn-async.min.js"), asset("wp-admin/js/password-strength-meter.min.js"), asset("wp-admin/js/user-profile.min.js")]);
}

/// admin-ajax for the password UI and sessions: generate-password, destroy-sessions, send-password-reset.
pub async fn ajax(c: &Ctx<'_>, action: &str) -> R {
    let app = c.app;
    let fail = |m: String| Ok(Out::Json(json!({"success": false, "data": {"message": m}})));
    if action == "generate-password" {
        return Ok(Out::Json(json!({"success": true, "data": users::generate_password()})));
    }
    let id: i64 = c.f("user_id").parse().unwrap_or(0);
    let Some(u) = users::get(app, id).await? else { return fail(c.t("Could not log out user sessions. Please try again.")) };
    let session = c.req.session.clone().unwrap_or_default();
    let nonce = c.f("nonce");
    let nonce_ok = |a: &str| users::verify_nonce(app, &nonce, a, c.user.id, &session);
    match action {
        "destroy-sessions" => {
            // The profile form nonce (#_wpnonce) is sent, as in WordPress.
            if !(nonce_ok("bs-profile") || nonce_ok("bs-user-edit")) || (id != c.user.id && !c.can("edit_users")) {
                return fail(c.t("Could not log out user sessions. Please try again."));
            }
            let keep = if id == c.user.id { session.clone() } else { String::new() };
            users::sessions_destroy_others(app, id, &keep).await?;
            let msg = if id == c.user.id { c.t("You are now logged out everywhere else.") } else { c.t("%s has been logged out.").replace("%s", &u.display_name) };
            Ok(Out::Json(json!({"success": true, "data": {"message": msg}})))
        }
        "send-password-reset" => {
            if !nonce_ok(&format!("reset-password-for-{id}")) || !c.can("edit_users") {
                return Ok(Out::Json(json!({"success": false, "data": c.t("Cannot send password reset, permission denied.")})));
            }
            let key = users::reset_key_create(app, &u).await?;
            let login_url = format!("{}{}/login", app.site_url(), app.cfg().admin_base());
            let vars = json!({"site": app.settings.get_str(&app.reg, "general", "blogname"), "login": u.login, "link": format!("{login_url}?action=rp&key={key}&login={}", urlencoding::encode(&u.login)), "ip": c.req.ip.clone()});
            let (subj, text) = crate::mail::render(app, "password_reset", &vars, &c.locale)?;
            crate::mail::send_async(app, &u.email, &subj, &text).await?;
            Ok(Out::Json(json!({"success": true, "data": c.t("A password reset link was emailed to %s.").replace("%s", &u.display_name)})))
        }
        _ => fail(String::new()),
    }
}

pub async fn profile(c: &Ctx<'_>, own: bool) -> R {
    let app = c.app;
    let id: i64 = if own { c.user.id } else { c.q("user_id").or_else(|| c.form.get("user_id").cloned()).and_then(|v| v.parse().ok()).unwrap_or(c.user.id) };
    if id != c.user.id {
        require(c, "edit_users")?;
    }
    let u = users::get(app, id).await?.ok_or_else(|| anyhow!("Invalid user ID."))?;
    let mut error = None;
    // "Log Out Everywhere Else": every other session of this user ends (this one stays).
    if c.post() && c.form.contains_key("destroy_sessions") {
        let keep = if id == c.user.id { c.req.session.clone().unwrap_or_default() } else { String::new() };
        let n = users::sessions_destroy_others(app, id, &keep).await?;
        return Ok(Out::Redirect(format!("{}{}sessions={n}", if own { "profile" } else { "user-edit" }, if own { "?".to_string() } else { format!("?user_id={id}&") })));
    }
    if c.post() {
        let mut input = UserInput {
            email: Some(c.f("email")),
            display_name: Some(c.f("display_name")),
            first_name: Some(c.f("first_name")),
            last_name: Some(c.f("last_name")),
            nickname: Some(c.f("nickname")),
            url: Some(c.f("url")),
            description: Some(c.f("description")),
            locale: c.form.get("locale").cloned().map(|l| if l == "site-default" { String::new() } else { l }),
            ..Default::default()
        };
        let p1 = c.f("pass1");
        if !p1.is_empty() {
            if p1 != c.f("pass2") && c.form.contains_key("pass2") {
                error = Some(c.t("Please enter the same password in both password fields."));
            } else {
                input.password = Some(p1);
            }
        }
        if c.can("promote_users") && id != c.user.id {
            input.role = c.form.get("role").cloned();
        }
        if error.is_none() {
            match users::update(app, id, input).await {
                Ok(()) => return Ok(Out::Redirect(format!("{}{}updated=1", if own { "profile" } else { "user-edit" }, if own { "?".to_string() } else { format!("?user_id={id}&") }))),
                Err(err) => error = Some(err.to_string()),
            }
        }
    }
    let meta = |k: &'static str| async move { crate::meta::get(app, app.db(), &crate::meta::Obj::user(id), k, None).await.ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default() };
    let (first, last, nick, desc) = (meta("first_name").await, meta("last_name").await, meta("nickname").await, meta("description").await);
    let mut locales = vec![json!({"id": "site-default", "name": c.t("Site Default")}), json!({"id": "en_US", "name": "English (United States)"})];
    for l in crate::i18n::I18n::available_locales(&app.paths.languages()) {
        if l != "en_US" {
            locales.push(json!({"id": l, "name": l}));
        }
    }
    let names = app.roles.read().map(|r| r.names()).unwrap_or_default();
    let display_options: Vec<String> = {
        let mut v = vec![u.login.clone()];
        for x in [nick.clone(), first.clone(), last.clone(), format!("{first} {last}").trim().to_string(), format!("{last} {first}").trim().to_string()] {
            if !x.is_empty() && !v.contains(&x) {
                v.push(x);
            }
        }
        v
    };
    let mut s = Screen::new(
        &if own { c.t("Profile") } else { c.t("Edit User") },
        "profile.html",
        json!({
            "u": {"id": u.id, "login": u.login, "email": u.email, "url": u.url, "display_name": u.display_name, "role": u.role, "locale": if u.locale.is_empty() { "site-default".into() } else { u.locale.clone() }},
            "first_name": first, "last_name": last, "nickname": nick, "description": desc,
            "locales": locales, "own": own,
            "roles": names.iter().map(|(k, n)| json!({"id": k, "name": c.tx(n, "User role")})).collect::<Vec<_>>(),
            "can_promote": c.can("promote_users") && !own, "display_options": display_options,
            "action_url": if own { "profile".to_string() } else { format!("user-edit?user_id={id}") },
            "suggested": users::generate_password(),
        }),
    )
    .current(if c.can("list_users") { "users" } else { "profile" }, if own { "profile" } else { "users" })
    .class(if own { "profile-php" } else { "user-edit-php" })
    .pagenow(if own { "profile" } else { "user-edit" });
    password_scripts(c, &mut s, u.id);
    if c.q("updated").is_some() {
        s.notices.push(("success".into(), format!("<strong>{}</strong>", e(&if own { c.t("Profile updated.") } else { c.t("User updated.") }))));
    }
    if c.q("sessions").is_some() {
        s.notices.push(("success".into(), e(&if own { c.t("You are now logged out everywhere else.") } else { c.t("The user is now logged out everywhere.") })));
    }
    if let Some(err) = error {
        s.notices.push(("error".into(), format!("<strong>{}</strong> {}", e(&c.t("Error:")), e(&err))));
    }
    Ok(Out::Page(s))
}
