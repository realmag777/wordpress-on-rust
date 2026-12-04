#!/bin/sh
# Security test (CONSTITUTION 18, item 13): every plugin in tests/bad-plugins must be
# refused by the build-time checks with the reason written in its EXPECT file.
# Run inside the build container from the site root:  sh tools/test-bad-plugins.sh
set -u
ROOT=$(pwd)
BIN=${WPRUST_BIN:-wprust}
pass=0
fail=0
cp Cargo.toml build/Cargo.toml.bad-backup
cp Cargo.lock build/Cargo.lock.bad-backup
for d in tests/bad-plugins/*/; do
  id=$(basename "$d")
  expect=$(cat "$d/EXPECT")
  rm -rf "plugins/$id"
  cp -r "$d" "plugins/$id"
  sed -i "s#members = \[#members = [\n  \"plugins/$id\",#" Cargo.toml
  out=$($BIN plugin check "$id" 2>&1)
  code=$?
  if [ $code -ne 0 ] && printf '%s' "$out" | grep -qF "$expect"; then
    echo "PASS $id: refused ($expect)"
    pass=$((pass + 1))
  else
    echo "FAIL $id: exit $code, expected refusal with '$expect'"
    printf '%s\n' "$out" | tail -5
    fail=$((fail + 1))
  fi
  # The fixture copy is removed; the original stays in tests/bad-plugins.
  rm -rf "plugins/$id"
  cp build/Cargo.toml.bad-backup Cargo.toml
  cp build/Cargo.lock.bad-backup Cargo.lock
done
echo "bad plugins: $pass refused as expected, $fail not"
[ $fail -eq 0 ]
