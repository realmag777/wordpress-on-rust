#!/bin/sh
# Dev loop for core changes: compile core in wprust-dev, install the binary, restart every
# server process (supervisor and workers), wait until the site answers.
# usage: sh tools/dev-restart.sh   (plugins/themes/Cargo.toml changes need `wprust build` instead)
set -e
export MSYS_NO_PATHCONV=1
docker exec wprust-dev sh -c 'cd /site && nice -n 10 cargo build -p wprust 2>&1 | grep -E "^(error|warning)" -A14 | head -60' 
docker exec wprust-dev pkill -f "wprust serve" || true
sleep 2
docker exec wprust-dev sh -c 'cp /site/target/debug/wprust /usr/local/bin/wprust.new && mv /usr/local/bin/wprust.new /usr/local/bin/wprust'
docker exec -d wprust-dev sh -c 'cd /site && wprust serve --dev > logs/serve.log 2>&1'
for i in $(seq 1 60); do
  if curl -s -o /dev/null -w '%{http_code}' http://127.0.0.1:8260/ | grep -q 200; then echo "server up"; exit 0; fi
  sleep 2
done
echo "server did not answer" >&2; exit 1
