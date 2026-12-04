#!/bin/sh
# Installs a WP Rust site on Debian/Ubuntu as a service behind nginx.
# Run as root from a copy of the site sources:
#   sh deploy/install-debian.sh <domain> <admin-email> [--tls]
# Idempotent: re-running updates the build and the configs.
set -eu
DOMAIN=${1:?domain}
EMAIL=${2:?admin email}
TLS=${3:-}
SRC=$(cd "$(dirname "$0")/.." && pwd)
DST=/srv/wprust

export DEBIAN_FRONTEND=noninteractive
apt-get update -qq
apt-get install -y -qq build-essential pkg-config git curl ca-certificates mariadb-server nginx rsync >/dev/null
[ -n "$TLS" ] && apt-get install -y -qq certbot python3-certbot-nginx >/dev/null

id wprust >/dev/null 2>&1 || useradd --system --create-home --home-dir /home/wprust --shell /usr/sbin/nologin wprust
if [ ! -x /home/wprust/.cargo/bin/cargo ]; then
  TOOLCHAIN=$(sed -n 's/^channel *= *"\(.*\)"/\1/p' "$SRC/rust-toolchain.toml")
  su -s /bin/sh wprust -c "curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain $TOOLCHAIN -c clippy >/dev/null"
  su -s /bin/sh wprust -c ". /home/wprust/.cargo/env && cargo install --locked cargo-deny >/dev/null"
fi

# Sources (the site's own state — system.json, .env, uploads, logs, snapshots — is never overwritten).
mkdir -p "$DST"
if [ "$SRC" != "$DST" ]; then
  rsync -a --delete --exclude target --exclude .git --exclude .env --exclude system.json --exclude uploads --exclude logs \
    --exclude snapshots --exclude build --exclude quarantine --exclude data "$SRC/" "$DST/"
  [ -f "$DST/system.json" ] || cp "$SRC/system.json" "$DST/system.json"
fi
mkdir -p "$DST/uploads" "$DST/logs" "$DST/build" "$DST/snapshots" "$DST/data" "$DST/knowledge"

# Database and secrets.
if [ ! -f "$DST/.env" ]; then
  PASS=$(head -c 32 /dev/urandom | base64 | tr -dc 'A-Za-z0-9' | head -c 24)
  mariadb -e "CREATE DATABASE IF NOT EXISTS wprust CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci;
    CREATE USER IF NOT EXISTS 'wprust'@'localhost' IDENTIFIED BY '$PASS'; ALTER USER 'wprust'@'localhost' IDENTIFIED BY '$PASS';
    GRANT ALL ON wprust.* TO 'wprust'@'localhost'; FLUSH PRIVILEGES;"
  printf 'DB_DSN=mysql://wprust:%s@127.0.0.1:3306/wprust\n' "$PASS" > "$DST/.env"
fi
chmod 600 "$DST/.env"

# Site address and a private listen address (only nginx talks to the app).
SCHEME=http; { [ -n "$TLS" ] || [ -d "/etc/letsencrypt/live/$DOMAIN" ]; } && SCHEME=https
sed -i "s#\"url\": \"http[s]*://[^\"]*\"#\"url\": \"$SCHEME://$DOMAIN\"#; s#\"listen\": \"[^\"]*\"#\"listen\": \"127.0.0.1:8260\"#" "$DST/system.json"
chown -R wprust:wprust "$DST"

# Build as the site user.
B="cd $DST && . /home/wprust/.cargo/env"
su -s /bin/sh wprust -c "$B && cargo build -q --release -p wprust && install -m 755 target/release/wprust ./wprust.new && mv -f ./wprust.new ./wprust"
if [ ! -f "$DST/logs/install.done" ]; then
  su -s /bin/sh wprust -c "$B && ./wprust install --admin-email '$EMAIL' --title 'WP Rust' > logs/install.txt 2>&1 && touch logs/install.done"
  echo "Credentials printed once by the installer are in $DST/logs/install.txt (mode 600): move them to a password manager and delete the file."
  chmod 600 "$DST/logs/install.txt"
fi
su -s /bin/sh wprust -c "$B && ./wprust build"

# Service and web server.
install -m 644 "$DST/deploy/wprust.service" /etc/systemd/system/wprust.service
# An existing site config is kept: certbot adds its TLS lines to it.
[ -f /etc/nginx/sites-available/wprust ] || sed "s/example.com/$DOMAIN/g" "$DST/deploy/nginx-wprust.conf" > /etc/nginx/sites-available/wprust
ln -sf /etc/nginx/sites-available/wprust /etc/nginx/sites-enabled/wprust
rm -f /etc/nginx/sites-enabled/default
nginx -t
systemctl daemon-reload
systemctl enable --now wprust
systemctl reload nginx
if [ -n "$TLS" ] && [ ! -d "/etc/letsencrypt/live/$DOMAIN" ]; then
  certbot --nginx -n --agree-tos -m "$EMAIL" -d "$DOMAIN" --redirect
  sed -i 's#"hsts": false#"hsts": true#' "$DST/system.json"
  systemctl restart wprust
fi
if [ "$SCHEME" = https ]; then
  sed -i "s#\"hsts\": false#\"hsts\": true#" "$DST/system.json"
  systemctl restart wprust
fi
echo "WP Rust is running: $SCHEME://$DOMAIN/"
