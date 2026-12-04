//! SQLite provider built on sqlx.
#![forbid(unsafe_code)]

use async_trait::async_trait;
use wprust_data::{DataError, DataProvider, DataResult, Dialect, ExecResult, Row, SqlValue};
use sqlx::query::Query;
// SQL reaches a provider only from the core query builder, with every value bound as a parameter
// (plugins never send SQL), so it is passed to sqlx as audited.
use sqlx::AssertSqlSafe;
use sqlx::sqlite::{SqliteArguments, SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteRow};
use sqlx::{Column, Row as _, Sqlite, SqlitePool, TypeInfo, ValueRef};
use std::str::FromStr;
use std::sync::Arc;

pub struct SqliteProvider {
    pool: SqlitePool,
}

impl SqliteProvider {
    /// `dsn` is "sqlite://path/to/file.db" or "sqlite::memory:".
    pub async fn connect(dsn: &str) -> DataResult<Self> {
        let opts = SqliteConnectOptions::from_str(dsn)
            .map_err(|e| DataError::Connect(e.to_string()))?
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .busy_timeout(std::time::Duration::from_secs(10))
            .foreign_keys(false);
        let in_memory = dsn.contains(":memory:");
        let pool = SqlitePoolOptions::new()
            // An in-memory database exists per connection, so keep exactly one.
            .max_connections(if in_memory { 1 } else { 8 })
            .connect_with(opts)
            .await
            .map_err(|e| DataError::Connect(e.to_string()))?;
        Ok(SqliteProvider { pool })
    }
}

fn bind<'q>(mut q: Query<'q, Sqlite, SqliteArguments>, params: &'q [SqlValue]) -> Query<'q, Sqlite, SqliteArguments> {
    for p in params {
        q = match p {
            SqlValue::Null => q.bind(None::<String>),
            SqlValue::Int(i) => q.bind(*i),
            SqlValue::Float(f) => q.bind(*f),
            // Exact decimal text; numeric comparison goes through CAST in SQL.
            SqlValue::Decimal(d) => q.bind(d.normalize().to_string()),
            SqlValue::Text(s) => q.bind(s.as_str()),
            SqlValue::Bool(b) => q.bind(*b as i64),
            SqlValue::DateTime(s) => q.bind(s.as_str()),
            SqlValue::Bytes(b) => q.bind(b.as_slice()),
        };
    }
    q
}

fn decode(row: &SqliteRow, i: usize) -> SqlValue {
    let raw = match row.try_get_raw(i) {
        Ok(r) => r,
        Err(_) => return SqlValue::Null,
    };
    if raw.is_null() {
        return SqlValue::Null;
    }
    let t = raw.type_info().name().to_ascii_uppercase();
    match t.as_str() {
        "INTEGER" | "BOOLEAN" | "INT8" | "BIGINT" => row.try_get::<i64, _>(i).map(SqlValue::Int).unwrap_or(SqlValue::Null),
        "REAL" | "NUMERIC" => row.try_get::<f64, _>(i).map(SqlValue::Float).unwrap_or(SqlValue::Null),
        "BLOB" => row.try_get::<Vec<u8>, _>(i).map(SqlValue::Bytes).unwrap_or(SqlValue::Null),
        _ => row.try_get::<String, _>(i).map(SqlValue::Text).unwrap_or(SqlValue::Null),
    }
}

fn to_rows(rows: Vec<SqliteRow>) -> Vec<Row> {
    let Some(first) = rows.first() else { return Vec::new() };
    let cols: Arc<Vec<String>> = Arc::new(first.columns().iter().map(|c| c.name().to_string()).collect());
    rows.iter()
        .map(|r| Row { columns: cols.clone(), values: (0..cols.len()).map(|i| decode(r, i)).collect() })
        .collect()
}

#[async_trait]
impl DataProvider for SqliteProvider {
    fn id(&self) -> &str {
        "sqlite"
    }
    fn dialect(&self) -> Dialect {
        Dialect::Sqlite
    }
    async fn execute(&self, sql: &str, params: &[SqlValue]) -> DataResult<ExecResult> {
        let r = bind(sqlx::query(AssertSqlSafe(&sql[..])), params)
            .execute(&self.pool)
            .await
            .map_err(|e| DataError::Db(format!("{e} [{sql}]")))?;
        Ok(ExecResult { rows_affected: r.rows_affected(), last_insert_id: r.last_insert_rowid() })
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

#[cfg(test)]
mod tests {
    use super::*;
    use wprust_data::{col, idx, ColType, Table};

    #[tokio::test]
    async fn roundtrip() {
        let p = SqliteProvider::connect("sqlite::memory:").await.unwrap();
        let t = Table {
            name: "t".into(),
            columns: vec![col("id", ColType::Id), col("name", ColType::Varchar(20)), col("price", ColType::Decimal)],
            primary_key: vec![],
            indexes: vec![idx("n", &["name"])],
        };
        for s in p.dialect().create_table(&t) {
            p.execute(&s, &[]).await.unwrap();
        }
        p.execute("INSERT INTO t (name, price) VALUES (?, ?)", &["a".into(), SqlValue::Decimal("10.5".parse().unwrap())])
            .await
            .unwrap();
        p.execute("INSERT INTO t (name, price) VALUES (?, ?)", &["b".into(), SqlValue::Decimal("9.75".parse().unwrap())])
            .await
            .unwrap();
        let rows = p.query("SELECT name, price FROM t ORDER BY CAST(price AS REAL)", &[]).await.unwrap();
        assert_eq!(rows[0].str("name"), "b");
        assert_eq!(rows[1].get("price").as_decimal().unwrap().to_string(), "10.5");
    }
}
