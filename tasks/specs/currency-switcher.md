# Spec: `currency-switcher` plugin for WP Rust (simplified FOX)

Status: draft spec for the owner to trim. Source: the owner's FOX – Currency Switcher Professional for
WooCommerce **2.5.6** (`resources/owner-plugins/woocommerce-currency-switcher`, `index.php` header).
Analyzer run: `wp-reverse --skip-vendor` on that folder (216 PHP files / 79 299 lines including the bundled
`freemius/`; 8 shortcodes, 3 widgets, 3 REST routes, 28 AJAX actions of which 6 `nopriv`, 2 custom tables,
findings high 5 / medium 16). The older map `skills/wp-reverse/examples/woocommerce-currency-switcher.migration-plan.md`
(FOX 1.5.6) is reused below; differences in 2.5.6 are called out.
All file references without a prefix are relative to the FOX folder.

### Assumptions

- A future WooCommerce-like WP Rust plugin `shop` exists; this plugin `requires: ["shop"]`.
- Shop model: content types `product` (public) and `product_variation` (not public, `parent_id` = product);
  taxonomies `product_cat` (hierarchical), `product_tag`, attribute taxonomies `pa_<slug>`; typed product meta
  `price`, `sale_price` (money), `sku` (string, indexed), `manage_stock` (bool), `stock` (int, indexed),
  `stock_status` (string, indexed), `weight`/`length`/`width`/`height` (decimal), `featured` (bool),
  `sale_from`/`sale_to` (datetime); orders `shop_order` with `order_total` (money) and `order_currency`.
  Today only `plugins/telegram-shop` exists (`product`, `shop_order`, `price`/`sale_price`/`sku`/`manage_stock`/`stock`, `product_cat`).
- The live site `system.json` already runs two currencies: `{"base":"EUR","list":["EUR","UAH"]}` and
  `security.http_allowlist` = `api.telegram.org`, `www.ecb.europa.eu`. UAH is exactly the case the ECB does not cover.

---

## 1. What FOX does today

### 1.1 Feature inventory (code)

| Area | What it does | Where |
|---|---|---|
| Currency list | Option `woocs`: per currency `name, rate (float), symbol, position, is_etalon, hide_cents, hide_on_front, rate_plus, decimals, separators, description, flag`; saved from the settings tab | classes/woocs.php:1683-1704; 1777 (`get_currencies`) |
| World currency catalogue | 1 705-line table of currencies with symbols/flags for "add currency" | classes/world_currencies.php |
| Rate + interest | `rate_plus` is **absolute** (`0.15`) unless it contains `%` (`20%` = percent of the rate), applied through filter `woocs_currency_data_manipulation` | index.php:265-285 |
| Rate floor / ceiling | Per-currency min/max rate; a fetched rate is clamped (new in 2.x, not in the 1.5.6 plan as a class) | classes/Rates/ExchangeRateLimiter.php:18-60 |
| Rate sources | 15 provider classes: ECB, NBU (`Natbank`), Privatbank, NBP (`Bank_polski`), BNM, BNR (`Ron`), MNB (SOAP), CBR (`Rf`), Fixer, Currencylayer, Open Exchange Rates, CurrencyAPI, Cryptocompare, Yahoo, Pulseverity. The settings select offers 14 (Pulseverity is not referenced from `woocs.php` or the options view: dead file) | classes/Rates/Aggregators/*.php; select in views/plugin_options_2.php |
| NBU source | `GET https://bank.gov.ua/NBUStatService/v1/statdirectory/exchange?json`, list of `{cc, rate}` = UAH per 1 unit; cross rates through the base | classes/Rates/Aggregators/NatbankRateProvider.php:19-70 |
| Privatbank source | `GET https://api.privatbank.ua/p24api/pubinfo?json&exchange&coursid=5`, uses the `sale` price of `{ccy, base_ccy:UAH}` rows (only a few currencies) | classes/Rates/Aggregators/PrivatbankRateProvider.php:38-90 |
| Auto update | Period select `no, hourly, twicedaily, daily, week, month, hourly2, min45, min30, min15, min5, min1` run by an own pseudo-cron on visitor requests (`PN_WP_CRON_WOOCS`); optional e-mail with new rates through PHP `mail()` | views/plugin_options_2.php:619-631; classes/cron.php; classes/woocs.php:1048-1103 |
| No-cents currencies | `JPY, TWD` + option `woocs_no_cents` list: converted prices without cents | classes/woocs.php:38, 1025-1044 |
| Visitor currency | `?currency=XXX` (also `woocommerce-currency-switcher` request field) stored in a storage backend; private (hidden) currencies cannot be switched to; every switch is counted in statistics | classes/woocs.php:236-280 |
| Storage | `session`, `woocs_session` (own DB session), `transient` keyed by IP (X-Real-IP / X-Forwarded-For / CF-Connecting-IP), redis/memcached server+port options | classes/storage.php:15-60; classes/woocs.php:64 |
| Welcome currency | Currency forced on the first unique visit | classes/woocs.php:229-234, 2414 |
| GeoIP | `WC_Geolocation::geolocate_ip()`; on the first unique visit the currency mapped to the country by `woocs_geo_rules` is set; named country groups ("profiles") help fill the rules | classes/woocs.php:1106-1143; classes/profiles.php |
| Pay in selected currency | `woocs_is_multiple_allowed`: yes = checkout in the chosen currency; no = prices shown converted, checkout reset to base (`reset_currency` on checkout AJAX) | classes/woocs.php:253-262, 283-290, 1412-1430 |
| Force pay by GeoIP | With fixed prices: the order is forced into the visitor's geo currency | classes/woocs.php:29, 863-866, 2434 |
| Approximate prices | "≈ amount" in the visitor's geo currency next to base prices / cart total | classes/woocs.php:871, 3559 |
| Price info | Tooltip list of the price in all currencies | classes/woocs.php:3351 |
| Fixed prices per currency | Product + variation fields `_woocs_regular_price_{CODE}`, `_woocs_sale_price_{CODE}` (`-1` = empty), used instead of conversion | classes/fixed/fixed_price.php:66-145, 170-252; classes/fixed/fixed_amount.php:23-45 |
| Fixed geo prices | `_woocs_regular_price_geo`, `_woocs_sale_price_geo`, `_woocs_price_geo_countries` (serialized arrays): price by country | classes/fixed/fixed_price.php:108-168 |
| Fixed role prices | `_woocs_*_price_user_role` (serialized) | classes/fixed/fixed_user_role.php |
| Fixed coupons / shipping | coupon amount/min/max per currency; flat-rate and free-shipping thresholds per currency | classes/fixed/fixed_coupon.php; fixed_shipping.php:13; fixed_shipping_free.php |
| Payment rules | Option `woocs_payments_rules` gateway → currencies, filter on `woocommerce_available_payment_gateways` (allow or deny list) | classes/woocs.php:518, 1640-1652, 5728-5745 |
| Order data | Order meta `_woocs_order_rate`, `_woocs_order_base_currency`, `_woocs_order_currency`, `_woocs_order_currency_changed_mannualy`; order metabox "FOX Order Info"; AJAX recalculation of one/all orders | classes/woocs.php:412, 1244-1246; views/woocs_order_metabox.php |
| Shortcodes | `woocs` (switcher, attr `sd`, `style`), `woocs_get_sign_rate`, `woocs_converter`, `woocs_rates`, `woocs_show_current_currency` (text, currency, flag, code), `woocs_show_custom_price` (value, decimals, currency), `woocs_geo_hello`, `woocs_price` (id, sku, currency) | classes/woocs.php:469-476, 2479-2520, 2637 |
| Widgets | `WOOCS_SELECTOR`, `WOOCS_RATES`, `WOOCS_CONVERTER` | classes/woocs.php:1185-1187; classes/widgets/*.php |
| Switcher looks | `no` (plain select), `style-1..3`, `flags`, `ddslick`, `chosen`, `wselect` + "smart designer" (stored designs `woocs_sd*`, 4 AJAX actions) | views/plugin_options_2.php:314-323; classes/smart-designer.php:9-40 |
| Side switcher | Fixed side panel (`classic_blocks`, `roll_blocks`, `round_select`), show/hide per page, label placeholders `__CODE__ __SIGN__ __DESCR__` | classes/auto_switcher.php:25-151; views/auto_switcher/*.php |
| Cached shop mode | `woocs_shop_is_cached`: prices re-rendered by AJAX (`woocs_get_products_price_html` nopriv) after a cached page loads; price HTML wrapped in `span.woocs_price_code` | classes/woocs.php:76, 3246; AJAX list in the map |
| REST | `GET woocs/v3/currency` (whole currency array), `GET woocs/v3/product-price/{id}`, `POST woocs/v3/products-prices`, all public | classes/woocs.php:545-610 |
| Statistics | Table `{prefix}woocs_statistic (id, currency, country, intime)`, row per switch, admin graph | classes/statistic.php:83, 117, 323-345 |
| Reports/analytics | WC Analytics/report conversion of order totals | classes/analytics.php, reports.php, dashboard_stat.php |
| Integrations | Real price filter / active filters scripts for HUSKY; Subscriptions, SUMO, Composite, HPOS, PayPal currency list | classes/woocs.php:1353-1357; classes/compatibility; classes/woocs_hpos.php |
| Admin UI | WC settings tab `woocs` with tabs Currencies, Options, Advanced, Payments, GeoIP, Statistic, Side, Help | views/plugin_options_2.php:221-299 |
| Promo/alerts | rate alerts, dismiss notices, Freemius | classes/alert.php, rate_alert.php, freemius/ |

Security notes inherited from the 1.5.6 plan (section 5 there) still apply in kind: admin AJAX without
capability checks, public price/convert/set-currency AJAX without nonces, public REST returning the whole
currency array. The WP Rust port removes these classes of issue by construction (declared capability +
schemas, CSRF in the core, closed outputs).

### 1.2 What the demo site actually uses (http://127.0.0.1:8270, read-only GET)

From the settings tab `wp-admin/admin.php?page=wc-settings&tab=woocs` (form values) and front pages:

- Currencies: **USD** (base, rate 1, symbol `$`, position right, 2 decimals) and **EUR** (rate `0.9510999917984`,
  `€` left with space). `rate_plus`, floor and ceiling empty. Flags set (uploaded PNGs).
- Rate source `yahoo`, auto update **no** (rates are effectively static). Storage `woocs_session`. Welcome currency USD.
- `woocs_is_multiple_allowed` = Yes (pay in the selected currency); `woocs_drop_down_view` = `no` (plain select);
  `woocs_show_flags` = 1; `woocs_shop_is_cached` = 1; `woocs_show_approximate_amount` = 1 but geo rules are
  empty (so it never triggers); `woocs_is_fixed_enabled` = 1.
- Off: GeoIP manipulation, geo rules (USD/EUR lists empty), payment rules, fixed coupons/shipping/user roles,
  statistics, side switcher, schema in current currency.
- Fixed prices: the product editor shows the fields, but the 5 sampled products (ids 15, 1769, 1770, 1780,
  1791) have none filled.
- Front: no switcher markup on `/`, `/shop/`, `/ajax-products-filter`, `/filter-front-builder-demo`; FOX is visible
  only as `span.woocs_price_code` wrappers (12 on `/shop/`), the JS globals (`woocs_current_currency`,
  `woocs_array_no_cents`, …) and the HUSKY integration scripts `real-price-filter-frontend.js` and
  `real-active-filters.js`.

Conclusion: in daily use FOX = a currency list + rates + "show and charge in the visitor's currency" +
a switcher + (on shops that need it) fixed prices. Most tabs are switched off. The demo also shows that
the price filter must work in the visitor's currency (see product-filter spec).

---

## 2. Simplified WP Rust version

The core already has (do **not** duplicate): currency list and base in `system.json`; `CurrencySettings`
with rate, symbol, position, decimals, separators, rounding, round_step, `rate_plus_percent`, auto_update,
geo, description, updated (core/src/currency.rs:11-43); ECB fetch (currency.rs:200-240) as cron job
`core.currency_rates` every 6 h (core/src/cron.rs:86-87); the Currencies admin screen with add/refresh and all
those fields (core/src/admin/settings.rs:33-71, 291); the price pipeline with `currency_conversion` and
`rounding` (core/src/pipelines.rs); visitor currency from `?currency=` or cookie `bs_currency`, only if the rate was
really set (`rate_ready`, currency.rs:172-189; front.rs:259); template functions `money()` and `price()`
(core/src/themes.rs:336-362); MCP `currencies.list` (executor) and `currencies.set` (admin) (core/src/mcp.rs:105-106);
SEO treats `currency` as a neutral parameter (core/src/seo.rs:79).

| Feature | Level | Reason |
|---|---|---|
| Front switcher (shortcode + template function, dropdown / links / flags), persists choice in `bs_currency` | MUST | The only visible part of the plugin; core reads the cookie but nothing sets it |
| Hide a currency from the switcher (FOX `hide_on_front`) | SHOULD | Cheap; useful for "charge-only" currencies |
| Rate sources NBU and Privatbank per currency, next to core ECB | MUST | ECB has no UAH; the live site already lists UAH |
| Scheduled refresh + "fetch now" (admin + MCP) with a dry-run preview | MUST | Rates are useless without updates; real scheduler replaces FOX pseudo-cron |
| Rate floor/ceiling and "max jump %" guard (reject, keep old rate, notify) | SHOULD | Protects against a bad API answer; FOX has floor/ceiling only |
| Rate log table (fetches, accepted/rejected) | SHOULD | Answers "why did prices change" for the owner and agents; FOX keeps no history |
| Other FOX sources (NBP, BNM, BNR, CBR, Fixer, OXR, Currencylayer, CurrencyAPI, Cryptocompare) | LATER | One trait, add on demand; key-based ones need secrets |
| Yahoo, MNB (SOAP), Pulseverity | SKIP | Unofficial/SOAP/dead code |
| Rate+ absolute **or** percent | MUST (core) | FOX semantics `0.15` vs `20%` (index.php:265-285); core has percent only → core change, plugin adds nothing |
| Psychological price endings per currency (e.g. UAH → …9, EUR → .99) | MUST | Owner request; FOX only has "no cents"; fits the `rounding` stage |
| No-cents list | SKIP | Covered by core `decimals = 0` / `round_step` per currency |
| Fixed prices per currency per product and variation | MUST | Main pro feature for shops with real local price lists |
| Auto-detect on first visit: browser language | MUST | Owner request; client-side, no core change |
| Auto-detect on first visit: GeoIP country | MUST (needs core) | Core stores `geo` but never resolves a country (see 3.10) |
| Welcome currency (forced first-visit currency) | SKIP | = base currency, or geo/browser detection |
| Approximate price "≈ 1 234 ₴" when checkout is in base | LATER | Only matters if the shop charges in base only |
| "Charge in base only" mode (FOX multiple allowed = no) | LATER (shop) | Checkout belongs to `shop`; it reads `order_currency` rules |
| Order stores currency, rate and base currency | MUST (shop) | Needed for refunds/reports; declared here only if `shop` lacks it |
| Order recalculation to another currency | SKIP | Rare, risky; an agent can do it with an explicit admin tool later |
| Payment gateways per currency | LATER | Needs shop gateways |
| Fixed coupon amounts, shipping per currency | LATER | Needs shop coupons/shipping |
| Fixed prices by country (geo prices) | LATER | Needs country in `PriceContext` (core) |
| Prices by user role | SKIP | Belongs to a discount/pricing plugin on the `rules` stage |
| Smart designer, 7 dropdown skins, chosen/ddslick/wselect libs | SKIP | Three views + CSS variables are enough; themes restyle |
| Side (fixed) switcher | LATER | Theme can place the shortcode in a widget area |
| Shortcodes current currency, custom amount, product price | SHOULD | Small, used in content |
| Rates table and converter shortcodes/widgets | LATER | Rarely used; demo does not use them |
| Geo hello shortcode | SKIP | Gimmick |
| Statistics of switches (table + chart) | LATER | Off on the demo; 365 d retention when added |
| Cached-shop mode: public price endpoint for cached pages | SHOULD | Needed only if page-cache keeps serving base-currency pages (gap G6) |
| Storage backends (session/transient/redis/memcached) | SKIP | Core cookie + cache backend |
| Schema.org price in the current currency | SKIP | Core JSON-LD stays in base currency (SEO stable) |
| Reports/analytics conversion, HPOS, Subscriptions, SUMO, Composite, PayPal list, alerts, Freemius | SKIP | WordPress/WooCommerce workarounds |
| Import from a FOX site (`woocs` option, `_woocs_*` meta) | LATER | For migrating the owner's existing shops |

---

## 3. WP Rust mapping

### 3.1 plugin.json (head)

```json
{
  "id": "currency-switcher", "name": "Currency switcher", "version": "0.1.0",
  "wprust": ">=0.1.0 <0.2.0", "crate": "wprust-plugin-currency-switcher",
  "text_domain": "currency-switcher", "requires": ["shop"],
  "roles": ["price_stage", "pipeline_stage", "meta_fields", "settings_page", "admin_page", "shortcode",
            "template_functions", "rest_endpoint", "cron_job", "tables", "mcp_tools", "hooks"],
  "stages": [ { "pipeline": "price", "stage": "currency_conversion" },
              { "pipeline": "price", "stage": "rounding" },
              { "pipeline": "content_save", "stage": "validate" } ],
  "hooks": { "actions": ["currency_rates_updated"], "filters": [] },
  "permissions": { "http": ["bank.gov.ua", "api.privatbank.ua"], "data": ["content", "settings"], "mail": true },
  "cron": [ { "id": "fetch_rates", "schedule": "0 5 * * * *", "retries": 2 } ],
  "assets": { "scripts": [ { "handle": "currency-switcher", "src": "assets/switcher.js" } ],
              "styles":  [ { "handle": "currency-switcher", "src": "assets/switcher.css" } ] }
}
```

The owner adds `bank.gov.ua` and `api.privatbank.ua` to `security.http_allowlist`. The cron runs hourly at :05
and fetches only the currencies whose interval (`update_every_hours`) has passed. Capability for every admin
surface: core `manage_currencies` (already used by the core Currencies screen, core/src/admin/screens.rs:327).

### 3.2 Settings (group `currency_switcher`, typed)

| Key | Type | Default | Control | Meaning |
|---|---|---|---|---|
| `switcher_view` | string | `dropdown` | select `dropdown, links, flags` | Default look of the switcher |
| `label_format` | string (≤ 40) | `{flag} {code}` | text | Placeholders `{flag} {code} {symbol} {description}` (FOX `__CODE__ __SIGN__ __DESCR__`) |
| `show_flags` | bool | true | checkbox | Flags as emoji from the ISO code (no image assets) |
| `hidden_currencies` | json (array of codes) | `[]` | text | Enabled but not offered in the switcher |
| `detect_on_first_visit` | string | `none` | select `none, browser, geo, geo_then_browser` | Only when no `bs_currency` cookie yet |
| `browser_map` | json `{"uk-UA":"UAH","uk":"UAH"}` | `{}` | textarea | Overrides language/region → currency; else region → country → core `geo` lists |
| `rate_sources` | json `{CODE: "ecb"\|"nbu"\|"privatbank"\|"manual"}` | `{}` | textarea (admin page edits it) | Source per currency; missing = core ECB |
| `privatbank_kind` | string | `sale` | select `buy, sale, mid` | FOX uses `sale` |
| `update_every_hours` | int 1..168 | 6 | number | Plugin sources only |
| `rate_floor`, `rate_ceiling` | json `{CODE: "decimal"}` | `{}` | textarea | Clamp like FOX ExchangeRateLimiter |
| `max_jump_percent` | decimal | `10` | number | Larger change vs the current rate = rejected, logged, mailed |
| `notify_email` | bool | true | checkbox | Mail the admin on rejected/failed fetches |
| `fixed_prices_enabled` | bool | true | checkbox | Read `fixed_prices` meta in the price stage |
| `price_endings` | json `{CODE: {"step":"1","ending":"0.99","mode":"up"}}` | `{}` | textarea | Psychological endings, section 4.4 |
| `endings_apply_to` | string | `converted` | select `converted, all` | `converted` = not base-currency prices, not fixed prices |

`settings_page`: Settings → "Currency switcher", sections **Switcher** (view, label, flags, hidden),
**Detection** (detect, browser map), **Rates** (sources, Privatbank kind, interval, floor, ceiling, max jump, notify),
**Prices** (fixed prices on, endings, apply to). JSON settings are validated by the plugin on save
(unknown currency codes, non-decimal strings → error notice).

### 3.3 Content and meta

| Object | Key | Type | Notes |
|---|---|---|---|
| `product`, `product_variation` | `fixed_prices` | json | `{"UAH": {"regular": {"amount":"1299","currency":"UAH"}, "sale": {"amount":"1199","currency":"UAH"}}}`; money objects, never bare numbers (law 5); validated in `content_save.validate`: key ∈ `currencies.list`, ≠ base, currency field = key, amount ≥ 0, sale < regular |
| `shop_order` | `order_currency`, `order_rate` (decimal), `order_base_currency` | string/decimal/string | Declared by `shop`; this plugin declares them only if `shop` does not (FOX `_woocs_order_*`) |

Relies on shop meta `price`, `sale_price` (money, base currency), `sale_from`/`sale_to`, and core currency settings.
No own content types.

### 3.4 Stages and hooks

- `price.currency_conversion` (after the core handler converted base → target): if `fixed_prices_enabled`,
  target ≠ base and the product (or variation) has `fixed_prices[target]`, replace `ctx.regular` with the fixed
  regular and `ctx.price` with the fixed sale when it exists, is lower and the shop sale window is active, else the
  fixed regular. If the `rules` stage already discounted the base price, apply the same ratio
  (`price_after_rules / base_price_before_rules`, both from ctx/notes) to the fixed price. Set
  `ctx.notes.price_fixed = true`. The core invariant (price in the target currency after this stage,
  pipelines.rs:43-47) holds.
- `price.rounding` (after the core rounding): apply `price_endings[target]` unless `notes.price_fixed` or
  (`endings_apply_to = converted` and target = base).
- `content_save.validate`: validate `fixed_prices` (core runs it, core/src/content.rs:397).
- Defines action `currency_rates_updated {codes: [..]}` after a successful fetch; on it the plugin flushes the
  `content` cache tag so cached pages show new prices.

### 3.5 Routes / REST

| id | Method, path | Capability | Input | Output | Rate |
|---|---|---|---|---|---|
| `prices` (SHOULD) | `POST /api/currency-switcher/prices` | `public` | `{ids: int[] 1..50, currency: ^[A-Z]{3}$}` | `{prices: [{id, price, regular, currency, display}] maxItems 50}` | 60/min |

Used by `switcher.js` only when the page came from a cache in the wrong currency (FOX cached-shop mode). No
"set currency" route: the switch is the `bs_currency` cookie (+ `?currency=` for links). No public "all
currencies" route; the list is in the switcher HTML and in the public MCP tool.

### 3.6 MCP tools

| Name | Scope | readonly | Input | Output (closed, lists capped) |
|---|---|---|---|---|
| `currency_switcher.rates_fetch` | admin | no | `{codes?: [code] maxItems 20, apply: bool}` | `{results: [{code, source, old_rate, new_rate, change_percent, status: ok\|rejected\|failed, reason}] maxItems 50}`; `apply=false` = dry run |
| `currency_switcher.rate_log` | executor | yes | `{code?, days 1..90, limit 1..100}` | `{entries: [{code, source, rate, status, reason, created}] maxItems 100}` |
| `currency_switcher.fixed_prices_get` | executor | yes | `{ids: int[] 1..50}` | `{items: [{id, prices: {CODE: {regular, sale}}}] maxItems 50}` |
| `currency_switcher.fixed_prices_set` | admin | no | `{id, currency, regular: decimal-string \| null, sale?: decimal-string \| null}` | `{id, prices}`; `null` removes; core makes the snapshot/journal entry |
| `catalog.currencies` | public | yes | `{}` | `{base, currencies: [{code, symbol, description, rate}] maxItems 30}` (no personal data) |
| `catalog.prices` | public | yes | `{ids: int[] 1..20, currency}` | `{items: [{id, price, regular, currency, display}] maxItems 20}` |

Currency settings themselves stay on core `currencies.list` / `currencies.set`.

### 3.7 Admin screens (wp-admin style)

- **Settings → Currency switcher**: the `settings_page` above (`form-table`, standard controls).
- **Settings → Currency rates** (`admin_pages`, parent `options-general`, capability `manage_currencies`): a
  `widefat striped` table, one row per non-base currency: code, source (select ecb/nbu/privatbank/manual),
  current rate, rate+ , last fetch time and status, floor/ceiling; buttons "Preview fetch" (dry run, shows old/new/
  change %) and "Apply". Below: last 50 rate-log rows. Input schema: `{action: ""|"preview"|"apply"|"save_sources", sources?: {...}}`.
- **Product editor**: `fixed_prices` appears in the core "Fields" box as a JSON control (draft admin has no plugin
  metabox code, skills/wprust-admin). Until gap G7 is closed, the comfortable editing path is the bulk editor
  column and the MCP tool.

### 3.8 Front

- Shortcode `currency_switcher` — attrs `{view?: dropdown|links|flags, flags?: bool, class?: ^[a-z0-9 _-]{0,60}$}`,
  `output: html`. Renders a `<form method="get">` with a `<select name="currency">` (works without JS: submits
  `?currency=XXX`) or a list of links `?currency=XXX`; only currencies that are enabled, `rate_ready` and not hidden.
- Shortcode `current_currency` — `{format?: string ≤ 40}` (SHOULD).
- Shortcode `price_in_currency` — `{amount: ^\d+(\.\d+)?$, from?: code}`: converts a fixed amount to the visitor's
  currency (FOX `woocs_show_custom_price`; templates already have core `money()`) (SHOULD).
- Shortcode `product_price` — `{id?: int, sku?: string ≤ 100, currency?: code}` through core `price()` (SHOULD).
- Template functions `currency_switcher(view=…)` and `currencies()` (list for a theme's own UI).
- Widgets: the core text widget with `[currency_switcher]` (core widgets are text widgets with shortcodes,
  core/src/admin/misc.rs:255-290).
- `assets/switcher.js`: on change sets `bs_currency` (path `/`, max-age 1 year, `SameSite=Lax`) and reloads
  without the query parameter; on load with `?currency=` persists it; first-visit detection (section 4.2);
  cached-page price refresh (section 4.6). `switcher.css` uses CSS variables only.

### 3.9 Tables and retention

| Table | Columns | Retention |
|---|---|---|
| `rate_log` (SHOULD) | `id` id, `code` char(3), `source` varchar(20), `rate` decimal, `status` varchar(10), `reason` varchar(200) null, `created` datetime; index (`code`, `created`) | `90d` |
| `switch_stats` (LATER) | `id`, `code` char(3), `country` char(2) null, `created` datetime; index (`code`, `created`) | `365d` |

No personal data (no IP stored; FOX keys transients by IP hash, storage.php:28-50, which is dropped).

### 3.10 Core gaps / requests

| # | Gap | Evidence | Request |
|---|---|---|---|
| G1 | Cookie `bs_currency` is read but never written by the core | core/src/front.rs:259 is the only reference; no `Set-Cookie` except sessions (core/src/auth.rs:389, 438) | Core sets `bs_currency` when a valid `?currency=` arrives; until then `switcher.js` sets it |
| G2 | No country resolution; `CurrencySettings.geo` is stored (currency.rs:38, admin/settings.rs:269) but unused by `currency::current` (currency.rs:178-189); core has only `client_ip` (core/src/server.rs:56) | grep `geo` in core/src | `request.country` from a configured header (`CF-IPCountry`, `X-Country-Code`) or a GeoIP provider plugin role; `current()` order: query → cookie → geo → base; `country` also in `PriceContext` (crates/wprust-types/src/hooks.rs:71-93) for LATER geo prices |
| G3 | Plugins cannot set rates: core fetch is ECB-only and overwrites all `auto_update` currencies (currency.rs:200-240); `settings.set` is limited to the plugin's own settings (core/src/host.rs:110-117) | — | `CurrencySettings.source` (`ecb`/`manual`/`plugin:<id>`); core job handles only `ecb` (also ends the "ECB publishes no rate for UAH" warning every 6 h); host method `currency.set_rate {code, rate, source}` for plugins with `permissions.data: ["currencies"]` |
| G4 | Rate+ is percent only (`rate_plus_percent`, currency.rs:32-33, 135-138) | FOX index.php:265-285 | Accept `"0.15"` (absolute) or `"2%"` like FOX |
| G5 | Core `rounding` runs before plugin handlers and would re-round a fixed price to `round_step` (pipelines.rs:29-41, 89-95) | — | Skip core rounding when `ctx.notes.price_fixed == true` |
| G6 | Page cache key is the path only and queries bypass it (plugins/page-cache/src/lib.rs:15-30): a visitor with `bs_currency=UAH` can get a cached EUR page | — | page-cache varies the key by the resolved currency (needs the cookie/currency in the request doc) or skips cache when the cookie ≠ base |
| G7 | No custom editor control for a money map (skills/wprust-admin: no plugin metabox code in the draft) | — | `money_map` field control or plugin metabox role |
| G8 | No action after core rate refresh | currency.rs:200-240 | Core fires `currency_rates_updated` too |

---

## 4. Specifics

### 4.1 Already in the core — do not build

Currency CRUD, base, symbol/position/decimals/separators, rounding + step, percent rate+, ECB, conversion,
formatting, `?currency=` + cookie read, `rate_ready` gate (a currency without a set rate is never offered: the
switcher must use the same check), Currencies admin screen, `currencies.list/set` MCP, neutral SEO param.

### 4.2 Auto-detect (first visit only)

Runs only when there is no `bs_currency` cookie and `detect_on_first_visit ≠ none`; it never overrides a
visitor's explicit choice and never runs for bots (crawlers keep the base currency, so SEO pages are stable).
- **browser** (client side, no core change): `navigator.languages` → `browser_map` exact tag, then language
  only, then region (`uk-UA` → `UA`) → first currency whose core `geo` list contains `UA`. If the result is enabled,
  ready and ≠ current: set cookie, reload once (guard in `sessionStorage`).
- **geo** (needs G2): server side in `currency::current` → no reload, first HTML already in the right currency.
- **geo_then_browser**: geo when the core resolved a country, else browser.
Demo/FOX parity: FOX applies geo only on the first unique visit (classes/woocs.php:1114-1137); same here.

### 4.3 Rate sources (NBU, Privatbank) and rate+

All maths in `Decimal`, rates stored as decimal strings with 6 dp (core does the same, currency.rs:225).
Rates are "units of currency per 1 base unit" (currency.rs:13).
- **NBU** (`bank.gov.ua/NBUStatService/v1/statdirectory/exchange?json`): `uah_per[cc] = rate`, `uah_per[UAH]=1`.
  `rate(base→X) = uah_per[base] / uah_per[X]`. Covers every currency NBU lists, so it can serve EUR→USD too.
- **Privatbank** (`api.privatbank.ua/p24api/pubinfo?json&exchange&coursid=5`): rows `{ccy, base_ccy:"UAH", buy, sale}`;
  `uah_per[ccy] = buy | sale | (buy+sale)/2` by `privatbank_kind`; same formula; currencies it does not list → `failed`.
- After fetch: clamp by floor/ceiling; if `|new-old|/old > max_jump_percent` → `rejected`, old rate stays; log
  every result; on any reject/fail send one mail (core mail API, `permissions.mail`). Write accepted rates through
  `currency.set_rate` (G3); fire `currency_rates_updated`.
- Rate+ stays in the core screen: absolute (`0.15`) adds to the rate, `2%` adds a percent (G4). The plugin
  fetches the raw rate; core applies rate+ at conversion (currency.rs:132-142), so rate+ is never compounded.

### 4.4 Rounding and psychological prices

Core already rounds to `decimals` or `round_step` (currency.rs:162-168). The plugin adds endings per currency
on the `rounding` stage: given price `p`, `step` s, `ending` e (0 ≤ e < s): candidates `k·s + e`; `mode up` =
smallest ≥ p, `nearest` = closest, `down` = largest ≤ p but never below 0. Examples: UAH `{step:"10", ending:"9"}`:
1 234.56 → 1 239; EUR `{step:"1", ending:"0.99"}`: 12.10 → 12.99. Regular and current price get the same rule,
so the "was/now" pair stays consistent (if both land on one value, the sale price is kept and `regular` is left
unrounded-by-ending to keep `price < regular`). Not applied to fixed prices or (by default) to base-currency prices.

### 4.5 Fixed prices per currency

Owner enters, per product or variation, a regular and optional sale price in a non-base currency (`fixed_prices`).
Base prices stay the source of truth for every currency without a fixed price. Empty = conversion (FOX used `-1`
as "empty", fixed_price.php:86-102; here the key is simply absent). Variable products: the variation's own
`fixed_prices`; parent price ranges come from the shop over variations. Bulk editor exposes `fixed_prices.<CODE>`
columns (cross-spec with bulk-editor.md); the product filter filters by base prices and converts the visitor's
range to base (cross-spec with product-filter.md; core refuses money filters without an explicit currency,
core/src/query.rs:97-100), so a product with a fixed price may sit slightly off the visitor-currency range — accepted
and documented, as in FOX.

### 4.6 Per-currency payment/shipping rules (LATER)

When `shop` has gateways and shipping methods: settings `payment_rules {gateway: {mode: allow|deny, currencies}}`
(FOX classes/woocs.php:5728-5745) and per-method money thresholds per currency (FOX fixed_shipping*.php), applied
through shop filters (`shop_available_gateways`, `shop_shipping_rates`) that `shop` must define.

### 4.7 Cached pages

Preferred: fix G6 so cached HTML is per currency. Fallback (SHOULD): server renders `data-product-id` on price
elements; `switcher.js` compares `<html data-currency>` with the cookie and, if different, calls `POST
/api/currency-switcher/prices` (≤ 50 ids) and replaces the price HTML — the FOX `shop_is_cached` mode, which the
demo has on.

---

## 5. Staged build plan with acceptance tests

Tests: `tests/plugin.rs` with `Host::mock` (unit) + a live check on the dev site (EUR base, UAH, USD).

**Stage 1 — Skeleton and switcher (MUST)**
- plugin.json, PLUGIN.md, settings page, `currency_switcher` shortcode + template function, `switcher.js/css`, translations (en/uk/ru).
- Accept: with `EUR, UAH(rate set), USD(rate not set)` the switcher lists EUR, UAH only; hidden currency not listed;
  selecting UAH sets `bs_currency=UAH` and prices render in UAH after reload; no-JS form submit `?currency=UAH` shows
  UAH; invalid attribute → empty output + log warning; page has no console errors; `?currency=UAH` archive stays
  indexable with a self canonical (neutral param).

**Stage 2 — Rate sources (MUST, needs G3 or a temporary admin-only path)**
- NBU + Privatbank providers, per-currency sources, cron `fetch_rates`, admin "Currency rates" page with preview/apply,
  `rates_fetch` MCP tool, `rate_log` table (SHOULD), floor/ceiling/max jump (SHOULD).
- Accept: mocked NBU JSON `{EUR: 44.10, USD: 41.50}` with base EUR → UAH rate `44.100000`, USD rate `1.062651`;
  Privatbank `sale` vs `mid` gives the expected values; a 30 % jump with `max_jump_percent=10` is rejected, old rate
  kept, one mail queued, log row `rejected`; dry run writes nothing; host without `bank.gov.ua` in the allowlist →
  `failed` with a clear reason, no panic; core ECB job no longer warns about UAH once its source is `nbu`.

**Stage 3 — Fixed prices (MUST)**
- `fixed_prices` meta on product + variation, validate stage, `currency_conversion` stage, MCP get/set.
- Accept: product 100 EUR, fixed UAH regular 4 999 → UAH visitor sees 4 999 ₴, EUR visitor 100 €, USD visitor converted;
  fixed sale 4 499 with an active shop sale window → 4 499, outside the window → 4 999; invalid JSON (unknown
  currency, sale ≥ regular, bare number) → save refused with a message; `round_step` 10 does not change 4 999 (G5);
  removing the key falls back to conversion.

**Stage 4 — Endings (MUST)**
- `rounding` stage endings.
- Accept: UAH `{10, 9, up}` 1 234.56 → 1 239; EUR `{1, 0.99, up}` 12.10 → 12.99; fixed price untouched; base price
  untouched with `converted`; regular/sale pair keeps `price < regular`.

**Stage 5 — Detection (MUST; geo part after G2)**
- Browser detection in JS; geo via core.
- Accept: no cookie + `navigator.languages=["uk-UA"]` + UAH ready → one reload into UAH, cookie set; existing cookie
  → no detection; bot user agent → base; with core country header `UA` → first response already in UAH.

**Stage 6 — Extras (SHOULD)**
- `current_currency`, `price_in_currency`, `product_price` shortcodes; public MCP `catalog.currencies`/`catalog.prices`;
  REST `prices` for cached pages if G6 is not fixed.
- Accept: public outputs pass the build's exposure check (no personal fields, `maxItems` set); `prices` with 51 ids →
  400; rate limit returns 429 after 60 calls/min.

**Stage 7 — LATER backlog** (each its own task): extra rate sources, statistics table + chart, side switcher,
approximate prices, payment/shipping/coupon rules per currency, geo prices, FOX data import.

Estimate (agent days, with tests): stages 1–5 ≈ 5 days (+ core gaps G1–G6 ≈ 2 days in core), stage 6 ≈ 1 day.
