//! Client of a remote instance's management API (constitution 25.4): the home
//! instance (roles admin + mcp) manages a server instance (roles front + api)
//! through an SSH tunnel, e.g. `ssh -L 19100:127.0.0.1:9100 user@server`.
//! The tunnel is only the transport: every call carries the management key.

use crate::app::App;
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value as Json};

pub fn configured(app: &App) -> bool {
    app.cfg().remote.is_some()
}

/// Calls a tool of the remote instance; returns its result data.
pub async fn call(app: &App, tool: &str, args: &Json) -> Result<Json> {
    let cfg = app.cfg();
    let r = cfg.remote.clone().ok_or_else(|| anyhow!("no remote instance is configured (remote in system.json)"))?;
    let key = std::env::var(&r.key_env).map_err(|_| anyhow!("environment variable {} with the management key of the remote is not set", r.key_env))?;
    let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": tool, "arguments": args}});
    let resp = app
        .http
        .post(format!("{}/manage", r.url.trim_end_matches('/')))
        .bearer_auth(key)
        .json(&body)
        .timeout(std::time::Duration::from_secs(60))
        .send()
        .await
        .map_err(|e| anyhow!("the remote instance at {} is not reachable (is the SSH tunnel up?): {e}", r.url))?;
    if resp.status().as_u16() == 401 {
        bail!("the remote refused the management key");
    }
    let v: Json = resp.json().await?;
    if let Some(e) = v.get("error") {
        bail!("remote error: {}", e["message"].as_str().unwrap_or("unknown"));
    }
    let result = &v["result"];
    if result["isError"].as_bool().unwrap_or(false) {
        bail!("{}", result["content"][0]["text"].as_str().unwrap_or("remote tool failed"));
    }
    let data = result["structuredContent"].clone();
    // Site content from the remote stays marked as data.
    Ok(if data.get("trust").is_some() { data["data"].clone() } else { data })
}

/// What the home instance shows about its remote: URL, roles, versions.
pub async fn status(app: &App) -> Json {
    let cfg = app.cfg();
    let Some(r) = cfg.remote.clone() else { return json!({"configured": false}) };
    match call(app, "system.status", &json!({})).await {
        Ok(s) => json!({"configured": true, "connected": true, "url": r.url, "name": r.name, "remote": s}),
        Err(e) => json!({"configured": true, "connected": false, "url": r.url, "name": r.name, "error": format!("{e:#}")}),
    }
}
