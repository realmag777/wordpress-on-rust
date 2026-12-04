//! MariaDB / MySQL provider built on sqlx (pure Rust driver).
#![forbid(unsafe_code)]

use async_trait::async_trait;
use wprust_data::{DataError, DataProvider, DataResult, Dialect, ExecResult, Row, SqlValue};
use sqlx::mysql::{MySqlArguments, MySqlPoolOptions, MySqlRow};
use sqlx::query::Query;
// SQL reaches a provider only from the core query builder, with every value bound as a parameter
// (plugins never send SQL), so it is passed to sqlx as audited.
use sqlx::AssertSqlSafe;
use sqlx::{Column, MySql, MySqlPool, Row as _, TypeInfo, ValueRef};
use std::sync::Arc;

pub struct MariaDbProvider {
    pool: MySqlPool,
}

impl MariaDbProvider {
    pub async fn connect(dsn: &str) -> DataResult<Self> {
        let pool = MySqlPoolOptions::new()
            .max_connections(16)
            .acquire_timeout(std::time::Duration::from_secs(10))
            .connect(dsn)
            .await
            .map_err(|e| DataError::Connect(e.to_string()))?;
        sqlx::query("SET time_zone = '+00:00'")
            .execute(&pool)
            .await
            .map_err(|e| DataError::Connect(e.to_string()))?;
        Ok(MariaDbProvider { pool })
    }
}

fn bind<'q>(mut q: Query<'q, MySql, MySqlArguments>, params: &'q [SqlValue]) -> Query<'q, MySql, MySqlArguments> {
    for p in params {
        q = match p {
            SqlValue::Null => q.bind(None::<String>),
            SqlValue::Int(i) => q.bind(*i),
            SqlValue::Float(f) => q.bind(*f),
            SqlValue::Decimal(d) => q.bind(*d),
            SqlValue::Text(s) => q.bind(s.as_str()),
            SqlValue::Bool(b) => q.bind(*b),
            SqlValue::DateTime(s) => q.bind(s.as_str()),
            SqlValue::Bytes(b) => q.bind(b.as_slice()),
        };
    }
    q
}

fn decode(row: &MySqlRow, i: usize) -> SqlValue {
    let raw = match row.try_get_raw(i) {
        Ok(r) => r,
        Err(_) => return SqlValue::Null,
    };
    if raw.is_null() {
        return SqlValue::Null;
    }
    let tname = raw.type_info().name().to_ascii_uppercase();
    let t = tname.as_str();
    if t == "BOOLEAN" {
        return row.try_get::<bool, _>(i).map(SqlValue::Bool).unwrap_or(SqlValue::Null);
    }
    if t.contains("INT") {
        if t.contains("UNSIGNED") {
            return row.try_get::<u64, _>(i).map(|v| SqlValue::Int(v as i64)).unwrap_or(SqlValue::Null);
        }
        return row
            .try_get::<i64, _>(i)
            .or_else(|_| row.try_get::<i32, _>(i).map(|v| v as i64))
            .or_else(|_| row.try_get::<i16, _>(i).map(|v| v as i64))
            .or_else(|_| row.try_get::<i8, _>(i).map(|v| v as i64))
            .map(SqlValue::Int)
            .unwrap_or(SqlValue::Null);
    }
    if t == "DECIMAL" {
        return row.try_get::<rust_decimal::Decimal, _>(i).map(SqlValue::Decimal).unwrap_or(SqlValue::Null);
    }
    if t == "DOUBLE" || t == "FLOAT" {
        return row
            .try_get::<f64, _>(i)
            .or_else(|_| row.try_get::<f32, _>(i).map(|v| v as f64))
            .map(SqlValue::Float)
            .unwrap_or(SqlValue::Null);
    }
    if t == "DATETIME" || t == "TIMESTAMP" {
        return row
            .try_get::<chrono::NaiveDateTime, _>(i)
            .map(|d| SqlValue::DateTime(d.format("%Y-%m-%d %H:%M:%S").to_string()))
            .unwrap_or(SqlValue::Null);
    }
    if t == "DATE" {
        return row
            .try_get::<chrono::NaiveDate, _>(i)
            .map(|d| SqlValue::DateTime(d.format("%Y-%m-%d 00:00:00").to_string()))
            .unwrap_or(SqlValue::Null);
    }
    if let Ok(s) = row.try_get::<String, _>(i) {
        return SqlValue::Text(s);
    }
    if let Ok(b) = row.try_get::<Vec<u8>, _>(i) {
        return match String::from_utf8(b) {
            Ok(s) => SqlValue::Text(s),
            Err(e) => SqlValue::Bytes(e.into_bytes()),
        };
    }
    SqlValue::Null
}

fn to_rows(rows: Vec<MySqlRow>) -> Vec<Row> {
    let Some(first) = rows.first() else { return Vec::new() };
    let cols: Arc<Vec<String>> = Arc::new(first.columns().iter().map(|c| c.name().to_string()).collect());
    rows.iter()
        .map(|r| Row { columns: cols.clone(), values: (0..cols.len()).map(|i| decode(r, i)).collect() })
        .collect()
}

#[async_trait]
impl DataProvider for MariaDbProvider {
    fn id(&self) -> &str {
        "mariadb"
    }
    fn dialect(&self) -> Dialect {
        Dialect::MariaDb
    }
    async fn execute(&self, sql: &str, params: &[SqlValue]) -> DataResult<ExecResult> {
        let r = bind(sqlx::query(AssertSqlSafe(&sql[..])), params)
            .execute(&self.pool)
            .await
            .map_err(|e| DataError::Db(format!("{e} [{sql}]")))?;
        Ok(ExecResult { rows_affected: r.rows_affected(), last_insert_id: r.last_insert_id() as i64 })
    }
    async fn query(&self, sql: &str, params: &[SqlValue]) -> DataResult<Vec<Row>> {
        let rows = bind(sqlx::query(AssertSqlSafe(&sql[..])), params)
            .fetch_all(&self.pool)
            .await
            .map_err(|e| DataError::Db(format!("{e} [{sql}]")))?;
        Ok(to_rows(rows))
    }
    async fn batch(&self, stmts: &[(String, Vec<SqlValue>)]) -> DataResult<()> {
        let mut tx = self.pool.begin().await.map_err(|e| DataError::Db(e.to_string()))?;
        for (sql, params) in stmts {
            bind(sqlx::query(AssertSqlSafe(&sql[..])), params)
                .execute(&mut *tx)
                .await
                .map_err(|e| DataError::Db(format!("{e} [{sql}]")))?;
        }
        tx.commit().await.map_err(|e| DataError::Db(e.to_string()))
    }
    async fn close(&self) {
        self.pool.close().await;
    }
}
