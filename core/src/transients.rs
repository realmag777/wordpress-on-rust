//! Temporary data with a mandatory lifetime (constitution 7.13). Stored apart
//! from settings; the cleaner removes expired and idle entries.

use crate::db::Db;
use anyhow::{bail, Result};
use wprust_data::SqlValue;
use serde_json::Value as Json;

pub const MAX_TTL_SECS: u64 = 60 * 60 * 24 * 30;

pub async fn get(db: &Db, key: &str) -> Result<Option<Json>> {
    let rows = db.query("SELECT value, expires_at FROM bs_transients WHERE tkey = ?", &[key.into()]).await?;
    let Some(r) = rows.first() else { return Ok(None) };
    if r.str("expires_at") < crate::util::now() {
        db.execute("DELETE FROM bs_transients WHERE tkey = ?", &[key.into()]).await?;
        return Ok(None);
    }
    Ok(serde_json::from_str(&r.str("value")).ok())
}

pub async fn set(db: &Db, owner: &str, key: &str, value: &Json, ttl_secs: u64) -> Result<()> {
    if ttl_secs == 0 {
        bail!("a transient must have a lifetime (ttl > 0)");
    }
    if ttl_secs > MAX_TTL_SECS {
        bail!("transient lifetime is limited to 30 days; use settings or meta for durable data");
    }
    if key.len() > 191 {
        bail!("transient key is too long");
    }
    let sql = db.dialect().upsert("bs_transients", &["tkey", "owner", "value", "expires_at", "updated_at"], &["tkey"]);
    db.execute(
        &sql,
        &[
            key.into(),
            owner.into(),
            SqlValue::Text(value.to_string()),
            SqlValue::DateTime(crate::util::now_plus_secs(ttl_secs as i64)),
            SqlValue::DateTime(crate::util::now()),
        ],
    )
    .await?;
    Ok(())
}

pub async fn delete(db: &Db, key: &str) -> Result<()> {
    db.execute("DELETE FROM bs_transients WHERE tkey = ?", &[key.into()]).await?;
    Ok(())
}

/// Removes expired entries and entries not updated for `max_idle_days`.
pub async fn cleanup(db: &Db, max_idle_days: i64) -> Result<u64> {
    let r = db
        .execute(
            "DELETE FROM bs_transients WHERE expires_at < ? OR updated_at < ?",
            &[SqlValue::DateTime(crate::util::now()), SqlValue::DateTime(crate::util::now_minus_days(max_idle_days))],
        )
        .await?;
    Ok(r.rows_affected)
}
