---
name: wprust-plugin
description: Create a WP Rust plugin — skeleton, plugin.json, roles, stages, Host API, tests, order, permissions, connecting it with a build. Use for any new plugin or a change of one.
---

# Writing a plugin

## 1. Skeleton

```
wprust plugin new <id>        # plugins/<id>/{Cargo.toml, plugin.json, PLUGIN.md, src/lib.rs, tests/plugin.rs}
```

`src/lib.rs` must start with `#![forbid(unsafe_code)]` (checked as real code, not text). Implement
`wprust_sdk::Plugin::register` and end with `wprust_sdk::export_plugin!(Plugin);`.

## 2. Declare first, then code (law 4)

Everything you register must be in `plugin.json` (schema `schemas/plugin.schema.json`), and nothing more:

| You call | Declare in plugin.json | Role |
|---|---|---|
| `r.action/filter` | `hooks.actions/filters` | `hooks` |
| `r.stage(p, s)` / `r.price_stage` | `stages` | `pipeline_stage` / `price_stage` |
| `r.route(id, method, path)` | `routes` (capability, input, headers, rate_limit, output) | `routes` |
| `r.rest(id)` | `rest` (path under `/api/`, capability, input, output, rate_limit) | `rest_endpoint` |
| `r.mcp_tool(name)` | `mcp_tools` (scope admin/executor/public, capability, readonly, input, output) | `mcp_tools` |
| `r.cron(id)` | `cron` (cron expression, seconds allowed) | `cron_job` |
| `r.shortcode(name)` | `shortcodes` (attributes schema, output text/html) | `shortcode` |
| `r.admin_page(...)` | `admin_pages` (input schema) | `admin_page` |
| `r.template_fn(name)` | `template_functions` | `template_functions` |
| content | `content_types`, `taxonomies`, `meta_fields` (typed) | `content_type`, `taxonomy`, `meta_fields` |
| options | `settings` (+ `settings_page` with fields `group.key`; `secret: true` for keys) | `settings_page` |
| own data | `tables` (columns, primary_key, indexes) + `retention` | `tables` |
| outside world | `permissions`: `http` hosts, `data` kinds, `mail` | — |

Input schemas: undeclared input fields are CUT before your handler sees them — declare every field
you read. Output schemas: closed objects (`"type": "object"`, `additionalProperties: false`), lists with
`maxItems`, no `$ref`/`anyOf`; public outputs must not carry personal data (names like email, phone,
address, customer, order, total, token… are flagged) unless the owner approves in `security.approved_exposures`.

## 3. Host API (the only way out)

`host.query(spec)`, `post_get/post_save`, `meta_get/meta_set`, `call("terms.list"|"terms.set", …)`,
`setting/setting_set` (own settings only; other plugins' secrets are unreadable), `transient_*`
(≤ 30 days), `cache_get/cache_set/cache_flush` (≤ 1 day, tags `content` or `<id>:…`), `table_select/
insert/update/delete` (declared tables, bound values, no SQL), `http(method, url, headers, body)`
(host in `permissions.http` AND `security.http_allowlist`, no redirects, SSRF-checked), `mail` (needs
`permissions.mail`), `media_upload`, `price`, `t` (translations), `do_action/apply_filters`, `site()`.
Crossing permissions at runtime = `permission_violation` event (and safe mode if `on_violation: disable`).

REST handlers return `Err("404: not found")` (also 400/403/409/422) for client errors; other errors answer 500.
Answer "not yours" exactly like "missing" (no existence oracle).

## 4. Money, time, state

Money: `Money::parse(amount, "EUR")`, `checked_add`, `times(qty)`, `checked_cmp`; meta JSON is
`{"amount": "19.90", "currency": "EUR"}`. Never use floats. Durable per-user state → a declared table
with `updated_at` + `retention`; temporary → transients.

## 5. Tests

`tests/plugin.rs` with `build_runtime(Plugin, Host::mock(|method, payload| …))`; mock the host calls you
use, enforce core limits in the mock (e.g. transient TTL ≤ 30 days). Dispatch `route`, `rest`, `mcp`,
`stage`, `cron`, `filter` exactly as the core does. Test the whole user scenario, not only helpers.

## 6. Connect

Add `{ "id", "source": {"type": "local"}, "version", "enabled": true, "order": N }` to `system.json`
plugins (or install third-party code with `wprust plugin install`, see `wprust-plugin-review`),
then `wprust build`. Fix every error the build prints; check `wprust order`. Write `PLUGIN.md`:
task, entities, scenarios, roles/stages, what is not done, how to derive another plugin.

Example to read: `plugins/telegram-shop` (content types, money, tables, webhook route, cron,
public MCP tools, admin page, tests with a full buyer flow) and `plugins/page-cache` (stages, cache).
