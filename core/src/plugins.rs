//! Plugin loader and host side of the C ABI (constitution 7.1, 13.1).
//!
//! Each plugin is a `cdylib` built by the same pinned toolchain. At load the
//! core checks the build info, calls the entry point, asks the plugin what it
//! registered and compares that with plugin.json: any difference and the
//! plugin is not loaded (law 4).

use crate::app::{App, AppRef};
use crate::config::PluginManifest;
use anyhow::{anyhow, bail, Context, Result};
use wprust_types::abi::{self, BsBuf, HostApi, PluginApi};
use wprust_types::hooks::HookKind;
use serde_json::{json, Value as Json};
use std::collections::{BTreeSet, HashMap};
use std::ffi::c_void;
use std::sync::{Arc, Weak};

pub struct HostCtx {
    pub app: Weak<App>,
    pub plugin_id: String,
    pub tables: Vec<String>,
}

pub struct LoadedPlugin {
    pub id: String,
    pub manifest: PluginManifest,
    pub registered: Json,
    pub is_theme: bool,
    api: *mut PluginApi,
    _host: Box<HostApi>,
    _ctx: Box<HostCtx>,
    _lib: libloading::Library,
}

// The plugin side is required to be thread-safe (SDK handlers are Send + Sync).
unsafe impl Send for LoadedPlugin {}
unsafe impl Sync for LoadedPlugin {}

impl Drop for LoadedPlugin {
    fn drop(&mut self) {
        unsafe {
            if !self.api.is_null() {
                let a = &*self.api;
                (a.drop)(a.state);
            }
        }
    }
}

impl LoadedPlugin {
    pub fn call(&self, method: &str, payload: &Json) -> Result<Json> {
        let body = serde_json::to_vec(payload)?;
        let bytes = unsafe {
            let a = &*self.api;
            let buf = (a.call)(a.state, method.as_ptr(), method.len(), body.as_ptr(), body.len());
            let v = buf.as_slice().to_vec();
            (a.free)(buf);
            v
        };
        abi::decode_answer(&bytes).map_err(|e| anyhow!("plugin '{}' {method}: {e}", self.id))
    }
}

#[derive(Default)]
pub struct PluginSet {
    pub list: Vec<LoadedPlugin>,
    routes: HashMap<String, matchit::Router<(String, String)>>,
    pub template_fns: HashMap<String, String>,
    pub mcp_tools: Vec<PluginTool>,
    /// name -> (plugin id, declaration)
    pub shortcodes: HashMap<String, (String, crate::config::ShortcodeDecl)>,
}

#[derive(Debug, Clone)]
pub struct PluginTool {
    pub name: String,
    pub plugin: String,
    pub scope: String,
    pub capability: String,
    pub readonly: bool,
    pub description: String,
    pub input_schema: Json,
}

impl PluginSet {
    pub fn empty() -> PluginSet {
        PluginSet::default()
    }

    pub async fn load(app: &AppRef, theme_plugin: Option<&PluginManifest>) -> Result<PluginSet> {
        let mut set = PluginSet::default();
        let mut todo: Vec<(PluginManifest, bool)> = app.manifests.iter().cloned().map(|m| (m, false)).collect();
        if let Some(t) = theme_plugin {
            todo.push((t.clone(), true));
        }
        for (m, is_theme) in todo {
            let path = if is_theme {
                let owner = app.themes.iter().find(|t| t.rust.is_some()).map(|t| t.id.clone()).unwrap_or_default();
                app.paths.artifact("themes", &owner)
            } else {
                app.paths.artifact("plugins", &m.id)
            };
            let weak = Arc::downgrade(app);
            let lp = crate::hooks::blocking(|| load_one(weak, &m, &path, is_theme)).with_context(|| format!("loading plugin '{}'", m.id))?;
            set.list.push(lp);
        }
        set.index()?;
        Ok(set)
    }

    fn index(&mut self) -> Result<()> {
        for p in &self.list {
            for r in p.registered["routes"].as_array().cloned().unwrap_or_default() {
                let method = r["method"].as_str().unwrap_or("GET").to_string();
                let path = r["path"].as_str().unwrap_or("/").to_string();
                let id = r["id"].as_str().unwrap_or("").to_string();
                self.routes
                    .entry(method.clone())
                    .or_default()
                    .insert(path.clone(), (p.id.clone(), id))
                    .map_err(|e| anyhow!("route {method} {path} of '{}': {e}", p.id))?;
            }
            for sc in &p.manifest.shortcodes {
                self.shortcodes.insert(sc.name.clone(), (p.id.clone(), sc.clone()));
            }
            for f in p.registered["template_functions"].as_array().cloned().unwrap_or_default() {
                if let Some(n) = f.as_str() {
                    self.template_fns.insert(n.to_string(), p.id.clone());
                }
            }
            for t in p.registered["mcp_tools"].as_array().cloned().unwrap_or_default() {
                let name = t["name"].as_str().unwrap_or("").to_string();
                let decl = p.manifest.mcp_tools.iter().find(|d| d.name == name);
                let Some(decl) = decl else { bail!("MCP tool {name} of {} is not declared", p.id) };
                self.mcp_tools.push(PluginTool {
                    name: name.clone(),
                    plugin: p.id.clone(),
                    scope: decl.scope.clone(),
                    capability: decl.capability.clone(),
                    readonly: decl.readonly,
                    description: decl.description.clone(),
                    input_schema: decl.input.clone(),
                });
            }
        }
        Ok(())
    }

    pub fn get(&self, id: &str) -> Option<&LoadedPlugin> {
        self.list.iter().find(|p| p.id == id)
    }

    pub fn call_sync(&self, id: &str, method: &str, payload: &Json) -> Result<Json> {
        self.get(id).ok_or_else(|| anyhow!("plugin '{id}' is not loaded"))?.call(method, payload)
    }

    /// Plugin ids subscribed to a hook, in load order.
    pub fn subscribers(&self, hook: &str, kind: HookKind) -> Vec<String> {
        self.list
            .iter()
            .filter(|p| {
                let list = match kind {
                    HookKind::Action => &p.manifest.hooks.actions,
                    HookKind::Filter => &p.manifest.hooks.filters,
                };
                list.iter().any(|h| h == hook)
            })
            .map(|p| p.id.clone())
            .collect()
    }

    pub fn stage_handlers(&self, pipeline: &str, stage: &str) -> Vec<String> {
        self.list
            .iter()
            .filter(|p| p.manifest.stages.iter().any(|s| s.pipeline == pipeline && s.stage == stage))
            .map(|p| p.id.clone())
            .collect()
    }

    /// Passes a JSON document through the plugin handlers of a stage.
    pub async fn run_stage(&self, _app: &App, pipeline: &str, stage: &str, doc: Json) -> Result<Json> {
        let hs = self.stage_handlers(pipeline, stage);
        if hs.is_empty() {
            return Ok(doc);
        }
        crate::hooks::blocking(|| {
            let mut d = doc;
            for id in hs {
                d = self.call_sync(&id, "stage", &json!({"pipeline": pipeline, "stage": stage, "ctx": d}))?;
            }
            Ok(d)
        })
    }

    /// Finds the plugin route matching a request.
    pub fn match_route(&self, method: &str, path: &str) -> Option<(String, String, HashMap<String, String>)> {
        let r = self.routes.get(method)?;
        let m = r.at(path).ok()?;
        let params = m.params.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        Some((m.value.0.clone(), m.value.1.clone(), params))
    }

    pub fn admin_pages(&self) -> Vec<(String, crate::config::AdminPageDecl)> {
        let mut v = Vec::new();
        for p in &self.list {
            for a in &p.manifest.admin_pages {
                v.push((p.id.clone(), a.clone()));
            }
        }
        v
    }
}

fn load_one(app: Weak<App>, m: &PluginManifest, path: &std::path::Path, is_theme: bool) -> Result<LoadedPlugin> {
    let lib = unsafe { libloading::Library::new(path) }.with_context(|| format!("cannot open {}", path.display()))?;
    unsafe {
        let info: libloading::Symbol<abi::BuildInfoFn> =
            lib.get(abi::BUILD_INFO_SYMBOL).context("library does not export wprust_build_info")?;
        let raw = std::ffi::CStr::from_ptr(info()).to_string_lossy().to_string();
        let bi: Json = serde_json::from_str(&raw).context("bad build info")?;
        if bi["abi"].as_u64() != Some(abi::ABI_VERSION as u64) {
            bail!("plugin ABI {} does not match core ABI {}", bi["abi"], abi::ABI_VERSION);
        }
        if bi["rustc"].as_str() != Some(crate::buildlock::RUSTC_VERSION) {
            bail!("plugin was built with '{}' but the core with '{}'; rebuild", bi["rustc"], crate::buildlock::RUSTC_VERSION);
        }
    }
    let mut ctx = Box::new(HostCtx { app, plugin_id: m.id.clone(), tables: m.tables.iter().map(|t| t.name.clone()).collect() });
    let host = Box::new(HostApi { abi_version: abi::ABI_VERSION, ctx: &mut *ctx as *mut HostCtx as *mut c_void, call: host_call, free: host_free });
    let api = unsafe {
        let entry: libloading::Symbol<abi::EntryFn> = lib.get(abi::ENTRY_SYMBOL).context("library does not export wprust_plugin_entry")?;
        entry(&*host as *const HostApi)
    };
    if api.is_null() {
        bail!("plugin entry failed (see the log for the register error)");
    }
    let mut lp = LoadedPlugin { id: m.id.clone(), manifest: m.clone(), registered: Json::Null, is_theme, api, _host: host, _ctx: ctx, _lib: lib };
    lp.registered = lp.call("manifest", &Json::Null)?;
    compare(m, &lp.registered)?;
    Ok(lp)
}

/// Law 4: what the code registers must equal what plugin.json declares.
pub fn compare(m: &PluginManifest, reg: &Json) -> Result<()> {
    let set = |v: &Json| -> BTreeSet<String> { v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default() };
    let mut errs = Vec::new();
    let mut cmp = |what: &str, declared: BTreeSet<String>, registered: BTreeSet<String>| {
        for x in registered.difference(&declared) {
            errs.push(format!("registers {what} '{x}' that plugin.json does not declare"));
        }
        for x in declared.difference(&registered) {
            errs.push(format!("declares {what} '{x}' in plugin.json but does not register it"));
        }
    };
    cmp("action", m.hooks.actions.iter().cloned().collect(), set(&reg["hooks"]["actions"]));
    cmp("filter", m.hooks.filters.iter().cloned().collect(), set(&reg["hooks"]["filters"]));
    cmp(
        "stage",
        m.stages.iter().map(|s| format!("{}/{}", s.pipeline, s.stage)).collect(),
        reg["stages"].as_array().map(|a| a.iter().map(|s| format!("{}/{}", s["pipeline"].as_str().unwrap_or(""), s["stage"].as_str().unwrap_or(""))).collect()).unwrap_or_default(),
    );
    cmp(
        "route",
        m.routes.iter().map(|r| format!("{} {} ({})", r.method, r.path, r.id)).collect(),
        reg["routes"]
            .as_array()
            .map(|a| a.iter().map(|r| format!("{} {} ({})", r["method"].as_str().unwrap_or(""), r["path"].as_str().unwrap_or(""), r["id"].as_str().unwrap_or(""))).collect())
            .unwrap_or_default(),
    );
    cmp("cron job", m.cron.iter().map(|c| c.id.clone()).collect(), set(&reg["cron"]));
    cmp(
        "MCP tool",
        m.mcp_tools.iter().map(|t| t.name.clone()).collect(),
        reg["mcp_tools"].as_array().map(|a| a.iter().filter_map(|t| t["name"].as_str().map(String::from)).collect()).unwrap_or_default(),
    );
    cmp("template function", m.template_functions.iter().cloned().collect(), set(&reg["template_functions"]));
    cmp(
        "admin page",
        m.admin_pages.iter().map(|a| a.id.clone()).collect(),
        reg["admin_pages"].as_array().map(|a| a.iter().filter_map(|t| t["id"].as_str().map(String::from)).collect()).unwrap_or_default(),
    );
    cmp("shortcode", m.shortcodes.iter().map(|s| s.name.clone()).collect(), set(&reg["shortcodes"]));
    cmp("REST endpoint", m.rest.iter().map(|r| r.id.clone()).collect(), set(&reg["rest"]));
    let declares_mail = m.roles.iter().any(|r| r == "mail_transport");
    if declares_mail != reg["mail_transport"].as_bool().unwrap_or(false) {
        errs.push(if declares_mail { "has the role mail_transport but registers no mail transport".to_string() } else { "registers a mail transport without the role mail_transport".to_string() });
    }
    if !errs.is_empty() {
        bail!("plugin '{}' does not match its plugin.json:\n  - {}", m.id, errs.join("\n  - "));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Host side
// ---------------------------------------------------------------------------

unsafe extern "C" fn host_free(b: BsBuf) {
    drop(unsafe { b.into_vec() });
}

unsafe extern "C" fn host_call(ctx: *mut c_void, m: *const u8, ml: usize, p: *const u8, pl: usize) -> BsBuf {
    let ctx = unsafe { &*(ctx as *const HostCtx) };
    let method = unsafe { std::str::from_utf8(std::slice::from_raw_parts(m, ml)).unwrap_or("") }.to_string();
    let payload: Json = unsafe { serde_json::from_slice(std::slice::from_raw_parts(p, pl)).unwrap_or(Json::Null) };
    let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let app = ctx.app.upgrade().ok_or_else(|| anyhow!("core is shutting down"))?;
        crate::host::dispatch(&app, ctx, &method, &payload)
    }));
    let bytes = match out {
        Ok(Ok(v)) => abi::ok_json(&v),
        Ok(Err(e)) => abi::err_json(&format!("{e:#}")),
        Err(_) => abi::err_json("core panicked while serving the call"),
    };
    BsBuf::from_vec(bytes)
}
