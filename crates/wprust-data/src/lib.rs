//! Data provider interface (constitution 7.5).
//!
//! The mechanism lives here and in the core; the drivers live in `providers/`.
//! A provider executes portable SQL produced by the core through a [`Dialect`].
//! The schema DSL ([`Table`]) is deserializable, so plugins can declare their
//! own tables in `plugin.json` and the core creates them in any provider.

use async_trait::async_trait;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Debug, thiserror::Error)]
pub enum DataError {
    #[error("database error: {0}")]
    Db(String),
    #[error("connection error: {0}")]
    Connect(String),
    #[error("column '{0}' not found")]
    NoColumn(String),
    #[error("{0}")]
    Other(String),
}

pub type DataResult<T> = Result<T, DataError>;

/// A value bound into or read out of SQL.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum SqlValue {
    #[default]
    Null,
    Int(i64),
    /// Only produced when reading REAL columns; the core never writes floats.
    Float(f64),
    Decimal(Decimal),
    Text(String),
    Bool(bool),
    /// "YYYY-MM-DD HH:MM:SS"
    DateTime(String),
    Bytes(Vec<u8>),
}

impl SqlValue {
    pub fn is_null(&self) -> bool {
        matches!(self, SqlValue::Null)
    }
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            SqlValue::Int(i) => Some(*i),
            SqlValue::Bool(b) => Some(*b as i64),
            SqlValue::Decimal(d) => d.to_string().split('.').next().and_then(|s| s.parse().ok()),
            SqlValue::Text(s) => s.trim().parse().ok(),
            SqlValue::Float(f) => Some(*f as i64),
            _ => None,
        }
    }
    pub fn as_string(&self) -> Option<String> {
        match self {
            SqlValue::Null => None,
            SqlValue::Int(i) => Some(i.to_string()),
            SqlValue::Float(f) => Some(f.to_string()),
            SqlValue::Decimal(d) => Some(d.normalize().to_string()),
            SqlValue::Text(s) | SqlValue::DateTime(s) => Some(s.clone()),
            SqlValue::Bool(b) => Some(if *b { "1".into() } else { "0".into() }),
            SqlValue::Bytes(b) => Some(String::from_utf8_lossy(b).into_owned()),
        }
    }
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            SqlValue::Bool(b) => Some(*b),
            SqlValue::Int(i) => Some(*i != 0),
            SqlValue::Text(s) => Some(s == "1" || s.eq_ignore_ascii_case("true")),
            _ => None,
        }
    }
    pub fn as_decimal(&self) -> Option<Decimal> {
        use std::str::FromStr;
        match self {
            SqlValue::Decimal(d) => Some(*d),
            SqlValue::Int(i) => Some(Decimal::from(*i)),
            SqlValue::Text(s) => Decimal::from_str(s.trim()).ok(),
            SqlValue::Float(f) => Decimal::from_str(&f.to_string()).ok(),
            _ => None,
        }
    }
}

impl From<i64> for SqlValue {
    fn from(v: i64) -> Self {
        SqlValue::Int(v)
    }
}
impl From<i32> for SqlValue {
    fn from(v: i32) -> Self {
        SqlValue::Int(v as i64)
    }
}
impl From<u32> for SqlValue {
    fn from(v: u32) -> Self {
        SqlValue::Int(v as i64)
    }
}
impl From<bool> for SqlValue {
    fn from(v: bool) -> Self {
        SqlValue::Bool(v)
    }
}
impl From<&str> for SqlValue {
    fn from(v: &str) -> Self {
        SqlValue::Text(v.to_string())
    }
}
impl From<String> for SqlValue {
    fn from(v: String) -> Self {
        SqlValue::Text(v)
    }
}
impl From<&String> for SqlValue {
    fn from(v: &String) -> Self {
        SqlValue::Text(v.clone())
    }
}
impl From<Decimal> for SqlValue {
    fn from(v: Decimal) -> Self {
        SqlValue::Decimal(v)
    }
}
impl<T: Into<SqlValue>> From<Option<T>> for SqlValue {
    fn from(v: Option<T>) -> Self {
        match v {
            Some(x) => x.into(),
            None => SqlValue::Null,
        }
    }
}

/// One result row.
#[derive(Debug, Clone)]
pub struct Row {
    pub columns: Arc<Vec<String>>,
    pub values: Vec<SqlValue>,
}

impl Row {
    pub fn get(&self, col: &str) -> &SqlValue {
        static NULL: SqlValue = SqlValue::Null;
        match self.columns.iter().position(|c| c.eq_ignore_ascii_case(col)) {
            Some(i) => &self.values[i],
            None => &NULL,
        }
    }
    pub fn i64(&self, col: &str) -> i64 {
        self.get(col).as_i64().unwrap_or(0)
    }
    pub fn opt_i64(&self, col: &str) -> Option<i64> {
        self.get(col).as_i64()
    }
    pub fn str(&self, col: &str) -> String {
        self.get(col).as_string().unwrap_or_default()
    }
    pub fn opt_str(&self, col: &str) -> Option<String> {
        self.get(col).as_string()
    }
    pub fn bool(&self, col: &str) -> bool {
        self.get(col).as_bool().unwrap_or(false)
    }
    pub fn to_json(&self) -> serde_json::Value {
        let mut m = serde_json::Map::new();
        for (c, v) in self.columns.iter().zip(self.values.iter()) {
            let j = match v {
                SqlValue::Null => serde_json::Value::Null,
                SqlValue::Int(i) => (*i).into(),
                SqlValue::Bool(b) => (*b).into(),
                SqlValue::Float(f) => serde_json::Number::from_f64(*f).map(Into::into).unwrap_or_default(),
                other => other.as_string().map(Into::into).unwrap_or_default(),
            };
            m.insert(c.clone(), j);
        }
        serde_json::Value::Object(m)
    }
}

#[derive(Debug, Clone, Default)]
pub struct ExecResult {
    pub rows_affected: u64,
    pub last_insert_id: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Dialect {
    MariaDb,
    Sqlite,
}

/// A data provider (driver). Implementations live in `providers/<id>/`.
#[async_trait]
pub trait DataProvider: Send + Sync {
    fn id(&self) -> &str;
    fn dialect(&self) -> Dialect;
    async fn execute(&self, sql: &str, params: &[SqlValue]) -> DataResult<ExecResult>;
    async fn query(&self, sql: &str, params: &[SqlValue]) -> DataResult<Vec<Row>>;
    /// Runs several statements atomically.
    async fn batch(&self, stmts: &[(String, Vec<SqlValue>)]) -> DataResult<()>;
    async fn close(&self);
}

// ---------------------------------------------------------------------------
// Portable schema DSL
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum ColType {
    /// Auto-increment 64-bit primary key.
    Id,
    Bigint,
    Int,
    Bool,
    Decimal,
    Datetime,
    Varchar(u32),
    Char(u32),
    Text,
    Longtext,
    Json,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Column {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: ColType,
    #[serde(default)]
    pub nullable: bool,
    /// SQL literal used as DEFAULT (portable values only: numbers, quoted strings).
    #[serde(default)]
    pub default: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Index {
    pub name: String,
    /// Column names; "col(191)" sets a prefix length (ignored by SQLite).
    pub columns: Vec<String>,
    #[serde(default)]
    pub unique: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Table {
    pub name: String,
    pub columns: Vec<Column>,
    /// Composite primary key when there is no `id` column.
    #[serde(default)]
    pub primary_key: Vec<String>,
    #[serde(default)]
    pub indexes: Vec<Index>,
}

pub fn col(name: &str, ty: ColType) -> Column {
    Column { name: name.into(), ty, nullable: false, default: None }
}
pub fn col_null(name: &str, ty: ColType) -> Column {
    Column { name: name.into(), ty, nullable: true, default: None }
}
pub fn col_def(name: &str, ty: ColType, default: &str) -> Column {
    Column { name: name.into(), ty, nullable: false, default: Some(default.into()) }
}
pub fn idx(name: &str, cols: &[&str]) -> Index {
    Index { name: name.into(), columns: cols.iter().map(|s| s.to_string()).collect(), unique: false }
}
pub fn uniq(name: &str, cols: &[&str]) -> Index {
    Index { name: name.into(), columns: cols.iter().map(|s| s.to_string()).collect(), unique: true }
}

fn split_prefix(c: &str) -> (&str, Option<&str>) {
    match c.split_once('(') {
        Some((n, rest)) => (n.trim(), Some(rest.trim_end_matches(')'))),
        None => (c.trim(), None),
    }
}

impl Dialect {
    fn col_sql(&self, c: &Column) -> String {
        let ty = match (self, &c.ty) {
            (Dialect::MariaDb, ColType::Id) => "BIGINT NOT NULL AUTO_INCREMENT".to_string(),
            (Dialect::Sqlite, ColType::Id) => "INTEGER PRIMARY KEY AUTOINCREMENT".to_string(),
            (Dialect::MariaDb, ColType::Bigint) => "BIGINT".into(),
            (Dialect::MariaDb, ColType::Int) => "INT".into(),
            (Dialect::MariaDb, ColType::Bool) => "TINYINT(1)".into(),
            (Dialect::MariaDb, ColType::Decimal) => "DECIMAL(30,10)".into(),
            (Dialect::MariaDb, ColType::Datetime) => "DATETIME".into(),
            (Dialect::MariaDb, ColType::Varchar(n)) => format!("VARCHAR({n})"),
            (Dialect::MariaDb, ColType::Char(n)) => format!("CHAR({n})"),
            (Dialect::MariaDb, ColType::Text) => "TEXT".into(),
            (Dialect::MariaDb, ColType::Longtext) => "LONGTEXT".into(),
            (Dialect::MariaDb, ColType::Json) => "LONGTEXT".into(),
            (Dialect::Sqlite, ColType::Bigint | ColType::Int | ColType::Bool) => "INTEGER".into(),
            // Decimals are kept as exact text in SQLite and compared through CAST.
            (Dialect::Sqlite, ColType::Decimal) => "TEXT".into(),
            (Dialect::Sqlite, _) => "TEXT".into(),
        };
        if c.ty == ColType::Id {
            return format!("{} {}", self.quote(&c.name), ty);
        }
        let mut s = format!("{} {}", self.quote(&c.name), ty);
        if !c.nullable {
            s.push_str(" NOT NULL");
        }
        if let Some(d) = &c.default {
            s.push_str(" DEFAULT ");
            s.push_str(d);
        }
        s
    }

    pub fn quote(&self, ident: &str) -> String {
        match self {
            Dialect::MariaDb => format!("`{ident}`"),
            Dialect::Sqlite => format!("\"{ident}\""),
        }
    }

    /// DDL statements creating the table and its indexes (idempotent).
    pub fn create_table(&self, t: &Table) -> Vec<String> {
        let mut parts: Vec<String> = t.columns.iter().map(|c| self.col_sql(c)).collect();
        let has_id = t.columns.iter().any(|c| c.ty == ColType::Id);
        if *self == Dialect::MariaDb && has_id {
            let idc = t.columns.iter().find(|c| c.ty == ColType::Id).map(|c| c.name.clone()).unwrap_or_default();
            parts.push(format!("PRIMARY KEY ({})", self.quote(&idc)));
        }
        if !t.primary_key.is_empty() {
            let cols: Vec<String> = t
                .primary_key
                .iter()
                .map(|c| {
                    let (n, p) = split_prefix(c);
                    match (self, p) {
                        (Dialect::MariaDb, Some(p)) => format!("{}({p})", self.quote(n)),
                        _ => self.quote(n),
                    }
                })
                .collect();
            parts.push(format!("PRIMARY KEY ({})", cols.join(", ")));
        }
        let mut out = Vec::new();
        match self {
            Dialect::MariaDb => {
                for i in &t.indexes {
                    let cols: Vec<String> = i
                        .columns
                        .iter()
                        .map(|c| {
                            let (n, p) = split_prefix(c);
                            match p {
                                Some(p) => format!("{}({p})", self.quote(n)),
                                None => self.quote(n),
                            }
                        })
                        .collect();
                    parts.push(format!(
                        "{}KEY {} ({})",
                        if i.unique { "UNIQUE " } else { "" },
                        self.quote(&i.name),
                        cols.join(", ")
                    ));
                }
                out.push(format!(
                    "CREATE TABLE IF NOT EXISTS {} (\n  {}\n) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
                    self.quote(&t.name),
                    parts.join(",\n  ")
                ));
            }
            Dialect::Sqlite => {
                out.push(format!("CREATE TABLE IF NOT EXISTS {} (\n  {}\n)", self.quote(&t.name), parts.join(",\n  ")));
                for i in &t.indexes {
                    let cols: Vec<String> = i.columns.iter().map(|c| self.quote(split_prefix(c).0)).collect();
                    out.push(format!(
                        "CREATE {}INDEX IF NOT EXISTS {} ON {} ({})",
                        if i.unique { "UNIQUE " } else { "" },
                        self.quote(&format!("{}_{}", t.name, i.name)),
                        self.quote(&t.name),
                        cols.join(", ")
                    ));
                }
            }
        }
        out
    }

    /// `INSERT ... ON DUPLICATE/CONFLICT ... UPDATE` for the given unique key.
    pub fn upsert(&self, table: &str, cols: &[&str], key: &[&str]) -> String {
        let qcols: Vec<String> = cols.iter().map(|c| self.quote(c)).collect();
        let ph: Vec<&str> = cols.iter().map(|_| "?").collect();
        let updates: Vec<&&str> = cols.iter().filter(|c| !key.contains(c)).collect();
        match self {
            Dialect::MariaDb => {
                let set: Vec<String> =
                    updates.iter().map(|c| format!("{0}=VALUES({0})", self.quote(c))).collect();
                format!(
                    "INSERT INTO {} ({}) VALUES ({}) ON DUPLICATE KEY UPDATE {}",
                    self.quote(table),
                    qcols.join(", "),
                    ph.join(", "),
                    if set.is_empty() { format!("{0}={0}", self.quote(key[0])) } else { set.join(", ") }
                )
            }
            Dialect::Sqlite => {
                let set: Vec<String> = updates.iter().map(|c| format!("{0}=excluded.{0}", self.quote(c))).collect();
                let qkey: Vec<String> = key.iter().map(|c| self.quote(c)).collect();
                format!(
                    "INSERT INTO {} ({}) VALUES ({}) ON CONFLICT ({}) DO {}",
                    self.quote(table),
                    qcols.join(", "),
                    ph.join(", "),
                    qkey.join(", "),
                    if set.is_empty() { "NOTHING".to_string() } else { format!("UPDATE SET {}", set.join(", ")) }
                )
            }
        }
    }

    /// Expression that compares a decimal column numerically.
    pub fn decimal_expr(&self, col: &str) -> String {
        match self {
            Dialect::MariaDb => col.to_string(),
            Dialect::Sqlite => format!("CAST({col} AS REAL)"),
        }
    }

    pub fn random(&self) -> &'static str {
        match self {
            Dialect::MariaDb => "RAND()",
            Dialect::Sqlite => "RANDOM()",
        }
    }

    /// Case-insensitive LIKE.
    pub fn ilike(&self, expr: &str) -> String {
        match self {
            Dialect::MariaDb => format!("{expr} LIKE ?"),
            Dialect::Sqlite => format!("{expr} LIKE ? COLLATE NOCASE"),
        }
    }

    /// Expression extracting "YYYY-MM" from a datetime column.
    pub fn year_month(&self, col: &str) -> String {
        match self {
            Dialect::MariaDb => format!("DATE_FORMAT({col}, '%Y-%m')"),
            Dialect::Sqlite => format!("substr({col}, 1, 7)"),
        }
    }

    /// Lists existing tables (to detect a fresh database).
    pub fn list_tables_sql(&self) -> &'static str {
        match self {
            Dialect::MariaDb => "SELECT table_name AS name FROM information_schema.tables WHERE table_schema = DATABASE()",
            Dialect::Sqlite => "SELECT name FROM sqlite_master WHERE type='table'",
        }
    }
}

/// Escapes LIKE wildcards in user input.
pub fn like_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ddl_both_dialects() {
        let t = Table {
            name: "bs_demo".into(),
            columns: vec![col("id", ColType::Id), col("k", ColType::Varchar(64)), col_null("v", ColType::Decimal)],
            primary_key: vec![],
            indexes: vec![uniq("k", &["k"]), idx("kv", &["k", "v"])],
        };
        let m = Dialect::MariaDb.create_table(&t);
        assert_eq!(m.len(), 1);
        assert!(m[0].contains("AUTO_INCREMENT") && m[0].contains("UNIQUE KEY `k`"));
        let s = Dialect::Sqlite.create_table(&t);
        assert_eq!(s.len(), 3);
        assert!(s[0].contains("AUTOINCREMENT"));
    }

    #[test]
    fn upserts() {
        let m = Dialect::MariaDb.upsert("t", &["a", "b"], &["a"]);
        assert!(m.ends_with("ON DUPLICATE KEY UPDATE `b`=VALUES(`b`)"));
        let s = Dialect::Sqlite.upsert("t", &["a", "b"], &["a"]);
        assert!(s.ends_with("ON CONFLICT (\"a\") DO UPDATE SET \"b\"=excluded.\"b\""));
    }
}
