# Migration plan: FOX – Currency Switcher Professional for WooCommerce -> WP Rust

Source: wordpress.org `woocommerce-currency-switcher` 1.5.6 (`resources/wp-plugins/woocommerce-currency-switcher.zip`).
Map: `woocommerce-currency-switcher.map.json` (full, 0.7 MB) and `woocommerce-currency-switcher.summary.json`,
produced by `wp-reverse` 0.1.0. Every statement below cites the map section or `file:line` in the plugin.
Nothing was executed; the code was only parsed and read.

## 1. What the plugin is (from the map)

- Header (`meta.header`): requires WP 6.0, PHP 7.4, `Requires Plugins: woocommerce`, WC 6.0–11.2, text domain
  `woocommerce-currency-switcher` (1060 translation calls with this domain, `.po/.mo` for es_ES and ru_RU in `languages/`).
- Security summary (`summary.findings`): 6 high, 15 medium, 8 low, 11 info — details and verification in section 5.
- Size: 232 files, 72 PHP (21 115 lines), 38 JS, 28 CSS; 46 classes, 477 functions/methods, 31 closures; no parse errors.
- It registers 201 hooks (170 unique): 93 are WooCommerce hooks, 34 are AJAX hooks, the rest WordPress/other
  plugins; it defines 59 hooks of its own (`hooks.defined`, e.g. `woocs_raw_woocommerce_price`,
  `woocs_currency_data_manipulation`, `woocs_before_settings_update`).
- No post types, taxonomies, admin menu pages, Settings API, blocks or wp-cron calls. Its UI is a
  **WooCommerce settings tab** `woocs` (`woocommerce_settings_tabs_array` + `woocommerce_settings_tabs_woocs`
  -> `WOOCS::print_plugin_options`, classes/woocs.php:422-423) plus product/coupon/shipping/order panels
  (`admin.ui_hooks`).
- Core mechanism: price filters at priority 9999 on `woocommerce_product_get_price`, `raw_woocommerce_price`,
  variation price hooks, `woocommerce_currency`, `woocommerce_currency_symbol`, `woocommerce_price_format`,
  `woocommerce_package_rates`, `woocommerce_coupon_loaded` (classes/woocs.php:292-366, 4016), all resolving to
  methods of `WOOCS`.
- Detected integrations (`dependencies.detected_plugins`): WooCommerce (required), WooCommerce Subscriptions,
  SUMO Subscriptions hooks, Composite Products, WooPayments multi-currency (incompatibility notice,
  classes/woocs.php:6317), HPOS (`woocs_hpos.php`, `FeaturesUtil`).

### Entities and data

| Entity | Where it lives in WP | Map evidence |
|---|---|---|
| Currencies (name, rate, symbol, position, is_etalon, hide_cents, hide_on_front, rate_plus, decimals, separators, description, flag) | option `woocs` (serialized array) | `options.keys[woocs]` json; array built at classes/woocs.php:1683-1695 (`rate` stored with `floatval`) |
| Rate source + API key | options `woocs_currencies_aggregator`, `woocs_aggregator_key` | 16 providers in `classes/Rates/Aggregators/` (ECB, NBU `bank.gov.ua`, Privatbank, NBP, CBR, MNB, BNR, BNM, Fixer, Currencylayer, Open Exchange Rates, CurrencyAPI, Free converter, Cryptocompare, Yahoo, Pulseverity) — hosts in `external.hosts_in_strings` |
| Auto update period | `woocs_currencies_rate_auto_update` + own cron substitute `PN_WP_CRON_WOOCS` storing events in option `woocs_rates_wpcron` | classes/cron.php:14; run from requests via `woocs_wpcron_init` (classes/woocs.php:955-972); periods min1…month (classes/woocs.php:974-987) |
| Rate limits (floor/ceiling) | options `woocs_rate_floor`, `woocs_rate_ceiling` | classes/Rates/ExchangeRateLimiter.php:18-19 |
| Geo rules / GeoIP profiles | `woocs_geo_rules`, profiles option; `WC_Geolocation::geolocate_ip()` | classes/woocs.php:154, 1108-1111; classes/profiles.php |
| Visitor currency storage | `woocs_storage` = session / woo_session / woocs_session / memcached / redis / transient / cookie; server/port options | classes/storage.php:19-176 |
| Fixed prices per currency | post meta `_woocs_regular_price_{$code}`, `_woocs_sale_price_{$code}` | `meta_keys` (money by name; dynamic key) |
| Geo fixed prices | `_woocs_regular_price_geo`, `_woocs_sale_price_geo`, `_woocs_price_geo_countries` | `meta_keys` json (serialized arrays) |
| User-role prices | `_woocs_regular_price_user_role`, `_woocs_sale_price_user_role`, `_woocs_price_user_role_name` | `meta_keys` json |
| Fixed coupon amounts | `_woocs_amount_coupon_{$code}`, `_woocs_min_spend_coupon_{$code}`, `_woocs_max_spend_coupon_{$code}` | `meta_keys`; classes/fixed/fixed_coupon.php |
| Fixed shipping | flat-rate / free-shipping instance fields | classes/fixed/fixed_shipping.php:13 (`woocommerce_shipping_instance_form_fields_flat_rate`) |
| Payment gateways per currency | option `woocs_payments_rules`, `woocommerce_available_payment_gateways` -> `WOOCS::woocs_filter_gateways` | classes/woocs.php:158, 518 |
| Order currency data | order meta `_woocs_order_rate` (decimal), `_woocs_order_base_currency`, `_woocs_order_currency`, `_woocs_order_currency_changed_mannualy` (datetime), `woocs_order_stat_recalculated` (bool) | `meta_keys` (post + `wc_object`); order metaboxes classes/woocs.php:1244-1246 |
| Switch statistics | table `{prefix}woocs_statistic` (id int, currency varchar 8, country varchar 8, intime int) | `database.tables` (classes/statistic.php:327), option `woocs_collect_statistic` |
| Switcher designs ("smart designer") | options `woocs_sd`, `woocs_sd_{id}`, `woocs_sd_max` | classes/smart-designer.php |
| Rate alerts / admin promos | `woocs_alert`, `woocs_alert_notice`, `woocs_manage_rate_alert`, `{$slug}_dismiss_rate_alert` | classes/alert.php, classes/rate_alert.php |

### Public surface

- Shortcodes (`shortcodes`, classes/woocs.php:469-476): `woocs` (attr `sd`), `woocs_get_sign_rate` (`sign`),
  `woocs_converter`, `woocs_rates`, `woocs_show_current_currency` (`text`, `currency`, `flag`, `code`),
  `woocs_show_custom_price` (`value`, `decimals`, `currency`), `woocs_geo_hello`, `woocs_price` (`currency`, `id`, `sku`).
  `woocs_converter`/`woocs_rates`/`woocs_geo_hello` pass `$args` on to views — read their templates for attributes.
- Widgets (`widgets.classes`): `WOOCS_SELECTOR` (FOX Currency Switcher), `WOOCS_RATES`, `WOOCS_CONVERTER`.
- REST (`rest`): `GET woocs/v3/currency` (closure, permission `return true`), `GET woocs/v3/product-price/(?P<product_id>\d+)`
  and `POST woocs/v3/products-prices` (both `__return_true`), classes/woocs.php:545-610.
- AJAX (`ajax`): 27 actions; 7 also `nopriv`: `woocs_convert_currency`, `woocs_rates_current_currency`,
  `woocs_get_products_price_html`, `woocs_get_variation_products_price_html`, `woocs_get_custom_price_html`,
  `woocs_set_currency_ajax`, `woocs_get_composite_form_data`.
- Front assets (`assets.scripts` with entry hook `wp_enqueue_scripts`/`wp_head`): `woocommerce-currency-switcher`,
  `woocs_wselect`, `jquery.ddslick.min`, `chosen-drop-down`, `woocs-round_select`, `woocs-price-filter-frontend`,
  `woocs-real-active-filters`; 50 scripts and 23 styles in total.

## 2. What WP Rust already has (do not port)

Constitution 7.9 and `core/src/currency.rs`: currencies are a **core feature**. `system.json`
`currencies.base` + `currencies.list`; per-currency settings `rate` (decimal string), `symbol`, `position`,
`decimals`, `thousand_sep`, `decimal_sep`, `rounding`, `round_step`, `rate_plus_percent`, `auto_update`, `geo`
(countries), `description`; ECB rates fetch; the `Money` type; the price pipeline
`base -> rules -> currency_conversion -> rounding -> tax -> display`; the currencies admin page modelled on
WOOCS (appears with 2+ currencies); visitor currency from query/cookie (`currency::current`); MCP
`currencies.list` (executor) and `currencies.set` (admin).

This covers most of the `woocs` option, the ECB provider, rounding/decimals/separators, the percent form
of the "rate +" interest, geo default currency, the switch by `?currency=`, and the price/currency/symbol/format filters
(`woocommerce_product_get_price`, `raw_woocommerce_price`, `woocommerce_currency*`, `woocommerce_price_format`).

## 3. Mapping

| WOOCS element (map) | WP Rust | Kind |
|---|---|---|
| `woocs` currencies option | core `system.json` currencies + `CurrencySettings` | 1:1 (fields), data migration |
| `rate` as float (`floatval`, classes/woocs.php:1684) | decimal string rate | redesign (no floats) |
| `is_etalon` | `currencies.base` | 1:1 |
| `hide_cents`, `decimals`, `separators`, `position`, `symbol` | `decimals`, `thousand_sep`/`decimal_sep`, `position`, `symbol` | 1:1 |
| `rate_plus` | `rate_plus_percent` | redesign: WOOCS adds it as an absolute amount unless the value contains `%` (index.php:270-276); the core has only a percent field, so absolute values are converted to a percent of the current rate at migration (or the owner decides to add an absolute variant to the core) |
| `hide_on_front`, `flag`, `description` | plugin settings (`currency_flags` json) + core `description` | plugin |
| ECB provider | core ECB | core |
| other 15 providers | plugin rate sources (start with NBU `bank.gov.ua` and Privatbank: ECB publishes no UAH rate) | port selected |
| `woocs_currencies_rate_auto_update` + `PN_WP_CRON_WOOCS` | `cron` job `refresh_rates` with a cron expression (`0 * * * *` for hourly, `0 */12 * * *`, `0 3 * * *`…) | redesign (real scheduler) |
| `woocs_rate_floor` / `woocs_rate_ceiling` | typed settings `rate_floor`/`rate_ceiling` (json map code -> decimal) checked in the cron job | plugin |
| price filters at 9999 | core `currency_conversion` stage | core |
| fixed prices `_woocs_regular_price_{code}` / `_woocs_sale_price_{code}` | `meta_fields` on `product`: `fixed_prices` type `json` ({code: money string}) or one `money` field per enabled currency; plugin `price_stage` on `currency_conversion` that replaces the converted price | plugin (price_stage) |
| geo prices / country lists | `meta_fields` `geo_prices` (json, money values as strings) + same stage | plugin |
| user-role prices | `meta_fields` `role_prices` (json) + stage in `rules` | plugin |
| coupon fixed amounts, fixed shipping, payment rules per currency | need coupons, shipping methods and payment gateways in the shop plugin: `telegram-shop` has `product`/`shop_order` only | blocked until the shop has them; list as "not ported" |
| order meta `_woocs_order_rate`, `_woocs_order_base_currency`, `_woocs_order_currency` | `shop_order` meta `order_currency` (string), `order_rate` (decimal), `order_base_currency` (string); `order_total` is already `money` | shop plugin (or this plugin's `meta_fields` on `shop_order`) |
| order metabox (change order currency/rate, recalculate) | admin metabox on `shop_order` + MCP tool `currency.recalculate_order` (admin) | plugin |
| visitor storage (session/memcached/redis/transient/cookie) | core cookie/session + `cache_backend` | drop the switch |
| WC settings tab `woocs` + `settings_fields_arrays` (12 fields) | `settings_page` "Currency switcher" (sections: switcher view, rates, geo, fixed prices) | plugin |
| shortcodes (8) | `shortcodes` with attribute schemas: `currency_switcher` {design:int}, `currency_rates`, `currency_converter`, `current_currency` {text,currency,flag:bool,code:bool}, `custom_price` {value:decimal, decimals:int, currency:string}, `product_price` {id:int, sku:string, currency:string}, `currency_sign_rate` {sign:string}, `geo_hello` | 1:1 by function, new names, old names as aliases if the owner wants |
| widgets (3) | `template_functions` `currency_switcher()`, `currency_rates()`, `currency_converter()` + the shortcodes in text widgets | redesign |
| smart designer (`woocs_sd*`) | settings `designs` (json) edited on the plugin admin page | plugin (later) |
| side "auto switcher" (`woocs_auto_switcher_*` options, views/auto_switcher/*) | template function + plugin assets | plugin |
| statistics table `woocs_statistic` | declared `tables`: `switch_stats` (id id, currency {char:3}, country {char:2}, created datetime) + `retention` `"365d"` | 1:1, typed |
| REST `woocs/v3/*` | `rest`: `GET /api/currency/list` (public, output schema without personal data), `GET /api/currency/price/{id}`, `POST /api/currency/prices` (public, `rate_limit`, `maxItems` on ids) | 1:1, with schemas |
| AJAX nopriv price/convert/rates/set_currency | `routes` (public, rate-limited, input schemas) or rendering server-side by the stage; `set_currency` = core `?currency=` + cookie | redesign |
| admin AJAX (`woocs_get_rate`, `woocs_add_currencies`, `woocs_save_etalon`, `woocs_sd_*`, profiles, order recalculation) | admin page actions (capability `manage_currencies`) and MCP tools | redesign |
| analytics/report conversions (classes/analytics.php, reports.php, dashboard_stat.php) | none in the draft (no WC analytics tables) | not ported |
| HPOS, Subscriptions, SUMO, Composite, PDF invoices compatibility | none | drop |
| alerts, promos, Freemius hook (index.php) | — | drop |
| `wp_remote_get` / `SoapClient` (MNB) | core HTTP client; `permissions.http` = hosts of the ported providers | 1:1 (SOAP -> REST/XML endpoint or drop MNB) |
| translations | `text_domain` `currency-switcher` + converted `.po/.mo` (uk/en/ru per owner) | 1:1 |

## 4. plugin.json sketch

```json
{
  "id": "currency-switcher",
  "name": "Currency switcher",
  "version": "0.1.0",
  "wprust": ">=0.1.0 <0.2.0",
  "crate": "wprust-plugin-currency-switcher",
  "text_domain": "currency-switcher",
  "requires": ["telegram-shop"],
  "roles": ["price_stage", "meta_fields", "settings_page", "admin_page", "shortcode", "template_functions",
            "rest_endpoint", "routes", "cron_job", "tables", "mcp_tools"],
  "stages": [ { "pipeline": "price", "stage": "currency_conversion" }, { "pipeline": "price", "stage": "rules" } ],
  "permissions": { "http": ["bank.gov.ua", "api.privatbank.ua"], "data": ["content", "orders", "settings"], "mail": true },
  "meta_fields": [
    { "object": "product", "key": "fixed_prices", "type": "json", "label": "Fixed prices per currency" },
    { "object": "product", "key": "geo_prices", "type": "json", "label": "Prices by country" },
    { "object": "product", "key": "role_prices", "type": "json", "label": "Prices by user role" },
    { "object": "shop_order", "key": "order_currency", "type": "string", "indexed": true },
    { "object": "shop_order", "key": "order_rate", "type": "decimal" },
    { "object": "shop_order", "key": "order_base_currency", "type": "string" }
  ],
  "settings": [
    { "group": "currency_switcher", "key": "rate_source", "type": "string", "default": "ecb", "control": "select",
      "choices": { "ecb": "ECB (core)", "nbu": "National Bank of Ukraine", "privatbank": "Privatbank" } },
    { "group": "currency_switcher", "key": "rate_source_api_key", "type": "string", "secret": true, "control": "password" },
    { "group": "currency_switcher", "key": "auto_update", "type": "string", "default": "0 * * * *", "control": "text" },
    { "group": "currency_switcher", "key": "rate_floor", "type": "json", "default": {} },
    { "group": "currency_switcher", "key": "rate_ceiling", "type": "json", "default": {} },
    { "group": "currency_switcher", "key": "fixed_prices_enabled", "type": "bool", "default": false, "control": "checkbox" },
    { "group": "currency_switcher", "key": "geo_prices_enabled", "type": "bool", "default": false, "control": "checkbox" },
    { "group": "currency_switcher", "key": "role_prices_enabled", "type": "bool", "default": false, "control": "checkbox" },
    { "group": "currency_switcher", "key": "show_flags", "type": "bool", "default": true, "control": "checkbox" },
    { "group": "currency_switcher", "key": "switcher_view", "type": "string", "default": "dropdown", "control": "select" },
    { "group": "currency_switcher", "key": "approximate_price", "type": "bool", "default": false, "control": "checkbox" },
    { "group": "currency_switcher", "key": "collect_statistics", "type": "bool", "default": false, "control": "checkbox" },
    { "group": "currency_switcher", "key": "currency_flags", "type": "json", "default": {} }
  ],
  "settings_page": { "id": "currency-switcher", "title": "Currency switcher", "parent": "options-general",
    "capability": "manage_currencies", "sections": [
      { "id": "rates", "title": "Rates", "fields": ["currency_switcher.rate_source", "currency_switcher.rate_source_api_key", "currency_switcher.auto_update", "currency_switcher.rate_floor", "currency_switcher.rate_ceiling"] },
      { "id": "prices", "title": "Fixed prices", "fields": ["currency_switcher.fixed_prices_enabled", "currency_switcher.geo_prices_enabled", "currency_switcher.role_prices_enabled"] },
      { "id": "view", "title": "Switcher", "fields": ["currency_switcher.switcher_view", "currency_switcher.show_flags", "currency_switcher.currency_flags", "currency_switcher.approximate_price", "currency_switcher.collect_statistics"] } ] },
  "shortcodes": [
    { "name": "currency_switcher", "attributes": { "type": "object", "additionalProperties": false, "properties": { "view": { "enum": ["dropdown", "flags", "links"] } } }, "output": "html" },
    { "name": "product_price", "attributes": { "type": "object", "additionalProperties": false, "properties": { "id": { "type": "integer", "minimum": 1 }, "sku": { "type": "string", "maxLength": 100 }, "currency": { "type": "string", "pattern": "^[A-Z]{3}$" } } }, "output": "html" },
    { "name": "custom_price", "attributes": { "type": "object", "additionalProperties": false, "required": ["value"], "properties": { "value": { "type": "string", "pattern": "^[0-9]+(\\.[0-9]+)?$" }, "decimals": { "type": "integer", "minimum": 0, "maximum": 8 }, "currency": { "type": "string", "pattern": "^[A-Z]{3}$" } } }, "output": "html" },
    { "name": "current_currency", "attributes": { "type": "object", "additionalProperties": false, "properties": { "text": { "type": "string", "maxLength": 200 }, "flag": { "type": "boolean" }, "code": { "type": "boolean" } } }, "output": "html" },
    { "name": "currency_rates", "output": "html" },
    { "name": "currency_converter", "output": "html" }
  ],
  "template_functions": ["currency_switcher", "currency_rates", "currency_converter"],
  "rest": [
    { "id": "prices", "method": "POST", "path": "/api/currency/prices", "capability": "public", "rate_limit": 60,
      "input": { "type": "object", "additionalProperties": false, "required": ["ids"], "properties": {
        "ids": { "type": "array", "maxItems": 50, "items": { "type": "integer", "minimum": 1 } },
        "currency": { "type": "string", "pattern": "^[A-Z]{3}$" } } },
      "output": { "type": "object", "additionalProperties": false, "properties": { "prices": { "type": "array", "maxItems": 50,
        "items": { "type": "object", "additionalProperties": false, "properties": {
          "id": { "type": "integer" }, "price": { "type": "string" }, "currency": { "type": "string" } } } } } } }
  ],
  "cron": [ { "id": "refresh_rates", "schedule": "0 * * * *", "retries": 2 } ],
  "tables": [ { "name": "switch_stats", "columns": [
      { "name": "id", "type": "id" }, { "name": "currency", "type": { "char": 3 } },
      { "name": "country", "type": { "char": 2 }, "nullable": true }, { "name": "created", "type": "datetime" } ],
    "primary_key": ["id"], "indexes": [ { "name": "currency_created", "columns": ["currency", "created"] } ] } ],
  "retention": { "switch_stats": "365d" },
  "mcp_tools": [
    { "name": "currency.rates_refresh", "scope": "admin", "description": "Fetch rates from the configured source now." },
    { "name": "currency.fixed_price_set", "scope": "admin", "description": "Set a fixed price of a product in a currency." },
    { "name": "currency.recalculate_order", "scope": "admin", "description": "Recalculate an order in another currency/rate." },
    { "name": "currency.stats", "scope": "executor", "readonly": true, "description": "Currency switches by currency/country and period." }
  ],
  "assets": { "scripts": [ { "handle": "currency-switcher", "src": "assets/js/switcher.js" } ],
              "styles":  [ { "handle": "currency-switcher", "src": "assets/css/switcher.css" } ] }
}
```

(Sketch only: schemas of the other REST entries, admin pages and MCP tools are written in the
implementation; capability `manage_currencies` is added to `roles.json` by the plugin.)

## 5. Security findings from the map (verified in the code)

| Severity | Finding | Evidence |
|---|---|---|
| high | `wp_ajax_woocs_dismiss_alert_` writes option `woocs_alert` with key `$_POST['alert']`, no nonce, no capability: any logged-in user can write keys into that option | classes/alert.php:62, 70-79 |
| high | `wp_ajax_woocs_manage_alert` updates `woocs_manage_rate_alert` from `$_REQUEST['value']`, no nonce, no capability | classes/rate_alert.php:12, 95-104 |
| high | `{$slug}_dismiss_rate_alert` / `{$slug}_later_rate_alert` AJAX write options without nonce/capability | classes/woocs.php:6039, 6046 |
| medium | `woocs_update_profiles_data` / `woocs_delete_profiles_data`: nonce checked, **no capability** check | classes/woocs.php:5984-5988, 5903-5906 |
| medium | `woocs_all_order_ids` returns all order IDs to any logged-in user (no nonce, no capability) | classes/woocs.php:414, 5717-5732 |
| medium | `woocs_stat_redraw` returns switch statistics to any logged-in user (no nonce, no capability) | classes/statistic.php:60-75 |
| info/medium | 7 `nopriv` AJAX actions without nonces read `$_REQUEST`/`$_COOKIE` (price HTML, conversion, rates, set currency); `woocs_set_currency_ajax` also inserts a statistics row per call when statistics are on (table growth by anonymous requests) | `ajax`, classes/woocs.php:5843-5858, classes/statistic.php:83 |
| info | 3 public REST routes (`return true` / `__return_true`); `/currency` returns the whole currencies array | classes/woocs.php:545-610 |
| low | `prepare()` with `IN("{$order_status}")` built from a filterable list (`woocommerce_reports_order_statuses`) — not request input, but not placeholders | classes/reports.php:58-63 |
| low | `{$this->table}` interpolated SQL incl. `CREATE/ALTER TABLE` via `$wpdb->query` (table name from a class property, not input) | classes/statistic.php:241-345 |
| info | `extract()` on internal arrays (9 places), currency rates stored as floats | `security.dangerous`, classes/woocs.php:1684 |
| review | `input_to_write_without_nonce` (7, severity low): `WOOCS::save_post` and the product/coupon save handlers (`WOOCS_FIXED_PRICE`, `WOOCS_FIXED_USER_ROLE`, `WOOCS_FIXED_COUPON`) run inside the WP/WC save flow, whose form nonce WordPress checks; `WOOCS::__construct`, `WOOCS::init`, `WOOCS::rate_auto_update` read `$_GET`/`$_REQUEST` and call `update_option` — not yet read line by line, to check before any report to the plugin author | `security.findings` |

No `eval`, `base64_decode`, shell calls or obfuscation were found (`security.dangerous` holds only `extract`).

In the port these classes of problem cannot exist: routes declare capability and input schema, writes
require auth + the core CSRF check, public outputs have output schemas without personal data, there is no SQL.

## 6. What maps 1:1, what is redesigned, what is dropped

**1:1** — currency settings fields (into core), REST price endpoints (with schemas), statistics table,
shortcode functions (current currency, custom price, product price, rates, converter), translations,
fixed/geo/role prices as typed product meta read by a price stage, order currency/rate meta.

**Redesign** — float rates -> decimal; serialized options -> typed settings/json; own cron substitute ->
core cron with expressions; visitor storage switch (session/memcached/redis/transient/cookie) -> core
cookie + cache backend; admin AJAX -> admin page actions/MCP tools; widgets -> template functions;
WC settings tab -> `settings_page`; 9999-priority price filters -> `currency_conversion` stage; rate
providers -> plugin sources behind the core HTTP allowlist (MNB SOAP endpoint needs a non-SOAP source or is dropped).

**Not ported / blocked** — fixed coupon amounts, fixed shipping, payment gateways per currency (the shop
plugin has no coupons, shipping methods or gateways yet); WC analytics/report conversions; Subscriptions,
SUMO, Composite, HPOS, PDF-invoice, PayPal currency-list compatibility code; alerts/promos; smart designer
UI (later, as settings `designs`); Freemius bootstrap.

## 7. Effort estimate (agent work, draft quality, with tests)

| Part | Estimate |
|---|---|
| Plugin skeleton, plugin.json, settings page, translations | 0.5 day |
| Rate sources (NBU, Privatbank; floor/ceiling; cron job; MCP refresh) | 1 day |
| Fixed / geo / role prices: meta fields, admin fields on product, price stage | 1.5 days |
| Switcher UI: shortcodes, template functions, assets, side switcher | 1.5 days |
| Order currency/rate meta + order metabox + recalculation tool | 1 day |
| REST routes + public routes for AJAX price refresh (schemas, rate limits) | 0.5 day |
| Statistics table + admin chart + retention | 0.5 day |
| Data migration from a WOOCS site (option `woocs`, `_woocs_*` meta, statistic rows) | 1 day |
| Tests (unit with mock host, live price pipeline check against the reference WP) | 1.5 days |
| **Total** | **≈ 9 agent-days**; coupons/shipping/gateways add ≈ 2 days once the shop plugin has them |

The estimate is lower than the size of the plugin (21k PHP lines) because currencies, ECB rates,
conversion, rounding and formatting are already in the WP Rust core.
