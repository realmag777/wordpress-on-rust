//! Query engine (constitution 7.7): selection by content types with filters on
//! typed meta and taxonomies, ordering, pagination and facet counts. Used by
//! templates, admin screens, MCP and plugins alike.

use crate::app::App;
use crate::content::{self, Post};
use anyhow::{anyhow, bail, Result};
use wprust_data::{like_escape, Dialect, SqlValue};
use wprust_types::meta::{MetaValue, ValueType};
use wprust_types::query::*;
use serde_json::{json, Map, Value as Json};

/// WHERE clause under construction.
#[derive(Default, Clone)]
struct Where {
    parts: Vec<String>,
    params: Vec<SqlValue>,
}

impl Where {
    fn push(&mut self, sql: String, params: Vec<SqlValue>) {
        self.parts.push(sql);
        self.params.extend(params);
    }
    fn sql(&self) -> String {
        if self.parts.is_empty() {
            "1=1".into()
        } else {
            self.parts.join(" AND ")
        }
    }
}

fn ph(n: usize) -> String {
    vec!["?"; n].join(",")
}

/// Declared type of a meta key for the queried types, or a guess from the value.
fn key_type(app: &App, types: &[String], key: &str, sample: &Json) -> ValueType {
    for t in types {
        if let Some(d) = app.reg.meta_decl(t, key) {
            return d.ty;
        }
    }
    match sample {
        Json::Bool(_) => ValueType::Bool,
        Json::Number(n) if n.is_i64() => ValueType::Int,
        Json::Number(_) => ValueType::Decimal,
        Json::Object(o) if o.contains_key("currency") => ValueType::Money,
        Json::Array(a) => a.first().map(|f| key_type(app, &[], key, f)).unwrap_or(ValueType::String),
        _ => ValueType::String,
    }
}

fn bind_value(key: &str, ty: ValueType, v: &Json) -> Result<(SqlValue, Option<String>)> {
    let mv = MetaValue::from_json(key, ty, v).map_err(|e| anyhow!("{e}"))?;
    Ok(match mv {
        MetaValue::String(s) => (SqlValue::Text(s), None),
        MetaValue::Int(i) => (SqlValue::Int(i), None),
        MetaValue::Decimal(d) => (SqlValue::Decimal(d), None),
        MetaValue::Bool(b) => (SqlValue::Bool(b), None),
        MetaValue::Datetime(s) => (SqlValue::DateTime(s), None),
        MetaValue::Json(j) => (SqlValue::Text(j.to_string()), None),
        MetaValue::Money(m) => (SqlValue::Decimal(m.amount()), Some(m.currency().as_str().to_string())),
    })
}

fn meta_condition(app: &App, d: Dialect, types: &[String], f: &MetaFilter) -> Result<(String, Vec<SqlValue>)> {
    let sample = match &f.value {
        Json::Array(a) => a.first().cloned().unwrap_or(Json::Null),
        v => v.clone(),
    };
    let ty = key_type(app, types, &f.key, &sample);
    let col = format!("m.{}", crate::meta::column_for(ty));
    let cmp_col = if matches!(ty, ValueType::Decimal | ValueType::Money) { d.decimal_expr(&col) } else { col.clone() };
    let mut params: Vec<SqlValue> = vec![f.key.clone().into()];
    let lang_sql = match &f.lang {
        Some(l) => {
            params.push(l.clone().into());
            " AND (m.lang = ? OR m.lang IS NULL)"
        }
        None => " AND m.lang IS NULL",
    };
    let base = format!("SELECT 1 FROM bs_meta m WHERE m.object_type = 'post' AND m.object_id = p.id AND m.meta_key = ?{lang_sql}");
    let currency_guard = |cur: Option<String>, params: &mut Vec<SqlValue>| -> String {
        match cur {
            Some(c) => {
                params.push(c.into());
                " AND m.v_currency = ?".to_string()
            }
            None => String::new(),
        }
    };
    let cond = match f.op {
        MetaOp::Exists => return Ok((format!("EXISTS ({base})"), params)),
        MetaOp::NotExists => return Ok((format!("NOT EXISTS ({base})"), params)),
        MetaOp::Eq | MetaOp::Ne | MetaOp::Lt | MetaOp::Lte | MetaOp::Gt | MetaOp::Gte => {
            if ty == ValueType::Money && !f.value.is_object() {
                bail!("filter on money field '{}' needs an amount with a currency (no implicit conversion)", f.key);
            }
            let (v, cur) = bind_value(&f.key, ty, &f.value)?;
            let op = match f.op {
                MetaOp::Eq => "=",
                MetaOp::Ne => "<>",
                MetaOp::Lt => "<",
                MetaOp::Lte => "<=",
                MetaOp::Gt => ">",
                _ => ">=",
            };
            let rhs = if matches!(ty, ValueType::Decimal | ValueType::Money) && d == Dialect::Sqlite { "CAST(? AS REAL)" } else { "?" };
            params.push(v);
            let g = currency_guard(cur, &mut params);
            if f.op == MetaOp::Ne {
                // "not equal" also matches objects without the key, like WordPress.
                return Ok((format!("NOT EXISTS ({base} AND {cmp_col} = {rhs}{g})"), params));
            }
            format!("{cmp_col} {op} {rhs}{g}")
        }
        MetaOp::In | MetaOp::NotIn => {
            let arr = f.value.as_array().cloned().ok_or_else(|| anyhow!("'{}' needs a list for in/not_in", f.key))?;
            if arr.is_empty() {
                return Ok((if f.op == MetaOp::In { "1=0".into() } else { "1=1".into() }, vec![]));
            }
            for v in &arr {
                params.push(bind_value(&f.key, ty, v)?.0);
            }
            let inner = format!("{col} IN ({})", ph(arr.len()));
            if f.op == MetaOp::NotIn {
                return Ok((format!("NOT EXISTS ({base} AND {inner})"), params));
            }
            inner
        }
        MetaOp::Between => {
            let arr = f.value.as_array().cloned().unwrap_or_default();
            if arr.len() != 2 {
                bail!("'{}' between needs [from, to]", f.key);
            }
            let (a, ca) = bind_value(&f.key, ty, &arr[0])?;
            let (b, _) = bind_value(&f.key, ty, &arr[1])?;
            let rhs = if matches!(ty, ValueType::Decimal | ValueType::Money) && d == Dialect::Sqlite { "CAST(? AS REAL)" } else { "?" };
            params.push(a);
            params.push(b);
            let g = currency_guard(ca, &mut params);
            format!("{cmp_col} BETWEEN {rhs} AND {rhs}{g}")
        }
        MetaOp::Like => {
            params.push(format!("%{}%", like_escape(f.value.as_str().unwrap_or(""))).into());
            d.ilike(&col)
        }
    };
    Ok((format!("EXISTS ({base} AND {cond})"), params))
}

async fn tax_condition(app: &App, f: &TaxFilter) -> Result<(String, Vec<SqlValue>)> {
    if !app.reg.taxonomies.contains_key(&f.taxonomy) {
        bail!("unknown taxonomy '{}'", f.taxonomy);
    }
    let mut groups: Vec<Vec<i64>> = Vec::new();
    for t in &f.terms {
        let term = if let Some(id) = t.as_i64() {
            content::term_get(app, id).await?
        } else {
            content::term_by_slug(app, &f.taxonomy, t.as_str().unwrap_or("")).await?
        };
        let Some(term) = term else {
            groups.push(vec![-1]);
            continue;
        };
        let ids = if f.include_children { content::descendants(app, &f.taxonomy, term.id).await? } else { vec![term.id] };
        groups.push(ids);
    }
    if groups.is_empty() {
        return Ok(("1=1".into(), vec![]));
    }
    let sub = |ids: &[i64]| format!("p.id IN (SELECT r.object_id FROM bs_term_rel r WHERE r.term_id IN ({}))", ph(ids.len()));
    Ok(match f.op {
        TaxOp::In => {
            let all: Vec<i64> = groups.concat();
            (sub(&all), all.into_iter().map(SqlValue::Int).collect())
        }
        TaxOp::NotIn => {
            let all: Vec<i64> = groups.concat();
            (format!("NOT {}", sub(&all)), all.into_iter().map(SqlValue::Int).collect())
        }
        TaxOp::And => {
            let parts: Vec<String> = groups.iter().map(|g| sub(g)).collect();
            (parts.join(" AND "), groups.concat().into_iter().map(SqlValue::Int).collect())
        }
    })
}

pub struct Prepared {
    types: Vec<String>,
    base: Where,
    meta: Vec<(String, (String, Vec<SqlValue>))>,
    tax: Vec<(String, (String, Vec<SqlValue>))>,
}

impl Prepared {
    /// WHERE without the filters of one facet (disjunctive facets).
    fn where_except(&self, meta_key: Option<&str>, tax: Option<&str>) -> Where {
        let mut w = self.base.clone();
        for (k, (s, p)) in &self.meta {
            if Some(k.as_str()) != meta_key {
                w.push(s.clone(), p.clone());
            }
        }
        for (k, (s, p)) in &self.tax {
            if Some(k.as_str()) != tax {
                w.push(s.clone(), p.clone());
            }
        }
        w
    }
}

pub async fn prepare(app: &App, spec: &QuerySpec) -> Result<Prepared> {
    let types: Vec<String> = spec.types.as_ref().map(|t| t.to_vec()).unwrap_or_else(|| vec!["post".into()]);
    for t in &types {
        if !app.reg.types.contains_key(t) && t != "revision" && t != "any" {
            bail!("unknown content type '{t}'");
        }
    }
    let types: Vec<String> = if types.iter().any(|t| t == "any") {
        app.reg.types.values().filter(|t| t.public && t.id != "attachment").map(|t| t.id.clone()).collect()
    } else {
        types
    };
    let db = content::db_for(app, &types[0]);
    let d = db.dialect();
    let mut w = Where::default();
    w.push(format!("p.type IN ({})", ph(types.len())), types.iter().map(|t| t.clone().into()).collect());
    let statuses: Vec<String> = spec.status.as_ref().map(|s| s.to_vec()).unwrap_or_else(|| vec!["publish".into()]);
    if statuses.iter().any(|s| s == "any") {
        w.push("p.status NOT IN ('trash','auto-draft')".into(), vec![]);
    } else {
        w.push(format!("p.status IN ({})", ph(statuses.len())), statuses.iter().map(|s| s.clone().into()).collect());
    }
    if let Some(ids) = &spec.ids {
        if ids.is_empty() {
            w.push("1=0".into(), vec![]);
        } else {
            w.push(format!("p.id IN ({})", ph(ids.len())), ids.iter().map(|i| SqlValue::Int(*i)).collect());
        }
    }
    if let Some(ex) = &spec.exclude {
        if !ex.is_empty() {
            w.push(format!("p.id NOT IN ({})", ph(ex.len())), ex.iter().map(|i| SqlValue::Int(*i)).collect());
        }
    }
    if let Some(s) = &spec.slug {
        w.push("p.slug = ?".into(), vec![s.clone().into()]);
    }
    if let Some(pid) = spec.parent {
        w.push("p.parent_id = ?".into(), vec![pid.into()]);
    }
    if let Some(a) = spec.author {
        w.push("p.author_id = ?".into(), vec![a.into()]);
    }
    if let Some(list) = spec.authors.as_ref().filter(|l| !l.is_empty()) {
        w.push(format!("p.author_id IN ({})", ph(list.len())), list.iter().map(|i| SqlValue::Int(*i)).collect());
    }
    if let Some(m) = spec.mime.as_deref().filter(|m| !m.trim().is_empty()) {
        let mut ors = Vec::new();
        let mut params: Vec<SqlValue> = Vec::new();
        for part in m.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            if part.contains('/') {
                ors.push("p.mime = ?");
                params.push(part.to_string().into());
            } else {
                ors.push("p.mime LIKE ?");
                params.push(format!("{part}/%").into());
            }
        }
        w.push(format!("({})", ors.join(" OR ")), params);
    }
    if let Some(f) = &spec.date_from {
        let v = wprust_types::meta::normalize_datetime(&pad_date(f, false)).ok_or_else(|| anyhow!("bad date_from"))?;
        w.push("p.created >= ?".into(), vec![SqlValue::DateTime(v)]);
    }
    if let Some(t) = &spec.date_to {
        let v = wprust_types::meta::normalize_datetime(&pad_date(t, true)).ok_or_else(|| anyhow!("bad date_to"))?;
        w.push("p.created <= ?".into(), vec![SqlValue::DateTime(v)]);
    }
    if let Some(s) = spec.search.as_ref().map(|s| s.trim()).filter(|s| !s.is_empty()) {
        let default_lang = app.cfg().site.default_language.clone();
        let lang = spec.lang.clone().filter(|l| *l != default_lang);
        for word in s.split_whitespace().take(10) {
            let l = format!("%{}%", like_escape(word));
            let mut cond = format!("({} OR {} OR {}", d.ilike("p.title"), d.ilike("p.content"), d.ilike("p.excerpt"));
            let mut params: Vec<SqlValue> = vec![l.clone().into(), l.clone().into(), l.clone().into()];
            if let Some(lg) = &lang {
                cond.push_str(&format!(
                    " OR p.id IN (SELECT i.post_id FROM bs_post_i18n i WHERE i.lang = ? AND ({} OR {}))",
                    d.ilike("i.title"),
                    d.ilike("i.content")
                ));
                params.push(lg.clone().into());
                params.push(l.clone().into());
                params.push(l.clone().into());
            }
            // Like WordPress' media library: attachments are found by their file name too.
            if types.iter().any(|t| t == "attachment") {
                cond.push_str(&format!(" OR p.id IN (SELECT fm.object_id FROM bs_meta fm WHERE fm.object_type = 'post' AND fm.meta_key = 'attached_file' AND {})", d.ilike("fm.v_string")));
                params.push(l.into());
            }
            cond.push(')');
            w.push(cond, params);
        }
    }
    let mut meta = Vec::new();
    for f in &spec.meta {
        meta.push((f.key.clone(), meta_condition(app, d, &types, f)?));
    }
    let mut tax = Vec::new();
    for f in &spec.tax {
        // A filter kept in facets (the archive's own term) is not dropped by where_except: it is the
        // page context, not a choice of the visitor.
        let key = if f.keep_in_facets { String::new() } else { f.taxonomy.clone() };
        tax.push((key, tax_condition(app, f).await?));
    }
    Ok(Prepared { types, base: w, meta, tax })
}

fn pad_date(s: &str, end: bool) -> String {
    match s.len() {
        4 => format!("{s}-{}", if end { "12-31 23:59:59" } else { "01-01" }),
        7 => {
            if end {
                let (y, m) = (s[..4].parse::<i32>().unwrap_or(1970), s[5..7].parse::<u32>().unwrap_or(1));
                let last = chrono::NaiveDate::from_ymd_opt(if m == 12 { y + 1 } else { y }, if m == 12 { 1 } else { m + 1 }, 1)
                    .and_then(|d| d.pred_opt())
                    .map(|d| d.format("%d").to_string())
                    .unwrap_or_else(|| "28".into());
                format!("{s}-{last} 23:59:59")
            } else {
                format!("{s}-01")
            }
        }
        10 if end => format!("{s} 23:59:59"),
        _ => s.to_string(),
    }
}

fn order_sql(app: &App, d: Dialect, types: &[String], order: &str) -> Result<(String, String, Vec<SqlValue>)> {
    // returns (join, order by, join params)
    if order == "rand" {
        return Ok((String::new(), d.random().to_string(), vec![]));
    }
    let (field, dir) = match order.rsplit_once('_') {
        Some((f, dir)) if dir == "asc" || dir == "desc" => (f.to_string(), dir.to_uppercase()),
        _ => (order.to_string(), "DESC".into()),
    };
    if let Some(key) = field.strip_prefix("meta.") {
        let ty = key_type(app, types, key, &Json::Null);
        let col = format!("om.{}", crate::meta::column_for(ty));
        let expr = if matches!(ty, ValueType::Decimal | ValueType::Money) { d.decimal_expr(&col) } else { col };
        return Ok((
            "LEFT JOIN bs_meta om ON om.object_type = 'post' AND om.object_id = p.id AND om.meta_key = ? AND om.lang IS NULL".into(),
            format!("{expr} {dir}, p.id {dir}"),
            vec![key.to_string().into()],
        ));
    }
    let col = match field.as_str() {
        "date" => "p.created",
        "modified" => "p.modified",
        "title" => "p.title",
        "menu_order" => "p.menu_order",
        "id" => "p.id",
        "slug" => "p.slug",
        "author" => "p.author_id",
        "parent" => "p.parent_id",
        other => bail!("unknown order '{other}'"),
    };
    Ok((String::new(), format!("{col} {dir}, p.id {dir}"), vec![]))
}

/// Runs a query and returns post views.
pub async fn run(app: &App, spec: &QuerySpec) -> Result<QueryResult> {
    run_with(app, spec, &Json::Null).await
}

/// Like `run`, with arguments for the `query_spec` filter. The main query of an archive passes
/// {main: true, kind, type, term, query: {URL params}, currency, lang}, so a plugin (a product
/// filter) can narrow the archive by URL parameters.
pub async fn run_with(app: &App, spec: &QuerySpec, args: &Json) -> Result<QueryResult> {
    Ok(run_main(app, spec, args).await?.0)
}

/// `run_with` that also returns the spec after the filters (the archive keeps it for facets).
pub async fn run_main(app: &App, spec: &QuerySpec, args: &Json) -> Result<(QueryResult, QuerySpec)> {
    let spec_v = crate::hooks::apply_filters(app, "query_spec", serde_json::to_value(spec)?, args).await?;
    let spec: QuerySpec = serde_json::from_value(spec_v)?;
    let r = run_spec(app, &spec).await?;
    Ok((r, spec))
}

async fn run_spec(app: &App, spec: &QuerySpec) -> Result<QueryResult> {
    let spec = spec.clone();
    let prep = prepare(app, &spec).await?;
    let db = content::db_for(app, &prep.types[0]);
    let d = db.dialect();
    let w = prep.where_except(None, None);
    let total = db
        .query(&format!("SELECT COUNT(*) AS c FROM bs_posts p WHERE {}", w.sql()), &w.params)
        .await?
        .first()
        .map(|r| r.i64("c"))
        .unwrap_or(0) as u64;
    let per_page = spec.limit.unwrap_or_else(|| app.settings.get_i64(&app.reg, "reading", "posts_per_page").max(1) as u32).clamp(1, 500);
    let page = spec.page.unwrap_or(1).max(1);
    let offset = spec.offset.unwrap_or((page - 1) * per_page);
    let mut items = Vec::new();
    if !spec.count_only && total > 0 {
        let order = spec.order.clone().unwrap_or_else(|| "date_desc".into());
        let (join, ob, jp) = order_sql(app, d, &prep.types, &order)?;
        let cols = content::post_cols().split(", ").map(|c| format!("p.{c}")).collect::<Vec<_>>().join(", ");
        let mut params = jp;
        params.extend(w.params.clone());
        params.push(SqlValue::Int(per_page as i64));
        params.push(SqlValue::Int(offset as i64));
        let rows = db
            .query(&format!("SELECT {cols} FROM bs_posts p {join} WHERE {} ORDER BY {ob} LIMIT ? OFFSET ?", w.sql()), &params)
            .await?;
        let posts: Vec<Post> = rows.iter().map(Post::from_row).collect();
        let default_lang = app.cfg().site.default_language.clone();
        let lang = spec.lang.clone().filter(|l| *l != default_lang);
        items = content::views(app, &posts, lang.as_deref(), true).await?;
    }
    let mut facets = Map::new();
    for f in &spec.facets {
        facets.insert(f.key.clone(), facet(app, &prep, f).await?);
    }
    let pages = if total == 0 { 0 } else { total.div_ceil(per_page as u64) as u32 };
    Ok(QueryResult { items, total, page, pages, per_page, facets })
}

async fn facet(app: &App, prep: &Prepared, f: &FacetSpec) -> Result<Json> {
    let db = content::db_for(app, &prep.types[0]);
    let d = db.dialect();
    let limit = f.limit.unwrap_or(50) as i64;
    match f.kind {
        FacetKind::Tax => {
            if !app.reg.taxonomies.contains_key(&f.key) {
                bail!("unknown taxonomy '{}' in facets", f.key);
            }
            let w = prep.where_except(None, Some(&f.key));
            let mut params = vec![SqlValue::Text(f.key.clone())];
            params.extend(w.params.clone());
            params.push(SqlValue::Int(limit));
            let rows = db
                .query(
                    &format!(
                        "SELECT t.id, t.name, t.slug, COUNT(DISTINCT p.id) AS c FROM bs_posts p JOIN bs_term_rel r ON r.object_id = p.id JOIN bs_terms t ON t.id = r.term_id AND t.taxonomy = ? WHERE {} GROUP BY t.id, t.name, t.slug ORDER BY c DESC, t.name ASC LIMIT ?",
                        w.sql()
                    ),
                    &params,
                )
                .await?;
            Ok(Json::Array(
                rows.iter().map(|r| json!({"value": r.str("slug"), "id": r.i64("id"), "label": r.str("name"), "count": r.i64("c")})).collect(),
            ))
        }
        FacetKind::Meta => {
            let ty = key_type(app, &prep.types, &f.key, &Json::Null);
            let col = format!("m.{}", crate::meta::column_for(ty));
            let w = prep.where_except(Some(&f.key), None);
            if let Some(ranges) = &f.ranges {
                let expr = if matches!(ty, ValueType::Decimal | ValueType::Money) { d.decimal_expr(&col) } else { col.clone() };
                let mut out = Vec::new();
                for (from, to) in ranges {
                    let mut conds = vec![];
                    let mut params: Vec<SqlValue> = vec![f.key.clone().into()];
                    if let Some(a) = from {
                        conds.push(format!("{expr} >= ?"));
                        params.push(bind_value(&f.key, if ty == ValueType::Money { ValueType::Decimal } else { ty }, a)?.0);
                    }
                    if let Some(b) = to {
                        conds.push(format!("{expr} < ?"));
                        params.push(bind_value(&f.key, if ty == ValueType::Money { ValueType::Decimal } else { ty }, b)?.0);
                    }
                    params.extend(w.params.clone());
                    let cond = if conds.is_empty() { "1=1".to_string() } else { conds.join(" AND ") };
                    let c = db
                        .query(
                            &format!(
                                "SELECT COUNT(DISTINCT p.id) AS c FROM bs_posts p JOIN bs_meta m ON m.object_type = 'post' AND m.object_id = p.id AND m.meta_key = ? AND m.lang IS NULL AND {cond} WHERE {}",
                                w.sql()
                            ),
                            &params,
                        )
                        .await?
                        .first()
                        .map(|r| r.i64("c"))
                        .unwrap_or(0);
                    out.push(json!({"value": [from, to], "label": range_label(from.as_ref(), to.as_ref()), "count": c}));
                }
                return Ok(Json::Array(out));
            }
            let mut params: Vec<SqlValue> = vec![f.key.clone().into()];
            params.extend(w.params.clone());
            params.push(SqlValue::Int(limit));
            let rows = db
                .query(
                    &format!(
                        "SELECT {col} AS v, COUNT(DISTINCT p.id) AS c FROM bs_posts p JOIN bs_meta m ON m.object_type = 'post' AND m.object_id = p.id AND m.meta_key = ? AND m.lang IS NULL WHERE {} GROUP BY {col} ORDER BY c DESC LIMIT ?",
                        w.sql()
                    ),
                    &params,
                )
                .await?;
            Ok(Json::Array(
                rows.iter()
                    .map(|r| {
                        let v = match ty {
                            ValueType::Int => r.opt_i64("v").map(Json::from).unwrap_or(Json::Null),
                            ValueType::Bool => r.get("v").as_bool().map(Json::Bool).unwrap_or(Json::Null),
                            ValueType::Decimal | ValueType::Money => {
                                r.get("v").as_decimal().map(|x| Json::String(x.normalize().to_string())).unwrap_or(Json::Null)
                            }
                            _ => r.opt_str("v").map(Json::String).unwrap_or(Json::Null),
                        };
                        let label = match &v {
                            Json::String(s) => s.clone(),
                            other => other.to_string(),
                        };
                        json!({"value": v, "label": label, "count": r.i64("c")})
                    })
                    .collect(),
            ))
        }
    }
}

/// Months that have posts of a type (for the "All dates" filter of list screens).
pub async fn months(app: &App, ptype: &str) -> Result<Vec<String>> {
    let db = content::db_for(app, ptype);
    let ym = db.dialect().year_month("created");
    Ok(db
        .query(
            &format!("SELECT DISTINCT {ym} AS ym FROM bs_posts WHERE type = ? AND status NOT IN ('trash','auto-draft') ORDER BY ym DESC"),
            &[ptype.into()],
        )
        .await?
        .iter()
        .map(|r| r.str("ym"))
        .collect())
}

/// Counts per status for the "All | Published | Drafts | Trash" views.
pub async fn status_counts(app: &App, ptype: &str) -> Result<Vec<(String, i64)>> {
    let db = content::db_for(app, ptype);
    Ok(db
        .query("SELECT status, COUNT(*) AS c FROM bs_posts WHERE type = ? GROUP BY status", &[ptype.into()])
        .await?
        .iter()
        .map(|r| (r.str("status"), r.i64("c")))
        .collect())
}

/// "10 – 50", "10+", "up to 10" (open ends are not printed as null).
fn range_label(from: Option<&Json>, to: Option<&Json>) -> String {
    let show = |v: &Json| v.as_str().map(String::from).unwrap_or_else(|| v.to_string());
    match (from.filter(|v| !v.is_null()), to.filter(|v| !v.is_null())) {
        (Some(a), Some(b)) => format!("{} – {}", show(a), show(b)),
        (Some(a), None) => format!("{}+", show(a)),
        (None, Some(b)) => format!("up to {}", show(b)),
        (None, None) => "all".into(),
    }
}
