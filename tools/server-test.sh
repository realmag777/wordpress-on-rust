#!/bin/sh
# Full test run on a clean Linux server (run as root from the site root, e.g. /srv/wprust).
# Creates the MariaDB database and .env if missing, installs, builds, runs every test suite.
# Output: logs/server-test.log
set -u
cd "$(dirname "$0")/.."
. "$HOME/.cargo/env"
mkdir -p logs
LOG=logs/server-test.log
: > "$LOG"
step() { echo "== $1" | tee -a "$LOG"; }
ok=0; bad=0
run() { name=$1; shift; step "$name"; if "$@" >> "$LOG" 2>&1; then echo "   PASS" | tee -a "$LOG"; ok=$((ok+1)); else echo "   FAIL (see $LOG)" | tee -a "$LOG"; bad=$((bad+1)); fi; }

if [ ! -f .env ]; then
  pass=$(head -c 24 /dev/urandom | base64 | tr -dc 'A-Za-z0-9' | head -c 24)
  mariadb -e "CREATE DATABASE IF NOT EXISTS wprust CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci; CREATE USER IF NOT EXISTS 'wprust'@'localhost' IDENTIFIED BY '$pass'; ALTER USER 'wprust'@'localhost' IDENTIFIED BY '$pass'; GRANT ALL ON wprust.* TO 'wprust'@'localhost'; FLUSH PRIVILEGES;"
  printf 'DB_DSN=mysql://wprust:%s@127.0.0.1:3306/wprust\n' "$pass" > .env
  chmod 600 .env
fi

run "compile core (release)" cargo build -q --release -p wprust
install -m 755 target/release/wprust /usr/local/bin/wprust
if ! grep -q '"installed"' logs/install.json 2>/dev/null; then
  run "install" sh -c 'wprust install --admin-user admin --admin-email admin@bs.pluginus.net --title "WP Rust test" > logs/install.txt 2>&1 && echo "{\"installed\": true}" > logs/install.json'
fi
run "wprust build (release, all checks + tests)" wprust build
run "workspace unit and integration tests" cargo test -q --workspace --exclude wprust-plugin-my-orders
run "bad plugins are refused" sh tools/test-bad-plugins.sh
run "verify --load" wprust verify --load
step "summary: $ok passed, $bad failed"
[ "$bad" -eq 0 ]
