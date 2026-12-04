---
name: wprust-instances
description: Deployment shapes of WP Rust (constitution 25) — instance roles front/admin/api/mcp, the hidden admin path, the management API on localhost, a home instance managing a server over an SSH tunnel, headless and API-only setups.
---

# Instance roles

`instance.roles` in system.json chooses what this instance serves: `front` (site pages, sitemaps,
robots), `admin` (wp-admin style admin at `/<admin_path>/`), `api` (declared REST), `mcp` (MCP endpoint).
The admin path is generated at install (`admin_path`, e.g. `/orbita-b700`); `/admin`, `/wp-admin`,
`/login` answer 404 on purpose.

## Shapes

| Shape | Server roles | Home roles |
|---|---|---|
| Everything on one server | front, admin, api, mcp | — |
| Public front, management at home | front, api (+ management API) | admin, mcp with `remote` |
| API only (headless, a separate front or app) | api, mcp | — |
| Local system without a front (bots, back office) | admin, mcp | — |

## Management API

`management.bind` (default `127.0.0.1:9100`) — the admin tool set over JSON-RPC at `/manage`, key from
`wprust management-key` (only management keys work there; admin keys get 401). It never listens on a
public interface. A home instance reaches it through an SSH tunnel:

```
ssh -N -L 19100:127.0.0.1:9100 wprust@server
```
and in the home system.json: `"remote": {"name": "Shop", "url": "http://127.0.0.1:19100", "key_env": "REMOTE_MANAGEMENT_KEY"}`
(the core appends `/manage`; the key is read from the env variable).
Admin → Remote site shows the status and lets the owner edit content of the server; MCP `remote.status`
/ `remote.call` let an agent at home act on the server.

## Checks

`system.status` lists roles; from outside, only the public roles answer; `curl` to the management port
from another host must fail. Keys live in env variables, never in system.json.
