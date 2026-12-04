//! Database snapshots (constitution 19): taken by the core before
//! data-changing actions (migrations at build time, mass edits,
//! implementation); data is rolled back by restoring a snapshot. The format
//! is provider-neutral JSON lines, so a snapshot of MariaDB can be read back
//! into the same provider without external dump tools.

use crate::db::{DataRegistry, Db};
use anyhow::{anyhow, bail, Context, Result};
use wprust_data::SqlValue;
use serde_json::{json, Value as Json};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

fn is_site_table(name: &str) -> bool {
    (name.starts_with("bs_") || name.starts_with("bsp_")) && name != "bs_migrations"
}

async fn tables(db: &Db) -> Result<Vec<String>> {
    let mut v: Vec<String> = db.query(db.dialect().list_tables_sql(), &[]).await?.iter().map(|r| r.str("name")).filter(|n| is_site_table(n)).collect();
    v.sort();
    Ok(v)
}

pub fn dir(root: &Path, cfg: &crate::config::SystemConfig) -> PathBuf {
    root.join(&cfg.snapshots.dir)
}

/// Writes a snapshot of every provider; returns its id.
pub async fn create(root: &Path, cfg: &crate::config::SystemConfig, data: &DataRegistry, label: &str) -> Result<String> {
    let id = format!("{}-{}", chrono::Utc::now().format("%Y%m%d-%H%M%S"), crate::util::slugify(label));
    let out = dir(root, cfg).join(&id);
    std::fs::create_dir_all(&out)?;
    let mut summary = serde_json::Map::new();
    for (pid, db) in &data.providers {
        let mut f = std::io::BufWriter::new(std::fs::File::create(out.join(format!("{pid}.jsonl")))?);
        let mut counts = serde_json::Map::new();
        for t in tables(db).await? {
            let q = db.dialect().quote(&t);
            let mut offset = 0i64;
            let mut n = 0u64;
            loop {
                let rows = db.query(&format!("SELECT * FROM {q} LIMIT 1000 OFFSET ?"), &[offset.into()]).await?;
                if rows.is_empty() {
                    break;
                }
                for r in &rows {
                    writeln!(f, "{}", json!({"t": t, "r": r.to_json()}))?;
                    n += 1;
                }
                offset += rows.len() as i64;
                if rows.len() < 1000 {
                    break;
                }
            }
            counts.insert(t, json!(n));
        }
        f.flush()?;
        summary.insert(pid.clone(), Json::Object(counts));
    }
    std::fs::write(out.join("snapshot.json"), serde_json::to_string_pretty(&json!({"id": id, "label": label, "created": crate::util::now(), "tables": summary}))?)?;
    prune(root, cfg)?;
    Ok(id)
}

pub fn list(root: &Path, cfg: &crate::config::SystemConfig) -> Vec<Json> {
    let mut v = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir(root, cfg)) {
        for e in rd.flatten() {
            if let Ok(s) = std::fs::read_to_string(e.path().join("snapshot.json")) {
                if let Ok(j) = serde_json::from_str::<Json>(&s) {
                    v.push(j);
                }
            }
        }
    }
    v.sort_by(|a, b| b["id"].as_str().cmp(&a["id"].as_str()));
    v
}

/// Keeps at most `keep` snapshots and none older than `keep_days`.
pub fn prune(root: &Path, cfg: &crate::config::SystemConfig) -> Result<usize> {
    let all = list(root, cfg);
    let cutoff = crate::util::now_minus_days(cfg.snapshots.keep_days);
    let mut removed = 0;
    for (i, s) in all.iter().enumerate() {
        let old = s["created"].as_str().map(|c| c < cutoff.as_str()).unwrap_or(false);
        if i >= cfg.snapshots.keep || old {
            if let Some(id) = s["id"].as_str() {
                let p = crate::media::safe_join(&dir(root, cfg), id)?;
                std::fs::remove_dir_all(p)?;
                removed += 1;
            }
        }
    }
    Ok(removed)
}

fn to_sql(v: &Json) -> SqlValue {
    match v {
        Json::Null => SqlValue::Null,
        Json::Bool(b) => SqlValue::Bool(*b),
        Json::Number(n) if n.is_i64() => SqlValue::Int(n.as_i64().unwrap_or(0)),
        Json::Number(n) => SqlValue::Text(n.to_string()),
        Json::String(s) => SqlValue::Text(s.clone()),
        other => SqlValue::Text(other.to_string()),
    }
}

/// Restores a snapshot: site tables are emptied and refilled, per provider, atomically.
pub async fn restore(root: &Path, cfg: &crate::config::SystemConfig, data: &DataRegistry, id: &str) -> Result<String> {
    let base = crate::media::safe_join(&dir(root, cfg), id)?;
    if !base.join("snapshot.json").exists() {
        bail!("snapshot '{id}' not found");
    }
    let mut report = Vec::new();
    for (pid, db) in &data.providers {
        let file = base.join(format!("{pid}.jsonl"));
        let f = std::fs::File::open(&file).with_context(|| format!("snapshot has no data for provider '{pid}'"))?;
        let mut stmts: Vec<(String, Vec<SqlValue>)> = Vec::new();
        for t in tables(db).await? {
            stmts.push((format!("DELETE FROM {}", db.dialect().quote(&t)), vec![]));
        }
        let mut n = 0;
        for line in std::io::BufReader::new(f).lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            let v: Json = serde_json::from_str(&line)?;
            let t = v["t"].as_str().ok_or_else(|| anyhow!("bad snapshot line"))?;
            if !is_site_table(t) {
                bail!("snapshot references a foreign table '{t}'");
            }
            let row = v["r"].as_object().ok_or_else(|| anyhow!("bad snapshot row"))?;
            let cols: Vec<String> = row.keys().map(|k| db.dialect().quote(k)).collect();
            let params: Vec<SqlValue> = row.values().map(to_sql).collect();
            stmts.push((format!("INSERT INTO {} ({}) VALUES ({})", db.dialect().quote(t), cols.join(", "), vec!["?"; cols.len()].join(", ")), params));
            n += 1;
        }
        db.batch(&stmts).await?;
        report.push(format!("{pid}: {n} rows"));
    }
    crate::cache::global().flush_all();
    Ok(format!("restored {id}: {}", report.join(", ")))
}
