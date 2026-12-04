//! Dashboard, themes, plugins, tools, scheduler, redirects, security log,
//! menus, widgets, remote site, plugin admin pages, admin skin CSS.

use super::screens::{require, Ctx, Out, Screen, R};
use crate::util::html_escape as e;
use anyhow::anyhow;
use axum::http::{HeaderValue, StatusCode};
use axum::response::IntoResponse;
use wprust_data::SqlValue;
use wprust_types::query::{OneOrMany, QuerySpec};
use serde_json::{json, Value as Json};

pub async fn dashboard(c: &Ctx<'_>) -> R {
    let app = c.app;
    // Quick Draft.
    if c.post() && c.f("action") == "post-quickdraft-save" {
        require(c, "edit_posts")?;
        let id = crate::content::save(
            app,
            crate::content::PostInput { ptype: Some("post".into()), status: Some("draft".into()), title: Some(c.f("post_title")), content: Some(c.f("content")), ..Default::default() },
            Some(&c.user),
        )
        .await?;
        return Ok(Out::Redirect(format!("post?post={id}&action=edit")));
    }
    let mut glance = Vec::new();
    for t in app.reg.types.values().filter(|t| t.show_in_menu) {
        let n = crate::query::status_counts(app, &t.id).await?.iter().find(|(s, _)| s == "publish").map(|(_, n)| *n).unwrap_or(0);
        glance.push(json!({"type": t.id, "count": n, "label": format!("{n} {}", if n == 1 { c.t(&t.singular) } else { c.t(&t.label) }), "href": if t.id == "post" { "edit".to_string() } else { format!("edit?post_type={}", t.id) }}));
    }
    let recent = crate::query::run(app, &QuerySpec { types: Some(OneOrMany::Many(app.reg.types.values().filter(|t| t.show_in_menu).map(|t| t.id.clone()).collect())), limit: Some(5), ..Default::default() }).await?;
    let future = crate::query::run(app, &QuerySpec { status: Some(OneOrMany::One("future".into())), order: Some("date_asc".into()), limit: Some(5), ..Default::default() }).await?;
    let drafts = crate::query::run(app, &QuerySpec { status: Some(OneOrMany::One("draft".into())), author: Some(c.user.id), limit: Some(3), order: Some("modified_desc".into()), ..Default::default() }).await?;
    let item = |p: &Json| json!({"title": p["title_raw"], "edit": format!("post?post={}&action=edit", p["id"]), "date": crate::i18n::format_date(p["date"].as_str().unwrap_or(""), "M jS, g:i a"), "excerpt": crate::util::trim_words(&crate::util::strip_tags(p["content_raw"].as_str().unwrap_or("")), 10, "…")});
    let status = crate::mcp::status(app).await?;
    // Recent Comments of the Activity box (moderators also see the pending ones).
    let comment_status = if c.can("moderate_comments") { "all" } else { "approved" };
    let (recent_comments, _) = crate::comments::list(app, &crate::comments::ListArgs { status: Some(comment_status.into()), per_page: Some(5), ..Default::default() }).await?;
    let comment_views: Vec<Json> = if recent_comments.is_empty() {
        vec![]
    } else {
        let counts = crate::comments::counts(app, None).await?;
        let n = |k: &str| counts.get(k).copied().unwrap_or(0);
        let (_, mine) = crate::comments::list(app, &crate::comments::ListArgs { user_id: Some(c.user.id), per_page: Some(1), ..Default::default() }).await?;
        [
            ("all", c.tx("All", "comments"), n("approved") + n("hold"), "edit-comments?comment_status=all".to_string()),
            ("mine", c.tx("Mine", "comments"), mine, format!("edit-comments?comment_status=mine&user_id={}", c.user.id)),
            ("moderated", c.tx("Pending", "comments"), n("hold"), "edit-comments?comment_status=moderated".to_string()),
            ("approved", c.tx("Approved", "comments"), n("approved"), "edit-comments?comment_status=approved".to_string()),
            ("spam", c.tx("Spam", "comments"), n("spam"), "edit-comments?comment_status=spam".to_string()),
            ("trash", c.tx("Trash", "comments"), n("trash"), "edit-comments?comment_status=trash".to_string()),
        ]
        .into_iter()
        .map(|(k, l, cnt, href)| json!({"key": k, "label": l, "count": cnt, "href": href}))
        .collect()
    };
    let mut comment_items = vec![];
    for v in crate::comments::admin_views(app, &recent_comments).await? {
        let id = v["id"].as_i64().unwrap_or(0);
        let an = c.nonce(&format!("approve-comment_{id}"));
        let dn = c.nonce(&format!("delete-comment_{id}"));
        comment_items.push(json!({
            "id": id, "author": v["author"], "author_url": v["author_url"], "status": v["status"],
            "post_title": v["post"]["title"], "post_edit": format!("post?post={}&action=edit", v["post_id"]), "post_link": v["post"]["link"],
            "excerpt": crate::util::trim_words(&crate::util::strip_tags(v["content"].as_str().unwrap_or("")), 20, "…"),
            "approve": format!("comment?action=approvecomment&c={id}&_wpnonce={an}"), "unapprove": format!("comment?action=unapprovecomment&c={id}&_wpnonce={an}"),
            "spam": format!("comment?action=spamcomment&c={id}&_wpnonce={dn}"), "trash": format!("comment?action=trashcomment&c={id}&_wpnonce={dn}"),
            "edit": format!("comment?action=editcomment&c={id}"),
        }));
    }
    let sec = app.db().query("SELECT ts, event, ip, detail FROM bs_security_log ORDER BY id DESC LIMIT 5", &[]).await?;
    // Site Health Status widget: the score of the last Site Health run (the formula of site-health.js).
    let health = if c.can("view_site_health_checks") { crate::transients::get(app.db(), "health-check-site-status-result").await.ok().flatten() } else { None }.map(|h| {
        let n = |k: &str| h[k].as_f64().unwrap_or(0.0);
        let total = n("good") + n("recommended") + n("critical") * 1.5;
        let failed = n("recommended") * 0.5 + n("critical") * 1.5;
        let val = if total > 0.0 { (100.0 - (failed / total * 100.0).ceil()).max(0.0) } else { 100.0 };
        let good = val >= 80.0 && n("critical") == 0.0;
        json!({"val": val, "offset": format!("{:.2}", (100.0 - val) / 100.0 * 565.48), "good": good, "issues": (n("critical") + n("recommended")) as i64})
    });
    let jobs = app.db().query("SELECT job_id, last_status, next_run FROM bs_cron_jobs ORDER BY job_id", &[]).await?;
    // Widgets come from plugins: their HTML is sanitized like plugin admin pages.
    let extra: Vec<Json> = crate::hooks::apply_filters(app, "admin_dashboard_widgets", json!([]), &json!({}))
        .await
        .ok()
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
        .into_iter()
        .map(|w| json!({"title": w["title"].as_str().unwrap_or(""), "html": crate::security::sanitize_admin_html(w["html"].as_str().unwrap_or(""))}))
        .collect();
    let mut s = Screen::new(
        &c.t("Dashboard"),
        "dashboard.html",
        json!({
            "glance": glance,
            "theme": app.themes.first().map(|t| t.name.clone()).unwrap_or_default(),
            "core": crate::buildlock::CORE_VERSION,
            "recent": recent.items.iter().map(item).collect::<Vec<_>>(),
            "future": future.items.iter().map(item).collect::<Vec<_>>(),
            "drafts": drafts.items.iter().map(item).collect::<Vec<_>>(),
            "status": status,
            "security": sec.iter().map(|r| r.to_json()).collect::<Vec<_>>(),
            "jobs": jobs.iter().map(|r| r.to_json()).collect::<Vec<_>>(),
            "blog_public": app.settings.get_bool(&app.reg, "reading", "blog_public"),
            "extra": extra,
            "health": health, "can_health": c.can("view_site_health_checks"),
            "can_draft": c.can("edit_posts"),
            "comments": comment_items,
            "comment_views": comment_views,
            "can_moderate": c.can("moderate_comments"),
            "plugins": app.plugins().list.iter().map(|p| json!({"id": p.id, "name": p.manifest.name, "version": p.manifest.version})).collect::<Vec<_>>(),
        }),
    )
    .current("index", "index")
    .class("index-php")
    .pagenow("index");
    s.help = Some(format!("<p>{}</p>", e(&c.t("Welcome to your Dashboard!"))));
    s.styles.push(super::screens::asset("wp-admin/css/site-health.min.css"));
    s.screen_options = vec![("dashboard_site_health".into(), c.t("Site Health Status")), ("dashboard_right_now".into(), c.t("At a Glance")), ("dashboard_activity".into(), c.t("Activity")), ("dashboard_quick_press".into(), c.t("Quick Draft"))];
    Ok(Out::Page(s))
}

/// Tools > Export: a WordPress eXtended RSS file of the chosen content.
pub async fn export(c: &Ctx<'_>) -> R {
    require(c, "export")?;
    let app = c.app;
    if c.q("download").is_some() {
        let content = c.q("content").unwrap_or_else(|| "all".into());
        let pre = match content.as_str() {
            "post" => "post",
            "page" => "page",
            "attachment" => "attachment",
            _ => "",
        };
        let q = |k: &str| c.q(&format!("{pre}_{k}")).filter(|v| !v.is_empty() && v != "0");
        let filter = crate::wxr::ExportFilter {
            content: if content == "all" || app.reg.types.contains_key(&content) || content == "attachment" { content.clone() } else { "all".into() },
            category: if pre == "post" { c.q("cat").and_then(|v| v.parse().ok()) } else { None },
            author: q("author").and_then(|v| v.parse().ok()),
            start: q("start_date"),
            end: q("end_date"),
            status: q("status"),
        };
        let xml = crate::wxr::export(app, &filter).await?;
        let site = crate::util::slugify(&app.settings.get_str(&app.reg, "general", "blogname"));
        let name = format!("{}.WordPress.{}.xml", if site.is_empty() { "wprust" } else { &site }, chrono::Utc::now().format("%Y-%m-%d"));
        let mut r = (StatusCode::OK, xml).into_response();
        r.headers_mut().insert(http::header::CONTENT_TYPE, HeaderValue::from_static("text/xml; charset=UTF-8"));
        if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename={name}")) {
            r.headers_mut().insert(http::header::CONTENT_DISPOSITION, v);
        }
        return Ok(Out::Raw(r));
    }
    let months = |t: &'static str| async move { crate::query::months(app, t).await.unwrap_or_default().into_iter().filter(|m| m.len() == 7).map(|m| json!({"value": m, "label": crate::i18n::format_date(&format!("{m}-01 00:00:00"), "F Y")})).collect::<Vec<_>>() };
    let cats: Vec<Json> = crate::content::terms_list(app, "category", &Default::default()).await?.iter().map(|t| json!({"id": t.id, "name": t.name})).collect();
    let (users, _) = crate::users::list(app, &crate::users::UserListArgs { per_page: Some(500), ..Default::default() }).await?;
    let others: Vec<Json> = app.reg.types.values().filter(|t| t.public && !["post", "page", "attachment"].contains(&t.id.as_str())).map(|t| json!({"id": t.id, "label": c.t(&t.label)})).collect();
    let mut s = Screen::new(
        &c.t("Export"),
        "export.html",
        json!({
            "cats": cats, "authors": users.iter().map(|u| json!({"id": u.id, "name": format!("{} ({})", u.display_name, u.login)})).collect::<Vec<_>>(),
            "post_months": months("post").await, "page_months": months("page").await, "attachment_months": months("attachment").await, "others": others,
        }),
    )
    .current("tools", "export")
    .class("export-php")
    .pagenow("export");
    s.inline_js.push_str("jQuery(function($){var form=$('#export-filters'),filters=form.find('.export-filters');filters.hide();form.find('input:radio').on('change',function(){filters.slideUp('fast');switch($(this).val()){case 'attachment':$('#attachment-filters').slideDown();break;case 'post':$('#post-filters').slideDown();break;case 'page':$('#page-filters').slideDown();break;}});});");
    Ok(Out::Page(s))
}

/// Tools > Import: the importers; "WordPress" (WXR) is built in.
pub async fn import(c: &Ctx<'_>) -> R {
    require(c, "import")?;
    let app = c.app;
    if c.q("import").as_deref() != Some("wordpress") {
        return Ok(Out::Page(Screen::new(&c.t("Import"), "import.html", json!({})).current("tools", "import").class("import-php").pagenow("import")));
    }
    let (users, _) = crate::users::list(app, &crate::users::UserListArgs { per_page: Some(500), ..Default::default() }).await?;
    let mut vars = json!({"authors": users.iter().map(|u| json!({"id": u.id, "name": format!("{} ({})", u.display_name, u.login)})).collect::<Vec<_>>(), "me": c.user.id, "max_mb": app.cfg().media.max_upload_mb});
    if c.post() {
        // Multipart: the nonce is checked here (the dispatcher skips multipart screens).
        let (fields, files) = super::media::parse_multipart(c).await?;
        let nonce = fields.get("_wpnonce").cloned().unwrap_or_default();
        if !crate::users::verify_nonce(app, &nonce, "import-upload", c.user.id, c.req.session.as_deref().unwrap_or("")) {
            anyhow::bail!("forbidden: nonce");
        }
        let Some((_, data)) = files.into_iter().next() else { anyhow::bail!("No file was uploaded.") };
        let xml = String::from_utf8(data).map_err(|_| anyhow!("The file is not UTF-8 text."))?;
        let opts = crate::wxr::ImportOptions { fallback_author: fields.get("fallback_author").and_then(|v| v.parse().ok()).unwrap_or(c.user.id), fetch_attachments: fields.contains_key("fetch_attachments") };
        match crate::wxr::import(app, &xml, &opts, &c.user).await {
            Ok(rep) => vars["report"] = json!(rep),
            Err(err) => vars["error"] = json!(err.to_string()),
        }
    }
    vars["nonce_upload"] = json!(c.nonce("import-upload"));
    Ok(Out::Page(Screen::new(&c.t("Import WordPress"), "import-wordpress.html", vars).current("tools", "import").class("import-php").pagenow("import")))
}

/// Tools > Site Health: the status tests run by WordPress' site-health.js, and the Info tab.
pub async fn site_health(c: &Ctx<'_>) -> R {
    require(c, "view_site_health_checks")?;
    let app = c.app;
    let t = |s: &str| c.t(s);
    let tab = if c.q("tab").as_deref() == Some("debug") { "debug" } else { "status" };
    let mut vars = json!({"tab": tab});
    let direct = if tab == "status" { crate::health::tests(app, &t, &c.base).await } else { Vec::new() };
    if tab == "debug" {
        let sections = crate::health::info(app, &t).await;
        vars["info_text"] = json!(crate::health::info_text(&sections));
        vars["sections"] = json!(sections);
    }
    let mut s = Screen::new(&c.t("Site Health"), "site-health.html", vars).current("tools", "site-health").class("site-health").pagenow("site-health");
    s.styles.push(super::screens::asset("wp-admin/css/site-health.min.css"));
    s.pre_js.push_str(&format!(
        "var SiteHealth = {};\n",
        json!({"screen": "site-health", "nonce": {"site_status": c.nonce("health-check-site-status"), "site_status_result": c.nonce("health-check-site-status-result")}, "site_status": {"direct": direct, "async": [], "issues": {"good": 0, "recommended": 0, "critical": 0}}})
    ));
    s.scripts.extend(super::screens::scripts_url(&["wp-admin/js/site-health.min.js"]));
    Ok(Out::Page(s))
}

/// admin-ajax health-check-site-status-result: site-health.js stores the counts for the dashboard widget.
pub async fn health_result(c: &Ctx<'_>) -> R {
    if !c.check_nonce("health-check-site-status-result") || !c.can("view_site_health_checks") {
        return Ok(Out::Json(json!({"success": false})));
    }
    let n = |k: &str| c.f(&format!("counts[{k}]")).parse::<i64>().unwrap_or(0);
    let counts = json!({"good": n("good"), "recommended": n("recommended"), "critical": n("critical")});
    crate::transients::set(c.app.db(), "core", "health-check-site-status-result", &counts, 7 * 86400).await?;
    Ok(Out::Json(json!({"success": true})))
}

pub async fn themes(c: &Ctx<'_>) -> R {
    require(c, "switch_themes")?;
    let app = c.app;
    if c.post() && c.f("action") == "activate" {
        let id = c.f("theme");
        crate::config::ThemeManifest::load(&app.paths.theme_dir(&id).join("theme.json"))?;
        app.update_cfg(|cfg| {
            cfg.theme = id.clone();
            Ok(())
        })?;
        return Ok(Out::Redirect("themes?activated=true".into()));
    }
    let list = crate::mcp::themes_list(app);
    let mut s = Screen::new(&c.t("Themes"), "themes.html", json!({"themes": list})).current("themes", "themes").class("themes-php").pagenow("themes");
    if c.q("activated").is_some() {
        s.notices.push(("warning".into(), e("New theme activated in system.json. Run `wprust build` (or the MCP tool plugins.build) and the site restarts with it.")));
    }
    Ok(Out::Page(s))
}

pub async fn plugins(c: &Ctx<'_>) -> R {
    require(c, "activate_plugins")?;
    let app = c.app;
    // "View details": the plugin's PLUGIN.md.
    if let Some(id) = c.q("details").filter(|id| !id.is_empty() && id.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')) {
        let text = std::fs::read_to_string(app.paths.plugin_dir(&id).join("PLUGIN.md")).unwrap_or_else(|_| c.t("This plugin has no PLUGIN.md."));
        let name = crate::config::PluginManifest::load(&app.paths.plugin_dir(&id).join("plugin.json")).map(|m| m.name).unwrap_or(id.clone());
        return Ok(Out::Page(Screen::new(&name, "plugin-details.html", json!({"name": name, "text": text})).current("plugins", "plugins").class("plugins-php").pagenow("plugins")));
    }
    // "Build and apply" is a POST form: the screen nonce was checked by the dispatcher.
    if c.post() && c.f("action") == "build" {
        require(c, "update_plugins")?;
        let status = c.q("plugin_status").unwrap_or_else(|| "all".into());
        return Ok(Out::Redirect(match crate::lifecycle::spawn_build(app) {
            Ok(()) => format!("plugins?plugin_status={status}&building=1"),
            Err(err) => format!("plugins?plugin_status={status}&error={}", urlencoding::encode(&err.to_string())),
        }));
    }
    let action = c.q("action").or_else(|| c.form.get("action").cloned()).filter(|a| a != "-1").or_else(|| c.q("action2").filter(|a| a != "-1")).unwrap_or_default();
    if !action.is_empty() && c.check_nonce("bulk-plugins") {
        let mut back = format!("plugins?plugin_status={}", c.q("plugin_status").unwrap_or_else(|| "all".into()));
        match action.as_str() {
            "activate" | "activate-selected" | "deactivate" | "deactivate-selected" => {
                let enable = action.starts_with("activate");
                let ids: Vec<String> = match c.q("plugin") {
                    Some(p) => vec![p],
                    None => c.req.query.iter().filter(|(k, _)| k == "checked[]").map(|(_, v)| v.clone()).collect(),
                };
                let (mut done, mut errors) = (0, Vec::new());
                for id in &ids {
                    match crate::lifecycle::set_plugin_enabled(app, id, enable, None) {
                        Ok(()) => done += 1,
                        Err(err) => errors.push(format!("{id}: {err}")),
                    }
                }
                back.push_str(&format!("&{}={done}", if enable { "activated" } else { "deactivated" }));
                if !errors.is_empty() {
                    back.push_str(&format!("&error={}", urlencoding::encode(&errors.join("; ").chars().take(600).collect::<String>())));
                }
            }
            _ => {}
        }
        return Ok(Out::Redirect(back));
    }
    let data = crate::mcp::plugins_list(app);
    let lock = crate::buildlock::BuildLock::load(&app.paths.root).ok();
    let excluded = crate::lifecycle::excluded(&app.paths.root, &app.cfg(), lock.as_ref());
    let settings: std::collections::HashMap<String, String> = app.reg.settings_pages.iter().map(|(sp, pid)| (pid.clone(), format!("plugin-settings?page={}", sp.id))).collect();
    let all: Vec<Json> = data["plugins"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|mut p| {
            let id = p["id"].as_str().unwrap_or("").to_string();
            let enabled = p["enabled"].as_bool().unwrap_or(false);
            let loaded = p["loaded"].as_bool().unwrap_or(false);
            p["reviewed"] = json!(lock.as_ref().and_then(|l| l.plugins.get(&id)).is_some());
            p["settings"] = json!(settings.get(&id).filter(|_| loaded));
            // Why the plugin is not in the state system.json asks for.
            p["pending"] = json!(match (enabled, loaded) {
                (true, false) => Some(excluded.iter().find(|(x, _)| *x == id).map(|(_, why)| format!("{}: {why}", c.t("Not loaded"))).unwrap_or_else(|| c.t("Turned on, applied by the next build."))),
                (false, true) => Some(c.t("Turned off, applied by the next build.")),
                _ => None,
            });
            p
        })
        .collect();
    let status = c.q("plugin_status").unwrap_or_else(|| "all".into());
    let search = c.q("s").map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty());
    let count = |f: &dyn Fn(&Json) -> bool| all.iter().filter(|p| f(p)).count();
    let is_active = |p: &Json| p["enabled"].as_bool().unwrap_or(false);
    let is_pending = |p: &Json| !p["pending"].is_null();
    let rows: Vec<&Json> = all
        .iter()
        .filter(|p| match status.as_str() {
            "active" => is_active(p),
            "inactive" => !is_active(p),
            "pending" => is_pending(p),
            _ => true,
        })
        .filter(|p| search.as_ref().is_none_or(|s| format!("{} {} {}", p["name"], p["description"], p["id"]).to_lowercase().contains(s)))
        .collect();
    let views = [("all", c.tx("All", "plugins"), count(&|_| true)), ("active", c.t("Active"), count(&is_active)), ("inactive", c.t("Inactive"), count(&|p| !is_active(p))), ("pending", c.t("Needs build"), count(&is_pending))];
    let build = crate::lifecycle::build_status(app);
    let mut s = Screen::new(
        &c.t("Plugins"),
        "plugins.html",
        json!({
            "rows": rows, "status": status, "search": c.q("s").unwrap_or_default(), "nonce_bulk": c.nonce("bulk-plugins"),
            "views": views.iter().filter(|v| v.0 == "all" || v.2 > 0).map(|(k, l, n)| json!({"key": k, "label": l, "n": n})).collect::<Vec<_>>(),
            "pending_total": count(&is_pending), "can_build": c.can("update_plugins"), "build": build,
            "items_label": app.i18n.tn("%s item", "%s items", rows.len() as i64, "default", &c.locale).replace("%s", &rows.len().to_string()),
        }),
    )
    .current("plugins", "plugins")
    .class("plugins-php")
    .pagenow("plugins")
    .columns(vec![("description", c.t("Description"))]);
    for (key, one, many) in [("activated", "Plugin turned on. It takes effect after the build.", "%s plugins turned on. They take effect after the build."), ("deactivated", "Plugin turned off. It takes effect after the build.", "%s plugins turned off. They take effect after the build.")] {
        if let Some(n) = c.q(key).and_then(|v| v.parse::<i64>().ok()).filter(|n| *n > 0) {
            s.notices.push(("success".into(), e(&if n == 1 { c.t(one) } else { c.t(many).replace("%s", &n.to_string()) })));
        }
    }
    if let Some(err) = c.q("error") {
        s.notices.push(("error".into(), e(&err)));
    }
    if build.as_ref().is_some_and(|b| b["running"].as_bool() == Some(true)) {
        // Refresh while the build runs; the page comes back from the restarted worker.
        s.inline_js.push_str("setTimeout(function(){ location.replace(location.pathname + '?plugin_status=' + encodeURIComponent((new URLSearchParams(location.search)).get('plugin_status') || 'all')); }, 10000);");
    }
    Ok(Out::Page(s))
}

pub async fn tools(c: &Ctx<'_>) -> R {
    require(c, "edit_posts")?;
    let app = c.app;
    if c.q("page").as_deref() == Some("knowledge") {
        let dir = app.paths.root.join(&app.cfg().knowledge_dir);
        if !dir.join("README.md").exists() {
            crate::knowledge::generate(app)?;
        }
        let file = c.q("file").filter(|f| f.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '.' || ch == '-' || ch == '_')).unwrap_or_else(|| "README.md".into());
        let text = std::fs::read_to_string(crate::media::safe_join(&dir, &file)?).unwrap_or_else(|_| "not found".into());
        let files: Vec<String> = std::fs::read_dir(&dir).map(|rd| rd.flatten().map(|x| x.file_name().to_string_lossy().to_string()).filter(|n| n.ends_with(".md") || n.ends_with(".json")).collect()).unwrap_or_default();
        return Ok(Out::Page(Screen::new("Knowledge Library", "knowledge.html", json!({"text": text, "file": file, "files": files})).current("tools", "tools?page=knowledge").pagenow("tools")));
    }
    let snapshots = crate::snapshots::list(&app.paths.root, &app.cfg());
    Ok(Out::Page(Screen::new(&c.t("Tools"), "tools.html", json!({"snapshots": snapshots})).current("tools", "tools").class("tools-php").pagenow("tools")))
}

pub async fn scheduler(c: &Ctx<'_>) -> R {
    require(c, "manage_scheduler")?;
    let app = c.app;
    if c.post() {
        let job = c.f("job");
        let r = crate::cron::run_job(app, &job, 1).await;
        let msg = match r {
            Ok(m) => format!("{job}: {m}"),
            Err(err) => format!("{job}: {err:#}"),
        };
        return Ok(Out::Redirect(format!("scheduler?ran={}", urlencoding::encode(&msg))));
    }
    let jobs = app.db().query("SELECT job_id, owner, schedule, enabled, next_run, last_run, last_status, last_message, failures FROM bs_cron_jobs ORDER BY job_id", &[]).await?;
    let runs = app.db().query("SELECT job_id, started, finished, status, attempt, message FROM bs_cron_runs ORDER BY id DESC LIMIT 50", &[]).await?;
    let mut s = Screen::new(
        "Scheduler",
        "scheduler.html",
        json!({"jobs": jobs.iter().map(|r| r.to_json()).collect::<Vec<_>>(), "runs": runs.iter().map(|r| r.to_json()).collect::<Vec<_>>(), "tz": app.cfg().cron.timezone}),
    )
    .current("tools", "scheduler")
    .pagenow("scheduler");
    if let Some(m) = c.q("ran") {
        s.notices.push(("info".into(), e(&m)));
    }
    Ok(Out::Page(s))
}

pub async fn redirects(c: &Ctx<'_>) -> R {
    require(c, "manage_options")?;
    let app = c.app;
    if c.post() {
        match c.f("action").as_str() {
            "delete" => {
                app.db().execute("DELETE FROM bs_redirects WHERE id = ?", &[c.f("id").parse::<i64>().unwrap_or(0).into()]).await?;
            }
            "clear404" => {
                app.db().execute("DELETE FROM bs_404_log", &[]).await?;
            }
            _ => {
                if let Err(err) = crate::seo::save_redirect(app, &c.f("source"), &c.f("target"), c.f("code").parse().unwrap_or(301), &c.f("note")).await {
                    return Ok(Out::Redirect(format!("redirects?error={}", urlencoding::encode(&err.to_string()))));
                }
            }
        }
        return Ok(Out::Redirect("redirects?updated=1".into()));
    }
    let list = app.db().query("SELECT id, source, target, code, hits, created, last_hit, note FROM bs_redirects ORDER BY id DESC LIMIT 500", &[]).await?;
    let nf = app.db().query("SELECT path, hits, last_seen, referrer FROM bs_404_log ORDER BY hits DESC LIMIT 100", &[]).await?;
    let mut nf_rows = Vec::new();
    for r in nf {
        let mut j = r.to_json();
        j["suggestions"] = json!(crate::seo::suggest(app, &r.str("path")).await?);
        nf_rows.push(j);
    }
    let mut s = Screen::new("Redirects", "redirects.html", json!({"rows": list.iter().map(|r| r.to_json()).collect::<Vec<_>>(), "nf": nf_rows, "site": app.site_url()})).current("tools", "redirects").pagenow("redirects");
    if c.q("updated").is_some() {
        s.notices.push(("success".into(), e(&c.t("Settings saved."))));
    }
    if let Some(err) = c.q("error") {
        s.notices.push(("error".into(), e(&err)));
    }
    Ok(Out::Page(s))
}

pub async fn security_log(c: &Ctx<'_>) -> R {
    require(c, "manage_options")?;
    let app = c.app;
    let ev = c.q("event").filter(|x| !x.is_empty());
    let rows = match &ev {
        Some(x) => app.db().query("SELECT ts, event, ip, user_id, detail FROM bs_security_log WHERE event = ? ORDER BY id DESC LIMIT 300", &[x.clone().into()]).await?,
        None => app.db().query("SELECT ts, event, ip, user_id, detail FROM bs_security_log ORDER BY id DESC LIMIT 300", &[]).await?,
    };
    let kinds = app.db().query("SELECT event, COUNT(*) AS c FROM bs_security_log GROUP BY event ORDER BY c DESC", &[]).await?;
    let mcp = app.db().query("SELECT ts, key_id, level, channel, method, tool, status, message, ms FROM bs_mcp_log ORDER BY id DESC LIMIT 100", &[]).await?;
    Ok(Out::Page(
        Screen::new(
            "Security Log",
            "security-log.html",
            json!({"rows": rows.iter().map(|r| r.to_json()).collect::<Vec<_>>(), "kinds": kinds.iter().map(|r| r.to_json()).collect::<Vec<_>>(), "event": ev, "mcp": mcp.iter().map(|r| r.to_json()).collect::<Vec<_>>(), "keep": app.cfg().security.log_keep_days}),
        )
        .current("tools", "security-log")
        .pagenow("security-log"),
    ))
}

/// Home instance: the remote server it manages (constitution 25.4).
pub async fn remote(c: &Ctx<'_>) -> R {
    require(c, "manage_options")?;
    let app = c.app;
    if c.post() {
        let id: i64 = c.f("id").parse().unwrap_or(0);
        let mut args = json!({"title": c.f("title"), "content": c.f("content"), "status": c.f("status"),
                             "meta": {"seo_title": c.f("seo_title"), "seo_description": c.f("seo_description")}});
        let tool = if id > 0 {
            args["id"] = json!(id);
            "content.update"
        } else {
            args["type"] = json!(c.f("type"));
            "content.create"
        };
        return Ok(match crate::remote::call(app, tool, &args).await {
            Ok(_) => Out::Redirect("remote?view=content&saved=1".into()),
            Err(err) => Out::Redirect(format!("remote?view=content&error={}", urlencoding::encode(&format!("{err:#}")))),
        });
    }
    let status = crate::remote::status(app).await;
    let view = c.q("view").unwrap_or_default();
    let mut vars = json!({"status": status, "view": view, "nonce_post": c.nonce("bs-remote")});
    if view == "content" {
        let ptype = c.q("post_type").unwrap_or_else(|| "post".into());
        let list = crate::remote::call(app, "content.find", &json!({"type": ptype, "limit": 50})).await;
        vars["ptype"] = json!(ptype);
        match list {
            Ok(v) => vars["items"] = v["items"].clone(),
            Err(err) => vars["error"] = json!(format!("{err:#}")),
        }
        if let Some(id) = c.q("edit").and_then(|v| v.parse::<i64>().ok()) {
            if let Ok(p) = crate::remote::call(app, "content.get", &json!({"id": id})).await {
                vars["edit"] = p;
            }
        }
    }
    let mut s = Screen::new("Remote site", "remote.html", vars).current("remote", if view == "content" { "remote?view=content" } else { "remote" }).pagenow("remote");
    if c.q("saved").is_some() {
        s.notices.push(("success".into(), e("Saved on the remote site.")));
    }
    if let Some(err) = c.q("error") {
        s.notices.push(("error".into(), e(&err)));
    }
    Ok(Out::Page(s))
}

/// Admin pages registered by plugins: the plugin renders the inner HTML.
pub async fn plugin_page(c: &Ctx<'_>) -> R {
    let app = c.app;
    let page = c.q("page").unwrap_or_default();
    let (pid, decl) = app.plugins().admin_pages().into_iter().find(|(_, a)| a.id == page).ok_or_else(|| anyhow!("unknown admin page"))?;
    require(c, &decl.capability)?;
    let mut raw = crate::security::form_to_json(&c.req.query);
    if c.post() {
        // The raw body keeps repeated fields (row_id[]=1&row_id[]=2) as arrays.
        let pairs: Vec<(String, String)> = url::form_urlencoded::parse(&c.body).into_owned().collect();
        if let (Json::Object(a), Json::Object(b)) = (&mut raw, crate::security::form_to_json(&pairs)) {
            a.extend(b);
        }
    }
    let input = match crate::security::validate_input(&decl.input, raw) {
        Ok(v) => v,
        Err(err) => {
            crate::security::event(app, "validation_failed", &c.req.ip, Some(c.user.id), &format!("admin page {page}: {err}"));
            json!({})
        }
    };
    let req = json!({"request": {"page": page, "method": c.req.method.as_str(), "input": input, "user_id": c.user.id, "nonce": c.nonce("bs-plugin")}});
    let out = crate::hooks::blocking(|| app.plugins().call_sync(&pid, "admin_page", &req))?;
    if let Some(r) = out["redirect"].as_str() {
        return Ok(Out::Redirect(r.to_string()));
    }
    let html = crate::security::sanitize_admin_html(out["html"].as_str().unwrap_or(""));
    let mut s = Screen::new(&decl.title, "plugin-page.html", json!({"heading": decl.title, "html": html})).current(&format!("plugin?page={page}"), &format!("plugin?page={page}")).pagenow("plugin");
    if let Some(n) = out["notice"].as_str() {
        s.notices.push(("success".into(), e(n)));
    }
    Ok(Out::Page(s))
}

/// The CSS of an admin skin (admin-skins/<id>/skin.css).
pub async fn skin_css(c: &Ctx<'_>) -> R {
    let skin = c.q("skin").unwrap_or_else(|| c.app.cfg().admin_skin.clone());
    if !skin.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_') {
        return Ok(Out::Raw(StatusCode::NOT_FOUND.into_response()));
    }
    let css = std::fs::read_to_string(c.app.paths.skins_dir().join(&skin).join("skin.css")).unwrap_or_default();
    let mut r = (StatusCode::OK, css).into_response();
    r.headers_mut().insert(http::header::CONTENT_TYPE, HeaderValue::from_static("text/css; charset=utf-8"));
    r.headers_mut().insert(http::header::CACHE_CONTROL, HeaderValue::from_static("public, max-age=86400"));
    let _ = SqlValue::Null;
    Ok(Out::Raw(r))
}
