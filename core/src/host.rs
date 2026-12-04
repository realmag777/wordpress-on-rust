//! Services the core offers to plugins over the ABI (`Host::call` in the SDK).
//! This is the only door a plugin has to data, files and the network
//! (constitution, section 18): no raw SQL, no file system, no sockets.

use crate::app::App;
use crate::meta::Obj;
use crate::plugins::HostCtx;
use anyhow::{anyhow, bail, Result};
use wprust_data::{ColType, SqlValue, Table};
use wprust_types::hooks::PriceContext;
use wprust_types::query::QuerySpec;
use serde_json::{json, Value as Json};

pub fn dispatch(app: &App, ctx: &HostCtx, method: &str, p: &Json) -> Result<Json> {
    let pid = ctx.plugin_id.as_str();
    let s = |k: &str| p.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
    match method {
        "log" => {
            let level = s("level");
            app.log(if level.is_empty() { "info" } else { &level }, pid, &s("message"));
            Ok(Json::Null)
        }
        "site.now" => Ok(json!(crate::util::now())),
        "structure.type_info" => {
            // A content type for builders (filters, bulk editors): taxonomies, declared meta, archive URL.
            let ty = s("type");
            let ct = app.reg.types.get(&ty).ok_or_else(|| anyhow!("unknown content type {ty}"))?;
            let taxonomies: Vec<Json> = ct.taxonomies.iter().filter_map(|t| app.reg.taxonomies.get(t)).map(|t| json!({"id": t.id, "label": t.label, "singular": t.singular, "hierarchical": t.hierarchical})).collect();
            let meta: Vec<Json> = app.reg.meta_fields_for(&ty).iter().map(|m| json!({"key": m.key, "type": m.ty.as_str(), "label": m.label})).collect();
            Ok(json!({"id": ct.id, "label": ct.label, "singular": ct.singular, "archive_url": crate::content::archive_url(app, &ty, None), "taxonomies": taxonomies, "meta": meta}))
        }
        "comments.list" | "comments.insert" => {
            // Only for posts of content types the plugin owns (shop: reviews of products).
            let post_id = p["post_id"].as_i64().unwrap_or(0);
            let post = app.block_on(crate::content::get(app, post_id))?.ok_or_else(|| anyhow!("post {post_id} does not exist"))?;
            if app.reg.types.get(&post.ptype).map(|t| t.owner != pid).unwrap_or(true) {
                bail!("plugin '{pid}' may use comments only of its own content types, not '{}'", post.ptype);
            }
            if method == "comments.list" {
                let args = crate::comments::ListArgs { post_id: Some(post_id), status: Some(s("status")).filter(|v| !v.is_empty()), ctype: Some(s("type")).filter(|v| !v.is_empty()), per_page: Some(p["limit"].as_u64().unwrap_or(1000).min(5000) as u32), ..Default::default() };
                let (list, total) = app.block_on(crate::comments::list(app, &args))?;
                let metas = app.block_on(crate::comments::comment_metas(app, &list.iter().map(|c| c.id).collect::<Vec<_>>()))?;
                let items: Vec<Json> = list.iter().map(|c| json!({"id": c.id, "parent_id": c.parent_id, "user_id": c.user_id, "author": c.author, "content": c.content, "status": c.status, "type": c.ctype, "created": c.created, "meta": metas.get(&c.id).cloned().unwrap_or_default()})).collect();
                return Ok(json!({"total": total, "items": items}));
            }
            let mut c: crate::comments::NewComment = serde_json::from_value(p.clone())?;
            if c.status.is_empty() {
                c.status = "hold".into();
            }
            let created = s("created");
            let id = app.block_on(crate::comments::insert(app, c))?;
            if crate::util::parse_dt(&created).is_some() {
                app.block_on(crate::comments::update(app, id, crate::comments::CommentEdit { created: Some(created), ..Default::default() }))?;
            }
            if let Some(meta) = p["meta"].as_object() {
                for (k, v) in meta {
                    app.block_on(crate::comments::set_meta(app, id, k, v))?;
                }
            }
            app.block_on(crate::comments::changed(app, id));
            Ok(json!({"id": id}))
        }
        "site.info" => {
            let cfg = app.cfg();
            Ok(json!({
                "url": app.site_url(),
                "name": app.settings.get_str(&app.reg, "general", "blogname"),
                "description": app.settings.get_str(&app.reg, "general", "blogdescription"),
                "languages": cfg.site.languages,
                "default_language": cfg.site.default_language,
                "base_currency": cfg.currencies.base,
                "currencies": cfg.currencies.list,
                "timezone": cfg.cron.timezone,
                "theme": cfg.theme,
            }))
        }
        "query" => {
            let spec: QuerySpec = serde_json::from_value(p.clone())?;
            Ok(serde_json::to_value(app.block_on(crate::query::run(app, &spec))?)?)
        }
        "post.get" => {
            let id = p["id"].as_i64().unwrap_or(0);
            app.block_on(async {
                match crate::content::get(app, id).await? {
                    Some(post) => crate::content::view(app, &post, p["lang"].as_str(), false).await,
                    None => Ok(Json::Null),
                }
            })
        }
        "post.save" => {
            let input: crate::content::PostInput = serde_json::from_value(p.clone())?;
            // Plugins act as the system: content is still sanitized like for a non-admin.
            let id = app.block_on(async {
                let system = crate::users::User { role: "author".into(), ..Default::default() };
                crate::content::save(app, input, Some(&system)).await
            })?;
            Ok(json!({"id": id}))
        }
        "post.delete" => {
            let id = p["id"].as_i64().unwrap_or(0);
            app.block_on(crate::content::delete(app, id))?;
            Ok(Json::Null)
        }
        "meta.get" | "meta.set" => {
            let id = p["id"].as_i64().unwrap_or(0);
            let object = s("object");
            let key = s("key");
            let lang = p["lang"].as_str().map(String::from);
            app.block_on(async {
                let (table, kind) = match object.as_str() {
                    "term" => ("term".to_string(), "term".to_string()),
                    "user" => ("user".to_string(), "user".to_string()),
                    _ => {
                        let post = crate::content::get(app, id).await?.ok_or_else(|| anyhow!("post {id} does not exist"))?;
                        ("post".to_string(), post.ptype)
                    }
                };
                let obj = Obj { table: &table, kind: &kind, id };
                let db = if table == "post" { crate::content::db_for(app, &kind) } else { app.db().clone() };
                if method == "meta.get" {
                    crate::meta::get(app, &db, &obj, &key, lang.as_deref()).await
                } else {
                    crate::meta::set(app, &db, &obj, &key, &p["value"], lang.as_deref()).await?;
                    // Cached pages showing the object go (fixed prices, ratings...).
                    if table == "post" {
                        crate::cache::invalidate(app, crate::cache::post_tags(id, &kind));
                    }
                    Ok(Json::Null)
                }
            })
        }
        // P2: atomic change of an integer post meta (stock): one statement, refused below `min`.
        // {id, key, delta, min?, max?} -> {ok, value}; ok=false leaves the value untouched.
        "meta.add" => {
            let id = p["id"].as_i64().unwrap_or(0);
            let key = s("key");
            let delta = p["delta"].as_i64().ok_or_else(|| anyhow!("delta must be an integer"))?;
            let min = p["min"].as_i64();
            let max = p["max"].as_i64();
            app.block_on(async {
                let post = crate::content::get(app, id).await?.ok_or_else(|| anyhow!("post {id} does not exist"))?;
                let db = crate::content::db_for(app, &post.ptype);
                // Floor (stock) and ceiling (coupon usage limit) are checked in the same statement.
                let mut sql = "UPDATE bs_meta SET v_int = v_int + ? WHERE object_type = 'post' AND object_id = ? AND meta_key = ? AND lang IS NULL AND v_int IS NOT NULL".to_string();
                let mut params: Vec<wprust_data::SqlValue> = vec![delta.into(), id.into(), key.as_str().into()];
                if let Some(m) = min {
                    sql.push_str(" AND v_int + ? >= ?");
                    params.extend([delta.into(), m.into()]);
                }
                if let Some(m) = max {
                    sql.push_str(" AND v_int + ? <= ?");
                    params.extend([delta.into(), m.into()]);
                }
                let r = db.execute(&sql, &params).await?;
                let rows = db.query("SELECT v_int FROM bs_meta WHERE object_type = 'post' AND object_id = ? AND meta_key = ? AND lang IS NULL", &[id.into(), key.as_str().into()]).await?;
                let value = rows.first().and_then(|r| r.opt_i64("v_int"));
                if r.rows_affected > 0 {
                    crate::cache::invalidate(app, crate::cache::post_tags(id, &post.ptype));
                }
                Ok(json!({"ok": r.rows_affected > 0, "value": value}))
            })
        }
        // Random token for keys (orders, downloads): hex of 8..64 random bytes.
        "random.token" => Ok(json!(crate::util::random_hex(p["bytes"].as_u64().unwrap_or(16).clamp(8, 64) as usize))),
        "terms.list" => {
            let tax = s("taxonomy");
            let args: crate::content::TermListArgs = serde_json::from_value(p.clone()).unwrap_or_default();
            let terms = app.block_on(crate::content::terms_list(app, &tax, &args))?;
            Ok(Json::Array(terms.iter().map(|t| crate::content::term_view(app, t, None)).collect()))
        }
        "terms.save" | "terms.delete" => {
            // A plugin manages terms only in its own taxonomies (declared or from its taxonomy patterns).
            let tax = if method == "terms.delete" {
                let id = p["id"].as_i64().unwrap_or(0);
                app.block_on(crate::content::term_get(app, id))?.map(|t| t.taxonomy).ok_or_else(|| anyhow!("term {id} does not exist"))?
            } else {
                s("taxonomy")
            };
            let own = app.reg.taxonomies.get(&tax).map(|t| t.owner == pid).unwrap_or(false)
                || app.plugins().get(pid).map(|pl| pl.manifest.taxonomy_patterns.iter().any(|pt| tax.starts_with(&pt.prefix))).unwrap_or(false);
            if !own {
                bail!("plugin '{pid}' may change terms only of its own taxonomies, not '{tax}'");
            }
            if method == "terms.delete" {
                app.block_on(crate::content::term_delete(app, p["id"].as_i64().unwrap_or(0)))?;
                return Ok(Json::Null);
            }
            let id = p["id"].as_i64().filter(|i| *i > 0);
            let saved = app.block_on(crate::content::term_save(app, id, &tax, &s("name"), &s("slug"), p["parent"].as_i64().unwrap_or(0).max(0), &s("description")))?;
            Ok(json!(saved))
        }
        "structure.reload" => {
            // Taxonomy patterns are read at start: after a change of its table the plugin asks for a graceful restart.
            if !app.plugins().get(pid).map(|pl| !pl.manifest.taxonomy_patterns.is_empty()).unwrap_or(false) {
                bail!("plugin '{pid}' declares no taxonomy patterns");
            }
            crate::server::request_restart(app);
            Ok(Json::Null)
        }
        "terms.set" => {
            let id = p["id"].as_i64().unwrap_or(0);
            let tax = s("taxonomy");
            app.block_on(async {
                let ids = crate::content::resolve_terms(app, &tax, &p["terms"]).await?;
                crate::content::set_object_terms(app, id, &tax, &ids).await
            })?;
            Ok(Json::Null)
        }
        "settings.get" => {
            let (g, k) = (s("group"), s("key"));
            let (decl, owner) = app.reg.settings.get(&(g.clone(), k.clone())).ok_or_else(|| anyhow!("setting {g}.{k} is not declared"))?;
            if decl.secret && owner != pid {
                bail!("setting {g}.{k} is a secret of '{owner}'");
            }
            Ok(app.settings.get(&app.reg, &g, &k))
        }
        "settings.set" => {
            let (g, k) = (s("group"), s("key"));
            let (_, owner) = app.reg.settings.get(&(g.clone(), k.clone())).ok_or_else(|| anyhow!("setting {g}.{k} is not declared"))?;
            if owner != pid {
                bail!("plugin '{pid}' may only change its own settings ({g}.{k} belongs to '{owner}')");
            }
            app.block_on(app.settings.set(app.db(), &app.reg, &g, &k, &p["value"]))
        }
        // Object cache (constitution 21): keys live in the plugin's namespace; tags are the
        // plugin's own ("<pid>:...") plus "content", which the core flushes on every content,
        // term or settings change. Bounded: 1 day lifetime, 1 MB per value.
        "cache.get" => Ok(crate::cache::global().get(&format!("plugin:{pid}:{}", s("key"))).unwrap_or(Json::Null)),
        "cache.set" => {
            let ttl = p["ttl"].as_u64().unwrap_or(0);
            if ttl == 0 || ttl > 86_400 {
                bail!("cache lifetime must be 1..86400 seconds");
            }
            if p["value"].to_string().len() > 1_048_576 {
                bail!("cache value is larger than 1 MB");
            }
            let mut tags = Vec::new();
            for t in p["tags"].as_array().cloned().unwrap_or_default() {
                let t = t.as_str().unwrap_or("").to_string();
                if t != "content" && !t.starts_with(&format!("{pid}:")) {
                    bail!("cache tag '{t}' is not allowed: use \"content\" or \"{pid}:...\"");
                }
                tags.push(t);
            }
            tags.push(format!("{pid}:all"));
            crate::cache::global().set(&format!("plugin:{pid}:{}", s("key")), p["value"].clone(), std::time::Duration::from_secs(ttl), &tags);
            Ok(Json::Null)
        }
        "cache.delete" => {
            crate::cache::global().delete(&format!("plugin:{pid}:{}", s("key")));
            Ok(Json::Null)
        }
        "cache.flush" => {
            // Only the plugin's own tags; without a tag, everything the plugin stored.
            let tag = p["tag"].as_str().map(|t| format!("{pid}:{}", t.trim_start_matches(&format!("{pid}:")))).unwrap_or_else(|| format!("{pid}:all"));
            Ok(json!(crate::cache::global().flush_tags(&[tag])))
        }
        "transient.get" => app.block_on(crate::transients::get(app.db(), &format!("{pid}:{}", s("key")))).map(|v| v.unwrap_or(Json::Null)),
        "transient.set" => {
            let ttl = p["ttl"].as_u64().unwrap_or(0);
            app.block_on(crate::transients::set(app.db(), pid, &format!("{pid}:{}", s("key")), &p["value"], ttl))?;
            Ok(Json::Null)
        }
        "transient.delete" => {
            app.block_on(crate::transients::delete(app.db(), &format!("{pid}:{}", s("key"))))?;
            Ok(Json::Null)
        }
        "http.fetch" => app.block_on(crate::security::fetch(app, pid, p)),
        "price.compute" => {
            let c: PriceContext = serde_json::from_value(p.clone())?;
            Ok(serde_json::to_value(app.block_on(crate::pipelines::price(app, c))?)?)
        }
        "money.format" => {
            let m: wprust_types::Money = serde_json::from_value(p["money"].clone())?;
            Ok(Json::String(crate::currency::format(app, &m)))
        }
        "currency.info" => Ok(crate::currency::info(app)),
        "currency.set_rate" => {
            // Rate-source plugins (NBU, Privatbank): permissions.data must include "settings".
            let allowed = app.plugins().get(pid).map(|pl| pl.manifest.permissions.data.iter().any(|d| d == "settings")).unwrap_or(false);
            if !allowed {
                bail!("plugin '{pid}' needs permissions.data [\"settings\"] to set exchange rates");
            }
            let code = wprust_types::Currency::parse(&s("code").to_uppercase()).map_err(|e| anyhow!("{e}"))?;
            if code == crate::currency::base(app) || !crate::currency::list(app).contains(&code) {
                bail!("{code} is the base currency or not enabled");
            }
            let rate = std::str::FromStr::from_str(s("rate").trim()).map_err(|_| anyhow!("rate must be a decimal string"))?;
            let rate: wprust_types::Decimal = rate;
            if rate <= wprust_types::Decimal::ZERO {
                bail!("rate must be positive");
            }
            let mut cs = crate::currency::settings_of(app, code);
            cs.rate = rate.round_dp(6).normalize().to_string();
            cs.source = format!("plugin:{pid}");
            app.block_on(crate::currency::save_settings(app, code, &cs))?;
            Ok(json!({"code": code.as_str(), "rate": cs.rate}))
        }
        "t" => {
            let lang = p["lang"].as_str().map(String::from).unwrap_or_else(|| app.cfg().site.default_language.clone());
            let domain = p["domain"].as_str().unwrap_or(pid);
            Ok(Json::String(app.i18n.t(&s("text"), domain, &app.cfg().locale_for(&lang))))
        }
        "hook.action" => {
            crate::hooks::do_action_sync(app, &s("hook"), &p["payload"])?;
            Ok(Json::Null)
        }
        "hook.filter" => crate::hooks::apply_filters_sync(app, &s("hook"), p["value"].clone(), &p["args"]),
        "users.get" => {
            let id = p["id"].as_i64().unwrap_or(0);
            Ok(app.block_on(crate::users::get(app, id))?.map(|u| u.view()).unwrap_or(Json::Null))
        }
        "users.find" => {
            let q = s("login");
            Ok(app.block_on(crate::users::by_login_or_email(app, &q))?.map(|u| u.view()).unwrap_or(Json::Null))
        }
        // A customer edits his own account (shop "Account details"): names, display name, email and a
        // new password with the current one. Staff accounts are edited in the admin only.
        "users.update_account" => {
            let id = p["id"].as_i64().unwrap_or(0);
            app.block_on(async {
                let u = crate::users::get(app, id).await?.ok_or_else(|| anyhow!("404: user not found"))?;
                if app.user_can(&u, "edit_posts") {
                    bail!("403: staff accounts are edited in the admin");
                }
                let mut input = crate::users::UserInput::default();
                let text = |k: &str| p[k].as_str().map(|v| v.trim().chars().take(200).collect::<String>());
                input.first_name = text("first_name");
                input.last_name = text("last_name");
                input.display_name = text("display_name").filter(|v| !v.is_empty());
                input.email = text("email").filter(|v| !v.is_empty());
                if let Some(new) = p["new_password"].as_str().filter(|v| !v.is_empty()) {
                    let current = p["current_password"].as_str().unwrap_or("");
                    if crate::users::authenticate(app, &u.login, current).await.is_err() {
                        bail!("422: Your current password is incorrect.");
                    }
                    if new.chars().count() < 8 {
                        bail!("422: Please use a password of at least 8 characters.");
                    }
                    input.password = Some(new.to_string());
                }
                crate::users::update(app, id, input).await.map_err(|e| anyhow!("422: {e}"))?;
                Ok(json!({"id": id}))
            })
        }
        "users.can" => {
            let id = p["id"].as_i64().unwrap_or(0);
            let cap = s("capability");
            Ok(Json::Bool(app.block_on(crate::users::get(app, id))?.map(|u| app.user_can(&u, &cap)).unwrap_or(false)))
        }
        "media.get" => {
            let id = p["id"].as_i64().unwrap_or(0);
            Ok(app.block_on(crate::media::attachment_view(app, id))?.unwrap_or(Json::Null))
        }
        "media.upload" => {
            use base64::Engine;
            let data = base64::engine::general_purpose::STANDARD.decode(s("data_base64")).map_err(|_| anyhow!("data_base64 is not valid base64"))?;
            let id = app.block_on(crate::media::upload(app, &s("filename"), &data, 0, None))?;
            Ok(json!({"id": id}))
        }
        "mail.send" => {
            if pid != "core" && !crate::lifecycle::permissions_of(app, pid).mail {
                crate::lifecycle::violation(app, pid, "sent mail without permissions.mail");
                bail!("plugin '{pid}' did not declare permissions.mail");
            }
            crate::mail::send(app, &s("to"), &s("subject"), &s("body"))?;
            Ok(Json::Null)
        }
        "table.select" | "table.insert" | "table.insert_many" | "table.update" | "table.delete" => {
            let short = s("table");
            let decl = app
                .manifests
                .iter()
                .find(|m| m.id == pid)
                .and_then(|m| m.tables.iter().find(|t| t.name == short))
                .cloned()
                .ok_or_else(|| anyhow!("plugin '{pid}' has no declared table '{short}'"))?;
            app.block_on(table_op(app, pid, &decl, method, p))
        }
        "shortcode.render" => {
            let text = s("text");
            Ok(Json::String(crate::shortcodes::render_sync(app, &text, &p["ctx"], None)))
        }
        other => bail!("unknown host method '{other}'"),
    }
}

// ---------------------------------------------------------------------------
// Structured table API (security law 4): identifiers come only from the
// declaration in plugin.json, values are always bound parameters.
// ---------------------------------------------------------------------------

fn column<'a>(t: &'a Table, name: &str) -> Result<&'a wprust_data::Column> {
    t.columns.iter().find(|c| c.name == name).ok_or_else(|| anyhow!("table '{}' has no column '{name}'", t.name))
}

fn to_sql(c: &wprust_data::Column, v: &Json) -> Result<SqlValue> {
    if v.is_null() {
        return Ok(SqlValue::Null);
    }
    Ok(match &c.ty {
        ColType::Id | ColType::Bigint | ColType::Int => {
            SqlValue::Int(v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse().ok())).ok_or_else(|| anyhow!("column '{}' expects an integer", c.name))?)
        }
        ColType::Bool => SqlValue::Bool(v.as_bool().or_else(|| v.as_i64().map(|i| i != 0)).ok_or_else(|| anyhow!("column '{}' expects a boolean", c.name))?),
        ColType::Decimal => {
            let s = match v {
                Json::String(s) => s.clone(),
                Json::Number(n) if n.is_i64() => n.to_string(),
                _ => bail!("column '{}' expects a decimal string", c.name),
            };
            SqlValue::Decimal(s.parse().map_err(|_| anyhow!("column '{}' expects a decimal", c.name))?)
        }
        ColType::Datetime => SqlValue::DateTime(
            wprust_types::meta::normalize_datetime(v.as_str().unwrap_or("")).ok_or_else(|| anyhow!("column '{}' expects a date", c.name))?,
        ),
        ColType::Json => SqlValue::Text(v.to_string()),
        ColType::Varchar(n) | ColType::Char(n) => {
            let s = v.as_str().map(String::from).unwrap_or_else(|| v.to_string());
            if s.chars().count() > *n as usize {
                bail!("column '{}' is limited to {n} characters", c.name);
            }
            SqlValue::Text(s)
        }
        ColType::Text | ColType::Longtext => SqlValue::Text(v.as_str().map(String::from).unwrap_or_else(|| v.to_string())),
    })
}

fn where_clause(t: &Table, q: &dyn Fn(&str) -> String, w: &Json) -> Result<(String, Vec<SqlValue>)> {
    let Some(obj) = w.as_object() else { return Ok(("1=1".into(), vec![])) };
    let mut parts = Vec::new();
    let mut params = Vec::new();
    for (k, cond) in obj {
        let c = column(t, k)?;
        let (op, val) = match cond {
            Json::Object(o) if o.contains_key("op") => (o["op"].as_str().unwrap_or("eq").to_string(), o.get("value").cloned().unwrap_or(Json::Null)),
            other => ("eq".into(), other.clone()),
        };
        let col = q(k);
        match op.as_str() {
            "is_null" => parts.push(format!("{col} IS NULL")),
            "not_null" => parts.push(format!("{col} IS NOT NULL")),
            "in" => {
                let arr = val.as_array().cloned().unwrap_or_default();
                if arr.is_empty() {
                    parts.push("1=0".into());
                    continue;
                }
                parts.push(format!("{col} IN ({})", vec!["?"; arr.len()].join(",")));
                for v in arr {
                    params.push(to_sql(c, &v)?);
                }
            }
            "like" => {
                parts.push(format!("{col} LIKE ?"));
                params.push(SqlValue::Text(format!("%{}%", wprust_data::like_escape(val.as_str().unwrap_or("")))));
            }
            o => {
                let sym = match o {
                    "eq" => "=",
                    "ne" => "<>",
                    "lt" => "<",
                    "lte" => "<=",
                    "gt" => ">",
                    "gte" => ">=",
                    _ => bail!("unknown operator '{o}'"),
                };
                if val.is_null() {
                    parts.push(format!("{col} IS {}NULL", if sym == "<>" { "NOT " } else { "" }));
                } else {
                    parts.push(format!("{col} {sym} ?"));
                    params.push(to_sql(c, &val)?);
                }
            }
        }
    }
    Ok((if parts.is_empty() { "1=1".into() } else { parts.join(" AND ") }, params))
}

async fn table_op(app: &App, pid: &str, t: &Table, method: &str, p: &Json) -> Result<Json> {
    let db = app.data.for_key(pid).clone();
    let d = db.dialect();
    let real = crate::db::plugin_table_name(pid, &t.name);
    let q = |n: &str| d.quote(n);
    let qt = d.quote(&real);
    match method {
        "table.select" => {
            let (w, mut params) = where_clause(t, &q, &p["where"])?;
            let mut sql = format!("SELECT * FROM {qt} WHERE {w}");
            if let Some(o) = p["order"].as_str() {
                let (col, dir) = o.rsplit_once(' ').map(|(c, d)| (c.to_string(), d.to_uppercase())).unwrap_or((o.to_string(), "ASC".into()));
                column(t, &col)?;
                if dir != "ASC" && dir != "DESC" {
                    bail!("order direction must be asc or desc");
                }
                sql.push_str(&format!(" ORDER BY {} {dir}", q(&col)));
            }
            let limit = p["limit"].as_u64().unwrap_or(100).min(1000);
            sql.push_str(" LIMIT ?");
            params.push(SqlValue::Int(limit as i64));
            let rows = db.query(&sql, &params).await?;
            Ok(Json::Array(
                rows.iter()
                    .map(|r| {
                        let mut j = r.to_json();
                        // JSON columns come back as values, not strings.
                        for c in t.columns.iter().filter(|c| c.ty == ColType::Json) {
                            if let Some(Json::String(s)) = j.get(&c.name).cloned() {
                                j[&c.name] = serde_json::from_str(&s).unwrap_or(Json::String(s));
                            }
                        }
                        j
                    })
                    .collect(),
            ))
        }
        "table.insert" => {
            let row = p["row"].as_object().ok_or_else(|| anyhow!("row must be an object"))?;
            let mut cols = Vec::new();
            let mut params = Vec::new();
            for (k, v) in row {
                let c = column(t, k)?;
                if c.ty == ColType::Id {
                    bail!("the id column is assigned by the database");
                }
                cols.push(q(k));
                params.push(to_sql(c, v)?);
            }
            let sql = format!("INSERT INTO {qt} ({}) VALUES ({})", cols.join(", "), vec!["?"; cols.len()].join(", "));
            let r = db.execute(&sql, &params).await?;
            Ok(json!({"id": r.last_insert_id}))
        }
        // P3: several rows of one table in one transaction (order items): all or none.
        "table.insert_many" => {
            let rows = p["rows"].as_array().ok_or_else(|| anyhow!("rows must be an array"))?;
            if rows.is_empty() || rows.len() > 500 {
                bail!("insert_many takes 1 to 500 rows");
            }
            let mut stmts = Vec::new();
            for row in rows {
                let row = row.as_object().ok_or_else(|| anyhow!("each row must be an object"))?;
                let mut cols = Vec::new();
                let mut params = Vec::new();
                for (k, v) in row {
                    let c = column(t, k)?;
                    if c.ty == ColType::Id {
                        bail!("the id column is assigned by the database");
                    }
                    cols.push(q(k));
                    params.push(to_sql(c, v)?);
                }
                stmts.push((format!("INSERT INTO {qt} ({}) VALUES ({})", cols.join(", "), vec!["?"; cols.len()].join(", ")), params));
            }
            db.batch(&stmts).await?;
            Ok(json!({"inserted": stmts.len()}))
        }
        "table.update" => {
            let set = p["set"].as_object().ok_or_else(|| anyhow!("set must be an object"))?;
            if set.is_empty() {
                bail!("nothing to update");
            }
            let mut parts = Vec::new();
            let mut params = Vec::new();
            for (k, v) in set {
                let c = column(t, k)?;
                parts.push(format!("{} = ?", q(k)));
                params.push(to_sql(c, v)?);
            }
            let (w, wp) = where_clause(t, &q, &p["where"])?;
            if w == "1=1" {
                bail!("update without a condition is refused");
            }
            params.extend(wp);
            let r = db.execute(&format!("UPDATE {qt} SET {} WHERE {w}", parts.join(", ")), &params).await?;
            Ok(json!({"affected": r.rows_affected}))
        }
        "table.delete" => {
            let (w, params) = where_clause(t, &q, &p["where"])?;
            if w == "1=1" {
                bail!("delete without a condition is refused");
            }
            let r = db.execute(&format!("DELETE FROM {qt} WHERE {w}"), &params).await?;
            Ok(json!({"affected": r.rows_affected}))
        }
        _ => unreachable!(),
    }
}
