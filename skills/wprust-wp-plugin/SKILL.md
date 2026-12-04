---
name: wprust-wp-plugin
description: Port a WordPress plugin (or its idea) to a WP Rust plugin (constitution 11) — starting from the wp-reverse map, mapping to plugin.json, redesigning what has no equivalent, migrating data, testing against the original.
---

# Porting a WordPress plugin

## 1. Map it (skill `wp-reverse`)

Run the analyzer on the plugin zip/folder and read the JSON map: hooks, post types, taxonomies, meta
with guessed types, options and Settings API, admin pages, metaboxes, shortcodes, widgets, blocks,
REST, AJAX (`nopriv`!), cron, transients, tables and raw SQL, assets, external hosts, WooCommerce use,
security signals. Read the code where the map is not enough. Run the original in the reference WordPress
(Docker) to see the screens and behaviour.

## 2. Decide what the plugin really is

Write `PLUGIN.md` first: task, entities, scenarios. Many WordPress plugins are 70% workarounds for
WordPress itself (caching of options, ajax plumbing, admin notices, compatibility layers) — drop them.
Check which features the WP Rust core already has (currencies and price pipeline, SEO, redirects,
sitemaps, object cache, page cache plugin, mail queue, SMTP, snapshots, scheduler, media sizes) —
use the core instead of porting.

## 3. Map to plugin.json (table in `skills/wp-reverse/SKILL.md`)

Post types → `content_types`; post meta → typed `meta_fields` (money as `money`); options → typed
`settings` + `settings_page`; menus → `admin_pages`; shortcodes → `shortcodes` with attribute schemas;
REST/AJAX → `rest`/`routes` with schemas, capabilities and limits (never public with personal data);
wp-cron → `cron`; custom tables → `tables`; `$wpdb` → table API or `host.query`; `wp_remote_*` →
`host.http` + `permissions.http`; enqueue → `assets`; WooCommerce → the shop plugin's types.

## 4. Data migration

Export from the WordPress database (post types, meta, options, terms, custom tables) to JSON; import
through MCP tools (`content.create`, `taxonomy.save`, `settings.set`) or a one-off import plugin.
Convert types on the way (prices → money with the currency, serialized PHP → json). Keep ids mapping and
old URLs for redirects.

## 5. Check against the original

Same input → same visible result (screens, shortcodes output, emails, numbers). Write tests for the
scenarios. Security review (`wprust-security-review`) — WordPress plugins often have nopriv AJAX
without nonces, missing capability checks and raw SQL; do not port the holes.

Example: `skills/wp-reverse/examples/woocommerce-currency-switcher.*` (map and migration plan).
