//! The real scheduler (law 9, constitution 7.12): a background task inside
//! the core, independent of visitors. Jobs come from the core and from
//! `cron` in plugin.json; schedules use cron syntax in `cron.timezone`.
//! Failed runs are retried with a growing delay; every run is logged.

use crate::app::{App, AppRef};
use anyhow::{anyhow, Result};
use wprust_data::SqlValue;
use chrono::TimeZone;
use std::collections::HashSet;
use std::str::FromStr;
use std::sync::Mutex;

#[derive(Debug, Clone)]
pub struct Job {
    pub id: String,
    pub owner: String,
    pub schedule: String,
    pub retries: u32,
    pub description: String,
}

/// Standard 5-field cron ("m h dom mon dow") -> the 6-field form of the `cron`
/// crate (seconds first); numeric weekdays 0-7 become names.
pub fn normalize_cron(s: &str) -> String {
    let parts: Vec<&str> = s.split_whitespace().collect();
    let mut p: Vec<String> = parts.iter().map(|x| x.to_string()).collect();
    if p.len() == 5 {
        p.insert(0, "0".into());
    }
    if p.len() >= 6 {
        const NAMES: [&str; 8] = ["SUN", "MON", "TUE", "WED", "THU", "FRI", "SAT", "SUN"];
        let dow = &p[5];
        let mapped: String = dow
            .split(',')
            .map(|item| {
                let (range, step) = match item.split_once('/') {
                    Some((r, s)) => (r.to_string(), Some(s.to_string())),
                    None => (item.to_string(), None),
                };
                let r = range
                    .split('-')
                    .map(|x| x.parse::<usize>().ok().filter(|n| *n <= 7).map(|n| NAMES[n].to_string()).unwrap_or_else(|| x.to_string()))
                    .collect::<Vec<_>>()
                    .join("-");
                match step {
                    Some(s) => format!("{r}/{s}"),
                    None => r,
                }
            })
            .collect::<Vec<_>>()
            .join(",");
        p[5] = mapped;
    }
    p.join(" ")
}

pub fn next_run(schedule: &str, tz: &str) -> Result<String> {
    let sched = cron::Schedule::from_str(&normalize_cron(schedule)).map_err(|e| anyhow!("bad schedule '{schedule}': {e}"))?;
    let tz: chrono_tz::Tz = tz.parse().map_err(|e| anyhow!("bad timezone: {e}"))?;
    let next = sched.upcoming(tz).next().ok_or_else(|| anyhow!("schedule '{schedule}' never fires"))?;
    Ok(chrono::Utc.from_utc_datetime(&next.naive_utc()).format("%Y-%m-%d %H:%M:%S").to_string())
}

/// All jobs of this composition.
pub fn jobs(app: &App) -> Vec<Job> {
    let cfg = app.cfg();
    let mut v = vec![
        Job {
            id: "core.cleaner".into(),
            owner: "core".into(),
            schedule: cfg.cleanup.cleaner_schedule.clone(),
            retries: 2,
            description: "Removes expired transients, old logs, MCP journal, security journal, sessions and extra revisions".into(),
        },
        Job {
            id: "core.vuln_check".into(),
            owner: "core".into(),
            schedule: cfg.security.vuln_check_schedule.clone(),
            retries: 1,
            description: "Checks plugins against RustSec advisories and their repositories for new versions; wakes the maintenance agent (26.8)".into(),
        },
        Job { id: "core.mail_queue".into(), owner: "core".into(), schedule: "* * * * *".into(), retries: 0, description: "Delivers queued mails".into() },
        Job { id: "core.publish_future".into(), owner: "core".into(), schedule: "* * * * *".into(), retries: 0, description: "Publishes scheduled posts".into() },
    ];
    if crate::currency::multi(app) {
        v.push(Job { id: "core.currency_rates".into(), owner: "core".into(), schedule: "15 */6 * * *".into(), retries: 3, description: "Updates exchange rates from the ECB".into() });
    }
    if cfg.updates.auto {
        v.push(Job {
            id: "core.update_check".into(),
            owner: "core".into(),
            schedule: cfg.updates.schedule.clone().unwrap_or_else(|| "30 4 * * *".into()),
            retries: 1,
            description: format!("Checks {} for updates ({} channel)", cfg.updates.source, cfg.updates.channel),
        });
    }
    for m in &app.manifests {
        for c in &m.cron {
            v.push(Job { id: format!("{}.{}", m.id, c.id), owner: m.id.clone(), schedule: c.schedule.clone(), retries: c.retries.unwrap_or(2), description: String::new() });
        }
    }
    v
}

/// Writes the job list to the database (new jobs scheduled, removed ones deleted).
pub async fn sync(app: &App) -> Result<()> {
    let tz = app.cfg().cron.timezone.clone();
    let list = jobs(app);
    let existing: Vec<(String, String)> =
        app.db().query("SELECT job_id, schedule FROM bs_cron_jobs", &[]).await?.iter().map(|r| (r.str("job_id"), r.str("schedule"))).collect();
    for j in &list {
        let next = next_run(&j.schedule, &tz)?;
        match existing.iter().find(|(id, _)| id == &j.id) {
            None => {
                app.db()
                    .execute(
                        "INSERT INTO bs_cron_jobs (job_id, owner, schedule, enabled, next_run, retries, failures) VALUES (?, ?, ?, 1, ?, ?, 0)",
                        &[j.id.clone().into(), j.owner.clone().into(), j.schedule.clone().into(), SqlValue::DateTime(next), (j.retries as i64).into()],
                    )
                    .await?;
            }
            Some((_, sched)) if sched != &j.schedule => {
                app.db()
                    .execute(
                        "UPDATE bs_cron_jobs SET schedule = ?, next_run = ?, retries = ? WHERE job_id = ?",
                        &[j.schedule.clone().into(), SqlValue::DateTime(next), (j.retries as i64).into(), j.id.clone().into()],
                    )
                    .await?;
            }
            _ => {}
        }
    }
    for (id, _) in existing {
        if !list.iter().any(|j| j.id == id) {
            app.db().execute("DELETE FROM bs_cron_jobs WHERE job_id = ?", &[id.into()]).await?;
        }
    }
    Ok(())
}

static RUNNING: Mutex<Option<HashSet<String>>> = Mutex::new(None);

/// The scheduler loop: wakes up every second, claims due jobs atomically
/// (so two processes during a graceful restart never run the same job twice).
pub async fn run_loop(app: AppRef, mut stop: tokio::sync::watch::Receiver<bool>) {
    if let Err(e) = sync(&app).await {
        app.log("error", "cron", &format!("cannot sync jobs: {e}"));
    }
    loop {
        tokio::select! {
            _ = tokio::time::sleep(std::time::Duration::from_secs(1)) => {}
            _ = stop.changed() => break,
        }
        let due = match app
            .db()
            .query("SELECT job_id, schedule, next_run, retries, failures FROM bs_cron_jobs WHERE enabled = 1 AND next_run <= ?", &[SqlValue::DateTime(crate::util::now())])
            .await
        {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!("cron poll failed: {e}");
                continue;
            }
        };
        for r in due {
            let id = r.str("job_id");
            {
                let mut g = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
                let set = g.get_or_insert_with(HashSet::new);
                if set.contains(&id) {
                    continue;
                }
                set.insert(id.clone());
            }
            let app2 = app.clone();
            let failures = r.i64("failures");
            let retries = r.i64("retries");
            let old_next = r.str("next_run");
            let schedule = r.str("schedule");
            tokio::spawn(async move {
                run_due(&app2, &id, &schedule, &old_next, failures, retries).await;
                let mut g = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(s) = g.as_mut() {
                    s.remove(&id);
                }
            });
        }
    }
}

async fn run_due(app: &App, id: &str, schedule: &str, old_next: &str, failures: i64, retries: i64) {
    let tz = app.cfg().cron.timezone.clone();
    let next = next_run(schedule, &tz).unwrap_or_else(|_| crate::util::now_plus_secs(3600));
    // Claim: only the process that moves next_run runs the job.
    let claimed = app
        .db()
        .execute(
            "UPDATE bs_cron_jobs SET next_run = ? WHERE job_id = ? AND next_run = ?",
            &[SqlValue::DateTime(next.clone()), id.into(), SqlValue::DateTime(old_next.to_string())],
        )
        .await
        .map(|r| r.rows_affected == 1)
        .unwrap_or(false);
    if !claimed {
        return;
    }
    let (status, msg) = match run_job(app, id, failures + 1).await {
        Ok(m) => ("ok", m),
        Err(e) => ("error", format!("{e:#}")),
    };
    let mut new_failures = 0;
    if status == "error" {
        new_failures = failures + 1;
        if new_failures <= retries {
            // Retry with a growing delay: 1, 2, 4... minutes, before the next regular run.
            let delay = 60 * (1i64 << (new_failures - 1).min(6));
            let retry_at = crate::util::now_plus_secs(delay);
            if retry_at < next {
                let _ = app.db().execute("UPDATE bs_cron_jobs SET next_run = ? WHERE job_id = ?", &[SqlValue::DateTime(retry_at), id.into()]).await;
            }
        } else {
            new_failures = 0;
        }
        app.log("error", "cron", &format!("job {id} failed: {msg}"));
    }
    let _ = app
        .db()
        .execute(
            "UPDATE bs_cron_jobs SET last_run = ?, last_status = ?, last_message = ?, failures = ? WHERE job_id = ?",
            &[SqlValue::DateTime(crate::util::now()), status.into(), msg.chars().take(1000).collect::<String>().into(), new_failures.into(), id.into()],
        )
        .await;
}

/// Runs one job now and records the run.
pub async fn run_job(app: &App, id: &str, attempt: i64) -> Result<String> {
    let started = crate::util::now();
    let rid = app
        .db()
        .execute(
            "INSERT INTO bs_cron_runs (job_id, started, status, attempt) VALUES (?, ?, 'running', ?)",
            &[id.into(), SqlValue::DateTime(started), attempt.into()],
        )
        .await?
        .last_insert_id;
    let res = execute(app, id).await;
    let (status, msg) = match &res {
        Ok(m) => ("ok", m.clone()),
        Err(e) => ("error", format!("{e:#}")),
    };
    app.db()
        .execute(
            "UPDATE bs_cron_runs SET finished = ?, status = ?, message = ? WHERE id = ?",
            &[SqlValue::DateTime(crate::util::now()), status.into(), msg.chars().take(2000).collect::<String>().into(), rid.into()],
        )
        .await?;
    res
}

async fn execute(app: &App, id: &str) -> Result<String> {
    match id {
        "core.cleaner" => cleaner(app).await,
        "core.vuln_check" => crate::lifecycle::vuln_check(app).await,
        "core.publish_future" => {
            let rows = app.db().query("SELECT id FROM bs_posts WHERE status = 'future' AND created <= ?", &[SqlValue::DateTime(crate::util::now())]).await?;
            for r in &rows {
                crate::content::set_status(app, r.i64("id"), "publish").await?;
            }
            Ok(format!("{} published", rows.len()))
        }
        "core.currency_rates" => crate::currency::refresh_rates(app).await,
        "core.mail_queue" => crate::mail::process_queue(app).await,
        "core.update_check" => crate::updates::check(app).await,
        other => {
            let (plugin, job) = other.split_once('.').ok_or_else(|| anyhow!("unknown job {other}"))?;
            let v = crate::hooks::blocking(|| app.plugins().call_sync(plugin, "cron", &serde_json::json!({"job": job})))?;
            Ok(v.as_str().unwrap_or("done").to_string())
        }
    }
}

/// The system cleaner (law 10): everything that accumulates has a lifetime.
pub async fn cleaner(app: &App) -> Result<String> {
    let cfg = app.cfg();
    let c = &cfg.cleanup;
    let mut report = Vec::new();
    let n = crate::transients::cleanup(app.db(), c.transients_max_idle_days).await?;
    report.push(format!("transients {n}"));
    let old = SqlValue::DateTime(crate::util::now_minus_days(c.logs_keep_days));
    let n = app.db().execute("DELETE FROM bs_log WHERE ts < ?", &[old.clone()]).await?.rows_affected;
    report.push(format!("log {n}"));
    let n = app.db().execute("DELETE FROM bs_cron_runs WHERE started < ?", &[old.clone()]).await?.rows_affected;
    report.push(format!("cron runs {n}"));
    let mcp_keep = c.mcp_journal_keep_days.unwrap_or(c.logs_keep_days);
    let n = app.db().execute("DELETE FROM bs_mcp_log WHERE ts < ?", &[SqlValue::DateTime(crate::util::now_minus_days(mcp_keep))]).await?.rows_affected;
    report.push(format!("mcp journal {n}"));
    let n = crate::security::cleanup(app).await?;
    report.push(format!("security journal {n}"));
    let n = app.db().execute("DELETE FROM bs_sessions WHERE expires < ?", &[SqlValue::DateTime(crate::util::now())]).await?.rows_affected;
    report.push(format!("sessions {n}"));
    let n = app.db().execute("DELETE FROM bs_mcp_keys WHERE kind = 'executor' AND expires < ?", &[old]).await?.rows_affected;
    report.push(format!("expired executor keys {n}"));
    let n = app.db().execute("DELETE FROM bs_mail_queue WHERE status <> 'pending' AND created < ?", &[SqlValue::DateTime(crate::util::now_minus_days(c.logs_keep_days))]).await?.rows_affected;
    report.push(format!("mail queue {n}"));
    let n = app.db().execute("DELETE FROM bs_404_log WHERE last_seen < ?", &[SqlValue::DateTime(crate::util::now_minus_days(c.logs_keep_days))]).await?.rows_affected;
    report.push(format!("404 journal {n}"));
    let n = crate::snapshots::prune(&app.paths.root, &cfg)?;
    report.push(format!("snapshots {n}"));
    // Auto-drafts are created when the editor opens; abandoned ones go after 7 days (as in WP).
    let drafts = app.db().query("SELECT id FROM bs_posts WHERE status = 'auto-draft' AND modified < ?", &[SqlValue::DateTime(crate::util::now_minus_days(7))]).await?;
    for r in &drafts {
        crate::content::delete(app, r.i64("id")).await?;
    }
    report.push(format!("auto-drafts {}", drafts.len()));
    let parents = app.db().query("SELECT DISTINCT parent_id FROM bs_posts WHERE type = 'revision'", &[]).await?;
    for r in parents {
        crate::content::prune_revisions(app.db(), r.i64("parent_id"), c.revisions_keep).await?;
    }
    // Plugin retention rules: { "<table>": "90d" } on a declared table with a created/created_at/updated_at column.
    for m in &app.manifests {
        for (table, age) in &m.retention {
            let Some(t) = m.tables.iter().find(|t| &t.name == table) else { continue };
            let Some(col) = t.columns.iter().find(|c| ["created_at", "created", "updated_at"].contains(&c.name.as_str())) else { continue };
            let days: i64 = age.trim_end_matches(['d', 'h']).parse().unwrap_or(30);
            let secs = if age.ends_with('h') { days * 3600 } else { days * 86400 };
            let real = crate::db::plugin_table_name(&m.id, &t.name);
            let db = app.data.for_key(&m.id);
            let n = db
                .execute(&format!("DELETE FROM {} WHERE {} < ?", db.dialect().quote(&real), db.dialect().quote(&col.name)), &[SqlValue::DateTime(crate::util::now_plus_secs(-secs))])
                .await?
                .rows_affected;
            report.push(format!("{}.{table} {n}", m.id));
        }
    }
    Ok(format!("removed: {}", report.join(", ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cron_normalization() {
        assert_eq!(normalize_cron("0 3 */3 * *"), "0 0 3 */3 * *");
        assert_eq!(normalize_cron("0 9 * * 1-5"), "0 0 9 * * MON-FRI");
        assert!(next_run("0 */6 * * *", "Europe/Madrid").is_ok());
        assert!(next_run("bad", "UTC").is_err());
    }
}
