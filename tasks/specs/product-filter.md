# Spec: `product-filter` — a simplified HUSKY for WP Rust

Source: HUSKY – Products Filter Professional for WooCommerce 3.4.7 by the owner
(`resources/owner-plugins/woocommerce-products-filter`, below `HUSKY/`). Map: `wp-reverse` run with
`--skip-vendor` (358 PHP files / 108 809 lines incl. the bundled Freemius SDK, 21 shortcodes, 1 widget,
1 block, 69 AJAX actions of which 24 `nopriv`, 8 custom tables, 30 extensions in `ext/`). Live reference:
local copy of demo.products-filter.com at `http://127.0.0.1:8270` (front pages and
`wp-admin/admin.php?page=wc-settings&tab=woof`, read only, 2026-10-26).

Goal (owner): "repeat" HUSKY on WP Rust, not one-to-one. Keep the filters people really use, built on
the core query engine and facets; drop legacy, WordPress workarounds and the extension zoo.

### Assumptions

- `requires: ["shop"]` — the future WooCommerce-like WP Rust shop plugin provides: content types
  `product` (public) and `product_variation` (not public, `parent_id` = product); taxonomies `product_cat`
  (hierarchical), `product_tag`, attribute taxonomies `pa_<slug>`; typed product meta `price`,
  `sale_price` (money), `sku` (string, indexed), `manage_stock` (bool), `stock` (int, indexed),
  `stock_status` (string `instock|outofstock|onbackorder`, indexed), `weight|length|width|height`
  (decimal), `featured` (bool), `sale_from|sale_to` (datetime).
- Requested from the shop plugin (section 4.10): derived meta `active_price` (money, indexed — the
  price a buyer pays now, like WC `_price`, which HUSKY filters by, `HUSKY/index.php:972-1022`) and
  `on_sale` (bool, indexed), kept current on save and by a cron at `sale_from/sale_to` boundaries.
- The filter itself is generic: a form targets any public content type that has taxonomies and typed
  meta (products first; a car catalogue or events work the same way).

---

## 1. What HUSKY does today

### 1.1 Mechanism

| Part | How HUSKY does it | Where |
|---|---|---|
| Request | GET params named after taxonomies (`product_cat=a,b&pa_color=red`) plus the marker `swoof=1` (slug configurable); extensions add `min_price/max_price`, `stock`, `onsales`, `woof_text`, `woof_sku`, `min_rating`, `woof_author`, meta keys | `index.php:780-809` (`get_swoof_search_slug`), `index.php:2154` (`get_request_data`) |
| Query | hooks `parse_query`, `woocommerce_product_query`, shortcode query args; builds `tax_query` (per-taxonomy logic OR/AND/NOT IN, `comparison_logic`) and `meta_query` (`_price` between) | `index.php:812-970`, `2255`, `2367`, `972` |
| Counts ("dynamic recount") | one extra `WP_Query` **per term** ("how many if this term is added"); behaviour per view: `single` (radio, select, hierarchy), `multi` (checkbox, color, image, label, slider), `none` (toggles, text) | `index.php:1655-1900`, `classes/counter.php:7`, `ext/*/index.php:10-12` |
| Count cache | table `{prefix}woof_query_cache (mkey, mvalue)` keyed by md5 of the query, optional cron cleaning; terms cache and price transient | `index.php:146`, `views/plugin_options.php:1732`, `index.php:3284-3335`, `classes/counter.php:38-60` |
| Hide empty | `woof_hide_dynamic_empty_pos` → `get_terms(hide_empty)` + zero counts hidden | `index.php:1564`, `index.php:2948`, `classes/helper.php:162` |
| Archive context | "really current term": on a category page the term is always kept in counts (opposition terms) | `index.php:1692-1697`, `3212-3280` |
| AJAX | `woof_try_ajax` wraps the shop loop into `[woof_products is_ajax=1]` and redraws via `admin-ajax.php?action=woof_draw_products` (nopriv, nonce) | `index.php:1577`, `2089-2150`, `2827` |
| Price range | min/max price SQL over the filtered set (`get_filtered_price`, `get_min_price`, `get_max_price`); 5 views: WC slider, drop-down, ion slider, text inputs, radio; ranges string `0-5,6-10,…` | `classes/helper.php:707-886`, `index.php:4138-4147`, `views/html_types/woof_price_filter_*.php` |
| SEO | extension `url_request`: pretty URLs `/shop/swoof/brand-gucci/`, rules by URL pattern (`/color-{any}/`) with meta title, H1, description, SEO text and `{pa_color}` variables; `index_deep` (max params to index), `page_index`; own robots and canonical; sitemap lines for Yoast | `ext/url_request/index.php:227-330`, `ext/url_request/classes/seo.php:64-150, 367-400` |
| Settings | one serialized option `woof_settings` (structure, per-taxonomy options, colors, images, ext options) + ~20 `woof_*` options; WooCommerce settings tab with 19 sub-tabs | `index.php:1024`, `1499-1650`; map `options.keys` |

### 1.2 Filter types (views and extensions)

| HUSKY type | Data | Where |
|---|---|---|
| checkbox, radio, select, mselect | taxonomy terms | `views/html_types/{checkbox,radio,select,mselect}.php` |
| color (hex or image swatch), image, label | taxonomy terms + per-term color/image in `woof_settings` | `ext/color`, `ext/image`, `ext/label` |
| select_hierarchy (chained drop-downs), select_radio_check (checkboxes inside a drop-down) | hierarchical taxonomy | `ext/select_hierarchy`, `ext/select_radio_check` |
| slider over terms (terms as an ordered scale, e.g. density) | taxonomy terms | `ext/slider/index.php:9-36` |
| price (5 views) | `_price` | `index.php:3161`, `classes/helper.php:420-690` |
| meta filter: checkbox, select, mselect, slider, datepicker, textinput | any post meta | `ext/meta_filter/html_types/*`, `ext/meta_filter/index.php:113-131` |
| ACF fields: select, radio, true_false | ACF meta | `ext/acf_filter/html_types/*` |
| in stock (variation-aware: excludes products whose matching variation is out of stock) | `_stock_status` | `ext/by_instock/index.php:71-81, 170-260` |
| on sale | `wc_get_product_ids_on_sale()` → `post__in` | `ext/by_onsales/index.php:66-88` |
| featured, exclude backorder, by rating (`min_rating`), by author, stock quantity slider | various | `ext/by_featured`, `ext/by_backorder`, `ext/by_rating:61`, `ext/by_author:52`, `ext/stock_quantity` |
| text search: title / content / excerpt / combinations, full word, `-word` exclusion, optional taxonomy names, meta and SKU, autocomplete | posts + meta | `ext/by_text/index.php:680-760` (behaviours `706-723`) |
| SKU search (LIKE / exact, variations) | `_sku` | `ext/by_sku/index.php:51, 169` |

### 1.3 Front surface

- Shortcodes (map `shortcodes`): `[woof]` (attrs `tax_only`, `by_only`, `tax_exclude`, `excluded_terms`,
  `items_order`, `autosubmit`, `ajax_redraw`, `dynamic_recount`, `redirect`, `start_filtering_btn`,
  `mobile_mode`, `sid`, `swoof_slug`, `taxonomies`…; `index.php:2901-3110`), `[woof_products]` (own
  product loop, `index.php:2394`), `[woof_btn]`, `[woof_mobile]`, `[woof_price_filter]`,
  `[woof_search_options]`, `[woof_found_count]` (`index.php:279-309`), `[woof_text_filter]`,
  `[woof_sku_filter]`, `[woof_author_filter]`, `[woof_step]`, `[woof_slideout]`, `[woof_front_builder]`,
  `[woof_quick_search]` + `[woof_quick_search_results]`, `[woof_save_query]`, `[woof_products_messenger]`,
  `{tag}_woof` wrappers of WC shortcodes (`index.php:3886-3925`).
- Widget `WOOF_Widget` (title, autosubmit, ajax_redraw, dynamic_recount, redirect, btn_position,
  mobile_mode, start-filtering button; `classes/widgets.php:6`).
- UI extras: "top panel" of selected values with remove buttons, toggles per block, "show more", checked
  terms first (`index.php:3927-3998`), loading overlay skins, iCheck/chosen/ion skins, tooltips.
- Other extensions: step-by-step wizard (`ext/step_filer`), slide-out panel (`ext/slideout`), sections/tabs
  (`ext/sections`), conditionals (show an item depending on the request, `ext/conditionals`), smart
  designer (visual element constructor, 3 tables, `ext/smart_designer/index.php:808`), front builder
  (admin edits the filter on the front; table at `ext/front_builder/index.php:882`), turbo mode (whole
  catalogue dumped to a JSON file, filtered in the browser, `ext/turbo_mode/index.php:284-450`), quick
  search (JSON text index), statistics (3 tables, `ext/stat/index.php:1071`), saved queries and "products
  messenger" e-mail alerts (user meta `woof_user_search_query`, `woof_user_messenger`), import/export.
- HUSKY MCP (new, 3.4.x): public read-only MCP server with tools `husky_get_filter_schema`,
  `husky_search_products`, `husky_get_product` (`classes/mcp/tools.php`, description at line 335),
  `per_page` ≤ 100 (`classes/mcp/engine.php:1231`), token-bucket rate limit (`classes/mcp/rate_limit.php`).

### 1.4 What the demo site actually uses

Settings screen (`tab=woof`): enabled taxonomies and views — `product_cat` checkbox, `pa_color` color
(hex + 3 image swatches), `brand` image (as radio), `pa_season` image, `pa_collection` mselect,
`locations` select_hierarchy, `pa_size` label, `pa_tissue_density_range` slider over terms, `product_tag`
radio; "by" items: price (ion slider, `by_price.show=3`, ranges `0-5,6-10,11-20,21-30,31-i`), meta sliders
`_weight`, `_length`, in stock, on sale, by author, stock quantity slider, text search; disabled: SKU,
rating, backorder, saved queries. Options: autosubmit on, show count on, dynamic recount on, hide empty
on, checked terms first on, hide children with "+" on, `try_ajax` off, count cache on, terms cache on,
SEO URL on (`index_deep` 2, page index on, one rule `/color-{any}/` with title and H1 templates). All
comparison logics are `OR`. 25 of 38 extensions enabled.

Front pages (`/shop`, `/product-category/clothing`, `/shop/swoof/brand-gucci/`, `/woof-not-widget`,
`/slideout`): the same 9 taxonomy blocks + price, author, in stock, on sale, text, meta sliders
(`woof_container_*` classes in the HTML). Single-purpose pages: `/clothing-by-color-only` (color only),
`/all-by-images-only` (image), `/taxonomy-range-slider` (term slider), `/working-with-hierarchy-drop-down`
(hierarchy), `/step-by-step-filter-1` (wizard: image + label), `/filter-front-builder-demo` (front builder:
on sale + in stock), `/quick-search`. The filtered `/shop/swoof/…` pages answer
`noindex, nofollow` on this copy.

### 1.5 Problems the map shows (do not carry over)

5 `high` findings (map `security.findings`): anonymous state writes via `nopriv` AJAX in
`ext/products_messenger/index.php:92-94`, `ext/query_save/index.php:57-59`, `ext/stat/index.php:123`;
the front-builder AJAX family is `nopriv` with partial checks (map `ajax`); 21 raw interpolated SQL
calls (e.g. `classes/helper.php:793-866`, `ext/by_text/index.php:801`, `index.php:3296`). Per-term
recount queries and the count-cache table are the main performance cost; the per-term cache table grows
without a lifetime unless cron cleaning is set.

---

## 2. Simplified WP Rust version

| Feature | Level | Reason |
|---|---|---|
| Taxonomy filter: checkbox, radio, select | MUST | the base of every form on the demo |
| Color swatches (hex; image swatch per term) | MUST | used on demo (`pa_color`), main visual filter for shops |
| Label buttons (sizes) | MUST | used on demo (`pa_size`), cheap |
| Price range slider + two number inputs | MUST | used on demo (ion slider); the most common shop filter |
| Meta range slider for decimal/int meta (weight, length…) | MUST | used on demo (`_weight`, `_length`); core has typed meta + `between` |
| In stock toggle, on sale toggle | MUST | used on demo; one meta condition each |
| Text search (title / content / excerpt) | MUST | used on demo; the core `search` already does it |
| Logic per taxonomy: OR (default), AND, NOT IN | MUST | `comparison_logic`; maps to `TaxOp In/And/NotIn` |
| Counts with dynamic recount (disjunctive) | MUST | used on demo; core facets give it in one query per facet |
| Hide empty terms (zero count) | MUST | used on demo |
| Archive context kept (category page filters inside the category) | MUST | HUSKY "really current term"; otherwise counts are wrong |
| Selected values bar with remove chips + reset | MUST | HUSKY top panel; basic UX |
| Autosubmit or a Filter button (setting) | MUST | both modes exist; autosubmit on in demo |
| No-reload updates (fetch + history.pushState), works without JS | MUST | owner asked; HUSKY AJAX is fragile (`try_ajax` "not compatible for 100% of themes") |
| SEO-safe URLs: query-string URLs, core noindex/canonical, normalized order (301) | MUST | core law 16 owns robots; avoid duplicate URLs |
| `[product_filter id=N]` shortcode, usable in text widgets; template function | MUST | widget + shortcode are how HUSKY is placed |
| Simple admin builder: forms list + edit screen (items, order, view, logic, labels) | MUST | replaces Structure tab, front builder, smart designer |
| Term visuals (color, image) as typed term meta on the term edit screen | MUST | instead of colors inside a serialized option |
| Public MCP `catalog.filter_schema` / `catalog.filter` | MUST | owner's HUSKY MCP idea; system.json already lists `catalog.filter` |
| Results cache in the core object cache (tag `content`) | MUST | replaces `woof_query_cache` table; invalidated on any content change |
| Image swatches view, multi-select drop-down | SHOULD | used on demo (brand, season, collection) |
| Hierarchy: children collapsed under "+", chained drop-downs | SHOULD | used on demo (`locations`); needs tree from `terms.list` |
| Price as fixed ranges (radio / select with counts) | SHOULD | core `ranges` facet counts them directly |
| Featured toggle; string/bool meta as checkbox/select | SHOULD | small; covers `meta_filter` checkbox/select and ACF select/true_false |
| Ordering param (`order=price_asc…`) passed through | SHOULD | HUSKY `woof_search_options`; needs `meta.active_price_*` order |
| SKU inside the text field | SHOULD | `by_text` SKU option; needs core OR between search and meta (gap G6) |
| "Show more" after N terms, checked terms first, collapsible blocks | SHOULD | used on demo; CSS/JS only |
| Mobile: filter in an off-canvas panel behind a button | SHOULD | `[woof_mobile]`, slideout; CSS only |
| Form on a page redirecting to the shop archive (`target`) | SHOULD | HUSKY `redirect` attr; replaces `[woof_products]` loops on pages |
| SEO landing rules (title / H1 / description / text per indexable combination) | LATER | valuable, but needs request context in SEO hooks (gap G2) |
| Taxonomy terms as a range slider | LATER | demo only; rare |
| Variation-aware stock and attribute matching | LATER | needs variation meta queries (`ext/by_instock/index.php:170-260`) |
| Rating, author, stock quantity, backorder exclusion, date meta | LATER | rating needs reviews in the shop; others rare |
| Step-by-step wizard, sections/tabs, conditionals | LATER | presentation features on top of the same form |
| Saved searches, e-mail alerts for new matches, search statistics | LATER | need tables with retention, mail, consent; were the source of `high` findings |
| Quick search (instant search box) | LATER | separate concern; better as its own small plugin |
| Turbo mode (catalogue as JSON in the browser) | SKIP | core queries + object cache; exposes the whole catalogue |
| Front builder, smart designer, skins (iCheck, chosen, ion), templates tpl_1/essential | SKIP | admin builder + theme CSS variables |
| `woof_query_cache` / terms cache / price transient, cache cron | SKIP | core object cache with tags |
| Pretty `/swoof/…` paths | SKIP | query strings + whitelisted indexable combos are enough and safe |
| `[woof_products]`, `{tag}_woof` wrappers, WC shortcode hooks | SKIP | results come from the core archive |
| By text (old), import/export, ACF, WPML/Elementor/WPBakery/visibility hacks, Freemius, alerts | SKIP | legacy or covered by core (i18n, typed meta, MCP `form_get/save`) |

---

## 3. WP Rust mapping

### 3.1 plugin.json (sketch)

```json
{
  "id": "product-filter", "name": "Product filter", "version": "0.1.0", "wprust": ">=0.1.0 <0.2.0",
  "crate": "wprust-plugin-product-filter", "text_domain": "product-filter", "requires": ["shop"],
  "roles": ["hooks", "pipeline_stage", "tables", "meta_fields", "settings_page", "admin_page", "shortcode",
            "template_functions", "rest_endpoint", "mcp_tools"],
  "hooks": { "filters": ["query_spec"], "actions": ["post_saved", "post_deleted"] },
  "stages": [ { "pipeline": "request", "stage": "route" } ],
  "permissions": { "data": ["content", "settings"] },
  "capabilities": [ { "cap": "manage_product_filters", "roles": ["administrator", "shop_manager"] } ],
  "meta_fields": [
    { "object": "term", "key": "pf_color", "type": "string", "label": "Filter color (#rrggbb)" },
    { "object": "term", "key": "pf_image", "type": "int", "label": "Filter image (attachment)" }
  ],
  "assets": { "scripts": [ { "handle": "product-filter", "src": "assets/filter.js", "pages": ["archive", "taxonomy", "page"] } ],
              "styles":  [ { "handle": "product-filter", "src": "assets/filter.css", "pages": ["archive", "taxonomy", "page"] } ] }
}
```

Settings, settings_page, admin_pages, shortcodes, template_functions, rest, mcp_tools and tables are in
3.2-3.9. No `http`, no `mail`, no cron in the MUST scope.

### 3.2 Settings (group `product_filter`, typed)

| Key | Type | Default | Control |
|---|---|---|---|
| `autosubmit` | bool | true | checkbox — apply on every change; off = "Filter" button |
| `no_reload` | bool | true | checkbox — fetch + pushState instead of a page load |
| `show_count` | bool | true | checkbox |
| `dynamic_recount` | bool | true | checkbox — counts follow the current selection |
| `hide_empty` | bool | true | checkbox — hide terms with 0 |
| `checked_first` | bool | false | checkbox |
| `collapse_children` | bool | true | checkbox — children under "+" |
| `max_terms_shown` | int | 10 | number — "show more" after N (0 = all) |
| `results_selector` | string | `#primary` | text — container swapped by no-reload mode (theme convention) |
| `filter_button_text` / `reset_button_text` | string | "Filter" / "Reset" | text (translatable via .po when default) |
| `cache_ttl` | int | 600 | number — seconds for facet results in the object cache (≤ 86400, core limit) |
| `public_max_per_page` | int | 24 | number — cap for `catalog.filter` (≤ 50) |

`settings_page`: Settings → Product filter, capability `manage_product_filters`, one section.

### 3.3 Content and meta it relies on

Forms are stored in table `pf_forms` (3.9). A form = content type + ordered items; each item:

```json
{ "key": "pa_color", "source": "tax", "view": "color", "label": "Color", "logic": "or",
  "include_children": true, "exclude_terms": [], "max_shown": 0, "collapsed": false }
```

`source`: `tax` (any taxonomy of the content type) | `price` (money meta, default `active_price`, fallback
`price`) | `meta` (declared decimal/int/string/bool meta) | `stock` (`stock_status`) | `sale` (`on_sale`) |
`featured` | `search`. `view` per source: tax → `checkbox|radio|select|mselect|color|image|label|hierarchy`;
price/meta numeric → `slider|inputs|ranges`; string meta → `checkbox|select`; stock/sale/featured →
`toggle`; search → `text`. The admin validates that `key` exists in the registry (`app.reg` meta decls /
taxonomies via `knowledge` or `terms.list`) and does not clash with core params `s, currency, page, p,
cat, tag, preview` or `neutral_params`.

### 3.4 Stages and hooks

- `query_spec` filter: for the **main archive query** of the form's content type, read whitelisted
  params of the active form(s) and append `TaxFilter`/`MetaFilter`/`search`/`order` to the spec, plus
  the `FacetSpec`s the form needs. Requires core gap **G1** (request context in the hook args).
- `request.route` stage: normalize filter URLs (sorted params, sorted comma lists, drop empty and unknown
  values) and answer `301` to the normalized URL; drop invalid values silently (no 500 on junk input).
- `post_saved` / `post_deleted`: `cache_flush` of the plugin's facet keys (also covered by tag `content`).

### 3.5 REST

| Id | Method / path | Capability | Input | Output |
|---|---|---|---|---|
| `facets` | GET `/api/product-filter/facets` | public, `rate_limit` 120/min | `form` int ≥1; `params` object, `maxProperties` 20, string values `maxLength` 200; `base` (archive context: `{"taxonomy","term"}`, optional); `lang`; `currency` `^[A-Z]{3}$` | `{ total: int, items: array maxItems 30 of { key, view, label, min?, max?, values: array maxItems 200 of { value, label, count, selected, color?, image? } } }` — closed objects, no personal data |

Used by the JS to refresh counts without loading the page and, until core gap G2 is closed, to render
the form client-side. No route returns product HTML: results are the archive page itself.

### 3.6 MCP tools

| Tool | Scope | Readonly | Input / output |
|---|---|---|---|
| `catalog.filter_schema` | public (`catalog` channel) | yes | in: `form?`; out: filters (key, type, label, logic, values with counts, `maxItems` 200), price `min/max` + currency, orders, `max_per_page` |
| `catalog.filter` | public | yes | in: `filters` object (keys from the schema), `q`, `order`, `page`, `per_page` ≤ `public_max_per_page` (≤ 50), `currency`; out: `total`, `products` `maxItems` 50 of `{id, title, url, price, currency, in_stock, image}`, `facets` |
| `product_filter.forms_list` | executor | yes | forms with id, name, type, items count, shortcode |
| `product_filter.form_get` | executor | yes | one form (items as in 3.3) |
| `product_filter.form_save` | admin | no | create/update a form; same validation as the admin screen; returns id + warnings |
| `product_filter.form_delete` | admin | no | by id |
| `product_filter.preview` | executor | yes | form id + params → total + facets (what a visitor would see) |

`catalog.filter_schema` must be added to `mcp.public_channels.catalog.tools` in `system.json` (owner
decision). Product content read by agents is wrapped as untrusted data by the core.

### 3.7 Admin screens (wp-admin style)

- **Products → Filters** (`admin_pages`, parent `edit?post_type=product`, cap `manage_product_filters`):
  list table `widefat striped` (Name, Content type, Items, Shortcode, Modified) with Edit/Delete row actions
  and "Add New".
- **Edit filter** (same page, `action=edit&id=N`): `form-table` with Name, Content type; then the items
  table: one row per item — Order (number), Source/Key (select of taxonomies and declared meta of the
  type), View (select), Label, Logic (OR/AND/NOT IN), Show count, Collapsed, Max shown; "Add filter"
  select + button; Save / Delete. Plain POST with `_wpnonce` (admin JS from plugins is not in the draft,
  `skills/wprust-admin/SKILL.md`; drag-and-drop reorder is LATER). Shows the shortcode to copy.
- **Settings → Product filter**: `settings_page` from 3.2.
- **Term edit screens**: `pf_color` / `pf_image` appear as typed fields (`core/src/admin/terms.rs`).

### 3.8 Front: shortcodes, template functions, widget, assets

| Name | Kind | Attributes (schema) | Output |
|---|---|---|---|
| `product_filter` | shortcode | `id` int ≥1 (required); `target` string (path, `^/`, ≤200) — submit to another archive; `autosubmit` bool; `items` string (comma keys, ≤300) — subset | `html` |
| `product_filter_active` | shortcode | `id` int | `html` — selected chips + Reset |
| `product_filter(id, …)` | template function | same as shortcode | `{"html": …}` or data when `as_data=true` (theme renders its own markup) |
| `product_filter_count()` | template function | — | found count of the main query |

Widget = core text widget containing `[product_filter id=1]` (`core/src/admin/misc.rs:255-290`). Markup:
`<form method="get" class="pf-form" data-id="N">` with real inputs (works without JS: plain GET to the
archive), items in `<fieldset class="pf-item pf-item--{view}">`, counts in `<span class="pf-count">`.
Styling through CSS variables; no skins.

### 3.9 Tables and retention

| Table | Columns | Retention |
|---|---|---|
| `pf_forms` | `id` id; `name` varchar 64; `content_type` varchar 32; `items` json; `updated_at` datetime | none (configuration, a handful of rows; not accumulating) |
| (LATER) `pf_stats` | `id`; `form_id` int; `params_hash` char 32; `params` json; `created` datetime | `"90d"` |

No count-cache table: facet results live in the core object cache (`cache_set`, tags `content` and
`product-filter:facets`, TTL `cache_ttl`).

---

## 4. Specifics

### 4.1 Filter types → core QuerySpec

| Item | URL param | QuerySpec | Facet |
|---|---|---|---|
| tax, OR | `pa_color=red,blue` | `TaxFilter{taxonomy, terms:[slugs], op: In, include_children}` | `FacetSpec{kind: Tax, key}` |
| tax, AND | same | `op: And` | needs conjunctive facet (gap G4) |
| tax, NOT IN | same | `op: NotIn` | tax facet |
| price slider/inputs | `price=10-50` (visitor currency) | two `MetaFilter{key: active_price, op: Gte/Lte, value: {"amount","currency": base}}` | min/max (gap G3; workaround below) |
| price ranges | `price=10-50` | same | `FacetSpec{kind: Meta, key, ranges}` |
| meta range | `weight=1.5-3` | `MetaFilter{op: Between, value:[a,b]}` (open ends → Gte/Lte) | min/max or ranges |
| meta string/bool | `material=cotton,wool` | `MetaFilter{op: In}` | `FacetSpec{kind: Meta}` (GROUP BY value) |
| in stock | `stock=1` | `MetaFilter{stock_status Eq "instock"}` | count with/without (one `count_only` query) |
| on sale / featured | `sale=1` / `featured=1` | `MetaFilter{on_sale Eq true}` | same |
| text | `q=shirt` | `search` (title/content/excerpt, words AND, i18n aware: `core/src/query.rs:268-287`) | — |
| order | `order=price_asc` | `order: "meta.active_price_asc"` (`core/src/query.rs` `order_sql`) | — |

Unknown params, terms that do not exist and non-numeric bounds are ignored (never an error page).
Money filters must carry a currency (`core/src/query.rs:99`), so bounds are always sent as base-currency
`Money`.

### 4.2 Price and currency

Prices are stored in the base currency. The slider shows bounds in the visitor currency (`?currency=` /
cookie `bs_currency`, `core/src/currency.rs` `current`): min/max are taken in base and converted with
`currency.info` rates (rate × (1 + `rate_plus_percent`)), rounded outward to `price_step`. Submitted
bounds are converted back to base before building `MetaFilter`s. Known limitation: products with fixed
per-currency prices (currency-switcher plugin) are filtered by their base price. Workaround for min/max
until G3: two `host.query` calls with the same spec minus the price filters, `order: meta.active_price_asc`
/ `_desc`, `limit: 1`, `with_meta: ["active_price"]`.

### 4.3 No-reload updates and SEO-safe URLs

1. The form is a real GET form to the archive URL (or `target`), so everything works without JS and every
   state has a URL.
2. With JS (`no_reload`): on change, build the normalized URL, `fetch()` it, replace the element matching
   `results_selector` and every `.pf-form` with the same nodes from the response, `history.pushState`,
   restore on `popstate`, focus management for accessibility, loading state via a CSS class. If the
   selector is missing in the response, fall back to `location.assign` (no theme can break filtering).
3. Counts-only refresh (filter button mode): `GET /api/product-filter/facets` updates counts and the
   "N products" hint before the visitor presses Filter.
4. SEO: the core already sets `noindex, follow` + canonical to the unfiltered archive for any non-neutral
   query param unless the sorted key set is listed in `seo.indexable_filters`
   (`core/src/seo.rs:74-92`, `core/src/front.rs:472-479`; `s` and `currency` ignored). The plugin does not
   touch robots/canonical (the core strips them from plugin output). It adds: the 301 normalization (3.4),
   `rel="nofollow"` on filter links in the chips bar, and an admin hint listing the current
   `indexable_filters` with a warning when a form key is listed there.

### 4.4 Counts and hide empty

One `query::run` per page with the form's `FacetSpec`s gives disjunctive counts: each facet is counted
with all filters except its own (`where_except`, `core/src/query.rs:201`; tax facets `:399-416`, meta
facets `:417-480`). This matches HUSKY `multi`/`single` recount (`HUSKY/index.php:1758-1795`) in one
`GROUP BY` per facet instead of one query per term. The plugin merges facet buckets with the full term list
(`terms.list`) to keep term order/hierarchy and to show zero terms when `hide_empty` is off; with
`dynamic_recount` off it uses counts of the unfiltered archive (cached). Selected terms always stay visible
(count shown as the result count, as HUSKY does by returning 0 for in-query terms, `index.php:1733-1736`).
The archive's own term (category page) must stay fixed in every facet — gap G5.

### 4.5 Widget and shortcode

Owner places `[product_filter id=1]` in a text widget of the shop sidebar or in page content; themes can
call `{{ product_filter(id=1) }}`. Several forms per site (e.g. full form on `/shop`, color-only form on a
landing page with `target="/shop/"`). One form may be active per main query; if two forms on a page use
different keys, both are applied (params are just URL keys).

### 4.6 Simple admin builder

Replaces the Structure tab (drag list + per-taxonomy popups), front builder, smart designer and the 19
settings tabs with: one list screen, one edit screen (3.7), one settings page, term fields. Defaults are
chosen so that "Add filter → pick taxonomy → Save" gives a working checkbox filter with counts. MCP
`product_filter.form_save` lets an agent build a form from a sentence ("color swatches, sizes, price
slider, in stock").

### 4.7 Performance via core queries

- No custom index first: the core meta table already has `(meta_key, v_decimal)` / `(meta_key, v_int)` /
  `(meta_key, v_string)` indexes (CONSTITUTION 7.6) and term relations; facet cost = 1 count + 1 query per
  facet (+2 for price min/max).
- Facet results cached by `sha256(form id + normalized params + lang + currency)` in the object cache,
  tag `content` (flushed by the core on any content change) — replaces `woof_query_cache`.
- Filtered pages are not page-cached (`plugins/page-cache/src/lib.rs:19-21` skips any query string), so the
  object cache matters. Target: 10 000 products, 8 facets, uncached < 150 ms on MariaDB; cached < 10 ms.
- If a site outgrows this, LATER: a derived facet index table maintained on `post_saved`.

### 4.8 Public MCP

Same contract idea as HUSKY MCP (schema first, then search): `catalog.filter_schema` returns exactly the
items of the form (default: the form attached to the product archive), so an agent filters like a
visitor. Lists bounded (`maxItems`), `per_page` ≤ 50, core rate limits; output has no personal or
commercial-sensitive fields (no stock numbers, only `in_stock`).

### 4.9 Security notes

All inputs are schema-validated by the core; no `nopriv` writes exist in the MUST scope (saved queries,
alerts and statistics are LATER and will need capability + consent + retention). No SQL in the plugin.

### 4.10 Core gaps / requests

| # | Gap | Evidence | Request |
|---|---|---|---|
| G1 | Archive queries cannot be filtered by URL params: the main archive `QuerySpec` is built without request params and `query_spec` is fired with `args = null` | `core/src/front.rs:274-454`, `core/src/query.rs:354` | pass `{"main": true, "kind", "type", "term", "query": {…}}` as args of `query_spec` for the main archive query |
| G2 | Shortcodes and template functions get no request query/currency; shortcode HTML goes through the base sanitizer that drops `form`, `input`, `select` | `core/src/shortcodes.rs:269-275`, `core/src/themes.rs:452-465`, `core/src/security.rs:344-365` (forms allowed only in `sanitize_admin_html`, `:446-458`) | add `query` + `currency` to shortcode/template ctx; a front "form" sanitizer profile (`output: "form"`: form/input/select/option/label/button/fieldset + `data-pf-*`). Until then: placeholder `<div class="pf-form" data-id="N">` + client render from REST |
| G3 | No min/max aggregate for range sliders | `core/src/query.rs:394-480` (tax buckets, meta GROUP BY or ranges only) | `FacetSpec.stats: true` → `{min, max}` with `where_except` |
| G4 | Facets are always disjunctive; AND logic needs a conjunctive count | `core/src/query.rs:201-215` | `FacetSpec.conjunctive: true` (keep own filter) |
| G5 | The archive's context filter (category term) is excluded by `where_except` when a facet uses the same taxonomy | `core/src/front.rs:397-401`, `core/src/query.rs:201` | mark context filters `fixed` (never excepted) |
| G6 | No OR between `search` and a meta field (SKU in the text box) | `core/src/query.rs:268-287` | `QuerySpec.search_meta: ["sku"]` |
| G7 | Indexable filter pages get a canonical without their params; key-only whitelist also indexes multi-value combos (`red,blue`) | `core/src/front.rs:459-465`, `core/src/seo.rs:74-92` | self-canonical with normalized params when allowed; index only single-value params (HUSKY `index_deep`, `ext/url_request/classes/seo.php:138-148`); LATER: such URLs in the sitemap |
| G8 | Tax facet counts are not rolled up to parent terms | `core/src/query.rs:410` (direct `bs_term_rel` only) | optional `rollup: true` for hierarchical taxonomies |
| G9 | Assets are chosen by template only; a shortcode on any page cannot ask for its script | `core/src/assets.rs:12-14` | "enqueue on render" from shortcodes (or accept `pages: ["page"]`) |

Requests to the shop plugin: `active_price` + `on_sale` derived meta (see Assumptions); attribute terms
assigned to the parent product; `stock_status` maintained for variable products.

---

## 5. Staged build plan

| Stage | Work | Acceptance tests |
|---|---|---|
| 0. Core | G1, G2, G3, G5, G7 (G4, G6, G8, G9 when the matching SHOULD is built) | core tests: archive `query_spec` sees params; shortcode can output a form; stats facet returns min/max; category facet keeps the term; allowed combo has self-canonical |
| 1. Skeleton + URL → spec | `plugin.json`, `pf_forms`, form validation, param parser, `query_spec` filter, route-stage 301 normalizer | `/shop/?pa_color=red` lists only red products; `?pa_color=blue,red` and `?pa_color=red,blue` → one 301 target; junk params ignored, status 200; AND/NOT IN logic correct on fixtures |
| 2. Server-rendered form | shortcode + template fn, tax views (checkbox, radio, select, color, label), counts, hide empty, chips + reset, no-JS GET submit | form in a text widget renders on `/shop/` and `/product-category/x/`; counts equal a direct `query` count for 3 fixture combos; zero terms hidden/shown by setting; category page counts stay inside the category |
| 3. Price, meta, toggles, text | price slider/inputs with currency conversion, meta ranges, stock, sale, featured, search, order | UAH visitor: bound 400–2000 UAH filters by base equivalents (rate from `currency.info`); slider min/max follow other filters; `weight=1-3` uses `between`; `stock=1` excludes out of stock |
| 4. No-reload JS | fetch + swap + pushState + popstate, autosubmit/button modes, REST `facets` | Playwright: click color → URL changes, results swap, no full reload, back button restores; JS disabled → same results via GET; REST output validates against its schema, `maxItems` enforced |
| 5. Admin | Filters list/edit, settings page, term color/image fields | create a form via the screen and via MCP `form_save` → identical JSON; key clash with `s`/`currency` rejected; screen matches wp-admin look desktop + mobile |
| 6. MCP | `catalog.filter_schema`, `catalog.filter`, executor/admin tools | public channel without key returns schema and ≤ 50 products, no personal fields (core output check passes); closed channel answers "not available"; `form_save` refused for executor |
| 7. SEO + performance | indexable combos hint, nofollow chips, cache keys, `seo-audit` | filtered URL not in `indexable_filters` → `noindex, follow` + canonical to base; listed single-value combo → `index` + self-canonical; `wprust seo-audit` clean; 10k products / 8 facets < 150 ms uncached, second hit served from cache; cache flushed after a product price change |
| 8. SHOULD set | image/mselect views, hierarchy (collapse, chained selects), price ranges, string meta, SKU in text, show more, mobile panel, `target` | demo parity check against `127.0.0.1:8270/shop/` blocks list (section 1.4) except LATER items |

Each stage: plugin tests with `Host::mock` (parser, spec builder, normalizer, currency bounds), one live
test against a fixture catalogue (50 products, 3 attributes, 2 categories, prices in EUR, UAH enabled),
commit per stage.
