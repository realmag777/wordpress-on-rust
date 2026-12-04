//! Typed metadata store (constitution 7.6): one row per value, the value in
//! the column of its type, translatable values with one row per language.

use crate::app::App;
use crate::db::Db;
use anyhow::{anyhow, Result};
use wprust_data::{Row, SqlValue};
use wprust_types::meta::{MetaValue, ValueType};
use wprust_types::Money;
use serde_json::Value as Json;
use std::collections::HashMap;

/// Which object a meta value belongs to.
#[derive(Debug, Clone)]
pub struct Obj<'a> {
    /// Table discriminator: "post", "term" or "user".
    pub table: &'a str,
    /// Declaration lookup key: the content type id for posts, "term" or "user".
    pub kind: &'a str,
    pub id: i64,
}

impl<'a> Obj<'a> {
    pub fn post(kind: &'a str, id: i64) -> Self {
        Obj { table: "post", kind, id }
    }
    pub fn term(id: i64) -> Self {
        Obj { table: "term", kind: "term", id }
    }
    pub fn user(id: i64) -> Self {
        Obj { table: "user", kind: "user", id }
    }
}

/// Resolves the declared type; undeclared keys behave like WordPress custom fields.
pub fn value_type(app: &App, obj: &Obj, key: &str, v: &Json) -> (ValueType, bool, bool) {
    match app.reg.meta_decl(obj.kind, key) {
        Some(d) => (d.ty, d.multiple, d.translatable),
        None => (if v.is_object() || v.is_array() { ValueType::Json } else { ValueType::String }, false, false),
    }
}

fn columns(v: &MetaValue) -> [SqlValue; 7] {
    let mut c: [SqlValue; 7] = Default::default();
    match v {
        MetaValue::String(s) => c[0] = SqlValue::Text(s.clone()),
        MetaValue::Int(i) => c[1] = SqlValue::Int(*i),
        MetaValue::Decimal(d) => c[2] = SqlValue::Decimal(*d),
        MetaValue::Bool(b) => c[3] = SqlValue::Bool(*b),
        MetaValue::Datetime(s) => c[4] = SqlValue::DateTime(s.clone()),
        MetaValue::Json(j) => c[5] = SqlValue::Text(j.to_string()),
        MetaValue::Money(m) => {
            c[2] = SqlValue::Decimal(m.amount());
            c[6] = SqlValue::Text(m.currency().as_str().to_string());
        }
    }
    c
}

/// Decodes a meta row back into JSON according to its stored type.
pub fn decode_row(r: &Row) -> Json {
    let ty = ValueType::parse(&r.str("value_type")).unwrap_or(ValueType::String);
    match ty {
        ValueType::String => r.opt_str("v_string").map(Json::String).unwrap_or(Json::Null),
        ValueType::Int => r.opt_i64("v_int").map(Json::from).unwrap_or(Json::Null),
        ValueType::Decimal => r.get("v_decimal").as_decimal().map(|d| Json::String(d.normalize().to_string())).unwrap_or(Json::Null),
        ValueType::Bool => r.get("v_bool").as_bool().map(Json::Bool).unwrap_or(Json::Null),
        ValueType::Datetime => r.opt_str("v_datetime").map(Json::String).unwrap_or(Json::Null),
        ValueType::Json => r.opt_str("v_json").and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Json::Null),
        ValueType::Money => {
            let amount = r.get("v_decimal").as_decimal();
            let cur = r.opt_str("v_currency");
            match (amount, cur.and_then(|c| wprust_types::Currency::parse(&c).ok())) {
                (Some(a), Some(c)) => serde_json::to_value(Money::new(a, c)).unwrap_or(Json::Null),
                _ => Json::Null,
            }
        }
    }
}

const COLS: &str = "meta_key, value_type, lang, v_string, v_int, v_decimal, v_bool, v_datetime, v_json, v_currency";

/// Sets a value (replaces previous values of the key for that language).
/// `Json::Null` deletes the key.
pub async fn set(app: &App, db: &Db, obj: &Obj<'_>, key: &str, value: &Json, lang: Option<&str>) -> Result<()> {
    let (ty, multiple, translatable) = value_type(app, obj, key, value);
    let lang = if translatable { lang.filter(|l| *l != app.cfg().site.default_language) } else { None };
    let mut stmts: Vec<(String, Vec<SqlValue>)> = Vec::new();
    match lang {
        Some(l) => stmts.push((
            "DELETE FROM bs_meta WHERE object_type = ? AND object_id = ? AND meta_key = ? AND lang = ?".into(),
            vec![obj.table.into(), obj.id.into(), key.into(), l.into()],
        )),
        None => stmts.push((
            "DELETE FROM bs_meta WHERE object_type = ? AND object_id = ? AND meta_key = ? AND lang IS NULL".into(),
            vec![obj.table.into(), obj.id.into(), key.into()],
        )),
    }
    if !value.is_null() {
        let values: Vec<Json> = if multiple { value.as_array().cloned().unwrap_or_else(|| vec![value.clone()]) } else { vec![value.clone()] };
        for v in values {
            let typed = MetaValue::from_json(key, ty, &v).map_err(|e| anyhow!("{e}"))?;
            let mut params: Vec<SqlValue> = vec![obj.table.into(), obj.id.into(), key.into(), ty.as_str().into(), lang.map(String::from).into()];
            params.extend(columns(&typed));
            stmts.push((
                format!("INSERT INTO bs_meta (object_type, object_id, {COLS}) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"),
                params,
            ));
        }
    }
    db.batch(&stmts).await?;
    Ok(())
}

pub async fn get(app: &App, db: &Db, obj: &Obj<'_>, key: &str, lang: Option<&str>) -> Result<Json> {
    let rows = db
        .query(
            &format!("SELECT {COLS} FROM bs_meta WHERE object_type = ? AND object_id = ? AND meta_key = ? ORDER BY id"),
            &[obj.table.into(), obj.id.into(), key.into()],
        )
        .await?;
    Ok(pick(app, obj, key, &rows, lang))
}

fn pick(app: &App, obj: &Obj, key: &str, rows: &[Row], lang: Option<&str>) -> Json {
    let multiple = app.reg.meta_decl(obj.kind, key).map(|d| d.multiple).unwrap_or(false);
    let lang_rows: Vec<&Row> = match lang {
        Some(l) => rows.iter().filter(|r| r.opt_str("lang").as_deref() == Some(l)).collect(),
        None => Vec::new(),
    };
    let base: Vec<&Row> = rows.iter().filter(|r| r.get("lang").is_null()).collect();
    let chosen = if lang_rows.is_empty() { base } else { lang_rows };
    if multiple {
        Json::Array(chosen.iter().map(|r| decode_row(r)).collect())
    } else {
        chosen.first().map(|r| decode_row(r)).unwrap_or(Json::Null)
    }
}

/// All meta of several objects at once: id -> key -> value.
pub async fn load_many(app: &App, db: &Db, table: &str, kinds: &HashMap<i64, String>, lang: Option<&str>) -> Result<HashMap<i64, serde_json::Map<String, Json>>> {
    let mut out: HashMap<i64, serde_json::Map<String, Json>> = HashMap::new();
    if kinds.is_empty() {
        return Ok(out);
    }
    let ids: Vec<i64> = kinds.keys().copied().collect();
    let ph = vec!["?"; ids.len()].join(",");
    let mut params: Vec<SqlValue> = vec![table.into()];
    params.extend(ids.iter().map(|i| SqlValue::Int(*i)));
    let rows = db
        .query(&format!("SELECT object_id, {COLS} FROM bs_meta WHERE object_type = ? AND object_id IN ({ph}) ORDER BY id"), &params)
        .await?;
    let mut grouped: HashMap<(i64, String), Vec<Row>> = HashMap::new();
    for r in rows {
        grouped.entry((r.i64("object_id"), r.str("meta_key"))).or_default().push(r);
    }
    for ((id, key), rows) in grouped {
        let kind = kinds.get(&id).cloned().unwrap_or_default();
        let obj = Obj { table, kind: &kind, id };
        out.entry(id).or_default().insert(key.clone(), pick(app, &obj, &key, &rows, lang));
    }
    Ok(out)
}

pub async fn delete_all(db: &Db, table: &str, id: i64) -> Result<()> {
    db.execute("DELETE FROM bs_meta WHERE object_type = ? AND object_id = ?", &[table.into(), id.into()]).await?;
    Ok(())
}

/// SQL column to compare for a value type.
pub fn column_for(ty: ValueType) -> &'static str {
    match ty {
        ValueType::String => "v_string",
        ValueType::Int => "v_int",
        ValueType::Decimal | ValueType::Money => "v_decimal",
        ValueType::Bool => "v_bool",
        ValueType::Datetime => "v_datetime",
        ValueType::Json => "v_json",
    }
}
