//! Site Health (Tools > Site Health, like WordPress): status tests with critical / recommended / good
//! results and the Info sections (core, paths and sizes, theme, plugins, media, database, server).
//! The admin screen feeds the tests to WordPress' own site-health.js.

use crate::app::App;
use crate::util::html_escape as e;
use serde_json::{json, Value as Json};
use std::path::Path;

/// One status test result in the shape site-health.js expects.
fn res(test: &str, status: &str, badge: &str, label: String, description: String, actions: String) -> Json {
    let color = if status == "critical" { "red" } else { "blue" };
    json!({"test": test, "status": status, "badge": {"label": badge, "color": color}, "label": label, "description": description, "actions": actions})
}

fn p(s: &str) -> String {
    format!("<p>{}</p>", e(s))
}

fn link(href: &str, text: &str) -> String {
    format!("<p><a href=\"{}\">{}</a></p>", e(href), e(text))
}

/// The status tests. `t` translates, `admin` is the admin base URL ("/orbita-b700").
pub async fn tests(app: &App, t: &(dyn Fn(&str) -> String + Sync), admin: &str) -> Vec<Json> {
    let cfg = app.cfg();
    let mut out = Vec::new();
    let site = app.site_url();
    let local = site.contains("://127.0.0.1") || site.contains("://localhost") || site.contains("://[::1]");

    out.push(res(
        "core_version",
        "good",
        &t("Performance"),
        t("Your version of WP Rust (%s) is running").replace("%s", crate::buildlock::CORE_VERSION),
        p(&t("The core, its plugins and the theme were compiled together by wprust build with toolchain %s.").replace("%s", crate::buildlock::RUSTC_VERSION)),
        String::new(),
    ));

    // HTTPS.
    out.push(if site.starts_with("https://") {
        res("https_status", "good", &t("Security"), t("Your website is using an active HTTPS connection"), p(&t("An HTTPS connection is a more secure way of browsing the web.")), String::new())
    } else {
        res(
            "https_status",
            if local { "recommended" } else { "critical" },
            &t("Security"),
            t("Your website does not use HTTPS"),
            p(&t("HTTPS is required for secure logins, payments and a good search ranking. Put the site behind a web server with a certificate (deploy/nginx) and set site.url to https.")),
            String::new(),
        )
    });

    // Development mode.
    if app.dev {
        out.push(res("dev_mode", "recommended", &t("Security"), t("Your site is running in development mode"), p(&t("Development mode (serve --dev) applies migrations on start and loads debug builds. Do not use it on a live site.")), String::new()));
    } else {
        out.push(res("dev_mode", "good", &t("Security"), t("Your site is not set to output debug information"), p(&t("The site runs release builds in production mode.")), String::new()));
    }

    // Search engines.
    if !app.settings.get_bool(&app.reg, "reading", "blog_public") {
        out.push(res("search_engine_visibility", "recommended", &t("Privacy"), t("Your site is set to discourage search engines from indexing it"), p(&t("Search engines get noindex on every page while this setting is on.")), link(&format!("{admin}/options-reading"), &t("Review your search engine visibility settings"))));
    } else {
        out.push(res("search_engine_visibility", "good", &t("Privacy"), t("Your site is visible to search engines"), p(&t("You have not chosen to discourage search engines from indexing your site.")), String::new()));
    }

    // Plugins: safe mode, refused sources, reviews, inactive.
    let lock = crate::buildlock::BuildLock::load(&app.paths.root).ok();
    let excluded = crate::lifecycle::excluded(&app.paths.root, &cfg, lock.as_ref());
    let enabled: Vec<&crate::config::PluginEntry> = cfg.plugins.iter().filter(|p| p.enabled).collect();
    if excluded.is_empty() {
        out.push(res("plugins_loaded", "good", &t("Security"), t("Every turned on plugin is loaded"), p(&t("The sources of every plugin match its reviewed build.")), String::new()));
    } else {
        let list: String = excluded.iter().map(|(id, why)| format!("<li><code>{}</code>: {}</li>", e(id), e(why))).collect();
        out.push(res(
            "plugins_loaded",
            "critical",
            &t("Security"),
            t("Some plugins are not loaded"),
            format!("{}<ul>{list}</ul>", p(&t("The core refuses a plugin in safe mode or with sources that differ from the reviewed build. Its features are off until it is reviewed and built again."))),
            link(&format!("{admin}/plugins?plugin_status=pending"), &t("Manage your plugins")),
        ));
    }
    let unreviewed: Vec<String> = enabled.iter().filter(|p| !lock.as_ref().is_some_and(|l| l.plugins.contains_key(&p.id))).map(|p| p.id.clone()).collect();
    if unreviewed.is_empty() {
        out.push(res("plugin_reviews", "good", &t("Security"), t("Every plugin is in build.lock"), p(&t("Each turned on plugin was checked, tested and compiled by the last build.")), String::new()));
    } else {
        out.push(res("plugin_reviews", "recommended", &t("Security"), t("Some plugins wait for a build"), p(&t("Turned on, not built yet: %s.").replace("%s", &unreviewed.join(", "))), link(&format!("{admin}/plugins?plugin_status=pending"), &t("Build and apply"))));
    }
    let installed = crate::mcp::plugins_list(app)["plugins"].as_array().cloned().unwrap_or_default();
    let inactive: Vec<String> = installed.iter().filter(|p| !p["enabled"].as_bool().unwrap_or(false)).filter_map(|p| p["name"].as_str().map(String::from)).collect();
    if inactive.is_empty() {
        out.push(res("plugin_inactive", "good", &t("Security"), t("You have no inactive plugins"), p(&t("Every plugin in plugins/ is in use.")), String::new()));
    } else {
        out.push(res(
            "plugin_inactive",
            "recommended",
            &t("Security"),
            t("You should remove inactive plugins"),
            format!("{}{}", p(&t("Your site has %s inactive plugins. Plugin sources you do not use are still code on the server; remove them with wprust plugin remove.").replace("%s", &inactive.len().to_string())), p(&inactive.join(", "))),
            link(&format!("{admin}/plugins?plugin_status=inactive"), &t("Manage inactive plugins")),
        ));
    }

    // Page cache.
    if app.plugins().get("page-cache").is_some() {
        out.push(res("page_cache", "good", &t("Performance"), t("Page cache is detected and the server response time is good"), p(&t("Pages for visitors are served from the page cache.")), String::new()));
    } else {
        out.push(res("page_cache", "recommended", &t("Performance"), t("Page cache is not detected"), p(&t("A page cache keeps pages ready for visitors. Turn on the page-cache plugin.")), link(&format!("{admin}/plugins"), &t("Manage your plugins"))));
    }

    // Scheduler.
    let jobs = app.db().query("SELECT job_id, enabled, last_run, last_status, failures FROM bs_cron_jobs", &[]).await.unwrap_or_default();
    let failing: Vec<String> = jobs.iter().filter(|r| r.i64("failures") > 0 || r.str("last_status") == "failed").map(|r| r.str("job_id")).collect();
    let last_run = jobs.iter().map(|r| r.str("last_run")).filter(|s| !s.is_empty()).max().unwrap_or_default();
    let stale = crate::util::parse_dt(&last_run).is_none_or(|d| (chrono::Utc::now().naive_utc() - d).num_hours() > 2);
    if !failing.is_empty() {
        out.push(res("scheduled_events", "recommended", &t("Performance"), t("Some scheduled jobs failed"), p(&t("Failing jobs: %s.").replace("%s", &failing.join(", "))), link(&format!("{admin}/scheduler"), &t("Open the Scheduler"))));
    } else if stale && !jobs.is_empty() {
        out.push(res("scheduled_events", "recommended", &t("Performance"), t("Scheduled jobs have not run recently"), p(&t("No job ran in the last two hours. The scheduler runs inside the server process; check that the site is running normally.")), link(&format!("{admin}/scheduler"), &t("Open the Scheduler"))));
    } else {
        out.push(res("scheduled_events", "good", &t("Performance"), t("Scheduled jobs are running"), p(&t("Scheduled jobs run as expected.")), String::new()));
    }

    // Mail.
    if cfg.mail.transport == "log" {
        out.push(res("mail", "recommended", &t("General"), t("Emails are not sent"), p(&t("The mail transport is \"log\": mails are queued and recorded, nobody receives them. Set mail.transport to smtp in system.json.")), String::new()));
    } else {
        out.push(res("mail", "good", &t("General"), t("Emails are sent with %s").replace("%s", &cfg.mail.transport), p(&t("Password resets and notifications reach people.")), String::new()));
    }
    if app.settings.get_str(&app.reg, "general", "admin_email").trim().is_empty() {
        out.push(res("admin_email", "recommended", &t("General"), t("The administration email address is empty"), p(&t("Notices about the site go to this address.")), link(&format!("{admin}/options-general"), &t("Set it in General Settings"))));
    }

    // Snapshots (backups).
    let snaps = crate::snapshots::list(&app.paths.root, &cfg);
    let newest = snaps.iter().filter_map(|s| s["created"].as_str().map(String::from)).max();
    match newest.as_deref().and_then(crate::util::parse_dt) {
        Some(d) if (chrono::Utc::now().naive_utc() - d).num_days() <= 7 => out.push(res("backups", "good", &t("Security"), t("A recent database snapshot exists"), p(&t("The newest snapshot is from %s.").replace("%s", newest.as_deref().unwrap_or(""))), String::new())),
        _ => out.push(res("backups", "recommended", &t("Security"), t("No recent database snapshot"), p(&t("Make a snapshot before big changes: wprust snapshot create --label \"...\" (or the MCP tool).")), link(&format!("{admin}/tools"), &t("Database snapshots")))),
    }

    // Uploads directory.
    let probe = app.paths.uploads().join(".bs-health-probe");
    let writable = std::fs::create_dir_all(app.paths.uploads()).is_ok() && std::fs::write(&probe, b"ok").is_ok();
    let _ = std::fs::remove_file(&probe);
    out.push(if writable {
        res("uploads_writable", "good", &t("Performance"), t("The uploads directory is writable"), p(&t("Media files can be uploaded.")), String::new())
    } else {
        res("uploads_writable", "critical", &t("Performance"), t("The uploads directory is not writable"), p(&t("Uploads fail until the server user can write to %s.").replace("%s", &app.paths.uploads().display().to_string())), String::new())
    });

    // Database.
    match app.db().query("SELECT 1 AS ok", &[]).await {
        Ok(_) => out.push(res("sql_server", "good", &t("Performance"), t("The database server is reachable"), p(&t("Provider: %s.").replace("%s", app.db().id())), String::new())),
        Err(err) => out.push(res("sql_server", "critical", &t("Performance"), t("The database server is not reachable"), p(&err.to_string()), String::new())),
    }

    // Failed logins in the last day.
    let fails = app
        .db()
        .query("SELECT COUNT(*) AS n FROM bs_security_log WHERE event = 'login_failed' AND ts >= ?", &[wprust_data::SqlValue::DateTime(crate::util::now_minus_days(1))])
        .await
        .ok()
        .and_then(|r| r.first().map(|r| r.i64("n")))
        .unwrap_or(0);
    if fails >= 20 {
        out.push(res("login_attempts", "recommended", &t("Security"), t("Many failed logins today"), p(&t("%s failed logins in the last 24 hours. Logins are throttled; check the Security Log.").replace("%s", &fails.to_string())), link(&format!("{admin}/security-log"), &t("Open the Security Log"))));
    } else {
        out.push(res("login_attempts", "good", &t("Security"), t("No login attack is visible"), p(&t("%s failed logins in the last 24 hours.").replace("%s", &fails.to_string())), String::new()));
    }
    out
}

/// Total size of the files under a directory (blocking walk).
fn dir_size(path: &Path) -> u64 {
    let mut total = 0;
    let mut stack = vec![path.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for entry in rd.flatten() {
            match entry.metadata() {
                Ok(m) if m.is_dir() => stack.push(entry.path()),
                Ok(m) => total += m.len(),
                Err(_) => {}
            }
        }
    }
    total
}

fn human(b: u64) -> String {
    match b {
        b if b >= 1 << 30 => format!("{:.2} GB", b as f64 / (1u64 << 30) as f64),
        b if b >= 1 << 20 => format!("{:.2} MB", b as f64 / (1u64 << 20) as f64),
        b if b >= 1 << 10 => format!("{:.1} KB", b as f64 / 1024.0),
        b => format!("{b} B"),
    }
}

/// The Info sections: [{id, label, fields: [[label, value]]}].
pub async fn info(app: &App, t: &(dyn Fn(&str) -> String + Sync)) -> Vec<Json> {
    let cfg = app.cfg();
    let yes_no = |b: bool| if b { t("Yes") } else { t("No") };
    let users = app.db().query("SELECT COUNT(*) AS n FROM bs_users", &[]).await.ok().and_then(|r| r.first().map(|r| r.i64("n"))).unwrap_or(0);
    let perma = match app.settings.get_str(&app.reg, "permalinks", "permalink_structure") {
        s if s.is_empty() => t("No permalink structure set"),
        s => s,
    };
    let mut sections = Vec::new();
    sections.push(json!({"id": "bs-core", "label": "WP Rust", "fields": [
        [t("Version"), crate::buildlock::CORE_VERSION],
        [t("Contracts"), crate::buildlock::CONTRACTS_VERSION],
        [t("Rust toolchain"), crate::buildlock::RUSTC_VERSION],
        [t("Mode"), if app.dev { "development" } else { "production" }],
        [t("Site URL"), app.site_url()],
        [t("Site Language"), cfg.locale_for(&cfg.site.default_language)],
        [t("Languages"), cfg.site.languages.join(", ")],
        [t("Timezone"), app.settings.get_str(&app.reg, "general", "timezone_string")],
        [t("Permalink structure"), perma],
        [t("Is this site using HTTPS?"), yes_no(app.site_url().starts_with("https://"))],
        [t("Can anyone register on this site?"), yes_no(app.settings.get_bool(&app.reg, "general", "users_can_register"))],
        [t("Is this site discouraging search engines?"), yes_no(!app.settings.get_bool(&app.reg, "reading", "blog_public"))],
        [t("Default comment status"), app.settings.get_str(&app.reg, "discussion", "default_comment_status")],
        [t("Instance roles"), cfg.instance.roles.join(", ")],
        [t("User count"), users],
    ]}));
    let root = app.paths.root.clone();
    let sizes = tokio::task::spawn_blocking(move || {
        ["uploads", "themes", "plugins", "build"].iter().map(|d| (d.to_string(), root.join(d).display().to_string(), dir_size(&root.join(d)))).collect::<Vec<_>>()
    })
    .await
    .unwrap_or_default();
    let mut fields = vec![json!([t("Site root"), app.paths.root.display().to_string()])];
    for (name, path, size) in &sizes {
        fields.push(json!([format!("{name}: {}", t("path")), path]));
        fields.push(json!([format!("{name}: {}", t("size")), human(*size)]));
    }
    sections.push(json!({"id": "bs-paths-sizes", "label": t("Directories and Sizes"), "fields": fields}));
    let theme = crate::mcp::themes_list(app).as_array().cloned().unwrap_or_default().into_iter().find(|t| t["active"].as_bool() == Some(true)).unwrap_or(Json::Null);
    sections.push(json!({"id": "bs-active-theme", "label": t("Active Theme"), "fields": [
        [t("Name"), format!("{} ({})", theme["name"].as_str().unwrap_or(""), theme["id"].as_str().unwrap_or(""))],
        [t("Version"), theme["version"]],
        [t("Parent theme"), theme["parent"].as_str().unwrap_or("none")],
        [t("Rust part"), yes_no(theme["has_rust_part"].as_bool().unwrap_or(false))],
    ]}));
    let plugins = crate::mcp::plugins_list(app)["plugins"].as_array().cloned().unwrap_or_default();
    let row = |p: &Json| json!([p["name"], format!("{}: {}, id: {}, {}", t("version"), p["version"].as_str().unwrap_or(""), p["id"].as_str().unwrap_or(""), if p["loaded"].as_bool() == Some(true) { t("loaded") } else { t("not loaded") })]);
    let active: Vec<Json> = plugins.iter().filter(|p| p["enabled"].as_bool() == Some(true)).map(row).collect();
    let inactive: Vec<Json> = plugins.iter().filter(|p| p["enabled"].as_bool() != Some(true)).map(row).collect();
    sections.push(json!({"id": "bs-plugins-active", "label": format!("{} ({})", t("Active Plugins"), active.len()), "fields": active}));
    if !inactive.is_empty() {
        sections.push(json!({"id": "bs-plugins-inactive", "label": format!("{} ({})", t("Inactive Plugins"), inactive.len()), "fields": inactive}));
    }
    sections.push(json!({"id": "bs-media", "label": t("Media Handling"), "fields": [
        [t("Image library"), "image (Rust), lossless WebP sub-sizes"],
        [t("Max upload size"), format!("{} MB", cfg.media.max_upload_mb)],
        [t("Allowed types"), cfg.media.allowed_types.join(", ")],
        [t("Image sizes"), cfg.media.image_sizes.iter().map(|(k, (w, h, c))| format!("{k} {w}x{h}{}", if *c { " crop" } else { "" })).collect::<Vec<_>>().join(", ")],
    ]}));
    let dbv = match app.db().dialect() {
        wprust_data::Dialect::MariaDb => app.db().query("SELECT VERSION() AS v", &[]).await.ok().and_then(|r| r.first().map(|r| r.str("v"))).unwrap_or_default(),
        wprust_data::Dialect::Sqlite => app.db().query("SELECT sqlite_version() AS v", &[]).await.ok().and_then(|r| r.first().map(|r| r.str("v"))).unwrap_or_default(),
    };
    sections.push(json!({"id": "bs-database", "label": t("Database"), "fields": [
        [t("Provider"), app.db().id()],
        [t("Server version"), dbv],
        [t("Migrations"), t("applied by wprust build and serve --dev")],
    ]}));
    sections.push(json!({"id": "bs-server", "label": t("Server"), "fields": [
        [t("Operating system"), format!("{} {}", std::env::consts::OS, std::env::consts::ARCH)],
        [t("Listen address"), cfg.server.listen.clone()],
        [t("Process id"), std::process::id()],
        [t("Started"), app.started.clone()],
        [t("Mail transport"), cfg.mail.transport.clone()],
        [t("HTTP allowlist"), cfg.security.http_allowlist.join(", ")],
        [t("Safe mode"), if cfg.security.safe_mode.is_empty() { t("off") } else { cfg.security.safe_mode.join(", ") }],
    ]}));
    sections
}

/// Plain text of the Info sections for "Copy site info to clipboard".
pub fn info_text(sections: &[Json]) -> String {
    let mut s = String::from("`\n");
    for sec in sections {
        s.push_str(&format!("### {} ###\n", sec["id"].as_str().unwrap_or("")));
        for f in sec["fields"].as_array().into_iter().flatten() {
            let v = match &f[1] {
                Json::String(x) => x.clone(),
                other => other.to_string(),
            };
            s.push_str(&format!("{}: {}\n", f[0].as_str().unwrap_or(""), v));
        }
    }
    s.push('`');
    s
}
