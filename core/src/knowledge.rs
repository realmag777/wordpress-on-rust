//! Knowledge library (constitution 20): generated from what is actually
//! registered in this composition, at every build and by `wprust knowledge`.
//! Agents read it right after the constitution.

use crate::app::App;
use anyhow::Result;
use serde_json::{json, Value as Json};
use std::fmt::Write as _;

/// Contracts of plugin roles (what the core expects from each).
pub fn role_contracts() -> Vec<(&'static str, &'static str)> {
    vec![
        ("hooks", "Subscribes to actions/filters listed in plugin.json `hooks`; filters return a value of the declared payload type."),
        ("price_stage", "Handles stages of the `price` pipeline (`stages`); receives and returns a PriceContext; the price stays in the base currency until currency_conversion."),
        ("pipeline_stage", "Handles stages of `request`, `content_save` or plugin pipelines; receives and returns a JSON document."),
        ("routes", "Front routes (`routes`): declared capability, input schema, allowed headers; the plugin gets validated input, never the raw request."),
        ("rest_endpoint", "REST endpoints under /api/ (`rest`): input and output schemas, capability, rate limit; output not matching the schema is not sent."),
        ("admin_page", "Admin screens (`admin_pages`) rendered inside the WordPress-like admin; capability and input schema declared."),
        ("settings_page", "A settings screen built by the core from `settings_page` (typed settings, no code needed)."),
        ("cron_job", "Scheduler jobs (`cron`) with cron schedules; retries and run log by the core."),
        ("mcp_tools", "MCP tools (`mcp_tools`): scope admin/executor/public, capability, readonly flag, input schema."),
        ("content_type", "Content types (`content_types`), shown in the admin automatically."),
        ("taxonomy", "Taxonomies (`taxonomies`)."),
        ("meta_fields", "Typed meta fields (`meta_fields`): every value in the column of its type."),
        ("template_functions", "Functions callable from theme templates; return data (escaped) or {\"html\": ...} (sanitized)."),
        ("shortcode", "Shortcodes (`shortcodes`) with an attribute schema, text or html output."),
        ("tables", "Own tables (`tables`) accessed through the structured table API only (no SQL)."),
        ("cache_backend", "Replaces the in-memory object cache store (reserved: the draft uses memory)."),
        ("mail_transport", "Delivers mails from the core queue (`mail.transport` in system.json names the plugin)."),
        ("telegram_bot", "Talks to Telegram through the core HTTP client (marker role)."),
        ("page_builder", "Reserved: page builders (constitution 9)."),
        ("builder_element", "Reserved: page builder elements (constitution 9)."),
        ("data_provider", "Reserved: external data providers."),
    ]
}

pub fn build_json(app: &App) -> Json {
    let cfg = app.cfg();
    let hooks: Vec<Json> = app
        .reg
        .hooks
        .values()
        .map(|(h, owner)| {
            let kind = h.kind;
            json!({"name": h.name, "kind": h.kind, "payload": h.payload, "owner": owner, "description": h.description,
                   "subscribers": app.manifests.iter().filter(|m| match kind {
                        wprust_types::hooks::HookKind::Action => m.hooks.actions.contains(&h.name),
                        wprust_types::hooks::HookKind::Filter => m.hooks.filters.contains(&h.name) }).map(|m| m.id.clone()).collect::<Vec<_>>()})
        })
        .collect();
    let types: Vec<Json> = app.reg.types.values().map(|t| serde_json::to_value(t).unwrap_or_default()).collect();
    let taxes: Vec<Json> = app.reg.taxonomies.values().map(|t| serde_json::to_value(t).unwrap_or_default()).collect();
    let meta: Vec<Json> = {
        let mut v: Vec<Json> = app.reg.meta.values().map(|m| serde_json::to_value(m).unwrap_or_default()).collect();
        v.sort_by(|a, b| (a["object"].as_str(), a["key"].as_str()).cmp(&(b["object"].as_str(), b["key"].as_str())));
        v
    };
    let mut tpl: Vec<Json> = crate::order::CORE_TEMPLATE_FUNCTIONS.iter().map(|f| json!({"name": f, "owner": "core"})).collect();
    for m in &app.manifests {
        for f in &m.template_functions {
            tpl.push(json!({"name": f, "owner": m.id}));
        }
    }
    for t in &app.themes {
        if let Some(r) = &t.rust {
            for f in &r.template_functions {
                tpl.push(json!({"name": f, "owner": format!("theme:{}", t.id)}));
            }
        }
    }
    let mut shortcodes = crate::shortcodes::declared(&app.manifests).as_array().cloned().unwrap_or_default();
    for t in &app.themes {
        if let Some(r) = &t.rust {
            for s in &r.shortcodes {
                shortcodes.push(json!({"name": s.name, "plugin": format!("theme:{}", t.id), "description": s.description, "attributes": s.attributes, "content": s.content, "output": s.output}));
            }
        }
    }
    let tools: Vec<Json> = crate::mcp::all_tools(app)
        .iter()
        .map(|t| json!({"name": t.name, "scope": t.scope, "readonly": t.readonly, "capability": t.capability, "plugin": t.plugin, "description": t.description, "input": t.input}))
        .collect();
    let mut rest = Vec::new();
    let mut routes = Vec::new();
    for m in &app.manifests {
        for r in &m.rest {
            rest.push(json!({"plugin": m.id, "id": r.id, "method": r.method, "path": r.path, "capability": r.capability, "rate_limit": r.rate_limit, "input": r.input, "output": r.output, "description": r.description}));
        }
        for r in &m.routes {
            routes.push(json!({"plugin": m.id, "id": r.id, "method": r.method, "path": r.path, "capability": r.capability}));
        }
    }
    let roles = app.roles.read().map(|r| r.roles.iter().map(|(k, (n, caps))| json!({"id": k, "name": n, "capabilities": caps})).collect::<Vec<_>>()).unwrap_or_default();
    let plugins: Vec<Json> = app
        .manifests
        .iter()
        .map(|m| {
            let doc = std::fs::read_to_string(app.paths.plugin_dir(&m.id).join("PLUGIN.md")).unwrap_or_default();
            json!({"id": m.id, "name": m.name, "version": m.version, "roles": m.roles, "requires": m.requires, "description": m.description, "plugin_md": doc})
        })
        .collect();
    json!({
        "generated": crate::util::now(),
        "core": crate::buildlock::CORE_VERSION,
        "contracts": crate::buildlock::CONTRACTS_VERSION,
        "site": app.site_url(),
        "theme": app.themes.iter().map(|t| json!({"id": t.id, "name": t.name, "version": t.version, "parent": t.parent, "menus": t.menus, "widget_areas": t.widget_areas, "rust": t.rust.is_some()})).collect::<Vec<_>>(),
        "role_contracts": role_contracts().iter().map(|(r, d)| json!({"role": r, "contract": d})).collect::<Vec<_>>(),
        "pipelines": app.order.pipelines,
        "hooks": hooks,
        "content_types": types,
        "taxonomies": taxes,
        "meta_fields": meta,
        "template_functions": tpl,
        "shortcodes": shortcodes,
        "mcp_tools": tools,
        "rest_routes": rest,
        "site_routes": {
            "core_prefixes": crate::order::CORE_PREFIXES,
            "permalink_structure": app.settings.get_str(&app.reg, "permalinks", "permalink_structure"),
            "plugin_routes": routes,
            "languages": cfg.site.languages,
        },
        "user_roles": roles,
        "plugins": plugins,
    })
}

fn md_table(out: &mut String, head: &[&str], rows: Vec<Vec<String>>) {
    let _ = writeln!(out, "| {} |", head.join(" | "));
    let _ = writeln!(out, "|{}|", head.iter().map(|_| "---").collect::<Vec<_>>().join("|"));
    for r in rows {
        let _ = writeln!(out, "| {} |", r.iter().map(|c| c.replace('|', "\\|").replace('\n', " ")).collect::<Vec<_>>().join(" | "));
    }
    out.push('\n');
}

fn s(v: &Json) -> String {
    match v {
        Json::String(x) => x.clone(),
        Json::Null => String::new(),
        other => other.to_string(),
    }
}

/// Writes knowledge/ (markdown for reading, knowledge.json for tools).
pub fn generate(app: &App) -> Result<Vec<String>> {
    let k = build_json(app);
    let dir = app.paths.root.join(&app.cfg().knowledge_dir);
    std::fs::create_dir_all(dir.join("plugins"))?;
    let mut files = Vec::new();
    let mut write = |name: &str, body: String| -> Result<()> {
        std::fs::write(dir.join(name), body)?;
        files.push(name.to_string());
        Ok(())
    };
    write("knowledge.json", serde_json::to_string_pretty(&k)?)?;

    let mut readme = format!(
        "# Knowledge library of this site\n\nGenerated by the core on {} from what is registered (core {}). Do not edit by hand: run `wprust knowledge` or `wprust build`.\n\nEntry order for agents: `system.json` -> `CONSTITUTION.md` -> this folder -> skills.\n\n",
        s(&k["generated"]),
        s(&k["core"])
    );
    for (f, d) in [
        ("roles.md", "plugin roles and their contracts"),
        ("pipelines.md", "pipelines, stages and who works on each stage"),
        ("hooks.md", "actions and filters with payload types and subscribers"),
        ("content.md", "content types, taxonomies, typed meta fields"),
        ("templates.md", "template functions and shortcodes"),
        ("mcp.md", "MCP tools and access levels"),
        ("rest.md", "REST routes"),
        ("routes.md", "site routes"),
        ("users.md", "user roles and capabilities"),
        ("plugins.md", "installed plugins and the theme (PLUGIN.md of each in plugins/)"),
        ("knowledge.json", "everything above as JSON"),
    ] {
        let _ = writeln!(readme, "- [{f}]({f}) — {d}");
    }
    write("README.md", readme)?;

    let mut o = String::from("# Plugin roles\n\n");
    md_table(&mut o, &["Role", "Contract"], role_contracts().iter().map(|(r, c)| vec![format!("`{r}`"), c.to_string()]).collect());
    write("roles.md", o)?;

    let mut o = String::from("# Pipelines\n\nThe core runs its own handler of each stage first, then plugins in load order.\n\n");
    if let Some(p) = k["pipelines"].as_object() {
        for (id, stages) in p {
            let _ = writeln!(o, "## `{id}`\n");
            md_table(&mut o, &["Stage", "Handlers"], stages.as_array().cloned().unwrap_or_default().iter().map(|st| vec![s(&st["stage"]), st["handlers"].as_array().map(|h| h.iter().map(s).collect::<Vec<_>>().join(" → ")).unwrap_or_default()]).collect());
        }
    }
    write("pipelines.md", o)?;

    let mut o = String::from("# Hooks\n\n");
    md_table(
        &mut o,
        &["Hook", "Kind", "Payload", "Defined by", "Subscribers", "Description"],
        k["hooks"].as_array().cloned().unwrap_or_default().iter().map(|h| vec![format!("`{}`", s(&h["name"])), s(&h["kind"]), s(&h["payload"]), s(&h["owner"]), h["subscribers"].as_array().map(|a| a.iter().map(s).collect::<Vec<_>>().join(", ")).unwrap_or_default(), s(&h["description"])]).collect(),
    );
    write("hooks.md", o)?;

    let mut o = String::from("# Content\n\n## Content types\n\n");
    md_table(&mut o, &["Type", "Label", "Owner", "Hierarchical", "Archive", "Slug", "Supports", "Taxonomies"], k["content_types"].as_array().cloned().unwrap_or_default().iter().map(|t| vec![format!("`{}`", s(&t["id"])), s(&t["label"]), s(&t["owner"]), s(&t["hierarchical"]), s(&t["has_archive"]), s(&t["rewrite_slug"]), t["supports"].as_array().map(|a| a.iter().map(s).collect::<Vec<_>>().join(", ")).unwrap_or_default(), t["taxonomies"].as_array().map(|a| a.iter().map(s).collect::<Vec<_>>().join(", ")).unwrap_or_default()]).collect());
    o.push_str("## Taxonomies\n\n");
    md_table(&mut o, &["Taxonomy", "Label", "Hierarchical", "Object types", "Owner"], k["taxonomies"].as_array().cloned().unwrap_or_default().iter().map(|t| vec![format!("`{}`", s(&t["id"])), s(&t["label"]), s(&t["hierarchical"]), t["object_types"].as_array().map(|a| a.iter().map(s).collect::<Vec<_>>().join(", ")).unwrap_or_default(), s(&t["owner"])]).collect());
    o.push_str("## Meta fields (typed)\n\n");
    md_table(&mut o, &["Object", "Key", "Type", "Indexed", "Translatable", "Multiple"], k["meta_fields"].as_array().cloned().unwrap_or_default().iter().map(|m| vec![s(&m["object"]), format!("`{}`", s(&m["key"])), s(&m["type"]), s(&m["indexed"]), s(&m["translatable"]), s(&m["multiple"])]).collect());
    write("content.md", o)?;

    let mut o = String::from("# Templates\n\n## Template functions\n\n");
    md_table(&mut o, &["Function", "Provided by"], k["template_functions"].as_array().cloned().unwrap_or_default().iter().map(|f| vec![format!("`{}`", s(&f["name"])), s(&f["owner"])]).collect());
    o.push_str("## Shortcodes\n\n");
    md_table(&mut o, &["Shortcode", "Plugin", "Encloses", "Output", "Attributes", "Description"], k["shortcodes"].as_array().cloned().unwrap_or_default().iter().map(|x| vec![format!("`[{}]`", s(&x["name"])), s(&x["plugin"]), s(&x["content"]), s(&x["output"]), format!("`{}`", x["attributes"]), s(&x["description"])]).collect());
    write("templates.md", o)?;

    let mut o = String::from("# MCP tools\n\nScopes: `admin` = administrator key only; `executor` = grantable through executor profiles; `public` = may appear in public channels (read-only).\n\n");
    md_table(&mut o, &["Tool", "Scope", "Read-only", "Capability", "Plugin", "Description"], k["mcp_tools"].as_array().cloned().unwrap_or_default().iter().map(|t| vec![format!("`{}`", s(&t["name"])), s(&t["scope"]), s(&t["readonly"]), s(&t["capability"]), s(&t["plugin"]), s(&t["description"])]).collect());
    write("mcp.md", o)?;

    let mut o = String::from("# REST routes\n\nThere are no REST routes by default (constitution 23). Each route below was made for a specific task.\n\n");
    let rest = k["rest_routes"].as_array().cloned().unwrap_or_default();
    if rest.is_empty() {
        o.push_str("_No REST routes are registered on this site._\n");
    } else {
        md_table(&mut o, &["Method", "Path", "Plugin", "Capability", "Rate/min", "Description"], rest.iter().map(|r| vec![s(&r["method"]), format!("`{}`", s(&r["path"])), s(&r["plugin"]), s(&r["capability"]), s(&r["rate_limit"]), s(&r["description"])]).collect());
    }
    write("rest.md", o)?;

    let mut o = format!(
        "# Site routes\n\nPermalink structure: `{}`. Core prefixes: {}.\n\nWordPress-like resolution: front page, `/<page-path>/`, posts by the permalink structure, `/<type-slug>/` archives and `/<type-slug>/<slug>/` singles of content types with archives, `/category/<slug>/`, `/tag/<slug>/`, `/<taxonomy-slug>/<term>/`, `/author/<nicename>/`, `/YYYY/MM/` date archives, `?s=` search, `/page/N/` pagination, language prefix `/<lang>/` when several languages are enabled.\n\n## Plugin routes\n\n",
        s(&k["site_routes"]["permalink_structure"]),
        k["site_routes"]["core_prefixes"].as_array().map(|a| a.iter().map(|x| format!("`{}`", s(x))).collect::<Vec<_>>().join(", ")).unwrap_or_default()
    );
    md_table(&mut o, &["Method", "Path", "Plugin", "Capability"], k["site_routes"]["plugin_routes"].as_array().cloned().unwrap_or_default().iter().map(|r| vec![s(&r["method"]), format!("`{}`", s(&r["path"])), s(&r["plugin"]), s(&r["capability"])]).collect());
    write("routes.md", o)?;

    let mut o = String::from("# User roles and capabilities\n\nFrom `roles.json` plus capabilities added by plugins.\n\n");
    md_table(&mut o, &["Role", "Name", "Capabilities"], k["user_roles"].as_array().cloned().unwrap_or_default().iter().map(|r| vec![format!("`{}`", s(&r["id"])), s(&r["name"]), r["capabilities"].as_array().map(|a| a.iter().map(s).collect::<Vec<_>>().join(", ")).unwrap_or_default()]).collect());
    write("users.md", o)?;

    let mut o = String::from("# Installed plugins and theme\n\n");
    md_table(&mut o, &["Plugin", "Version", "Roles", "Requires", "Description"], k["plugins"].as_array().cloned().unwrap_or_default().iter().map(|p| vec![format!("`{}`", s(&p["id"])), s(&p["version"]), p["roles"].as_array().map(|a| a.iter().map(s).collect::<Vec<_>>().join(", ")).unwrap_or_default(), p["requires"].as_array().map(|a| a.iter().map(s).collect::<Vec<_>>().join(", ")).unwrap_or_default(), s(&p["description"])]).collect());
    o.push_str("## Theme\n\n");
    for t in k["theme"].as_array().cloned().unwrap_or_default() {
        let _ = writeln!(o, "- `{}` {} {} (parent: {}, Rust part: {}), menus: {}, widget areas: {}", s(&t["id"]), s(&t["name"]), s(&t["version"]), s(&t["parent"]), s(&t["rust"]), t["menus"], t["widget_areas"]);
    }
    write("plugins.md", o)?;
    for p in k["plugins"].as_array().cloned().unwrap_or_default() {
        let doc = s(&p["plugin_md"]);
        if !doc.is_empty() {
            std::fs::write(dir.join("plugins").join(format!("{}.md", s(&p["id"]))), doc)?;
            files.push(format!("plugins/{}.md", s(&p["id"])));
        }
    }
    Ok(files)
}
