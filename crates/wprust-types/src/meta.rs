//! Typed metadata values (constitution 7.6).
//!
//! Every meta field has a declared [`ValueType`]; the value is stored in the
//! column of its type. On the wire (plugins, MCP, templates) values travel as
//! plain JSON and are coerced into the declared type, or rejected.

use crate::money::Money;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use std::str::FromStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ValueType {
    String,
    Int,
    Decimal,
    Bool,
    Datetime,
    Json,
    Money,
}

impl ValueType {
    pub fn as_str(&self) -> &'static str {
        match self {
            ValueType::String => "string",
            ValueType::Int => "int",
            ValueType::Decimal => "decimal",
            ValueType::Bool => "bool",
            ValueType::Datetime => "datetime",
            ValueType::Json => "json",
            ValueType::Money => "money",
        }
    }
    pub fn parse(s: &str) -> Option<ValueType> {
        Some(match s {
            "string" => ValueType::String,
            "int" => ValueType::Int,
            "decimal" => ValueType::Decimal,
            "bool" => ValueType::Bool,
            "datetime" => ValueType::Datetime,
            "json" => ValueType::Json,
            "money" => ValueType::Money,
            _ => return None,
        })
    }
}

/// A meta value already coerced to its type.
#[derive(Debug, Clone)]
pub enum MetaValue {
    String(String),
    Int(i64),
    Decimal(Decimal),
    Bool(bool),
    /// Normalised "YYYY-MM-DD HH:MM:SS" (UTC unless the field says otherwise).
    Datetime(String),
    Json(Json),
    Money(Money),
}

#[derive(Debug, thiserror::Error)]
#[error("value for '{key}' does not fit type {ty}: {reason}")]
pub struct CoerceError {
    pub key: String,
    pub ty: &'static str,
    pub reason: String,
}

impl MetaValue {
    pub fn value_type(&self) -> ValueType {
        match self {
            MetaValue::String(_) => ValueType::String,
            MetaValue::Int(_) => ValueType::Int,
            MetaValue::Decimal(_) => ValueType::Decimal,
            MetaValue::Bool(_) => ValueType::Bool,
            MetaValue::Datetime(_) => ValueType::Datetime,
            MetaValue::Json(_) => ValueType::Json,
            MetaValue::Money(_) => ValueType::Money,
        }
    }

    /// Coerces a JSON value into `ty`. Lenient where it is unambiguous
    /// ("42" -> int 42, "yes"/"1" -> true), strict where it is not.
    pub fn from_json(key: &str, ty: ValueType, v: &Json) -> Result<MetaValue, CoerceError> {
        let err = |reason: &str| CoerceError { key: key.to_string(), ty: ty.as_str(), reason: reason.to_string() };
        Ok(match ty {
            ValueType::String => match v {
                Json::String(s) => MetaValue::String(s.clone()),
                Json::Number(n) => MetaValue::String(n.to_string()),
                Json::Bool(b) => MetaValue::String(b.to_string()),
                _ => return Err(err("expected a string")),
            },
            ValueType::Int => match v {
                Json::Number(n) if n.is_i64() => MetaValue::Int(n.as_i64().unwrap_or_default()),
                Json::Number(n) if n.is_u64() => {
                    MetaValue::Int(i64::try_from(n.as_u64().unwrap_or_default()).map_err(|_| err("out of range"))?)
                }
                Json::String(s) => MetaValue::Int(s.trim().parse::<i64>().map_err(|_| err("not an integer"))?),
                Json::Bool(b) => MetaValue::Int(*b as i64),
                _ => return Err(err("expected an integer")),
            },
            ValueType::Decimal => match v {
                Json::String(s) => MetaValue::Decimal(Decimal::from_str(s.trim()).map_err(|_| err("not a decimal"))?),
                Json::Number(n) => {
                    // Integers are exact; JSON floats go through their shortest string form.
                    MetaValue::Decimal(Decimal::from_str(&n.to_string()).map_err(|_| err("not a decimal"))?)
                }
                _ => return Err(err("expected a decimal string")),
            },
            ValueType::Bool => match v {
                Json::Bool(b) => MetaValue::Bool(*b),
                Json::Number(n) => MetaValue::Bool(n.as_i64().unwrap_or(0) != 0),
                Json::String(s) => match s.trim().to_ascii_lowercase().as_str() {
                    "1" | "true" | "yes" | "on" => MetaValue::Bool(true),
                    "0" | "false" | "no" | "off" | "" => MetaValue::Bool(false),
                    _ => return Err(err("not a boolean")),
                },
                _ => return Err(err("expected a boolean")),
            },
            ValueType::Datetime => match v {
                Json::String(s) => MetaValue::Datetime(normalize_datetime(s).ok_or_else(|| err("not a date/time"))?),
                _ => return Err(err("expected 'YYYY-MM-DD HH:MM:SS'")),
            },
            ValueType::Json => MetaValue::Json(v.clone()),
            ValueType::Money => {
                MetaValue::Money(serde_json::from_value::<Money>(v.clone()).map_err(|e| err(&e.to_string()))?)
            }
        })
    }

    pub fn to_json(&self) -> Json {
        match self {
            MetaValue::String(s) => Json::String(s.clone()),
            MetaValue::Int(i) => Json::from(*i),
            MetaValue::Decimal(d) => Json::String(d.normalize().to_string()),
            MetaValue::Bool(b) => Json::Bool(*b),
            MetaValue::Datetime(s) => Json::String(s.clone()),
            MetaValue::Json(j) => j.clone(),
            MetaValue::Money(m) => serde_json::to_value(m).unwrap_or(Json::Null),
        }
    }
}

/// Accepts "YYYY-MM-DD", "YYYY-MM-DD HH:MM", "YYYY-MM-DD HH:MM:SS" and the ISO
/// "T" separator (with an optional trailing "Z"); returns "YYYY-MM-DD HH:MM:SS".
pub fn normalize_datetime(s: &str) -> Option<String> {
    let s = s.trim().trim_end_matches('Z').replace('T', " ");
    let (date, time) = match s.split_once(' ') {
        Some((d, t)) => (d.to_string(), t.to_string()),
        None => (s.clone(), "00:00:00".to_string()),
    };
    let dp: Vec<&str> = date.split('-').collect();
    if dp.len() != 3 {
        return None;
    }
    let y: u32 = dp[0].parse().ok()?;
    let m: u32 = dp[1].parse().ok()?;
    let d: u32 = dp[2].parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || y < 1000 {
        return None;
    }
    let time = time.split('.').next().unwrap_or("00:00:00");
    let tp: Vec<&str> = time.split(':').collect();
    let hh: u32 = tp.first().and_then(|x| x.parse().ok()).unwrap_or(0);
    let mm: u32 = tp.get(1).and_then(|x| x.parse().ok()).unwrap_or(0);
    let ss: u32 = tp.get(2).and_then(|x| x.parse().ok()).unwrap_or(0);
    if hh > 23 || mm > 59 || ss > 59 {
        return None;
    }
    Some(format!("{y:04}-{m:02}-{d:02} {hh:02}:{mm:02}:{ss:02}"))
}

/// Declaration of a meta field (from plugin.json / theme.json `meta_fields`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetaFieldDecl {
    /// Object kind: post, term, user, or a content type id (product, news...).
    pub object: String,
    pub key: String,
    #[serde(rename = "type")]
    pub ty: ValueType,
    #[serde(default)]
    pub indexed: bool,
    #[serde(default)]
    pub translatable: bool,
    #[serde(default)]
    pub label: Option<String>,
    /// Single value (default) or a list of values (several rows).
    #[serde(default)]
    pub multiple: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn coercion() {
        assert!(matches!(MetaValue::from_json("k", ValueType::Int, &json!("42")).unwrap(), MetaValue::Int(42)));
        assert!(MetaValue::from_json("k", ValueType::Int, &json!("4x")).is_err());
        assert!(matches!(MetaValue::from_json("k", ValueType::Bool, &json!("yes")).unwrap(), MetaValue::Bool(true)));
        let d = MetaValue::from_json("k", ValueType::Datetime, &json!("2026-10-05T10:20")).unwrap();
        assert_eq!(d.to_json(), json!("2026-10-05 10:20:00"));
        let m = MetaValue::from_json("k", ValueType::Money, &json!({"amount":"9.90","currency":"EUR"})).unwrap();
        assert_eq!(m.to_json(), json!({"amount":"9.9","currency":"EUR"}));
        assert!(MetaValue::from_json("k", ValueType::Money, &json!({"amount":9.9,"currency":"EUR"})).is_err());
    }
}
