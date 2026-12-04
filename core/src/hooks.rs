//! Typed actions and filters (constitution 7.4). Subscribers are the plugins
//! that declared the hook in plugin.json, called in the load order.

use crate::app::App;
use anyhow::{anyhow, bail, Result};
use wprust_types::hooks::HookKind;
use serde_json::{json, Value as Json};

fn check(app: &App, name: &str, kind: HookKind, v: &Json, what: &str) -> Result<()> {
    let decl = app.reg.hook(name).ok_or_else(|| anyhow!("unknown hook '{name}'"))?;
    if decl.kind != kind {
        bail!("'{name}' is a {:?}, not a {:?}", decl.kind, kind);
    }
    decl.payload.check(v).map_err(|e| anyhow!("hook '{name}' {what}: {e}"))
}

/// Synchronous action dispatch (blocking context: plugin host calls, templates).
pub fn do_action_sync(app: &App, name: &str, payload: &Json) -> Result<()> {
    check(app, name, HookKind::Action, payload, "payload")?;
    for id in app.plugins().subscribers(name, HookKind::Action) {
        if let Err(e) = app.plugins().call_sync(&id, "action", &json!({"hook": name, "payload": payload})) {
            // A failing action handler must not break the caller; it is logged.
            app.log("error", &id, &format!("action '{name}' failed: {e}"));
        }
    }
    Ok(())
}

/// Synchronous filter dispatch; the returned value is type-checked.
pub fn apply_filters_sync(app: &App, name: &str, value: Json, args: &Json) -> Result<Json> {
    check(app, name, HookKind::Filter, &value, "value")?;
    let mut v = value;
    for id in app.plugins().subscribers(name, HookKind::Filter) {
        match app.plugins().call_sync(&id, "filter", &json!({"hook": name, "value": v, "args": args})) {
            Ok(nv) => {
                check(app, name, HookKind::Filter, &nv, &format!("returned by '{id}'"))?;
                v = nv;
            }
            Err(e) => app.log("error", &id, &format!("filter '{name}' failed: {e}")),
        }
    }
    Ok(v)
}

/// Runs plugin code from async code without stalling the async workers.
pub fn blocking<T>(f: impl FnOnce() -> T) -> T {
    match tokio::runtime::Handle::try_current() {
        Ok(h) if h.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread => tokio::task::block_in_place(f),
        _ => f(),
    }
}

pub async fn do_action(app: &App, name: &str, payload: &Json) -> Result<()> {
    if app.plugins().subscribers(name, HookKind::Action).is_empty() {
        return check(app, name, HookKind::Action, payload, "payload");
    }
    blocking(|| do_action_sync(app, name, payload))
}

pub async fn apply_filters(app: &App, name: &str, value: Json, args: &Json) -> Result<Json> {
    if app.plugins().subscribers(name, HookKind::Filter).is_empty() {
        check(app, name, HookKind::Filter, &value, "value")?;
        return Ok(value);
    }
    blocking(|| apply_filters_sync(app, name, value, args))
}
