---
name: wprust-deploy
description: Install WP Rust on a Linux server, build, run under systemd behind nginx with TLS, update, roll back. Use for any deployment or server work.
---

# Deploying WP Rust

Reference files: `deploy/` (systemd unit, nginx site, install script). Production is Linux.

## Server preparation (Debian/Ubuntu)

```
apt-get install -y build-essential pkg-config git curl ca-certificates mariadb-server nginx certbot python3-certbot-nginx
curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain <toolchain in build.lock> -c clippy
cargo install --locked cargo-deny
```

The toolchain must equal the one recorded in `build.lock` (plugins are compiled on the site, the ABI
is checked). Create a system user `wprust`; the site root is owned by it.

## Database

MariaDB: create database and user; put `DB_DSN=mysql://user:pass@127.0.0.1:3306/db` in `.env`
(mode 600, never in system.json). SQLite works for small/local instances (`data` providers in system.json).

## Install and build

```
git clone <site repo> /srv/wprust && cd /srv/wprust
wprust install --admin-user <name> --admin-email <mail> --title "<site>"   # prints admin path, password, MCP keys once
wprust build                                                              # release build
```

Write the generated credentials to the owner's password manager, not to chat logs. `install`
generates a non-obvious admin path (`admin_path` in system.json).

## Run

`deploy/wprust.service` (systemd, `wprust serve`, restart on failure, hardening options) behind
`deploy/nginx-wprust.conf` (TLS by certbot, HTTP→HTTPS, proxy to `server.listen`, static `/bs-assets`
and `/uploads` with long cache). Set `security.hsts: true` once HTTPS works. Mail: `mail.transport: "smtp"`
with `mail.smtp` and the password in an env var.

## Updates and rollback

- Code: `git pull` (or the agent's branch), `wprust build` — the supervisor restarts workers without downtime; a failed build leaves the running version untouched.
- Database: every build with migrations takes a snapshot first (`wprust snapshot list/restore <id>`).
- Roll back code: `git checkout <tag>` + `wprust build`. Tag stable states (`wprust-git`).

## After deploy, verify

`curl -I https://<domain>/` (200, security headers), `/robots.txt`, `/sitemap.xml`, admin login at
`/<admin_path>/login`, `wprust verify --load`, `systemctl status wprust`, logs in `logs/`.
