#!/bin/sh
# Calls one MCP tool on the test server (https://bs.pluginus.net) with SERVER_MCP_ADMIN_KEY from
# .dev-credentials; run inside wprust-dev (the host has no route to external hosts).
# usage: docker exec wprust-dev sh /site/tools/server-mcp.sh content.find '{"type":"page"}'
KEY=$(grep '^SERVER_MCP_ADMIN_KEY=' /site/.dev-credentials | cut -d= -f2-)
URL=${SERVER_URL:-https://bs.pluginus.net}
NAME=$1
ARGS=${2:-{\}}
printf '{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"%s","arguments":%s}}' "$NAME" "$ARGS" |
  curl -s -H "authorization: Bearer $KEY" -H 'content-type: application/json' --data-binary @- "$URL/mcp"
echo
