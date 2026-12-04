//! Data registry: connects the providers listed in system.json and applies
//! schema migrations (core tables + tables declared by plugins).

use crate::config::{PluginManifest, SystemConfig};
use anyhow::{anyhow, bail, Context, Result};
use wprust_data::*;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

pub type Db = Arc<dyn DataProvider>;

pub struct DataRegistry {
    pub default_id: String,
    pub providers: HashMap<String, Db>,
    /// content type / plugin id -> provider id
    pub routing: HashMap<String, String>,
}

impl DataRegistry {
    pub async fn connect(cfg: &SystemConfig, root: &Path) -> Result<DataRegistry> {
        let mut providers = HashMap::new();
        for (id, pc) in &cfg.data.providers {
            let dsn = std::env::var(&pc.dsn_env).map_err(|_| {
                anyhow!("environment variable {} (DSN of provider '{id}') is not set; see .env.example", pc.dsn_env)
            })?;
            let db = connect_provider(id, &dsn, root).await?;
            providers.insert(id.clone(), db);
        }
        Ok(DataRegistry {
            default_id: cfg.data.default_provider.clone(),
            providers,
            routing: cfg.data.routing.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        })
    }

    /// A registry with a single provider (tests, tools).
    pub fn single(db: Db) -> DataRegistry {
        let id = db.id().to_string();
        let mut providers = HashMap::new();
        providers.insert(id.clone(), db);
        DataRegistry { default_id: id, providers, routing: HashMap::new() }
    }

    pub fn default(&self) -> &Db {
        &self.providers[&self.default_id]
    }

    /// Provider of a content type or plugin (falls back to the default provider).
    pub fn for_key(&self, key: &str) -> &Db {
        self.routing.get(key).and_then(|p| self.providers.get(p)).unwrap_or_else(|| self.default())
    }

    pub fn all(&self) -> impl Iterator<Item = &Db> {
        self.providers.values()
    }
}

/// Built-in providers are linked statically into the core (see the report:
/// a provider is needed before plugins load, by migrations and the CLI).
pub async fn connect_provider(id: &str, dsn: &str, root: &Path) -> Result<Db> {
    let kind = if dsn.starts_with("sqlite:") {
        "sqlite"
    } else if dsn.starts_with("mysql:") || dsn.starts_with("mariadb:") {
        "mariadb"
    } else {
        id
    };
    match kind {
        "mariadb" => {
            let dsn = dsn.replacen("mariadb://", "mysql://", 1);
            Ok(Arc::new(wprust_provider_mariadb::MariaDbProvider::connect(&dsn).await.with_context(|| format!("provider '{id}'"))?))
        }
        "sqlite" => {
            let dsn = absolutize_sqlite(dsn, root);
            if let Some(path) = dsn.strip_prefix("sqlite://") {
                let p = Path::new(path.split('?').next().unwrap_or(path));
                if let Some(dir) = p.parent() {
                    std::fs::create_dir_all(dir).ok();
                }
            }
            Ok(Arc::new(wprust_provider_sqlite::SqliteProvider::connect(&dsn).await.with_context(|| format!("provider '{id}'"))?))
        }
        other => bail!("unknown data provider '{other}' (available: mariadb, sqlite)"),
    }
}

fn absolutize_sqlite(dsn: &str, root: &Path) -> String {
    if dsn.contains(":memory:") {
        return dsn.to_string();
    }
    let path = dsn.trim_start_matches("sqlite://").trim_start_matches("sqlite:");
    if path.starts_with('/') {
        return format!("sqlite://{path}");
    }
    format!("sqlite://{}", root.join(path).display())
}

// ---------------------------------------------------------------------------
// Core schema
// ---------------------------------------------------------------------------

pub fn core_tables() -> Vec<Table> {
    use ColType::*;
    vec![
        Table {
            name: "bs_migrations".into(),
            columns: vec![col("id", Varchar(128)), col("applied_at", Datetime)],
            primary_key: vec!["id".into()],
            indexes: vec![],
        },
        Table {
            name: "bs_posts".into(),
            columns: vec![
                col("id", Id),
                col("type", Varchar(40)),
                col("status", Varchar(20)),
                col_def("author_id", Bigint, "0"),
                col_def("parent_id", Bigint, "0"),
                col("slug", Varchar(200)),
                col("title", Text),
                col("content", Longtext),
                col("excerpt", Text),
                col_def("mime", Varchar(100), "''"),
                col_def("menu_order", Int, "0"),
                col_null("password", Varchar(64)),
                col("created", Datetime),
                col("modified", Datetime),
                col_null("layout", Json),
            ],
            primary_key: vec![],
            indexes: vec![
                idx("type_status_date", &["type", "status", "created"]),
                idx("slug", &["slug(191)"]),
                idx("parent", &["parent_id"]),
                idx("author", &["author_id"]),
            ],
        },
        Table {
            name: "bs_post_i18n".into(),
            columns: vec![
                col("post_id", Bigint),
                col("lang", Varchar(10)),
                col("title", Text),
                col("slug", Varchar(200)),
                col("content", Longtext),
                col("excerpt", Text),
            ],
            primary_key: vec!["post_id".into(), "lang".into()],
            indexes: vec![idx("slug", &["slug(191)", "lang"])],
        },
        Table {
            name: "bs_terms".into(),
            columns: vec![
                col("id", Id),
                col("taxonomy", Varchar(32)),
                col("name", Varchar(200)),
                col("slug", Varchar(200)),
                col_def("description", Text, "''"),
                col_def("parent_id", Bigint, "0"),
                col_def("count", Bigint, "0"),
                col_def("term_order", Int, "0"),
            ],
            primary_key: vec![],
            indexes: vec![uniq("tax_slug", &["taxonomy", "slug(191)"]), idx("parent", &["parent_id"])],
        },
        Table {
            name: "bs_term_rel".into(),
            columns: vec![col("object_id", Bigint), col("term_id", Bigint)],
            primary_key: vec!["object_id".into(), "term_id".into()],
            indexes: vec![idx("term", &["term_id"])],
        },
        Table {
            name: "bs_meta".into(),
            columns: vec![
                col("id", Id),
                col("object_type", Varchar(20)),
                col("object_id", Bigint),
                col("meta_key", Varchar(191)),
                col("value_type", Varchar(10)),
                col_null("lang", Varchar(10)),
                col_null("v_string", Text),
                col_null("v_int", Bigint),
                col_null("v_decimal", Decimal),
                col_null("v_bool", Bool),
                col_null("v_datetime", Datetime),
                col_null("v_json", Json),
                col_null("v_currency", Char(3)),
            ],
            primary_key: vec![],
            indexes: vec![
                idx("object", &["object_type", "object_id", "meta_key"]),
                idx("k_int", &["meta_key", "v_int"]),
                idx("k_decimal", &["meta_key", "v_decimal"]),
                idx("k_datetime", &["meta_key", "v_datetime"]),
                idx("k_string", &["meta_key", "v_string(191)"]),
                idx("k_bool", &["meta_key", "v_bool"]),
            ],
        },
        Table {
            name: "bs_comments".into(),
            columns: vec![
                col("id", Id),
                col("post_id", Bigint),
                col_def("parent_id", Bigint, "0"),
                col_def("user_id", Bigint, "0"),
                col_def("author", Varchar(245), "''"),
                col_def("author_email", Varchar(100), "''"),
                col_def("author_url", Varchar(200), "''"),
                col_def("author_ip", Varchar(45), "''"),
                col_def("agent", Varchar(255), "''"),
                col("content", Text),
                col("status", Varchar(20)),
                col_def("type", Varchar(20), "'comment'"),
                col("created", Datetime),
            ],
            primary_key: vec![],
            indexes: vec![
                idx("post_status", &["post_id", "status", "created"]),
                idx("status_date", &["status", "created"]),
                idx("parent", &["parent_id"]),
                idx("user", &["user_id"]),
                idx("email", &["author_email"]),
            ],
        },
        Table {
            name: "bs_users".into(),
            columns: vec![
                col("id", Id),
                col("login", Varchar(60)),
                col("email", Varchar(100)),
                col("pass_hash", Varchar(255)),
                col("display_name", Varchar(250)),
                col("nicename", Varchar(50)),
                col_def("url", Varchar(100), "''"),
                col("registered", Datetime),
                col_def("status", Int, "0"),
                col("role", Varchar(40)),
                col_def("locale", Varchar(20), "''"),
                col_def("admin_skin", Varchar(40), "''"),
            ],
            primary_key: vec![],
            indexes: vec![uniq("login", &["login"]), uniq("email", &["email"]), idx("nicename", &["nicename"])],
        },
        Table {
            name: "bs_sessions".into(),
            columns: vec![
                col("token_hash", Char(64)),
                col("user_id", Bigint),
                col("created", Datetime),
                col("expires", Datetime),
                col_def("ip", Varchar(45), "''"),
                col_def("ua", Varchar(255), "''"),
            ],
            primary_key: vec!["token_hash".into()],
            indexes: vec![idx("user", &["user_id"]), idx("expires", &["expires"])],
        },
        Table {
            name: "bs_settings".into(),
            columns: vec![col("grp", Varchar(64)), col("name", Varchar(128)), col("value_type", Varchar(10)), col("value", Longtext)],
            primary_key: vec!["grp".into(), "name".into()],
            indexes: vec![],
        },
        Table {
            name: "bs_transients".into(),
            columns: vec![
                col("tkey", Varchar(191)),
                col_def("owner", Varchar(64), "'core'"),
                col("value", Longtext),
                col("expires_at", Datetime),
                col("updated_at", Datetime),
            ],
            primary_key: vec!["tkey".into()],
            indexes: vec![idx("expires", &["expires_at"]), idx("updated", &["updated_at"])],
        },
        Table {
            name: "bs_cron_jobs".into(),
            columns: vec![
                col("job_id", Varchar(128)),
                col("owner", Varchar(64)),
                col("schedule", Varchar(100)),
                col_def("enabled", Bool, "1"),
                col_null("next_run", Datetime),
                col_null("last_run", Datetime),
                col_def("last_status", Varchar(20), "''"),
                col_null("last_message", Text),
                col_def("retries", Int, "0"),
                col_def("failures", Int, "0"),
            ],
            primary_key: vec!["job_id".into()],
            indexes: vec![],
        },
        Table {
            name: "bs_cron_runs".into(),
            columns: vec![
                col("id", Id),
                col("job_id", Varchar(128)),
                col("started", Datetime),
                col_null("finished", Datetime),
                col("status", Varchar(20)),
                col_def("attempt", Int, "1"),
                col_null("message", Text),
            ],
            primary_key: vec![],
            indexes: vec![idx("job", &["job_id", "started"]), idx("started", &["started"])],
        },
        Table {
            name: "bs_mcp_keys".into(),
            columns: vec![
                col("id", Id),
                col("kind", Varchar(10)),
                col("key_hash", Char(64)),
                col_def("label", Varchar(200), "''"),
                col_def("profile", Varchar(64), "''"),
                col("created", Datetime),
                col_null("expires", Datetime),
                col_null("revoked_at", Datetime),
                col_null("last_used", Datetime),
            ],
            primary_key: vec![],
            indexes: vec![uniq("key_hash", &["key_hash"]), idx("kind", &["kind"])],
        },
        Table {
            name: "bs_mcp_log".into(),
            columns: vec![
                col("id", Id),
                col("ts", Datetime),
                col_null("key_id", Bigint),
                col("level", Varchar(10)),
                col_def("channel", Varchar(64), "''"),
                col("method", Varchar(64)),
                col_def("tool", Varchar(128), "''"),
                col_null("args", Longtext),
                col("status", Varchar(10)),
                col_null("message", Text),
                col_def("ms", Int, "0"),
            ],
            primary_key: vec![],
            indexes: vec![idx("ts", &["ts"]), idx("key", &["key_id"])],
        },
        Table {
            name: "bs_security_log".into(),
            columns: vec![
                col("id", Id),
                col("ts", Datetime),
                col("event", Varchar(40)),
                col_def("ip", Varchar(45), "''"),
                col_null("user_id", Bigint),
                col_null("detail", Text),
            ],
            primary_key: vec![],
            indexes: vec![idx("ts", &["ts"]), idx("event", &["event", "ts"])],
        },
        Table {
            name: "bs_mail_queue".into(),
            columns: vec![
                col("id", Id),
                col("recipient", Varchar(200)),
                col("subject", Varchar(255)),
                col("body", Longtext),
                col("status", Varchar(10)),
                col_def("attempts", Int, "0"),
                col_null("last_error", Text),
                col("created", Datetime),
                col_null("next_try", Datetime),
                col_null("sent_at", Datetime),
            ],
            primary_key: vec![],
            indexes: vec![idx("status", &["status", "next_try"]), idx("created", &["created"])],
        },
        Table {
            name: "bs_redirects".into(),
            columns: vec![
                col("id", Id),
                col("source", Varchar(191)),
                col_def("target", Varchar(500), "''"),
                col_def("code", Int, "301"),
                col_def("hits", Bigint, "0"),
                col("created", Datetime),
                col_null("last_hit", Datetime),
                col_def("note", Varchar(255), "''"),
            ],
            primary_key: vec![],
            indexes: vec![uniq("source", &["source"]), idx("target", &["target(191)"])],
        },
        Table {
            name: "bs_404_log".into(),
            columns: vec![
                col("path", Varchar(191)),
                col_def("hits", Bigint, "1"),
                col("first_seen", Datetime),
                col("last_seen", Datetime),
                col_def("referrer", Varchar(255), "''"),
            ],
            primary_key: vec!["path".into()],
            indexes: vec![idx("last_seen", &["last_seen"])],
        },
        Table {
            name: "bs_log".into(),
            columns: vec![
                col("id", Id),
                col("ts", Datetime),
                col("level", Varchar(10)),
                col("source", Varchar(64)),
                col("message", Text),
            ],
            primary_key: vec![],
            indexes: vec![idx("ts", &["ts"]), idx("source", &["source", "ts"])],
        },
    ]
}

/// Core migrations are per table ("core:<table>:<fingerprint>"): a new core table or column
/// is applied additively to existing sites, like plugin tables.
fn core_migration_id(t: &Table) -> String {
    format!("core:{}:{}", t.name, table_fingerprint(t))
}

/// Name of a plugin table in the database: "bsp_<plugin>_<table>".
pub fn plugin_table_name(plugin_id: &str, table: &str) -> String {
    format!("bsp_{}_{}", plugin_id.replace('-', "_"), table)
}

async fn applied(db: &Db) -> Result<Vec<String>> {
    let tables: Vec<String> =
        db.query(db.dialect().list_tables_sql(), &[]).await?.iter().map(|r| r.str("name")).collect();
    if !tables.iter().any(|t| t.eq_ignore_ascii_case("bs_migrations")) {
        return Ok(Vec::new());
    }
    Ok(db.query("SELECT id FROM bs_migrations", &[]).await?.iter().map(|r| r.str("id")).collect())
}

/// Migration ids that should be applied for this composition.
pub fn expected_migrations(plugins: &[PluginManifest]) -> Vec<String> {
    let mut v: Vec<String> = core_tables().iter().map(core_migration_id).collect();
    for p in plugins {
        for t in &p.tables {
            v.push(format!("plugin:{}:{}:{}", p.id, t.name, table_fingerprint(t)));
        }
    }
    v
}

fn table_fingerprint(t: &Table) -> String {
    crate::util::sha256_hex(serde_json::to_string(t).unwrap_or_default().as_bytes())[..12].to_string()
}

/// Lists migrations that are missing in the given provider.
pub async fn pending(db: &Db, plugins: &[PluginManifest]) -> Result<Vec<String>> {
    let have = applied(db).await?;
    Ok(expected_migrations(plugins).into_iter().filter(|m| !have.contains(m)).collect())
}

/// Applies core and plugin migrations to every provider (idempotent).
pub async fn migrate(reg: &DataRegistry, plugins: &[PluginManifest]) -> Result<Vec<String>> {
    let mut done = Vec::new();
    for db in reg.all() {
        let have = applied(db).await?;
        let d = db.dialect();
        for t in core_tables() {
            let mid = core_migration_id(&t);
            if have.contains(&mid) {
                continue;
            }
            for sql in d.create_table(&t) {
                db.execute(&sql, &[]).await.with_context(|| format!("creating {}", t.name))?;
            }
            add_missing_columns(db, &t).await?;
            db.execute("INSERT INTO bs_migrations (id, applied_at) VALUES (?, ?)", &[mid.clone().into(), SqlValue::DateTime(crate::util::now())]).await?;
            done.push(format!("{}: {mid}", db.id()));
        }
        for p in plugins {
            for t in &p.tables {
                let mid = format!("plugin:{}:{}:{}", p.id, t.name, table_fingerprint(t));
                if have.contains(&mid) {
                    continue;
                }
                let mut real = t.clone();
                real.name = plugin_table_name(&p.id, &t.name);
                for sql in d.create_table(&real) {
                    db.execute(&sql, &[]).await.with_context(|| format!("creating {}", real.name))?;
                }
                // Additive evolution: add columns that appeared in a newer plugin.json.
                add_missing_columns(db, &real).await?;
                db.execute("INSERT INTO bs_migrations (id, applied_at) VALUES (?, ?)", &[mid.clone().into(), SqlValue::DateTime(crate::util::now())])
                    .await?;
                done.push(format!("{}: {mid}", db.id()));
            }
        }
    }
    Ok(done)
}

async fn add_missing_columns(db: &Db, t: &Table) -> Result<()> {
    let existing: Vec<String> = match db.dialect() {
        Dialect::MariaDb => db
            .query(
                "SELECT column_name AS name FROM information_schema.columns WHERE table_schema = DATABASE() AND table_name = ?",
                &[t.name.clone().into()],
            )
            .await?
            .iter()
            .map(|r| r.str("name"))
            .collect(),
        Dialect::Sqlite => db.query(&format!("PRAGMA table_info(\"{}\")", t.name), &[]).await?.iter().map(|r| r.str("name")).collect(),
    };
    for c in &t.columns {
        if existing.iter().any(|e| e.eq_ignore_ascii_case(&c.name)) {
            continue;
        }
        let mut c2 = c.clone();
        c2.nullable = true;
        let ddl = db.dialect().create_table(&Table { name: "x".into(), columns: vec![c2], primary_key: vec![], indexes: vec![] });
        // Extract the column definition from the generated DDL.
        let def = ddl[0].lines().nth(1).unwrap_or("").trim().trim_end_matches(',').to_string();
        db.execute(&format!("ALTER TABLE {} ADD COLUMN {}", db.dialect().quote(&t.name), def), &[]).await?;
    }
    Ok(())
}
