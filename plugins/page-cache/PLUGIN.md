# page-cache

## Task

Serve finished pages to anonymous visitors from memory instead of rendering them again.

## How it works

- Stage `request.render`: after the core rendered a page, a copy is stored in the core object
  cache under the key `page:<path>` with the tags `content` and `page-cache:pages`.
- Stage `request.route`: before rendering, a stored copy is returned as the response
  (the core marks it with `X-WPRust-Cache: hit`).
- The core flushes the tag `content` on every change of content, terms and settings, so a page
  is never older than the last edit; `ttl` limits it further (default 10 minutes, max 1 day).

Never cached: logged-in users, methods other than GET, URLs with a query string, statuses other
than 200, pages with forms that carry a nonce, pages over 512 KB, paths listed in `exclude`.

## Roles and stages

- `pipeline_stage`: `request.route`, `request.render`.
- `settings_page`: Settings → Page Cache (enabled, ttl, exclude).
- `mcp_tools`: `page_cache.flush` (admin).

## How to derive another plugin from this one

A fragment cache uses the same two calls (`cache_get` / `cache_set` with the tag `content`)
inside a template function instead of the request stages.
