//! Users, user roles and capabilities (from roles.json), passwords (argon2),
//! sessions and nonces (constitution 7.3).

use crate::app::App;
use crate::config::CapabilityDecl;
use crate::util;
use anyhow::{anyhow, bail, Context, Result};
use argon2::password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use wprust_data::{Row, SqlValue};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoleDef {
    pub name: String,
    pub capabilities: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Roles {
    pub roles: BTreeMap<String, (String, BTreeSet<String>)>,
}

impl Roles {
    pub fn load(path: &Path, extra: &[CapabilityDecl]) -> Result<Roles> {
        let raw = std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
        #[derive(Deserialize)]
        struct File {
            roles: BTreeMap<String, RoleDef>,
        }
        let f: File = serde_json::from_str(&raw).with_context(|| format!("{} is invalid", path.display()))?;
        let mut roles: BTreeMap<String, (String, BTreeSet<String>)> =
            f.roles.into_iter().map(|(k, v)| (k, (v.name, v.capabilities.into_iter().collect()))).collect();
        for c in extra {
            for r in &c.roles {
                if let Some(role) = roles.get_mut(r) {
                    role.1.insert(c.cap.clone());
                }
            }
        }
        if !roles.contains_key("administrator") {
            bail!("roles file must define 'administrator'");
        }
        Ok(Roles { roles })
    }

    pub fn has(&self, role: &str, cap: &str) -> bool {
        self.roles.get(role).map(|(_, caps)| caps.contains(cap)).unwrap_or(false)
    }

    pub fn names(&self) -> Vec<(String, String)> {
        // WordPress order: most powerful first.
        let order = ["administrator", "editor", "author", "contributor", "subscriber"];
        let mut v: Vec<(String, String)> = self.roles.iter().map(|(k, (n, _))| (k.clone(), n.clone())).collect();
        v.sort_by_key(|(k, _)| order.iter().position(|o| o == k).unwrap_or(99));
        v
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct User {
    pub id: i64,
    pub login: String,
    pub email: String,
    #[serde(skip)]
    pub pass_hash: String,
    pub display_name: String,
    pub nicename: String,
    pub url: String,
    pub registered: String,
    pub role: String,
    pub locale: String,
    pub admin_skin: String,
}

const USER_COLS: &str = "id, login, email, pass_hash, display_name, nicename, url, registered, role, locale, admin_skin";

impl User {
    fn from_row(r: &Row) -> User {
        User {
            id: r.i64("id"),
            login: r.str("login"),
            email: r.str("email"),
            pass_hash: r.str("pass_hash"),
            display_name: r.str("display_name"),
            nicename: r.str("nicename"),
            url: r.str("url"),
            registered: r.str("registered"),
            role: r.str("role"),
            locale: r.str("locale"),
            admin_skin: r.str("admin_skin"),
        }
    }
    pub fn view(&self) -> Json {
        json!({"id": self.id, "login": self.login, "email": self.email, "display_name": self.display_name,
               "nicename": self.nicename, "url": self.url, "registered": self.registered, "role": self.role,
               "locale": self.locale, "admin_skin": self.admin_skin})
    }
}

impl App {
    pub fn user_can(&self, u: &User, cap: &str) -> bool {
        self.roles.read().map(|r| r.has(&u.role, cap)).unwrap_or(false)
    }
}

pub fn hash_password(pw: &str) -> Result<String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default().hash_password(pw.as_bytes(), &salt).map(|h| h.to_string()).map_err(|e| anyhow!("hash: {e}"))
}

/// Verifies argon2 hashes and, for sites implemented from WordPress, the
/// WordPress formats: `$wp$2y$` (WordPress 6.8+), bcrypt, phpass `$P$` / `$H$`
/// and legacy md5. Non-argon2 hashes are replaced after a successful login.
pub fn verify_password(pw: &str, hash: &str) -> bool {
    if hash.starts_with("$argon2") {
        return PasswordHash::new(hash).map(|h| Argon2::default().verify_password(pw.as_bytes(), &h).is_ok()).unwrap_or(false);
    }
    crate::wphash::verify(pw, hash)
}

pub fn needs_rehash(hash: &str) -> bool {
    !hash.starts_with("$argon2")
}

/// Strong random password like wp_generate_password(24).
pub fn generate_password() -> String {
    use rand::Rng;
    const CH: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789!@#$%^&*()";
    let mut rng = rand::thread_rng();
    (0..24).map(|_| CH[rng.gen_range(0..CH.len())] as char).collect()
}

pub async fn get(app: &App, id: i64) -> Result<Option<User>> {
    if id <= 0 {
        return Ok(None);
    }
    Ok(app.db().query(&format!("SELECT {USER_COLS} FROM bs_users WHERE id = ?"), &[id.into()]).await?.first().map(User::from_row))
}

pub async fn by_login_or_email(app: &App, s: &str) -> Result<Option<User>> {
    let s = s.trim();
    Ok(app
        .db()
        .query(&format!("SELECT {USER_COLS} FROM bs_users WHERE login = ? OR email = ? LIMIT 1"), &[s.into(), s.into()])
        .await?
        .first()
        .map(User::from_row))
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct UserListArgs {
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub search: Option<String>,
    #[serde(default)]
    pub page: Option<u32>,
    #[serde(default)]
    pub per_page: Option<u32>,
    #[serde(default)]
    pub orderby: Option<String>,
    #[serde(default)]
    pub desc: bool,
}

pub async fn list(app: &App, a: &UserListArgs) -> Result<(Vec<User>, i64)> {
    let mut w = vec!["1=1".to_string()];
    let mut params: Vec<SqlValue> = vec![];
    if let Some(r) = &a.role {
        w.push("role = ?".into());
        params.push(r.clone().into());
    }
    if let Some(s) = a.search.as_ref().filter(|s| !s.is_empty()) {
        w.push("(login LIKE ? OR email LIKE ? OR display_name LIKE ?)".into());
        let l = format!("%{}%", wprust_data::like_escape(s));
        params.extend([l.clone().into(), l.clone().into(), l.into()]);
    }
    let wsql = w.join(" AND ");
    let total = app.db().query(&format!("SELECT COUNT(*) AS c FROM bs_users WHERE {wsql}"), &params).await?.first().map(|r| r.i64("c")).unwrap_or(0);
    let per = a.per_page.unwrap_or(20).clamp(1, 500) as i64;
    let page = a.page.unwrap_or(1).max(1) as i64;
    let ob = match a.orderby.as_deref() {
        Some("email") => "email",
        Some("name") => "display_name",
        Some("registered") => "registered",
        _ => "login",
    };
    let mut p2 = params.clone();
    p2.push(per.into());
    p2.push(((page - 1) * per).into());
    let rows = app
        .db()
        .query(&format!("SELECT {USER_COLS} FROM bs_users WHERE {wsql} ORDER BY {ob} {} LIMIT ? OFFSET ?", if a.desc { "DESC" } else { "ASC" }), &p2)
        .await?;
    Ok((rows.iter().map(User::from_row).collect(), total))
}

pub async fn role_counts(app: &App) -> Result<Vec<(String, i64)>> {
    Ok(app.db().query("SELECT role, COUNT(*) AS c FROM bs_users GROUP BY role", &[]).await?.iter().map(|r| (r.str("role"), r.i64("c"))).collect())
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct UserInput {
    #[serde(default)]
    pub login: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub first_name: Option<String>,
    #[serde(default)]
    pub last_name: Option<String>,
    #[serde(default)]
    pub nickname: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub locale: Option<String>,
    #[serde(default)]
    pub admin_skin: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
}

fn valid_email(e: &str) -> bool {
    let e = e.trim();
    e.len() >= 3 && e.contains('@') && !e.starts_with('@') && !e.ends_with('@') && !e.contains(' ')
}

pub async fn create(app: &App, u: UserInput) -> Result<i64> {
    let login = u.login.clone().unwrap_or_default().trim().to_string();
    if login.is_empty() || !login.chars().all(|c| c.is_alphanumeric() || "_-.@ ".contains(c)) {
        bail!("This username is invalid because it uses illegal characters. Please enter a valid username.");
    }
    let email = u.email.clone().unwrap_or_default().trim().to_string();
    if !valid_email(&email) {
        bail!("Please enter a valid email address.");
    }
    if by_login_or_email(app, &login).await?.is_some() {
        bail!("Sorry, that username already exists!");
    }
    if by_login_or_email(app, &email).await?.is_some() {
        bail!("Sorry, that email address is already used!");
    }
    let role = u.role.clone().unwrap_or_else(|| app.settings.get_str(&app.reg, "general", "default_role"));
    if !app.roles.read().map(|r| r.roles.contains_key(&role)).unwrap_or(false) {
        bail!("unknown role '{role}'");
    }
    let pw = u.password.clone().filter(|p| !p.is_empty()).unwrap_or_else(generate_password);
    let hash = hash_password(&pw)?;
    let display = u.display_name.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| login.clone());
    let r = app
        .db()
        .execute(
            "INSERT INTO bs_users (login, email, pass_hash, display_name, nicename, url, registered, status, role, locale, admin_skin) VALUES (?, ?, ?, ?, ?, ?, ?, 0, ?, ?, ?)",
            &[
                login.clone().into(),
                email.clone().into(),
                hash.into(),
                display.into(),
                util::slugify(&login).into(),
                u.url.clone().unwrap_or_default().into(),
                SqlValue::DateTime(util::now()),
                role.clone().into(),
                u.locale.clone().unwrap_or_default().into(),
                u.admin_skin.clone().unwrap_or_default().into(),
            ],
        )
        .await?;
    let id = r.last_insert_id;
    for (k, v) in [("first_name", &u.first_name), ("last_name", &u.last_name), ("nickname", &u.nickname), ("description", &u.description)] {
        let val = if k == "nickname" { v.clone().or(Some(login.clone())) } else { v.clone() };
        if let Some(val) = val {
            crate::meta::set(app, app.db(), &crate::meta::Obj::user(id), k, &Json::String(val), None).await?;
        }
    }
    crate::hooks::do_action(app, "user_registered", &json!({"id": id, "login": login, "email": email, "role": role})).await?;
    Ok(id)
}

pub async fn update(app: &App, id: i64, u: UserInput) -> Result<()> {
    let Some(cur) = get(app, id).await? else { bail!("user {id} does not exist") };
    let email = u.email.clone().map(|e| e.trim().to_string()).unwrap_or(cur.email.clone());
    if !valid_email(&email) {
        bail!("Please enter a valid email address.");
    }
    if email != cur.email {
        if let Some(o) = by_login_or_email(app, &email).await? {
            if o.id != id {
                bail!("This email is already registered. Please choose another one.");
            }
        }
    }
    let role = u.role.clone().unwrap_or(cur.role.clone());
    if !app.roles.read().map(|r| r.roles.contains_key(&role)).unwrap_or(false) {
        bail!("unknown role '{role}'");
    }
    let hash = match u.password.as_ref().filter(|p| !p.is_empty()) {
        Some(p) => hash_password(p)?,
        None => cur.pass_hash.clone(),
    };
    app.db()
        .execute(
            "UPDATE bs_users SET email = ?, pass_hash = ?, display_name = ?, url = ?, role = ?, locale = ?, admin_skin = ? WHERE id = ?",
            &[
                email.into(),
                hash.into(),
                u.display_name.clone().unwrap_or(cur.display_name).into(),
                u.url.clone().unwrap_or(cur.url).into(),
                role.into(),
                u.locale.clone().unwrap_or(cur.locale).into(),
                u.admin_skin.clone().unwrap_or(cur.admin_skin).into(),
                id.into(),
            ],
        )
        .await?;
    for (k, v) in [("first_name", &u.first_name), ("last_name", &u.last_name), ("nickname", &u.nickname), ("description", &u.description)] {
        if let Some(val) = v {
            crate::meta::set(app, app.db(), &crate::meta::Obj::user(id), k, &Json::String(val.clone()), None).await?;
        }
    }
    if u.password.as_ref().map(|p| !p.is_empty()).unwrap_or(false) {
        // Changing the password logs out other sessions.
        app.db().execute("DELETE FROM bs_sessions WHERE user_id = ?", &[id.into()]).await?;
    }
    Ok(())
}

/// Deletes a user; their posts go to `reassign` or are deleted.
pub async fn delete(app: &App, id: i64, reassign: Option<i64>) -> Result<()> {
    match reassign {
        Some(to) => {
            app.db().execute("UPDATE bs_posts SET author_id = ? WHERE author_id = ?", &[to.into(), id.into()]).await?;
        }
        None => {
            let ids: Vec<i64> = app.db().query("SELECT id FROM bs_posts WHERE author_id = ? AND type <> 'revision'", &[id.into()]).await?.iter().map(|r| r.i64("id")).collect();
            for p in ids {
                crate::content::delete(app, p).await?;
            }
        }
    }
    app.db()
        .batch(&[
            ("DELETE FROM bs_users WHERE id = ?".into(), vec![id.into()]),
            ("DELETE FROM bs_sessions WHERE user_id = ?".into(), vec![id.into()]),
            ("DELETE FROM bs_meta WHERE object_type = 'user' AND object_id = ?".into(), vec![id.into()]),
        ])
        .await?;
    Ok(())
}

pub async fn authenticate(app: &App, login: &str, password: &str) -> Result<User> {
    let u = by_login_or_email(app, login).await?;
    match u {
        Some(u) if verify_password(password, &u.pass_hash) => {
            if needs_rehash(&u.pass_hash) {
                let h = hash_password(password)?;
                app.db().execute("UPDATE bs_users SET pass_hash = ? WHERE id = ?", &[h.into(), u.id.into()]).await?;
                app.log("info", "users", &format!("password hash of user {} upgraded to argon2", u.id));
            }
            Ok(u)
        }
        Some(_) => bail!(
            "<strong>Error:</strong> The password you entered for the username <strong>{}</strong> is incorrect.",
            util::html_escape(login)
        ),
        None => bail!("<strong>Error:</strong> The username <strong>{}</strong> is not registered on this site. If you are unsure of your username, try your email address instead.", util::html_escape(login)),
    }
}

// ---------------------------------------------------------------------------
// Sessions
// ---------------------------------------------------------------------------

pub const SESSION_COOKIE: &str = "bs_session";

/// Creates a session; returns the raw token for the cookie.
pub async fn session_create(app: &App, user_id: i64, remember: bool, ip: &str, ua: &str) -> Result<(String, i64)> {
    let token = util::random_hex(32);
    let secs = if remember { 14 * 24 * 3600 } else { 2 * 24 * 3600 };
    app.db()
        .execute(
            "INSERT INTO bs_sessions (token_hash, user_id, created, expires, ip, ua) VALUES (?, ?, ?, ?, ?, ?)",
            &[
                util::sha256_hex(token.as_bytes()).into(),
                user_id.into(),
                SqlValue::DateTime(util::now()),
                SqlValue::DateTime(util::now_plus_secs(secs)),
                ip.chars().take(45).collect::<String>().into(),
                ua.chars().take(255).collect::<String>().into(),
            ],
        )
        .await?;
    Ok((token, secs))
}

pub async fn session_user(app: &App, token: &str) -> Result<Option<User>> {
    if token.len() != 64 {
        return Ok(None);
    }
    let rows = app
        .db()
        .query("SELECT user_id FROM bs_sessions WHERE token_hash = ? AND expires > ?", &[util::sha256_hex(token.as_bytes()).into(), SqlValue::DateTime(util::now())])
        .await?;
    match rows.first() {
        Some(r) => get(app, r.i64("user_id")).await,
        None => Ok(None),
    }
}

/// Ends every session of a user except the one with `keep_token` (empty: all of them).
pub async fn sessions_destroy_others(app: &App, user_id: i64, keep_token: &str) -> Result<u64> {
    let keep = if keep_token.is_empty() { String::new() } else { util::sha256_hex(keep_token.as_bytes()) };
    Ok(app.db().execute("DELETE FROM bs_sessions WHERE user_id = ? AND token_hash <> ?", &[user_id.into(), keep.into()]).await?.rows_affected)
}

pub async fn session_destroy(app: &App, token: &str) -> Result<()> {
    app.db().execute("DELETE FROM bs_sessions WHERE token_hash = ?", &[util::sha256_hex(token.as_bytes()).into()]).await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Nonces (like wp_create_nonce: 12-hour ticks, valid for two ticks)
// ---------------------------------------------------------------------------

fn tick() -> i64 {
    chrono::Utc::now().timestamp() / (12 * 3600)
}

fn nonce_for(secret: &str, action: &str, user_id: i64, session: &str, tick: i64) -> String {
    util::sha256_hex(format!("{secret}|{tick}|{action}|{user_id}|{session}").as_bytes())[..10].to_string()
}

pub fn create_nonce(app: &App, action: &str, user_id: i64, session: &str) -> String {
    nonce_for(&app.secret, action, user_id, session, tick())
}

pub fn verify_nonce(app: &App, nonce: &str, action: &str, user_id: i64, session: &str) -> bool {
    let t = tick();
    nonce == nonce_for(&app.secret, action, user_id, session, t) || nonce == nonce_for(&app.secret, action, user_id, session, t - 1)
}

// ---------------------------------------------------------------------------
// Password reset (key kept in a transient: one-off data with a lifetime)
// ---------------------------------------------------------------------------

pub async fn reset_key_create(app: &App, u: &User) -> Result<String> {
    let key = util::random_hex(10);
    crate::transients::set(app.db(), "core", &format!("pwreset:{}", u.id), &json!(util::sha256_hex(key.as_bytes())), 24 * 3600).await?;
    Ok(key)
}

pub async fn reset_key_check(app: &App, login: &str, key: &str) -> Result<User> {
    let u = by_login_or_email(app, login).await?.ok_or_else(|| anyhow!("Your password reset link appears to be invalid. Please request a new link below."))?;
    let stored = crate::transients::get(app.db(), &format!("pwreset:{}", u.id)).await?;
    match stored.and_then(|s| s.as_str().map(String::from)) {
        Some(h) if h == util::sha256_hex(key.as_bytes()) => Ok(u),
        _ => bail!("Your password reset link appears to be invalid. Please request a new link below."),
    }
}

pub async fn reset_key_consume(app: &App, u: &User) -> Result<()> {
    crate::transients::delete(app.db(), &format!("pwreset:{}", u.id)).await
}
