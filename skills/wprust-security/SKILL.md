---
name: wprust-security
description: The WP Rust security laws (constitution 18) for anyone writing plugins or themes — what the build refuses, what the core enforces at runtime, and how to write code that passes. Read before writing any plugin, theme Rust part, route, REST endpoint or MCP tool.
---

# Security laws in practice

The core is the only gateway: a plugin cannot reach files, network, processes, environment or SQL
except through the Host API, and every input and output passes a declared schema.

## Refused at build (`wprust build` / `wprust plugin check <id>`)

| Rule | How it is checked | Test fixture |
|---|---|---|
| `#![forbid(unsafe_code)]` at the crate root | real attribute line (comments do not count) + compiler | `tests/bad-plugins/bad-no-forbid`, `bad-unsafe` |
| no `std::fs`, `std::net`, `std::process`, `std::env` | clippy `disallowed_*` (`plugins/clippy.toml`) | `bad-fs`, `bad-net`, `bad-process`, `bad-env` |
| only allowlisted crates, licenses, no RustSec advisories | cargo-deny (`plugins/deny.toml`) | `bad-sql` (sqlx) |
| every route/REST/MCP tool has a capability | plugin.json schema | `bad-no-capability` |
| registrations == plugin.json | load check (law 4) | auto-checks in `plugin install` |
| public outputs: closed schemas, `maxItems`, no personal fields, no `$ref`/combinators/open objects | `order::check_exposure` | unit tests `legal_hole_is_rejected`, `hidden_output_shapes_are_rejected` |

Run all fixtures: `sh tools/test-bad-plugins.sh` (inside the build container or on the server).

## Enforced at runtime

- Input: JSON schema validation; undeclared fields are cut; strings bounded; numbers coerced.
- Output: routes/REST/MCP outputs validated and cut to the declared shape; non-JSON route bodies ≤ 64 KB.
- CSRF: mutating requests with a session cookie need a nonce (`X-BS-Nonce` / `_wpnonce`, `wpApiSettings.nonce` in admin pages).
- Capabilities from `roles.json`; rate limits per route; login throttling; session rotation.
- HTTP: host must be in the plugin's `permissions.http` and `security.http_allowlist`; internal addresses refused (SSRF); no redirects.
- Mail only with `permissions.mail`. Violations → `permission_violation` event, `on_violation: "disable"` → safe mode.
- HTML: content sanitized on output too (ammonia); templates autoescape; `safe` filter = sanitize.
- Headers: CSP for admin, X-Frame-Options, nosniff, Referrer-Policy, HSTS when enabled; admin is `noindex`.
- Secrets: only in env or secret settings (unreadable by other plugins, never echoed by MCP, never journaled).
- Sources: `build.lock` tree hashes — changed code is not loaded.

## Writing code that passes

- Read only declared input fields; validate ids (type, status, owner) before using them.
- Filter by the data owner on every read of personal or order data; answer "not yours" like "missing" (404).
- Never trust prices, totals, discounts, roles or ids from the client — load them from the site.
- Limits: `limit` ≤ 100 in queries, `maxItems` in outputs, rate limits on creating things.
- No secrets in code, logs, error messages; errors to clients are short (`Err("404: …")`).
- Telegram/other texts: send entities, never raw HTML parse modes; escape user text (`tg::esc`).

Journal of events: Tools → Security Log in admin, MCP `security.journal`.
