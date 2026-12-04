//! `system.json` (the single source of truth, law 2) and the manifests it
//! references: `plugin.json`, `theme.json`, `skin.json`, `roles.json`.

use anyhow::{anyhow, bail, Context, Result};
use wprust_data::Table;
use wprust_types::hooks::HookDecl;
use wprust_types::meta::MetaFieldDecl;
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const SYSTEM_SCHEMA: &str = include_str!("../../schemas/system.schema.json");
pub const PLUGIN_SCHEMA: &str = include_str!("../../schemas/plugin.schema.json");
pub const THEME_SCHEMA: &str = include_str!("../../schemas/theme.schema.json");

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemConfig {
    #[serde(rename = "$schema", default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<String>,
    pub wprust: CoreInfo,
    pub constitution: String,
    pub skills_dir: String,
    #[serde(default = "default_knowledge")]
    pub knowledge_dir: String,
    pub site: SiteConfig,
    #[serde(default)]
    pub server: ServerConfig,
    #[serde(default = "default_roles_file")]
    pub roles: String,
    pub currencies: CurrenciesConfig,
    pub data: DataConfig,
    pub theme: String,
    #[serde(default = "default_skin")]
    pub admin_skin: String,
    #[serde(default)]
    pub plugins: Vec<PluginEntry>,
    pub media: MediaConfig,
    pub cron: CronConfig,
    pub cleanup: CleanupConfig,
    pub updates: UpdatesConfig,
    pub mcp: McpConfig,
    #[serde(default)]
    pub mail: MailConfig,
    #[serde(default)]
    pub security: SecurityConfig,
    #[serde(default)]
    pub snapshots: SnapshotsConfig,
    #[serde(default)]
    pub seo: SeoConfig,
    #[serde(default)]
    pub instance: InstanceConfig,
    /// Path of the admin (constitution 25.3); generated at install.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub admin_path: Option<String>,
    /// Listener of the management API (role "api"): localhost or a unix socket only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub management: Option<ManagementConfig>,
    /// The remote instance this one manages (home instance), reached through an SSH tunnel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<RemoteConfig>,
    /// Content types created for this site (admin "Content Types", MCP content_types.save).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub content_types: Vec<ContentTypeDecl>,
    /// Taxonomies created for this site (admin "Taxonomies", MCP taxonomies.save).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub taxonomies: Vec<TaxonomyDecl>,
    /// Agent woken up to fix vulnerabilities in plugins (26.9).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maintenance_agent: Option<MaintenanceAgent>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstanceConfig {
    /// "front", "admin", "api", "mcp"
    #[serde(default = "all_roles")]
    pub roles: Vec<String>,
}
fn all_roles() -> Vec<String> {
    vec!["front".into(), "admin".into(), "mcp".into()]
}
impl Default for InstanceConfig {
    fn default() -> Self {
        InstanceConfig { roles: all_roles() }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManagementConfig {
    pub bind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteConfig {
    /// Management API URL through the tunnel, e.g. http://127.0.0.1:19100
    pub url: String,
    /// Environment variable holding the management key of the remote.
    pub key_env: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Technical SEO settings (constitution 24.10).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SeoConfig {
    #[serde(default)]
    pub url: UrlFormat,
    #[serde(default)]
    pub robots: RobotsConfig,
    /// Query parameter combinations of archives that may be indexed, e.g. [["brand"], ["brand", "color"]].
    #[serde(default)]
    pub indexable_filters: Vec<Vec<String>>,
    /// Query parameters that never make a page a "filtered" duplicate.
    #[serde(default)]
    pub neutral_params: Vec<String>,
    #[serde(default)]
    pub organization: Organization,
    /// Title templates by content type or page kind: {title}, {site}, {tagline}, {page}.
    #[serde(default)]
    pub title_templates: BTreeMap<String, String>,
    /// Paths that are always noindex (cart, account...).
    #[serde(default)]
    pub noindex_paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub twitter_site: Option<String>,
}
impl Default for SeoConfig {
    fn default() -> Self {
        serde_json::from_value(serde_json::json!({})).expect("defaults")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UrlFormat {
    #[serde(default = "yes")]
    pub trailing_slash: bool,
    #[serde(default = "yes")]
    pub lowercase: bool,
}
impl Default for UrlFormat {
    fn default() -> Self {
        UrlFormat { trailing_slash: true, lowercase: true }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RobotsConfig {
    #[serde(default)]
    pub disallow: Vec<String>,
    #[serde(default)]
    pub allow: Vec<String>,
    /// Raw lines appended to robots.txt.
    #[serde(default)]
    pub extra: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Organization {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub logo: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub same_as: Vec<String>,
}

/// Assets of a theme or plugin, served through the core asset pipeline (constitution 24.7).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AssetsDecl {
    #[serde(default)]
    pub styles: Vec<AssetDecl>,
    #[serde(default)]
    pub scripts: Vec<AssetDecl>,
    /// Fonts to preload (woff2 paths inside assets/).
    #[serde(default)]
    pub fonts: Vec<String>,
    /// Themes only: plugins whose own styles are not printed because the theme styles their
    /// markup itself (WooCommerce `woocommerce_enqueue_styles` returning nothing).
    #[serde(default)]
    pub replace_plugin_styles: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AssetDecl {
    pub handle: String,
    /// Path inside the assets/ folder.
    pub src: String,
    /// Template names where the asset is needed ("single", "front-page"...); empty = everywhere.
    #[serde(default)]
    pub pages: Vec<String>,
    /// Scripts: defer by default; "async" or "blocking" on request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media: Option<String>,
}

/// Database snapshots before data-changing actions (constitution 19).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotsConfig {
    #[serde(default = "d_snap_dir")]
    pub dir: String,
    /// Keep at most this many snapshots.
    #[serde(default = "d_snap_keep")]
    pub keep: usize,
    #[serde(default = "d_snap_days")]
    pub keep_days: i64,
}
fn d_snap_dir() -> String {
    "snapshots/".into()
}
fn d_snap_keep() -> usize {
    10
}
fn d_snap_days() -> i64 {
    30
}
impl Default for SnapshotsConfig {
    fn default() -> Self {
        SnapshotsConfig { dir: d_snap_dir(), keep: d_snap_keep(), keep_days: d_snap_days() }
    }
}

/// Section 18 of the constitution.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SecurityConfig {
    /// Hosts plugins (and the core) may call over HTTP(S). "*.example.com" allows subdomains.
    #[serde(default)]
    pub http_allowlist: Vec<String>,
    #[serde(default = "d_max_attempts")]
    pub login_max_attempts: u32,
    #[serde(default = "d_window")]
    pub login_window_minutes: i64,
    #[serde(default = "d_window")]
    pub login_lockout_minutes: i64,
    #[serde(default = "d_rpm")]
    pub routes_per_minute: u32,
    #[serde(default = "d_mcp_rpm")]
    pub mcp_per_minute: u32,
    /// Largest request body outside of media uploads.
    #[serde(default = "d_body")]
    pub max_body_kb: u64,
    #[serde(default = "d_timeout")]
    pub request_timeout_secs: u64,
    #[serde(default = "d_log_keep")]
    pub log_keep_days: i64,
    /// Content-Security-Policy of the admin screens.
    #[serde(default = "d_csp")]
    pub admin_csp: String,
    /// Public outputs allowed to carry sensitive fields, approved by the owner: "plugin:route_or_tool".
    #[serde(default)]
    pub approved_exposures: Vec<String>,
    #[serde(default)]
    pub hsts: bool,
    /// "reviewed" (default): plugins only through the install pipeline; "allow_unreviewed": manual plugins allowed, marked unreviewed.
    #[serde(default = "d_install_policy")]
    pub install_policy: String,
    /// The maintenance agent may apply security fixes without asking (26.8).
    #[serde(default = "d_true")]
    pub auto_patch: bool,
    /// Cron schedule of the vulnerability check (RustSec advisories, upstream commits).
    #[serde(default = "d_vuln_schedule")]
    pub vuln_check_schedule: String,
    /// Cron schedule of the periodic re-review (26.12); empty = off.
    #[serde(default)]
    pub recheck_schedule: String,
    /// Plugins kept switched off by safety decisions (not loaded, rest of the site runs).
    #[serde(default)]
    pub safe_mode: Vec<String>,
    /// What happens when a plugin crosses its declared permissions at runtime: "log" or "disable".
    #[serde(default = "d_on_violation")]
    pub on_violation: String,
}
fn d_install_policy() -> String {
    "reviewed".into()
}
fn d_true() -> bool {
    true
}
fn d_vuln_schedule() -> String {
    "0 4 * * *".into()
}
fn d_on_violation() -> String {
    "log".into()
}
fn d_max_attempts() -> u32 {
    5
}
fn d_window() -> i64 {
    15
}
fn d_rpm() -> u32 {
    120
}
fn d_mcp_rpm() -> u32 {
    300
}
fn d_body() -> u64 {
    1024
}
fn d_timeout() -> u64 {
    30
}
fn d_log_keep() -> i64 {
    90
}
fn d_csp() -> String {
    "default-src 'self'; script-src 'self' 'unsafe-inline' 'unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data:; connect-src 'self'; frame-ancestors 'self'; base-uri 'self'; form-action 'self'".into()
}
impl Default for SecurityConfig {
    fn default() -> Self {
        serde_json::from_value(serde_json::json!({})).expect("defaults")
    }
}

fn default_knowledge() -> String {
    "knowledge/".into()
}
fn default_roles_file() -> String {
    "roles.json".into()
}
fn default_skin() -> String {
    "default".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoreInfo {
    pub version: String,
    pub toolchain: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SiteConfig {
    pub url: String,
    pub languages: Vec<String>,
    pub default_language: String,
    /// Optional mapping language code -> locale of the .mo files ("ru" -> "ru_RU").
    #[serde(default)]
    pub locales: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerConfig {
    #[serde(default = "default_listen")]
    pub listen: String,
}
impl Default for ServerConfig {
    fn default() -> Self {
        ServerConfig { listen: default_listen() }
    }
}
fn default_listen() -> String {
    "127.0.0.1:8260".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CurrenciesConfig {
    pub base: String,
    pub list: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DataConfig {
    pub default_provider: String,
    pub providers: BTreeMap<String, ProviderConfig>,
    /// Content type or plugin id -> provider id (default: `default_provider`).
    #[serde(default)]
    pub routing: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderConfig {
    /// Name of the environment variable holding the DSN (secrets never go into system.json).
    pub dsn_env: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginEntry {
    pub id: String,
    pub source: PluginSource,
    pub version: String,
    pub enabled: bool,
    pub order: i64,
    /// The review report the installed code passed: reviews/<id>@<commit>.md and its sha256.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<ReviewRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReviewRef {
    pub file: String,
    pub sha256: String,
}

/// Who is woken up to fix vulnerabilities (26.9). Endpoint and key come from env variables.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MaintenanceAgent {
    #[serde(rename = "type")]
    pub kind: String,
    pub endpoint_env: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_env: Option<String>,
}

/// What a plugin may do beyond its own data (26.10): checked by the core at runtime.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Permissions {
    /// Hosts the plugin calls through the core HTTP client (also need security.http_allowlist).
    #[serde(default)]
    pub http: Vec<String>,
    /// Kinds of data it reads or changes: content, orders, customers, users, payments, settings.
    #[serde(default)]
    pub data: Vec<String>,
    /// Sends mail through the core.
    #[serde(default)]
    pub mail: bool,
}

impl Permissions {
    /// Permissions that need an explicit "yes" from the owner (26.5 step 4).
    pub fn sensitive(&self) -> Vec<String> {
        let mut v: Vec<String> = self.data.iter().filter(|d| ["orders", "customers", "users", "payments"].contains(&d.as_str())).cloned().collect();
        v.extend(self.http.iter().map(|h| format!("http:{h}")));
        if self.mail {
            v.push("mail".into());
        }
        v
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum PluginSource {
    Local,
    Git {
        url: String,
        rev: String,
        /// Branch watched for new versions (26.13).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        track: Option<String>,
    },
    Marketplace { name: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaConfig {
    pub max_upload_mb: u64,
    pub allowed_types: Vec<String>,
    /// name -> [width, height, crop]
    pub image_sizes: BTreeMap<String, (u32, u32, bool)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub convert_to: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CronConfig {
    pub timezone: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanupConfig {
    pub transients_max_idle_days: i64,
    pub cleaner_schedule: String,
    pub logs_keep_days: i64,
    pub revisions_keep: i64,
    /// MCP journal lifetime; defaults to `logs_keep_days`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mcp_journal_keep_days: Option<i64>,
    /// Session lifetime for the cleaner (expired sessions are removed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sessions_keep_days: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdatesConfig {
    pub auto: bool,
    pub channel: String,
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpConfig {
    pub endpoint: String,
    #[serde(default)]
    pub public_channels: BTreeMap<String, PublicChannel>,
    #[serde(default)]
    pub executor_profiles: BTreeMap<String, ExecutorProfile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PublicChannel {
    pub open: bool,
    pub tools: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutorProfile {
    pub tools: Vec<String>,
    pub max_ttl_hours: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MailConfig {
    /// "log" writes mails to logs/mail.log, "smtp" sends through `smtp` (system SMTP);
    /// otherwise the id of a plugin with the role mail_transport (mailing services).
    #[serde(default = "default_mail")]
    pub transport: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub smtp: Option<SmtpConfig>,
}
impl Default for MailConfig {
    fn default() -> Self {
        MailConfig { transport: default_mail(), from: None, smtp: None }
    }
}

/// System SMTP (constitution 22). The password is never in system.json: only the name of an env variable.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SmtpConfig {
    pub host: String,
    #[serde(default = "default_smtp_port")]
    pub port: u16,
    /// "starttls" (default), "tls" (implicit TLS, port 465) or "none" (only for 127.0.0.1 relays).
    #[serde(default = "default_smtp_security")]
    pub security: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password_env: Option<String>,
    #[serde(default = "default_smtp_timeout")]
    pub timeout_secs: u64,
}
fn default_smtp_port() -> u16 {
    587
}
fn default_smtp_security() -> String {
    "starttls".into()
}
fn default_smtp_timeout() -> u64 {
    20
}
fn default_mail() -> String {
    "log".into()
}

/// Validates a JSON document against one of the embedded schemas.
pub fn validate_schema(schema_src: &str, doc: &Json, what: &str) -> Result<()> {
    let schema: Json = serde_json::from_str(schema_src).context("embedded schema is invalid JSON")?;
    let validator = jsonschema::validator_for(&schema).map_err(|e| anyhow!("schema error: {e}"))?;
    let errors: Vec<String> = validator.iter_errors(doc).map(|e| format!("  - at '{}': {}", e.instance_path(), e)).collect();
    if !errors.is_empty() {
        bail!("{what} does not match its schema:\n{}", errors.join("\n"));
    }
    Ok(())
}

impl SystemConfig {
    pub fn load(root: &Path) -> Result<(SystemConfig, Json)> {
        let path = root.join("system.json");
        let raw = std::fs::read_to_string(&path).with_context(|| format!("cannot read {}", path.display()))?;
        let doc: Json = serde_json::from_str(&raw).with_context(|| format!("{} is not valid JSON", path.display()))?;
        validate_schema(SYSTEM_SCHEMA, &doc, "system.json")?;
        let cfg: SystemConfig = serde_json::from_value(doc.clone()).context("system.json")?;
        cfg.check()?;
        Ok((cfg, doc))
    }

    /// Semantic checks that JSON Schema cannot express.
    pub fn check(&self) -> Result<()> {
        if !self.site.languages.contains(&self.site.default_language) {
            bail!("site.default_language '{}' is not in site.languages", self.site.default_language);
        }
        if !self.currencies.list.contains(&self.currencies.base) {
            bail!("currencies.base '{}' is not in currencies.list", self.currencies.base);
        }
        for c in &self.currencies.list {
            wprust_types::Currency::parse(c).map_err(|e| anyhow!("currencies.list: {e}"))?;
        }
        if !self.data.providers.contains_key(&self.data.default_provider) {
            bail!("data.default_provider '{}' is not configured in data.providers", self.data.default_provider);
        }
        for (k, p) in &self.data.routing {
            if !self.data.providers.contains_key(p) {
                bail!("data.routing.{k} points to unknown provider '{p}'");
            }
        }
        let mut ids = std::collections::HashSet::new();
        for p in &self.plugins {
            if !ids.insert(&p.id) {
                bail!("plugin '{}' is listed twice in system.json", p.id);
            }
        }
        for (name, ch) in &self.mcp.public_channels {
            if ch.tools.is_empty() {
                bail!("mcp.public_channels.{name} has no tools");
            }
        }
        cron::Schedule::try_from(crate::cron::normalize_cron(&self.cleanup.cleaner_schedule).as_str())
            .map_err(|e| anyhow!("cleanup.cleaner_schedule: {e}"))?;
        self.cron.timezone.parse::<chrono_tz::Tz>().map_err(|e| anyhow!("cron.timezone: {e}"))?;
        for r in &self.instance.roles {
            if !["front", "admin", "api", "mcp"].contains(&r.as_str()) {
                bail!("instance.roles: unknown role '{r}' (front, admin, api, mcp)");
            }
        }
        if let Some(p) = &self.admin_path {
            let p = p.trim_matches('/');
            if p.is_empty() || ["admin", "wp-admin", "login", "wp-login.php", "administrator", "dashboard"].contains(&p) || !p.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
                bail!("admin_path '{p}' is not allowed: use a non-obvious word of letters, digits, - or _ (constitution 25.3)");
            }
        }
        if let Some(m) = &self.management {
            let host = m.bind.rsplit_once(':').map(|x| x.0).unwrap_or("");
            if !(host == "127.0.0.1" || host == "[::1]" || host == "localhost" || m.bind.starts_with("unix:")) {
                bail!("management.bind must be on localhost (127.0.0.1:<port>) or a unix socket");
            }
        }
        if self.has_role("api") && self.management.is_none() {
            bail!("instance role 'api' needs management.bind in system.json");
        }
        Ok(())
    }

    /// Writes system.json back (pretty, stable key order of the structs).
    pub fn save(&self, root: &Path) -> Result<()> {
        let v = serde_json::to_value(self)?;
        validate_schema(SYSTEM_SCHEMA, &v, "system.json")?;
        self.check()?;
        let s = serde_json::to_string_pretty(&v)? + "\n";
        let path = root.join("system.json");
        let tmp = root.join("system.json.tmp");
        std::fs::write(&tmp, s)?;
        std::fs::rename(&tmp, &path)?;
        Ok(())
    }

    pub fn enabled_plugins(&self) -> Vec<&PluginEntry> {
        let mut v: Vec<&PluginEntry> = self.plugins.iter().filter(|p| p.enabled).collect();
        v.sort_by_key(|p| p.order);
        v
    }

    pub fn locale_for(&self, lang: &str) -> String {
        if let Some(l) = self.site.locales.get(lang) {
            return l.clone();
        }
        default_locale(lang)
    }

    pub fn has_role(&self, role: &str) -> bool {
        self.instance.roles.iter().any(|r| r == role)
    }

    /// "/<admin_path>" (no trailing slash).
    pub fn admin_base(&self) -> String {
        format!("/{}", self.admin_path.clone().unwrap_or_else(|| "manage-site".into()).trim_matches('/'))
    }

    pub fn multilingual(&self) -> bool {
        self.site.languages.len() > 1
    }
}

pub fn default_locale(lang: &str) -> String {
    match lang {
        "en" => "en_US",
        "ru" => "ru_RU",
        "es" => "es_ES",
        "uk" | "ua" => "uk",
        "pl" => "pl_PL",
        "pt" => "pt_PT",
        "de" => "de_DE",
        "fr" => "fr_FR",
        "it" => "it_IT",
        "kk" | "kz" => "kk",
        other => return other.to_string(),
    }
    .to_string()
}

// ---------------------------------------------------------------------------
// plugin.json
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    /// Compatible core range, e.g. ">=0.1.0 <0.2.0".
    pub wprust: String,
    #[serde(default)]
    pub description: String,
    /// Cargo crate name; defaults to "wprust-plugin-<id>".
    #[serde(default, rename = "crate")]
    pub crate_name: Option<String>,
    #[serde(default)]
    pub requires: Vec<String>,
    #[serde(default)]
    pub roles: Vec<String>,
    /// What the plugin may do outside its own data (26.10).
    #[serde(default)]
    pub permissions: Permissions,
    #[serde(default)]
    pub stages: Vec<StageRef>,
    #[serde(default)]
    pub pipelines: Vec<PipelineDecl>,
    #[serde(default)]
    pub hooks: HooksDecl,
    #[serde(default)]
    pub meta_fields: Vec<MetaFieldDecl>,
    #[serde(default)]
    pub content_types: Vec<ContentTypeDecl>,
    #[serde(default)]
    pub taxonomies: Vec<TaxonomyDecl>,
    #[serde(default)]
    pub settings: Vec<SettingDecl>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings_page: Option<SettingsPageDecl>,
    #[serde(default)]
    pub capabilities: Vec<CapabilityDecl>,
    #[serde(default)]
    pub routes: Vec<RouteDecl>,
    #[serde(default)]
    pub cron: Vec<CronDecl>,
    #[serde(default)]
    pub mcp_tools: Vec<McpToolDecl>,
    #[serde(default)]
    pub template_functions: Vec<String>,
    #[serde(default)]
    pub admin_pages: Vec<AdminPageDecl>,
    #[serde(default)]
    pub tables: Vec<Table>,
    #[serde(default)]
    pub shortcodes: Vec<ShortcodeDecl>,
    #[serde(default)]
    pub assets: AssetsDecl,
    /// REST endpoints under /api/ (constitution 23).
    #[serde(default)]
    pub rest: Vec<RestDecl>,
    #[serde(default)]
    pub retention: BTreeMap<String, String>,
    /// Text domain for .po/.mo files (default: plugin id).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_domain: Option<String>,
    /// Taxonomies created at run time from rows of a plugin table (law 4 is kept by declaring the
    /// pattern): the shop's global attributes "pa_<name>".
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub taxonomy_patterns: Vec<TaxonomyPattern>,
}

/// A family of taxonomies named `<prefix><row name>`, one per row of a plugin table.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaxonomyPattern {
    pub prefix: String,
    /// Plugin table (as declared in `tables`) with one row per taxonomy.
    pub table: String,
    #[serde(default = "pattern_name_col")]
    pub name_column: String,
    #[serde(default = "pattern_label_col")]
    pub label_column: String,
    pub object_types: Vec<String>,
    #[serde(default)]
    pub hierarchical: bool,
    #[serde(default = "yes")]
    pub public: bool,
    #[serde(default)]
    pub show_admin_column: bool,
}
fn pattern_name_col() -> String {
    "name".into()
}
fn pattern_label_col() -> String {
    "label".into()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct StageRef {
    pub pipeline: String,
    pub stage: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PipelineDecl {
    pub id: String,
    pub stages: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload: Option<wprust_types::hooks::PayloadType>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct HooksDecl {
    #[serde(default)]
    pub actions: Vec<String>,
    #[serde(default)]
    pub filters: Vec<String>,
    /// New hooks this plugin defines for others.
    #[serde(default)]
    pub defines: Vec<HookDecl>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ContentTypeDecl {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub singular: Option<String>,
    #[serde(default = "yes")]
    pub public: bool,
    #[serde(default)]
    pub hierarchical: bool,
    #[serde(default = "yes")]
    pub has_archive: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rewrite_slug: Option<String>,
    /// URL of the archive when it differs from the slug of singles (WooCommerce: /shop/ and /product/x/).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive_slug: Option<String>,
    #[serde(default = "default_supports")]
    pub supports: Vec<String>,
    #[serde(default)]
    pub taxonomies: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub menu_icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub menu_position: Option<i32>,
    #[serde(default = "yes")]
    pub show_in_menu: bool,
    /// Data provider id for this type (default: system.json routing / default provider).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
}
fn yes() -> bool {
    true
}
fn default_supports() -> Vec<String> {
    vec!["title".into(), "editor".into(), "excerpt".into(), "thumbnail".into(), "author".into()]
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TaxonomyDecl {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub singular: Option<String>,
    #[serde(default)]
    pub hierarchical: bool,
    pub object_types: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rewrite_slug: Option<String>,
    #[serde(default = "yes")]
    pub public: bool,
    #[serde(default = "yes")]
    pub show_admin_column: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SettingDecl {
    pub group: String,
    pub key: String,
    #[serde(rename = "type")]
    pub ty: wprust_types::meta::ValueType,
    #[serde(default)]
    pub default: Json,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub description: String,
    /// "text" (default), "textarea", "checkbox", "select", "password", "number".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub control: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choices: Option<BTreeMap<String, String>>,
    /// Secret values are never shown back in forms or via MCP.
    #[serde(default)]
    pub secret: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SettingsPageDecl {
    pub id: String,
    pub title: String,
    pub menu_title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(default = "manage_options")]
    pub capability: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<i32>,
    pub sections: Vec<SettingsSectionDecl>,
}
fn manage_options() -> String {
    "manage_options".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SettingsSectionDecl {
    pub title: String,
    #[serde(default)]
    pub description: String,
    /// "group.key" references into `settings`.
    pub fields: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CapabilityDecl {
    pub cap: String,
    pub roles: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RouteDecl {
    pub id: String,
    pub method: String,
    pub path: String,
    /// Required capability, or "public" for open endpoints such as webhooks (security law 2).
    pub capability: String,
    /// JSON Schema of the input (query string for GET, body otherwise). Security law 1.
    #[serde(default = "empty_object_schema")]
    pub input: Json,
    /// Request headers passed to the plugin (lowercase names); nothing else is passed.
    #[serde(default)]
    pub headers: Vec<String>,
    /// Requests per minute per client address (default: security.rate_limits.routes_per_minute).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate_limit: Option<u32>,
    /// Visitor session (shop carts): "start" creates the `bs_visitor` cookie on the first call,
    /// "read" passes it when present. Such routes are checked for same origin (Origin / Referer)
    /// instead of a nonce, for guests and users alike.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visitor: Option<String>,
    /// JSON Schema of a JSON response (security law 12); undeclared fields are cut out.
    /// Non-JSON bodies (webhook "ok", HTML) are limited to 64 KB.
    #[serde(default = "text_output_schema")]
    pub output: Json,
}

pub fn text_output_schema() -> Json {
    serde_json::json!({"type": "string", "maxLength": 65536})
}

pub fn empty_object_schema() -> Json {
    serde_json::json!({"type": "object", "additionalProperties": false, "properties": {}})
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CronDecl {
    pub id: String,
    pub schedule: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retries: Option<u32>,
}

/// A REST endpoint (constitution 23): input and output schemas, capability, rate limit.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RestDecl {
    pub id: String,
    pub method: String,
    /// Starts with "/api/".
    pub path: String,
    pub capability: String,
    #[serde(default = "empty_object_schema")]
    pub input: Json,
    pub output: Json,
    pub rate_limit: u32,
    #[serde(default)]
    pub description: String,
}

/// A shortcode (constitution 8.6).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShortcodeDecl {
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// JSON Schema of the attributes (an object schema; defaults are applied).
    #[serde(default = "empty_object_schema")]
    pub attributes: Json,
    /// Enclosing shortcode: [name]content[/name].
    #[serde(default)]
    pub content: bool,
    /// "text" (escaped by the core, default), "html" (passed through the sanitizer) or "form"
    /// (the sanitizer that also keeps forms and their controls).
    #[serde(default = "text_output")]
    pub output: String,
    /// Capability the viewer needs to see the output (none = everyone).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capability: Option<String>,
    /// Rendered per request with the visitor's context (cart, account, currency): kept out of the
    /// cached content view and expanded when the page is shown.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub request: bool,
}
fn text_output() -> String {
    "text".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpToolDecl {
    pub name: String,
    /// "admin" (admin key only), "executor" (grantable through profiles) or "public".
    pub scope: String,
    /// Capability the tool needs (checked against the admin user for keyed calls).
    pub capability: String,
    /// Read-only tools may appear in public channels; mutating tools never.
    #[serde(default)]
    pub readonly: bool,
    #[serde(default)]
    pub description: String,
    #[serde(default = "empty_object_schema")]
    pub input: Json,
    /// JSON Schema of the result (security law 12); undeclared fields are cut out.
    pub output: Json,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdminPageDecl {
    pub id: String,
    pub title: String,
    pub menu_title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    pub capability: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<i32>,
    /// JSON Schema of the query string and of posted forms.
    #[serde(default = "empty_object_schema")]
    pub input: Json,
}

impl PluginManifest {
    pub fn load(path: &Path) -> Result<PluginManifest> {
        let raw = std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
        let doc: Json = serde_json::from_str(&raw).with_context(|| format!("{} is not valid JSON", path.display()))?;
        validate_schema(PLUGIN_SCHEMA, &doc, &path.display().to_string())?;
        let m: PluginManifest = serde_json::from_value(doc).with_context(|| path.display().to_string())?;
        Ok(m)
    }
    pub fn crate_name(&self) -> String {
        self.crate_name.clone().unwrap_or_else(|| format!("wprust-plugin-{}", self.id))
    }
    pub fn text_domain(&self) -> String {
        self.text_domain.clone().unwrap_or_else(|| self.id.clone())
    }
}

// ---------------------------------------------------------------------------
// theme.json
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ThemeManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub author: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// "classic" (templates) or "block" (layouts from a page builder).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default)]
    pub menus: BTreeMap<String, String>,
    #[serde(default)]
    pub widget_areas: BTreeMap<String, String>,
    #[serde(default)]
    pub supports: Vec<String>,
    #[serde(default)]
    pub customizer: Vec<SettingDecl>,
    #[serde(default)]
    pub meta_fields: Vec<MetaFieldDecl>,
    #[serde(default)]
    pub content_types: Vec<ContentTypeDecl>,
    #[serde(default)]
    pub taxonomies: Vec<TaxonomyDecl>,
    /// Optional Rust part of the theme (constitution 8.4). Same fields as a plugin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rust: Option<ThemeRust>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screenshot: Option<String>,
    #[serde(default)]
    pub assets: AssetsDecl,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ThemeRust {
    #[serde(rename = "crate")]
    pub crate_name: String,
    #[serde(default)]
    pub roles: Vec<String>,
    #[serde(default)]
    pub template_functions: Vec<String>,
    #[serde(default)]
    pub routes: Vec<RouteDecl>,
    #[serde(default)]
    pub hooks: HooksDecl,
    #[serde(default)]
    pub shortcodes: Vec<ShortcodeDecl>,
}

impl ThemeManifest {
    pub fn load(path: &Path) -> Result<ThemeManifest> {
        let raw = std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
        let doc: Json = serde_json::from_str(&raw).with_context(|| format!("{} is not valid JSON", path.display()))?;
        validate_schema(THEME_SCHEMA, &doc, &path.display().to_string())?;
        Ok(serde_json::from_value(doc)?)
    }

    /// The theme as a pseudo plugin manifest, so its Rust part goes through the same loader.
    pub fn as_plugin(&self) -> Option<PluginManifest> {
        let r = self.rust.as_ref()?;
        Some(PluginManifest {
            id: format!("theme-{}", self.id),
            name: format!("{} (theme)", self.name),
            version: self.version.clone(),
            wprust: ">=0.1.0".into(),
            crate_name: Some(r.crate_name.clone()),
            roles: r.roles.clone(),
            template_functions: r.template_functions.clone(),
            routes: r.routes.clone(),
            hooks: r.hooks.clone(),
            shortcodes: r.shortcodes.clone(),
            ..Default::default()
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkinManifest {
    pub id: String,
    pub name: String,
    /// Four swatch colors shown in the profile picker, like WordPress.
    pub colors: Vec<String>,
    #[serde(default)]
    pub icons: BTreeMap<String, String>,
}

/// Paths inside the site root.
#[derive(Debug, Clone)]
pub struct SitePaths {
    pub root: PathBuf,
}

impl SitePaths {
    pub fn new(root: PathBuf) -> Self {
        SitePaths { root }
    }
    pub fn plugin_dir(&self, id: &str) -> PathBuf {
        self.root.join("plugins").join(id)
    }
    pub fn theme_dir(&self, id: &str) -> PathBuf {
        self.root.join("themes").join(id)
    }
    pub fn skins_dir(&self) -> PathBuf {
        self.root.join("admin-skins")
    }
    pub fn uploads(&self) -> PathBuf {
        self.root.join("uploads")
    }
    pub fn logs(&self) -> PathBuf {
        self.root.join("logs")
    }
    pub fn languages(&self) -> PathBuf {
        self.root.join("languages")
    }
    pub fn build_dir(&self) -> PathBuf {
        self.root.join("build")
    }
    pub fn artifact(&self, kind: &str, id: &str) -> PathBuf {
        self.build_dir().join(kind).join(format!("{id}.so"))
    }
}

/// Finds the site root: $WPRUST_ROOT, else the nearest ancestor of the cwd with a system.json.
pub fn find_root() -> PathBuf {
    if let Ok(r) = std::env::var("WPRUST_ROOT") {
        return PathBuf::from(r);
    }
    let mut dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    loop {
        if dir.join("system.json").exists() {
            return dir;
        }
        if !dir.pop() {
            return std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        }
    }
}
