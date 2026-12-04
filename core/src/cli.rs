//! Command line (constitution 13.3). Every command also prints JSON with --json.

use crate::app::{App, StartOptions};
use crate::buildlock::{ArtifactLock, BuildLock, CoreLock, CONTRACTS_VERSION, CORE_VERSION, RUSTC_VERSION};
use crate::config::*;
use anyhow::{anyhow, bail, Context, Result};
use clap::{Parser, Subcommand};
use serde_json::{json, Value as Json};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Parser)]
#[command(name = "wprust", version, about = "WP Rust: an AI-managed CMS")]
pub struct Cli {
    /// Print machine-readable JSON.
    #[arg(long, global = true)]
    pub json: bool,
    /// Site root (default: $WPRUST_ROOT or the nearest folder with system.json).
    #[arg(long, global = true)]
    pub root: Option<PathBuf>,
    #[command(subcommand)]
    pub cmd: Cmd,
}

#[derive(Subcommand)]
pub enum Cmd {
    /// First installation: database, migrations, first user, MCP administrator key.
    Install {
        #[arg(long, default_value = "admin")]
        admin_user: String,
        #[arg(long, default_value = "admin@example.com")]
        admin_email: String,
        /// Generated when omitted (printed once).
        #[arg(long)]
        admin_password: Option<String>,
        #[arg(long, default_value = "WP Rust")]
        title: String,
    },
    /// Checks system.json, build.lock, plugin order, route and hook conflicts.
    Verify {
        /// Also load the plugin libraries and compare them with plugin.json.
        #[arg(long)]
        load: bool,
    },
    /// Security checks, tests, compilation, build.lock, snapshot + migrations, knowledge.
    Build {
        /// Debug profile (faster to compile; for development).
        #[arg(long)]
        debug: bool,
        #[arg(long)]
        skip_tests: bool,
    },
    /// Runs tests of one plugin or of everything.
    Test { plugin: Option<String> },
    /// Plugin tools.
    Plugin {
        #[command(subcommand)]
        cmd: PluginCmd,
    },
    /// Shows the plugin order and the pipelines with their stages.
    Order,
    /// Runs the site (supervisor with graceful restart).
    Serve {
        /// Development mode: templates and CSS are re-read on change.
        #[arg(long)]
        dev: bool,
        /// Internal: run one worker process.
        #[arg(long, hide = true)]
        worker: bool,
    },
    /// MCP administration.
    Mcp {
        #[command(subcommand)]
        cmd: McpCmd,
    },
    /// Regenerates the knowledge library (knowledge/).
    Knowledge,
    /// Lists registered shortcodes with their attributes.
    Shortcodes,
    /// Database snapshots.
    Snapshot {
        #[command(subcommand)]
        cmd: SnapshotCmd,
    },
    /// Runs a scheduler job now.
    Cron { job: String },
    /// Crawls the site and reports SEO problems (constitution 24.9).
    SeoAudit {
        /// Base URL to crawl (default: site.url).
        #[arg(long)]
        url: Option<String>,
        #[arg(long, default_value_t = 300)]
        max_pages: usize,
    },
    /// Issues a new management API key (role "api"); the previous one is revoked. Shown once.
    ManagementKey,
    /// Media library tools.
    Media {
        #[command(subcommand)]
        cmd: MediaCmd,
    },
}

#[derive(Subcommand)]
pub enum MediaCmd {
    /// Generates the image sizes of system.json that images lack (Regenerate Thumbnails).
    Regenerate {
        /// Regenerate every size of every image, not only the missing ones.
        #[arg(long)]
        all: bool,
    },
}

#[derive(Subcommand)]
pub enum PluginCmd {
    /// Creates a plugin skeleton with plugin.json, PLUGIN.md and tests.
    New { id: String },
    /// Runs the build-time security checks on one plugin.
    Check { id: String },
    /// Installs a plugin through the pipeline (26.5): quarantine, checks, review file, owner confirmation, build, rollback.
    Install {
        /// Git URL or a local folder with the sources.
        source: String,
        /// Exact commit (40 hex characters) for git sources.
        #[arg(long)]
        commit: Option<String>,
        /// Branch watched for new versions.
        #[arg(long)]
        track: Option<String>,
        /// The owner explicitly approved the sensitive permissions shown by the previous run.
        #[arg(long)]
        owner_confirmed: bool,
        /// Stage 2 fix applied as a "security hardening" commit before the first build (repeatable).
        #[arg(long)]
        hardening: Vec<std::path::PathBuf>,
        #[arg(long)]
        debug: bool,
    },
    /// Updates an installed plugin (26.13): diff, checks, review, merge with our commits, build, rollback.
    Update {
        id: String,
        #[arg(long)]
        source: Option<String>,
        #[arg(long)]
        commit: Option<String>,
        #[arg(long)]
        owner_confirmed: bool,
        #[arg(long)]
        debug: bool,
    },
    /// Switches a plugin off; its sources move to quarantine/removed/ (nothing is deleted).
    Remove {
        id: String,
        #[arg(long)]
        debug: bool,
    },
    /// Prints the threat model of a plugin (inputs, outputs, data, sensitive permissions).
    ThreatModel { id: String },
    /// Compares the plugin sources with the hashes recorded in build.lock.
    Sources,
    /// Commits the current changes of a plugin as a security commit in its own history (.bsgit).
    Fix {
        id: String,
        /// Must start with "security fix:" or "security hardening".
        #[arg(long)]
        message: String,
    },
}

#[derive(Subcommand)]
pub enum McpCmd {
    /// Issues a new administrator key (the previous one is revoked). Shown once.
    AdminKey,
}

#[derive(Subcommand)]
pub enum SnapshotCmd {
    Create {
        #[arg(default_value = "manual")]
        label: String,
    },
    List,
    Restore { id: String },
}

fn out(json_mode: bool, v: &Json, human: impl FnOnce() -> String) {
    if json_mode {
        println!("{}", serde_json::to_string_pretty(v).unwrap_or_default());
    } else {
        println!("{}", human());
    }
}

pub async fn run(cli: Cli) -> Result<()> {
    let root = cli.root.clone().unwrap_or_else(find_root);
    let root = std::fs::canonicalize(&root).unwrap_or(root);
    let j = cli.json;
    match cli.cmd {
        Cmd::Install { admin_user, admin_email, admin_password, title } => install(&root, j, &admin_user, &admin_email, admin_password, &title).await,
        Cmd::Verify { load } => verify(&root, j, load).await,
        Cmd::Build { debug, skip_tests } => build(&root, j, debug, skip_tests).await,
        Cmd::Test { plugin } => test(&root, j, plugin).await,
        Cmd::Plugin { cmd: PluginCmd::New { id } } => plugin_new(&root, j, &id),
        Cmd::Plugin { cmd: PluginCmd::Check { id } } => {
            let dir = root.join("plugins").join(&id);
            let m = PluginManifest::load(&dir.join("plugin.json"))?;
            security_check(&root, &dir, &m.crate_name(), "plugins")?;
            out(j, &json!({"plugin": id, "security": "ok"}), || format!("{id}: security checks passed"));
            Ok(())
        }
        Cmd::Plugin { cmd: PluginCmd::Install { source, commit, track, owner_confirmed, hardening, debug } } => {
            let opts = crate::lifecycle::PipelineOptions { owner_confirmed, track, debug_build: debug, hardening };
            let r = tokio::task::spawn_blocking(move || crate::lifecycle::install(&root, &source, commit.as_deref(), &opts)).await??;
            out(j, &r, || serde_json::to_string_pretty(&r).unwrap_or_default());
            Ok(())
        }
        Cmd::Plugin { cmd: PluginCmd::Update { id, source, commit, owner_confirmed, debug } } => {
            let opts = crate::lifecycle::PipelineOptions { owner_confirmed, track: None, debug_build: debug, hardening: vec![] };
            let r = tokio::task::spawn_blocking(move || crate::lifecycle::update(&root, &id, source.as_deref(), commit.as_deref(), &opts)).await??;
            out(j, &r, || serde_json::to_string_pretty(&r).unwrap_or_default());
            Ok(())
        }
        Cmd::Plugin { cmd: PluginCmd::Remove { id, debug } } => {
            let r = tokio::task::spawn_blocking(move || crate::lifecycle::remove(&root, &id, debug)).await??;
            out(j, &r, || serde_json::to_string_pretty(&r).unwrap_or_default());
            Ok(())
        }
        Cmd::Plugin { cmd: PluginCmd::ThreatModel { id } } => {
            let (cfg, _) = SystemConfig::load(&root)?;
            let m = PluginManifest::load(&root.join("plugins").join(&id).join("plugin.json"))?;
            let r = crate::lifecycle::threat_model(&m, &cfg);
            out(j, &r, || serde_json::to_string_pretty(&r).unwrap_or_default());
            Ok(())
        }
        Cmd::Plugin { cmd: PluginCmd::Sources } => {
            let (cfg, _) = SystemConfig::load(&root)?;
            let lock = BuildLock::load(&root)?;
            let bad = crate::lifecycle::excluded(&root, &cfg, Some(&lock));
            let r = json!({"checked": lock.plugins.len(), "not_loadable": bad.iter().map(|(id, why)| json!({"plugin": id, "reason": why})).collect::<Vec<_>>()});
            out(j, &r, || {
                if bad.is_empty() {
                    format!("{} plugins: sources match build.lock", lock.plugins.len())
                } else {
                    bad.iter().map(|(id, why)| format!("{id}: {why}")).collect::<Vec<_>>().join("
")
                }
            });
            Ok(())
        }
        Cmd::Plugin { cmd: PluginCmd::Fix { id, message } } => {
            let h = crate::lifecycle::commit_fix(&root, &id, &message)?;
            out(j, &json!({"plugin": id, "commit": h}), || format!("{id}: committed {h}. Now run `wprust build`."));
            Ok(())
        }
        Cmd::Order => order(&root, j),
        Cmd::Serve { dev, worker } => {
            if worker {
                let app = App::start(root, StartOptions { dev, migrate: dev, ..Default::default() }).await?;
                crate::server::run_worker(app).await
            } else {
                supervise(&root, dev).await
            }
        }
        Cmd::Mcp { cmd: McpCmd::AdminKey } => {
            let app = App::start(root, StartOptions { skip_build_check: true, no_plugins: true, ..Default::default() }).await?;
            let key = crate::mcp::issue_admin_key(&app).await?;
            out(j, &json!({"admin_key": key, "endpoint": format!("{}{}", app.site_url(), app.cfg().mcp.endpoint)}), || {
                format!("New MCP administrator key (shown once, the previous key is revoked):\n\n  {key}\n\nEndpoint: {}{}\nHeader:   Authorization: Bearer <key>", app.site_url(), app.cfg().mcp.endpoint)
            });
            Ok(())
        }
        Cmd::Knowledge => {
            let app = match App::start(root.clone(), StartOptions::default()).await {
                Ok(a) => a,
                // Without a valid build the library is generated from the manifests.
                Err(_) => App::start(root, StartOptions { skip_build_check: true, no_plugins: true, ..Default::default() }).await?,
            };
            let files = crate::knowledge::generate(&app)?;
            out(j, &json!({"files": files}), || format!("knowledge/ regenerated: {}", files.join(", ")));
            Ok(())
        }
        Cmd::Shortcodes => {
            let (cfg, _) = SystemConfig::load(&root)?;
            let (manifests, themes) = App::read_manifests(&SitePaths::new(root.clone()), &cfg)?;
            let mut list = crate::shortcodes::declared(&manifests).as_array().cloned().unwrap_or_default();
            for t in &themes {
                if let Some(r) = &t.rust {
                    for s in &r.shortcodes {
                        list.push(json!({"name": s.name, "plugin": format!("theme:{}", t.id), "description": s.description, "attributes": s.attributes, "content": s.content, "output": s.output}));
                    }
                }
            }
            out(j, &Json::Array(list.clone()), || {
                let mut s = String::from("Registered shortcodes:\n");
                for x in &list {
                    let attrs: Vec<String> = x["attributes"]["properties"]
                        .as_object()
                        .map(|p| p.iter().map(|(k, v)| format!("{k}:{}{}", v["type"].as_str().unwrap_or("string"), v.get("default").map(|d| format!("={d}")).unwrap_or_default())).collect())
                        .unwrap_or_default();
                    s.push_str(&format!("  [{}] ({}) {} — {}\n", x["name"].as_str().unwrap_or(""), x["plugin"].as_str().unwrap_or(""), attrs.join(" "), x["description"].as_str().unwrap_or("")));
                }
                s
            });
            Ok(())
        }
        Cmd::Snapshot { cmd } => {
            let _ = dotenvy::from_path(root.join(".env"));
            let (cfg, _) = SystemConfig::load(&root)?;
            let data = crate::db::DataRegistry::connect(&cfg, &root).await?;
            match cmd {
                SnapshotCmd::Create { label } => {
                    let id = crate::snapshots::create(&root, &cfg, &data, &label).await?;
                    out(j, &json!({"snapshot": id}), || format!("snapshot {id} created"));
                }
                SnapshotCmd::List => {
                    let l = crate::snapshots::list(&root, &cfg);
                    out(j, &json!(l), || l.iter().map(|s| format!("{}  {}", s["id"].as_str().unwrap_or(""), s["label"].as_str().unwrap_or(""))).collect::<Vec<_>>().join("\n"));
                }
                SnapshotCmd::Restore { id } => {
                    let r = crate::snapshots::restore(&root, &cfg, &data, &id).await?;
                    out(j, &json!({"result": r}), || r.clone());
                }
            }
            Ok(())
        }
        Cmd::Media { cmd: MediaCmd::Regenerate { all } } => {
            let app = App::start(root, StartOptions::default()).await?;
            let (checked, changed) = crate::media::regenerate(&app, all).await?;
            out(j, &json!({"checked": checked, "changed": changed}), || format!("{checked} images checked, sizes generated for {changed}"));
            Ok(())
        }
        Cmd::SeoAudit { url, max_pages } => {
            let app = App::start(root, StartOptions::default()).await?;
            let r = crate::seo::audit(&app, url.as_deref(), max_pages).await?;
            out(j, &r, || {
                let mut s = format!("SEO audit of {}: {} pages checked, {} sitemap URLs\n", r["base"].as_str().unwrap_or(""), r["pages_checked"], r["sitemap_urls"]);
                if let Some(sum) = r["summary"].as_object() {
                    if sum.is_empty() {
                        s.push_str("No problems found.\n");
                    }
                    for (k, v) in sum {
                        s.push_str(&format!("  {k}: {v}\n"));
                    }
                }
                for i in r["issues"].as_array().cloned().unwrap_or_default().iter().take(200) {
                    s.push_str(&format!("- [{}] {} {}\n", i["issue"].as_str().unwrap_or(""), i["url"].as_str().unwrap_or(""), i["detail"].as_str().unwrap_or("")));
                }
                s
            });
            Ok(())
        }
        Cmd::ManagementKey => {
            let app = App::start(root, StartOptions { skip_build_check: true, no_plugins: true, ..Default::default() }).await?;
            let key = crate::mcp::issue_management_key(&app).await?;
            let bind = app.cfg().management.as_ref().map(|m| m.bind.clone()).unwrap_or_default();
            out(j, &json!({"management_key": key, "bind": bind}), || format!("New management API key (shown once, the previous key is revoked):\n\n  {key}\n\nListener: {bind} (localhost only; reach it through an SSH tunnel)"));
            Ok(())
        }
        Cmd::Cron { job } => {
            let app = App::start(root, StartOptions::default()).await?;
            let r = crate::cron::run_job(&app, &job, 1).await?;
            out(j, &json!({"job": job, "result": r}), || r.clone());
            Ok(())
        }
    }
}

// ---------------------------------------------------------------------------

async fn install(root: &Path, j: bool, user: &str, email: &str, password: Option<String>, title: &str) -> Result<()> {
    let _ = dotenvy::from_path(root.join(".env"));
    let (cfg, _) = SystemConfig::load(root)?;
    let paths = SitePaths::new(root.to_path_buf());
    let (manifests, _) = App::read_manifests(&paths, &cfg)?;
    // The admin path is not "admin": a random word is chosen at installation (constitution 25.3).
    // Always a new one: a system.json copied from another site (or from git) must not bring its path.
    let mut cfg = cfg;
    {
        const WORDS: &[&str] = &["barsik", "murzik", "kompas", "fonar", "parus", "vereten", "lotos", "kedr", "orbita", "zarya"];
        let w = WORDS[(crate::util::random_hex(1).chars().next().and_then(|c| c.to_digit(16)).unwrap_or(0) as usize) % WORDS.len()];
        cfg.admin_path = Some(format!("{w}-{}", &crate::util::random_hex(4)));
        cfg.save(root)?;
    }
    let data = crate::db::DataRegistry::connect(&cfg, root).await?;
    let applied = crate::db::migrate(&data, &manifests).await?;
    let app = App::start(root.to_path_buf(), StartOptions { skip_build_check: true, no_plugins: true, ..Default::default() }).await?;
    let has_users = !app.db().query("SELECT id FROM bs_users LIMIT 1", &[]).await?.is_empty();
    let mut created = Json::Null;
    if !has_users {
        let pw = password.unwrap_or_else(crate::users::generate_password);
        let id = crate::users::create(&app, crate::users::UserInput { login: Some(user.into()), email: Some(email.into()), password: Some(pw.clone()), role: Some("administrator".into()), ..Default::default() }).await?;
        app.settings.set(app.db(), &app.reg, "general", "blogname", &json!(title)).await?;
        app.settings.set(app.db(), &app.reg, "general", "admin_email", &json!(email)).await?;
        // Default content, like a fresh WordPress.
        let u = crate::users::get(&app, id).await?;
        crate::content::save(&app, crate::content::PostInput { ptype: Some("post".into()), status: Some("publish".into()), title: Some("Hello world!".into()), content: Some("Welcome to WP Rust. This is your first post. Edit or delete it, then start writing!".into()), ..Default::default() }, u.as_ref()).await?;
        crate::content::save(
            &app,
            crate::content::PostInput {
                ptype: Some("page".into()),
                status: Some("publish".into()),
                title: Some("Sample Page".into()),
                content: Some("This is an example page. It's different from a blog post because it will stay in one place and will show up in your site navigation (in most themes).".into()),
                ..Default::default()
            },
            u.as_ref(),
        )
        .await?;
        created = json!({"login": user, "email": email, "password": pw});
    }
    let key = crate::mcp::issue_admin_key(&app).await?;
    let mgmt = if app.cfg().has_role("api") { Some(crate::mcp::issue_management_key(&app).await?) } else { None };
    let login = format!("{}{}/login", app.site_url(), app.cfg().admin_base());
    let v = json!({"migrations": applied, "admin_user": created, "mcp_admin_key": key, "management_key": mgmt, "site": app.site_url(), "login": login});
    out(j, &v, || {
        let mut s = format!("WP Rust installed at {}\n", app.site_url());
        if !applied.is_empty() {
            s.push_str(&format!("Migrations: {}\n", applied.join(", ")));
        }
        if let Some(pw) = created.get("password") {
            s.push_str(&format!("\nAdministrator: {user} / {}\n(shown once; change it in Users > Profile)\n", pw.as_str().unwrap_or("")));
        } else {
            s.push_str("\nUsers already exist: no new administrator was created.\n");
        }
        s.push_str(&format!("\nAdmin: {login}\n"));
        s.push_str(&format!("\nMCP administrator key (shown once):\n  {key}\nEndpoint: {}{}\n", app.site_url(), app.cfg().mcp.endpoint));
        if let Some(m) = &mgmt {
            s.push_str(&format!("\nManagement API key (shown once):\n  {m}\nListener: {}\n", app.cfg().management.as_ref().map(|x| x.bind.clone()).unwrap_or_default()));
        }
        s.push_str("\nNext: wprust build && wprust serve\n");
        s
    });
    Ok(())
}

async fn verify(root: &Path, j: bool, load: bool) -> Result<()> {
    let _ = dotenvy::from_path(root.join(".env"));
    let mut checks: Vec<(String, std::result::Result<String, String>)> = Vec::new();
    let cfg = SystemConfig::load(root);
    checks.push(("system.json".into(), cfg.as_ref().map(|_| "valid".to_string()).map_err(|e| format!("{e:#}"))));
    let Ok((cfg, _)) = cfg else { return report(j, checks) };
    let paths = SitePaths::new(root.to_path_buf());
    let man = App::read_manifests(&paths, &cfg);
    checks.push(("manifests".into(), man.as_ref().map(|(m, t)| format!("{} plugins, theme chain {}", m.len(), t.iter().map(|x| x.id.clone()).collect::<Vec<_>>().join(" < "))).map_err(|e| format!("{e:#}"))));
    if let Ok((m, t)) = &man {
        let tp = t.iter().find_map(|x| x.as_plugin());
        let r = crate::order::verify(&cfg, m, tp.as_ref(), &crate::mcp::core_tool_names());
        checks.push(("order".into(), if r.ok() { Ok(format!("consistent{}", if r.warnings.is_empty() { String::new() } else { format!(" (warnings: {})", r.warnings.join("; ")) })) } else { Err(r.errors.join("; ")) }));
    }
    let lock = BuildLock::load(root).and_then(|l| l.verify_core(true).map(|_| l));
    checks.push(("build.lock".into(), lock.as_ref().map(|l| format!("toolchain {}, core {}, {} plugins", l.toolchain, l.core.version, l.plugins.len())).map_err(|e| format!("{e:#}"))));
    if load {
        let r = App::start(root.to_path_buf(), StartOptions { dev: true, ..Default::default() }).await;
        checks.push(("load".into(), r.map(|a| format!("{} plugin libraries loaded and match their plugin.json", a.plugins().list.len())).map_err(|e| format!("{e:#}"))));
    }
    report(j, checks)
}

fn report(j: bool, checks: Vec<(String, std::result::Result<String, String>)>) -> Result<()> {
    let ok = checks.iter().all(|(_, r)| r.is_ok());
    let v = json!({"ok": ok, "checks": checks.iter().map(|(n, r)| match r { Ok(m) => json!({"check": n, "ok": true, "message": m}), Err(e) => json!({"check": n, "ok": false, "message": e}) }).collect::<Vec<_>>()});
    out(j, &v, || checks.iter().map(|(n, r)| match r { Ok(m) => format!("[ok]   {n}: {m}"), Err(e) => format!("[FAIL] {n}: {e}") }).collect::<Vec<_>>().join("\n"));
    if !ok {
        bail!("verification failed");
    }
    Ok(())
}

fn order(root: &Path, j: bool) -> Result<()> {
    let (cfg, _) = SystemConfig::load(root)?;
    let (m, t) = App::read_manifests(&SitePaths::new(root.to_path_buf()), &cfg)?;
    let tp = t.iter().find_map(|x| x.as_plugin());
    let r = crate::order::verify(&cfg, &m, tp.as_ref(), &crate::mcp::core_tool_names());
    out(j, &serde_json::to_value(&r)?, || {
        let mut s = String::from("Plugin order:\n");
        for p in &r.plugins {
            s.push_str(&format!("  {:>4}  {} {}{}\n", p.order, p.id, p.version, if p.requires.is_empty() { String::new() } else { format!(" (requires {})", p.requires.join(", ")) }));
        }
        if let Some(tp) = &tp {
            s.push_str(&format!("  last  {} (Rust part of the theme)\n", tp.id));
        }
        s.push_str("\nPipelines:\n");
        for (id, stages) in &r.pipelines {
            s.push_str(&format!("  {id}: {}\n", stages.iter().map(|st| if st.handlers.len() > 1 { format!("{}[{}]", st.stage, st.handlers[1..].join(",")) } else { st.stage.clone() }).collect::<Vec<_>>().join(" -> ")));
        }
        for e in &r.errors {
            s.push_str(&format!("\nERROR: {e}"));
        }
        for w in &r.warnings {
            s.push_str(&format!("\nwarning: {w}"));
        }
        s
    });
    if !r.ok() {
        bail!("the order is inconsistent");
    }
    Ok(())
}

fn cargo(root: &Path, args: &[&str]) -> Result<(bool, String)> {
    let o = Command::new("cargo").args(args).current_dir(root).output().context("cargo is not available (build needs the Rust toolchain of rust-toolchain.toml)")?;
    Ok((o.status.success(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))))
}

/// Law 7 + security law 7: forbid(unsafe_code), clippy disallowed APIs, cargo-deny.
/// The crate root really carries #![forbid(unsafe_code)]: a code line among the inner
/// attributes at the top, not text in a comment or a string.
pub fn has_forbid_unsafe(src: &str) -> bool {
    for line in src.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with("//") {
            continue;
        }
        if t.starts_with("#![") {
            let compact: String = t.chars().filter(|c| !c.is_whitespace()).collect();
            if compact.starts_with("#![forbid(") && compact.contains("unsafe_code") {
                return true;
            }
            continue;
        }
        // The first item ends the crate-level attributes.
        return false;
    }
    false
}

pub fn security_check(root: &Path, crate_dir: &Path, crate_name: &str, kind: &str) -> Result<()> {
    let lib = crate_dir.join("src").join("lib.rs");
    let src = std::fs::read_to_string(&lib).with_context(|| format!("{} not found", lib.display()))?;
    if !has_forbid_unsafe(&src) {
        bail!("{crate_name}: src/lib.rs must start with #![forbid(unsafe_code)] (security law 7)");
    }
    // Direct std::fs / std::net / std::process / SQL drivers are refused by clippy
    // (rules in <kind>/clippy.toml), unsafe by the compiler.
    let (ok, text) = cargo(
        root,
        &["clippy", "-q", "-p", crate_name, "--", "-D", "clippy::disallowed_methods", "-D", "clippy::disallowed_types", "-D", "clippy::disallowed_macros"],
    )?;
    if !ok {
        bail!("{crate_name}: security lint failed (direct file/network/process/SQL access or unsafe code):\n{}", tail(&text, 60));
    }
    let deny_src = root.join(kind).join("deny.toml");
    if deny_src.exists() {
        // The checked crate itself joins the allowlist of its kind.
        let text = std::fs::read_to_string(&deny_src)?;
        let text = text.replacen("allow = [\n", &format!("allow = [\n  {{ name = \"{crate_name}\" }},\n"), 1);
        std::fs::create_dir_all(root.join("build"))?;
        let deny_cfg = root.join("build").join(format!("deny-{crate_name}.toml"));
        std::fs::write(&deny_cfg, text)?;
        let manifest = crate_dir.join("Cargo.toml");
        let (ok, text) = cargo(
            root,
            &["deny", "--manifest-path", &manifest.to_string_lossy(), "--exclude-dev", "--config", &deny_cfg.to_string_lossy(), "check", "bans", "sources", "licenses", "advisories"],
        )?;
        if !ok {
            bail!("{crate_name}: cargo-deny failed (crate allowlist, licenses or known vulnerabilities):\n{}", tail(&text, 60));
        }
    }
    Ok(())
}

fn tail(s: &str, n: usize) -> String {
    let lines: Vec<&str> = s.lines().collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

pub fn run_plugin_tests(root: &Path, m: &PluginManifest) -> Result<(bool, String)> {
    cargo(root, &["test", "-q", "-p", &m.crate_name()])
}

async fn test(root: &Path, j: bool, plugin: Option<String>) -> Result<()> {
    let (ok, text) = match &plugin {
        Some(id) => {
            let m = PluginManifest::load(&root.join("plugins").join(id).join("plugin.json"))?;
            run_plugin_tests(root, &m)?
        }
        None => cargo(root, &["test", "-q", "--workspace"])?,
    };
    out(j, &json!({"ok": ok, "output": text}), || text.clone());
    if !ok {
        bail!("tests failed");
    }
    Ok(())
}

fn artifact_of(target: &Path, crate_name: &str) -> PathBuf {
    target.join(format!("lib{}.so", crate_name.replace('-', "_")))
}

async fn build(root: &Path, j: bool, debug: bool, skip_tests: bool) -> Result<()> {
    let _ = dotenvy::from_path(root.join(".env"));
    let mut log: Vec<String> = Vec::new();
    let (cfg, _) = SystemConfig::load(root)?;
    let paths = SitePaths::new(root.to_path_buf());
    let (manifests, themes) = App::read_manifests(&paths, &cfg)?;
    let tp = themes.iter().find_map(|t| t.as_plugin());
    let r = crate::order::verify(&cfg, &manifests, tp.as_ref(), &crate::mcp::core_tool_names());
    if !r.ok() {
        bail!("the plugin order in system.json is inconsistent:\n  - {}", r.errors.join("\n  - "));
    }
    log.push("order: consistent".into());
    crate::themes::check_theme(&paths, &themes)?;
    log.push(format!("theme {}: SEO check passed (head(), footer_scripts(), html lang)", cfg.theme));
    for m in &manifests {
        if let PluginSource::Git { url, rev, .. } = &cfg.plugins.iter().find(|p| p.id == m.id).map(|p| p.source.clone()).unwrap_or(PluginSource::Local) {
            log.push(format!("{}: git source {url}@{rev} (checked out in plugins/{})", m.id, m.id));
        }
    }
    // 1. Security checks (plugins, theme Rust part, providers).
    for m in &manifests {
        security_check(root, &paths.plugin_dir(&m.id), &m.crate_name(), "plugins")?;
        log.push(format!("{}: security checks passed", m.id));
    }
    let theme_owner = themes.iter().find(|t| t.rust.is_some()).cloned();
    if let Some(t) = &theme_owner {
        let rust = t.rust.as_ref().expect("rust part");
        security_check(root, &paths.theme_dir(&t.id), &rust.crate_name, "themes")?;
        log.push(format!("theme {}: security checks passed", t.id));
    }
    for p in ["mariadb", "sqlite"] {
        let dir = root.join("providers").join(p);
        if dir.exists() {
            security_check(root, &dir, &format!("wprust-provider-{p}"), "providers")?;
        }
    }
    log.push("providers: security checks passed".into());
    // 2. Tests: a plugin is not connected without passing tests (law 7).
    if !skip_tests {
        for m in &manifests {
            let (ok, text) = run_plugin_tests(root, m)?;
            if !ok {
                bail!("tests of plugin '{}' failed; the build stops:\n{}", m.id, tail(&text, 60));
            }
            log.push(format!("{}: tests passed", m.id));
        }
        let (ok, text) = cargo(root, &["test", "-q", "-p", "wprust", "--lib"])?;
        if !ok {
            bail!("core contract tests failed:\n{}", tail(&text, 60));
        }
        log.push("core: tests passed".into());
    }
    // 3. Compile everything with the pinned toolchain.
    let mut args = vec!["build", "-q", "-p", "wprust"];
    let mut names: Vec<String> = manifests.iter().map(|m| m.crate_name()).collect();
    if let Some(t) = &theme_owner {
        names.push(t.rust.as_ref().map(|r| r.crate_name.clone()).unwrap_or_default());
    }
    for n in &names {
        args.push("-p");
        args.push(n);
    }
    if !debug {
        args.push("--release");
    }
    let (ok, text) = cargo(root, &args)?;
    if !ok {
        bail!("compilation failed:\n{}", tail(&text, 80));
    }
    log.push(format!("compiled ({} profile)", if debug { "debug" } else { "release" }));
    let target_dir = std::env::var("CARGO_TARGET_DIR").map(PathBuf::from).unwrap_or_else(|_| root.join("target")).join(if debug { "debug" } else { "release" });
    std::fs::create_dir_all(paths.build_dir().join("plugins"))?;
    std::fs::create_dir_all(paths.build_dir().join("themes"))?;
    let mut lock = BuildLock {
        generated: crate::util::now(),
        toolchain: RUSTC_VERSION.into(),
        core: CoreLock { version: CORE_VERSION.into(), sha256: None },
        contracts: CONTRACTS_VERSION.into(),
        profile: if debug { "debug".into() } else { "release".into() },
        plugins: Default::default(),
        themes: Default::default(),
        migrations: vec![],
    };
    for m in &manifests {
        let src = artifact_of(&target_dir, &m.crate_name());
        let dst = paths.artifact("plugins", &m.id);
        copy_atomic(&src, &dst)?;
        lock.plugins.insert(
            m.id.clone(),
            ArtifactLock {
                version: m.version.clone(),
                artifact: format!("build/plugins/{}.so", m.id),
                sha256: crate::util::sha256_file(&dst)?,
                manifest_sha256: crate::util::sha256_file(&paths.plugin_dir(&m.id).join("plugin.json"))?,
                tree_sha256: Some(crate::lifecycle::tree_hash(&paths.plugin_dir(&m.id))?),
                review: cfg.plugins.iter().find(|p| p.id == m.id).and_then(|p| p.review.as_ref().map(|r| r.file.clone())),
            },
        );
    }
    if let Some(t) = &theme_owner {
        let src = artifact_of(&target_dir, &t.rust.as_ref().map(|r| r.crate_name.clone()).unwrap_or_default());
        let dst = paths.artifact("themes", &t.id);
        copy_atomic(&src, &dst)?;
        lock.themes.insert(
            t.id.clone(),
            ArtifactLock {
                version: t.version.clone(),
                artifact: format!("build/themes/{}.so", t.id),
                sha256: crate::util::sha256_file(&dst)?,
                manifest_sha256: crate::util::sha256_file(&paths.theme_dir(&t.id).join("theme.json"))?,
                tree_sha256: Some(crate::lifecycle::tree_hash(&paths.theme_dir(&t.id))?),
                review: None,
            },
        );
    }
    let core_bin = target_dir.join("wprust");
    if !debug {
        copy_atomic(&core_bin, &root.join("wprust"))?;
        lock.core.sha256 = Some(crate::util::sha256_file(&root.join("wprust"))?);
    }
    // 4. Snapshot before migrations (data is rolled back through snapshots), then migrate.
    let data = crate::db::DataRegistry::connect(&cfg, root).await?;
    let mut pending = Vec::new();
    for db in data.all() {
        pending.extend(crate::db::pending(db, &manifests).await?);
    }
    if !pending.is_empty() {
        let has_tables = !data.default().query(data.default().dialect().list_tables_sql(), &[]).await?.is_empty();
        if has_tables {
            let id = crate::snapshots::create(root, &cfg, &data, "before-migrations").await?;
            log.push(format!("snapshot {id} taken before migrations"));
        }
    }
    lock.migrations = crate::db::migrate(&data, &manifests).await?;
    lock.save(root)?;
    log.push("build.lock written".into());
    // 5. Contract check and knowledge library with the freshly built binary.
    let bin = if debug { core_bin } else { root.join("wprust") };
    let o = Command::new(&bin).args(["verify", "--load"]).current_dir(root).output()?;
    if !o.status.success() {
        bail!("the built plugins do not pass the load check:\n{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    }
    log.push("load check: every plugin registers exactly what its plugin.json declares".into());
    let o = Command::new(&bin).arg("knowledge").current_dir(root).output()?;
    log.push(if o.status.success() { "knowledge/ regenerated".into() } else { format!("knowledge generation failed: {}", String::from_utf8_lossy(&o.stderr)) });
    out(j, &json!({"ok": true, "steps": log}), || log.join("\n"));
    Ok(())
}

fn copy_atomic(src: &Path, dst: &Path) -> Result<()> {
    let tmp = dst.with_extension("tmp");
    std::fs::copy(src, &tmp).with_context(|| format!("cannot copy {} -> {}", src.display(), tmp.display()))?;
    std::fs::rename(&tmp, dst)?;
    Ok(())
}

fn plugin_new(root: &Path, j: bool, id: &str) -> Result<()> {
    if !id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') || id.is_empty() {
        bail!("plugin id must be lowercase letters, digits and dashes");
    }
    let dir = root.join("plugins").join(id);
    if dir.exists() {
        bail!("plugins/{id} already exists");
    }
    std::fs::create_dir_all(dir.join("src"))?;
    std::fs::create_dir_all(dir.join("tests"))?;
    let crate_name = format!("wprust-plugin-{id}");
    let lib = crate_name.replace('-', "_");
    std::fs::write(
        dir.join("Cargo.toml"),
        format!("[package]\nname = \"{crate_name}\"\nversion = \"0.1.0\"\nedition.workspace = true\nlicense.workspace = true\n\n[lib]\ncrate-type = [\"cdylib\", \"rlib\"]\n\n[dependencies]\nwprust-sdk = {{ path = \"../../crates/wprust-sdk\" }}\nserde_json = \"1\"\n"),
    )?;
    std::fs::write(
        dir.join("plugin.json"),
        serde_json::to_string_pretty(&json!({
            "$schema": "../../schemas/plugin.schema.json",
            "id": id, "name": id, "version": "0.1.0", "wprust": format!(">={CORE_VERSION} <0.2.0"),
            "description": "", "requires": [], "roles": ["hooks"],
            "hooks": {"actions": [], "filters": ["the_title"]}
        }))? + "\n",
    )?;
    std::fs::write(
        dir.join("PLUGIN.md"),
        format!("# {id}\n\n## Task\n\nWhat problem the plugin solves, in plain words.\n\n## Entities\n\n## Scenarios\n\n## Roles and stages\n\n- `hooks`: filter `the_title`.\n\n## How to derive another plugin from this one\n\n"),
    )?;
    std::fs::write(
        dir.join("src").join("lib.rs"),
        format!("//! {id}: describe the plugin here.\n#![forbid(unsafe_code)]\n\nuse wprust_sdk::prelude::*;\n\n#[derive(Default)]\npub struct Plugin;\n\nimpl wprust_sdk::Plugin for Plugin {{\n    fn register(&mut self, r: &mut Registrar, _host: &Host) -> PResult<()> {{\n        r.filter(\"the_title\", |_host, value, _args| Ok(value));\n        Ok(())\n    }}\n}}\n\nwprust_sdk::export_plugin!(Plugin);\n"),
    )?;
    std::fs::write(
        dir.join("tests").join("plugin.rs"),
        format!("use wprust_sdk::{{build_runtime, json, Host}};\n\n#[test]\nfn title_filter_keeps_the_title() {{\n    let rt = build_runtime({lib}::Plugin, Host::mock(|_, _| Ok(json!(null)))).unwrap();\n    assert_eq!(rt.dispatch(\"filter\", &json!({{\"hook\": \"the_title\", \"value\": \"Hi\"}})).unwrap(), json!(\"Hi\"));\n}}\n"),
    )?;
    // Register the crate in the workspace.
    let ws = root.join("Cargo.toml");
    let text = std::fs::read_to_string(&ws)?;
    let entry = format!("  \"plugins/{id}\",\n");
    if !text.contains(&entry) {
        let new = text.replacen("members = [\n", &format!("members = [\n{entry}"), 1);
        std::fs::write(&ws, new)?;
    }
    out(j, &json!({"created": format!("plugins/{id}"), "crate": crate_name}), || {
        format!("Created plugins/{id} (crate {crate_name}).\nNext: describe it in PLUGIN.md, declare everything in plugin.json, write tests, then add it to system.json and run `wprust build`.")
    });
    Ok(())
}

/// `wprust serve`: keeps one worker running; on build/restart.request starts
/// a new worker, waits until it answers, then stops the old one (zero downtime
/// thanks to SO_REUSEPORT).
async fn supervise(root: &Path, dev: bool) -> Result<()> {
    let exe = std::env::current_exe()?;
    let (cfg, _) = SystemConfig::load(root)?;
    let listen = cfg.server.listen.clone();
    let health = format!("http://{}/health", listen.replace("0.0.0.0", "127.0.0.1"));
    let flag = root.join("build").join("restart.request");
    let spawn = || -> Result<std::process::Child> {
        let mut c = Command::new(&exe);
        c.arg("serve").arg("--worker").current_dir(root);
        if dev {
            c.arg("--dev");
        }
        c.spawn().map_err(|e| anyhow!("cannot start a worker: {e}"))
    };
    let mut child = spawn()?;
    println!("WP Rust supervisor: worker pid {}", child.id());
    // No connection reuse: a kept-alive connection would always reach the old worker.
    let client = reqwest::Client::builder().timeout(std::time::Duration::from_secs(2)).pool_max_idle_per_host(0).build()?;
    let mut last_flag = std::fs::metadata(&flag).and_then(|m| m.modified()).ok();
    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {
                terminate(&mut child);
                return Ok(());
            }
            _ = tokio::time::sleep(std::time::Duration::from_secs(1)) => {}
        }
        if let Ok(Some(status)) = child.try_wait() {
            eprintln!("worker exited ({status}); restarting in 2 s");
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            child = spawn()?;
            continue;
        }
        let now_flag = std::fs::metadata(&flag).and_then(|m| m.modified()).ok();
        if now_flag.is_some() && now_flag != last_flag {
            last_flag = now_flag;
            println!("restart requested: starting a new worker");
            let mut fresh = spawn()?;
            let mut ready = false;
            for _ in 0..60 {
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                if let Ok(Some(_)) = fresh.try_wait() {
                    break;
                }
                let pid = fresh.id().to_string();
                let answer = match client.get(&health).send().await { Ok(r) => r.text().await.unwrap_or_default(), Err(_) => String::new() };
                // Old and new workers share the port; only an answer from the new pid counts.
                if answer.trim() == format!("ok {pid}") {
                    ready = true;
                    break;
                }
            }
            if ready {
                terminate(&mut child);
                child = fresh;
                println!("graceful restart done: worker pid {}", child.id());
            } else {
                eprintln!("the new worker did not become ready; keeping the old one (rollback)");
                terminate(&mut fresh);
            }
        }
    }
}

fn terminate(c: &mut std::process::Child) {
    #[cfg(unix)]
    unsafe {
        libc::kill(c.id() as i32, libc::SIGTERM);
    }
    #[cfg(not(unix))]
    let _ = c.kill();
    let _ = c.wait();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forbid_unsafe_must_be_real_code() {
        assert!(has_forbid_unsafe("//! doc\n#![forbid(unsafe_code)]\n\nuse x;"));
        assert!(has_forbid_unsafe("#![forbid( unsafe_code , missing_docs )]\nfn a(){}"));
        assert!(!has_forbid_unsafe("//! must start with #![forbid(unsafe_code)]\nuse x;"));
        assert!(!has_forbid_unsafe("use x;\n#![forbid(unsafe_code)]"));
        assert!(!has_forbid_unsafe("const S: &str = \"#![forbid(unsafe_code)]\";"));
    }
}
