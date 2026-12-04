---
name: wprust-shortcode
description: Create a WP Rust shortcode from the owner's description (constitution 8.6) — WordPress syntax, attribute schema, text or HTML output, plugin role or theme module, tests, MCP/CLI listing.
---

# Shortcodes

Syntax as in WordPress: `[name attr="value"]`, `[name]content[/name]`; `[[name]]` prints literally.
Rendered in post content, widget text and via `{{ shortcode("[...]") }}` / `| do_shortcode` in templates.

## Where to put it

- Theme-specific presentation → theme Rust part (`theme.json` → `rust.shortcodes`, module `src/shortcodes.rs`).
- Reusable feature → plugin with role `shortcode` (`plugin.json` → `shortcodes`).

## Declaration

```json
{"name": "latest_posts", "description": "Latest posts of a type",
 "attributes": {"type": "object", "additionalProperties": false, "properties": {
   "type": {"type": "string", "default": "post", "pattern": "^[a-z_]+$"},
   "count": {"type": "integer", "minimum": 1, "maximum": 20, "default": 5}}},
 "content": false, "output": "html"}
```

Attributes are validated and coerced by the core before your function runs; invalid → the shortcode
prints nothing and a log line. `output: "text"` is escaped, `"html"` is sanitized — never build markup
from unescaped user data anyway.

## Code

```rust
r.shortcode("latest_posts", |host, attrs, _content, ctx| {
    let count = attrs["count"].as_u64().unwrap_or(5);
    // query, then build HTML with escaped values
    Ok(html)
});
```
`ctx` = `{post_id, user_id, lang}`. Use `host.query` with a limit; cache with `host.cache_set(key, v, ttl, &["content"])`.

## Check

Unit test with `Host::mock`; `wprust shortcodes` (CLI) or MCP `shortcodes.list` shows it; put it in a
post and look at the page. Example: `themes/news-basic/src/shortcodes.rs`.
