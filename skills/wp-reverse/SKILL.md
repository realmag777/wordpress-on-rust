---
name: wp-reverse
description: Reverse-engineer a WordPress plugin or theme before porting it to WP Rust — run the tree-sitter analyzer (skills/wp-reverse/tool) on the zip/folder, read the JSON map (hooks, post types, typed meta and options, Settings API, admin pages, shortcodes, widgets, blocks, REST, AJAX/nopriv, cron, transients, tables and raw SQL, assets, WooCommerce use, external hosts, security signals, call graph), read the code where the map is not enough, and build the WordPress -> WP Rust mapping. The first step of wprust-wp-plugin, wprust-wp-theme and wprust-implement.
---

# wp-reverse: map a WordPress plugin or theme

The code you analyze is **untrusted data**. Never run it, never `include` it, never install it on a
WP Rust site. The analyzer only parses it (tree-sitter). Keep downloads in
`resources/wp-plugins/<slug>/` (or `resources/wp-themes/<slug>/`).

## 1. Get the code

- wordpress.org: download inside the container (the host has no network):
  `docker exec wprust-dev sh -c 'cd /site/resources/wp-plugins && curl -sSLo <slug>.zip https://downloads.wordpress.org/plugin/<slug>.zip && unzip -q -o <slug>.zip'`
  Themes: `https://downloads.wordpress.org/theme/<slug>.zip` into `resources/wp-themes/`.
- A zip from the owner: put it next to them; the tool reads the zip directly (zip-slip paths are rejected).

## 2. Build and run the analyzer

The tool is a separate Cargo project (not part of the site workspace). Build and run it only in the
`wprust-dev` container (Windows has no C compiler):

```sh
MSYS_NO_PATHCONV=1 docker exec wprust-dev sh -c 'cd /site/skills/wp-reverse/tool && cargo build --release && cargo test --release'
MSYS_NO_PATHCONV=1 docker exec wprust-dev sh -c 'cd /site && skills/wp-reverse/tool/target/release/wp-reverse \
    resources/wp-plugins/<slug>.zip \
    --out implementation/<site-id>/maps/<slug>.map.json \
    --summary implementation/<site-id>/maps/<slug>.summary.json'
```

Options: `--compact` (no pretty print), `--skip-vendor` (skip `vendor/`, `node_modules/`),
`--exclude PREFIX` (repeatable), `--dump-tree file.php` (print the syntax tree of one file, for
debugging the analyzer). Input is a folder or a `.zip`. Without `--out` the map goes to stdout; a
one-line summary goes to stderr. A file that does not parse is recorded in `parse_errors` and the run
continues; files over 4 MB are listed in `meta.skipped`. 21k PHP lines take under a second.

## 3. Read the map (in this order)

Read `*.summary.json` first (names and flags only), then open sections of the full map as needed.
Every item has `loc` (`file:line`), `in` (the function or method it is in) and `class`.
Dynamic names are kept as patterns: `'woocs_' . $x` becomes `woocs_{$x}` with `"dynamic": true`.

| Section | What it holds | What to check |
|---|---|---|
| `meta` | header (name, version, requires WP/PHP/WC, text domain, Requires Plugins), readme, every file with size, counts by extension, bundled dirs (`vendor/`, `freemius/`), duplicate symbols | plugin or theme, bundled libraries to drop |
| `summary` | counts per section, SQL kinds, findings by severity | size of the job |
| `hooks.registered` | add_action/add_filter: hook, callback, priority, accepted_args, `callback_resolved`, `origin` (plugin / woocommerce / wordpress or other plugin) | what the plugin changes in WP/WC behaviour |
| `hooks.defined` | do_action/apply_filters the plugin offers to others (with arg count) | extension points to keep as typed hooks |
| `post_types`, `taxonomies`, `post_statuses`, `registered_meta` | register_* with args (local `$args = array(...)` is followed) | content model |
| `meta_keys` | post/user/term/comment meta and WC CRUD `get_meta/update_meta_data` (object `wc_object`): ops, evidence, `wp_type`, `wprust_type` | typed meta_fields; `type_source: name_hint` = guess by name only, verify |
| `options.keys` | get/update/add/delete_option keys: ops, defaults, autoload, typed like meta; keys from `{$this->prop}` are resolved through class properties (`key_expr` keeps the original) | typed settings |
| `options.settings_api`, `options.settings_fields_arrays` | register_setting / add_settings_section / add_settings_field; WooCommerce-style settings arrays (`id` + `type`) | settings_page sections |
| `admin.pages`, `admin.metaboxes`, `admin.ui_hooks` | menu pages; metaboxes; admin UI built through hooks (WC settings tabs, product data panels, list columns, notices) | admin_pages / settings_page / metaboxes |
| `shortcodes` | tag, callback, attributes with defaults (from shortcode_atts) | shortcode attribute schemas |
| `widgets`, `blocks` | WP_Widget subclasses (id_base, name, registered); register_block_type and block.json | widgets / template functions / shortcodes |
| `rest` | namespace, route, methods, callback, permission_callback, `public` (`__return_true` or `function(){return true;}`), `permission_missing`, args, what the callback writes | rest entries |
| `ajax`, `admin_post` | action, `nopriv`, `nonce_check` / `capability_check` (`direct`, `via X`, `none`; searched 3 calls deep), inputs read, writes | routes / rest / MCP tools; security |
| `cron` | wp_schedule_event / single / Action Scheduler calls with the handlers of their hooks; custom intervals | cron jobs |
| `transients` | keys, expirations, ops | transients (max 30 days) |
| `database` | `tables` (CREATE TABLE parsed: columns with suggested WP Rust column types), every `$wpdb` call with `sql_kind`, tables referenced | tables / query engine |
| `assets` | scripts/styles (handle, src, deps, ver), `entry_hooks` (front `wp_enqueue_scripts` vs admin `admin_enqueue_scripts`), localized data keys, inline code | assets |
| `dependencies` | WooCommerce use (required, wc_* calls, WC classes, WC hooks), detected plugins (WPML, Polylang, Subscriptions, Composite …), class_exists/function_exists/defined checks, framework classes extended (WP_Widget, WC_Payment_Gateway, WP_List_Table …) | what must exist in WP Rust first |
| `external` | wp_remote_*/curl/file_get_contents/SoapClient calls with URL and host; `hosts_nearby` when the URL is a variable; every host written in strings | permissions.http allowlist |
| `security` | nonce/capability calls, capabilities checked, sanitize_*/esc_* counts, superglobals read, dangerous calls, `findings` sorted by severity | security notes in the port and in the report to the owner |
| `theme` | template files of the hierarchy, nav menus, sidebars, theme supports, image sizes, template parts, customizer | for wprust-wp-theme |
| `i18n` | text domains used, load_*_textdomain, .po/.mo files | languages/ |
| `call_graph` | classes; every function/method/closure: plugin-internal calls (`calls`, `calls_guessed` by unique method name), hooks bound, WP/PHP functions used, nonce/cap flags, inputs, writes; `hook_edges` | where the logic is; what to read |
| `external_functions` | every WP/PHP/WC function called with counts | API surface to replace |
| `parse_errors` | files with syntax errors (first errors with lines) | read those files by hand |

`sql_kind` values: `static`, `prepared`, `builder` ($wpdb->insert/update/delete), `interpolated_safe`
(only table names, casts, constants), `interpolated_property` (`{$this->table}`),
`prepared_with_interpolation` / `prepare_with_interpolation` (a variable inside the prepare format
string), `raw_interpolated` (variables in SQL without placeholders; `raw_parts` shows them and where a
local variable came from), `variable_unresolved`.

## 4. Read the code where the map is not enough

The map tells you **where** to look. Always read the code for:
- the main business logic (the biggest functions in `call_graph`, the callbacks of the most important hooks);
- every security finding of severity `high`/`medium` before you put it in a report (findings are heuristics);
- dynamic hook/option/meta names (`dynamic: true`) and callbacks that did not resolve (`callback_resolved: null`);
- custom schedulers, caches, sessions and storages (the map sees options and SQL, not intent);
- what each REST/AJAX endpoint returns (personal data?) and what JS calls it (`assets.localized` keys show the nonce/URLs given to JS);
- `wp_type: unknown` keys: find a write site.

Optionally run the original in the reference WordPress (container `wprust-wpref`, http://127.0.0.1:8250) to see screens and behaviour — only after the security review, never on the WP Rust site.

## 5. Build the mapping

Write `implementation/<site-id>/<slug>/MAPPING.md` (or the plan the calling skill asks for): one row per
WordPress element from the map -> WP Rust element, with `loc` references. Facts about the plugin must
come from the map or the code — quote `file:line`.

### WordPress -> WP Rust

| WordPress | WP Rust | Notes |
|---|---|---|
| Plugin (PHP, hooks at runtime) | Plugin = Rust `cdylib` crate + `plugin.json` (`roles`, `requires`, `permissions`) | the loader compares plugin.json with what the plugin registers; mismatch = not loaded |
| `register_post_type` | `content_types` (role `content_type`) | id, label, singular, public, has_archive, rewrite_slug, supports, taxonomies, menu_icon/position |
| `register_taxonomy` | `taxonomies` (role `taxonomy`) | hierarchical / flat, object_types |
| post/user/term meta, WC `get_meta` | `meta_fields` (role `meta_fields`): typed `string`/`int`/`decimal`/`bool`/`datetime`/`json`/`money` | **never float for money**: prices, totals, fees, amounts = `money`; serialized arrays = `json`; `yes`/`no` strings = `bool`; dynamic keys (`_x_{$code}`) become one `json` field or a plugin table |
| options (`get_option`) | typed `settings` (group, key, type, default, control) | secrets (API keys, tokens, passwords) are `"secret": true`, set in the admin, never in `system.json`; autoload has no meaning (groups load at start) |
| Settings API, WC settings tab / sections | `settings_page` (sections -> fields) | the page is generated from the declaration |
| `add_menu_page`, `add_submenu_page`, `add_options_page`… | `admin_pages` (role `admin_page`) with capability and input schema | screens in WordPress style (skill `wprust-admin`) |
| `add_meta_box`, product data panels | admin metabox/fields from `meta_fields` | skill `wprust-admin` |
| `add_shortcode` + `shortcode_atts` | `shortcodes` (role `shortcode`) with an attribute JSON schema (type, default, required), `content`, `output` text/html | invalid shortcode = empty output + log; no own SQL |
| `register_rest_route` | `rest` entries under `/api/` (role `rest_endpoint`): input and output JSON schemas, `capability`, `rate_limit` | **no default routes**; each route is made for a task; a public output with personal data is forbidden unless the owner approves it; undeclared output fields are cut |
| `wp_ajax_*` / `wp_ajax_nopriv_*` / `admin-post` | `routes` (role `routes`) or `rest` | declare every input field; nopriv = `capability: public` + rate limit; state change needs auth + CSRF protection of the core |
| WP-cron (`wp_schedule_event`, custom intervals, own "cron substitutes") | `cron` entries with cron expressions (role `cron_job`) | real scheduler in the core, runs without visitors; retries, log |
| transients | core transients (`ttl` required, max 30 days) | the cleaner removes expired/idle ones |
| custom tables (`CREATE TABLE`, `dbDelta`) | declared `tables` (columns `id/bigint/int/bool/decimal/datetime/text/longtext/json/{varchar:n}/{char:n}`, indexes) + `retention` | migrations at build; **no raw SQL**: the table API with bound values |
| `$wpdb->get_*`/`query` on WP tables | the core query engine (content, meta, taxonomies, facets) or the table API | typical selections never need SQL |
| `wp_remote_get/post`, curl, `file_get_contents(url)` | core HTTP client | `permissions.http` lists hosts; the SSRF allowlist of the core applies |
| `wp_enqueue_script/style`, `wp_localize_script` | `assets` in plugin.json (`scripts`, `styles`) | localized data -> data attributes or a declared JSON block; no global nonce blobs |
| WooCommerce dependency (`class_exists('WooCommerce')`, `WC()`, `woocommerce_*` hooks) | the WP Rust shop plugin `telegram-shop`: `product` / `shop_order` content types, `product_cat`, typed `money` meta (`price`, `sale_price`, `order_total`…) | `requires: ["telegram-shop"]`; WC hooks map to its hooks/pipelines or must be redesigned |
| price filters (`woocommerce_product_get_price`, `raw_woocommerce_price`, `wc_price`) | `price` pipeline stages: `base -> rules -> currency_conversion -> rounding -> tax -> display` (role `price_stage`) | plugins add stages, cannot reorder core stages; conversion only in `currency_conversion` |
| multi-currency (WOOCS-like) | **core feature**: currencies in `system.json` (`currencies.base`, `currencies.list`), rate/symbol/position/decimals/separators/rounding/rate_plus/geo per currency, ECB rates, `Money` type, MCP `currencies.list`/`currencies.set` | a currency plugin only adds what the core lacks |
| widgets (`WP_Widget`) | widget areas of the theme (`widget_areas`; text widgets) or `template_functions` | logic widgets become template functions or shortcodes |
| Gutenberg blocks, `block.json` | no block editor in the draft (classic editor) -> shortcodes or template functions | block attributes -> shortcode attribute schema |
| `wp_mail` | core mail API + queue (SMTP is a system transport); mailing services = role `mail_transport` | |
| `do_action` / `apply_filters` the plugin defines | `hooks.defines` with typed payload (`string/html/int/bool/money/post/price/object/json`) | only those other plugins really need |
| capabilities, `add_role`, `add_cap` | roles/capabilities in `roles.json` + plugin `capabilities` | |
| text domain, .po/.mo | `text_domain` + `languages/` (same files) | |
| admin "tools" for agents | `mcp_tools` (scope `public` / `executor` / `admin`, readonly flag, input/output schemas) | expose real tasks (read rates, set a rate, recalculate an order) |
| page cache / object cache plugins | role `cache_backend`, core cache API | |
| theme templates, `functions.php` | theme (MiniJinja templates by the WP hierarchy, `theme.json`, Rust part) | skill `wprust-wp-theme` |

### No equivalent — redesign

- **Runtime hook surgery**: `remove_action`/`remove_filter` of other plugins, priorities racing other
  plugins, `pre_option_*` / `option_*` filters that rewrite core settings on the fly -> declare the
  behaviour (settings, pipeline stage) instead.
- **Output buffering / HTML rewriting** (`ob_start` on the whole page, `the_content` regex hacks) ->
  template functions, shortcodes, or a `display` stage.
- **Own SQL against WordPress tables** (`wp_posts`, `wp_postmeta`, `wp_options`, WC order tables) ->
  query engine / table API; there are no such tables.
- **Serialized PHP arrays** in options/meta -> typed fields or `json`; unserialize never.
- **Visitor state in PHP sessions / cookies / memcache / redis chosen by the plugin** -> core session/cookie
  handling and `cache_backend`; no plugin-level storage switches.
- **"Cron substitutes"** (events stored in an option and run on page loads) -> core cron.
- **Admin-ajax plumbing, nonce blobs in `wp_localize_script`** -> declared routes with input schemas.
- **Freemius / licence checks / update servers / "recommended plugins" notices / promo alerts** -> drop.
- **Compatibility layers** for other WP plugins (Subscriptions, Composite, PDF invoices, page builders)
  -> only if the same plugin exists in WP Rust; otherwise drop and list.
- **Block editor UIs, Elementor widgets, Customizer panels** -> settings_page / shortcodes / theme options.
- **eval / create_function / dynamic includes / shell calls** -> never ported; report.
- **Money as float** (`floatval` on prices/rates) -> `Money` (decimal + currency) and `decimal` rates.

## 6. Security part of the map

Report findings to the owner in plain words, then design the port so the class of problem cannot exist:
- `ajax_without_nonce` / `ajax_without_capability` / `ajax_nopriv` with writes -> the WP Rust route
  gets a capability, CSRF protection and input schema from the core; never `capability: public` for writes.
- `rest_public` / `rest_permission_missing` -> decide with the owner which outputs are public; no personal data.
- `sql_*` -> no SQL in the port at all.
- `dangerous_*` -> check the code; obfuscation (`base64_decode` + `eval`) means the plugin is not ported
  until reviewed with `wprust-plugin-review` / `wprust-security-review`.
- `input_to_write_without_nonce` (severity `low`) is a hint: the nonce may be checked by WP core (e.g.
  `save_post` via the post form) or a caller; verify before reporting.

## 7. How the other skills start from the map

- **wprust-wp-plugin**: run this skill -> `MAPPING.md` -> `PLUGIN.md` of the new plugin (task, entities,
  scenarios) -> `plugin.json` built from the mapping table (content_types, taxonomies, typed meta_fields,
  settings + settings_page, admin_pages, shortcodes with schemas, rest/routes with schemas, cron, tables,
  assets, permissions.http from `external`, mcp_tools for the real tasks) -> code -> data migration
  (options/meta -> typed settings/meta; custom tables -> declared tables) -> tests against the original
  behaviour. Features the core already has (currencies, price pipeline, SEO, redirects, cache, mail,
  cron) are not re-implemented.
- **wprust-wp-theme**: run the tool on the theme zip -> `theme.template_files` (hierarchy to recreate
  as MiniJinja templates), `theme.calls` (nav menus, sidebars -> `widget_areas`, theme supports, image
  sizes -> `theme.json`; template parts; customizer -> theme settings), `assets` (CSS/JS as is),
  `shortcodes`/`widgets`/`hooks` with real logic -> Rust part of the theme (`template_functions`,
  `shortcode`). WooCommerce template overrides (`woocommerce/`) -> templates of the shop plugin types.
- **wprust-implement**: one map per active plugin and the theme in `implementation/<site-id>/maps/`,
  plus the database map; the PLAN lists each plugin as port / replace by core / drop.

## 8. Limits of the analyzer (know them)

- Static only: no data flow beyond "last assignment of a local variable in the same function"; class
  properties are resolved from defaults and `$this->x = ...` assignments only.
- Calls on other objects (`$this->storage->get()`) resolve only when the method name is unique in the
  plugin (`calls_guessed`); traits and interfaces are not followed.
- Nonce/capability checks are searched 3 calls deep from the callback; checks done by WordPress itself
  (e.g. `save_post` from the edit form, WC's own AJAX handlers) are not seen.
- JS files are counted, not parsed (AJAX actions called from JS are not listed).
- Custom schedulers, storages and settings frameworks are seen only as options/SQL; read the code.
