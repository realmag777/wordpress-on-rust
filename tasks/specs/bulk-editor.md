# Spec: `bulk-editor` — a simplified BEAR for WP Rust

Status: draft for the owner to trim. Source: BEAR – WooCommerce Bulk Editor 2.2.6
(`resources/owner-plugins/woo-bulk-editor`, read only, never executed). Analyzer: `wp-reverse --skip-vendor`
(summary: 103 PHP files / 41 365 lines without `freemius/`; 73 AJAX actions, 0 `nopriv`; 3 REST routes, all MCP;
2 own tables). Live reference: the local copy of demo.products-filter.com (`:8270`, BEAR free build, read with GET only).
File references are relative to the BEAR folder unless they start with `core/`, `crates/`, `skills/` or `schemas/`.

**Assumptions** (shared with the `currency-switcher` and `product-filter` specs)
- A separate WooCommerce-like `shop` plugin will exist. It registers content types `product` (public) and
  `product_variation` (not public, `parent_id` = product), taxonomies `product_cat` (hierarchical), `product_tag`
  and attribute taxonomies `pa_<slug>`, and typed product meta: `price`, `sale_price` (money), `sku` (string,
  indexed), `manage_stock` (bool), `stock` (int, indexed), `stock_status` (string `instock|outofstock|onbackorder`,
  indexed), `weight`/`length`/`width`/`height` (decimal), `featured` (bool), `sale_from`/`sale_to` (datetime).
- Today only `plugins/telegram-shop` exists: `product` + `shop_order`, meta `price`, `sale_price`, `sku`,
  `manage_stock`, `stock`, taxonomy `product_cat` (`plugins/telegram-shop/plugin.json`). It is enough to build and
  test stages 1–4 of this plugin before the shop plugin is ready.
- Design decision: the editor is **generic**. Columns come from the registry (core fields + declared typed meta +
  taxonomies of the edited type), so it edits any content type with typed meta (products first, but also posts,
  cars, events). Product-specific behaviour (variations, "sale price below regular price") is a small preset that is
  active when `product`/`product_variation` exist. `requires: ["shop"]` follows the shared convention; the
  dependency is only for that preset and can be dropped later.

---

## 1. What BEAR does today

### 1.1 Shape

- One admin screen *Products → BEAR Bulk Editor*, slug `woobe`, capability `manage_woocommerce`
  (`index.php:257`). Tabs on the demo: Products, Bulk Edit, Filters, Export, Meta, History, Settings, Info.
- Everything runs through 73 admin AJAX actions (`index.php:344-364` for the grid, plus one class per `ext/*`),
  checked by `WOOBE_HELPER::check_ajax_access` (nonce + capability). The grid is DataTables (`assets/js/data-tables.js`).
- Settings live in options `woobe_options_*` with a "plugin memory storage" switch (`data/settings.php:145`).
- The MCP server (`ext/mcp`, 2.x) is a REST route `POST|GET …/mcp` (`ext/mcp/bootstrap.php:644`) plus public
  token routes for export downloads and uploads (`ext/mcp/bootstrap.php:667`).

### 1.2 Feature inventory

| # | Feature | Where | Notes |
|---|---|---|---|
| F1 | Product grid with ~50 built-in columns, show/hide, order | `data/fields.php` (field defs: `field_type` prop 31, field 10, taxonomy 2, meta/gallery/upsells/…; `edit_view` textinput 20, select 9, switcher 6, calendar 3, popupeditor 3 …), `classes/models/settings.php` | per-field `allow_product_types` / `prohibit_product_types` (e.g. prices only for simple/external/variation, `data/fields.php:213-238`) |
| F2 | Inline cell edit, row redraw | `index.php:784` (`woobe_update_page_field`), `:346` | popups for content, gallery, downloads, upsells, cross-sells, grouped (`index.php:348-352`) |
| F3 | "Binded editing": one cell value copied to all checked rows | `assets/js/woobe.js` | the same as a bulk "set" on the checked rows |
| F4 | Bulk edit of checked rows or of the whole filter result | `ext/bulk/bulk.php:365-700` | chunks of `number_posts_processed` (10–100, `data/settings.php:73`) |
| F5 | Text operations: set, append, prepend, replace (case sensitive or not) | `ext/bulk/bulk.php:740-765` | macros `{TITLE} {ID} {SKU} {PARENT_TITLE}` (`classes/models/products.php:1355-1370`), case macros `{DO_STRING_UP|DOWN|TITLE|UP_FIRST}` (`products.php:1475`), SKU auto-increment `PREFIX-10300+5` (`bulk.php:711-735`) |
| F6 | Number operations: set, ±value, ±percent; sale price = regular −value/−%; regular = sale +value/+% | `ext/bulk/bulk.php:800-845` | plus "formula with another meta field" (`:849-870`) and "random from–to" (`:872-905`); all on `floatval` |
| F7 | Sale price guard: a sale ≥ regular is not written, ≤ 0 removes the sale | `ext/bulk/bulk.php:910-925` | the MCP preview repeats it (`ext/mcp/mcp.php:2743`) |
| F8 | Taxonomies and attributes: replace, append, remove terms | `ext/bulk/bulk.php:599-647` | MCP adds ancestor categories automatically (`ext/mcp/mcp.php:1802`) |
| F9 | Variations: edit the variations of selected variable products | `ext/bulk/bulk.php:396-410` (`is_variations_solo`) | grid can show variations under parents (`woobe_show_variations_mode`) |
| F10 | Variation advanced operations: generate combinations, default combination, delete, ordering, swap, attach attribute, visibility | `ext/bulkoperations/bulkoperations.php:84, 153, 309, 378, 507, 577, 683, 787` | not covered by history (History tab text on the demo) |
| F11 | Filters: text with like/exact/not/begin/end/empty, number from–to, selects (type, status, stock status, featured, downloadable, sold individually, backorders, author, catalog visibility, thumbnail empty, tax class), dates, taxonomies with OR/AND/NOT IN | `ext/filters/filters.php`, `ext/filters/views/panel.php` | quick search by title/SKU/ID with the same behaviors (`ext/filters/filters.php:1562-1575`) |
| F12 | Saved filter profiles, column profiles | `ext/fprofiles/`, `classes/models/profiles.php:165-195` | per user, optionally synced (`sync_profiles`, `data/settings.php:115`) |
| F13 | Custom meta columns: add any meta key, choose edit view (textinput/textarea/checkbox/array/calendar/gallery) and type (string/number) | `ext/meta/meta.php:61-185` | free build: 2 keys (demo Meta tab) |
| F14 | History of every write, revert one cell or a whole bulk operation | `ext/history/history.php:116` (`woobe_history`: field_key, product_id, prev_val, mod_date, bulk_key, user_id, via_mcp), `:145` (`woobe_history_bulk`: bulk_key, state, started, finished, products_count, set_of_keys, user_id, via_mcp), `:614` write, `:804` revert, `:1398` chunked bulk revert | author filter (person / AI agent); free build keeps the last 2 operations per author (`:406-475`); deletes and F10 are not in history |
| F15 | Export CSV (WooCommerce-importer compatible), XML, Excel; attribute-combination filter; delimiter | `ext/export/export.php:97, 144, 199` | files in a plugin folder, deleted after 8 h (`:1040-1060`); "Import from CSV" is only a link to the WooCommerce importer (`ext/export/views/panel.php:79-86`) |
| F16 | Create, duplicate, delete (trash) products; create/rename/delete terms | `index.php:354-360` | |
| F17 | Role limits: columns visible to shop managers; vendor roles see only their own products | `data/fields.php` (`shop_manager_visibility`), `ext/vendor_area/vendor_area.php:26-45` | |
| F18 | Price calculator popup, help tab, alerts | `ext/calculator/`, `ext/info/`, `classes/alert.php` | UI helpers |
| F19 | MCP server for AI agents: 19 core tools + 49 in packs + 12 "cases" | `ext/mcp/mcp.php:1044-1340`, `ext/mcp/tools/*.php`, `ext/mcp/cases/*.php` | see 4.9 |

### 1.3 The MCP idea worth copying (`ext/mcp/mcp.php:21-31`)

1. A write never takes a filter, only a `selection_id`: `woobe_find_products` runs the filter once and **freezes the
   ids** (TTL 24 h, max 200 000 ids, `mcp.php:50-60`, `:2534`). A broken filter cannot silently widen into the
   whole catalogue; products created later are not in the selection (`:2552`).
2. `woobe_apply_bulk` requires `confirm_count` equal to the selection size (`:2774`), and the answer flags
   `whole_catalogue` so the agent must say it to the user.
3. `woobe_preview_bulk` is a dry run with three numbers — selection_count, affected_count, writable_count — and
   names what is skipped and why (empty price + percentage, sale ≥ regular, variable parent without price,
   `:2743`, `:2830-2849`).
4. Apply and rollback run in time-boxed chunks (`CHUNK = 25`, `TIME_BUDGET = 20` s, `:59-60`): the agent repeats
   the call while `finished` is false.
5. Every agent write lands in the same history as a manual one (`via_mcp = 1`) and is revertible
   (`woobe_rollback_bulk`, `:1302`).
6. Tool descriptions are long, plain-language instructions (operator semantics, pitfalls) — that is what makes
   agents use the tools correctly.

Core tools (`mcp.php:1044-1340`): `woobe_capabilities`, `woobe_run`, `woobe_connect`, `woobe_disconnect`,
`woobe_cases`, `woobe_case`, `woobe_describe_shop`, `woobe_list_fields`, `woobe_list_terms`, `woobe_find_products`,
`woobe_get_products`, `woobe_preview_bulk`, `woobe_apply_bulk`, `woobe_update_product`, `woobe_list_history`,
`woobe_rollback_bulk`, `woobe_get_memory`, `woobe_set_memory`. Packs: attributes (4), coupons (5), create (2),
delete/trash/restore (4), export_csv (1), generator (2, dev shops), maintenance (2, WC status tools), media (7),
orders (9 incl. create/refund), payments (1), refunds (1), stock velocity + margin (2), taxonomy (4), variations (4).
The same names are visible as the live `woobe_*` connector in this session (not called). Access: shop-wide key +
personal per-user keys with two-step confirmation, sector permission map full/read/none (`ext/mcp/permissions.php:8-30`),
write quota on the limited build (`mcp.php:74`).

### 1.4 What the demo site actually uses

- Free build, 48 products (`wp-admin/edit.php?post_type=product`).
- Grid columns enabled: **13, the defaults** — ID, Thumbnail, Title, Description, Short desc., Type, Status, Regular
  price, Sale price, SKU, Manage stock, Stock quantity, Stock status (Settings tab "columns enabled 13").
- Bulk Edit tab offers: thumbnail, title, content, status, date, regular/sale price, SKU, manage stock, stock
  quantity, stock status, weight, length, width, `product_cat`, `product_brand`, `pa_collection`.
- Filters tab: text behaviors, type/status/stock/featured/… selects, and taxonomies `product_cat`, `product_tag`,
  brand, `pa_collection`, `pa_color`, `pa_season`, `pa_size`, a "tissue density" attribute, a location taxonomy, each
  with OR / AND / NOT IN.
- History has three authors: the admin, "User 1" and "AI agent" — agent edits were made here before.
- Export offers CSV / XML / Excel; Meta tab is limited to 2 keys; MCP server is **off** (`mcp_enabled` = No).

Conclusion: the everyday use is "filter → look at prices/stock/status → change prices, stock, categories → undo if
wrong". Popup editors, variation generators, calculators and XML/Excel are edge features.

### 1.5 Not to repeat

Money as `floatval` (`bulk.php:801-845`) — WP Rust has `Money` (law 5). Serialized options and a storage switch.
Premium gating, Freemius, write quota. 73 hand-written AJAX endpoints. History written from a WordPress hook with the
previous value read "as WooCommerce sees it" (`history.php:614-700`, special cases for stock and WC_DateTime) — in
WP Rust meta is typed, so the previous value is just the typed JSON.

---

## 2. The simplified WP Rust version

| Feature | Level | Reason |
|---|---|---|
| Grid of one content type, columns = core fields + typed meta + taxonomies, paging, sort, column picker | MUST | the screen everybody uses (F1, demo) |
| Inline cell edit with a control by value type | MUST | F2; one change = one history entry |
| Selection by filters on the core query engine, frozen as ids | MUST | F11 + the MCP selection idea; no own SQL (security law 4) |
| Bulk operations per type: set/clear; numbers ±value/±%; money ±amount/±%, sale from regular; text append/prepend/replace/set with `{title} {id} {sku}`; taxonomy add/remove/replace | MUST | F4–F8, the demo's real use |
| Preview (dry run) with counts and skip reasons; apply needs `confirm_count` | MUST | F19 safety model; the same for the human UI |
| History of every write + rollback of an operation or a single cell, with author and channel (admin UI / MCP key) | MUST | F14; the only real undo for data edits |
| Variations: show under parents, "apply to variations" switch | MUST | prices and stock of variable products live on variations (F9) |
| MCP tools for agents: fields, find, get, preview, apply, rollback, history, update one | MUST | F19 core; agents are the main user of WP Rust |
| CSV export of a selection with the chosen columns | MUST | F15 (CSV only) |
| Capability `bulk_edit_products`, CSRF, chunked apply, money without floats | MUST | constitution 18, law 5 |
| Saved views (column set + filter) per user | SHOULD | F12, cheap once the grid exists |
| "Same value to checked rows" from a cell (binded editing) | SHOULD | F3 = bulk "set" on checked ids, no extra engine |
| SKU auto-increment pattern, case transforms | SHOULD | F5, small and liked |
| Rounding of money results to the currency step (e.g. `.99` endings) | SHOULD | use core `currency::round` / `round_step` (`core/src/currency.rs`) |
| Core snapshot before whole-catalogue operations | SHOULD | constitution 19; needs a host method (gap G4) |
| Scope "own products only" for users without `edit_others_posts` | SHOULD | replaces the vendor area (F17) with WP-style caps |
| Trash / restore a selection (preview + confirm_count) | SHOULD | F16; core `post.delete` = trash |
| Duplicate products | LATER | F16, rare |
| CSV import with preview + history | LATER | BEAR itself links to the WC importer; needs file upload flow |
| Formula with another field (`price = cost × k`), datetime shift | LATER | F6 edge; easy on the same engine |
| Variation generator (combinations), attach attribute, ordering | LATER | F10; belongs with the shop plugin's variation model |
| Gallery/upsell/cross-sell popup editors | LATER | depend on the shop plugin's relations |
| Fixed prices per currency as extra columns | LATER | via `bulk_editor_fields` filter from `currency-switcher` (its `fixed_prices` meta) |
| Agent memory (`woobe_get/set_memory`) | LATER | could be a plugin setting `agent_notes`; agents usually have their own memory |
| Orders, coupons, refunds, payments, reports, cases MCP packs | SKIP here | belong to the shop plugin (orders data is personal; security law 12) |
| Media upload links, image import | SKIP here | core `media.*` MCP tools |
| Maintenance tools, generator of demo products | SKIP | WooCommerce-specific / dev only |
| Random values, calculator popup, help tab, alerts | SKIP | edge UI |
| XML and Excel export | SKIP | CSV covers spreadsheets |
| Two-step connection, personal keys, sector permission map, write quota | SKIP | core MCP admin/executor keys and `executor_profiles` (constitution 7.14) do this |
| Storage switch, chunk size select, "beauty switchers", admin bar button | SKIP | core decides; WordPress workarounds |
| Editing derived data (total sales, rating, review count) | SKIP | not editable facts; read-only columns at most |

---

## 3. WP Rust mapping

### 3.1 `plugin.json` (sketch)

```json
{
  "id": "bulk-editor", "name": "Bulk editor", "version": "0.1.0", "wprust": ">=0.1.0 <0.2.0",
  "crate": "wprust-plugin-bulk-editor", "text_domain": "bulk-editor",
  "requires": ["shop"],
  "roles": ["admin_page", "settings_page", "rest_endpoint", "routes", "mcp_tools", "tables", "hooks"],
  "capabilities": [ { "cap": "bulk_edit_products", "roles": ["administrator", "shop_manager"] } ],
  "permissions": { "data": ["content"] },
  "hooks": { "filters": ["bulk_editor_fields", "bulk_editor_validate"], "actions": ["bulk_editor_applied"] },
  "settings": [ "… see 3.2" ],
  "settings_page": { "id": "bulk-editor-settings", "title": "Bulk editor", "parent": "options-general",
                     "capability": "manage_options", "sections": [ { "id": "main", "title": "Bulk editor", "fields": ["bulk_editor.*"] } ] },
  "admin_pages": [ { "id": "bulk-editor", "title": "Bulk editor", "menu_title": "Bulk editor",
                     "parent": "edit?post_type=product", "capability": "bulk_edit_products",
                     "input": { "type": "object", "properties": {
                       "tab": { "enum": ["", "grid", "history", "export"] }, "type": { "type": "string", "maxLength": 40 } } } } ],
  "rest": [ "… see 3.5" ], "routes": [ "export.csv, see 3.5" ], "mcp_tools": [ "… see 3.6" ],
  "tables": [ "selections, operations, changes, views — see 3.9" ],
  "retention": { "selections": "1d", "operations": "180d", "changes": "180d", "views": "365d" },
  "assets": { "scripts": [ { "handle": "bulk-editor-grid", "src": "assets/grid.js" } ],
              "styles":  [ { "handle": "bulk-editor-grid", "src": "assets/grid.css" } ] }
}
```

No `price_stage`, no `cron` (expired selections and old history are removed by the core cleaner through
`retention`, `core/src/cron.rs:320-335`; each table therefore has a `created` column). `shop_manager` exists only
if the shop plugin defines it; otherwise only administrators get the capability.

### 3.2 Settings (group `bulk_editor`)

| Key | Type | Default | Control | Meaning |
|---|---|---|---|---|
| `types` | json | `["product"]` | textarea | content types offered by the editor (variations follow their parent type) |
| `default_columns` | json | `["id","thumbnail","title","status","price","sale_price","sku","manage_stock","stock","stock_status","product_cat"]` | textarea | the demo's 13 columns minus content/excerpt, plus category |
| `per_page` | int | 50 | number | 10–200 rows |
| `default_order` | string | `id_desc` | select | any core order (`core/src/query.rs` `order_sql`) |
| `chunk_size` | int | 50 | number | posts per apply/rollback call, 10–200 |
| `selection_max` | int | 50000 | number | refuse larger selections ("narrow the filter") |
| `snapshot_threshold` | int | 1000 | number | snapshot before operations on ≥ N items or the whole catalogue (needs G4) |
| `csv_delimiter` | string | `,` | select | `,` `;` tab |
| `export_max_rows` | int | 20000 | number | cap (no streaming, G6) |
| `hidden_fields` | json | `[]` | textarea | meta keys never shown or edited (e.g. internal ids) |

Per-user column sets and saved filters are not settings: they live in the `views` table.

### 3.3 Content and meta it relies on

The plugin declares **no meta of its own**. It builds a field list at runtime:

- core post fields: `id` (read only), `title`, `content`, `excerpt`, `slug`, `status`, `date`, `menu_order`,
  `author_id`, `parent_id` (read only in the grid), `thumbnail`;
- every declared `meta_fields` entry of the edited types (registry `meta_decl`, value types
  `string int decimal bool datetime json money`);
- every taxonomy attached to the type (`product_cat`, `product_tag`, `pa_*`).

Field descriptor (also the output of `bulk.fields`): `{key, label, source: core|meta|tax, type, editable, ops[],
applies_to: [types], hierarchical?, choices?}`. `json` fields are shown read-only (set only via MCP, LATER). Other
plugins add or hide columns with the `bulk_editor_fields` filter (e.g. `currency-switcher` adds `fixed_prices.USD`).

Product preset (active when the `shop` types exist): `price` / `sale_price` are not editable on a variable parent
(its variations carry them), `sale_price` must stay below `price`, `stock` only matters with `manage_stock`.

### 3.4 Stages and hooks

- No pipeline stages. Writes go through the Host API `post.save` with `{id, meta:{…}, terms:{…}, status?, title?}`
  so the core sanitizes, stores typed values, invalidates the object cache and fires `post_saved`
  (`core/src/content.rs:181-390`) — `page-cache` and `product-filter` see fresh data.
- Defined filter `bulk_editor_validate(value, {post_id, field, op})` → the shop plugin can veto a value
  (e.g. negative stock) with a reason that preview shows as "skipped".
- Defined action `bulk_editor_applied({operation_id, kind, count, fields})` after an operation finishes.
- Defined filter `bulk_editor_fields(fields, {type})`.

### 3.5 REST routes (`rest_endpoint`, all `capability: "bulk_edit_products"`, mutating ones need `X-BS-Nonce`)

| Id | Method + path | Input (schema essentials) | Output | Rate |
|---|---|---|---|---|
| `fields` | GET `/api/bulk-editor/fields` | `type` string ≤40 | `{fields: [descriptor], maxItems 300}` | 60 |
| `grid` | POST `/api/bulk-editor/grid` | `type`, `filter` (3.5.1), `columns` ≤60 strings, `order`, `page` ≥1, `per_page` 10–200, `variations` bool | `{total, page, pages, rows: [{id, parent_id, type, cells:{}}] maxItems 200}` | 120 |
| `cell` | POST `/api/bulk-editor/cell` | `id` ≥1, `field`, `value` (typed by field) | `{ok, value, operation_id}` | 300 |
| `select` | POST `/api/bulk-editor/selections` | `type`, `filter` or `ids` (≤ selection_max), `include_variations: none\|all\|matching` | `{selection_id, count, whole_catalogue}` | 30 |
| `preview` | POST `/api/bulk-editor/preview` | `selection_id`, `operations[]` ≤20 (3.5.2), `variations_only`, `sample` ≤50 | `{selection_count, affected_count, writable_count, skipped:{reason:count}, rows:[{id,title,field,before,after,status}] maxItems 50}` | 60 |
| `apply` | POST `/api/bulk-editor/apply` | preview input + `confirm_count` (required) + `operation_id?` + `offset?` | `{operation_id, processed, written, skipped, next_offset, finished}` | 120 |
| `history` | GET `/api/bulk-editor/history` | `page`, `author?`, `kind?` | `{operations:[{id,kind,fields,count,state,author,channel,created,finished}] maxItems 100}` | 60 |
| `rollback` | POST `/api/bulk-editor/rollback` | `operation_id` or `change_id`, `offset?` | `{restored, conflicts, next_offset, finished}` | 60 |
| `views` | POST `/api/bulk-editor/views` | `action: save\|delete`, `name` ≤60, `columns`, `filter` | `{views:[…] maxItems 50}` | 30 |

CSV goes through a plugin `routes` entry, because REST outputs are JSON: GET `/bulk-editor/export.csv`
(`capability: bulk_edit_products`, input `selection_id`, `columns`), response headers `content-type: text/csv` and
`content-disposition: attachment` — both are on the core allow-list (`core/src/server.rs:384-399`).

3.5.1 `filter` = a thin, validated layer over core `QuerySpec` (`crates/wprust-types/src/query.rs:99-148`):
`{search, status[], ids "12,15,20-30", author, date_from, date_to, meta:[{key, op, value}], tax:[{taxonomy, terms[], op, include_children}]}`.

3.5.2 `operation` = `{field, op, value, replace_to?, case_insensitive?}` with `op` from the table in 4.3.

### 3.6 MCP tools (`mcp_tools`; no public tools — the editor reads and writes catalogue data with costs/stock)

| Tool | Scope | Readonly | BEAR source | Notes |
|---|---|---|---|---|
| `bulk.fields` | executor | yes | `woobe_list_fields` | descriptors with allowed ops; "use keys verbatim" |
| `bulk.find` | executor | yes | `woobe_find_products` | freezes a selection; returns `selection_id, count, whole_catalogue, sample` (≤20 rows) |
| `bulk.get` | executor | yes | `woobe_get_products` | page of a selection or `ids` (≤50 rows), chosen fields |
| `bulk.preview` | executor | yes | `woobe_preview_bulk` | dry run, 3 counts + skip reasons + ≤50 sample rows |
| `bulk.apply` | admin, or executor with profile | no | `woobe_apply_bulk` | requires `confirm_count`; chunked (`finished`, `next_offset`) |
| `bulk.update_one` | admin, or executor with profile | no | `woobe_update_product` | one field of one item, recorded in history |
| `bulk.history` | executor | yes | `woobe_list_history` | ≤100 operations, author + channel (`mcp:<key_id>`) |
| `bulk.rollback` | admin, or executor with profile | no | `woobe_rollback_bulk` | chunked; reports conflicts |
| `bulk.export_csv` | admin | no | `woobe_export_csv` | returns a one-hour link to the CSV route (no public token route) |

Core already covers the rest and is not duplicated: `content.find/get/update/delete`, taxonomies, media, settings
(`core/src/mcp.rs:74-78` and the tool list there). All outputs are closed objects, lists have `maxItems`; titles and
text coming from content are wrapped by the core as untrusted data (security law 10). A ready executor profile is
suggested for `system.json`: `"catalog-editor": {"tools": ["bulk.*", "content.find", "content.get"], "max_ttl_hours": 72}`.

### 3.7 Admin screens (wp-admin look, `skills/wprust-admin`)

1. **Products → Bulk editor** (`admin_page`, parent `edit?post_type=product`). `wrap` + `wp-heading-inline`,
   `nav-tab-wrapper` with tabs *Products*, *History*, *Export*.
   - *Products*: filter bar on top (search box, status select, taxonomy selects with OR/AND/NOT, "More filters"
     drawer with typed meta filters, "Apply filter" / "Reset"), view selector (saved views), "Columns" button
     (screen-options style checkbox list), then a `widefat striped` grid with checkbox column, sticky header,
     pagination as in list tables (`tablenav`). Variations appear indented under parents when "Show variations" is on.
     Below or in a side panel: **Bulk edit** box — "Apply to: checked rows (N) | all filtered (M)", one row per
     field: field select, operation select, value input(s); "Preview" button → modal table before/after with counts
     → "Apply to M items" (the button text carries the count, that is the human `confirm_count`), progress bar.
   - *History*: list table of operations (date, author, channel, fields, items, state) with row action "Undo";
     expanding a row shows changes with per-cell "Revert".
   - *Export*: columns (from the current view), delimiter, "Download CSV" for the current filter or checked rows.
2. **Settings → Bulk editor** (`settings_page`) for 3.2.

Without plugin admin JS (gap G1) the grid can still be server-rendered from the admin page with GET filters and
POST forms (`_wpnonce` = `req.nonce`), but without inline editing; that is the fallback, not the target.

### 3.8 Front

None. No shortcodes, widgets or template functions.

### 3.9 Tables (`tables`, structural API only) and retention

| Table | Columns | Indexes | Retention |
|---|---|---|---|
| `selections` | `id` {char:32} (random), `user_id` int null, `mcp_key_id` bigint null, `type` {varchar:40}, `spec` json, `ids` longtext (JSON array), `count` int, `created` datetime | pk `id`; `user_id` | `1d` (BEAR: 24 h) |
| `operations` | `id` id, `kind` {varchar:12} (`bulk|cell|rollback|trash`), `type` {varchar:40}, `fields` json, `ops` json, `selection_count` int, `written` int, `skipped` int, `state` {varchar:12} (`running|done|stopped`), `user_id` int null, `mcp_key_id` bigint null, `rollback_of` bigint null, `snapshot` {varchar:64} null, `created` datetime, `finished` datetime null | pk; `created`; `user_id` | `180d` |
| `changes` | `id` id, `operation_id` bigint, `post_id` bigint, `field` {varchar:80}, `prev` json, `next` json, `created` datetime | pk; `operation_id`; `post_id` | `180d` |
| `views` | `id` id, `user_id` int, `name` {varchar:60}, `columns` json, `filter` json, `created` datetime | pk; `user_id` | `365d` |

`prev`/`next` hold typed JSON exactly as `meta_get` returns it (`{"amount":"19.90","currency":"EUR"}` for money,
term id arrays for taxonomies, `null` for "did not exist"). Unlike BEAR's free build there is no "last 2 operations"
limit; age-based retention keeps the base clean (law 10). Rows of an operation and its changes have the same age, so
they expire together.

### 3.10 Core gaps / requests

- **G1 Plugin JS/CSS on admin pages.** `assets` (`schemas/plugin.schema.json`) are printed only on the front:
  `core/src/assets.rs` is called from `core/src/seo.rs:155` (head) and `core/src/themes.rs:394` (footer). A plugin
  admin page returns HTML that `security::sanitize_admin_html` strips of scripts (`core/src/admin/misc.rs:363`), and
  `skills/wprust-admin` lists "admin JS from plugins" as not in the draft. Request: `assets.*[].admin_pages: [ids]`
  printed by `plugin-page.html` (same-origin, versioned, allowed by the admin CSP), and the REST nonce
  (`users::verify_nonce(…, "rest", …)`, `core/src/server.rs:364-370`) exposed to that page (e.g. `data-bs-nonce` on
  the wrap). Files are already served from `/plugin-assets/{plugin}/…` (`core/src/server.rs:166`).
- **G2 Acting user.** Host `post.save` writes as a synthetic `author` (`core/src/host.rs:50-58`), so HTML in
  `content` is sanitized as for a non-admin and the core cannot attribute the change. Request: `post.save` with
  `as_user: request.user_id` (checked by the core against `edit_post` capability). Until then content/excerpt bulk
  edits are SHOULD, not MUST.
- **G3 No batch/transaction.** `post.save` writes meta keys one by one (`core/src/content.rs` meta loop after the
  UPDATE), and the Host API has no transaction. The plugin therefore writes the `changes` row first and the value
  second, and rollback tolerates a partly written item. Request (nice to have): `post.save_many([...])` in one
  transaction with one cache invalidation.
- **G4 No snapshot from plugins.** Snapshots exist only as core/CLI (`core/src/snapshots.rs:29`). Constitution 19 asks
  for a snapshot before mass edits. Request: host `snapshot.create(label)` (rate-limited, needs a declared
  `permissions.data: ["snapshot"]`), used when an operation reaches `snapshot_threshold` or the whole catalogue.
- **G5 Query engine limits** (`core/src/query.rs`): text ops are only `like` (contains) and `eq` — no begins/ends
  with, no "empty string"; no taxonomy EXISTS/NOT EXISTS; `limit` is clamped to 1–500 (`run`), so freezing 50 000 ids
  needs 100 pages of full views — request `ids_only: true`; money comparisons demand an explicit currency
  (`meta_condition` bails), which the filter UI adds (base currency); `date_from/to` only on `created`.
  Begins/ends can be done as `like` + exact post-check in the plugin; the rest are not blockers.
- **G6 No streamed responses.** A plugin `Response.body` is one `String` (`crates/wprust-sdk/src/lib.rs`), so the
  CSV is capped by `export_max_rows`.
- Also noted: Host `meta.set` alone does not invalidate cache nor fire `post_saved` (only `content::save` does,
  `core/src/content.rs:384-387`) — the plugin must use `post.save`, never bare `meta.set`, for edits.

---

## 4. Specifics

### 4.1 Grid

- Data: `host.query` with `types`, `status: any`, filter, `order`, `page`, `limit`, `with_meta` = the meta keys of the
  visible columns (keeps rows light). Terms come with the post views.
- Columns are field descriptors; cell renderer by type: money → formatted with the core (`money.format` host call),
  bool → switch, datetime → date picker, taxonomy → chips, string → text, int/decimal → number, json → read only.
- Sort on core fields and on declared meta (`meta.<key>_asc|desc`), not on taxonomies.
- "Show variations": a second query `types: product_variation, parent IN page ids` (one call with `ids` of parents
  is not possible — `parent` is a single id, so the plugin queries per page with `meta`-less view and groups by
  `parent_id`; acceptable at ≤200 rows per page).
- Read-only columns: `id`, `parent_id`, derived values from other plugins.

### 4.2 Inline edit

Click → typed control → save calls `cell` (REST) → plugin validates the value with the field type and
`bulk_editor_validate`, writes a `changes` row (kind `cell` operation) and `post.save`, returns the stored value
(the core may normalize it). Escape cancels. A money cell keeps its currency: typing `24.50` stores
`{"amount":"24.50","currency":<field currency or base>}`; a different currency must be explicit (law 5).
"Same value to checked rows" (SHOULD) = a bulk `set` with `ids` = the checked rows and the usual preview.

### 4.3 Bulk operations per type

| Type | Operations | Rules |
|---|---|---|
| string (title, excerpt, content, slug, sku, string meta) | `set`, `clear`, `append`, `prepend`, `replace` (`value` → `replace_to`, `case_insensitive`) | macros in values: `{title} {id} {sku} {parent_title}`; SHOULD: `upper`, `lower`, `title_case`, `upper_first`; `sku`: duplicates are skipped and reported (BEAR `sku_refused`, `bulk.php:788-797`); SHOULD: `sku_sequence` `PREFIX-10300+5` |
| int (stock, menu_order) | `set`, `clear`, `add`, `subtract` | integer only; `bulk_editor_validate` may forbid negatives |
| decimal (weight, dimensions) | `set`, `clear`, `add`, `subtract`, `percent_up`, `percent_down` | `rust_decimal` arithmetic, round to the field scale (≤4) |
| money (price, sale_price, cost…) | `set`, `clear`, `add`, `subtract`, `percent_up`, `percent_down`; for `sale_price`: `from_regular_percent`, `from_regular_amount`; for `price`: `from_sale_percent`, `from_sale_amount` | amounts carry a currency equal to the stored one or the operation is refused (no implicit conversion); result rounded by core currency settings (`decimals`, `round_step`, `rounding`, `core/src/currency.rs` `round`); percentage of an empty value → skipped "empty"; `sale_price ≥ price` → skipped "not below regular"; result ≤ 0 on `sale_price` → sale removed (BEAR rule `bulk.php:910-925`); result < 0 on `price` → skipped |
| bool | `set_true`, `set_false`, SHOULD `toggle` | |
| datetime | `set`, `clear`; LATER `shift_days` | stored as the core normalizes it |
| core `status` | `set` (`publish|draft|pending|private`) | trash is a separate `trash` operation (SHOULD) |
| core `author_id`, `menu_order`, `date` | `set` | `author_id` needs `edit_others_posts` |
| taxonomy | `add`, `remove`, `replace`, `clear`; option `with_ancestors` (default on for hierarchical) | values are term ids or slugs resolved with `terms.list` first; unknown names are refused, not created (creating terms = core taxonomy tools); `replace` on a product with terms prints a warning in preview (BEAR description `mcp.php:1802`) |
| json | none in the grid | LATER: `set` via MCP only |

Several operations can be combined in one operation (BEAR `woobe_bulk['is']`); they are applied in the given order
per item, and each item is one `post.save`.

### 4.4 Filters → `QuerySpec`

| BEAR filter (`ext/filters`) | WP Rust |
|---|---|
| text like / exact / not | `MetaOp::Like` / `Eq` / `Ne` on string meta; title/content via `search` (words AND, `query.rs` `prepare`) |
| text begin / end / empty | G5: `like` + post-check / `NotExists` or `Eq ""` |
| number from–to (from incl., to excl.) | `Gte` + `Lt` (or `Between` for both-inclusive); money adds the base currency |
| selects (status, stock status, featured, type…) | `status` field / `Eq` / `In` on the typed meta |
| author | `author` |
| post date from/to | `date_from` / `date_to` |
| taxonomies OR / AND / NOT IN | `TaxOp::In` / `And` / `NotIn`; core default `include_children: true` (BEAR default is false — the UI shows the checkbox) |
| ids "12,15,20-30" | parsed to `ids` (≤ `selection_max`) |
| quick search title / SKU / ID | `search`, `sku Eq|Like`, `ids` |
| variation-level filter ("red ones") | query `product_variation` with the attribute filter; `include_variations: matching` keeps those, `all` adds every child of matching parents (BEAR semantics, `mcp.php:1175-1205`) |

A selection stores the normalized filter (`spec`) next to the frozen ids so history can show "what was selected".

### 4.5 Preview

Same code path as apply with a "dry" flag: loads the items of the selection (all for counts, `sample` rows for the
table), computes `before → after` per field, runs `bulk_editor_validate`, and returns
`selection_count` (ids frozen), `affected_count` (after `variations_only` expansion — a variable parent is replaced
by its variations), `writable_count`, `skipped` by reason (`empty`, `not_below_regular`, `no_price_on_variable`,
`duplicate_sku`, `vetoed:<reason>`, `unchanged`). Nothing is written, nothing is logged in `operations`.

### 4.6 Apply, history, rollback

1. `apply` checks `confirm_count == selection.count` (else 409 "this selection holds N"), that the selection is
   not expired and belongs to the caller (user or MCP key; "not yours" answers like "missing", skill
   `wprust-plugin` §3).
2. First call creates the `operations` row (`state: running`) and, at the threshold, asks the core for a snapshot (G4).
3. Each call processes `chunk_size` items from `offset`: compute → skip or write `changes` (prev, next) → `post.save`.
   Answer `next_offset`, `finished`. The UI loops with a progress bar; MCP agents repeat the call.
4. Last chunk sets `state: done`, `finished`, counts, fires `bulk_editor_applied`.
5. **Rollback** of an operation: walks its `changes` in reverse in chunks; for each row restores `prev` **only if
   the current value equals `next`**; otherwise the row is a conflict (someone changed it later) and is reported, not
   overwritten (improvement over BEAR, which restores blindly). Rollback is itself an operation (`kind: rollback`,
   `rollback_of`), so it can be undone. A single change can be reverted from the History tab.
6. Trash (SHOULD) is an operation with `changes.field = "status"`, `prev = "publish"…`, restorable the same way.

### 4.7 CSV export

Columns = current view (or `columns`), header row = field keys (labels in a second header row optional). Money:
two columns `price` (amount) and `price_currency`. Taxonomies: slugs joined by `|`, hierarchy as `parent>child`.
Variations: own rows with `parent_id`. Delimiter from settings, UTF-8 with BOM for Excel. Every cell starting with
`= + - @` or a tab is prefixed with `'` (CSV injection). Max `export_max_rows`. The MCP tool returns a link to the
route with a short-lived `selection_id`; the route still requires the capability, so there is no public token URL
(BEAR's `/mcp/export/{token}` is `__return_true`, `ext/mcp/bootstrap.php:667`).

### 4.8 Variations and taxonomies

- Variations are `product_variation` posts with `parent_id`; the grid shows them under the parent, bulk operations
  either target the selection as is or, with `variations_only`, replace each variable parent by its variations
  (BEAR `is_variations_solo`, `bulk.php:396-410`). Price/stock edits on a variable parent are skipped with
  `no_price_on_variable`.
- Attribute values of a variation define it; the bulk editor does **not** change a variation's `pa_*` terms (BEAR
  refuses the same, `mcp.php:2620`). Creating/removing variations and axes is LATER (shop plugin territory).
- Taxonomy edits use core `terms.set` semantics through `post.save {terms}`; `with_ancestors` adds parent terms of
  hierarchical taxonomies.

### 4.9 MCP for agents (the flow the tool descriptions must teach)

`bulk.fields` → `bulk.find` (shows count, `whole_catalogue`) → `bulk.preview` (show the table to the user) →
user agrees → `bulk.apply` with `confirm_count` (repeat while `finished` is false) → report written/skipped →
`bulk.rollback` if the user regrets it. Descriptions copy BEAR's plain-language rules: filter shapes and inclusive
ends, "a parent category does not include children unless include_children", "replace on a taxonomy removes the
other terms", "percent of an empty price is skipped", "variable parents carry no price — use variations_only",
"never request more than 50 rows to display". Executors without a profile allowing `bulk.apply` get only the
read tools; every MCP call is in the core MCP journal (constitution 7.14) and every write in `operations` with
`mcp_key_id`.

---

## 5. Staged build plan

| Stage | Content | Acceptance tests |
|---|---|---|
| 0. Core requests | G1 admin assets + REST nonce on plugin pages; G2 `post.save` as acting user; G4 `snapshot.create` host method (G3/G5/G6 optional) | core tests: a plugin admin page with a declared admin script prints `<script src="/plugin-assets/…" defer>`; a script not declared is stripped; `post.save` with `as_user` of a user without `edit_post` is refused |
| 1. Skeleton + field model + read-only grid | plugin.json, capability, settings page, `fields`, `grid`, admin page with tabs, column picker | against `telegram-shop` products: `fields` lists `price` (money), `sale_price`, `sku`, `stock`, `manage_stock`, `product_cat`; grid page 2 of 120 products returns 50 rows; a user without `bulk_edit_products` gets 403 on every route and no menu item; `fields` output has no undeclared keys |
| 2. Inline edit + history (cell) | `cell`, `changes`/`operations` rows, per-cell revert | edit price 19.90 → 24.50 EUR stores money, history row prev/next exact; revert restores 19.90; POST without `X-BS-Nonce` → 403; after the edit the front product page (page-cache on) shows 24.50 |
| 3. Filters, selections, engine, preview | `select`, `preview`, pure operation engine with unit tests per type | engine: +10 % on 19.90 EUR → 21.89 (half-up, 2 dp), on empty price → skipped `empty`; sale −20 % from regular 100.00 → 80.00; sale result 100.00 with regular 100.00 → skipped; sale −100 % → sale removed; add 5 USD to an EUR price → refused; append " – new" + `{sku}` macro; replace case-insensitive; taxonomy add with ancestors. Preview writes nothing (row counts of all tables unchanged) |
| 4. Apply + rollback | chunked `apply`, `rollback`, snapshot at threshold, Bulk edit box UI with progress | wrong `confirm_count` → 409 and nothing written; a product created after `select` is not touched; 230 items with `chunk_size` 50 → 5 calls, `finished` on the last; rollback restores all; an item edited by hand after the operation is reported as conflict and kept; rollback of the rollback re-applies; operation on the whole catalogue creates a snapshot (when G4 exists) |
| 5. Variations + taxonomies (needs the `shop` plugin) | variations under parents, `variations_only`, `include_variations` | price −10 % with `variations_only` on 2 variable products changes their 7 variations, parents untouched; `pa_color` of a variation is not editable; `replace` on `product_tag` leaves exactly the new tags |
| 6. MCP tools | the 9 tools with closed schemas and BEAR-style descriptions | build passes the output-schema/`maxItems` checks; public channel lists no `bulk.*`; executor without `bulk.apply` in its profile is refused; scripted agent flow find → preview → apply → rollback on 30 products ends with the original values; `bulk.history` shows the operation with `mcp_key_id` |
| 7. CSV export + saved views (+ SHOULD items) | export route, `views`, binded editing, SKU sequence, trash/restore | CSV of 3 products opens with correct columns; a title `=HYPERLINK(...)` is exported as `'=HYPERLINK(...)`; `export_max_rows` respected; saved view restores columns and filter per user and is not visible to another user |

Every stage: `wprust build` green (security checks, tests), `PLUGIN.md` updated, screens compared with the
reference WP at desktop and mobile width (`skills/wprust-admin`).
