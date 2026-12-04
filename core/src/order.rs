//! Verification of the load order written in system.json (law 3) and of the
//! declarations of plugins: dependencies, pipeline stages, hooks, roles,
//! route / tool / template-function conflicts. Any error = no start.

use crate::buildlock::{version_matches, CORE_VERSION};
use crate::config::*;
use crate::registry::{core_hooks, core_pipelines};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};

/// Path prefixes owned by the core router.
/// The admin path (system.json admin_path) is checked separately.
pub const CORE_PREFIXES: &[&str] =
    &["/mcp", "/uploads", "/bs-assets", "/theme-assets", "/plugin-assets", "/health", "/feed", "/robots.txt", "/sitemap.xml", "/api"];

/// Template functions provided by the core (constitution 8.3).
pub const CORE_TEMPLATE_FUNCTIONS: &[&str] = &[
    "query", "post", "term", "terms", "menu", "widgets", "option", "meta", "t", "money", "price", "url", "asset", "user",
    "site", "pagination", "body_class", "head", "footer", "footer_scripts", "breadcrumbs", "breadcrumb_items", "thumbnail", "date", "shortcode",
];

#[derive(Debug, Clone, Serialize, Default)]
pub struct OrderReport {
    pub plugins: Vec<PluginOrderInfo>,
    pub pipelines: BTreeMap<String, Vec<StageInfo>>,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PluginOrderInfo {
    pub id: String,
    pub order: i64,
    pub version: String,
    pub requires: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StageInfo {
    pub stage: String,
    /// "core" first, then plugins in load order.
    pub handlers: Vec<String>,
}

impl OrderReport {
    pub fn ok(&self) -> bool {
        self.errors.is_empty()
    }
}

/// `plugins` are the manifests of the enabled plugins in system.json order;
/// `theme_plugin` is the Rust part of the active theme, if any (loaded last).
pub fn verify(cfg: &SystemConfig, plugins: &[PluginManifest], theme_plugin: Option<&PluginManifest>, core_tools: &[String]) -> OrderReport {
    let mut r = OrderReport::default();
    let entries = cfg.enabled_plugins();

    // Orders must be unique: the order is decided at build time, never guessed.
    let mut seen_orders: HashMap<i64, &str> = HashMap::new();
    for e in &entries {
        if let Some(other) = seen_orders.insert(e.order, &e.id) {
            r.errors.push(format!("plugins '{other}' and '{}' have the same order {}; the order must be explicit", e.id, e.order));
        }
    }

    let mut position: HashMap<&str, usize> = HashMap::new();
    for (i, m) in plugins.iter().enumerate() {
        position.insert(m.id.as_str(), i);
    }

    let mut pipelines: BTreeMap<String, (Vec<String>, String)> = BTreeMap::new();
    for (id, st) in core_pipelines() {
        pipelines.insert(id.into(), (st.iter().map(|s| s.to_string()).collect(), "core".into()));
    }
    let mut hooks: HashMap<String, String> = core_hooks().into_iter().map(|h| (h.name, "core".into())).collect();
    let mut routes: Vec<(String, String, String)> = Vec::new();
    let mut tools: HashMap<String, String> = core_tools.iter().map(|t| (t.clone(), "core".into())).collect();
    let mut tpl: HashMap<String, String> = CORE_TEMPLATE_FUNCTIONS.iter().map(|t| (t.to_string(), "core".into())).collect();
    let mut admin_pages: HashMap<String, String> = HashMap::new();
    let mut shortcodes: HashMap<String, String> = HashMap::new();
    let mut stage_handlers: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();

    let all: Vec<&PluginManifest> = plugins.iter().chain(theme_plugin).collect();
    for (i, m) in all.iter().enumerate() {
        let is_theme = theme_plugin.map(|t| t.id == m.id).unwrap_or(false);
        if !is_theme {
            let entry = entries.iter().find(|e| e.id == m.id);
            match entry {
                Some(e) if e.version != m.version => r.errors.push(format!(
                    "plugin '{}': system.json says version {} but plugin.json says {}",
                    m.id, e.version, m.version
                )),
                None => r.errors.push(format!("plugin '{}' is not enabled in system.json", m.id)),
                _ => {}
            }
            if !version_matches(&m.wprust, CORE_VERSION) {
                r.errors.push(format!("plugin '{}' requires core '{}' but this is {CORE_VERSION}", m.id, m.wprust));
            }
            r.plugins.push(PluginOrderInfo {
                id: m.id.clone(),
                order: entry.map(|e| e.order).unwrap_or(0),
                version: m.version.clone(),
                requires: m.requires.clone(),
            });
        }

        // Dependencies must be enabled and loaded earlier.
        for dep in &m.requires {
            match position.get(dep.as_str()) {
                None => r.errors.push(format!("plugin '{}' requires '{dep}', which is not enabled", m.id)),
                Some(&j) if j >= i => r.errors.push(format!(
                    "plugin '{}' requires '{dep}', which comes later in the order; give '{dep}' a smaller order",
                    m.id
                )),
                _ => {}
            }
        }
        let visible = |owner: &str| owner == "core" || owner == m.id || m.requires.iter().any(|d| d == owner);

        // Roles must cover what is declared.
        let need = |role: &str, used: bool, r: &mut OrderReport| {
            let has = m.roles.iter().any(|x| x == role);
            if used && !has {
                r.errors.push(format!("plugin '{}' declares {role} items but not the role '{role}'", m.id));
            }
            if !used && has && !matches!(role, "telegram_bot" | "page_builder" | "builder_element" | "data_provider" | "mail_transport" | "cache_backend" | "schema_provider") {
                r.warnings.push(format!("plugin '{}' has role '{role}' but declares nothing for it", m.id));
            }
        };
        let price_used = m.stages.iter().any(|s| s.pipeline == "price");
        let other_used = m.stages.iter().any(|s| s.pipeline != "price");
        need("price_stage", price_used, &mut r);
        if other_used && !m.roles.iter().any(|x| x == "pipeline_stage") {
            r.errors.push(format!("plugin '{}' uses non-price stages but lacks the role 'pipeline_stage'", m.id));
        }
        need("hooks", !m.hooks.actions.is_empty() || !m.hooks.filters.is_empty(), &mut r);
        need("routes", !m.routes.is_empty(), &mut r);
        need("cron_job", !m.cron.is_empty(), &mut r);
        need("mcp_tools", !m.mcp_tools.is_empty(), &mut r);
        need("template_functions", !m.template_functions.is_empty(), &mut r);
        need("admin_page", !m.admin_pages.is_empty(), &mut r);
        need("settings_page", m.settings_page.is_some(), &mut r);
        need("content_type", !m.content_types.is_empty(), &mut r);
        need("taxonomy", !m.taxonomies.is_empty(), &mut r);
        need("meta_fields", !m.meta_fields.is_empty(), &mut r);
        need("tables", !m.tables.is_empty(), &mut r);
        need("shortcode", !m.shortcodes.is_empty(), &mut r);
        need("rest_endpoint", !m.rest.is_empty(), &mut r);
        for rs in &m.rest {
            if !rs.path.starts_with("/api/") {
                r.errors.push(format!("REST endpoint {} of '{}' must live under /api/", rs.id, m.id));
            }
            if rs.capability.trim().is_empty() {
                r.errors.push(format!("REST endpoint {} of '{}' declares no capability", rs.id, m.id));
            }
        }
        for sc in &m.shortcodes {
            if let Some(owner) = shortcodes.insert(sc.name.clone(), m.id.clone()) {
                r.errors.push(format!("shortcode [{}] of '{}' is already registered by '{owner}'", sc.name, m.id));
            }
            if !["text", "html", "form"].contains(&sc.output.as_str()) {
                r.errors.push(format!("shortcode [{}] of '{}' has unknown output '{}'", sc.name, m.id, sc.output));
            }
        }
        for rt in &m.routes {
            if rt.capability.trim().is_empty() {
                r.errors.push(format!("route {} of '{}' declares no capability", rt.id, m.id));
            }
        }
        // Security law 12: no legal holes in outputs.
        for rt in &m.routes {
            check_exposure(&mut r, cfg, &m.id, &rt.id, rt.capability == "public", &rt.output);
        }
        for rs in &m.rest {
            check_exposure(&mut r, cfg, &m.id, &rs.id, rs.capability == "public", &rs.output);
        }
        for t in &m.mcp_tools {
            check_exposure(&mut r, cfg, &m.id, &t.name, t.scope == "public", &t.output);
        }
        for t in &m.mcp_tools {
            if t.capability.trim().is_empty() {
                r.errors.push(format!("MCP tool {} of '{}' declares no capability", t.name, m.id));
            }
            if t.scope == "public" && !t.readonly {
                r.errors.push(format!("MCP tool {} of '{}' is public but not readonly", t.name, m.id));
            }
        }

        // Pipelines this plugin defines become visible from here on.
        for p in &m.pipelines {
            if let Some((_, owner)) = pipelines.get(&p.id) {
                r.errors.push(format!("pipeline '{}' of '{}' is already defined by '{owner}'", p.id, m.id));
            } else {
                pipelines.insert(p.id.clone(), (p.stages.clone(), m.id.clone()));
            }
        }
        for s in &m.stages {
            match pipelines.get(&s.pipeline) {
                None => r.errors.push(format!("plugin '{}' uses unknown pipeline '{}'", m.id, s.pipeline)),
                Some((stages, owner)) => {
                    if !visible(owner) {
                        r.errors.push(format!(
                            "plugin '{}' uses pipeline '{}' of '{owner}' without requiring '{owner}'",
                            m.id, s.pipeline
                        ));
                    } else if !stages.contains(&s.stage) {
                        r.errors.push(format!(
                            "plugin '{}' uses stage '{}' that pipeline '{}' does not have (stages: {})",
                            m.id,
                            s.stage,
                            s.pipeline,
                            stages.join(" -> ")
                        ));
                    } else {
                        stage_handlers.entry((s.pipeline.clone(), s.stage.clone())).or_default().push(m.id.clone());
                    }
                }
            }
        }

        // Hooks: defined ones become visible; subscribed ones must exist.
        for h in &m.hooks.defines {
            if let Some(owner) = hooks.get(&h.name) {
                r.errors.push(format!("hook '{}' of '{}' is already defined by '{owner}'", h.name, m.id));
            } else {
                hooks.insert(h.name.clone(), m.id.clone());
            }
        }
        for h in m.hooks.actions.iter().chain(m.hooks.filters.iter()) {
            match hooks.get(h) {
                None => r.errors.push(format!("plugin '{}' subscribes to unknown hook '{h}'", m.id)),
                Some(owner) if !visible(owner) => {
                    r.errors.push(format!("plugin '{}' subscribes to hook '{h}' of '{owner}' without requiring it", m.id))
                }
                _ => {}
            }
        }
        let core_kinds: HashMap<String, wprust_types::hooks::HookKind> =
            core_hooks().into_iter().map(|h| (h.name, h.kind)).collect();
        for h in &m.hooks.actions {
            if core_kinds.get(h) == Some(&wprust_types::hooks::HookKind::Filter) {
                r.errors.push(format!("plugin '{}' lists filter '{h}' under actions", m.id));
            }
        }
        for h in &m.hooks.filters {
            if core_kinds.get(h) == Some(&wprust_types::hooks::HookKind::Action) {
                r.errors.push(format!("plugin '{}' lists action '{h}' under filters", m.id));
            }
        }

        // Exclusive names.
        let admin = cfg.admin_base();
        for rt in &m.routes {
            if rt.path == admin || rt.path.starts_with(&format!("{admin}/")) {
                r.errors.push(format!("route {} {} of '{}' collides with the admin path", rt.method, rt.path, m.id));
            }
            if CORE_PREFIXES.iter().any(|p| rt.path == *p || rt.path.starts_with(&format!("{p}/"))) {
                r.errors.push(format!("route {} {} of '{}' collides with a core route", rt.method, rt.path, m.id));
            }
            routes.push((rt.method.clone(), rt.path.clone(), m.id.clone()));
        }
        for t in &m.mcp_tools {
            if let Some(owner) = tools.insert(t.name.clone(), m.id.clone()) {
                r.errors.push(format!("MCP tool '{}' of '{}' is already registered by '{owner}'", t.name, m.id));
            }
        }
        for f in &m.template_functions {
            if let Some(owner) = tpl.insert(f.clone(), m.id.clone()) {
                r.errors.push(format!("template function '{f}' of '{}' is already provided by '{owner}'", m.id));
            }
        }
        for a in &m.admin_pages {
            if let Some(owner) = admin_pages.insert(a.id.clone(), m.id.clone()) {
                r.errors.push(format!("admin page '{}' of '{}' is already registered by '{owner}'", a.id, m.id));
            }
        }
        if let Some(sp) = &m.settings_page {
            if let Some(owner) = admin_pages.insert(sp.id.clone(), m.id.clone()) {
                r.errors.push(format!("admin page '{}' of '{}' is already registered by '{owner}'", sp.id, m.id));
            }
        }
        let mut table_names = HashSet::new();
        for t in &m.tables {
            if !table_names.insert(&t.name) {
                r.errors.push(format!("plugin '{}' declares table '{}' twice", m.id, t.name));
            }
        }
    }

    // Route conflicts between plugins (and the theme).
    let mut router: HashMap<String, matchit::Router<String>> = HashMap::new();
    for (method, path, owner) in &routes {
        let rt = router.entry(method.clone()).or_default();
        if let Err(e) = rt.insert(path.clone(), owner.clone()) {
            r.errors.push(format!("route {method} {path} of '{owner}' conflicts: {e}"));
        }
    }

    for (id, (stages, _)) in &pipelines {
        let infos = stages
            .iter()
            .map(|s| {
                let mut h = vec!["core".to_string()];
                h.extend(stage_handlers.get(&(id.clone(), s.clone())).cloned().unwrap_or_default());
                StageInfo { stage: s.clone(), handlers: h }
            })
            .collect();
        r.pipelines.insert(id.clone(), infos);
    }
    for ((p, s), hs) in &stage_handlers {
        if p == "price" && s == "currency_conversion" && hs.len() > 1 {
            r.warnings.push(format!("several plugins convert currency: {}", hs.join(", ")));
        }
    }
    r
}

/// Field names that carry personal or commercial data.
pub const SENSITIVE_NAMES: &[&str] = &[
    "email", "phone", "tel", "address", "street", "city", "zip", "postcode", "first_name", "last_name", "full_name", "customer", "client",
    "order", "orders", "total", "amount", "payment", "card", "iban", "token", "secret", "password", "pass", "key", "api_key", "session",
    "ip", "birthday", "passport", "telegram_id", "chat_id", "user_id", "username", "login",
];

fn is_sensitive_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    SENSITIVE_NAMES.iter().any(|s| n == *s || n.ends_with(&format!("_{s}")) || n.starts_with(&format!("{s}_")))
}

/// Problems found in an output schema.
#[derive(Default, Debug)]
pub struct OutputScan {
    /// Personal or commercial fields (may be approved by the owner).
    pub sensitive: Vec<String>,
    /// Lists without maxItems.
    pub unbounded: Vec<String>,
    /// Shapes the core cannot enforce (never approvable).
    pub structure: Vec<String>,
}

/// Walks an output schema: sensitive fields, unbounded lists, unenforceable shapes.
pub fn scan_output(schema: &serde_json::Value, path: &str, r: &mut OutputScan) {
    if schema.get("x-sensitive").and_then(|v| v.as_bool()).unwrap_or(false) {
        r.sensitive.push(if path.is_empty() { "(root)".into() } else { path.to_string() });
    }
    if let Some(props) = schema.get("properties").and_then(|p| p.as_object()) {
        for (k, v) in props {
            let p = if path.is_empty() { k.clone() } else { format!("{path}.{k}") };
            if is_sensitive_name(k) && !v.get("x-sensitive").map(|x| x == &serde_json::Value::Bool(false)).unwrap_or(false) {
                r.sensitive.push(p.clone());
            }
            scan_output(v, &p, r);
        }
    }
    if schema.get("type").and_then(|t| t.as_str()) == Some("array") || schema.get("items").is_some() {
        if schema.get("maxItems").is_none() {
            r.unbounded.push(if path.is_empty() { "(root)".into() } else { path.to_string() });
        }
        if let Some(items) = schema.get("items") {
            scan_output(items, &format!("{path}[]"), r);
        }
    }
    let here = if path.is_empty() { "(root)" } else { path };
    // An object lets unknown fields out when additionalProperties is true or a schema.
    if schema.get("additionalProperties").map(|a| a.is_object() || a == &serde_json::Value::Bool(true)).unwrap_or(false) || schema.get("patternProperties").is_some() {
        r.structure.push(format!("{here} (open object: any field may leak)"));
    }
    // The core cuts undeclared fields only on plain `"type": "object"` nodes; references and
    // combinators would let a plugin hide fields from this check, so public outputs must not use them.
    for k in ["$ref", "$defs", "definitions", "anyOf", "oneOf", "allOf", "not", "if", "then", "else", "dependentSchemas"] {
        if schema.get(k).is_some() {
            r.structure.push(format!("{here} (uses '{k}': write the output schema inline, without references or combinators)"));
        }
    }
    if schema.get("type").and_then(|t| t.as_str()) == Some("object") && schema.get("properties").is_none() && schema.get("additionalProperties") != Some(&serde_json::Value::Bool(false)) {
        r.structure.push(format!("{here} (object without declared properties: everything inside would be returned)"));
    }
    if schema.get("properties").is_some() && schema.get("type").and_then(|t| t.as_str()) != Some("object") {
        r.structure.push(format!("{here} (has properties but no \"type\": \"object\": undeclared fields would not be cut)"));
    }
}

fn check_exposure(r: &mut OrderReport, cfg: &SystemConfig, plugin: &str, id: &str, public: bool, output: &serde_json::Value) {
    if !public {
        return;
    }
    let mut scan = OutputScan::default();
    scan_output(output, "", &mut scan);
    let (sensitive, unbounded) = (scan.sensitive, scan.unbounded);
    let key = format!("{plugin}:{id}");
    if !scan.structure.is_empty() {
        r.errors.push(format!("public output {key} cannot be enforced by the core: {} (security law 12)", scan.structure.join(", ")));
    }
    if !sensitive.is_empty() && !cfg.security.approved_exposures.contains(&key) {
        r.errors.push(format!(
            "public output {key} returns sensitive fields ({}); approve in security.approved_exposures of system.json or protect it with a capability (security law 12)",
            sensitive.join(", ")
        ));
    }
    if !unbounded.is_empty() {
        r.errors.push(format!("public output {key} has lists without maxItems ({}): the whole database could be pulled through it (security law 12)", unbounded.join(", ")));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg_with(plugins: Vec<(&str, i64)>) -> SystemConfig {
        let mut v: serde_json::Value = serde_json::from_str(include_str!("../../system.json")).unwrap();
        v["plugins"] = serde_json::Value::Array(
            plugins
                .iter()
                .map(|(id, o)| serde_json::json!({"id": id, "source": {"type": "local"}, "version": "0.1.0", "enabled": true, "order": o}))
                .collect(),
        );
        serde_json::from_value(v).unwrap()
    }
    fn man(id: &str) -> PluginManifest {
        PluginManifest { id: id.into(), name: id.into(), version: "0.1.0".into(), wprust: ">=0.1.0 <0.2.0".into(), ..Default::default() }
    }

    #[test]
    fn dependency_must_come_first() {
        let cfg = cfg_with(vec![("a", 10), ("b", 20)]);
        let mut a = man("a");
        a.requires = vec!["b".into()];
        let r = verify(&cfg, &[a, man("b")], None, &[]);
        assert!(r.errors.iter().any(|e| e.contains("comes later")), "{:?}", r.errors);
    }

    #[test]
    fn unknown_stage_is_rejected() {
        let cfg = cfg_with(vec![("a", 10)]);
        let mut a = man("a");
        a.roles = vec!["price_stage".into()];
        a.stages = vec![StageRef { pipeline: "price".into(), stage: "discounts".into() }];
        let r = verify(&cfg, &[a], None, &[]);
        assert!(r.errors.iter().any(|e| e.contains("does not have")), "{:?}", r.errors);
    }

    #[test]
    fn missing_role_and_route_conflict() {
        let cfg = cfg_with(vec![("a", 10), ("b", 20)]);
        let mut a = man("a");
        a.routes = vec![RouteDecl { id: "x".into(), method: "GET".into(), path: "/shop/{id}".into(), capability: "public".into(), input: empty_object_schema(), headers: vec![], rate_limit: None, visitor: None, output: crate::config::text_output_schema() }];
        let mut b = man("b");
        b.roles = vec!["routes".into()];
        b.routes = vec![RouteDecl { id: "y".into(), method: "GET".into(), path: "/shop/{slug}".into(), capability: "public".into(), input: empty_object_schema(), headers: vec![], rate_limit: None, visitor: None, output: crate::config::text_output_schema() }];
        let r = verify(&cfg, &[a, b], None, &[]);
        assert!(r.errors.iter().any(|e| e.contains("not the role 'routes'")), "{:?}", r.errors);
        assert!(r.errors.iter().any(|e| e.contains("conflicts")), "{:?}", r.errors);
    }

    #[test]
    fn legal_hole_is_rejected() {
        let mut cfg = cfg_with(vec![("a", 10)]);
        let mut a = man("a");
        a.roles = vec!["rest_endpoint".into()];
        a.rest = vec![RestDecl {
            id: "orders".into(),
            method: "GET".into(),
            path: "/api/a/orders".into(),
            capability: "public".into(),
            input: empty_object_schema(),
            output: serde_json::json!({"type": "array", "items": {"type": "object", "properties": {"id": {"type": "integer"}, "email": {"type": "string"}, "total": {"type": "string"}}}}),
            rate_limit: 10,
            description: String::new(),
        }];
        let r = verify(&cfg, std::slice::from_ref(&a), None, &[]);
        assert!(r.errors.iter().any(|e| e.contains("sensitive fields")), "{:?}", r.errors);
        assert!(r.errors.iter().any(|e| e.contains("maxItems")), "{:?}", r.errors);
        cfg.security.approved_exposures = vec!["a:orders".into()];
        let r = verify(&cfg, std::slice::from_ref(&a), None, &[]);
        assert!(!r.errors.iter().any(|e| e.contains("sensitive fields")), "{:?}", r.errors);
    }

    #[test]
    fn hidden_output_shapes_are_rejected() {
        let cfg = cfg_with(vec![("a", 10)]);
        let mut a = man("a");
        a.roles = vec!["rest_endpoint".into()];
        let mk = |output: serde_json::Value| RestDecl {
            id: "list".into(),
            method: "GET".into(),
            path: "/api/a/list".into(),
            capability: "public".into(),
            input: empty_object_schema(),
            output,
            rate_limit: 10,
            description: String::new(),
        };
        // A reference hides the order fields from the scan.
        a.rest = vec![mk(serde_json::json!({"$ref": "#/$defs/x", "$defs": {"x": {"type": "object", "properties": {"email": {"type": "string"}}}}}))];
        let r = verify(&cfg, std::slice::from_ref(&a), None, &[]);
        assert!(r.errors.iter().any(|e| e.contains("cannot be enforced") && e.contains("$ref")), "{:?}", r.errors);
        // additionalProperties as a schema lets any field out.
        a.rest = vec![mk(serde_json::json!({"type": "object", "additionalProperties": {"type": "string"}}))];
        let r = verify(&cfg, std::slice::from_ref(&a), None, &[]);
        assert!(r.errors.iter().any(|e| e.contains("open object")), "{:?}", r.errors);
        // A free-form object returns everything.
        a.rest = vec![mk(serde_json::json!({"type": "object", "properties": {"data": {"type": "object"}}}))];
        let r = verify(&cfg, std::slice::from_ref(&a), None, &[]);
        assert!(r.errors.iter().any(|e| e.contains("object without declared properties")), "{:?}", r.errors);
        // Properties without type: object would not be cut.
        a.rest = vec![mk(serde_json::json!({"properties": {"title": {"type": "string"}}}))];
        let r = verify(&cfg, std::slice::from_ref(&a), None, &[]);
        assert!(r.errors.iter().any(|e| e.contains("no \"type\": \"object\"")), "{:?}", r.errors);
        // A plain closed schema passes.
        a.rest = vec![mk(serde_json::json!({"type": "object", "additionalProperties": false, "properties": {"title": {"type": "string"}}}))];
        let r = verify(&cfg, std::slice::from_ref(&a), None, &[]);
        assert!(!r.errors.iter().any(|e| e.contains("public output")), "{:?}", r.errors);
    }

    #[test]
    fn same_order_is_rejected() {
        let cfg = cfg_with(vec![("a", 10), ("b", 10)]);
        let r = verify(&cfg, &[man("a"), man("b")], None, &[]);
        assert!(r.errors.iter().any(|e| e.contains("same order")));
    }
}
