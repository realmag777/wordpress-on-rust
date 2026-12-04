//! Typed settings store (constitution 7.11).
//!
//! Settings are declared (core, plugins, theme customizer) with a type and a
//! default. Declared groups are loaded into memory once at start and updated
//! on change; there is no "autoload everything" table.

use crate::db::Db;
use crate::registry::Registry;
use anyhow::{anyhow, Result};
use wprust_data::SqlValue;
use wprust_types::meta::MetaValue;
use serde_json::Value as Json;
use std::collections::HashMap;
use std::sync::RwLock;

pub struct Settings {
    cache: RwLock<HashMap<(String, String), Json>>,
}

impl Settings {
    pub async fn load(db: &Db, reg: &Registry) -> Result<Settings> {
        let groups: std::collections::BTreeSet<String> = reg.settings.keys().map(|(g, _)| g.clone()).collect();
        let mut cache = HashMap::new();
        for r in db.query("SELECT grp, name, value FROM bs_settings", &[]).await? {
            let g = r.str("grp");
            if !groups.contains(&g) && g != "core" {
                continue;
            }
            let v: Json = serde_json::from_str(&r.str("value")).unwrap_or(Json::Null);
            cache.insert((g, r.str("name")), v);
        }
        Ok(Settings { cache: RwLock::new(cache) })
    }

    /// Value or the declared default.
    pub fn get(&self, reg: &Registry, group: &str, key: &str) -> Json {
        if let Some(v) = self.cache.read().ok().and_then(|c| c.get(&(group.to_string(), key.to_string())).cloned()) {
            return v;
        }
        reg.setting(group, key).map(|d| d.default.clone()).unwrap_or(Json::Null)
    }

    pub fn get_str(&self, reg: &Registry, group: &str, key: &str) -> String {
        match self.get(reg, group, key) {
            Json::String(s) => s,
            Json::Null => String::new(),
            other => other.to_string(),
        }
    }

    pub fn get_i64(&self, reg: &Registry, group: &str, key: &str) -> i64 {
        let v = self.get(reg, group, key);
        v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse().ok())).unwrap_or(0)
    }

    pub fn get_bool(&self, reg: &Registry, group: &str, key: &str) -> bool {
        let v = self.get(reg, group, key);
        v.as_bool().unwrap_or_else(|| v.as_i64().map(|i| i != 0).unwrap_or(false))
    }

    /// Stores a declared setting after coercing it to its type.
    pub async fn set(&self, db: &Db, reg: &Registry, group: &str, key: &str, value: &Json) -> Result<Json> {
        let decl = reg.setting(group, key).ok_or_else(|| anyhow!("setting {group}.{key} is not declared"))?;
        let typed = MetaValue::from_json(&format!("{group}.{key}"), decl.ty, value).map_err(|e| anyhow!("{e}"))?;
        let v = typed.to_json();
        self.write(db, group, key, decl.ty.as_str(), &v).await?;
        Ok(v)
    }

    /// Internal core values (secret, install flags) that are not user settings.
    pub async fn set_internal(&self, db: &Db, key: &str, value: &Json) -> Result<()> {
        self.write(db, "core", key, "json", value).await
    }

    pub fn get_internal(&self, key: &str) -> Json {
        self.cache.read().ok().and_then(|c| c.get(&("core".to_string(), key.to_string())).cloned()).unwrap_or(Json::Null)
    }

    async fn write(&self, db: &Db, group: &str, key: &str, ty: &str, v: &Json) -> Result<()> {
        let sql = db.dialect().upsert("bs_settings", &["grp", "name", "value_type", "value"], &["grp", "name"]);
        db.execute(&sql, &[group.into(), key.into(), ty.into(), SqlValue::Text(v.to_string())]).await?;
        if let Ok(mut c) = self.cache.write() {
            c.insert((group.to_string(), key.to_string()), v.clone());
        }
        crate::cache::global().flush_tags(&["content".to_string(), format!("settings:{group}")]);
        Ok(())
    }

    /// All values of a group (declared defaults filled in).
    pub fn group(&self, reg: &Registry, group: &str) -> serde_json::Map<String, Json> {
        let mut m = serde_json::Map::new();
        for ((g, k), _) in reg.settings.iter() {
            if g == group {
                m.insert(k.clone(), self.get(reg, g, k));
            }
        }
        m
    }
}

/// Per-site secret for nonces; created once.
pub async fn ensure_secret(db: &Db) -> Result<String> {
    let rows = db.query("SELECT value FROM bs_settings WHERE grp = 'core' AND name = 'secret'", &[]).await?;
    if let Some(r) = rows.first() {
        if let Ok(Json::String(s)) = serde_json::from_str::<Json>(&r.str("value")) {
            return Ok(s);
        }
    }
    let s = crate::util::random_hex(32);
    let sql = db.dialect().upsert("bs_settings", &["grp", "name", "value_type", "value"], &["grp", "name"]);
    db.execute(&sql, &["core".into(), "secret".into(), "string".into(), SqlValue::Text(Json::String(s.clone()).to_string())]).await?;
    Ok(s)
}
