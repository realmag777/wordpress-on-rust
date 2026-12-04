//! Update check (constitution 14). The draft only checks the source and
//! records what is available; the rebuild-test-restart-rollback cycle is done
//! by the agent following the `wprust-deploy` skill (see the report).

use crate::app::App;
use anyhow::{anyhow, Result};

pub async fn check(app: &App) -> Result<String> {
    let cfg = app.cfg();
    let url = format!("{}/{}/latest.json", cfg.updates.source.trim_end_matches('/'), cfg.updates.channel);
    let resp = app.http.get(&url).timeout(std::time::Duration::from_secs(20)).send().await.map_err(|e| anyhow!("update source {url} is not reachable: {e}"))?;
    let v: serde_json::Value = resp.json().await.map_err(|e| anyhow!("update source answered with invalid JSON: {e}"))?;
    let latest = v["version"].as_str().unwrap_or("").to_string();
    let current = crate::buildlock::CORE_VERSION;
    let newer = crate::buildlock::version_matches(&format!(">{current}"), &latest);
    let msg = if newer { format!("update available: {current} -> {latest}") } else { format!("up to date ({current})") };
    crate::settings::Settings::set_internal(&app.settings, app.db(), "update_status", &serde_json::json!({"checked": crate::util::now(), "latest": latest, "available": newer})).await?;
    Ok(msg)
}
