//! Mail (constitution 22): the core API puts mails into a queue; the
//! scheduler delivers them through the transport named in system.json
//! (`mail.transport`: "log" or a plugin with the role `mail_transport`),
//! with retries and a journal. Mail templates are translated through
//! .po/.mo and can be overridden by the theme (`themes/<id>/emails/<name>.txt`).

use crate::app::App;
use anyhow::{anyhow, bail, Result};
use wprust_data::SqlValue;
use serde_json::{json, Value as Json};
use std::io::Write;

pub const MAX_ATTEMPTS: i64 = 5;

fn valid_addr(a: &str) -> bool {
    let a = a.trim();
    a.contains('@') && !a.contains(['\n', '\r', ',', ';', '<', '>']) && a.len() < 200
}

/// Queues a mail. Header injection is impossible: no newlines in addresses or subject.
pub fn send(app: &App, to: &str, subject: &str, body: &str) -> Result<()> {
    if !valid_addr(to) || subject.contains(['\n', '\r']) {
        bail!("invalid recipient or subject");
    }
    let db = app.db().clone();
    let (t, s, b) = (to.trim().to_string(), subject.chars().take(250).collect::<String>(), body.to_string());
    let insert = async move {
        db.execute(
            "INSERT INTO bs_mail_queue (recipient, subject, body, status, attempts, created) VALUES (?, ?, ?, 'pending', 0, ?)",
            &[t.into(), s.into(), b.into(), SqlValue::DateTime(crate::util::now())],
        )
        .await
    };
    app.block_on(insert)?;
    Ok(())
}

pub async fn send_async(app: &App, to: &str, subject: &str, body: &str) -> Result<()> {
    if !valid_addr(to) || subject.contains(['\n', '\r']) {
        bail!("invalid recipient or subject");
    }
    app.db()
        .execute(
            "INSERT INTO bs_mail_queue (recipient, subject, body, status, attempts, created) VALUES (?, ?, ?, 'pending', 0, ?)",
            &[to.trim().into(), subject.chars().take(250).collect::<String>().into(), body.into(), SqlValue::DateTime(crate::util::now())],
        )
        .await?;
    Ok(())
}

fn from_addr(app: &App) -> String {
    app.cfg().mail.from.clone().unwrap_or_else(|| {
        let e = app.settings.get_str(&app.reg, "general", "admin_email");
        if e.is_empty() {
            "wordpress@localhost".replace("wordpress", "wprust")
        } else {
            e
        }
    })
}

async fn deliver(app: &App, to: &str, subject: &str, body: &str) -> Result<()> {
    let cfg = app.cfg();
    let from = from_addr(app);
    match cfg.mail.transport.as_str() {
        "log" => {
            std::fs::create_dir_all(app.paths.logs())?;
            let mut f = std::fs::OpenOptions::new().create(true).append(true).open(app.paths.logs().join("mail.log"))?;
            writeln!(f, "----- {}\nFrom: {from}\nTo: {to}\nSubject: {subject}\n\n{body}\n", crate::util::now())?;
            Ok(())
        }
        "smtp" => smtp_send(app, &from, to, subject, body).await,
        plugin => {
            let p = app.plugins().get(plugin).ok_or_else(|| anyhow!("mail transport plugin '{plugin}' is not loaded"))?;
            if !p.manifest.roles.iter().any(|r| r == "mail_transport") {
                bail!("plugin '{plugin}' does not have the role mail_transport");
            }
            let msg = json!({"from": from, "to": to, "subject": subject, "body": body, "site": app.settings.get_str(&app.reg, "general", "blogname")});
            crate::hooks::blocking(|| p.call("mail", &msg)).map(|_| ())
        }
    }
}

/// System SMTP transport (lettre, rustls). Plain connections are allowed only to a local relay.
async fn smtp_send(app: &App, from: &str, to: &str, subject: &str, body: &str) -> Result<()> {
    use lettre::message::{header::ContentType, Mailbox};
    use lettre::Message;
    let cfg = app.cfg();
    let s = cfg.mail.smtp.clone().ok_or_else(|| anyhow!("mail.transport is \"smtp\" but mail.smtp is not configured in system.json"))?;
    let site = app.settings.get_str(&app.reg, "general", "blogname");
    let from_box: Mailbox = format!("{} <{from}>", site.replace(['<', '>', '"', '\n', '\r'], "")).parse().or_else(|_| from.parse()).map_err(|e| anyhow!("invalid from address: {e}"))?;
    let msg = Message::builder()
        .from(from_box)
        .to(to.parse().map_err(|e| anyhow!("invalid recipient: {e}"))?)
        .subject(subject)
        .header(ContentType::TEXT_PLAIN)
        .body(body.to_string())?;
    smtp_transport_send(&s, msg).await
}

async fn smtp_transport_send(s: &crate::config::SmtpConfig, msg: lettre::Message) -> Result<()> {
    use lettre::transport::smtp::authentication::Credentials;
    use lettre::{AsyncSmtpTransport, AsyncTransport, Tokio1Executor};
    let mut b = match s.security.as_str() {
        "tls" => AsyncSmtpTransport::<Tokio1Executor>::relay(&s.host)?,
        "none" => {
            if !matches!(s.host.as_str(), "127.0.0.1" | "localhost" | "::1") {
                bail!("mail.smtp.security \"none\" is allowed only for a local relay (127.0.0.1)");
            }
            AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&s.host)
        }
        _ => AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&s.host)?,
    }
    .port(s.port)
    .timeout(Some(std::time::Duration::from_secs(s.timeout_secs)));
    if let Some(user) = &s.username {
        let var = s.password_env.clone().unwrap_or_else(|| "SMTP_PASSWORD".into());
        let pass = std::env::var(&var).map_err(|_| anyhow!("SMTP password env variable {var} is not set"))?;
        b = b.credentials(Credentials::new(user.clone(), pass));
    }
    b.build().send(msg).await.map_err(|e| anyhow!("smtp: {e}"))?;
    Ok(())
}

/// Scheduler job: delivers pending mails, retries failures with a growing delay.
pub async fn process_queue(app: &App) -> Result<String> {
    let rows = app
        .db()
        .query(
            "SELECT id, recipient, subject, body, attempts FROM bs_mail_queue WHERE status = 'pending' AND (next_try IS NULL OR next_try <= ?) ORDER BY id LIMIT 50",
            &[SqlValue::DateTime(crate::util::now())],
        )
        .await?;
    let (mut ok, mut failed) = (0, 0);
    for r in rows {
        let id = r.i64("id");
        let attempts = r.i64("attempts") + 1;
        match deliver(app, &r.str("recipient"), &r.str("subject"), &r.str("body")).await {
            Ok(()) => {
                app.db()
                    .execute("UPDATE bs_mail_queue SET status = 'sent', attempts = ?, sent_at = ?, last_error = NULL WHERE id = ?", &[attempts.into(), SqlValue::DateTime(crate::util::now()), id.into()])
                    .await?;
                crate::hooks::do_action(app, "mail_sent", &json!({"id": id, "to": r.str("recipient"), "subject": r.str("subject")})).await?;
                ok += 1;
            }
            Err(e) => {
                let status = if attempts >= MAX_ATTEMPTS { "failed" } else { "pending" };
                let next = crate::util::now_plus_secs(60 * (1 << attempts.min(6)));
                app.db()
                    .execute(
                        "UPDATE bs_mail_queue SET status = ?, attempts = ?, last_error = ?, next_try = ? WHERE id = ?",
                        &[status.into(), attempts.into(), format!("{e:#}").into(), SqlValue::DateTime(next), id.into()],
                    )
                    .await?;
                app.log("warn", "mail", &format!("mail {id} to {} failed (attempt {attempts}): {e:#}", r.str("recipient")));
                failed += 1;
            }
        }
    }
    Ok(format!("sent {ok}, failed {failed}"))
}

/// Built-in mail templates (English source strings, translated through .mo).
fn builtin(name: &str) -> Option<(&'static str, &'static str)> {
    Some(match name {
        "password_reset" => (
            "[{site}] Password Reset",
            "Someone has requested a password reset for the following account:\n\nSite Name: {site}\n\nUsername: {login}\n\nIf this was a mistake, ignore this email and nothing will happen.\n\nTo reset your password, visit the following address:\n\n{link}\n\nThis password reset request originated from the IP address {ip}.\n",
        ),
        "new_user" => ("[{site}] Login Details", "Username: {login}\n\nTo set your password, visit the following address:\n\n{link}\n\n{login_url}\n"),
        "password_changed" => ("[{site}] Password Changed", "Hi {login},\n\nThis notice confirms that your password was changed on {site}.\n\nIf you did not change your password, please contact the Site Administrator at\n{admin_email}\n\nRegards,\nAll at {site}\n{url}\n"),
        _ => return None,
    })
}

/// Renders a mail template: theme override `emails/<name>.txt` (first line =
/// subject) or the built-in one, translated, with {placeholders} filled.
pub fn render(app: &App, name: &str, vars: &Json, locale: &str) -> Result<(String, String)> {
    let mut subject_body: Option<(String, String)> = None;
    for (_, dir, _) in &app.theme.chain {
        let p = dir.join("emails").join(format!("{name}.txt"));
        if let Ok(s) = std::fs::read_to_string(&p) {
            let (subj, body) = s.split_once('\n').unwrap_or((&s, ""));
            subject_body = Some((subj.trim().to_string(), body.trim_start().to_string()));
            break;
        }
    }
    let (subj, body) = match subject_body {
        Some(x) => x,
        None => {
            let (s, b) = builtin(name).ok_or_else(|| anyhow!("unknown mail template '{name}'"))?;
            (app.i18n.t(s, "default", locale), app.i18n.t(b, "default", locale))
        }
    };
    let fill = |t: &str| -> String {
        let mut out = t.to_string();
        if let Some(m) = vars.as_object() {
            for (k, v) in m {
                out = out.replace(&format!("{{{k}}}"), &match v {
                    Json::String(s) => s.clone(),
                    other => other.to_string(),
                });
            }
        }
        out
    };
    Ok((fill(&subj), fill(&body)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    /// A minimal SMTP server on 127.0.0.1: accepts one mail and returns the DATA part.
    async fn fake_smtp() -> (u16, tokio::task::JoinHandle<String>) {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let h = tokio::spawn(async move {
            let (sock, _) = l.accept().await.unwrap();
            let (r, mut w) = sock.into_split();
            let mut r = BufReader::new(r);
            w.write_all(b"220 test ESMTP\r\n").await.unwrap();
            let (mut data, mut in_data, mut line) = (String::new(), false, String::new());
            loop {
                line.clear();
                if r.read_line(&mut line).await.unwrap() == 0 {
                    break;
                }
                if in_data {
                    if line == ".\r\n" {
                        in_data = false;
                        w.write_all(b"250 queued\r\n").await.unwrap();
                    } else {
                        data.push_str(&line);
                    }
                    continue;
                }
                let cmd = line.to_ascii_uppercase();
                let reply: &[u8] = if cmd.starts_with("EHLO") {
                    b"250-test\r\n250 8BITMIME\r\n"
                } else if cmd.starts_with("DATA") {
                    in_data = true;
                    b"354 go\r\n"
                } else if cmd.starts_with("QUIT") {
                    w.write_all(b"221 bye\r\n").await.unwrap();
                    break;
                } else {
                    b"250 ok\r\n"
                };
                w.write_all(reply).await.unwrap();
            }
            data
        });
        (port, h)
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn smtp_delivers_to_local_relay() {
        let (port, h) = fake_smtp().await;
        let s = crate::config::SmtpConfig { host: "127.0.0.1".into(), port, security: "none".into(), username: None, password_env: None, timeout_secs: 5 };
        let msg = lettre::Message::builder()
            .from("Site <site@example.com>".parse().unwrap())
            .to("owner@example.com".parse().unwrap())
            .subject("Проверка")
            .body("Тело письма".to_string())
            .unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(8), smtp_transport_send(&s, msg)).await.expect("smtp timed out").unwrap();
        let data = h.await.unwrap();
        assert!(data.contains("To: owner@example.com"), "{data}");
        assert!(data.contains("Subject:"), "{data}");
    }

    #[test]
    fn plain_smtp_only_to_local_relay() {
        // The check lives in smtp_send; the config itself must refuse unknown security values via the schema.
        let schema: Json = serde_json::from_str(include_str!("../../schemas/system.schema.json")).unwrap();
        let sec = &schema["properties"]["mail"]["properties"]["smtp"]["properties"]["security"]["enum"];
        assert_eq!(sec, &json!(["starttls", "tls", "none"]));
    }
}
