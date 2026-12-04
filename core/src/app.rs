//! The application: everything the core knows after start.
//!
//! Start sequence (constitution 7.1): read and validate system.json ->
//! verify build.lock -> read manifests of the enabled plugins and the theme
//! -> verify the order -> connect data providers -> check migrations ->
//! build registries -> load settings, translations, roles -> load plugin
//! libraries and compare what they register with their plugin.json.

use crate::buildlock::BuildLock;
use crate::config::*;
use crate::db::DataRegistry;
use crate::i18n::I18n;
use crate::order::OrderReport;
use crate::plugins::PluginSet;
use crate::registry::Registry;
use crate::settings::Settings;
use crate::themes::ThemeEngine;
use crate::users::Roles;
use anyhow::{anyhow, bail, Context, Result};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock, RwLock};

pub struct App {
    pub paths: SitePaths,
    pub dev: bool,
    cfg: RwLock<Arc<SystemConfig>>,
    pub manifests: Vec<PluginManifest>,
    /// Active theme chain: child first, then its parents.
    pub themes: Vec<ThemeManifest>,
    pub reg: Registry,
    pub data: DataRegistry,
    pub roles: RwLock<Roles>,
    pub settings: Settings,
    pub i18n: I18n,
    pub plugins: OnceLock<PluginSet>,
    pub theme: ThemeEngine,
    pub rt: tokio::runtime::Handle,
    pub http: reqwest::Client,
    pub secret: String,
    pub order: OrderReport,
    pub started: String,
}

#[derive(Debug, Clone, Default)]
pub struct StartOptions {
    pub dev: bool,
    /// Skip build.lock and artifact checks (used by `install`, `build`, `verify` and tests).
    pub skip_build_check: bool,
    /// Do not load plugin libraries (CLI commands that only need the data layer).
    pub no_plugins: bool,
    /// Apply pending migrations instead of refusing to start.
    pub migrate: bool,
}

pub type AppRef = Arc<App>;

impl App {
    pub fn cfg(&self) -> Arc<SystemConfig> {
        self.cfg.read().map(|c| c.clone()).unwrap_or_else(|e| e.into_inner().clone())
    }

    /// Replaces system.json on disk and in memory (validated first).
    pub fn update_cfg(&self, f: impl FnOnce(&mut SystemConfig) -> Result<()>) -> Result<Arc<SystemConfig>> {
        let mut c = (*self.cfg()).clone();
        f(&mut c)?;
        c.save(&self.paths.root)?;
        let arc = Arc::new(c);
        if let Ok(mut w) = self.cfg.write() {
            *w = arc.clone();
        }
        Ok(arc)
    }

    pub fn db(&self) -> &crate::db::Db {
        self.data.default()
    }

    pub fn plugins(&self) -> &PluginSet {
        static EMPTY: OnceLock<PluginSet> = OnceLock::new();
        self.plugins.get().unwrap_or_else(|| EMPTY.get_or_init(PluginSet::empty))
    }

    pub fn site_url(&self) -> String {
        self.cfg().site.url.trim_end_matches('/').to_string()
    }

    /// Reads the manifests referenced by system.json (nothing else is looked up, law 2).
    pub fn read_manifests(paths: &SitePaths, cfg: &SystemConfig) -> Result<(Vec<PluginManifest>, Vec<ThemeManifest>)> {
        let mut manifests = Vec::new();
        for e in cfg.enabled_plugins() {
            let p = paths.plugin_dir(&e.id).join("plugin.json");
            let m = PluginManifest::load(&p).with_context(|| format!("plugin '{}'", e.id))?;
            if m.id != e.id {
                bail!("{} declares id '{}' but system.json lists it as '{}'", p.display(), m.id, e.id);
            }
            manifests.push(m);
        }
        let mut themes = Vec::new();
        let mut next = Some(cfg.theme.clone());
        while let Some(id) = next {
            if themes.iter().any(|t: &ThemeManifest| t.id == id) {
                bail!("theme '{id}' has a parent loop");
            }
            let t = ThemeManifest::load(&paths.theme_dir(&id).join("theme.json")).with_context(|| format!("theme '{id}'"))?;
            next = t.parent.clone();
            themes.push(t);
            if themes.len() > 5 {
                bail!("theme parent chain is too deep");
            }
        }
        Ok((manifests, themes))
    }

    pub async fn start(root: PathBuf, opts: StartOptions) -> Result<AppRef> {
        let _ = dotenvy::from_path(root.join(".env"));
        let paths = SitePaths::new(root.clone());
        let (cfg, _) = SystemConfig::load(&root)?;
        let lock = if opts.skip_build_check {
            None
        } else {
            let l = BuildLock::load(&root)?;
            l.verify_core(opts.dev)?;
            Some(l)
        };
        let (mut manifests, themes) = Self::read_manifests(&paths, &cfg)?;
        // Safe mode and changed sources (26.6, 26.8): such plugins are not loaded, the site runs without them;
        // plugins that require them are left out as well.
        let mut skipped = crate::lifecycle::excluded(&root, &cfg, lock.as_ref());
        loop {
            let before = skipped.len();
            for m in &manifests {
                if !skipped.iter().any(|(id, _)| id == &m.id) {
                    if let Some(dep) = m.requires.iter().find(|r| skipped.iter().any(|(id, _)| id == *r)) {
                        skipped.push((m.id.clone(), format!("requires '{dep}' which is not loaded")));
                    }
                }
            }
            if skipped.len() == before {
                break;
            }
        }
        manifests.retain(|m| !skipped.iter().any(|(id, _)| id == &m.id));
        let theme_plugin = themes.iter().find_map(|t| t.as_plugin());
        let order = crate::order::verify(&cfg, &manifests, theme_plugin.as_ref(), &crate::mcp::core_tool_names());
        if !order.ok() {
            bail!("the plugin order in system.json is inconsistent:\n  - {}", order.errors.join("\n  - "));
        }
        if let Some(lock) = &lock {
            verify_artifacts(&paths, lock, &manifests, &themes, theme_plugin.as_ref(), &skipped)?;
        }

        let data = DataRegistry::connect(&cfg, &root).await?;
        for db in data.all() {
            let pend = crate::db::pending(db, &manifests).await?;
            if !pend.is_empty() {
                if opts.migrate {
                    crate::db::migrate(&data, &manifests).await?;
                    break;
                }
                bail!(
                    "database '{}' has pending migrations ({}). Run `wprust build` (or `wprust install` on a new site).",
                    db.id(),
                    pend.join(", ")
                );
            }
        }

        let patterns = pattern_taxonomies(&data, &manifests).await;
        let reg = Registry::build_site(&manifests, &themes.iter().rev().cloned().collect::<Vec<_>>(), &cfg.content_types, &cfg.taxonomies, &patterns)?;
        let roles = Roles::load(&root.join(&cfg.roles), &reg.extra_caps)?;
        let settings = Settings::load(data.default(), &reg).await?;
        let mut domains: Vec<(String, PathBuf)> = Vec::new();
        for m in &manifests {
            domains.push((m.text_domain(), paths.plugin_dir(&m.id).join("languages")));
        }
        for t in &themes {
            domains.push((t.id.clone(), paths.theme_dir(&t.id).join("languages")));
        }
        let mut locales: Vec<String> = cfg.site.languages.iter().map(|l| cfg.locale_for(l)).collect();
        // Admin users may pick any locale available in languages/ (like the WordPress profile).
        for l in I18n::available_locales(&paths.languages()) {
            if !locales.contains(&l) {
                locales.push(l);
            }
        }
        let i18n = I18n::load(&paths.languages(), &domains, &locales);
        let secret = crate::settings::ensure_secret(data.default()).await?;
        let theme = ThemeEngine::new(&paths, &themes, &manifests.iter().map(|m| m.id.clone()).collect::<Vec<_>>(), opts.dev);
        let http = reqwest::Client::builder()
            .user_agent(concat!("WPRust/", env!("CARGO_PKG_VERSION")))
            .timeout(std::time::Duration::from_secs(60))
            .build()?;

        let app = Arc::new(App {
            paths,
            dev: opts.dev,
            cfg: RwLock::new(Arc::new(cfg)),
            manifests,
            themes,
            reg,
            data,
            roles: RwLock::new(roles),
            settings,
            i18n,
            plugins: OnceLock::new(),
            theme,
            rt: tokio::runtime::Handle::current(),
            http,
            secret,
            order,
            started: crate::util::now(),
        });

        for (id, why) in &skipped {
            crate::security::event(&app, "plugin_not_loaded", "-", None, &format!("{id}: {why}"));
            app.log("error", "core", &format!("plugin '{id}' is not loaded: {why}"));
        }
        if !opts.no_plugins {
            let set = PluginSet::load(&app, theme_plugin.as_ref()).await?;
            app.plugins.set(set).map_err(|_| anyhow!("plugins already loaded"))?;
            crate::hooks::do_action(&app, "init", &serde_json::json!({"started": app.started})).await?;
        }
        Ok(app)
    }

    pub fn log(&self, level: &str, source: &str, message: &str) {
        match level {
            "error" => tracing::error!(target: "wprust", "[{source}] {message}"),
            "warn" => tracing::warn!(target: "wprust", "[{source}] {message}"),
            _ => tracing::info!(target: "wprust", "[{source}] {message}"),
        }
        let db = self.db().clone();
        let (l, s, m) = (level.to_string(), source.to_string(), message.chars().take(4000).collect::<String>());
        self.rt.spawn(async move {
            let _ = db
                .execute(
                    "INSERT INTO bs_log (ts, level, source, message) VALUES (?, ?, ?, ?)",
                    &[wprust_data::SqlValue::DateTime(crate::util::now()), l.into(), s.into(), m.into()],
                )
                .await;
        });
    }

    /// Runs async work from synchronous code (template functions, plugin host calls).
    /// When the current thread is already inside the runtime (a nested call from
    /// a plugin, a template rendered from a request), the future runs on a short
    /// scoped helper thread, because a runtime cannot be re-entered.
    pub fn block_on<F>(&self, f: F) -> F::Output
    where
        F: std::future::Future + Send,
        F::Output: Send,
    {
        if tokio::runtime::Handle::try_current().is_err() {
            return self.rt.block_on(f);
        }
        let rt = self.rt.clone();
        std::thread::scope(|s| s.spawn(move || rt.block_on(f)).join()).unwrap_or_else(|_| panic!("block_on helper thread panicked"))
    }
}

/// Taxonomies of plugin taxonomy patterns: one per row of the declared table (missing table = none yet).
async fn pattern_taxonomies(data: &DataRegistry, manifests: &[PluginManifest]) -> Vec<(crate::config::TaxonomyDecl, String)> {
    let ident = |s: &str| !s.is_empty() && s.len() <= 41 && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    let mut out = Vec::new();
    for m in manifests {
        for p in &m.taxonomy_patterns {
            if !ident(&p.table) || !ident(&p.name_column) || !ident(&p.label_column) {
                continue;
            }
            let db = data.default();
            let d = db.dialect();
            let sql = format!("SELECT {} AS n, {} AS l FROM {}", d.quote(&p.name_column), d.quote(&p.label_column), d.quote(&crate::db::plugin_table_name(&m.id, &p.table)));
            let Ok(rows) = db.query(&sql, &[]).await else { continue };
            for r in rows {
                let name = r.str("n");
                let id = format!("{}{name}", p.prefix);
                if name.is_empty() || id.len() > 32 || !ident(&name) {
                    continue;
                }
                let label = r.str("l");
                out.push((
                    crate::config::TaxonomyDecl {
                        id: id.clone(),
                        label: label.clone(),
                        singular: Some(label),
                        hierarchical: p.hierarchical,
                        object_types: p.object_types.clone(),
                        rewrite_slug: Some(id.replace('_', "-")),
                        public: p.public,
                        show_admin_column: p.show_admin_column,
                    },
                    m.id.clone(),
                ));
            }
        }
    }
    out
}

fn verify_artifacts(
    paths: &SitePaths,
    lock: &BuildLock,
    manifests: &[PluginManifest],
    themes: &[ThemeManifest],
    theme_plugin: Option<&PluginManifest>,
    skipped: &[(String, String)],
) -> Result<()> {
    let enabled: Vec<&str> = manifests.iter().map(|m| m.id.as_str()).collect();
    for id in lock.plugins.keys() {
        if !enabled.contains(&id.as_str()) && !skipped.iter().any(|(s, _)| s == id) {
            bail!("build.lock contains plugin '{id}' which is not enabled any more. Rebuild: `wprust build`.");
        }
    }
    for m in manifests {
        let l = lock
            .plugins
            .get(&m.id)
            .ok_or_else(|| anyhow!("plugin '{}' is enabled but not in build.lock. Rebuild: `wprust build`.", m.id))?;
        check_artifact(paths, l, &m.id, &m.version, &paths.plugin_dir(&m.id).join("plugin.json"))?;
    }
    if let Some(tp) = theme_plugin {
        let tid = &themes[0].id;
        // The Rust part may belong to a parent theme; find which one declares it.
        let owner = themes.iter().find(|t| t.rust.is_some()).map(|t| t.id.clone()).unwrap_or(tid.clone());
        let l = lock
            .themes
            .get(&owner)
            .ok_or_else(|| anyhow!("theme '{owner}' has a Rust part that is not in build.lock. Rebuild: `wprust build`."))?;
        check_artifact(paths, l, &tp.id, &tp.version, &paths.theme_dir(&owner).join("theme.json"))?;
    }
    Ok(())
}

fn check_artifact(paths: &SitePaths, l: &crate::buildlock::ArtifactLock, id: &str, version: &str, manifest: &std::path::Path) -> Result<()> {
    if l.version != version {
        bail!("'{id}' is version {version} but build.lock has {}. Rebuild: `wprust build`.", l.version);
    }
    let art = paths.root.join(&l.artifact);
    let h = crate::util::sha256_file(&art).map_err(|e| anyhow!("artifact of '{id}' ({}) is missing: {e}. Rebuild.", art.display()))?;
    if h != l.sha256 {
        bail!("artifact of '{id}' differs from build.lock (hash mismatch). Rebuild: `wprust build`.");
    }
    let mh = crate::util::sha256_file(manifest)?;
    if mh != l.manifest_sha256 {
        bail!("manifest of '{id}' changed after the build. Rebuild: `wprust build`.");
    }
    Ok(())
}
