#!/bin/sh
# Full pipeline for plugin/theme/Cargo/core changes: stop every server process, compile and install the
# core binary, `wprust build --debug`,
# start the server again and wait for it. Prints the build tail and any errors.
# usage: sh tools/rebuild.sh   (core-only changes: tools/dev-restart.sh is faster)
export MSYS_NO_PATHCONV=1
docker exec wprust-dev pkill -f "wprust serve" || true
sleep 2
docker exec wprust-dev sh -c 'cd /site && nice -n 10 cargo build -p wprust 2>&1 | grep -E "^(error|warning)" -A14 | head -60; cp target/debug/wprust /usr/local/bin/wprust.new && mv /usr/local/bin/wprust.new /usr/local/bin/wprust && nice -n 10 wprust build --debug > logs/build.log 2>&1; echo BUILD_EXIT=$?; tail -4 logs/build.log; grep -aE "^(error|warning)|error\[|FAILED|panicked" -A8 logs/build.log | head -50'
docker exec -d wprust-dev sh -c 'cd /site && wprust serve --dev > logs/serve.log 2>&1'
for i in $(seq 1 60); do
  if curl -s -o /dev/null -w '%{http_code}' http://127.0.0.1:8260/ | grep -q 200; then echo "server up"; exit 0; fi
  sleep 2
done
echo "server did not answer" >&2; exit 1
