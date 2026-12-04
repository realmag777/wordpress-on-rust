---
name: wprust-rest
description: Make a REST endpoint for a concrete task in WP Rust (constitution 23) — no default routes, declared path, capability, input/output schemas, rate limit, CSRF, owner filtering, error codes, tests.
---

# REST endpoints

WP Rust has **no** default REST API (unlike `/wp-json/wp/v2/*`). Every endpoint is made for a task,
lives in a plugin with role `rest_endpoint`, and is declared in `plugin.json`:

```json
{"id": "get", "method": "GET", "path": "/api/my-orders/{id}", "capability": "read", "rate_limit": 60,
 "description": "One order of the current customer.",
 "input": {"type": "object", "properties": {}},
 "output": {"type": "object", "additionalProperties": false, "properties": {
   "id": {"type": "integer"}, "total": {"type": "string"}, "currency": {"type": "string"}}}}
```

Rules:
- path under `/api/`, placeholders `{name}` → `req.params`;
- `capability`: a capability from `roles.json` or `"public"`; public endpoints with personal data or
  lists without `maxItems` fail the build unless the owner approves in `security.approved_exposures`;
- input: query string for GET, JSON or form body otherwise; undeclared fields are cut; output is
  validated and cut to the schema (a mismatch answers 500 and is logged);
- write requests with a session cookie need the nonce header `X-BS-Nonce` (admin pages expose
  `wpApiSettings.nonce`); token clients (MCP keys) are not cookie-based;
- errors: `Err("404: order not found")` (400/403/404/409/422) → that status; other errors → 500.

Handler:
```rust
r.rest("get", |host, req| {
    let id: i64 = req.params.get("id").and_then(|v| v.parse().ok()).ok_or("400: bad id")?;
    // load, then check owner: req.user_id
    Ok(json!({...}))
});
```

Checklist before shipping: owner filter on every object read (foreign = 404 like missing), no client
prices/ids trusted, limits on lists and on creation, closed output schema, test with two users and
anonymous (expect 401), test CSRF (POST without nonce → 403). Example: `plugins/my-orders`.
